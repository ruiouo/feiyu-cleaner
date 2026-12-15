// ============================================================================
// 按类型扫描「可以搬走的个人文件」
//
// 【为什么不扫整个盘的所有文件】
// 用户要的是「文档、办公文档、照片、视频」，这三类搬走之后不需要在原位置留任何东西：
// 用户下次是去「我的文档」里找，不是在某个软件的安装目录里找。
// 而程序文件、配置、系统目录搬走会直接让软件或系统出问题，所以扫描阶段就要挡掉，
// 不能等用户勾选完再拦。
//
// 【必须跳过重解析点（junction / symlink）】
// 一旦顺着联接继续走，会走到另一个盘上去 —— 界面上就成了「C 盘里扫出 D 盘的文件」，
// 用户搬走之后 C 盘没腾出空间，还会把 D 盘的东西搬乱。所以判断「是不是目录」必须用
// symlink_metadata 而不是 metadata，后者会跟随联接。
// ============================================================================

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use rayon::prelude::*;
use std::time::Instant;

use super::protect::ProtectedRoot;

/// 扫描取消标志。和 deep_junk 一样用全局原子量，命令层不必持有状态。
static MOVE_SCAN_CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn reset_cancelled() {
    MOVE_SCAN_CANCELLED.store(false, Ordering::SeqCst);
}

pub fn cancel() {
    MOVE_SCAN_CANCELLED.store(true, Ordering::SeqCst);
}

fn is_cancelled() -> bool {
    MOVE_SCAN_CANCELLED.load(Ordering::SeqCst)
}

/// 可搬的文件大类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MovableKind {
    Document,
    Photo,
    Video,
}

impl MovableKind {
    /// 从用户传进来的字符串解析。认不出来就当作全部类型都要。
    pub fn parse_list(kinds: &[String]) -> Vec<MovableKind> {
        if kinds.is_empty() {
            return vec![MovableKind::Document, MovableKind::Photo, MovableKind::Video];
        }
        let mut parsed = Vec::new();
        for kind in kinds {
            let matched = match kind.trim().to_ascii_lowercase().as_str() {
                "document" => Some(MovableKind::Document),
                "photo" => Some(MovableKind::Photo),
                "video" => Some(MovableKind::Video),
                _ => None,
            };
            if let Some(value) = matched {
                if !parsed.contains(&value) {
                    parsed.push(value);
                }
            }
        }
        if parsed.is_empty() {
            parsed = vec![MovableKind::Document, MovableKind::Photo, MovableKind::Video];
        }
        parsed
    }
}

/// 文档 / 办公文档扩展名。
const DOCUMENT_EXTENSIONS: &[&str] = &[
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf", "txt", "md", "rtf", "csv", "odt", "ods",
    "odp", "wps", "et", "dps",
];

/// 图片扩展名。相机 RAW 也归到这里 —— 用户眼里它们都是「照片」。
const PHOTO_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "heic", "heif", "tif", "tiff", "raw", "cr2", "nef",
    "arw", "dng", "psd",
];

/// 视频扩展名。
const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mov", "avi", "mkv", "wmv", "flv", "m4v", "mpg", "mpeg", "ts", "3gp", "webm",
];

/// 按扩展名判断属于哪个大类。
pub fn classify_extension(extension: &str) -> Option<MovableKind> {
    let lower = extension.to_ascii_lowercase();
    if DOCUMENT_EXTENSIONS.contains(&lower.as_str()) {
        return Some(MovableKind::Document);
    }
    if PHOTO_EXTENSIONS.contains(&lower.as_str()) {
        return Some(MovableKind::Photo);
    }
    if VIDEO_EXTENSIONS.contains(&lower.as_str()) {
        return Some(MovableKind::Video);
    }
    None
}

/// 扫描结果里的一个文件。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MovableFile {
    pub path: String,
    pub size: u64,
    pub modified: i64,
    pub kind: MovableKind,
    pub ext: String,
    /// 风险等级沿用大文件页那套 1-5 的语义，界面上的颜色标签不用再造一套。
    pub risk_level: u32,
}

/// 按大类汇总。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MovableKindSummary {
    pub kind: MovableKind,
    pub files: usize,
    pub size: u64,
}

/// 一次扫描的结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MovableScanResult {
    pub files: Vec<MovableFile>,
    pub total_files: usize,
    pub total_size: u64,
    pub by_kind: Vec<MovableKindSummary>,
    pub scanned_dirs: u64,
    pub elapsed_ms: u64,
    /// 被跳过的高风险目录数量，界面上可以提示「已自动跳过 N 个系统目录」。
    pub skipped_dirs: u64,
    /// 因为有程序在用而被整支跳过的目录数（游戏库、程序安装目录等）。
    /// 单独计数是为了界面上能明确告诉用户「这些是你的程序，我没动」，
    /// 而不是让用户以为扫描漏了东西。
    pub protected_dirs: u64,
    /// 被跳过的目录明细。界面上展开「看看是哪些」时直接显示这份，
    /// 而不是只列注册表与游戏平台登记的那几条 —— 用户想知道的正是
    /// 「我那个装聊天记录的文件夹为什么没出现在清单里」。
    #[serde(default)]
    pub protected_items: Vec<ProtectedRoot>,
}

/// 系统目录与「不该碰」的目录名（小写比较）。
///
/// 这份名单只用来「不往里走」，不做删除保护 —— 保护是删除模块的职责。
/// 这里放宽一点不会出事，漏掉一个则可能让用户把系统文件搬走。
const BLOCKED_DIR_NAMES: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "perflogs",
    "windows.old",
    "$windows.~bt",
    "$windows.~ws",
    "node_modules",
    ".git",
    // AppData 里全是软件的私有数据：聊天记录、WPS 备份、各家缓存目录。
    // 这些文件看着像「文档 / 照片 / 视频」，但离开原位软件就找不到它们了 ——
    // 纯复制 + 删源这条路只适合真正的个人文件，程序缓存必须走带联接的那条路。
    "appdata",
];

/// 盘符根目录下厂商预装的东西（`C:\OEM\Preload\...`）。
///
/// 只认「盘符根的直接子目录」，不能按名字全局挡 —— 用户自己在别处建个
/// `OEM` 文件夹装资料是完全正常的，那种要照常扫。
fn is_vendor_root_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name != "oem" {
        return false;
    }
    match path.parent() {
        Some(parent) => parent.parent().is_none(),
        None => false,
    }
}

/// 判断某个目录名是否整条跳过。
fn should_skip_dir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    // 盘符根下的 `$` 目录基本都是系统自建区（回收站、卷影副本等）。
    if lower.starts_with('$') {
        return true;
    }
    BLOCKED_DIR_NAMES.contains(&lower.as_str())
}

/// 判断路径是否位于「绝对不该扫」的顶层位置。
///
/// 除了按目录名过滤，还要挡住「盘符根目录下就是 Windows / Program Files」这种情况 ——
/// 上面按名字已经挡了，这里再按完整路径挡一次，防止有人把目录改名绕过。
fn is_blocked_path(path: &Path) -> bool {
    let text = path.to_string_lossy().to_ascii_lowercase();
    text.contains("\\windows\\")
        || text.ends_with("\\windows")
        || text.contains("\\program files\\")
        || text.ends_with("\\program files")
        || text.contains("\\program files (x86)\\")
        || text.ends_with("\\program files (x86)")
        || text.contains("\\programdata\\")
        || text.ends_with("\\programdata")
        // C:\Users\Default 是新建用户时复制的那份模板，不是谁的个人文件。
        // 把里面的壁纸和文档搬走，下次新建账户就会缺东西。
        || text.contains("\\users\\default\\")
        || text.ends_with("\\users\\default")
}

/// 明细条数上限。全盘扫出几万条塞爆界面没有意义，用户只想知道「都跳过了哪些地方」。
const PROTECTED_ITEM_LIMIT: usize = 200;

/// 前几层把子目录交给 rayon 分叉，再深就退回单线程。
///
/// 【为什么不是一开始就并行】
/// 目录树是斜的：`C:\` 下有一个 `Users`，`Users` 下有一个用户名目录，真正的几万个
/// 目录全压在下面。只在最深一层分叉等于没分 —— 那时已经只剩一条链在跑了。
/// 分到 3 层才能把「一个子目录吃掉绝大部分开销」摊平。
const SCAN_FORK_DEPTH: usize = 3;

/// 一次扫描的只读上下文。并行分支各自持一份不可变借用，不共享可变状态。
struct ScanCtx<'a> {
    kinds: &'a [MovableKind],
}

/// 一棵子树的扫描结果。
///
/// 【为什么每个子树各攒一份再合并】
/// 并行时多个线程同时在扫，共用 `&mut MovableScanResult` 就得加锁 —— 每计一个数都
/// 抢一把锁，比单线程还慢。各攒各的、最后合并一次，锁都不需要。
#[derive(Default)]
struct PartialScan {
    files: Vec<MovableFile>,
    scanned_dirs: u64,
    skipped_dirs: u64,
    protected_dirs: u64,
    protected_items: Vec<ProtectedRoot>,
}

impl PartialScan {
    /// 合并一棵子树的成果。明细仍受同一个上限约束，否则分叉越多超得越离谱。
    fn merge(&mut self, other: PartialScan) {
        self.files.extend(other.files);
        self.scanned_dirs += other.scanned_dirs;
        self.skipped_dirs += other.skipped_dirs;
        self.protected_dirs += other.protected_dirs;
        for item in other.protected_items {
            if self.protected_items.len() >= PROTECTED_ITEM_LIMIT {
                break;
            }
            self.protected_items.push(item);
        }
    }

}

/// 一个目录该不该往里走。
enum DirVerdict {
    /// 正常目录，继续往下扫。
    Descend,
    /// 系统目录这类，静静地跳过，不打扰用户。
    Skip,
}

/// 判断一个目录要不要往里走。
///
/// 【顺序不能改】先挡「读一次目录名就能判断」的，最后才做「要读目录内容」的判断：
/// 全盘扫描时前者要跑几万次，后者只跑几百次。
fn judge_dir(path: &Path, _ctx: &ScanCtx) -> DirVerdict {
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    if should_skip_dir(&name) {
        return DirVerdict::Skip;
    }
    if is_blocked_path(path) {
        return DirVerdict::Skip;
    }
    if is_vendor_root_dir(path) {
        return DirVerdict::Skip;
    }
    // 【不再跳过「程序自己的地盘」】
    //
    // 以前这里会跳过三处：注册表登记的安装目录、盘符根下的绿色版程序目录、
    // 名字叫 assets/movies 的素材目录。理由是「搬走游戏 CG 游戏就播不出来」。
    //
    // 但搬家跟删除不是一回事：整块搬会在原位置留联接，程序按原路径照旧读得到；
    // 单文件搬每一步都记账，随时能搬回。用户自己决定要不要为了腾空间接受变慢，
    // 不该由扫描器替他挡掉一整个目录、连看都看不到。
    //
    // 真正必须挡的只有「搬了机器起不来」的：系统目录、Program Files 根这一层，
    // 那些在上面几个判断里已经拦住了。
    DirVerdict::Descend
}

/// 把一个文件转成可搬条目。不是目标类型的文件返回 `None`。
fn collect_file(path: &Path, meta: &fs::Metadata, kinds: &[MovableKind]) -> Option<MovableFile> {
    let extension = path.extension().and_then(|value| value.to_str())?;
    let kind = classify_extension(extension)?;
    if !kinds.contains(&kind) {
        return None;
    }
    // 云盘占位文件（OneDrive 等）本地没有实体数据，搬它等于触发一次云端下载，
    // 还会把用户的在线文件状态搞乱。这里直接不列为可搬项。
    if crate::scanner::big_files::has_cloud_placeholder_attributes(file_attributes(meta)) {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let text = path.to_string_lossy().to_string();
    Some(MovableFile {
        path: text.clone(),
        size: meta.len(),
        modified,
        kind,
        ext: extension.to_ascii_lowercase(),
        // 沿用大文件页那套 1-5 的判定，界面上的风险标签不用再造一套规则。
        risk_level: crate::scanner::big_files::compute_file_risk_level(&text) as u32,
    })
}

/// 扫一棵子树。`depth` 与原先 walkdir 的 `entry.depth()` 同义：盘符根是 0。
fn walk_directory(dir: &Path, depth: usize, ctx: &ScanCtx) -> PartialScan {
    let mut partial = PartialScan::default();
    if is_cancelled() {
        return partial;
    }
    // 权限不足 / 目录刚被删掉：原实现同样静默跳过，不中断整次扫描。
    let Ok(read_dir) = fs::read_dir(dir) else {
        return partial;
    };
    // 目录项只列一次。原先「判断是不是软件数据目录」又单独 read_dir 了一遍，
    // 等于每个目录被读两次 —— 全盘扫描的耗时几乎全在这一次多出来的系统调用上。
    let entries: Vec<fs::DirEntry> = read_dir.filter_map(|item| item.ok()).collect();

    // 【不再整块跳过「软件数据目录」】
    //
    // 以前这里看到目录根部躺着 .db 就整支不进，理由是「图片视频是软件按索引取用的，
    // 搬走软件里就变红叉」。但用户的判断标准更直接：不会让程序坏就该允许搬。
    // 目录分支搬完会在原位置留联接，程序按原索引照旧读得到；文件分支每一步都记账，
    // 随时能搬回。慢一点是他自己选的盘，可以接受。
    //
    // 真正的硬拦留给注册表登记的安装目录（`protect` 模块），那里才是搬了会起不来的。

    partial.scanned_dirs += 1;
    let mut subdirectories: Vec<PathBuf> = Vec::new();
    for entry in entries {
        if is_cancelled() {
            return partial;
        }
        // file_type() 与 metadata() 都用 DirEntry 自带的：Windows 的 read_dir 已经把
        // 文件属性一起返回了，这两个调用不出系统调用。原先每个条目都单独发一次
        // symlink_metadata，全盘十几万个条目就是十几万次 —— 那才是扫描慢的真原因。
        //
        // 联接必须跳过：一旦顺着走会到另一个盘上去，界面上就成了「C 盘里扫出 D 盘的文件」。
        // 读不到类型时按「是重解析点」处理，宁可跳过也不要冒险进去。
        let Ok(file_type) = entry.file_type() else {
            partial.skipped_dirs += 1;
            continue;
        };
        if file_type.is_symlink() {
            partial.skipped_dirs += 1;
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            match judge_dir(&path, ctx) {
                DirVerdict::Descend => subdirectories.push(path),
                DirVerdict::Skip => partial.skipped_dirs += 1,
            }
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if let Some(file) = collect_file(&path, &meta, ctx.kinds) {
            partial.files.push(file);
        }
    }

    // 只有前几层才分叉：再深就退回单线程，避免小目录派生出大量空任务。
    let child_partials: Vec<PartialScan> = if depth < SCAN_FORK_DEPTH && subdirectories.len() > 1 {
        subdirectories
            .par_iter()
            .map(|child| walk_directory(child, depth + 1, ctx))
            .collect()
    } else {
        subdirectories
            .iter()
            .map(|child| walk_directory(child, depth + 1, ctx))
            .collect()
    };
    for child in child_partials {
        partial.merge(child);
    }
    partial
}

/// 扫描一个盘里所有可以搬走的个人文件。
pub fn scan_movable_files(
    drive_letter: &str,
    kinds: &[MovableKind],
) -> Result<MovableScanResult, String> {
    let started = Instant::now();
    let drive = crate::mover::plan::normalize_drive_letter(drive_letter)?;
    let root = PathBuf::from(format!("{}{}", drive, std::path::MAIN_SEPARATOR));
    if !root.is_dir() {
        return Err(format!("{} 盘不存在或无法访问", drive));
    }

    let ctx = ScanCtx { kinds };

    let partial = walk_directory(&root, 0, &ctx);

    // 按体积降序 —— 用户最关心的永远是「哪些最占地方」。
    let mut collected = partial.files;
    collected.sort_by(|left, right| right.size.cmp(&left.size));

    let result = MovableScanResult {
        total_files: collected.len(),
        total_size: collected.iter().map(|file| file.size).sum(),
        by_kind: summarize_by_kind(&collected),
        files: collected,
        scanned_dirs: partial.scanned_dirs,
        elapsed_ms: started.elapsed().as_millis() as u64,
        skipped_dirs: partial.skipped_dirs,
        protected_dirs: partial.protected_dirs,
        protected_items: partial.protected_items,
    };
    Ok(result)
}

/// 按大类汇总数量与体积。
fn summarize_by_kind(files: &[MovableFile]) -> Vec<MovableKindSummary> {
    let mut summaries: Vec<MovableKindSummary> = Vec::new();
    for kind in [MovableKind::Document, MovableKind::Photo, MovableKind::Video] {
        let matched: Vec<&MovableFile> = files.iter().filter(|file| file.kind == kind).collect();
        if matched.is_empty() {
            continue;
        }
        summaries.push(MovableKindSummary {
            kind,
            files: matched.len(),
            size: matched.iter().map(|file| file.size).sum(),
        });
    }
    summaries
}

#[cfg(windows)]
fn file_attributes(metadata: &fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes()
}

#[cfg(not(windows))]
fn file_attributes(_metadata: &fs::Metadata) -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_extensions() {
        assert_eq!(classify_extension("DOCX"), Some(MovableKind::Document));
        assert_eq!(classify_extension("pdf"), Some(MovableKind::Document));
        assert_eq!(classify_extension("HEIC"), Some(MovableKind::Photo));
        assert_eq!(classify_extension("mp4"), Some(MovableKind::Video));
        assert_eq!(classify_extension("exe"), None);
        assert_eq!(classify_extension("dll"), None);
    }

    /// 手动跑的计时对比，不参与常规测试：`cargo test --lib scan_timing -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn scan_timing() {
        let kinds = MovableKind::parse_list(&[]);
        let result = scan_movable_files("C:", &kinds).expect("扫描 C 盘");
        println!(
            "SCAN_TIMING elapsed_ms={} files={} dirs={} size={}",
            result.elapsed_ms, result.total_files, result.scanned_dirs, result.total_size
        );
    }

    #[test]
    fn blocks_system_directories() {
        assert!(should_skip_dir("Windows"));
        assert!(should_skip_dir("Program Files"));
        assert!(should_skip_dir("$Recycle.Bin"));
        assert!(should_skip_dir("node_modules"));
        assert!(!should_skip_dir("Documents"));
        assert!(!should_skip_dir("Pictures"));
    }

    #[test]
    fn appdata_is_never_treated_as_personal_files() {
        // AppData 里放的是软件自己的数据。搬文件那条路是「复制 + 删源」，
        // 把里面的聊天缓存、WPS 备份搬走，软件下次就找不到自己的东西了。
        assert!(should_skip_dir("AppData"));
        assert!(should_skip_dir("appdata"));
        // 只是叫得像的不该被误伤。
        assert!(!should_skip_dir("MyAppData"));
        assert!(!should_skip_dir("AppDataBackup"));
    }

    #[test]
    fn only_drive_root_oem_is_skipped() {
        assert!(is_vendor_root_dir(Path::new("C:\\OEM")));
        assert!(is_vendor_root_dir(Path::new("C:\\oem")));
        // 用户自己在别处建的 OEM 文件夹要照常扫描。
        assert!(!is_vendor_root_dir(Path::new("C:\\Users\\TestUser\\OEM")));
        assert!(!is_vendor_root_dir(Path::new("C:\\OEM\\Preload")));
        assert!(!is_vendor_root_dir(Path::new("C:\\Documents")));
    }

    #[test]
    fn template_profile_is_not_personal_files() {
        // C:\Users\Default 是新建账户时复制的模板，里面没有「用户的文件」。
        assert!(is_blocked_path(Path::new("C:\\Users\\Default\\Pictures")));
        assert!(is_blocked_path(Path::new("C:\\Users\\Default")));
        // 真实用户目录必须照常扫描。
        assert!(!is_blocked_path(Path::new("C:\\Users\\TestUser\\Pictures")));
        assert!(!is_blocked_path(Path::new("C:\\Users\\TestUser")));
    }

    /// 分叉并行之后最容易出的错是「漏了」或「算重了」：合并子树时漏掉一棵，
    /// 或者两个分支扫到同一批文件。这里造一棵比分叉深度更深的树，逐层放文件，
    /// 断言总数正好等于放进去的个数 —— 漏一个、重一个都会失败。
    #[test]
    fn parallel_walk_counts_every_file_once() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("scan-test-tmp")
            .join("parallel");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("建测试根目录");

        // 造 5 层、每层 3 个分支，每个分支塞一个 .jpg。总数 3+9+27+81+243 = 363。
        let mut current: Vec<std::path::PathBuf> = vec![root.clone()];
        let mut expected = 0usize;
        for level in 0..5 {
            let mut next = Vec::new();
            for (index, dir) in current.iter().enumerate() {
                for branch in 0..3 {
                    let child = dir.join(format!("n{}-{}-{}", level, index, branch));
                    std::fs::create_dir_all(&child).expect("建子目录");
                    std::fs::write(child.join("photo.jpg"), vec![7u8; 16]).expect("写文件");
                    expected += 1;
                    next.push(child);
                }
            }
            current = next;
        }

        let kinds = MovableKind::parse_list(&[]);
        let ctx = ScanCtx { kinds: &kinds };
        let partial = walk_directory(&root, 0, &ctx);

        assert_eq!(partial.files.len(), expected, "文件数必须一个不差");
        // 目录数也要对上：根 + 每层的全部子目录。
        assert_eq!(partial.scanned_dirs as usize, 1 + 3 + 9 + 27 + 81 + 243);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_list_defaults_to_all() {
        let parsed = MovableKind::parse_list(&[]);
        assert_eq!(parsed.len(), 3);
        let parsed = MovableKind::parse_list(&["photo".to_string(), "photo".to_string()]);
        assert_eq!(parsed, vec![MovableKind::Photo]);
    }
}
