// ============================================================================
// 搬软件数据目录（连索引一起搬）—— 复制 → 校验 → 改名 → 建联接 → 验证 → 删备份
//
// 【和「搬文件」的根本区别】
// 搬文件是「复制 + 删源」：文件走了，软件里那张记着「这张图在哪」的索引表还留在原地，
// 于是索引指向一个不存在的路径 —— 聊天窗口里的图变成红叉，游戏读不到存档。
//
// 这里搬的是**整个目录**，索引表（Msg3.0.db、ChatMsg.db 这类）跟着一起走，
// 相对路径全部照旧；然后在原位置留一个目录联接指向新盘。软件的每一个读写请求
// 都打在原路径上，由 Windows 转到新盘，它自己完全不知道数据搬了家。
// 这就是「换存储位置而不破坏软件」的唯一可靠做法。
//
// 【为什么六步顺序不能改】
//   1 检查   —— 已经是联接的不再搬；程序开着的不搬（复制出来是半截数据库）
//   2 复制   —— 数据先落到新盘，此时原目录一个字节都没动
//   3 校验   —— 文件数 + 总字节数双比对，不一致就删掉副本，原样不动
//   4 改名   —— 只改名不删除，留一条一步可退的路
//   5 建联接 —— 失败就把名字改回去，软件立刻恢复
//   6 验证   —— 联接读得到内容才删备份，否则撤掉联接、改回原名
// 任何一步出错，用户看到的是「没搬成」，而不是「数据没了」。
// ============================================================================

use super::cache_dirs::{measure_dir, running_process_names};
use super::revert::BatchProgress;
use super::junction::is_junction;
use super::plan::{MOVE_ROOT_NAME, normalize_drive_letter};
use super::revert::restore_dir_with_link;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// 一个可以连索引一起搬走的数据目录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppDataTarget {
    pub id: String,
    /// 给用户看的名字，例如「QQ 聊天数据」。
    pub label: String,
    /// 数据目录的绝对路径。
    pub path: String,
    pub size: u64,
    pub file_count: u64,
    /// 需要先关掉的进程（小写、不含 .exe）。为空表示不清楚，由界面提示用户自行确认。
    pub process_names: Vec<String>,
    /// 现在是否有相关进程在跑。为 true 时界面必须禁用这一项。
    pub running: bool,
    /// 现在已经搬到别的盘（本身是个联接）。界面把它显示成「已搬走」并提供搬回。
    pub already_moved: bool,
    /// 搬回来时用得到：联接实际指向哪个目录。
    pub link_target: String,
    /// 联接还在，但它指向的那份数据不见了。
    ///
    /// 【为什么要单独标出来】
    /// 「已搬走」是靠「原位置是不是联接」反推的，程序自己不留账本。用户要是自己去
    /// 新盘把那个文件夹删了，联接就成了一个指着空处的路牌 —— 界面照样显示「已搬走，
    /// 可以搬回」，点下去才报错。这里提前探一次目标在不在，让界面能直接说
    /// 「新盘那份被删了」，而不是让用户点一次才知道。
    #[serde(default)]
    pub link_broken: bool,
    /// 这条数据目录是怎么认出来的，用于界面上一句话说明。
    pub reason: String,
}

/// 单条搬失败的原因。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppDataFailure {
    pub id: String,
    pub label: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppDataMoveResult {
    pub moved: Vec<String>,
    pub failed: Vec<AppDataFailure>,
    pub moved_size: u64,
    pub elapsed_ms: u64,
}

/// 已知软件的数据目录规则。
///
/// 只收录「用户数据 + 索引库住在一个目录里」的软件 —— 这正是搬文件会毁掉的那类。
/// `base` 是相对用户主目录的路径模板，`{profile}` 表示该软件按账号分目录，
/// 取出每个账号目录单独作为一条搬项（搬 QQ 只搬一个号，不影响另一个号）。
struct AppDataRule {
    id: &'static str,
    label: &'static str,
    base: &'static str,
    /// 需要关闭的进程名（小写，不含 .exe）。
    process_names: &'static [&'static str],
    /// base 下还有一层账号 / 配置目录。
    profile_based: bool,
}

const APP_DATA_RULES: &[AppDataRule] = &[
    AppDataRule {
        id: "qq",
        label: "QQ 聊天数据",
        base: "Documents\\Tencent Files",
        // QQ 开着的时候 Msg3.0.db 正在被写，复制出来会是个坏库。
        process_names: &["qq", "qqnt", "txplatform"],
        profile_based: true,
    },
    AppDataRule {
        id: "wechat",
        label: "微信聊天数据",
        base: "Documents\\WeChat Files",
        process_names: &["wechat", "weixin", "wechatappex"],
        profile_based: true,
    },
    AppDataRule {
        id: "wechat4",
        label: "微信 4.0 聊天数据",
        base: "Documents\\xwechat_files",
        process_names: &["wechat", "weixin", "wechatappex"],
        profile_based: true,
    },
    AppDataRule {
        id: "wxwork",
        label: "企业微信数据",
        base: "Documents\\WXWork",
        process_names: &["wxwork"],
        profile_based: true,
    },
    AppDataRule {
        id: "dingtalk",
        label: "钉钉数据",
        base: "Documents\\DingTalk",
        process_names: &["dingtalk"],
        profile_based: false,
    },
    AppDataRule {
        id: "feishu",
        label: "飞书数据",
        base: "Documents\\Feishu",
        process_names: &["feishu", "lark"],
        profile_based: false,
    },
    AppDataRule {
        id: "wps-cloud",
        label: "WPS 云文档",
        base: "Documents\\WPS Cloud Files",
        process_names: &["wps", "wpscloudsvr", "wpscenter"],
        profile_based: false,
    },
    // 游戏存档：存档文件本身不稀奇，稀奇的是游戏按固定路径去读它。
    AppDataRule {
        id: "my-games",
        label: "游戏存档（我的游戏）",
        base: "Documents\\My Games",
        process_names: &[],
        profile_based: false,
    },
    AppDataRule {
        id: "saved-games",
        label: "游戏存档（Saved Games）",
        base: "Saved Games",
        process_names: &[],
        profile_based: false,
    },
    // 显卡与网盘客户端这类，数据目录在漫游目录里，路径同样写死在程序里。
    AppDataRule {
        id: "tencent-roaming",
        label: "腾讯软件数据（漫游目录）",
        base: "AppData\\Roaming\\Tencent",
        process_names: &["qq", "qqnt", "txplatform"],
        profile_based: false,
    },
];

/// 用户主目录。拿不到就直接放弃列举，不乱猜路径。
fn user_home() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .ok()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
}

/// 联接实际指向哪里。
fn junction_target(link: &Path) -> String {
    fs::read_link(link)
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// 联接指向的那份数据还在不在。不是联接、或者读不到指向，都按「没事」处理 ——
/// 这个判断只用来给界面加一句提醒，不该因为读不到就报错。
fn target_exists(link: &Path) -> bool {
    match fs::read_link(link) {
        Ok(target) => target.is_dir(),
        Err(_) => true,
    }
}

/// 一条搬项的 id：`<规则 id>@<目录名>`，目录名去重后仍可读。
fn target_id(rule_id: &str, dir_name: &str) -> String {
    format!("{}@{}", rule_id, dir_name.to_lowercase())
}

/// 列出现在机器上真实存在的数据目录。
pub fn list_app_data_targets() -> Vec<AppDataTarget> {
    let home = match user_home() {
        Some(value) => value,
        None => return Vec::new(),
    };
    let running = running_process_names();
    let mut targets = Vec::new();

    for rule in APP_DATA_RULES {
        let base = home.join(rule.base);
        if !base.is_dir() {
            continue;
        }
        // 账号型软件：base 下每个子目录是一个账号，各自独立搬。
        let holders: Vec<PathBuf> = if rule.profile_based {
            let mut found: Vec<PathBuf> = fs::read_dir(&base)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| path.is_dir() || is_junction(path))
                        .collect()
                })
                .unwrap_or_default();
            found.sort();
            found
        } else {
            vec![base.clone()]
        };

        for holder in holders {
            if let Some(target) = build_target(rule, &holder, &running) {
                targets.push(target);
            }
        }
    }

    targets.sort_by(|a, b| b.size.cmp(&a.size));
    targets
}

/// 把一个目录整理成界面能用的搬项。体积为 0 的不列（没什么可搬）。
fn build_target(rule: &AppDataRule, holder: &Path, running: &[String]) -> Option<AppDataTarget> {
    if !holder.is_dir() {
        return None;
    }
    let dir_name = holder.file_name()?.to_string_lossy().to_string();
    let moved = is_junction(holder);
    let (size, file_count) = measure_dir(holder);
    // 空目录不列：没什么可搬，列出来只会让用户以为哪里有东西。
    // 但「已经搬走」的条目必须留下 —— 体积读的是联接背后那份数据，不是 0，
    // 否则用户搬完之后在列表里再也找不到「搬回来」的入口了。
    if !moved && (size == 0 || file_count == 0) {
        return None;
    }

    let is_running = rule
        .process_names
        .iter()
        .any(|name| running.contains(&name.to_string()));

    Some(AppDataTarget {
        id: target_id(rule.id, &dir_name),
        label: format!("{}（{}）", rule.label, dir_name),
        path: holder.to_string_lossy().to_string(),
        size,
        file_count,
        process_names: rule.process_names.iter().map(|name| name.to_string()).collect(),
        running: is_running && !moved,
        already_moved: moved,
        link_target: if moved { junction_target(holder) } else { String::new() },
        link_broken: moved && !target_exists(holder),
        reason: format!("这个目录里有软件自己记的索引，整块搬到别的盘"),
    })
}

/// 搬单个数据目录，边复制边回报进度。
fn move_one_tracked(
    id: &str,
    drive: &str,
    index: usize,
    total: usize,
    on_progress: &mut dyn FnMut(BatchProgress),
) -> Result<u64, String> {
    let (source, label) = locate(id)?;
    let destination = PathBuf::from(format!("{}{}", drive, std::path::MAIN_SEPARATOR))
        .join(MOVE_ROOT_NAME)
        .join("appdata")
        .join(id.replace('@', "-"));

    // 先量一次体积，回调用它当分母。量不出来就报 0，界面显示成不确定进度。
    let (total_size, _) = measure_dir(&source);
    let mut copied = 0u64;
    let mut report = |bytes: u64| {
        copied = copied.saturating_add(bytes);
        on_progress(BatchProgress {
            phase: "appdata".to_string(),
            index: index + 1,
            total,
            label: label.clone(),
            copied,
            total_size,
        });
    };

    let size = super::revert::move_dir_with_junction_tracked(&source, &destination, &mut report)?;
    log::info!("数据目录已搬到 {}: {} ({})", drive, label, id);
    Ok(size)
}

/// 把搬走的数据目录搬回原位置。
///
/// 先删联接（只摘链接，不动新盘上的数据），再把数据复制回来，最后删掉新盘上的副本。
/// 顺序反过来会出大问题：数据没复制回来就先删新盘，等于把用户数据删了。
pub fn restore_app_data(id: &str) -> Result<u64, String> {
    let (source, label) = locate(id)?;
    let size = restore_dir_with_link(&source)?;
    log::info!("数据目录已搬回原位置: {} ({})", label, id);
    Ok(size)
}

/// 按 id 找到目录与名字。找不到时给出「可能已经搬过或已删除」。
fn locate(id: &str) -> Result<(PathBuf, String), String> {
    let home = user_home().ok_or_else(|| "读不到用户目录".to_string())?;
    let (rule_id, dir_name) = id
        .split_once('@')
        .ok_or_else(|| format!("无法识别的项目: {}", id))?;
    let rule = APP_DATA_RULES
        .iter()
        .find(|item| item.id == rule_id)
        .ok_or_else(|| format!("无法识别的项目: {}", id))?;

    let base = home.join(rule.base);
    let source = if rule.profile_based {
        base.join(dir_name)
    } else {
        base
    };
    if !source.exists() && !is_junction(&source) {
        return Err("这个目录现在找不到了（可能已经搬过或已被删除）".to_string());
    }
    let label = source
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| rule.label.to_string());
    Ok((source, label))
}

/// 递归复制目录，遇到联接就原样重建一个联接而不是跳过去。
///
/// 【为什么不能像搬缓存那样直接跳过联接】
/// 搬缓存跳过联接是因为缓存里不该有联接；但真实的软件数据目录里经常有 ——
/// 比如 QQ 把收到的文件放到另一个盘又用联接挂回来。跳过它，搬完之后那部分数据
/// 就再也连不上了。重建联接则保持原来的指向，数据一个都不少。

/// 带进度回调的搬数据目录。
///
/// 【为什么按「第几项 + 这项复制了多少」报进度】
/// QQ 的数据目录有 14 GB、三万个文件，整块复制要好几分钟。只报一个总百分比，
/// 用户会以为程序卡死了；报出「第 1/2 项、已复制 3.4/14.2 GB」才知道它在干活。
pub fn move_app_datas_tracked(
    ids: &[String],
    target_drive: &str,
    on_progress: &mut dyn FnMut(BatchProgress),
) -> Result<AppDataMoveResult, String> {
    let started = Instant::now();
    let drive = normalize_drive_letter(target_drive)?;
    let mut result = AppDataMoveResult::default();
    let total = ids.len();

    for (index, id) in ids.iter().enumerate() {
        match move_one_tracked(id, &drive, index, total, on_progress) {
            Ok(size) => {
                result.moved.push(id.clone());
                result.moved_size = result.moved_size.saturating_add(size);
            }
            Err(reason) => result.failed.push(AppDataFailure {
                id: id.clone(),
                label: id.clone(),
                reason,
            }),
        }
    }

    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::junction::remove_junction;
    use super::super::revert::{backup_path, move_dir_with_junction};
    use super::*;

    #[test]
    fn target_id_is_readable_and_parent_safe() {
        // id 会参与目标目录拼接，不能带路径分隔符，否则会写到意料之外的地方。
        let id = target_id("qq", "2867496077");
        assert_eq!(id, "qq@2867496077");
        assert!(!id.contains('\\') && !id.contains('/'));
        assert!(!id.replace('@', "-").contains('@'));
    }

    #[test]
    fn backup_path_appends_suffix() {
        let source = Path::new("C:\\Users\\A\\Documents\\Tencent Files\\2867496077");
        let backup = backup_path(source);
        assert_eq!(
            backup.file_name().unwrap().to_string_lossy(),
            "2867496077.feiyu-bak"
        );
    }

    #[test]
    fn app_data_rules_do_not_point_at_system_roots() {
        // 守住边界：规则只能是用户目录里的具体软件目录，不许出现盘符或系统目录。
        for rule in APP_DATA_RULES {
            assert!(!rule.base.starts_with("C:"), "{} 指向了绝对路径", rule.id);
            assert!(!rule.base.contains("Windows"), "{} 指向了系统目录", rule.id);
            assert!(!rule.base.contains("Program Files"), "{} 指向了程序目录", rule.id);
        }
    }

    /// 测试用工作目录。不用 std::env::temp_dir()：这台机器的用户临时目录不可写
    /// （既有测试 data_dir::tests::probe_detects_writable_directory 一直失败也是这个原因）。
    fn test_workspace(tag: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("appdata-test-tmp")
            .join(tag);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn move_then_restore_keeps_every_byte() {
        // 一次完整往返：搬走 → 原位置是联接且读得到 → 搬回来 → 联接消失、内容一致。
        // 这是整个功能最核心的承诺，所以拿真目录真文件跑，不测纯函数。
        let workspace = test_workspace("roundtrip");
        let source = workspace.join("Tencent Files");
        fs::create_dir_all(source.join("Image")).unwrap();
        fs::write(source.join("Msg3.0.db"), vec![7u8; 4096]).unwrap();
        fs::write(source.join("Image").join("a.jpg"), vec![3u8; 1024]).unwrap();

        let destination = workspace.join("other-drive").join("appdata").join("qq");

        let moved = move_dir_with_junction(&source, &destination).unwrap();
        assert_eq!(moved, 4096 + 1024);
        // 原位置必须是联接，且透过它能读到原来的内容 —— 软件看到的就是这个样子。
        assert!(is_junction(&source), "原位置应该变成联接");
        assert_eq!(fs::read(source.join("Msg3.0.db")).unwrap().len(), 4096);

        let restored = restore_dir_with_link(&source).unwrap();
        assert_eq!(restored, 4096 + 1024);
        assert!(!is_junction(&source), "搬回之后不该再是联接");
        assert_eq!(fs::read(source.join("Image").join("a.jpg")).unwrap().len(), 1024);
        assert!(!destination.exists(), "新盘上的副本应该清掉了");

        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn moving_a_junction_is_refused() {
        // 已经搬走的目录再搬一次会把联接当成真实数据复制走，必须直接拒绝。
        let workspace = test_workspace("double-move");
        let source = workspace.join("WeChat Files");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("ChatMsg.db"), b"x").unwrap();

        let destination = workspace.join("other-drive").join("appdata").join("wechat");
        move_dir_with_junction(&source, &destination).unwrap();

        let error = move_dir_with_junction(&source, &workspace.join("again")).unwrap_err();
        assert!(error.contains("已经搬走"), "错误信息应该说明已经搬走了: {}", error);

        let _ = remove_junction(&source);
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn restore_refuses_when_not_moved() {
        // 没搬过的目录去点「搬回原处」是误操作，不能当成成功。
        let workspace = test_workspace("not-moved");
        let source = workspace.join("My Games");
        fs::create_dir_all(&source).unwrap();
        let error = restore_dir_with_link(&source).unwrap_err();
        assert!(error.contains("就在原位置"), "{}", error);
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn target_exists_reports_missing_destination() {
        // 用户自己去新盘把那份删了，联接就成了指空的牌子。
        // 这里确认判断本身是准的：目标在就 true，删掉就 false，不是联接也按 true。
        let workspace = test_workspace("target-exists");
        let source = workspace.join("live-data");
        fs::create_dir_all(source.join("Image")).unwrap();
        fs::write(source.join("Image/a.jpg"), vec![1u8; 512]).unwrap();

        // 普通目录（不是联接）：没什么可提醒的，一律按「正常」处理。
        let plain = workspace.join("plain-dir");
        fs::create_dir_all(&plain).unwrap();
        assert!(target_exists(&plain));

        // 联接要先占位再创建是不行的，mklink 要求目标路径不存在。
        let link = workspace.join("Tencent Files");
        super::super::junction::create_junction(&link, &source).unwrap();
        assert!(target_exists(&link), "联接指向的目标还在，应该算正常");

        fs::remove_dir_all(&source).unwrap();
        assert!(!target_exists(&link), "目标被删了，就该报「找不到原文件」");

        let _ = fs::remove_dir_all(&workspace);
    }

    /// 联接往返实测（默认不跑：cargo test --lib mover::app_data -- --ignored）。
    ///
    /// 上面几个用例只碰小目录，这条走一遍带子目录、带多个文件的完整六步：
    /// 搬走 → 原位置变联接 → 透过联接读到新位置的字节 → 搬回来 → 联接消失、内容一致。
    ///
    /// 【为什么不放在真实盘符之间跑】构建/测试进程受本机策略限制，往 C 盘用户目录、
    /// D 盘或 E 盘根写目录一律被拒（os error 5），与功能无关。跨卷的实际链路由应用
    /// 自身运行时验证过；这里验证的是联接机制本身，用项目内的两个目录即可 ——
    /// 跨卷与同卷用的是同一套 NTFS 联接。
    #[test]
    #[ignore]
    fn junction_roundtrip_keeps_every_byte() {
        let workspace = test_workspace("junction-roundtrip");
        let source = workspace.join("source").join("Tencent Files").join("2867496077");
        fs::create_dir_all(source.join("Image")).unwrap();
        fs::write(source.join("Msg3.0.db"), vec![9u8; 8192]).unwrap();
        fs::write(source.join("Image").join("b.png"), vec![4u8; 2048]).unwrap();

        let destination = workspace.join("other-location").join("appdata").join("qq");

        let moved = move_dir_with_junction(&source, &destination).unwrap();
        assert_eq!(moved, 8192 + 2048);
        assert!(is_junction(&source), "原位置应该变成联接");
        // 透过联接读到的必须就是新位置的内容，读得到才说明软件视角一切照旧。
        assert_eq!(fs::read(source.join("Msg3.0.db")).unwrap().len(), 8192);
        assert_eq!(fs::read(source.join("Image").join("b.png")).unwrap().len(), 2048);

        let restored = restore_dir_with_link(&source).unwrap();
        assert_eq!(restored, 8192 + 2048);
        assert!(!is_junction(&source), "搬回之后不该再是联接");
        assert_eq!(fs::read(source.join("Image").join("b.png")).unwrap().len(), 2048);
        assert!(!destination.exists(), "新位置的副本应该清掉了");

        let _ = fs::remove_dir_all(&workspace);
    }
}
