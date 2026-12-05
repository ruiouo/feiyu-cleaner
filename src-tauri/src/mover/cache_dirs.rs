// ============================================================================
// 搬程序缓存 / 浏览器缓存：复制 → 校验 → 改名备份 → 建联接 → 验证 → 删备份
//
// 【为什么这几个缓存是安全的】
// 浏览器的 Cache / Code Cache / GPUCache 都只是「为了下次打开快一点」的临时数据。
// 删掉浏览器会自动重建，搬走（并在原位置留联接）对浏览器完全透明。这跟
// 「书签 / 登录状态 / 密码」是两回事 —— 那些在 User Data 根目录，绝不在这里碰。
//
// 【为什么不搬 User Data 本身】
// User Data 里混着 `Local State`（保存加密密钥）和 `Default/Login Data`、`Bookmarks`
// 等等。整包搬走 + 建联接虽然理论上也行，但任何一步失败都会让用户丢登录、丢书签。
// 收益（几百 MB）和风险（用户的浏览记录）完全不成比例，所以只搬纯缓存目录。
//
// 【六步顺序为什么这样定】
//   1 查进程占用 —— 被占用的文件复制出来是半截数据，必须先拦住
//   2 复制        —— 数据先落到新盘
//   3 校验        —— 文件数 + 总字节数，确认复制完整
//   4 原目录改名  —— 不删，先改名成 .feiyu-bak 留退路
//   5 建联接      —— 程序照旧从原路径读写
//   6 验证 / 收尾 —— 联接通了才删备份；不通就把备份改回原名
// 第 4 步用「改名」而不是「删除」，是为了第 5 步失败时能一步还原。
//
// 【搬完留联接 = 不用重新加载】
// 联接让原路径照旧能读到缓存内容，浏览器下次启动直接从新盘拿，不会重新下载一遍。
// 想反悔也简单：把新盘那份复制回原位置、摘掉联接就行（见 revert.rs）。
// ============================================================================

use super::junction::{create_junction, is_junction, remove_junction, verify_junction_readable};
use super::plan::{MOVE_ROOT_NAME, normalize_drive_letter};
use super::revert::{backup_path, copy_dir_with_progress, BatchProgress};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// 一个可以搬的缓存目标。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheTarget {
    pub id: String,
    /// 给用户看的名字，例如「Edge 浏览器缓存」。
    pub label: String,
    pub path: String,
    pub size: u64,
    pub file_count: u64,
    /// 需要先关掉的进程可执行文件名。为空表示无需关任何东西。
    pub process_names: Vec<String>,
    /// 现在是否有相关进程在跑。为 true 时界面必须禁用这一项。
    pub running: bool,
    /// 之前已经搬走过（原位置现在是个联接）。这些项仍然要列出来，
    /// 否则用户搬完之后在列表里再也找不到「搬回来」的入口。
    #[serde(default)]
    pub already_moved: bool,
    /// 已搬走时，联接指向的新位置；否则为空。
    #[serde(default)]
    pub link_target: String,
    /// 联接还在，但它指向的那份缓存被删了（用户自己去新盘清的）。
    /// 界面据此提示「新盘那份不在了」，而不是等用户点「搬回原处」才报错。
    #[serde(default)]
    pub link_broken: bool,
}

/// 单条缓存搬失败（或跳过）的原因。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheMoveFailure {
    pub id: String,
    pub label: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheMoveResult {
    pub moved: Vec<String>,
    /// 因为程序在跑而跳过的。和 failed 分开：跳过是用户能自己解决的事。
    pub skipped: Vec<CacheMoveFailure>,
    pub failed: Vec<CacheMoveFailure>,
    pub moved_size: u64,
    pub elapsed_ms: u64,
}

/// 缓存的识别规则。
///
/// `relative_roots` 是相对于 `LOCALAPPDATA` 的路径模板，`{profile}` 会被替换成
/// 浏览器实际存在的配置目录名（`Default`、`Profile 1` …）。
struct CacheRule {
    id: &'static str,
    label: &'static str,
    /// 相对 LOCALAPPDATA 的基础目录。
    base: &'static str,
    /// 基础目录下的缓存子目录名。这些目录都是「删了会自动重建」的。
    cache_dirs: &'static [&'static str],
    /// 需要关闭的进程名（小写，不含 .exe）。
    process_names: &'static [&'static str],
    /// 基础目录下还有一层 `Default` / `Profile N` 配置目录（浏览器是这样）。
    /// 着色器缓存没有这一层，直接就在 base 下面。
    profile_based: bool,
}

/// 只收录明确属于「纯缓存」的目录。
///
/// 收录标准：目录里的内容删掉之后，软件下次启动会自动重建，且不会丢任何用户数据。
/// 因此这里刻意不含 `Local Storage`、`IndexedDB`、`Service Worker`（存离线站点数据，
/// 搬走可能让某些网页应用要重新加载）、也不含任何登录态 / 书签 / 历史。
/// 浏览器配置目录下的纯缓存子目录。
///
/// 比最初的三个多收了几个：`ShaderCache` / `GrShaderCache` 是网页图形加速的着色器，
/// `DawnGraphiteCache` / `DawnWebGPUCache` 是 WebGPU 的着色器，`Media Cache` 是音视频
/// 解码缓存，`image_cache` 是解码后的图片。它们的共同点是**删掉之后浏览器自己重建**，
/// 不涉及任何登录态、书签、历史或站点数据 —— 这也是本文件唯一收东西的标准。
const BROWSER_CACHE_DIRS: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "ShaderCache",
    "GrShaderCache",
    "Media Cache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "image_cache",
];

const CACHE_RULES: &[CacheRule] = &[
    CacheRule {
        id: "edge",
        label: "Edge 浏览器缓存",
        base: "Microsoft\\Edge\\User Data",
        cache_dirs: BROWSER_CACHE_DIRS,
        process_names: &["msedge"],
        profile_based: true,
    },
    CacheRule {
        id: "chrome",
        label: "Chrome 浏览器缓存",
        base: "Google\\Chrome\\User Data",
        cache_dirs: BROWSER_CACHE_DIRS,
        process_names: &["chrome"],
        profile_based: true,
    },
    CacheRule {
        id: "brave",
        label: "Brave 浏览器缓存",
        base: "BraveSoftware\\Brave-Browser\\User Data",
        cache_dirs: BROWSER_CACHE_DIRS,
        process_names: &["brave"],
        profile_based: true,
    },
    // Steam 客户端的网页界面缓存：商店页、库页面都是网页，缓存的是图片和脚本。
    // 搬走只会在下次打开时重新取一次，不影响已安装的游戏和登录状态。
    CacheRule {
        id: "steam-htmlcache",
        label: "Steam 客户端网页缓存",
        base: "Steam",
        cache_dirs: &["htmlcache"],
        process_names: &["steam"],
        profile_based: false,
    },
    // 显卡着色器缓存：游戏第一次跑某个场景时把编译好的着色器写在这里，下次直接用。
    // 删掉或搬走只会让显卡重新编译一遍（进游戏时多等几秒），不会丢任何存档或设置。
    // 本机实测 NVIDIA\DXCache 有 845 MB，是这类缓存里最值得搬的一块。
    // 不查进程：着色器缓存文件平时不被独占打开，真遇到占用会在复制阶段失败并自动回滚。
    CacheRule {
        id: "nvidia-dxcache",
        label: "NVIDIA 着色器缓存",
        base: "NVIDIA",
        cache_dirs: &["DXCache", "GLCache"],
        process_names: &[],
        profile_based: false,
    },
    CacheRule {
        id: "d3d-shader-cache",
        label: "DirectX 着色器缓存",
        base: "",
        cache_dirs: &["D3DSCache"],
        process_names: &[],
        profile_based: false,
    },
];

/// 列出现在机器上真实存在、且体积大于 0 的缓存目标。
pub fn list_cache_targets() -> Vec<CacheTarget> {
    let local_app_data = match std::env::var("LOCALAPPDATA") {
        Ok(value) => PathBuf::from(value),
        Err(_) => return Vec::new(),
    };
    let running_names = running_process_names();
    let mut targets = Vec::new();

    for rule in CACHE_RULES {
        // base 为空表示缓存目录直接躺在 LOCALAPPDATA 下（DirectX 着色器缓存就是）。
        let base = if rule.base.is_empty() {
            local_app_data.clone()
        } else {
            local_app_data.join(rule.base)
        };
        if !base.is_dir() {
            continue;
        }
        // 浏览器按配置目录分（Default / Profile 1 …）；着色器缓存没有这一层。
        let holders = if rule.profile_based {
            list_profile_dirs(&base)
        } else {
            vec![base.clone()]
        };
        for holder in holders {
            for cache_dir in rule.cache_dirs {
                let path = holder.join(cache_dir);
                if !path.is_dir() {
                    continue;
                }
                // 已经是联接说明之前搬过了。这里不能直接跳过：跳过了用户在界面上
                // 就再也看不到这一项，也就没有「搬回来」的入口。改成标成「已搬走」。
                let moved = is_junction(&path);
                let (size, file_count) = measure_dir(&path);
                if size == 0 && !moved {
                    continue;
                }
                let running = !moved
                    && rule
                        .process_names
                        .iter()
                        .any(|name| running_names.iter().any(|running_name| running_name == name));
                // 有配置目录时用配置名做区分（同一个 Chrome 的 Default 和 Profile 1 各自一条），
                // 没有时直接用缓存目录名，避免拼出 `nvidia-dxcache--DXCache` 这种怪 id。
                let scope = if rule.profile_based {
                    profile_name(&base, &holder)
                } else {
                    String::new()
                };
                let id = if scope.is_empty() {
                    format!("{}-{}", rule.id, cache_dir)
                } else {
                    format!("{}-{}-{}", rule.id, scope, cache_dir)
                };
                targets.push(CacheTarget {
                    id,
                    label: format!("{} · {}", rule.label, cache_dir),
                    path: path.to_string_lossy().to_string(),
                    size,
                    file_count,
                    process_names: rule
                        .process_names
                        .iter()
                        .map(|name| format!("{}.exe", name))
                        .collect(),
                    running,
                    already_moved: moved,
                    link_target: if moved {
                        fs::read_link(&path)
                            .map(|value| value.to_string_lossy().to_string())
                            .unwrap_or_default()
                    } else {
                        String::new()
                    },
                    // 联接还在、指向的东西没了：用户自己去新盘把这个缓存目录删了。
                    // 提前探出来，界面就能直接说「新盘那份不在了」，而不是等点「搬回原处」才报错。
                    link_broken: moved
                        && fs::read_link(&path)
                            .map(|target| !target.is_dir())
                            .unwrap_or(false),
                });
            }
        }
    }

    targets.sort_by(|left, right| right.size.cmp(&left.size));
    targets
}

/// 列出浏览器基础目录下的配置目录。只认目录，且跳过非配置项。
fn list_profile_dirs(base: &Path) -> Vec<PathBuf> {
    let mut profiles = Vec::new();
    let entries = match fs::read_dir(base) {
        Ok(value) => value,
        Err(_) => return profiles,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        // 配置目录名固定是 Default 或 Profile N；其余（ShaderCache、Crashpad 等）
        // 不是配置目录，混进来会算错路径。
        if name == "Default" || name.starts_with("Profile ") {
            profiles.push(path);
        }
    }
    profiles
}

fn profile_name(base: &Path, profile: &Path) -> String {
    profile
        .strip_prefix(base)
        .map(|value| value.to_string_lossy().replace('\\', "-"))
        .unwrap_or_else(|_| "default".to_string())
}

/// 递归统计目录体积与文件数。
pub(crate) fn measure_dir(path: &Path) -> (u64, u64) {
    let mut size = 0u64;
    let mut count = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(value) => value,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let entry_path = entry.path();
            // 统计时也不跟随联接，避免把别的盘算进来。
            let meta = match fs::symlink_metadata(&entry_path) {
                Ok(value) => value,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry_path);
            } else if meta.is_file() {
                size = size.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    (size, count)
}

/// 当前正在运行的进程名（小写、不含 .exe）。
pub(crate) fn running_process_names() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        use winapi::um::handleapi::{CloseHandle, INVALID_HANDLE_VALUE};
        use winapi::um::tlhelp32::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };

        let mut names = Vec::new();
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot.is_null() || snapshot == INVALID_HANDLE_VALUE {
                return names;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    let length = entry
                        .szExeFile
                        .iter()
                        .position(|character| *character == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
                    names.push(name.trim_end_matches(".exe").to_ascii_lowercase());
                    // 每轮重置 dwSize，否则部分系统上 LastError 是 ERROR_INVALID_PARAMETER。
                    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snapshot);
        }
        names
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

/// 带进度回调的搬缓存。
///
/// 【为什么进度要按「第几项 + 这项复制了多少」报】
/// 一个浏览器的 Code Cache 就可能有三千个文件、三百多兆，而 DXCache 是单个
/// 几百兆的大文件。只报一个总百分比，用户会看到数字长时间不动；分开报才知道
/// 到底是在慢慢挪还是真卡住了。
pub fn move_caches_tracked(
    ids: &[String],
    target_drive: &str,
    on_progress: &mut dyn FnMut(BatchProgress),
) -> Result<CacheMoveResult, String> {
    let started = Instant::now();
    let drive = normalize_drive_letter(target_drive)?;
    let available = list_cache_targets();
    let mut result = CacheMoveResult::default();

    let total = ids.len();
    for (index, id) in ids.iter().enumerate() {
        let target = match available.iter().find(|item| &item.id == id) {
            Some(value) => value,
            None => {
                result.failed.push(CacheMoveFailure {
                    id: id.clone(),
                    label: id.clone(),
                    reason: "这一项现在找不到了（可能已经搬过或已被删）".to_string(),
                });
                continue;
            }
        };

        if target.already_moved {
            result.failed.push(CacheMoveFailure {
                id: target.id.clone(),
                label: target.label.clone(),
                reason: "这一项之前已经搬走过了，要放回原处请点「搬回原处」".to_string(),
            });
            continue;
        }

        // 程序在跑时复制缓存会拿到半截数据 —— 直接跳过并让用户去关掉它。
        if target.running {
            result.skipped.push(CacheMoveFailure {
                id: target.id.clone(),
                label: target.label.clone(),
                reason: format!("请先退出 {}", target.process_names.join(" / ")),
            });
            continue;
        }

        let total_size = target.size;
        let label = target.label.clone();
        let mut copied = 0u64;
        let mut report = |bytes: u64| {
            copied = copied.saturating_add(bytes);
            on_progress(BatchProgress {
                phase: "cache".to_string(),
                index: index + 1,
                total,
                label: label.clone(),
                copied,
                total_size,
            });
        };

        match relocate_one_cache(target, &drive, &mut report) {
            Ok(size) => {
                result.moved.push(target.id.clone());
                result.moved_size = result.moved_size.saturating_add(size);
            }
            Err(reason) => result.failed.push(CacheMoveFailure {
                id: target.id.clone(),
                label: target.label.clone(),
                reason,
            }),
        }
    }

    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

/// 搬一个缓存目录，失败时回滚到原样。
fn relocate_one_cache(
    target: &CacheTarget,
    target_drive: &str,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<u64, String> {
    let source = PathBuf::from(&target.path);
    if !source.is_dir() {
        return Err("这个目录不存在了".to_string());
    }
    if is_junction(&source) {
        return Err("这个位置已经是联接，不需要再搬".to_string());
    }

    // 缓存按 id 分目录存放，不同浏览器的同名 Cache 不会互相覆盖。
    let destination = PathBuf::from(target_drive)
        .join(MOVE_ROOT_NAME)
        .join("cache")
        .join(&target.id);

    // 第 2 步：复制到新盘。
    copy_dir_with_progress(&source, &destination, on_bytes)
        .map_err(|error| format!("复制失败: {}", error))?;

    // 第 3 步：校验文件数与字节数，确认复制完整。
    let (source_size, source_count) = measure_dir(&source);
    let (destination_size, destination_count) = measure_dir(&destination);
    if source_size != destination_size || source_count != destination_count {
        let _ = fs::remove_dir_all(&destination);
        return Err("复制不完整，已保留原来的缓存".to_string());
    }

    // 第 4 步：原目录改名留退路（不删）。
    let backup = backup_path(&source);
    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }
    fs::rename(&source, &backup).map_err(|error| {
        let _ = fs::remove_dir_all(&destination);
        format!("无法给原目录改名（可能被占用）: {}", error)
    })?;

    // 第 5 步：在原位置建联接。
    if let Err(error) = create_junction(&source, &destination) {
        // 改名成功但建联接失败 —— 立刻把备份改回原名，用户的软件马上恢复可用。
        let _ = fs::rename(&backup, &source);
        let _ = fs::remove_dir_all(&destination);
        return Err(format!("建立联接失败，已还原: {}", error));
    }

    // 第 6 步：验证联接真的通向数据。
    if !verify_junction_readable(&source) {
        let _ = remove_junction(&source);
        let _ = fs::rename(&backup, &source);
        let _ = fs::remove_dir_all(&destination);
        return Err("联接建好了但读不到内容，已还原".to_string());
    }

    // 全部通过，删掉备份，空间真正腾出来。
    let _ = fs::remove_dir_all(&backup);
    Ok(source_size)
}

/// 把一个搬走的缓存目录放回原位置。
///
/// 【为什么放在这里而不是另开一个入口】
/// 缓存和数据目录用的是同一套「整目录 + 联接」的搬法，撤回也必须同一套。
/// 共用 revert::restore_dir_with_link，两个功能就不会出现「一个能搬回一个不能」。
pub fn restore_cache(id: &str) -> Result<u64, String> {
    let target = list_cache_targets()
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| "这一项现在找不到了（可能已经被删了）".to_string())?;
    if !target.already_moved {
        return Err("这一项现在就在原位置，不需要搬回".to_string());
    }
    let size = super::revert::restore_dir_with_link(Path::new(&target.path))?;
    log::info!("缓存已搬回原位置: {} ({})", target.label, id);
    Ok(size)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_path_appends_suffix() {
        let source = Path::new("C:\\Users\\A\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache");
        let backup = backup_path(source);
        assert_eq!(
            backup.file_name().unwrap().to_string_lossy(),
            "Cache.feiyu-bak"
        );
    }

    #[test]
    fn cache_rules_stay_within_pure_cache() {
        // 守住这条边界：规则里不许出现任何用户数据目录。
        for rule in CACHE_RULES {
            for dir in rule.cache_dirs {
                let lower = dir.to_ascii_lowercase();
                assert!(!lower.contains("local storage"));
                assert!(!lower.contains("indexeddb"));
                assert!(!lower.contains("login"));
                assert!(!lower.contains("bookmark"));
                assert!(!lower.contains("history"));
            }
            assert!(!rule.base.to_ascii_lowercase().contains("roaming"));
        }
    }

    #[test]
    fn cache_roundtrip_keeps_every_byte() {
        // 真目录真文件走一遍「搬走 → 透过联接读 → 搬回」，守住撤回这条路径。
        let root = test_workspace("cache-roundtrip");
        let source = root.join("Cache");
        fs::create_dir_all(source.join("sub")).unwrap();
        fs::write(source.join("data_0"), vec![7u8; 2048]).unwrap();
        fs::write(source.join("sub/data_1"), vec![9u8; 1024]).unwrap();
        let destination = root.join("other-location");

        let moved = super::super::revert::move_dir_with_junction(&source, &destination).unwrap();
        assert_eq!(moved, 3072);
        assert!(is_junction(&source), "搬走后原位置应该是个联接");
        // 透过联接读得到原内容 —— 这就是「不用重新加载」的物证。
        assert_eq!(fs::read(source.join("data_0")).unwrap().len(), 2048);

        let back = super::super::revert::restore_dir_with_link(&source).unwrap();
        assert_eq!(back, 3072);
        assert!(!is_junction(&source), "搬回后联接应该消失");
        assert_eq!(fs::read(source.join("sub/data_1")).unwrap().len(), 1024);
        assert!(!destination.exists(), "搬回后新盘那份应该删掉");
    }

    /// 测试用工作目录。不用 std::env::temp_dir()：这台机器的用户临时目录不可写。
    fn test_workspace(tag: &str) -> PathBuf {
        // 不用 std::env::temp_dir()：这台机器的用户临时目录不可写，会被沙箱拦成 PermissionDenied。
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("cache-test-tmp")
            .join(tag);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn listed_cache_ids_are_unique_and_well_formed() {
        // id 是搬缓存时找目标的键：重复了会把同一块搬两次，带 `--` 说明配置名拼错了。
        let targets = list_cache_targets();
        let mut seen = std::collections::HashSet::new();
        for target in &targets {
            assert!(seen.insert(target.id.clone()), "重复的缓存 id: {}", target.id);
            assert!(!target.id.contains("--"), "缓存 id 拼接有误: {}", target.id);
            assert!(!target.path.is_empty());
        }
    }
}
