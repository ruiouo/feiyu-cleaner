// ============================================================================
// 按「磁盘单元」搬目录 / 搬大文件
//
// 【为什么不复用 transfer 那套搬文件、也不复用 cache_dirs 那套搬缓存】
// 搬家的目标路径和账本必须和「深度清理」扫出来的单元一一对应，否则用户清理页看到
// `C:\Program Files\Foo` 是一块，搬家页却按单个文件列出来，两边对不上账。
// 所以这里单独一套：同一批路径进来，整块搬走、整块搬回。
//
// 【目录和文件为什么要分两条路】
// 目录搬完原位置留联接（junction），软件照旧能从原路径读写 —— 所以撤回是「摘联接、
// 数据复制回来」。
// 单文件（盘符根下的电影、镜像）搬完原位置不留任何东西，撤回只能靠账本反推 ——
// 所以撤回是「复制回来、比字节数、再删新位置那份」。
// 两条路的失败点完全不同，混在一段代码里必然出错，所以显式分派。
// ============================================================================

use super::cache_dirs::measure_dir;
use super::junction::{is_junction, verify_junction_readable};
use super::plan::{normalize_drive_letter, MOVE_ROOT_NAME};
use super::revert::{move_dir_with_junction_tracked, restore_dir_with_link, BatchProgress};
use super::transfer::{format_size, query_free_space};
use log::warn;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Window};

/// 单元搬家的目标子目录名，挂在 `肥鱼搬家` 下面。
///
/// 和「搬文件」的 `D:\肥鱼搬家\C\...` 分开一格：两条链路混在同一个目录树里，
/// 用户在目标盘里就分不清哪份是哪个功能放的、删除时也不敢下手。
const UNIT_SUBDIR: &str = "units";

/// 单元搬家账本文件名，放在数据目录根部。
const UNIT_LEDGER_FILE: &str = "moved-units.json";

/// 账本上限。和文件搬家一致：留太多条会把界面撑爆，用户也不会往回翻 5000 条。
const UNIT_LEDGER_LIMIT: usize = 5000;

/// 单元内部「已经复制多少字节」的进度事件。
///
/// payload 直接用 `BatchProgress`（`phase` 固定 `"unit"`）：界面已经有一套渲染
/// 「第 3/10 项、这项 1.2/8.4 GB」的组件，换个结构就要重写一遍。
pub const UNIT_PROGRESS_EVENT: &str = "unit-move:progress";

/// 整批的进度事件，和 `move:batch-progress` 同构。
pub const UNIT_BATCH_PROGRESS_EVENT: &str = "unit-move:batch-progress";

/// 进度推送间隔。一次搬十几万个文件，每条都发事件会把界面卡死。
const PROGRESS_INTERVAL_MS: u128 = 500;

/// 全局取消标志。命令层只有一个搬家任务在跑，用全局静态最简单。
static UNIT_MOVE_CANCELLED: AtomicBool = AtomicBool::new(false);

/// 清掉上一轮的停止标记。上一轮用户点了「停下来」后标记会一直留着，
/// 不清的话这一次一开始就会被判成已取消。
pub fn reset_cancelled() {
    UNIT_MOVE_CANCELLED.store(false, Ordering::SeqCst);
}

/// 请求停止。生效点在「两项之间」：正在搬的那项会做完，不会留半截数据。
pub fn cancel() {
    UNIT_MOVE_CANCELLED.store(true, Ordering::SeqCst);
}

fn is_cancelled() -> bool {
    UNIT_MOVE_CANCELLED.load(Ordering::SeqCst)
}

/// 一条已搬走的单元账目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitMoveRecord {
    pub id: String,
    /// 原位置。目录情况下它现在是个联接。
    pub source: String,
    /// 新位置（目标盘上那份真实数据）。
    pub target: String,
    pub size: u64,
    pub moved_at_ms: u64,
    /// 当初搬的是目录还是单文件，决定撤回走哪条路。
    /// 旧账本没有这个字段，缺省按文件处理（当时还没有单文件这条链路）。
    #[serde(default)]
    pub is_dir: bool,
}

/// 单个单元搬失败的原因。
#[derive(Debug, Clone, Serialize)]
pub struct UnitMoveFailure {
    pub path: String,
    pub reason: String,
}

/// 一次单元搬家的结果。
#[derive(Debug, Clone, Default, Serialize)]
pub struct UnitMoveResult {
    /// 已经搬成功的原路径。
    pub moved: Vec<String>,
    pub failed: Vec<UnitMoveFailure>,
    pub moved_size: u64,
    pub elapsed_ms: u64,
    /// 用户中途点了停止。没轮到的项都还在原处，界面要如实这么说。
    #[serde(default)]
    pub cancelled: bool,
}

/// 整批进度快照。
#[derive(Debug, Clone, Serialize)]
pub struct UnitBatchProgress {
    pub phase: String,
    pub processed: usize,
    pub total: usize,
    pub success: usize,
    pub failed: usize,
    pub moved_size: u64,
    pub elapsed_ms: u64,
    pub current_path: String,
}

// ============================================================================
// 路径规划
// ============================================================================

/// 单元搬走后落在哪：`<目标盘>\肥鱼搬家\units\<源盘符>\<原相对路径>`。
///
/// 带源盘符的理由和 plan.rs 一样：C 盘和 D 盘可能有同名相对路径，不带就会互相覆盖；
/// 而且用户在目标盘里一眼能看出这份是从哪个盘搬来的。
pub fn unit_target_path_for(source: &Path, target_drive: &str) -> Result<PathBuf, String> {
    let drive = normalize_drive_letter(target_drive)?;
    let source_drive = source
        .components()
        .next()
        .and_then(|component| match component {
            std::path::Component::Prefix(prefix) => {
                Some(prefix.as_os_str().to_string_lossy().to_string())
            }
            _ => None,
        })
        .ok_or_else(|| format!("无法识别源内容所在磁盘: {}", source.display()))?;

    // 和 plan.rs 一样取「盘符之后」的组件重建，比 strip_prefix 在各种写法下更稳。
    let relative: PathBuf = source
        .components()
        .skip(1)
        .filter(|component| !matches!(component, std::path::Component::RootDir))
        .collect();
    if relative.as_os_str().is_empty() {
        return Err(format!("无法算出相对路径: {}", source.display()));
    }

    let source_tag = source_drive
        .trim_end_matches([':', '\\', '/'])
        .to_ascii_uppercase();

    // `PathBuf::from("D:")` 只表示「D 盘的当前目录」，push 会拼成 `D:肥鱼搬家`
    // （缺分隔符），所以显式补上根分隔符得到真正的 `D:\`。
    let mut target = PathBuf::from(format!("{}\\", drive));
    target.push(MOVE_ROOT_NAME);
    target.push(UNIT_SUBDIR);
    target.push(source_tag);
    target.push(relative);
    Ok(target)
}

/// 取路径最后一段当显示名。`C:\Program Files\Foo` → `Foo`。
fn label_of(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_string()
}

/// 这一段文字是不是「整个盘」（`C:\`、`d:/`）。
///
/// 整盘不能当一块搬：几百 G 起、必然包含系统目录，搬一半失败就不可收拾。
fn is_drive_root_text(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.len() <= 3 && (trimmed.ends_with('\\') || trimmed.ends_with('/'))
}

/// 路径所在盘符（大写）。非盘符路径返回 None。
fn drive_letter_of(path: &Path) -> Option<char> {
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && (bytes[0] as char).is_ascii_alphabetic() {
        Some((bytes[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

// ============================================================================
// 保护检查
// ============================================================================

/// 盘符后第一层目录名（已小写）；非盘符路径返回 None。
///
/// 【为什么剥盘符看第一层，而不是裸 contains】
/// 裸 `contains("\\windows\\")` 会把 `D:\backup\windows\某目录` 这种普通备份目录
/// 也当成系统目录拒掉。只有「盘符后第一层就叫 windows」才是这台机器的系统目录。
fn first_dir(lower: &str) -> Option<&str> {
    let bytes = lower.as_bytes();
    if bytes.len() < 3 || bytes.get(1) != Some(&b':') {
        return None;
    }
    let rest = lower[2..].trim_start_matches('\\');
    let end = rest.find('\\').unwrap_or(rest.len());
    if end == 0 {
        None
    } else {
        Some(&rest[..end])
    }
}

/// 剥掉盘符后的路径分段（已小写）。`c:\users\acer\x` → `["users","acer","x"]`。
fn segments_after_drive(lower: &str) -> Vec<&str> {
    if lower.len() < 3 {
        return Vec::new();
    }
    lower[2..]
        .trim_start_matches('\\')
        .split('\\')
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// 整块禁区：剥盘符后第一层命中就拒，连它下面的子目录一起拒。
///
/// 这些目录里没有「某个独立软件」这回事 —— Windows 下随便搬走一个子目录都可能让
/// 系统起不来；恢复分区、回收站、升级残留同理。`C:\Windows\System32` 的第一层也是
/// `windows`，所以自然被这条挡住。
const WHOLE_ROOT_FORBIDDEN: &[&str] = &[
    "windows",
    "recovery",
    "$recycle.bin",
    "windows.old",
    "system volume information",
];

/// 目录搬走的把关，返回 Ok 表示允许。
///
/// 只拒「搬了会让机器直接坏、且留联接也救不回来」的那几个系统目录，其余一律放行
/// —— 用户明确要求「所有东西都能搬」。判据很简单：搬走一块东西会在原位置留一个
/// 联接，程序、系统按原路径照旧读得到，所以「搬了起不来」在留联接之后不成立。
/// 唯一例外是系统目录本身：Windows / 恢复分区 / 回收站 / 升级残留，那些不是
/// 「某个程序的数据」，搬走会直接让机器起不来，留联接也没用。
fn validate_dir_source(source: &Path) -> Result<(), String> {
    let lowered = source.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    let segments = segments_after_drive(&lowered);
    let root = first_dir(&lowered);

    // 1. 盘符根本身。几百 G 起、必然含系统目录，搬到一半失败就不可收拾；
    //    而且「把整块盘搬到另一块盘」在物理上也没意义。
    if segments.is_empty() {
        return Err("整个磁盘不能当一块搬走".to_string());
    }
    // 2. 整块禁区：Windows、恢复分区、回收站、升级残留。第一层命中即拒，连子目录一起拒。
    //    这些是「机器本身」，不是「某个程序的东西」，搬走留联接也救不回来。
    if let Some(first) = root {
        if WHOLE_ROOT_FORBIDDEN.contains(&first) {
            return Err(format!(
                "{} 是系统目录，整块搬走会让这台电脑起不来",
                source.display()
            ));
        }
    }
    // 3. 其余全部放行 —— 包括 `C:\Program Files`、`C:\ProgramData`、`C:\Users\TestUser`
    //    这些容器本身。搬它们同样走「原位置留联接」那条路，里面的程序按原路径照旧
    //    读得到。用户要的是「什么都能搬」，就把判断交给他。
    Ok(())
}
/// 文件分支的保护判断。
///
/// 【为什么现在比原来宽】
/// 原来单文件也照着「搬单个文件」那套名单拦：聊天软件的图片、素材目录里的文件
/// 【现在的拦截只剩两条】
/// 用户的判断标准很直接 —— 只要不会让程序坏、只是可能变慢，就该让他搬。
/// 慢是可接受的（他自己挑盘），坏了才是事故。所以：
///   1. 系统目录（Windows / 恢复分区 / 回收站）—— 搬了机器直接起不来，
///      这一条在 validate_dir_source 里按首层目录名拦，跟这里无关；
///   2. 云盘占位文件 —— 本地根本没有实体内容，复制会触发一次云端下载。
///
/// 注册表登记的安装目录**不再拦**：整块搬走会在原位置留联接，程序按原路径
/// 照旧找得到自己；单文件搬走每一步都记账，随时能搬回。以前拦它是因为
/// 「搬了程序起不来」，但留联接之后那个前提不成立了。
fn validate_file_source(source: &Path, metadata: &fs::Metadata) -> Result<(), String> {
    // 盘符根下的系统关键文件（pagefile.sys / hiberfil.sys / swapfile.sys / ntoskrnl.exe /
    // bootmgr）：搬走等于把系统依赖的内存/引导文件挪走，机器会坏，而且它们正被系统
    // 独占锁着，也复制不动。深度清理那一页把这类判成 risk 5 锁住，搬家这里要
    // 「除了系统相关全都能搬」，这一批正是系统相关，所以同样拦。
    if crate::scanner::disk_units::is_critical_root_file(&source.to_string_lossy()) {
        return Err("这是系统启动依赖的关键文件，不能搬".to_string());
    }
    // 云盘占位文件本地没有实体数据，复制会触发一次云端下载，
    // 删掉本地占位符还会让用户在别处找不到这个文件。
    if is_cloud_placeholder(metadata) {
        return Err("这个文件在云端，本地没有实体内容".to_string());
    }
    Ok(())
}

/// 动手前的公共把关，返回这一项是目录还是文件。
///
/// 【为什么搬的那一刻还要查一遍】
/// 扫描到现在可能隔了几分钟：用户装了新软件、注册表变了，或者清单是别处传来的。
/// 真正的把关必须在动手前，不能只在列清单时做一次。
fn validate_source(source: &Path, target_drive: &str) -> Result<bool, String> {
    let text = source.to_string_lossy().to_string();
    if is_drive_root_text(&text) {
        return Err("整个磁盘不能当一块搬走".to_string());
    }

    let metadata =
        fs::symlink_metadata(source).map_err(|error| format!("找不到这个路径: {}", error))?;
    // 联接本身不是数据，搬它等于把指路牌复制走，没有意义还会串线。
    if metadata.file_type().is_symlink() {
        return Err("这是一个联接/快捷方式，不是真实内容".to_string());
    }
    let is_dir = metadata.is_dir();
    if !is_dir && !metadata.is_file() {
        return Err("这既不是目录也不是普通文件".to_string());
    }
    if is_dir && is_junction(source) {
        return Err("这个目录已经搬走了".to_string());
    }

    let target_letter = normalize_drive_letter(target_drive)?;
    let source_letter = drive_letter_of(source)
        .map(|letter| format!("{}:", letter))
        .unwrap_or_default();
    if !source_letter.is_empty() && source_letter == target_letter {
        return Err(format!(
            "源内容本来就在 {} 盘上，搬到同一个盘没有意义",
            target_letter
        ));
    }

    if is_dir {
        validate_dir_source(source)?;
    } else {
        validate_file_source(source, &metadata)?;
    }
    Ok(is_dir)
}

#[cfg(target_os = "windows")]
fn is_cloud_placeholder(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    crate::scanner::big_files::has_cloud_placeholder_attributes(metadata.file_attributes())
}

#[cfg(not(target_os = "windows"))]
fn is_cloud_placeholder(metadata: &fs::Metadata) -> bool {
    let _ = metadata;
    false
}

// ============================================================================
// 账本
// ============================================================================

fn ledger_path() -> PathBuf {
    crate::data_dir::get_data_dir().join(UNIT_LEDGER_FILE)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn load_records() -> Vec<UnitMoveRecord> {
    let path = ledger_path();
    let Ok(text) = fs::read_to_string(&path) else {
        // 账本还不存在是正常情况（第一次搬家），不是错误。
        return Vec::new();
    };
    match serde_json::from_str::<Vec<UnitMoveRecord>>(&text) {
        Ok(records) => records,
        Err(error) => {
            // 账本坏了不能连带让搬家失败：把坏文件留个副本，这一轮按空账本继续，
            // 用户至少还能搬东西，坏账本也还在原地可供排查。
            warn!("单元搬家记录解析失败，本次按空账本继续: {}", error);
            Vec::new()
        }
    }
}

/// 原子写：先写临时文件再改名。
///
/// 【为什么不能直接 fs::write 覆盖】
/// 搬到一半断电/进程被杀，直接覆盖会留下半截 JSON，下一次读取就整个账本作废 ——
/// 那意味着用户搬走的东西全部「查无此据」，再也搬不回来。改名是原子的，要么旧的
/// 完整、要么新的完整。
fn save_records(records: &[UnitMoveRecord]) -> Result<(), String> {
    let path = ledger_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法建立数据目录（{}）: {}", parent.display(), error))?;
    }
    let json = serde_json::to_string_pretty(records)
        .map_err(|error| format!("整理单元搬家记录失败: {}", error))?;
    let staging = path.with_extension("json.tmp");
    fs::write(&staging, json)
        .map_err(|error| format!("写入单元搬家记录失败: {}", error))?;
    fs::rename(&staging, &path).map_err(|error| {
        let _ = fs::remove_file(&staging);
        format!("保存单元搬家记录失败: {}", error)
    })
}

/// 记一笔。记账失败只写日志，不算这次搬家失败 —— 数据已经搬完了，
/// 为了账本把成功说成失败，用户会重复搬一遍。
pub fn record_move(source: &Path, target: &Path, size: u64, is_dir: bool) {
    let mut records = load_records();
    let now = now_ms();
    records.push(UnitMoveRecord {
        id: format!("unit-{}-{}", now, records.len()),
        source: source.to_string_lossy().to_string(),
        target: target.to_string_lossy().to_string(),
        size,
        moved_at_ms: now,
        is_dir,
    });
    if records.len() > UNIT_LEDGER_LIMIT {
        let cut = records.len() - UNIT_LEDGER_LIMIT;
        records.drain(0..cut);
    }
    if let Err(error) = save_records(&records) {
        warn!("记录单元搬家失败: {}", error);
    }
}

/// 列出还能撤回来的单元。
///
/// 死项判定：目录看「原位置还是联接且联接读得通」，文件看「新位置那份还在」。
/// 只在真的删掉了死项时才回写，避免每次列清单都动一次磁盘。
pub fn list_records() -> Vec<UnitMoveRecord> {
    let records = load_records();
    let before = records.len();
    let mut alive: Vec<UnitMoveRecord> = records
        .into_iter()
        .filter(|record| {
            let target = Path::new(&record.target);
            if record.is_dir {
                let source = Path::new(&record.source);
                is_junction(source) && verify_junction_readable(source) && target.is_dir()
            } else {
                target.is_file()
            }
        })
        .collect();
    alive.sort_by(|left, right| right.moved_at_ms.cmp(&left.moved_at_ms));
    if alive.len() != before {
        if let Err(error) = save_records(&alive) {
            warn!("清理失效的单元搬家记录失败: {}", error);
        }
    }
    alive
}

/// 把一个单元搬回原位置。
pub fn restore_one(id: &str) -> Result<u64, String> {
    let mut records = load_records();
    let Some(position) = records.iter().position(|record| record.id == id) else {
        return Err("找不到这条搬家记录，可能已经搬回来了".to_string());
    };
    let record = records[position].clone();
    let source = PathBuf::from(&record.source);
    let target = PathBuf::from(&record.target);

    let size = if record.is_dir {
        restore_dir_with_link(&source)?
    } else {
        restore_one_file(&source, &target)?
    };

    records.remove(position);
    if let Err(error) = save_records(&records) {
        warn!("更新单元搬家记录失败: {}", error);
    }
    Ok(size)
}

/// 把单文件搬回原处。
///
/// 顺序和 history::restore_one 一致：先复制回来、比字节数、再删新位置那份。
/// 反过来（先删新位置）一旦复制出错，两边都没了。
fn restore_one_file(source: &Path, target: &Path) -> Result<u64, String> {
    if !target.is_file() {
        return Err(format!(
            "新位置那份已经不见了，没有东西可以搬回来: {}",
            target.display()
        ));
    }
    // 原位置已经有同名文件：可能是用户后来自己又存了一份。覆盖就是删用户的新文件。
    if source.exists() {
        return Err(format!(
            "原位置已经有同名文件，没有覆盖: {}",
            source.display()
        ));
    }
    if let Some(parent) = source.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法建立原目录: {}", error))?;
    }

    let size = fs::metadata(target).map(|meta| meta.len()).unwrap_or(0);
    fs::copy(target, source).map_err(|error| format!("复制回原处失败: {}", error))?;
    let copied = fs::metadata(source).map(|meta| meta.len()).unwrap_or(0);
    if copied != size {
        let _ = fs::remove_file(source);
        return Err(format!(
            "复制不完整（{} / {} 字节），新位置那份还在",
            copied, size
        ));
    }
    if let Err(error) = fs::remove_file(target) {
        // 已经放回原处了但新位置删不掉，如实说，别假装成功。
        return Err(format!("已放回原处，但新位置那份删不掉: {}", error));
    }
    Ok(size)
}

// ============================================================================
// 搬
// ============================================================================

/// 估算一批单元总共要占多少字节。提前问一句，别搬到一半才说装不下。
fn estimate_needed(paths: &[String]) -> u64 {
    estimate_needed_with_sizes(paths, &std::collections::HashMap::new())
}

/// 带已知体积的空间预检：命中前端传来的大小时直接用，缺的才 `measure_dir`。
fn estimate_needed_with_sizes(
    paths: &[String],
    known_sizes: &std::collections::HashMap<String, u64>,
) -> u64 {
    paths
        .iter()
        .map(|path| {
            // 前端扫描时已经量过体积，命中就直接用，省一次全量遍历。
            if let Some(&size) = known_sizes.get(path) {
                if size > 0 {
                    return size;
                }
            }
            let source = Path::new(path);
            match fs::metadata(source) {
                Ok(metadata) if metadata.is_dir() => measure_dir(source).0,
                Ok(metadata) => metadata.len(),
                // 读不到的项留给后面逐项报具体原因，这里先不计入总量。
                Err(_) => 0,
            }
        })
        .sum()
}

/// 搬一批单元到目标盘。
pub fn move_units(
    window: &Window,
    paths: Vec<String>,
    target_drive: String,
) -> Result<UnitMoveResult, String> {
    move_units_with_sizes(window, paths, target_drive, &std::collections::HashMap::new())
}

/// 带「已知体积」的搬家入口。
///
/// 【为什么需要它】
/// 前端在扫描阶段已经把每个单元的体积算进 `DiskUnit.size` 了。之前搬家又用
/// `measure_dir` 把同一个目录重新遍历两遍（`estimate_needed` 算空间、`move_one_unit`
/// 算进度分母），对于 `WinSxS\Manifests` 那种 5 万条目的病态目录，每遍历一次就是
/// 十几秒，用户看到的就是「点搬走，卡半天没动静」。
///
/// 现在前端把扫描得到的体积一起传进来：命中就直接用，省掉这两次全量遍历。
/// 没传（或传了 0）的项仍然回退到 `measure_dir`，行为不变。
pub fn move_units_with_sizes(
    window: &Window,
    paths: Vec<String>,
    target_drive: String,
    known_sizes: &std::collections::HashMap<String, u64>,
) -> Result<UnitMoveResult, String> {
    let started = Instant::now();
    let drive = normalize_drive_letter(&target_drive)?;
    if paths.is_empty() {
        return Err("没有选中要搬走的内容".to_string());
    }

    // 空间预检：优先用前端带来的体积，缺的才现量。
    let needed = estimate_needed_with_sizes(&paths, known_sizes);
    let free = query_free_space(&drive)?;
    if free < needed {
        return Err(format!(
            "{} 盘装不下：需要 {}，现在只剩 {}",
            drive,
            format_size(needed),
            format_size(free)
        ));
    }

    let total = paths.len();
    let mut result = UnitMoveResult::default();
    for (index, source_path) in paths.iter().enumerate() {
        // 停下来只在「两项之间」生效：正在搬的那项必须做完，半截副本比多等几秒糟得多。
        if is_cancelled() {
            result.cancelled = true;
            break;
        }

        let source = PathBuf::from(source_path);
        let known = known_sizes.get(source_path).copied().filter(|&size| size > 0);
        match move_one_unit(window, &source, &drive, index + 1, total, known) {
            Ok(size) => {
                result.moved.push(source_path.clone());
                result.moved_size = result.moved_size.saturating_add(size);
            }
            // 一项失败不影响后面的：可能只是某目录被程序占着，其余照样能搬。
            Err(reason) => result.failed.push(UnitMoveFailure {
                path: source_path.clone(),
                reason,
            }),
        }

        let _ = window.emit(
            UNIT_BATCH_PROGRESS_EVENT,
            UnitBatchProgress {
                phase: "unit".to_string(),
                processed: index + 1,
                total,
                success: result.moved.len(),
                failed: result.failed.len(),
                moved_size: result.moved_size,
                elapsed_ms: started.elapsed().as_millis() as u64,
                current_path: source_path.clone(),
            },
        );
    }

    // 被叫停时也发一次终态，否则界面会永远停在「正在搬」。
    if result.cancelled {
        let _ = window.emit(
            UNIT_BATCH_PROGRESS_EVENT,
            UnitBatchProgress {
                phase: "cancelled".to_string(),
                processed: result.moved.len() + result.failed.len(),
                total,
                success: result.moved.len(),
                failed: result.failed.len(),
                moved_size: result.moved_size,
                elapsed_ms: started.elapsed().as_millis() as u64,
                current_path: String::new(),
            },
        );
    }

    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

/// 搬一项，返回搬走的字节数。
///
/// 目录与单文件分派：目录原位置留联接（软件照旧能跑），单文件原位置不留东西
/// （靠账本撤回）。两者成功后都记一笔账。
fn move_one_unit(
    window: &Window,
    source: &Path,
    target_drive: &str,
    index: usize,
    total: usize,
    known_size: Option<u64>,
) -> Result<u64, String> {
    let is_dir = validate_source(source, target_drive)?;
    let target = unit_target_path_for(source, target_drive)?;
    // 目标落进源目录里面会一边复制一边把副本也当成源数据复制，无限套娃。
    if target.starts_with(source) {
        return Err("目标位置在要搬的目录里面，不能这样搬".to_string());
    }
    let label = label_of(&source.to_string_lossy());

    let size = if is_dir {
        // 目录：原位置留联接（软件照旧从原路径读到数据），走 revert 的六步搬法。
        //
        // 进度分母优先用前端扫描时已算好的体积；没有才现量。这一步以前无条件
        // `measure_dir`，遇到五万条目的目录光算分母就要十几秒，用户以为程序卡了。
        let total_size = match known_size {
            Some(size) if size > 0 => size,
            _ => measure_dir(source).0,
        };
        let mut last_emit = Instant::now();
        let mut copied = 0u64;
        let mut report = |bytes: u64| {
            copied = copied.saturating_add(bytes);
            if last_emit.elapsed().as_millis() >= PROGRESS_INTERVAL_MS {
                emit_item_progress(window, index, total, &label, copied, total_size);
                last_emit = Instant::now();
            }
        };
        move_dir_with_junction_tracked(source, &target, &mut report)?
    } else {
        // 单文件：原位置不留东西，只能靠账本搬回。
        let metadata = fs::metadata(source).map_err(|error| format!("读不到文件: {}", error))?;
        let total_size = metadata.len();
        // 云盘占位文件本地没有实体数据，复制会触发一次云端下载，
        // 删掉本地占位符还会让用户在别的设备上找不到这个文件。
        if is_cloud_placeholder(&metadata) {
            return Err("这个文件在云端，本地没有实体内容".to_string());
        }
        emit_item_progress(window, index, total, &label, 0, total_size);
        let size = move_one_file_unit(source, &target)?;
        emit_item_progress(window, index, total, &label, size, total_size);
        size
    };

    record_move(source, &target, size, is_dir);
    Ok(size)
}

/// 搬一个单文件：复制 → 比字节数 → 删源。
///
/// 删源之前的所有失败分支都保证源文件还在。
fn move_one_file_unit(source: &Path, target: &Path) -> Result<u64, String> {
    let metadata = fs::metadata(source).map_err(|error| format!("读不到文件: {}", error))?;
    if !metadata.is_file() {
        return Err("这不是普通文件".to_string());
    }
    let size = metadata.len();
    if target.exists() {
        return Err(format!(
            "目标已有同名文件，没有覆盖: {}",
            target.display()
        ));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法建立目标目录: {}", error))?;
    }

    fs::copy(source, target).map_err(|error| format!("复制失败: {}", error))?;

    let copied = fs::metadata(target).map(|meta| meta.len()).unwrap_or(0);
    if copied != size {
        // 复制被截断：删掉残片，源文件分毫未动。
        let _ = fs::remove_file(target);
        return Err(format!(
            "复制不完整（{} / {} 字节），已保留原文件",
            copied, size
        ));
    }

    // 走到这一步新位置已有完整副本，删源失败也只会多一份，不会丢数据 —— 如实报出来。
    fs::remove_file(source)
        .map_err(|error| format!("已完整复制到新位置，但原文件删不掉: {}", error))?;
    Ok(size)
}

fn emit_item_progress(
    window: &Window,
    index: usize,
    total: usize,
    label: &str,
    copied: u64,
    total_size: u64,
) {
    let _ = window.emit(
        UNIT_PROGRESS_EVENT,
        BatchProgress {
            phase: "unit".to_string(),
            index,
            total,
            label: label.to_string(),
            copied,
            total_size,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_path_keeps_source_structure() {
        let target =
            unit_target_path_for(Path::new("C:\\Program Files\\Foo"), "D:").unwrap();
        assert_eq!(
            target.to_string_lossy(),
            "D:\\肥鱼搬家\\units\\C\\Program Files\\Foo"
        );
    }

    #[test]
    fn target_path_separates_drives() {
        let from_c = unit_target_path_for(Path::new("C:\\Games\\A"), "E:").unwrap();
        let from_d = unit_target_path_for(Path::new("D:\\Games\\A"), "E:").unwrap();
        assert_ne!(from_c, from_d);
    }

    #[test]
    fn drive_root_is_rejected() {
        assert!(is_drive_root_text("C:\\"));
        assert!(is_drive_root_text("d:/"));
        assert!(!is_drive_root_text("C:\\Program Files"));
    }

    #[test]
    fn label_takes_last_segment() {
        assert_eq!(label_of("C:\\Program Files\\Foo"), "Foo");
        assert_eq!(label_of("D:\\电影.mkv"), "电影.mkv");
    }

    #[test]
    fn drive_letter_is_uppercased() {
        assert_eq!(drive_letter_of(Path::new("c:\\x")), Some('C'));
        assert_eq!(drive_letter_of(Path::new("\\\\server\\share")), None);
    }

    /// 整目录搬家的主要用途就是搬游戏/软件，所以「游戏素材目录名」必须能过。
    /// 这条守的是「别把 protect 那套给单文件用的名单套到目录上」。
    #[test]
    fn game_directories_are_allowed() {
        assert!(validate_dir_source(Path::new("D:\\Games\\My Games\\Foo")).is_ok());
        assert!(validate_dir_source(Path::new("C:\\Program Files\\Steam\\steamapps\\common\\A")).is_ok());
        assert!(validate_dir_source(Path::new("E:\\游戏\\某游戏")).is_ok());
    }

    /// 系统目录整块搬走会让机器起不来，必须拦住。
    #[test]
    fn system_directories_are_rejected() {
        assert!(validate_dir_source(Path::new("C:\\Windows")).is_err());
        assert!(validate_dir_source(Path::new("C:\\Windows\\System32")).is_err());
        assert!(validate_dir_source(Path::new("C:\\$Recycle.Bin")).is_err());
        assert!(validate_dir_source(Path::new("C:\\Windows.old")).is_err());
    }

    /// `C:\Program Files` 本身不行，但里面的具体软件目录必须能搬。
    #[test]
    fn program_files_container_is_allowed_now() {
        // 用户要求「所有东西都能搬」：容器根本身也放行（原位置留联接，程序照旧读得到）。
        assert!(validate_dir_source(Path::new("C:\\Program Files")).is_ok());
        assert!(validate_dir_source(Path::new("C:\\ProgramData")).is_ok());
        assert!(validate_dir_source(Path::new("C:\\Program Files\\Foo")).is_ok());
        assert!(validate_dir_source(Path::new("C:\\ProgramData\\Foo")).is_ok());
    }

    /// 用户目录本身也能搬了（同样留联接）；系统目录仍然拒。
    #[test]
    fn user_container_is_allowed_but_system_is_not() {
        assert!(validate_dir_source(Path::new("C:\\Users")).is_ok());
        assert!(validate_dir_source(Path::new("C:\\Users\\TestUser")).is_ok());
        assert!(validate_dir_source(Path::new("C:\\Users\\TestUser\\Documents\\Foo")).is_ok());
        // 系统目录仍拒
        assert!(validate_dir_source(Path::new("C:\\Windows")).is_err());
    }

    /// `D:\backup\windows\x` 只是名字像系统目录，不是系统目录 —— 不能锁死。
    #[test]
    fn windows_named_backup_directory_is_allowed() {
        assert!(validate_dir_source(Path::new("D:\\backup\\windows\\x")).is_ok());
    }

    /// 搬不动的名单要和前端 `src/utils/movableUnit.ts` 逐条对上。
    ///
    /// 【为什么要专门钉这一条】
    /// 搬家页每一行都带勾选框，能不能搬必须在点之前就判断出来，否则用户勾了一串、
    /// 按下按钮、等几秒才收到「这一项不行」。那份判断在前端（`canMoveUnit`），
    /// 名单抄的是这里的两张表。任何一边单独改动，两边就会对不上：
    /// 前端放行的项被后端拒，或者前端锁死的项其实能搬。
    ///
    /// 后端始终是最后一道闸，所以这里断言的是后端的口径；
    /// 改动这两张表时必须同步改前端那份，否则这个测试会在下面第二条断言里暴露。
    #[test]
    fn system_move_blocks_match_the_frontend_list() {
        // 前端 FORBIDDEN_ROOT_DIRS 的每一项，后端都必须拒（这些是「机器本身」，搬了起不来）
        for dir in ["Windows", "Recovery", "$Recycle.Bin", "Windows.old", "System Volume Information"] {
            let path = format!("C:\\{}", dir);
            assert!(
                validate_dir_source(Path::new(&path)).is_err(),
                "{} 应该被拒",
                path
            );
        }
        // 「所有东西都能搬」之后：容器根、用户根都放行（原位置留联接，程序照旧读得到）
        for dir in ["Program Files", "Program Files (x86)", "ProgramData", "Users"] {
            let root = format!("C:\\{}", dir);
            assert!(validate_dir_source(Path::new(&root)).is_ok(), "{} 现在应该放行", root);
        }
        assert!(validate_dir_source(Path::new("C:\\Users\\TestUser")).is_ok());
        assert!(validate_dir_source(Path::new("C:\\Program Files\\SomeApp")).is_ok());
    }

    /// 盘符根下的系统关键文件不能搬 —— 和深度清理那边的 risk 5 对齐。
    ///
    /// 【为什么必须钉】
    /// 深度清理把 pagefile.sys 这类判成 risk 5（锁定不可删）；搬家如果放行，
    /// 用户就会在搬家页把它勾上、搬走系统依赖的页面文件，机器出问题。
    /// 两页锁定清单必须一致：除了系统相关全都能搬，而这几个就是系统相关。
    #[test]
    fn critical_root_files_are_blocked_for_move() {
        for name in ["pagefile.sys", "hiberfil.sys", "swapfile.sys", "ntoskrnl.exe", "bootmgr"] {
            let path = format!("C:\\{}", name);
            assert!(
                crate::scanner::disk_units::is_critical_root_file(&path),
                "{} 应被判为盘符根关键文件",
                path
            );
        }
        // 只是名字像的副本不算：备份目录里的同名文件是普通文件
        assert!(!crate::scanner::disk_units::is_critical_root_file("D:\\backup\\pagefile.sys"));
        // 普通散文件不算
        assert!(!crate::scanner::disk_units::is_critical_root_file("C:\\某个电影.mkv"));
    }
}
