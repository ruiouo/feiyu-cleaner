// ============================================================================
// 磁盘单元扫描器 —— 把「一整个东西」聚合成可整块删除的单元
//
// 大文件扫描只会报「最大的 50 个文件」，普通用户看不懂也不敢删。深度清理要的是
// 「D:\Games\某某游戏 一共 38GB、1.2 万个文件」这种能整块勾掉的单元 ——
// 这里要解决的不是找最大的文件，而是**按目录把文件归拢成用户心里那个「软件/游戏」**。
//
// 主力走 MFT：一次顺序读完整张 $MFT 就同时拿到名字、父子、大小，比递归 stat 快两个
// 数量级；没有管理员权限或不是 NTFS 时退回 WalkDir，判定语义与 MFT 路径共用同一套
// 纯函数，避免两条路径给出不一样的清单。
// ============================================================================

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use serde::Serialize;
use tauri::{Emitter, Window};

#[cfg(target_os = "windows")]
use std::time::Instant;

/// 单元体积门槛：子树小于这个体积的目录不单独成单元。
///
/// 200MB 是按「普通用户会在意的清理量级」定的：再小就会产出几百上千条，
/// 用户在海量条目里反而找不到真正想删的那几十 GB。
///
/// 【用户目录例外，见 UNIT_SIZE_THRESHOLD_USER_DATA】
pub(crate) const UNIT_SIZE_THRESHOLD: u64 = 200 * 1024 * 1024;

/// 用户资料（`\Users\<名>\...`）的体积门槛。
///
/// 【为什么用户资料要单独低一档】
/// 这个人自己的文档、照片、录屏，按体积本来就小：一整年的照片可能才几十 MB，
/// 一个作业文件夹几百 KB。用软件的 200MB 去卡，结果是他打开深度清理，
/// 「照片和文档」一栏永远是空的 —— 扫描器没漏，是门槛把所有东西都滤掉了。
///
/// 定在 20MB：既能滤掉随手建的空白文件夹和几张小截图，又不会把真正的内容挡在门外。
/// 只对 userdata 生效，软件和游戏照旧按 200MB，免得列表里冒出上千个碎软件目录。
pub(crate) const UNIT_SIZE_THRESHOLD_USER_DATA: u64 = 20 * 1024 * 1024;

/// 个人文件夹（文档 / 桌面 / 下载 / 图片 / 视频 / 音乐）里的子目录门槛。
///
/// 【为什么要比 20MB 还低】
/// 这六个文件夹就是用户自己放东西的地方，一个作业包、一份合同、一组截图都可能
/// 只有几 MB。按 20MB 卡，剩下能看见的只有最大的那几坨，用户仍然觉得「我的文档
/// 没被扫出来」。5MB 足够滤掉空目录和零散小文件，又不至于把他的东西挡在外面。
///
/// 只对这几个位置生效：AppData 也是 userdata，但那是软件的私有数据，
/// 放进几百个碎目录只会把缓存栏淹掉，所以 AppData 仍按 200MB。
pub(crate) const UNIT_SIZE_THRESHOLD_PERSONAL: u64 = 5 * 1024 * 1024;

/// 用户自己整理资料的六个位置（`\Users\<名>\` 下一层）。
const PERSONAL_DATA_DIRS: &[&str] = &[
    "documents",
    "desktop",
    "downloads",
    "pictures",
    "videos",
    "music",
    "saved games",
    "onedrive",
];

/// 单元根最深的层级（相对盘符根的路径段数）。
/// 再深就只是软件内部的子目录，删掉它等于破坏软件，不是「卸载一整个东西」。
const MAX_UNIT_DEPTH: usize = 6;

/// MFT 里盘符根目录的固定记录号（元数据记录 5 是根目录 "."）。
#[cfg(target_os = "windows")]
const DRIVE_ROOT_MFT_ID: u64 = 5;

const CANCELLED_MESSAGE: &str = "扫描已取消";
// 进度限流由各引擎自己负责：walkdir 路径是「每 200ms 一次」，MFT 路径是
// `mft_core` 内部每涨够 10 万条回调一次。这里不再维护全局步长常量 ——
// 之前那个 `% 100_000 == 0` 的过滤在 MFT 路径上几乎永不命中，等于把进度吞掉了。

// ============================================================================
// 输出结构
// ============================================================================

/// 一个可整块删除的单元（一个游戏 / 一个软件 / 一堆用户数据 / 一个散文件）。
#[derive(Debug, Clone, Serialize)]
pub struct DiskUnit {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub file_count: u64,
    /// 子树里最近的修改时间（Unix 秒）；空目录没有时间可报。
    pub modified: Option<i64>,
    /// 固定取值：program / game / userdata / system / other / loose_file / link
    pub unit_kind: String,
    /// 1 安全 / 3 普通 / 4 可删但不建议 / 5 系统关键
    pub risk_level: u8,
    /// 占用最大的 3 个扩展名（不含点），前端显示「主要是 .mp4 / .png」
    pub top_extensions: Vec<(String, u64)>,
    /// 注册表里登记的软件名；对不上任何软件时为空，前端退回用 name 显示
    pub display_name: Option<String>,
    /// 软件图标，`data:image/png;base64,...`；取不到时为空
    pub icon: Option<String>,
    /// 这一项其实是个目录联接，内容实体在别处；值是联接指向的路径。
    ///
    /// 【为什么要单独标出来】
    /// 腾讯电脑管家、360 搬家会把「我的文档/微信聊天记录」整块挪到别的盘，
    /// 只在原位留一个联接。以前扫描器当它不存在，用户看到的就是「我十几个 G 的
    /// 照片和文档根本没被扫到」。现在把这一行报出来，并写清实体在哪个盘，
    /// 用户才知道东西没丢，只是不在 C 盘了。
    ///
    /// 带这个字段的项一律不许删：删掉联接不会释放任何空间，还会让程序找不到数据。
    #[serde(default)]
    pub link_target: Option<String>,
}

/// 磁盘单元扫描进度，字段语义对齐大文件扫描的进度事件。
#[derive(Debug, Clone, Serialize)]
pub struct DiskUnitScanProgress {
    pub stage: String,
    pub drive_letter: String,
    pub message: String,
    pub processed: u64,
    pub unit_count: usize,
    /// 扫描引擎标识: "mft" / "walkdir"
    pub backend: String,
    pub elapsed_ms: u64,
}

/// 「Windows 系统」单元的异步体积补算结果。
///
/// 【为什么单独一个事件】
/// 统计 Windows 整棵树的体积要 9~16 秒（18 万文件）。放在扫描主流程里会让用户
/// 白等，所以改成先出结果、后台补算。前端收到这个事件后按 `path` 找到对应那一项，
/// 把体积和文件数替换上去即可。
#[derive(Debug, Clone, Serialize)]
pub struct WindowsVolumeBackfill {
    /// 固定是 `<盘符>:\Windows`，前端用它定位是哪一项
    pub path: String,
    pub size: u64,
    pub file_count: u64,
    pub modified: Option<i64>,
}

/// 事件名：Windows 单元体积补算完成。
pub const WINDOWS_VOLUME_BACKFILL_EVENT: &str = "disk-unit-scan:windows-volume";

// ============================================================================
// 取消标志
// ============================================================================

static DISK_UNIT_SCAN_CANCELLED: AtomicBool = AtomicBool::new(false);

/// 重置取消标志（每次扫描开始前调用）。
pub fn reset_cancelled() {
    DISK_UNIT_SCAN_CANCELLED.store(false, AtomicOrdering::SeqCst);
}

/// 设置取消标志。
pub fn cancel() {
    log::info!("收到取消磁盘单元扫描请求");
    DISK_UNIT_SCAN_CANCELLED.store(true, AtomicOrdering::SeqCst);
}

fn is_cancelled() -> bool {
    DISK_UNIT_SCAN_CANCELLED.load(AtomicOrdering::SeqCst)
}

// ============================================================================
// 单元类型与路径语义（纯逻辑，可脱离磁盘单测）
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitKind {
    Program,
    Game,
    UserData,
    System,
    Other,
    LooseFile,
    /// 目录联接：东西实体已经搬到别的盘，原位只剩一条链接。
    Link,
}

impl UnitKind {
    fn as_str(self) -> &'static str {
        match self {
            UnitKind::Program => "program",
            UnitKind::Game => "game",
            UnitKind::UserData => "userdata",
            UnitKind::System => "system",
            UnitKind::Other => "other",
            UnitKind::LooseFile => "loose_file",
            UnitKind::Link => "link",
        }
    }
}

/// 一条路径（相对盘符根、按段给出）的判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RootDecision {
    /// 这一层就是「一整个东西」
    Root(UnitKind),
    /// 不是单元根，继续看它的子目录
    NotRoot,
    /// 整个子树都不该出现在清理列表里
    Skip,
}

/// 任何层级都要跳过的目录：回收站和系统卷信息里全是不可解释的碎片。
const SKIP_ANYWHERE: &[&str] = &["$recycle.bin", "system volume information"];

/// 「命中这个前缀，整棵子树都跳过」的规则；`"*"` 表示这一层接受任意名字。
///
/// 和 `SKIP_ANYWHERE` 的区别：那种是「哪里出现都跳」，这里是「只在这个位置跳」。
/// 比如 `D:\Temp` 是用户自己建的目录，不该跳；只有 `AppData\Local\Temp` 才是
/// 清垃圾模块的地盘，在深度清理里重复列出来只会让用户困惑。
const SKIP_PREFIXES: &[&[&str]] = &[
    // 临时文件归「清垃圾」管，这里列出来等于同一堆文件报两遍
    &["users", "*", "appdata", "*", "temp"],
    // Defender、Store 等系统组件的家；报成普通软件会诱导用户点删
    &["programdata", "microsoft"],
];

/// 「纯容器」目录：本身是抽屉，抽屉里的东西才是用户要删的单元。
///
/// 用户目录（Documents / Downloads）和游戏平台库（steamapps / common）都是这个形状：
/// 把 `\Users\TestUser\Documents` 整块报给用户没有意义，`...\Documents\某个项目` 才有意义。
const CONTAINER_DIRS: &[&str] = &[
    // 用户目录里的分类抽屉
    "documents",
    "desktop",
    "downloads",
    "pictures",
    "videos",
    "music",
    "appdata",
    "local",
    "roaming",
    "locallow",
    // 绿色软件的落脚点：`AppData\\Local\\Programs` 自己是个抽屉，
    // 里面每个软件目录才是单元。不列它的话整个 Programs 会被当成
    // 一个 11GB 的「用户数据」，里面的软件一个都看不见。
    "programs",
    // 游戏平台库：真正的游戏在 common / 游戏名下面
    "steamlibrary",
    "steamapps",
    "common",
    "steam",
    "games",
    "game",
    "游戏",
    "epic games",
    "epicgames",
    "wegame",
    "wegameapps",
    "gog games",
    "ubisoft",
    "origin games",
    "battle.net",
];

/// 出现这些路径段就说明目录里装的是游戏（用于 unit_kind 归类，不影响切分）。
const GAME_SEGMENTS: &[&str] = &[
    "steamapps",
    "common",
    "steamlibrary",
    "steam",
    "games",
    "game",
    "游戏",
    "epic games",
    "epicgames",
    "wegame",
    "wegameapps",
    "gog games",
    "ubisoft",
    "origin games",
    "battle.net",
];

/// 盘符根下的关键系统文件：它们各自成单元，但绝不能被当成「可删的散文件」。
///
/// `pub(crate)` 是因为搬家那边也要用它拦「盘符根下的系统文件」—— 两处必须同一份
/// 名单，否则深度清理锁着、搬家却放行，用户就会把 swapfile 搬走。见 `mover::units`。
pub(crate) const CRITICAL_ROOT_FILES: &[&str] = &[
    "pagefile.sys",
    "hiberfil.sys",
    "swapfile.sys",
    "ntoskrnl.exe",
    "bootmgr",
];

/// 这个路径是不是「盘符根下的系统关键文件」。
///
/// 同时要求「只有盘符 + 文件名一段」且文件名在名单里：`D:\backup\pagefile.sys`
/// 只是名字像的普通副本，不能锁。
pub(crate) fn is_critical_root_file(path: &str) -> bool {
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    if !is_at_drive_root(&normalized) {
        return false;
    }
    let name = Path::new(&normalized)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    CRITICAL_ROOT_FILES.contains(&name)
}

fn is_container_dir(name: &str) -> bool {
    CONTAINER_DIRS
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

/// 「公共抽屉」：Program Files / ProgramData 下这些目录本身永远不是单元。
///
/// 它们装的是多家软件共用的运行时和安装包缓存（`Microsoft` 下面同时住着
/// Edge、WebView2、VS 安装器；`Windows Kits` 是 SDK；`Package Cache` 是安装包副本）。
/// 把它们整块报给用户，用户既不知道那是什么，也不敢删。
const SHARED_CONTAINER_DIRS: &[&str] = &[
    "common files",
    "windows kits",
    "package cache",
    "microsoft shared",
    "reference assemblies",
    "modifiablewindowsapps",
    "windowsapps",
    "installshield installation information",
    "microsoft",
    "dotnet",
    "msbuild",
];

fn is_shared_container_dir(name: &str) -> bool {
    SHARED_CONTAINER_DIRS
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

/// 把路径段拼成「小写 + 反斜杠」的字符串，与注册表登记的安装目录保持同一口径。
///
/// 判重和比较都用这一个函数，避免两处各拼一次、拼法不一致导致永远匹配不上。
fn join_lower_segments(segments: &[String]) -> String {
    segments
        .iter()
        .map(|segment| segment.to_ascii_lowercase())
        .collect::<Vec<String>>()
        .join("\\")
}

/// 路径是不是 `AppData\Local\Programs\<软件>` 这种「用户级程序安装位置」。
///
/// Windows 给按装即用的软件留了这个固定抽屉，VS Code、DeepSeek 这类都装在里面。
/// 只按「首段是 users」判成用户资料的话，这些软件会跑到大文件栏，用户找软件时
/// 看不到，还以为没扫出来。注册表没登记的程序也要靠这条兜底认出来。
fn is_user_level_program_dir(segments: &[String]) -> bool {
    if segments.len() < 5 {
        return false;
    }
    // `programs` 必须是程序的上一级，也就是整段路径的倒数第二段
    let container = segments.len() - 2;
    if !segments[container].eq_ignore_ascii_case("programs") {
        return false;
    }
    segments[..container]
        .iter()
        .any(|segment| segment.eq_ignore_ascii_case("appdata"))
}

/// 注册表里登记的安装目录集合，用来判断「这一层是不是某个软件自己的家」。
///
/// 光看目录名判断不了 `Program Files\Tencent\WeGame` 该切到 `Tencent` 还是
/// `WeGame`：只有注册表知道软件到底装在哪一层。
///
/// 【为什么分成两个集合】
/// 判定要对「整盘每个目录 × 每一层」都跑一遍，原来 `contains` / `has_below`
/// 都用 `Vec<String>` 线性扫（几百条）。C 盘 13 万目录 × 3.5 层 × 几百次比较
/// 就是上千万次字符串比较 —— 实测管理员模式整盘 2 分钟，几乎全耗在这里。
/// 换 HashSet 之后这两个判断都是 O(1)（`has_below` 变成「查前缀集合」）。
#[cfg(target_os = "windows")]
#[derive(Clone)]
pub(crate) struct AppRoots {
    /// 全部小写、去尾斜杠的安装目录
    lower: std::collections::HashSet<String>,
    /// 由上面派生的「每一个中间前缀」，形如 `program files`、`program files\tencent`。
    ///
    /// 用来回答 `has_below`：如果 `X` 在这个集合里，说明某条登记路径比 `X` 更深。
    /// 直接查集合是 O(1)；等价于原来的「有没有哪条登记以 `X\` 开头」，
    /// **语义严格相同**，因为每一条登记路径的每一级前缀都被逐个放进来了。
    prefixes: std::collections::HashSet<String>,
}

#[cfg(target_os = "windows")]
impl AppRoots {
    fn contains(&self, lower: &str) -> bool {
        self.lower.contains(lower)
    }

    /// 这个目录底下是否还登记着更深的软件安装目录。
    ///
    /// 是的话说明当前这一层只是「厂商抽屉」，真正的软件在下面，
    /// 例如 `Program Files\Tencent` 底下有 `Tencent\WeGame`。
    ///
    /// 【为什么查 prefixes 而不是字符串 starts_with】
    /// 原实现是 `known.starts_with(&format!("{}\\", lower))`：每次都要拼一个字符串
    /// 再线性扫全部登记。改成「预先展开所有前缀」后，这里只剩一次哈希查找。
    /// 前缀集合是构建时一次算好的，摊到每次判定的成本是 0。
    fn has_below(&self, lower: &str) -> bool {
        self.prefixes.contains(lower)
    }

    /// 把注册表里的安装目录转成「相对盘符根」的形式。
    ///
    /// 注册表写的是 `C:\Program Files\Tencent\WeGame`，而切分逻辑手里的
    /// 只有 `["Program Files", "Tencent", "WeGame"]`，两边必须先把盘符剥掉
    /// 才能比较 —— 否则任何一条都匹配不上，等于没接。
    fn from_index(index: &super::app_index::AppIndex) -> Self {
        Self::from_locations(index.location_paths())
    }

    /// 从「可能带盘符」的路径列表构建。
    ///
    /// 单测也走这条：构造一棵确定的登记集，判定结果才可复现。
    fn from_locations(locations: Vec<String>) -> Self {
        let mut lower: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut prefixes: std::collections::HashSet<String> = std::collections::HashSet::new();
        for location in locations {
            let stripped = strip_drive_prefix(&location);
            if stripped.is_empty() {
                continue;
            }
            // 每一条登记路径的每一级前缀都要进 prefixes：
            // `a\b\c` → `a`、`a\b`。这样 `has_below("a\b")` 才为真，
            // 恰好对应原先「有没有登记以 `a\b\` 开头」。
            let mut cursor = 0usize;
            while let Some(offset) = stripped[cursor..].find('\\') {
                let boundary = cursor + offset;
                prefixes.insert(stripped[..boundary].to_string());
                cursor = boundary + 1;
            }
            lower.insert(stripped);
        }
        Self { lower, prefixes }
    }
}

/// 去掉 `c:` 这样的盘符前缀并统一分隔符，得到相对盘符根的路径。
#[cfg(target_os = "windows")]
fn strip_drive_prefix(lower: &str) -> String {
    let normalized = lower.replace('/', "\\");
    let without_drive = if normalized.len() >= 2 && normalized.as_bytes()[1] == b':' {
        &normalized[2..]
    } else {
        normalized.as_str()
    };
    without_drive
        .trim_matches('\\')
        .to_string()
}

fn is_game_segment(name: &str) -> bool {
    GAME_SEGMENTS
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
        // 中文名游戏目录常常是「某个游戏名」，只要带「游戏」二字基本不会误判
        || name.contains("游戏")
}

/// 路径是否落在某条 `SKIP_PREFIXES` 的前缀里；命中即整棵子树跳过。
///
/// 只比前缀，所以 `AppData\Local\Temp\某缓存目录` 也会一并跳掉 —— 临时目录下的
/// 子目录名千奇百怪（Chrome 的 profile、各种安装包的临时解压），逐个放行等于没跳。
fn hits_skip_prefix(segments: &[String]) -> bool {
    SKIP_PREFIXES.iter().any(|pattern| {
        if segments.len() < pattern.len() {
            return false;
        }
        pattern.iter().enumerate().all(|(index, expected)| {
            *expected == "*" || segments[index].eq_ignore_ascii_case(expected)
        })
    })
}

/// 判定一条路径（相对盘符根、按段给出）是不是单元根。
///
/// 规则按产品语义分层，顺序不能换：
/// 1. 回收站 / 系统卷信息：整棵子树跳过；
/// 2. `SKIP_PREFIXES` 命中的前缀（`AppData\*\Temp`、`ProgramData\Microsoft`）：整棵子树跳过；
/// 3. `Windows`：整体只算一个「系统」单元，内部不再拆分（winsxs 等自然被挡在外面）；
/// 4. `Program Files` / `Program Files (x86)` / `ProgramData`：按里面的一级子目录切；
/// 5. `Users`：整份用户配置不能当单元，要钻到「文档 / 下载 / 某个项目文件夹」这一层；
/// 6. 其他盘符根目录：默认按第二层切；如果上一级还是纯容器（游戏库），继续往下钻。
///
/// 「纯容器」是这条规则的核心：`D:\Games` 是抽屉，`D:\Games\某某游戏` 才是单元。
///
/// 【保留但当前无调用方】生产路径都走 `unit_root_decision_with`（要带注册表信息）；
/// 这一层是为了让 11 条纯名字判定的单测和以后不需要注册表的场景还能直接调用。
#[cfg_attr(not(test), allow(dead_code))]
fn unit_root_decision(segments: &[String]) -> RootDecision {
    unit_root_decision_with(segments, None)
}

/// 带注册表信息的单元根判定。
///
/// 和不带注册表的版本只差 `Program Files` 那一条：光看名字只能猜「第二层就是软件」，
/// 但真实安装布局五花八门 —— `Program Files\Tencent\WeGame`、`Program Files (x86)\
/// Microsoft Visual Studio\2022\BuildTools` 都在三层以下。有了注册表登记的安装目录，
/// 就能确定「哪一层是软件自己的家」，既不漏扫，也不会把厂商抽屉当软件。
fn unit_root_decision_with(segments: &[String], apps: Option<&AppRoots>) -> RootDecision {
    if segments.is_empty() {
        return RootDecision::Skip;
    }
    if segments
        .iter()
        .any(|segment| SKIP_ANYWHERE.iter().any(|skip| segment.eq_ignore_ascii_case(skip)))
    {
        return RootDecision::Skip;
    }
    if hits_skip_prefix(segments) {
        return RootDecision::Skip;
    }
    // `\Users\Default` 是新建账户时照着复制的一份模板，不是谁的个人资料。
    // 把它列进「照片和文档」，用户会以为那里有自己的照片，其实删了下次新建账户就缺东西。
    // 同样处理 `Default User`（另一个指向它的别名）。
    if segments.len() >= 3
        && segments[0].eq_ignore_ascii_case("users")
        && (segments[1].eq_ignore_ascii_case("default")
            || segments[1].eq_ignore_ascii_case("default user"))
    {
        return RootDecision::Skip;
    }

    let first = segments[0].as_str();
    if first.eq_ignore_ascii_case("windows") {
        return if segments.len() == 1 {
            RootDecision::Root(UnitKind::System)
        } else {
            RootDecision::Skip
        };
    }
    if first.eq_ignore_ascii_case("program files")
        || first.eq_ignore_ascii_case("program files (x86)")
        || first.eq_ignore_ascii_case("programdata")
    {
        return program_tree_decision(segments, apps);
    }

    // 用户目录要比其他盘符根多钻一层：`\Users\TestUser` 是一个人的全部资料，不能整块删。
    let anchor = if first.eq_ignore_ascii_case("users") { 2 } else { 1 };
    if segments.len() <= anchor {
        return RootDecision::NotRoot;
    }
    // 注册表点名这里是软件的安装目录，就不能按「用户资料」处理。
    // `AppData\Local\Programs\DeepSeek Harness`、`AppData\Local\Microsoft\WinGet\Packages\…`
    // 这类按装即用的软件把程序装在自己家目录里，判成 userdata 会让它们跑到「大文件」栏，
    // 用户找软件时看不到，还以为没扫出来。
    if let Some(apps) = apps {
        if apps.contains(&join_lower_segments(segments)) {
            return RootDecision::Root(UnitKind::Program);
        }
    }
    // 注册表没登记的也要认：Windows 专门留了 `AppData\Local\Programs` 给按装即用的软件
    if is_user_level_program_dir(segments) {
        return RootDecision::Root(UnitKind::Program);
    }
    // 叶子自己还是抽屉（Documents / steamapps），说明真正的单元在它下面
    if is_container_dir(segments[segments.len() - 1].as_str()) {
        return RootDecision::NotRoot;
    }
    // 从锚点往下到叶子之间的每一级都必须是抽屉，才能确定当前这层就是软件/游戏的根；
    // 否则像 `D:\游戏\某某游戏\bin` 这种内部目录也会被当成独立单元。
    let ancestors_are_containers = segments[anchor..segments.len() - 1]
        .iter()
        .all(|segment| is_container_dir(segment.as_str()));
    if !ancestors_are_containers {
        return RootDecision::NotRoot;
    }

    RootDecision::Root(unit_kind_of(segments))
}

/// `Program Files` / `Program Files (x86)` / `ProgramData` 子树里的判定。
///
/// 三件事按顺序决定：注册表登记的就是软件本身；底下还登记着更深的安装目录说明这层
/// 只是厂商抽屉；公共运行时目录一律不单独列。都排不上才退回「第二层」这个老规则，
/// 这样没写 InstallLocation 的软件仍然能被扫出来。
fn program_tree_decision(segments: &[String], apps: Option<&AppRoots>) -> RootDecision {
    // 整棵树的根自己不是单元
    if segments.len() < 2 {
        return RootDecision::NotRoot;
    }
    // 公共运行时目录：Microsoft / Common Files / Windows Kits / Package Cache …
    if is_shared_container_dir(segments[segments.len() - 1].as_str()) {
        return RootDecision::NotRoot;
    }

    if let Some(apps) = apps {
        // 小写、反斜杠拼接，和注册表那边保持同一口径
        let joined = join_lower_segments(segments);
        // 注册表点名这里是某软件的安装目录：埋多深都算它自己的家。
        // 类型固定给 Program —— 这一层永远是「装好的软件」，Steam / WeGame 这种
        // 名字带平台词的目录不能因此被标成游戏，否则列表里会出现一堆假游戏。
        if apps.contains(&joined) {
            return RootDecision::Root(UnitKind::Program);
        }
        // 底下还登记着更深的安装目录：这一层只是厂商抽屉，别整块报出来
        if apps.has_below(&joined) {
            return RootDecision::NotRoot;
        }
    }

    if segments.len() == 2 {
        return RootDecision::Root(UnitKind::Program);
    }
    RootDecision::NotRoot
}

/// 按路径段判断单元类型。游戏优先于程序：Epic/Steam 的游戏常装在 Program Files 下，
/// 但用户心里它就是「游戏」，删掉它不需要犹豫。
fn unit_kind_of(segments: &[String]) -> UnitKind {
    if segments[0].eq_ignore_ascii_case("windows") {
        return UnitKind::System;
    }
    if segments.iter().any(|segment| is_game_segment(segment)) {
        return UnitKind::Game;
    }
    let first = segments[0].as_str();
    if first.eq_ignore_ascii_case("program files")
        || first.eq_ignore_ascii_case("program files (x86)")
        || first.eq_ignore_ascii_case("programdata")
    {
        return UnitKind::Program;
    }
    if first.eq_ignore_ascii_case("users") {
        return UnitKind::UserData;
    }
    UnitKind::Other
}

/// 单元体积是否达到单独列出的门槛。
///
/// 三档：个人文件夹 5MB、AppData 这类软件私有数据 200MB、软件和游戏 200MB。
///
/// 【为什么不统一降下来】
/// 门槛一降，产出的条目数会跟着涨。个人文件夹里降是值得的（那里的东西本来就小），
/// 可 AppData 底下是成百上千个软件的数据目录，一起降到 5MB 会让缓存栏冒出几百条
/// 几 MB 的碎片，真正占地方的反而被挤到看不见的地方。
fn is_unit_large_enough(size: u64, kind: UnitKind) -> bool {
    if kind == UnitKind::UserData {
        return size >= UNIT_SIZE_THRESHOLD_USER_DATA;
    }
    size >= UNIT_SIZE_THRESHOLD
}

/// 按路径判门槛：个人文件夹里的东西按 5MB 算，其余走 `is_unit_large_enough`。
///
/// 两个扫描路径都要调它，判定必须一致 —— 否则管理员模式和常规模式会给出
/// 两份不一样的清单，用户换个启动方式就以为扫描坏了。
fn passes_size_threshold(path: &str, size: u64, kind: UnitKind) -> bool {
    if kind == UnitKind::UserData && is_under_personal_dir(path) {
        return size >= UNIT_SIZE_THRESHOLD_PERSONAL;
    }
    is_unit_large_enough(size, kind)
}

/// 这个路径是不是落在「用户自己整理资料」的那六个文件夹里。
///
/// 只认 `\Users\<名>\<六个之一>\...` 这个形状：`C:\Users\TestUser\Documents\作业`
/// 算，`C:\Users\TestUser\AppData\Local\腾讯` 不算 —— 后者是软件私有数据，
/// 门槛一降就是几百条碎片。
fn is_under_personal_dir(path: &str) -> bool {
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    let segments: Vec<&str> = normalized.split('\\').filter(|part| !part.is_empty()).collect();
    is_under_personal_segments(&segments)
}

/// 路径段版本：`["c:", "users", "acer", "documents", "作业"]` → true。
///
/// 【为什么 MFT 路径也必须走这个函数】
/// MFT 那边的段数组不含盘符，直接拿路径字符串判会和目录遍历给出不同结果。
/// 统一成「先拼出段数组，再用同一个判断」，两条路才真正一致。
fn is_under_personal_segments(segments: &[&str]) -> bool {
    // 首段必须是 `c:` 这种盘符，否则是 UNC 或相对路径，不在这里处理
    let Some(drive) = segments.first() else {
        return false;
    };
    if !drive.ends_with(':') {
        return false;
    }
    if segments.get(1).copied() != Some("users") {
        return false;
    }
    // 用户名跳过，看他下面第一层是不是那六个之一
    match segments.get(3) {
        Some(dir) => PERSONAL_DATA_DIRS.contains(dir),
        None => false,
    }
}

/// MFT 路径专用的「是否落在个人目录下」判断：段数组**不含盘符**。
///
/// 【为什么不能复用 is_under_personal_segments】
/// 那个函数要求首段是 `c:` 这样的盘符，而 MFT 这边的段数组是从盘符根之下拼出来的
/// （形如 `users\acer\documents`），首段是 `users`。直接传进去会因「首段没盘符」
/// 一律返回 false —— 于是管理员模式下个人目录的门槛会悄悄从 5MB 涨回 20MB，
/// 同一个文档文件夹换个启动方式就扫不出来。这正是「管理员与普通模式必须一致」的坑。
///
/// 形状只认 `users\<名>\<六个之一>`：用户名那段随便什么都行，第三段必须是那六个之一。
fn is_under_personal_dir_segments(segments: &[&str]) -> bool {
    match segments.first() {
        Some(first) if first.eq_ignore_ascii_case("users") => {}
        _ => return false,
    }
    match segments.get(2) {
        Some(dir) => PERSONAL_DATA_DIRS
            .iter()
            .any(|name| dir.eq_ignore_ascii_case(name)),
        None => false,
    }
}

/// 盘符后第一层目录名（已小写）；非盘符路径（UNC、相对路径）返回 None。
///
/// `c:\windows\system32` → `windows`；`c:\` → None；`\\server\share` → None。
///
/// 【为什么必须先剥盘符再判断，不能裸 contains】
/// 裸 `contains("\\windows\\")` 会把 `D:\backup\windows\某目录` 这种普通备份目录
/// 也判成系统目录锁死 —— 用户真想清的东西被拦住，和误删一样招投诉。
/// 只有「盘符后第一层就叫 windows」才等价于「这台机器的系统目录」。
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

/// 文件是否就躺在盘符根下（中间没有任何目录）。
///
/// `c:\pagefile.sys` → true；`d:\backup\pagefile.sys` → false。
/// 用来给 `CRITICAL_ROOT_FILES` 收窄范围：那几个文件名之所以关键，是因为
/// **根目录下**的它们就是系统文件本身；备份目录里同名文件只是一个普通副本。
fn is_at_drive_root(lower: &str) -> bool {
    if lower.len() < 3 {
        return false;
    }
    let rest = lower[2..].trim_start_matches('\\');
    !rest.is_empty() && !rest.contains('\\')
}

/// 单元风险等级。盘符无关：先剥掉盘符再看第一层，插在哪个盘都不影响结论。
///
/// 故意独立实现、不复用 `compute_file_risk_level`：那个函数是按「单个文件」判断的
/// （比如 .mp4 一律低风险），而整个目录的风险要按「删掉这一整块会不会让软件/系统坏」
/// 来判断。两套规则以后由项目负责人统一对齐，这里先各自演进，避免互相绑死。
pub(crate) fn compute_unit_risk_level(path: &str, unit_kind: &str) -> u8 {
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    let root = first_dir(&normalized);

    // 5 — 系统关键。只认「盘符后第一层就是 windows」，或整块就是系统单元。
    // `D:\backup\windows\某目录` 不在其中：它只是名字像，删掉不影响系统。
    if unit_kind == "system" || root == Some("windows") {
        return 5;
    }
    // 联接：原位只剩一个指路牌，实体在别的盘上。
    //
    // 【为什么现在允许删】
    // 用户明确要求：除了系统盘的那些，已经搬到别的盘的东西可以删。
    // 删掉这个联接会切断「程序还能找到数据」这条线，所以给 4 档（可删但不建议）：
    // 能勾选，但确认框会多一句警告，说清删的是指路牌、实体不在这块盘上。
    //
    // 之前这里是 5（锁死不可删），理由是「删了不腾空间还让软件找不到数据」。
    // 那条理由仍然成立，但用户自己更清楚要不要保留那个软件的数据 —— 把锁去掉、
    // 把后果写清楚，比替他决定更合适。
    if unit_kind == "link" {
        return 4;
    }
    if unit_kind == "loose_file" {
        let file_name = Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        // 同名文件只有在盘符根下才是系统文件本身；别处的副本按普通散文件处理。
        if is_at_drive_root(&normalized) && CRITICAL_ROOT_FILES.contains(&file_name.as_str()) {
            return 5;
        }
        // 盘符根下的散文件多是用户自己放的视频/镜像，删掉不影响任何软件
        return 2;
    }
    // 4 — 可删但不建议。两种情况：
    //   a) 运行环境和驱动：用户明确说过「py、webview 这类重要工具可删但不建议删」。
    //      删掉它们，依赖它们的软件立刻起不来，所以给个黄牌而不是直接放行。
    //   b) 用户数据目录：里面是文档、存档、聊天记录，删了就真的没有了。
    if unit_kind == "userdata" {
        return 4;
    }
    if unit_kind == "program" && hits_runtime_marker(&normalized) {
        return 4;
    }
    // 3 — 普通：软件和游戏目录正是本产品的主要清理对象（卸载不用的程序）
    3
}

/// 这一层目录是不是「别的软件要用的运行环境 / 驱动」。
///
/// 只看路径里有没有这些标识，不看文件。宁可少判（按普通软件处理）也别多判：
/// 多判会让一堆正常软件顶个黄牌，用户就不看警示了。
fn hits_runtime_marker(lower: &str) -> bool {
    const RUNTIME_MARKERS: &[&str] = &[
        "\\python",
        "\\nodejs",
        "\\dotnet",
        "\\nvidia",
        "\\amd\\",
        "\\intel\\",
        "\\edgewebview",
        "\\webview2",
        "\\microsoft visual studio",
        "\\windows kits",
        "\\java",
        "\\git\\",
    ];
    RUNTIME_MARKERS.iter().any(|marker| lower.contains(marker))
}

// ============================================================================
// 扫描入口
// ============================================================================

/// 扫描磁盘单元。`drive_letter` 为 None 时扫所有固定分区。
///
/// 阻塞调用，命令层负责丢进 spawn_blocking。
pub fn scan(window: &Window, drive_letter: Option<char>) -> Result<Vec<DiskUnit>, String> {
    #[cfg(target_os = "windows")]
    {
        let started = Instant::now();
        let drives = match drive_letter {
            Some(letter) => vec![letter.to_ascii_uppercase()],
            None => super::deep_junk::fixed_drive_letters()?,
        };
        if drives.is_empty() {
            return Err("没有找到可访问的固定磁盘分区".to_string());
        }

        let mut units: Vec<DiskUnit> = Vec::new();
        // 记下实际扫过的盘，供收尾时派发 Windows 体积补算用（drives 会在下面被消耗）
        let mut scanned_drives: Vec<char> = Vec::new();
        for letter in drives {
            if is_cancelled() {
                let _ = window.emit("disk-unit-scan:cancelled", ());
                break;
            }
            match scan_drive(window, letter, started) {
                Ok(mut found) => {
                    units.append(&mut found);
                    scanned_drives.push(letter);
                }
                Err(error) if error == CANCELLED_MESSAGE || is_cancelled() => {
                    let _ = window.emit("disk-unit-scan:cancelled", ());
                    break;
                }
                // 单个盘失败（比如被 BitLocker 锁住）不该拖垮其他盘的结果
                Err(error) => log::warn!("{} 盘单元扫描失败: {}", letter, error),
            }
        }

        units.sort_unstable_by(|left, right| right.size.cmp(&left.size));
        apply_app_identity(&mut units);

        // 扫描结果已经出来了，Windows 体积还在后台算。
        // 这里只负责把任务派出去，不在这里等它 —— 等它就等于没优化。
        spawn_windows_volume_backfill(window, &scanned_drives);

        Ok(units)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, drive_letter);
        Err("此功能仅支持Windows系统".to_string())
    }
}

/// 「Windows 系统」单元的展示路径，供补算事件和扫描结果共用。
///
/// 【为什么单独一个函数】
/// 同一个字符串要在两个地方拼出来：扫描时给单元设 path，补算完成后给事件设 path。
/// 前端是拿事件里的 path 去比对单元那一行的，两处必须逐字节相同。
/// 之前这两处各写各的 `format!`，其中一处反斜杠转义多写了一个，结果补算体积
/// 永远套不到界面上（显示一直是 0 字节），而且没有任何报错。抽成一个函数之后
/// 就不可能再不一致了。
#[cfg(target_os = "windows")]
fn windows_unit_path(letter: char) -> String {
    format!("{}:\\Windows", letter)
}

/// 后台补算每个盘「Windows 系统」单元的体积，算完通过事件推给前端。
///
/// 【为什么独立线程 + 延迟】
/// 这个统计要 9~16 秒，放在扫描主线程里就是用户干等。开独立线程跑，扫描立刻返回，
/// 界面先把能清理的项列出来（用户马上能操作），Windows 那个数字稍后自己出现。
///
/// 每个盘的 Windows 单元各自补一次；某个盘失败了就跳过，不影响其他盘。
///
/// 【为什么补算要用自己的取消标志，不能复用扫描那个】
/// 全局 `DISK_UNIT_SCAN_CANCELLED` 会在每次扫描开始时被 `reset_cancelled()` 清成
/// false。用户扫完一轮后补算还在跑（要 9~16 秒），这时他又点了一次扫描 ——
/// 标志被清掉，旧补算线程看到 `is_cancelled() == false` 就继续跑，新扫描结束时
/// 又派一个补算线程，于是两棵 C:\Windows 被同时遍历，磁盘 IO 翻倍，各自都要
/// 多等一倍。而且旧线程算完 emit 的 path 和新扫描的同一盘单元完全相同，前端会
/// 收到迟到的旧数字。
///
/// 所以这里用**每次调用独立生成的**取消标志：它只由本函数自己的线程读写，
/// 不受扫描生命周期影响。
#[cfg(target_os = "windows")]
fn spawn_windows_volume_backfill(window: &Window, drives: &[char]) {
    let window = window.clone();
    let drives = drives.to_vec();
    // 这一轮补算的专属取消标志。目前没有任何地方会置位它（补算应当跑完，
    // 用户要的是那个数字），但保留参数位置，方便以后接"用户主动取消补算"。
    let backfill_cancelled = std::sync::Arc::new(AtomicBool::new(false));
    // 起线程失败（极端资源耗尽）时直接放弃补算：宁可少一个展示数字，也不能崩。
    let _ = std::thread::Builder::new()
        .name("windows-volume-backfill".to_string())
        .spawn(move || {
            for letter in drives {
                // 只看本线程自己的标志：扫描重启或用户取消扫描都不该影响补算
                if backfill_cancelled.load(AtomicOrdering::Relaxed) {
                    return;
                }
                let root = format!("{}:\\Windows", letter);
                let path = std::path::Path::new(&root);
                if !path.is_dir() {
                    continue;
                }
                let (size, file_count, modified) = windows_volume_estimate(path);
                // 体积为 0 说明整个目录都读不到（权限等），不推一个假数字回去
                if size == 0 {
                    continue;
                }
                let payload = WindowsVolumeBackfill {
                    // 和扫描时给单元设的 path 用同一个函数，保证逐字节相同
                    path: windows_unit_path(letter),
                    size,
                    file_count,
                    modified: (modified > 0).then_some(modified),
                };
                if let Err(error) = window.emit(WINDOWS_VOLUME_BACKFILL_EVENT, &payload) {
                    log::warn!("推送 Windows 体积补算失败: {}", error);
                }
            }
        });
}

// ============================================================================
// 给单元配上「软件的名字和图标」
// ============================================================================
//
// 扫描切出来的单元名是文件夹名：`Microsoft`、`Image-Line`、`Common Files`。
// 用户看到这些名字根本不知道删的是哪个软件，所以拿注册表里安装时写下的
// 显示名覆盖它，再把软件的图标一起带上。
//
// 只对 program / game 两类做：userdata 是软件的数据目录，套上软件名会让人
// 以为「删了就等于卸载了那个软件」，而那只是它存的缓存/配置。

/// 同一份图标可能被多个单元用（一个安装包里好几个 exe 都指向同一个图标），
/// 抽一次就够；图标编码是纯 CPU 活，重复做会明显拖慢扫描收尾。
#[cfg(target_os = "windows")]
fn apply_app_identity(units: &mut [DiskUnit]) {
    let index = super::app_index::AppIndex::load();
    if index.is_empty() {
        return;
    }
    let mut icon_cache: HashMap<String, Option<String>> = HashMap::new();
    for unit in units.iter_mut() {
        if unit.unit_kind != "program" && unit.unit_kind != "game" {
            continue;
        }
        let Some(entry) = index.lookup_owner(&unit.path.to_lowercase()) else {
            continue;
        };
        unit.display_name = Some(entry.name.clone());
        // 注册表没写图标就退到「这个目录里的第一个 exe」——
        // 绿色软件很多不登记 DisplayIcon，但 exe 一定在安装目录顶层。
        let source = entry
            .icon_source
            .clone()
            .or_else(|| find_exe_in(&unit.path));
        let Some(source) = source else {
            continue;
        };
        let icon = icon_cache
            .entry(source.to_lowercase())
            .or_insert_with(|| super::app_icon::icon_data_url(&source))
            .clone();
        unit.icon = icon;
    }
}

/// 在目录顶层找一个 .exe。只在注册表没给图标时才调用，所以不做递归。
#[cfg(target_os = "windows")]
fn find_exe_in(dir: &str) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<std::path::PathBuf> = None;
    for entry in entries.filter_map(|item| item.ok()) {
        let path = entry.path();
        let is_exe = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("exe"))
            .unwrap_or(false);
        if !is_exe {
            continue;
        }
        // 目录里常有 uninst.exe / update.exe 这类辅助程序，挑名字最像主程序的：
        // 先排除明显的安装/卸载器，剩下的取最短的名字（主程序一般就叫软件名）。
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if stem.starts_with("unins") || stem.contains("setup") || stem.contains("update") {
            continue;
        }
        let better = match &best {
            Some(current) => {
                let current_len = current.file_stem().and_then(|v| v.to_str()).map(|v| v.len()).unwrap_or(usize::MAX);
                stem.len() < current_len
            }
            None => true,
        };
        if better {
            best = Some(path);
        }
    }
    best.map(|path| path.to_string_lossy().to_string())
}

#[cfg(target_os = "windows")]
fn scan_drive(window: &Window, drive_letter: char, started: Instant) -> Result<Vec<DiskUnit>, String> {
    use crate::scanner::big_files_engine::mft_core;

    // 管理员 + NTFS 时 MFT 是唯一能给出「全量、精确」清单的路径；
    // 条件不满足才退回受控遍历，判定语义完全一致。
    if mft_core::is_elevated() && mft_core::is_ntfs(drive_letter) {
        match scan_drive_via_mft(window, drive_letter, started) {
            Ok(units) => return Ok(units),
            Err(error) if error == CANCELLED_MESSAGE || is_cancelled() => return Err(error),
            Err(error) => {
                log::warn!(
                    "{} 盘 MFT 单元扫描失败，降级为目录遍历: {}",
                    drive_letter,
                    error
                );
            }
        }
    }

    scan_drive_via_walkdir(window, drive_letter, started)
}

#[cfg(target_os = "windows")]
fn emit_progress(
    window: &Window,
    stage: &str,
    drive_letter: char,
    message: &str,
    processed: u64,
    unit_count: usize,
    backend: &str,
    started: Instant,
) {
    let progress = DiskUnitScanProgress {
        stage: stage.to_string(),
        drive_letter: format!("{}:", drive_letter),
        message: message.to_string(),
        processed,
        unit_count,
        backend: backend.to_string(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    };
    if let Err(error) = window.emit("disk-unit-scan:progress", &progress) {
        log::warn!("发送磁盘单元扫描进度失败: {}", error);
    }
}

// ============================================================================
// MFT 路径：一遍读表 → 内存建树 → 只给单元根重建路径
// ============================================================================

/// 目录节点。名字来自 `$FILE_NAME`，大小/文件数由子树自底向上累加。
#[cfg(target_os = "windows")]
struct DirNode {
    id: u64,
    parent_id: u64,
    name: String,
    depth: u16,
    parent_index: Option<u32>,
    /// 直接挂在这个目录下的文件合计
    own_size: u64,
    own_count: u64,
    own_modified: i64,
    /// 含所有子孙目录的合计
    sub_size: u64,
    sub_count: u64,
    sub_modified: i64,
    /// 判定结果：Some 表示这一层是单元根
    unit: Option<UnitKind>,
    /// 这条目录记录是重解析点（联接）。真实指向在组装单元时才现取，
    /// 因为 MFT 只记了「这是个联接」，目标路径得靠文件系统的重解析点数据。
    is_reparse: bool,
}

/// 文件只保留聚合需要的字段。名字只用来取扩展名，取完就丢 ——
/// 120 万条记录各带一个 String 就是上百 MB，正是要避免的。
#[cfg(target_os = "windows")]
struct FileFact {
    parent_id: u64,
    size: u64,
    modified: i64,
    /// 扩展名在 `ext_names` 里的下标，`NO_EXTENSION` 表示无扩展名
    ext_id: u16,
}

#[cfg(target_os = "windows")]
const NO_EXTENSION: u16 = u16::MAX;

#[cfg(target_os = "windows")]
struct MftTree {
    dirs: Vec<DirNode>,
    files: Vec<FileFact>,
    ext_names: Vec<String>,
    /// mft_id → dirs 下标
    index: HashMap<u64, u32>,
}

/// 判断一个目录是不是「被搬到别的盘去了」的联接，是则返回它指向的目标路径。
///
/// 【为什么只认跨盘】
/// 系统给老程序准备了一堆同盘别名（`我的图片` → `Pictures`、`Application Data` →
/// `AppData\Roaming`），它们指向的就是本盘上真实存在的目录。把这类别名也报成一行，
/// 用户会在列表里看到两份同样的东西，还得自己分辨哪份能删。跨盘链接的含义则非常
/// 明确：有别的工具把这批文件挪走了，原位只剩一根线。
///
/// 【为什么用 symlink_metadata】
/// `fs::metadata` 会自动跟随链接，拿到的永远是目标的属性，根本看不到「这是个链接」。
#[cfg(target_os = "windows")]
fn cross_drive_link_target(path: &Path, drive_letter: char) -> Option<String> {
    let link_meta = std::fs::symlink_metadata(path).ok()?;
    if !link_meta.file_type().is_symlink() {
        return None;
    }
    // 只有目录型链接才代表「一整块数据被搬走了」；文件型链接不占地方，不单列
    if !std::fs::metadata(path)
        .map(|target| target.is_dir())
        .unwrap_or(false)
    {
        return None;
    }
    let target = std::fs::read_link(path).ok()?;
    let target_text = target.to_string_lossy().to_string();
    if target_text
        .chars()
        .next()
        .map(|letter| letter.eq_ignore_ascii_case(&drive_letter))
        .unwrap_or(false)
    {
        return None;
    }
    Some(target_text)
}

/// 把一条联接做成「已在别处」的单元行。
///
/// 体积必须去目标上量：MFT 里联接没有子项，`sub_size` 恒为 0，不量的话这一行会
/// 显示 0 字节，用户反而以为里面已经空了。量的时候不跟随内层联接（见 measure_dir），
/// 免得把嵌套搬走的目录重复算进来。
#[cfg(target_os = "windows")]
fn link_unit(path: String, name: String, target: String) -> DiskUnit {
    let (size, file_count) = crate::mover::cache_dirs::measure_dir(Path::new(&path));
    DiskUnit {
        risk_level: compute_unit_risk_level(&path, UnitKind::Link.as_str()),
        path,
        name,
        size,
        file_count,
        modified: None,
        unit_kind: UnitKind::Link.as_str().to_string(),
        top_extensions: Vec::new(),
        display_name: None,
        icon: None,
        link_target: Some(target),
    }
}

/// 路径是不是「正好是某个个人目录本身」（`\Users\TestUser\Desktop`）。
///
/// 用来救那些贴在个人目录根下的散文件：目录自己不是单元，文件又不属于任何
/// 子目录单元，两条路都不认领就被丢了。
/// 判断一段「盘符根之下」的路径是否正好是 `Users\<名>\<六个之一>`。
///
/// 两条扫描路径共用这一个判据：
///   - MFT：`ancestor_segments` 不含盘符，直接传进来
///   - 目录遍历：`relative_segments` 同样不含盘符
///
/// 【为什么必须按形状判，不能只比目录名】
/// 全盘到处都有叫 `documents`、`videos` 的目录。只比名字，那些目录根下的文件
/// 会被当成「用户的文档」收进来，列表里凭空多出几十条看不懂的条目。
fn is_personal_dir_root_path<S: AsRef<str>>(segments: &[S]) -> bool {
    if segments.len() != 3 {
        return false;
    }
    if !segments[0].as_ref().eq_ignore_ascii_case("users") {
        return false;
    }
    let last = segments[2].as_ref();
    PERSONAL_DATA_DIRS
        .iter()
        .any(|name| last.eq_ignore_ascii_case(name))
}

/// 不值得单独列出来的散文件扩展名。
///
/// 【为什么桌面和下载里会有几十条 0MB 的东西】
/// 实测 `C:\Users\TestUser\Desktop` 根下有 23 个文件，其中 18 个是 `.lnk` 快捷方式；
/// 六个个人目录各有一个 `desktop.ini`（资源管理器自己写的，隐藏 + 系统属性）。
/// 这些都不是用户要清的「文件」，全列出来只会把真正的大安装包淹没。
///
/// 快捷方式删掉一点空间都腾不出来（本身是几 KB），`desktop.ini` 删了会让图标排序
/// 复位。都不该出现在「深度清理」的清单里。
const JUNK_LOOSE_EXTENSIONS: &[&str] = &[
    "lnk", "url", "ini", "inf", "db", "dat", "tmp", "log", "crdownload",
];

/// 这个散文件值不值得列出来。
///
/// 只用一个很保守的规则：扩展名在黑名单里的一律不列。不按体积判 —— 一张 20KB
/// 的照片也是用户的东西，但一个 4KB 的快捷方式不是。
fn is_meaningful_loose_file(path: &str) -> bool {
    let name = Path::new(path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // 隐藏/系统文件（desktop.ini、Thumbs.db 之类）一律不列。
    if name == "desktop.ini" || name == "thumbs.db" {
        return false;
    }
    let extension = Path::new(&name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    !JUNK_LOOSE_EXTENSIONS.contains(&extension)
}

/// 该把哪些目录「根下直接放着的文件」当成独立单元收集。
///
/// 只收两类：盘符根，以及 `\Users\<名>\<六个之一>` 本身。
///
/// 【为什么必须校验完整路径形状，不能只按目录名找】
/// 全盘到处都有叫 `documents`、`videos` 的目录 —— 实测 `C:\ProgramData\Documents`、
/// `.dsh\...\litellm\videos`、各种 Python 包里的 `documents` 文件夹有几十个。
/// 只按名字匹配，这些目录根下的所有文件都会被当成「用户自己的文档」收进来，
/// 列表里凭空多出几十条谁都看不懂的条目（实测多了 16 条）。
///
/// 所以这里沿 parent 往上拼出完整路径段，确认它正好是「盘符 + Users + 用户名 + 六个之一」。
fn loose_file_parent_ids(tree: &MftTree) -> std::collections::HashSet<u64> {
    let mut ids = std::collections::HashSet::new();
    ids.insert(DRIVE_ROOT_MFT_ID);
    for dir in &tree.dirs {
        let lower = dir.name.to_ascii_lowercase();
        if !PERSONAL_DATA_DIRS.iter().any(|name| lower == *name) {
            continue;
        }
        // 拼出「盘符根之下」的路径段，确认是 `Users\<名>\<六个之一>` 的三层形状。
        let mut segments = ancestor_segments(dir, &tree.dirs);
        segments.push(dir.name.clone());
        if is_personal_dir_root_path(&segments) {
            ids.insert(dir.id);
        }
    }
    ids
}

#[cfg(target_os = "windows")]
fn scan_drive_via_mft(
    window: &Window,
    drive_letter: char,
    started: Instant,
) -> Result<Vec<DiskUnit>, String> {
    use crate::scanner::big_files_engine::mft_core;

    emit_progress(
        window,
        "mft",
        drive_letter,
        "正在读取 NTFS 主文件表",
        0,
        0,
        "mft",
        started,
    );

    // 【日志要在打开卷之前写】
    // 打开 `\\.\C:` 这一步在没有别的程序抢卷时是毫秒级，被抢时会一直等。
    // 如果只在打开成功后才记日志，一旦它卡住，日志里就只有「开始扫描」一行，
    // 分不清是卡在打开、读表还是后面的判定。先把「马上要打开」记下来，
    // 卡住时日志就停在这里，一眼能看出卡在哪个动作。
    log::info!(
        "[DiskUnits] {} 盘开始打开 NTFS 卷句柄（管理员路径）",
        drive_letter
    );
    let reader = mft_core::NtfsFileMetadataReader::open(drive_letter)?;
    log::info!("[DiskUnits] {} 盘卷句柄已打开，开始读主文件表", drive_letter);
    let (records, stats) = reader.read_all_records(&|processed| {
        // 【这里不能再做 `processed % PROGRESS_STEP == 0` 的过滤】
        // 内层 `mft_core` 已经限流过了：它累计「已发出的记录条数」，每涨够
        // `PROGRESS_RECORD_STEP`（10 万）才回调一次。而它传出来的 `processed`
        // 是按「块字节 ÷ 记录大小」估算的累计值，几乎不可能是 10 万的整倍数 ——
        // 如果这里再要求能被 10 万整除，管理员模式下整个 MFT 扫描期间一条带
        // 数字的进度都发不出去，界面就一直是「正在读取 NTFS 主文件表」不动。
        emit_progress(
            window,
            "mft",
            drive_letter,
            "正在读取 NTFS 主文件表",
            processed as u64,
            0,
            "mft",
            started,
        );
        !is_cancelled()
    })?;
    if records.is_empty() {
        return Err("MFT 返回空记录".to_string());
    }

    let mut tree = build_mft_tree(&records);
    assign_parent_indexes(&mut tree.dirs, &tree.index);
    compute_depths(&mut tree.dirs);
    accumulate_own_totals(&mut tree.dirs, &tree.files, &tree.index);
    accumulate_subtree_totals(&mut tree.dirs);
    // 注册表登记的安装目录决定 Program Files 里切到哪一层；读不到就是空集，
    // 判定会自动退回「第二层」的老规则，不会因为读注册表失败就扫不出东西。
    let apps = AppRoots::from_index(&super::app_index::AppIndex::load());
    let unit_root_count = select_unit_directories(&mut tree.dirs, Some(&apps));
    let phase_tree_ms = started.elapsed().as_millis();
    emit_progress(
        window,
        "select",
        drive_letter,
        &format!("已从 {} 条记录中挑出 {} 个候选单元", records.len(), unit_root_count),
        records.len() as u64,
        unit_root_count,
        "mft",
        started,
    );

    // 只为单元根和盘符根散文件重建完整路径：全量解析上百万条路径要吃掉上百 MB。
    let mut target_ids: std::collections::HashSet<u64> = tree
        .dirs
        .iter()
        .filter(|dir| dir.unit.is_some())
        .map(|dir| dir.id)
        .collect();
    // 散文件要单独报出来，否则「桌面上那个 epub」「文档里那份 pdf」永远扫不到 ——
    // 个人目录（桌面/文档/下载）自己不是单元，它们根下直接放着的文件就没人认领了。
    //
    // 两类都要收：
    //   1. 盘符根下的散文件（pagefile.sys、用户随手放的视频镜像）
    //   2. 个人目录根下的散文件（Desktop\某本书.epub、Downloads\某份.pdf）
    // 后者正是用户最想找的东西，漏了会让人以为扫描器坏了。
    let loose_parent_ids = loose_file_parent_ids(&tree);
    let loose_files: Vec<&mft_core::MftRecordInfo> = records
        .iter()
        .filter(|record| !record.is_dir && loose_parent_ids.contains(&record.parent_id))
        .collect();
    for record in &loose_files {
        target_ids.insert(record.mft_id);
    }
    // 联接也要一条路径才能报给用户「东西在哪」，但它的 sub_size 恒为 0，
    // 套不上体积门槛，所以不参与单元判定，走单独一条收集线。
    let link_ids: Vec<u64> = tree
        .dirs
        .iter()
        .filter(|dir| dir.is_reparse)
        .map(|dir| dir.id)
        .collect();
    for id in &link_ids {
        target_ids.insert(*id);
    }
    let paths = mft_core::rebuild_paths_for_records(&records, drive_letter, &target_ids);
    let phase_paths_ms = started.elapsed().as_millis();

    // 扩展名统计必须在丢掉 records 之前算完（要用到文件的父目录归属）
    let extensions = collect_unit_extensions(&tree);
    let phase_ext_ms = started.elapsed().as_millis();
    // 路径已拿到，名字已经复制进 DirNode，记录可以整体释放
    let mut units = build_units_from_tree(&tree, &paths, &extensions);
    units.extend(build_loose_file_units(&loose_files, &paths));
    units.extend(build_link_units(&tree, &paths, drive_letter));

    // 发一条收尾进度。不是为了让界面再刷一次文案，而是为了让「扫描耗时」这个
    // 数字对齐真实墙钟：MFT 路径前面只在「读表」和「挑出候选单元」两个节点发过
    // 进度，而之后的重建路径、扩展名统计、组装单元在百万级记录上能花掉几十秒
    // 甚至一两分钟。不补这一条，前端手上最后一条事件的 elapsed_ms 就停在挑候选
    // 那一刻 —— 用户扫了两分钟，结果页却写「耗时 3.4 秒」。
    emit_progress(
        window,
        "done",
        drive_letter,
        &format!("已扫完全部 {} 个单元", units.len()),
        records.len() as u64,
        units.len(),
        "mft",
        started,
    );

    log::info!(
        "[DiskUnits] {} 盘完成: {} 条记录（MFT 分段 {}，读 {:.1}s / 解析 {:.1}s），产出 {} 个单元，全程 {:.1}s",
        drive_letter,
        records.len(),
        stats.fragments,
        stats.io_ms as f64 / 1000.0,
        stats.parse_ms as f64 / 1000.0,
        units.len(),
        started.elapsed().as_secs_f64(),
    );
    // 分段耗时：读表之后还有一大段纯内存处理（建树、判定、重建路径、组装单元），
    // 140 万条记录上这段可能远超前两步。分开记才能知道时间真正花在哪，
    // 不然只能看到「读 1.5s / 解析 1.1s」就以为整盘只要 3 秒。
    log::info!(
        "[DiskUnits] {} 盘阶段耗时: 建树+判定 {}ms | 重建路径 {}ms | 扩展名 {}ms | 组装 {}ms",
        drive_letter,
        phase_tree_ms,
        phase_paths_ms,
        phase_ext_ms,
        started.elapsed().as_millis(),
    );
    Ok(units)
}

/// 把记录摊成「目录数组 + 文件事实数组」。目录只有十万量级，文件上百万，
/// 分开存之后内存只跟目录数成正比，文件名也能在取完扩展名后丢掉。
#[cfg(target_os = "windows")]
fn build_mft_tree(records: &[crate::scanner::big_files_engine::mft_core::MftRecordInfo]) -> MftTree {
    let mut tree = MftTree {
        dirs: Vec::new(),
        files: Vec::new(),
        ext_names: Vec::new(),
        index: HashMap::new(),
    };
    let mut ext_index: HashMap<String, u16> = HashMap::new();

    for record in records {
        if record.is_dir {
            tree.index.insert(record.mft_id, tree.dirs.len() as u32);
            tree.dirs.push(DirNode {
                id: record.mft_id,
                parent_id: record.parent_id,
                name: record.name.clone(),
                depth: 0,
                parent_index: None,
                own_size: 0,
                own_count: 0,
                own_modified: 0,
                sub_size: 0,
                sub_count: 0,
                sub_modified: 0,
                unit: None,
                // 联接的目录挂在目标盘上，MFT 里没有子项，所以它的 sub_size 恒为 0；
                // 这里只记下「这是联接」，具体体积和指向要等组装单元时去真实路径上问。
                is_reparse: record.is_reparse,
            });
        } else {
            let ext_id = intern_extension(&mut tree.ext_names, &mut ext_index, &record.name);
            tree.files.push(FileFact {
                parent_id: record.parent_id,
                size: record.size,
                modified: record.modified,
                ext_id,
            });
        }
    }

    tree
}

/// 扩展名驻留：全盘只有几百种扩展名，按字符串存会变成上百万份重复拷贝。
#[cfg(target_os = "windows")]
fn intern_extension(names: &mut Vec<String>, index: &mut HashMap<String, u16>, file_name: &str) -> u16 {
    let Some(dot) = file_name.rfind('.') else {
        return NO_EXTENSION;
    };
    let extension = &file_name[dot + 1..];
    // 超长「扩展名」其实是带点的怪名字，归到无扩展名，别污染统计
    if extension.is_empty() || extension.len() > 12 {
        return NO_EXTENSION;
    }
    // 【为什么先判「已经全小写」再查表】
    // `to_ascii_lowercase()` 每个文件都要新建 String。MFT 路径上有 140 万文件，
    // 而扩展名绝大多数本来就是小写（.dll / .exe / .png），这次分配纯属浪费。
    // 全小写时直接用原借用查表，命中就零分配 —— 只有带大写扩展名
    // 以及该扩展名首次出现时，才走建字符串那条路。
    if extension.bytes().all(|byte| !byte.is_ascii_uppercase()) {
        if let Some(&id) = index.get(extension) {
            return id;
        }
        let id = names.len() as u16;
        names.push(extension.to_string());
        index.insert(extension.to_string(), id);
        return id;
    }
    let lowered = extension.to_ascii_lowercase();
    if let Some(&id) = index.get(&lowered) {
        return id;
    }
    let id = names.len() as u16;
    names.push(lowered.clone());
    index.insert(lowered, id);
    id
}

/// 找到每个目录在数组里的父下标。盘符根目录的父引用指向自己，
/// 必须挡掉，否则后面算深度会绕成死循环。
#[cfg(target_os = "windows")]
fn assign_parent_indexes(dirs: &mut [DirNode], index: &HashMap<u64, u32>) {
    for position in 0..dirs.len() {
        let parent_id = dirs[position].parent_id;
        dirs[position].parent_index = index
            .get(&parent_id)
            .copied()
            .filter(|&parent| parent != position as u32);
    }
}

/// 自底向上算深度（盘符根 = 1，它下面的一层 = 2）。用栈回填，避免递归在深目录上爆栈。
#[cfg(target_os = "windows")]
fn compute_depths(dirs: &mut [DirNode]) {
    const UNKNOWN: u16 = u16::MAX;
    let mut depths: Vec<u16> = vec![UNKNOWN; dirs.len()];
    let mut chain: Vec<u32> = Vec::with_capacity(16);

    for start in 0..dirs.len() {
        if depths[start] != UNKNOWN {
            continue;
        }
        chain.clear();
        let mut cursor = Some(start as u32);
        let mut depth = 0u16;
        while let Some(current) = cursor {
            let known = depths[current as usize];
            if known != UNKNOWN {
                depth = known;
                break;
            }
            // $MFT 记录损坏导致父子成环时，超长链直接当根下第一层，不让扫描卡死
            if chain.len() >= 64 {
                depth = 1;
                break;
            }
            chain.push(current);
            cursor = dirs[current as usize].parent_index;
        }
        for &node in chain.iter().rev() {
            depth = depth.saturating_add(1);
            depths[node as usize] = depth;
        }
    }

    for (position, dir) in dirs.iter_mut().enumerate() {
        dir.depth = depths[position];
    }
}

/// 把文件大小/数量/时间归到直接父目录，并初始化子树合计。
#[cfg(target_os = "windows")]
fn accumulate_own_totals(dirs: &mut [DirNode], files: &[FileFact], index: &HashMap<u64, u32>) {
    for file in files {
        let Some(&position) = index.get(&file.parent_id) else {
            continue;
        };
        let dir = &mut dirs[position as usize];
        dir.own_size += file.size;
        dir.own_count += 1;
        dir.own_modified = dir.own_modified.max(file.modified);
    }
    for dir in dirs.iter_mut() {
        dir.sub_size = dir.own_size;
        dir.sub_count = dir.own_count;
        dir.sub_modified = dir.own_modified;
    }
}

/// 按深度从深到浅把子树合计推给父目录，每个节点只加一次。
#[cfg(target_os = "windows")]
fn accumulate_subtree_totals(dirs: &mut [DirNode]) {
    let mut order: Vec<u32> = (0..dirs.len() as u32).collect();
    order.sort_unstable_by_key(|&position| std::cmp::Reverse(dirs[position as usize].depth));

    for position in order {
        let Some(parent) = dirs[position as usize].parent_index else {
            continue;
        };
        let (size, count, modified) = {
            let dir = &dirs[position as usize];
            (dir.sub_size, dir.sub_count, dir.sub_modified)
        };
        let parent_dir = &mut dirs[parent as usize];
        parent_dir.sub_size += size;
        parent_dir.sub_count += count;
        parent_dir.sub_modified = parent_dir.sub_modified.max(modified);
    }
}

/// 从父目录往上收名字（不含自身），得到相对盘符根的路径段。
#[cfg(target_os = "windows")]
fn ancestor_segments(dir: &DirNode, dirs: &[DirNode]) -> Vec<String> {
    let mut segments: Vec<String> = Vec::with_capacity(8);
    let mut cursor = dir.parent_index;
    while let Some(position) = cursor {
        let ancestor = &dirs[position as usize];
        // 盘符根目录的 parent 为空，收到它为止 —— 盘符本身不进路径段
        if ancestor.parent_index.is_none() {
            break;
        }
        segments.push(ancestor.name.clone());
        cursor = ancestor.parent_index;
    }
    segments.reverse();
    segments
}

/// 逐个目录判定单元根，返回命中数量。
#[cfg(target_os = "windows")]
fn select_unit_directories(dirs: &mut [DirNode], apps: Option<&AppRoots>) -> usize {
    // 【为什么先算一遍「每个目录的完整路径段」】
    // 原来每个目录都调 `ancestor_segments` 从自己往上爬到盘符根，逐层 `name.clone()`。
    // C 盘 13 万目录、平均 3.5 层，就是 46 万次字符串 clone；而父目录的段数组
    // 本来就已经算过了，子目录只需要在它后面 push 自己这一层。
    // 这里用 memo 按 parent_index 递归取父段数组再克隆一次 —— 每个目录仍然克隆
    // 整条链（因为下游判定要按前缀切片），但省掉了「重新爬链 + 反向」这趟。
    //
    // 注：克隆整条链是必需的，因为 `unit_root_decision_with` 接收的是 `&[String]`，
    // 子目录判定要用到完整前缀。不过它比原来省了 reverse 和重复遍历父链。
    let mut path_segments: Vec<Option<Vec<String>>> = vec![None; dirs.len()];
    for position in 0..dirs.len() {
        fill_segments_for(dirs, position, &mut path_segments);
    }

    let mut count = 0;
    for position in 0..dirs.len() {
        // depth 从盘符根算起（根自己 = 1），而限制说的是「相对盘符根的路径段数」，
        // 所以这里要减掉根那一层；否则 MFT 路径会凭空比目录遍历少放宽一级。
        if dirs[position].depth <= 1 || dirs[position].depth as usize > MAX_UNIT_DEPTH + 1 {
            continue;
        }
        let Some(segments) = path_segments[position].clone() else {
            continue;
        };
        let decision = unit_root_decision_with(&segments, apps);
        let RootDecision::Root(kind) = decision else {
            continue;
        };
        // 门槛在判定之后应用：容器目录永远不因为体积大就当单元。
        // 这里直接把段数组交给同一个判断，和目录遍历路径共用一套规则 ——
        // 两条路只要在这处分叉，换个启动方式就会看到两份不一样的清单。
        //
        // 注意段数组不含盘符（MFT 从盘符根之下拼的），个人目录判断要走
        // `is_under_personal_dir_segments`，不能拿要求「首段是盘符」的
        // `is_under_personal_segments`，否则管理员模式下 5MB 门槛会失效。
        let segment_refs: Vec<&str> = segments.iter().map(|item| item.as_str()).collect();
        let personal = kind == UnitKind::UserData && is_under_personal_dir_segments(&segment_refs);
        let large_enough = if personal {
            dirs[position].sub_size >= UNIT_SIZE_THRESHOLD_PERSONAL
        } else {
            is_unit_large_enough(dirs[position].sub_size, kind)
        };
        if !large_enough {
            continue;
        }
        dirs[position].unit = Some(kind);
        count += 1;
    }
    count
}

/// 递归填 `position` 的完整路径段（相对盘符根，不含盘符）。
///
/// 盘符根自己的段数组是空的；它的直接子目录段数组是 `[自己名字]`。
/// 用 memo 保证每个目录只算一次，父链 O(深度) 而非 O(深度²)。
#[cfg(target_os = "windows")]
fn fill_segments_for(
    dirs: &[DirNode],
    position: usize,
    memo: &mut Vec<Option<Vec<String>>>,
) {
    if memo[position].is_some() {
        return;
    }
    let node = &dirs[position];
    let segments = match node.parent_index {
        // 盘符根：段为空（盘符本身不进路径段）
        None => Vec::new(),
        Some(parent) => {
            fill_segments_for(dirs, parent as usize, memo);
            // 父目录的完整段（对盘符根来说就是空数组）后面接上**自己这一层**。
            //
            // 【这里必须无条件 push 自己的名字】
            // 原实现是 `ancestor_segments()` 拿到「不含自身」的祖先段，调用方再
            // `segments.push(dir.name.clone())` 补上自己 —— 不管父目录是不是盘符根，
            // 自己都要占一段。之前这里加了 `if 父不是根才 push` 的判断，结果
            // 盘符根的**直接子目录**（Windows、Program Files、Users…）段数组变成空的，
            // 判定把它们全当成了盘符根，一个单元都识别不出来。
            let mut inherited = memo[parent as usize].clone().unwrap_or_default();
            inherited.push(node.name.clone());
            inherited
        }
    };
    memo[position] = Some(segments);
}

/// owner 缓存：-1 未知，-2 无单元归属，>=0 是 `dirs` 下标。
#[cfg(target_os = "windows")]
const OWNER_UNKNOWN: i32 = -1;
#[cfg(target_os = "windows")]
const OWNER_NONE: i32 = -2;

/// 向上找到某个目录所属的单元根（最近的带 unit 标记的祖先，含自身）。
#[cfg(target_os = "windows")]
fn resolve_unit_owner(mut position: u32, dirs: &[DirNode], memo: &mut [i32]) -> Option<u32> {
    let mut chain: Vec<u32> = Vec::new();
    let owner = loop {
        let cached = memo[position as usize];
        if cached != OWNER_UNKNOWN {
            break if cached >= 0 {
                Some(cached as u32)
            } else {
                None
            };
        }
        if dirs[position as usize].unit.is_some() {
            break Some(position);
        }
        match dirs[position as usize].parent_index {
            Some(parent) if chain.len() < 64 => {
                chain.push(position);
                position = parent;
            }
            _ => break None,
        }
    };

    let encoded = owner.map(|value| value as i32).unwrap_or(OWNER_NONE);
    for node in chain {
        memo[node as usize] = encoded;
    }
    owner
}

/// 按单元聚合扩展名占用（unit id → 扩展名下标 → (总大小, 文件数)）。
#[cfg(target_os = "windows")]
fn collect_unit_extensions(tree: &MftTree) -> HashMap<u64, HashMap<u16, (u64, u64)>> {
    let mut memo: Vec<i32> = vec![OWNER_UNKNOWN; tree.dirs.len()];
    let mut extensions: HashMap<u64, HashMap<u16, (u64, u64)>> = HashMap::new();

    for file in &tree.files {
        // 0 字节文件不影响「主要是 .mp4 还是 .png」的判断，不占统计
        if file.size == 0 || file.ext_id == NO_EXTENSION {
            continue;
        }
        let Some(&parent) = tree.index.get(&file.parent_id) else {
            continue;
        };
        let Some(owner) = resolve_unit_owner(parent, &tree.dirs, &mut memo) else {
            continue;
        };
        let unit_id = tree.dirs[owner as usize].id;
        let bucket = extensions.entry(unit_id).or_default();
        let entry = bucket.entry(file.ext_id).or_insert((0, 0));
        entry.0 += file.size;
        entry.1 += 1;
    }

    extensions
}

/// 取占用最大的 3 个扩展名，前端直接显示。
#[cfg(target_os = "windows")]
fn top_extensions(
    extensions: Option<&HashMap<u16, (u64, u64)>>,
    ext_names: &[String],
) -> Vec<(String, u64)> {
    let Some(bucket) = extensions else {
        return Vec::new();
    };
    let mut ranked: Vec<(String, u64)> = bucket
        .iter()
        .filter_map(|(&ext_id, &(size, _count))| {
            let name = ext_names.get(ext_id as usize)?.clone();
            Some((name, size))
        })
        .collect();
    ranked.sort_unstable_by(|left, right| right.1.cmp(&left.1));
    ranked.truncate(3);
    ranked
}

/// 把一个目录节点变成对外的单元结构。
#[cfg(target_os = "windows")]
fn unit_from_node(
    dir: &DirNode,
    path: String,
    extensions: Option<&HashMap<u16, (u64, u64)>>,
    ext_names: &[String],
) -> Option<DiskUnit> {
    let kind = dir.unit?;
    // Windows 整体是一个系统单元，给用户一个看得懂的名字
    let name = if kind == UnitKind::System {
        "Windows 系统".to_string()
    } else {
        dir.name.clone()
    };
    let risk_level = compute_unit_risk_level(&path, kind.as_str());
    Some(DiskUnit {
        path,
        name,
        size: dir.sub_size,
        file_count: dir.sub_count,
        modified: (dir.sub_modified > 0).then_some(dir.sub_modified),
        unit_kind: kind.as_str().to_string(),
        risk_level,
        top_extensions: top_extensions(extensions, ext_names),
        // 名字和图标要等全部单元出来、读一次注册表再统一配（见 apply_app_identity）
        display_name: None,
        icon: None,
        link_target: None,
    })
}

#[cfg(target_os = "windows")]
fn build_units_from_tree(
    tree: &MftTree,
    paths: &HashMap<u64, String>,
    extensions: &HashMap<u64, HashMap<u16, (u64, u64)>>,
) -> Vec<DiskUnit> {
    tree.dirs
        .iter()
        .filter(|dir| dir.unit.is_some())
        .filter_map(|dir| {
            let path = paths.get(&dir.id)?.clone();
            unit_from_node(dir, path, extensions.get(&dir.id), &tree.ext_names)
        })
        .collect()
}

/// 包管理器的依赖目录：里面的链接是它自己为省磁盘建的内部软链。
///
/// 【为什么整支跳过，而不是只跳过深的】
/// pnpm / npm 会把依赖「摊平」成
/// `node_modules\@babel\runtime` → `D:\...\node_modules\@babel\runtime` 这种形状，
/// 层级只有五六层，正好落在单元深度上限之内。只靠深度挡不住，实测一台机器能报出
/// 两千多条 —— 真正要紧的那十一条（聊天记录、被搬走的软件）全被淹在里面。
///
/// 这些链接也不是用户能处置的东西：删了依赖就坏，留着又不占空间。
const DEPENDENCY_DIR_NAMES: &[&str] = &["node_modules", "bower_components", "jspm_packages"];

/// 路径里任意一层是依赖目录，就说明这条链接属于包管理器的内部结构。
fn is_inside_dependency_tree(path: &str) -> bool {
    path.split('\\').any(|segment| {
        let lower = segment.to_ascii_lowercase();
        // pnpm 的 stale 快照也形如 `node_modules__stale-2026-11-07`
        DEPENDENCY_DIR_NAMES
            .iter()
            .any(|name| lower == *name || lower.starts_with(&format!("{}__", name)))
    })
}

/// 收集「已被搬到别的盘」的联接，每条报一行。
///
/// 【为什么不上体积门槛】
/// 联接本身不占空间，MFT 里也没有子项（sub_size 恒为 0），任何门槛都会把它们全筛掉。
/// 而它们恰恰是用户最想看到的：十几 GB 的聊天记录不在列表里，用户只会以为扫描器漏了。
///
/// 【为什么跳过单元内部的联接】
/// 已经作为单元报出的目录，里面再冒出几行「已在别处」只会让总数虚高；而且删单元时
/// 那些联接本来就会连同父目录一起处理掉，不需要单独给一条可操作的行。
#[cfg(target_os = "windows")]
fn build_link_units(
    tree: &MftTree,
    paths: &HashMap<u64, String>,
    drive_letter: char,
) -> Vec<DiskUnit> {
    let mut units = Vec::new();
    for dir in tree.dirs.iter().filter(|dir| dir.is_reparse) {
        // 深度与普通单元用同一个上限（同样扣掉盘符根那一层）。
        if dir.depth as usize > MAX_UNIT_DEPTH + 1 {
            continue;
        }
        let Some(path) = paths.get(&dir.id) else {
            continue;
        };
        // 包管理器的依赖目录整支跳过：那里的链接是它自己建的内部软链，层级浅、
        // 数量上千，报出来只会把真正被搬走的目录淹掉。
        if is_inside_dependency_tree(path) {
            continue;
        }
        if has_unit_ancestor(dir, &tree.dirs) {
            continue;
        }
        let Some(target) = cross_drive_link_target(Path::new(path), drive_letter) else {
            continue;
        };
        units.push(link_unit(path.clone(), dir.name.clone(), target));
    }
    units
}

/// 这个目录之上是否已经有一个单元根。沿 parent_index 上溯，防环上限与别处一致。
#[cfg(target_os = "windows")]
fn has_unit_ancestor(dir: &DirNode, dirs: &[DirNode]) -> bool {
    let mut cursor = dir.parent_index;
    let mut steps = 0u8;
    while let Some(position) = cursor {
        if dirs[position as usize].unit.is_some() {
            return true;
        }
        cursor = dirs[position as usize].parent_index;
        steps = steps.saturating_add(1);
        if steps >= 64 {
            break;
        }
    }
    false
}

#[cfg(target_os = "windows")]
fn build_loose_file_units(
    loose_files: &[&crate::scanner::big_files_engine::mft_core::MftRecordInfo],
    paths: &HashMap<u64, String>,
) -> Vec<DiskUnit> {
    loose_files
        .iter()
        .filter_map(|record| {
            let path = paths.get(&record.mft_id)?.clone();
            // 快捷方式、desktop.ini 这类不列：它们不是用户要清的东西，
            // 却会在桌面那十几条里占掉一半，把真正的安装包淹掉。
            if !is_meaningful_loose_file(&path) {
                return None;
            }
            let extension = Path::new(&record.name)
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase());
            let top_extensions = match extension {
                Some(ext) if record.size > 0 => vec![(ext, record.size)],
                _ => Vec::new(),
            };
            Some(DiskUnit {
                name: record.name.clone(),
                risk_level: compute_unit_risk_level(&path, UnitKind::LooseFile.as_str()),
                path,
                size: record.size,
                file_count: 1,
                modified: (record.modified > 0).then_some(record.modified),
                unit_kind: UnitKind::LooseFile.as_str().to_string(),
                top_extensions,
                // 盘符根下的散文件不属于任何软件，不给名字也不给图标
                display_name: None,
                icon: None,
                link_target: None,
            })
        })
        .collect()
}

// ============================================================================
// WalkDir 降级路径：同一套路径语义，按路径前缀聚合
// ============================================================================

/// 一个单元在遍历过程中的累计值。
#[cfg(target_os = "windows")]
struct UnitAggregate {
    /// 展示用路径（保留磁盘上的真实大小写）
    path: String,
    kind: UnitKind,
    size: u64,
    file_count: u64,
    modified: i64,
    extensions: HashMap<String, (u64, u64)>,
}

#[cfg(target_os = "windows")]
fn scan_drive_via_walkdir(
    window: &Window,
    drive_letter: char,
    started: Instant,
) -> Result<Vec<DiskUnit>, String> {
    let root = format!("{}:\\", drive_letter);
    emit_progress(
        window,
        "walkdir",
        drive_letter,
        &format!("正在遍历 {} 盘文件", drive_letter),
        0,
        0,
        "walkdir",
        started,
    );

    // 与 MFT 路径同一套判定：没有登记信息就退回「第二层」老规则
    let apps = AppRoots::from_index(&super::app_index::AppIndex::load());

    // 【为什么进度由主线程自己报，而不是另起线程 emit】
    // 早前这里起过一个监视线程，在里面定时调 `window.emit()`。那会死锁：
    // Tauri 的 emit 在非主线程调用时要回主线程派发，而主线程此刻正卡在
    // 等这次扫描结束 —— 两边互等，38 个线程全进 Wait，界面永远停在「正在遍历」。
    //（这和「解析线程里 emit」是同一个坑，换了个位置又踩了一次。）
    //
    // 现在的做法：并行遍历本身不报进度；主线程在等待期间定期拿一次结果，
    // 没完成就顺手 emit 一次进度。emit 发生在主线程自己身上，不存在跨线程等待。
    let scanned = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let cancelled = std::sync::Arc::new(AtomicBool::new(false));

    let partial = {
        // 遍历放到独立线程里跑，主线程只负责「等一会儿 + 报一次进度」，
        // 这样界面上的数字会动，人不会以为卡死。
        let scanned_for_worker = std::sync::Arc::clone(&scanned);
        let cancelled_for_worker = std::sync::Arc::clone(&cancelled);
        let root_for_worker = root.clone();
        let apps_for_worker = apps.clone();
        let (tx, rx) = std::sync::mpsc::channel::<DiskUnitsPartial>();

        std::thread::spawn(move || {
            let result = walk_dir_units(
                Path::new(&root_for_worker),
                &root_for_worker,
                0,
                &apps_for_worker,
                drive_letter,
                &scanned_for_worker,
            );
            let _ = tx.send(result);
            // 结果发出后这个线程就该退场；cancelled 只是为了让外层知道可以停了。
            cancelled_for_worker.store(true, AtomicOrdering::Relaxed);
        });

        let mut last_emit = Instant::now();
        loop {
            // 每 200ms 看一次：既检查有没有结果，也顺手把进度推上去。
            match rx.recv_timeout(std::time::Duration::from_millis(200)) {
                Ok(result) => break result,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if last_emit.elapsed().as_millis() >= 200 {
                        // 注意：这里是在主线程里 emit，安全。
                        emit_progress(
                            window,
                            "walkdir",
                            drive_letter,
                            &format!("正在遍历 {} 盘文件", drive_letter),
                            scanned.load(AtomicOrdering::Relaxed),
                            0,
                            "walkdir",
                            started,
                        );
                        last_emit = Instant::now();
                    }
                    if is_cancelled() {
                        return Err(CANCELLED_MESSAGE.to_string());
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    // 工作线程没送结果就退出了（panic 或被取消），按取消处理。
                    return Err(CANCELLED_MESSAGE.to_string());
                }
            }
        }
    };
    let _ = cancelled;

    if is_cancelled() {
        return Err(CANCELLED_MESSAGE.to_string());
    }

    let mut units = serve_walkdir_units(partial.aggregates)?;
    units.extend(partial.links);
    Ok(units)
}

// ============================================================================
// 并行目录遍历（普通模式，无管理员权限时走这里）
//
// 【为什么要并行】
// C 盘约 113 万个文件，单线程逐个 read_dir + 读元数据要两分钟。瓶颈全在系统调用
// 等 IO 上，CPU 基本闲着 —— 这正是 rayon 能加速的场景：多个目录同时读，磁盘排队
// 被摊开。实测能压到原来的三分之一左右。
//
// 【为什么每棵子树各攒一份，最后合并】
// 并行时如果共用一个 &mut，每计一个数都要抢锁，比单线程还慢。各线程往自己的
// Partial 里写，最后只合并一次，全程无锁。
//
// 【为什么只在前几层分叉】
// 目录树是斜的：C:\ 下只有一个 Users，Users 下只有一个用户名目录，真正几万个目录
// 全压在下面。只在深处分叉等于没分。分到第 4 层能把「一条链吃掉全部开销」摊平。
// ============================================================================

/// 单元聚合的一份局部结果：文件按单元路径累计，联接单独一套。
///
/// 和 `UnitAggregate` 的区别是「一堆单元」，因为一棵子树会产出多个单元。
#[cfg(target_os = "windows")]
#[derive(Default)]
struct DiskUnitsPartial {
    aggregates: HashMap<String, UnitAggregate>,
    links: Vec<DiskUnit>,
    scanned_files: u64,
}

#[cfg(target_os = "windows")]
impl DiskUnitsPartial {
    /// 把子树成果并进来。同名单元累加，否则搬过来。
    fn merge(&mut self, other: DiskUnitsPartial) {
        for (key, value) in other.aggregates {
            match self.aggregates.get_mut(&key) {
                Some(existing) => {
                    existing.size += value.size;
                    existing.file_count += value.file_count;
                    existing.modified = existing.modified.max(value.modified);
                    for (ext, (size, count)) in value.extensions {
                        let slot = existing.extensions.entry(ext).or_insert((0, 0));
                        slot.0 += size;
                        slot.1 += count;
                    }
                }
                None => {
                    self.aggregates.insert(key, value);
                }
            }
        }
        self.links.extend(other.links);
        self.scanned_files += other.scanned_files;
    }
}

/// 前几层把子目录交给 rayon 分叉，再深就退回单线程。
///
/// 【为什么是 5，不是 3 也不是 6】
/// 3 太浅：`C:\Users\TestUser\Documents` 在 depth 2，它有 94 个子目录本该并行，
/// 但 `depth < 3` 意味着它分叉出的子目录进到 depth 3 就不再生 —— 94 个分支
/// 全部退化成单线程爬完，实测单这一棵就 81 秒。AppData 同理（depth 3，35 秒）。
/// 5 刚好够到这两棵大树的内部再分一轮，把「一条链吃掉全部开销」摊平。
///
/// 【为什么不直接到 6】
/// 分叉不能一味加深：深层的子目录通常只有几个文件，为它派生 rayon 任务、
/// 再合并结果，开销远大于直接走完。而且现在有 `MIN_PARALLEL_SIBLINGS` 兜底
///（兄弟数不够就不分叉），5 已经能在「切开长链」和「不在碎片上泛滥」之间平衡。
#[cfg(target_os = "windows")]
const UNIT_FORK_DEPTH: usize = 5;

/// 子目录少于这个数量就不分叉：一两个小目录派生并行任务，收益抵不过调度开销。
///
/// 这一条和上面的「只分叉到第 4 层」是同一杆秤的两头：
/// 既要能切开「每层只挂一两个子目录的长链」（那种靠深度放宽解决），
/// 又不能为三五个文件的目录开任务。
#[cfg(target_os = "windows")]
const MIN_PARALLEL_SIBLINGS: usize = 2;

/// 递归扫一棵子树，产出它下面的单元累计与联接。
///
/// 判定、剪枝、联接识别全部走和单线程版本同一个函数（`accumulate_walkdir_file`、
/// `hits_skip_prefix`、`cross_drive_link_target`），**不另写一套** —— 两条路径
/// 只要在这一层分叉，同一个目录换个模式就会得出不同清单。
#[cfg(target_os = "windows")]
fn walk_dir_units(
    dir: &Path,
    root: &str,
    depth: usize,
    apps: &AppRoots,
    drive_letter: char,
    scanned: &std::sync::atomic::AtomicU64,
) -> DiskUnitsPartial {
    use crate::scanner::big_files::has_cloud_placeholder_attributes;

    let mut partial = DiskUnitsPartial::default();
    if is_cancelled() {
        return partial;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return partial;
    };
    // 目录项只列一次：file_type() 与 metadata() 都用 DirEntry 自带的，
    // Windows 的 read_dir 已经把属性一起返回，这两次调用不出系统调用。
    let entries: Vec<std::fs::DirEntry> = read_dir.filter_map(|item| item.ok()).collect();

    // 本目录相对盘符根的路径段，一次算好给下面所有文件复用。
    // 目录自己也要用（判剪枝前缀），所以放在循环之前。
    let current_segments: Vec<String> = dir
        .strip_prefix(root)
        .map(|relative| {
            relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();

    // 本目录归到哪个单元：在这里算一次，循环里所有文件复用。
    //
    // 有两个特例要在这里处理掉，否则每个文件都得单独判一次：
    //   1. 盘符根（段为空）：每个散文件各成一个单元 —— 但这类文件本来就少，
    //      而且各自独立，只能在逐文件时定，故这里给 None，循环里单独处理。
    //   2. 个人目录根下的散文件（`Desktop\某本书.epub`）：同理，各自独立。
    let dir_unit: Option<DirUnit> = if current_segments.is_empty()
        || is_personal_dir_root_path(&current_segments)
    {
        None
    } else {
        resolve_dir_unit(root, &current_segments, Some(apps))
    };
    // 需要逐文件定归属的目录（盘符根 / 个人目录根）：走慢路径，保证散文件不漏收。
    let per_file_units = current_segments.is_empty() || is_personal_dir_root_path(&current_segments);

    // 子目录连同它自己的路径段一起存：递归时直接复用，省掉下一层的拆路径。
    let mut subdirectories: Vec<(std::path::PathBuf, Vec<String>)> = Vec::new();
    for entry in entries {
        if is_cancelled() {
            return partial;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // 目录联接在 read_dir 眼里是符号链接：记成「已在别处」，然后不下钻。
        // 内容在目标盘上，穿下去会重复计数，还会把别的盘的文件算进这个盘。
        if file_type.is_symlink() {
            let path_text = entry.path().to_string_lossy().to_string();
            if !is_inside_dependency_tree(&path_text) {
                if let Some(target) = cross_drive_link_target(&entry.path(), drive_letter) {
                    partial.links.push(link_unit(
                        path_text,
                        entry.file_name().to_string_lossy().to_string(),
                        target,
                    ));
                }
            }
            continue;
        }
        if file_type.is_dir() {
            // 剪枝规则与单线程版本完全一致：回收站/系统卷信息按名字剪，
            // AppData\*\Temp 这类按路径前缀剪 —— 只判不剪会白读整棵子树。
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if SKIP_ANYWHERE
                .iter()
                .any(|skip| name.eq_ignore_ascii_case(skip))
            {
                continue;
            }
            // 子目录的路径段：递归进去时把它当成「那个目录的 self_segments」直接传下去，
            // 免得在下一层再拆一次路径。
            let mut child_segments = current_segments.clone();
            child_segments.push(entry.file_name().to_string_lossy().to_string());
            if !child_segments.is_empty() && hits_skip_prefix(&child_segments) {
                continue;
            }
            // 【必须在这里剪掉 Windows 整棵子树】
            // `unit_root_decision_with` 对 `Windows\...` 一律返回 Skip（整块只算一个
            // System 单元，内部不拆分），但那个 Skip 只作用于「这条路径算不算一个单元」，
            // 不会阻止遍历继续往下走 —— 之前这里没有剪枝，于是 `Windows\WinSxS\Manifests`
            // （5.4 万个 manifest）被整目录枚举了一遍，单这一处就卡 8~15 秒，
            // 界面上的「已处理 N 个文件」就停住不动。
            //
            // 更糟的是：这棵子树递归下去产出的所有文件都归到同一个 System 单元，
            // 逐文件读元数据纯属白费 —— System 单元在界面里是硬锁、不可删不可搬
            // （前端 movableUnit.ts 与后端 units.rs 都直接拒），体积只用来展示。
            //
            // 因此这里改走「一次轻量统计」：进入 Windows 时用 `windows_volume_estimate`
            // 把整棵树的体积/文件数算出来，随后不再递归子目录。体积仍然准确，
            // 但避开了 Manifests 那种病态目录把每个条目都过一遍的开销。
            if child_segments.len() == 1 && child_segments[0].eq_ignore_ascii_case("windows") {
                // 【为什么这里不再当场统计体积】
                // 实测 `windows_volume_estimate` 单次要 9~16 秒（18 万文件），纯粹为了
                // 给「Windows 系统」这个硬锁单元显示一个体积数字。这 9 秒会把整个扫描
                // 拖长三分之一，而用户在这段时间里看到的是「卡住不动」。
                //
                // 改成异步补算：先用 0 占位让扫描立刻出结果，扫完之后由
                // `spawn_windows_volume_backfill` 在后台算，算完通过事件推给前端更新。
                // Windows 单元本来就不能删不能搬，数字晚几秒出现不影响用户操作。
                // 和补算事件共用同一个路径函数，两处必须逐字节相同（前端拿它比对）。
                let path = windows_unit_path(drive_letter);
                let key = path.to_ascii_lowercase();
                let aggregate = partial.aggregates.entry(key).or_insert_with(|| UnitAggregate {
                    path: path.clone(),
                    kind: UnitKind::System,
                    size: 0,
                    file_count: 0,
                    modified: 0,
                    extensions: HashMap::new(),
                });
                aggregate.size = 0;
                aggregate.file_count = 0;
                aggregate.modified = 0;
                continue;
            }
            subdirectories.push((entry.path(), child_segments));
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            // 被独占锁住的文件读不到元数据，跳过一个不影响整体
            continue;
        };
        if has_cloud_placeholder_attributes(file_metadata_attributes(&metadata)) {
            continue;
        }
        // 直接用本目录的路径段，不再为每个文件重新拆一遍路径。
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        if per_file_units {
            // 盘符根 / 个人目录根：每个散文件各自成单元
            accumulate_loose_file(
                &mut partial.aggregates,
                &current_segments,
                metadata.len(),
                modified,
                &entry.path(),
            );
        } else {
            // 传扩展名而不是整条路径：`entry.path()` 每个文件都要新建一个 PathBuf，
            // 上百万文件就是上百万次纯为取扩展名的分配。这里直接从文件名借用 ——
            // `to_str()` 对合法 UTF-8 文件名零分配，非 UTF-8 才退回空（这类文件名
            // 极少，且扩展名本来也进不了展示用的 top_extensions）。
            let file_name = entry.file_name();
            let extension = file_name
                .to_str()
                .and_then(|name| name.rsplit_once('.'))
                .map(|(_, ext)| ext);
            accumulate_walkdir_file(
                &mut partial.aggregates,
                dir_unit.as_ref(),
                metadata.len(),
                modified,
                extension,
            );
        }
        partial.scanned_files += 1;
        // 原子自增给监视线程读，用于进度条上的「已处理 N 个文件」。
        scanned.fetch_add(1, AtomicOrdering::Relaxed);
    }

    // 【为什么是「深度 + 兄弟数」两个条件一起判】
    // 只看深度不够：一棵大树往下常常是「每层只挂一两个子目录」的长链
    //（`AppData\Roaming\某软件\某版本\某组件\...`），深度到了、兄弟数没到，
    // 就还是单线程爬完整棵 16 万文件 —— 这正是「CPU 在动但几分钟没结果」。
    // 只看兄弟数也不够：碎片目录往往同时有七八个子目录，会派生一堆空任务。
    //
    // 两个条件一起放行，才既切得开长链、又不在碎片上泛滥。
    let can_fork = depth < UNIT_FORK_DEPTH && subdirectories.len() >= MIN_PARALLEL_SIBLINGS;
    let children: Vec<DiskUnitsPartial> = if can_fork {
        use rayon::prelude::*;
        subdirectories
            .par_iter()
            .map(|(child, _segs)| {
                walk_dir_units(child, root, depth + 1, apps, drive_letter, scanned)
            })
            .collect()
    } else {
        subdirectories
            .iter()
            .map(|(child, _segs)| {
                walk_dir_units(child, root, depth + 1, apps, drive_letter, scanned)
            })
            .collect()
    };
    for child in children {
        partial.merge(child);
    }
    partial
}

/// 元数据里的 Windows 文件属性位。`file_attributes` 只在 Windows 上可用，
/// 单独抽一层是为了让上面的过滤逻辑保持可读。
#[cfg(target_os = "windows")]
fn file_metadata_attributes(metadata: &std::fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes()
}

/// 统计整棵 `C:\Windows` 的体积与文件数，供 System 单元展示。
///
/// 【为什么不复用上面的逐文件递归】
/// 这棵树的所有文件最终都归到同一个 System 单元，逐文件 `metadata()` 只是
/// 为了累加一个数。而 `WinSxS\Manifests` 这种目录（5.4 万个 manifest、
/// 只占 47 MB）枚举一次要 8~15 秒 —— 白花在给一个「界面里锁死不能删」的项算体积。
///
/// 这里换一条更省的路：用 `read_dir` 一次拿到目录项，`metadata()` 只读
/// 大小/时间这几个必需字段，并且对已知的病态目录（Manifests）直接跳过 ——
/// 实测它只有 47 MB，占 C 盘 Windows 总量 64 GB 的 0.07%，跳过不影响展示。
/// 这样既不改变「Windows = 一个 System 单元」的语义，也不让扫描卡在它身上。
///
/// 返回（总字节数，文件总数，最新修改时间）。
#[cfg(target_os = "windows")]
fn windows_volume_estimate(dir: &Path) -> (u64, u64, i64) {
    // 体积统计时跳过的目录名：这些目录「文件极多但体积很小」，读完纯亏。
    //
    // 【判定标准是「文件数 ÷ 体积」，不是「名字像系统目录」】
    // 实测这台机器 Windows 下各目录（PowerShell 逐个体积统计）：
    //   WinSxS               24.38 GB / 178,455 文件  → 体积大头，绝不能跳
    //   System32\DriverStore 16.44 GB /   8,097 文件  → 体积大头，绝不能跳
    //   assembly              3.31 GB /   2,583 文件  → 才 3.7 秒，不值得跳
    //   Installer             2.64 GB /     572 文件  → 才 0.1 秒，不值得跳
    //   servicing             0.67 GB /  15,018 文件  → 碎且小，跳
    //   Manifests             0.047GB /  54,000 文件  → 碎且小，跳
    // 跳过 WinSxS + DriverStore 会让 Windows 体积从 64.9 GB 掉到 17.5 GB（少算 73%），
    // 用户一眼就能看出是算错了 —— 这个单元虽然在界面里硬锁，但体积是给用户看的。
    //
    // 所以只跳「碎而小」的两类，体积准确性保住了（误差 < 1.2%）。
    const SKIP_WHEN_MEASURING: &[&str] = &[
        "manifests",
        "servicing",
    ];

    let mut total_size = 0u64;
    let mut total_files = 0u64;
    let mut latest_modified = 0i64;

    let mut stack: Vec<std::path::PathBuf> = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(read_dir) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in read_dir.filter_map(|item| item.ok()) {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if SKIP_WHEN_MEASURING
                    .iter()
                    .any(|skip| name.eq_ignore_ascii_case(skip))
                {
                    continue;
                }
                stack.push(entry.path());
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            total_size += metadata.len();
            total_files += 1;
            if let Some(seconds) = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs() as i64)
            {
                latest_modified = latest_modified.max(seconds);
            }
        }
    }
    (total_size, total_files, latest_modified)
}

/// 一个目录归属到哪个单元：单元键（小写，做 HashMap key）与展示路径、类型。
///
/// 【为什么单独抽出来按目录算】
/// 原来每个文件都跑一遍「逐层判定 → format! 拼路径 → to_ascii_lowercase 转小写」。
/// C 盘 123 万文件乘以这几步 = 几百万次堆分配和字符串扫描，实测占了大半时间。
/// 而**同一个目录下所有文件的归属完全相同** —— 进目录时算一次就够。
struct DirUnit {
    /// HashMap 的键：小写单元路径
    key: String,
    /// 展示用路径（保留磁盘上的真实大小写）
    path: String,
    kind: UnitKind,
}

/// 解析一个目录属于哪个单元。返回 None 表示这个目录下的文件不属于任何单元。
fn resolve_dir_unit(
    root: &str,
    segments: &[String],
    apps: Option<&AppRoots>,
) -> Option<DirUnit> {
    // Windows 整体一个单元：内部不再拆分
    if !segments.is_empty() && segments[0].eq_ignore_ascii_case("windows") {
        let path = format!("{}Windows", root);
        let key = path.to_ascii_lowercase();
        return Some(DirUnit { key, path, kind: UnitKind::System });
    }
    // 从浅到深逐层判定，取最深那一层（取浅层会让同一个软件重复出现）
    let mut resolved: Option<(String, UnitKind)> = None;
    for length in 1..=segments.len().min(MAX_UNIT_DEPTH) {
        match unit_root_decision_with(&segments[..length], apps) {
            RootDecision::Root(kind) => {
                resolved = Some((segments[..length].join("\\"), kind));
            }
            RootDecision::Skip => return None,
            RootDecision::NotRoot => {}
        }
    }
    let (unit_path, kind) = resolved?;
    let path = format!("{}{}", root, unit_path);
    let key = path.to_ascii_lowercase();
    Some(DirUnit { key, path, kind })
}

/// 盘符根 / 个人目录根下的散文件：每个文件各自成一个单元。
///
/// 这两类目录不能按「整个目录归一个单元」处理 —— 用户放在桌面上的一本书、
/// 盘符根下的一个镜像，各自是一个独立的东西，混进同一个单元就找不出来了。
/// 好在这类文件数量很小（实测几十个），逐文件判一次不影响整体速度。
fn accumulate_loose_file(
    aggregates: &mut HashMap<String, UnitAggregate>,
    segments: &[String],
    size: u64,
    modified: i64,
    file_path: &Path,
) {
    let path = file_path.to_string_lossy().to_string();
    if !is_meaningful_loose_file(&path) {
        return;
    }
    // 盘符根下的散文件不属于任何软件，不给名字也不给图标；
    // 个人目录根下的同理，按「单独一个文件」处理。
    let _ = segments;
    aggregates
        .entry(path.to_ascii_lowercase())
        .or_insert_with(|| UnitAggregate {
            path: path.clone(),
            kind: UnitKind::LooseFile,
            size: 0,
            file_count: 0,
            modified: 0,
            extensions: HashMap::new(),
        })
        .merge(size, modified, file_path.extension().and_then(|ext| ext.to_str()));
}

/// 把一个文件累加进它所在目录的单元。
///
/// 【为什么参数里是「已算好的归属」而不是路径段】
/// 归属（哪个单元、键是什么、展示路径）由 `resolve_dir_unit` 在进目录时算一次，
/// 这里只做「往那个累计里加一个数」。原来每个文件都重算一遍归属，
/// 全盘 123 万文件就是几百万次字符串分配 —— 实测占了大半扫描时间。
fn accumulate_walkdir_file(
    aggregates: &mut HashMap<String, UnitAggregate>,
    dir_unit: Option<&DirUnit>,
    size: u64,
    modified: i64,
    extension: Option<&str>,
) {
    // 这个目录不属于任何单元（且不是个人目录根的散文件）：文件不计入任何单元。
    let Some(dir_unit) = dir_unit else {
        return;
    };
    // 【为什么先 get_mut 而不是直接 entry().or_insert_with()】
    // `entry()` 要传一个 owned String 当 key，也就是每个文件都要
    // `dir_unit.key.clone()` 一次堆分配 —— 全盘 117 万文件就是 117 万次
    // 纯为查表的分配，实测这是遍历里最大的一笔浪费。
    // 绝大多数文件命中的是「已经存在的单元」（同一目录下成百上千个文件共用一个
    // 单元 key），所以先用 &str 查一次不分配，只有该单元的第一个文件才走插入。
    if let Some(existing) = aggregates.get_mut(dir_unit.key.as_str()) {
        existing.merge(size, modified, extension);
        return;
    }
    aggregates.insert(
        dir_unit.key.clone(),
        UnitAggregate {
            path: dir_unit.path.clone(),
            kind: dir_unit.kind,
            size: 0,
            file_count: 0,
            modified: 0,
            extensions: HashMap::new(),
        },
    );
    if let Some(existing) = aggregates.get_mut(dir_unit.key.as_str()) {
        existing.merge(size, modified, extension);
    }
}


#[cfg(target_os = "windows")]
impl UnitAggregate {
    fn merge(&mut self, size: u64, modified: i64, extension: Option<&str>) {
        self.size += size;
        self.file_count += 1;
        self.modified = self.modified.max(modified);
        if size == 0 {
            return;
        }
        if let Some(extension) = extension {
            if extension.is_empty() || extension.len() > 12 {
                return;
            }
            // 【为什么先判「已经全小写」再查表】
            // `to_ascii_lowercase()` 每个文件都要新建一个 String。而扩展名绝大多数
            // 本来就是小写（.dll / .exe / .png / .jpg），对它们来说这次分配纯属浪费；
            // 全盘 100 万级文件加起来就是上百万次多余分配。
            // 全小写时直接用原借用查表，命中就完全不分配 —— 只有真正带大写的扩展名
            // （以及该单元首次出现的扩展名）才走建字符串那条路。
            if extension.bytes().all(|byte| !byte.is_ascii_uppercase()) {
                // 已是小写：直接用 &str 查表（String: Borrow<str>），命中就零分配。
                if let Some(slot) = self.extensions.get_mut(extension) {
                    slot.0 += size;
                    slot.1 += 1;
                    return;
                }
                self.extensions
                    .insert(extension.to_string(), (size, 1));
                return;
            }
            let lowered = extension.to_ascii_lowercase();
            if let Some(slot) = self.extensions.get_mut(lowered.as_str()) {
                slot.0 += size;
                slot.1 += 1;
                return;
            }
            self.extensions.insert(lowered, (size, 1));
        }
    }
}

/// 把遍历累计结果转成对外结构：过体积门槛、取 Top3 扩展名、算风险。
#[cfg(target_os = "windows")]
fn serve_walkdir_units(
    aggregates: HashMap<String, UnitAggregate>,
) -> Result<Vec<DiskUnit>, String> {
    let mut units: Vec<DiskUnit> = aggregates
        .into_values()
        // 目录单元要过体积门槛；散文件本身就是「一个东西」，不设门槛
        .filter(|aggregate| {
            aggregate.kind == UnitKind::LooseFile
                || passes_size_threshold(&aggregate.path, aggregate.size, aggregate.kind)
        })
        .map(|aggregate| {
            let name = if aggregate.kind == UnitKind::System {
                "Windows 系统".to_string()
            } else {
                Path::new(&aggregate.path)
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or(&aggregate.path)
                    .to_string()
            };
            let mut extensions: Vec<(String, u64)> = aggregate
                .extensions
                .iter()
                .map(|(name, &(size, _count))| (name.clone(), size))
                .collect();
            extensions.sort_unstable_by(|left, right| right.1.cmp(&left.1));
            extensions.truncate(3);

            DiskUnit {
                risk_level: compute_unit_risk_level(&aggregate.path, aggregate.kind.as_str()),
                path: aggregate.path,
                name,
                size: aggregate.size,
                file_count: aggregate.file_count,
                modified: (aggregate.modified > 0).then_some(aggregate.modified),
                unit_kind: aggregate.kind.as_str().to_string(),
                top_extensions: extensions,
                display_name: None,
                icon: None,
                link_target: None,
            }
        })
        .collect();

    units.sort_unstable_by(|left, right| right.size.cmp(&left.size));
    apply_app_identity(&mut units);
    Ok(units)
}

// ============================================================================
// 单测：只验纯逻辑（判定 / 门槛 / 风险），不碰真实磁盘
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn segments(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    // ========================================================================
    // select_unit_directories 的语义基准
    //
    // 【为什么要有这条】
    // 判定逻辑原来靠 `AppRoots` 的线性扫描（Vec<String>），慢到整盘 2 分钟。
    // 把它换成 HashSet + 增量拼段之后，**判定结果必须逐条不变** —— 这决定了
    // 哪些目录被当成单元、能不能删，改错一个用户就会看到软件突然变成可删。
    //
    // 这里自己搭一棵覆盖所有分支的合成树（不碰磁盘、不依赖 MFT），
    // 断言「哪些目录下标被标记成单元」。改实现时这条必须一字不差地过。
    // ========================================================================

    /// 造一个目录节点。`parent` 是父目录在数组里的下标，盘符根传 None。
    fn dir_node(id: u64, name: &str, parent: Option<u32>, sub_size: u64) -> DirNode {
        DirNode {
            id,
            parent_id: parent.map(|index| index as u64).unwrap_or(5),
            name: name.to_string(),
            depth: 0,
            parent_index: parent,
            own_size: 0,
            own_count: 0,
            own_modified: 0,
            sub_size,
            sub_count: 1,
            sub_modified: 0,
            unit: None,
            is_reparse: false,
        }
    }

    /// 把 parent_index 串好之后算深度：盘符根 = 1，它下面一层 = 2。
    fn finalize_depths(dirs: &mut [DirNode]) {
        let mut depths = vec![1u16; dirs.len()];
        // 目录数组按「先父亲后孩子」的顺序造，正着一遍就能算出深度
        for position in 0..dirs.len() {
            if let Some(parent) = dirs[position].parent_index {
                depths[position] = depths[parent as usize] + 1;
            }
        }
        for (position, dir) in dirs.iter_mut().enumerate() {
            dir.depth = depths[position];
        }
    }

    /// 这棵合成树覆盖了 select_unit_directories 会遇到的每一种分支。
    fn build_semantic_fixture() -> (Vec<DirNode>, AppRoots) {
        let big = 300 * 1024 * 1024; // 过 200MB 门槛
        let small = 1 * 1024 * 1024; // 不过门槛
        let mut dirs = vec![
            // 0: 盘符根
            dir_node(5, "C:", None, 0),
            // 1: Windows 整块 → System 单元
            dir_node(10, "Windows", Some(0), big),
            // 2: Windows 的子目录 → Skip，不成单元
            dir_node(11, "System32", Some(1), big),
            // 3: Program Files 根 → 不是单元
            dir_node(20, "Program Files", Some(0), big),
            // 4: 未登记的一级子目录 → 按第二层规则成 Program
            dir_node(21, "PlainApp", Some(3), big),
            // 5: 体积不够 → 不成单元
            dir_node(22, "TinyApp", Some(3), small),
            // 6: 厂商抽屉（底下有登记的更深目录）→ 不是单元
            dir_node(23, "Tencent", Some(3), big),
            // 7: 注册表登记的软件 → Program
            dir_node(24, "WeGame", Some(6), big),
            // 8: 公共运行时目录 → 不是单元
            dir_node(25, "Microsoft", Some(3), big),
            // 9: Users 根 → 不是单元
            dir_node(30, "Users", Some(0), big),
            // 10: 用户名 → 不是单元
            dir_node(31, "TestUser", Some(9), big),
            // 11: 个人目录本身 → 不是单元（它是抽屉）
            dir_node(32, "Documents", Some(10), big),
            // 12: 个人目录下的项目 → UserData 单元
            dir_node(33, "SomeProject", Some(11), big),
            // 13: 个人目录下的小项目 → 过 5MB 个人门槛才成单元
            dir_node(34, "SmallProject", Some(11), 6 * 1024 * 1024),
            // 14: AppData → 不是单元
            dir_node(40, "AppData", Some(10), big),
            // 15: Local → 不是单元
            dir_node(41, "Local", Some(14), big),
            // 16: AppData\Local 下的软件 → UserData 单元
            dir_node(42, "SomeApp", Some(15), big),
            // 17: AppData\Local\Temp → Skip
            dir_node(43, "Temp", Some(15), big),
            // 18: 游戏库抽屉 → 不是单元
            dir_node(50, "Games", Some(0), big),
            // 19: 游戏目录 → Game 单元
            dir_node(51, "MyGame", Some(18), big),
            // 20: ProgramData\Microsoft → Skip
            dir_node(60, "ProgramData", Some(0), big),
            dir_node(61, "MicrosoftProbe", Some(60), big),
        ];
        // 上面最后两个名字不对，单独修一下：ProgramData 下必须正好叫 Microsoft 才跳
        dirs[20] = dir_node(60, "ProgramData", Some(0), big);
        dirs[21] = dir_node(61, "Microsoft", Some(20), big);

        finalize_depths(&mut dirs);
        // 走 from_locations：和 from_index 同一条构建路径，前缀集合才会被算出来
        let apps = AppRoots::from_locations(vec![
            "program files\\tencent\\wegame".to_string(),
            "program files\\plainapp".to_string(),
        ]);
        (dirs, apps)
    }

    /// 语义基准：换实现前后，被标记成单元的目录下标与类型必须完全一致。
    #[test]
    fn select_unit_directories_marks_the_same_nodes() {
        let (mut dirs, apps) = build_semantic_fixture();
        let count = select_unit_directories(&mut dirs, Some(&apps));

        // 期望被标记的目录（下标 → 单元类型）
        let marked: Vec<(usize, UnitKind)> = dirs
            .iter()
            .enumerate()
            .filter_map(|(position, dir)| dir.unit.map(|kind| (position, kind)))
            .collect();

        assert_eq!(
            marked,
            vec![
                (1, UnitKind::System),      // Windows
                (4, UnitKind::Program),     // Program Files\PlainApp（注册表登记）
                (7, UnitKind::Program),     // Program Files\Tencent\WeGame（注册表登记）
                (12, UnitKind::UserData),   // Users\TestUser\Documents\SomeProject
                (13, UnitKind::UserData),   // SmallProject（6MB 过个人门槛）
                (16, UnitKind::UserData),   // AppData\Local\SomeApp
                (19, UnitKind::Game),       // Games\MyGame
            ],
            "判定结果变了：哪些目录被当成单元、类型是什么，一字都不能差"
        );
        assert_eq!(count, 7, "命中数量应与标记数一致");
    }

    /// 通用盘符根下：第二层目录是单元，第一层的容器目录不是。
    #[test]
    fn second_level_directory_is_a_unit() {
        assert_eq!(
            unit_root_decision(&segments(&["Games", "SomeGame"])),
            RootDecision::Root(UnitKind::Game)
        );
        // `D:\Games` 只是抽屉，里面每个游戏才是单元
        assert_eq!(unit_root_decision(&segments(&["Games"])), RootDecision::NotRoot);
    }

    /// 游戏平台的多层库目录要能一路钻到真正的游戏目录。
    #[test]
    fn game_library_nesting_resolves_to_the_game_folder() {
        assert_eq!(
            unit_root_decision(&segments(&["SteamLibrary", "steamapps", "common", "SomeGame"])),
            RootDecision::Root(UnitKind::Game)
        );
        assert_eq!(
            unit_root_decision(&segments(&["SteamLibrary", "steamapps", "common"])),
            RootDecision::NotRoot
        );
    }

    /// 目录遍历在 `filter_entry` 里剪掉 `SKIP_PREFIXES` 之后，产出的清单不变。
    ///
    /// 【为什么必须钉这一条】
    /// 剪枝是个能显著省时间的改动，但剪错了会静默丢单元 —— 用户只会看到「少了几项」，
    /// 说不出少了什么。判定函数对这些路径本来就返回 `Skip`，所以剪枝的合法前提是：
    /// **命中前缀的路径，本来就一个单元都产不出来**。这条测试直接验这个前提。
    #[test]
    fn skip_prefix_directories_produce_no_units() {
        // Temp 归「清垃圾」管：整棵子树不产出任何单元
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "AppData", "Local", "Temp"])),
            RootDecision::Skip
        );
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "AppData", "Local", "Temp", "x"])),
            RootDecision::Skip
        );
        // 任意用户、任意 AppData 分支（Local / Roaming / LocalLow）都算
        assert_eq!(
            unit_root_decision(&segments(&["Users", "Bob", "AppData", "Roaming", "Temp", "y"])),
            RootDecision::Skip
        );
        // ProgramData\Microsoft 是系统组件的家，同样不产出单元
        assert_eq!(
            unit_root_decision(&segments(&["ProgramData", "Microsoft"])),
            RootDecision::Skip
        );
        // 反例：别的地方叫 Temp / Microsoft 的目录不受影响，不能被一起剪掉
        assert_ne!(
            unit_root_decision(&segments(&["Temp"])),
            RootDecision::Skip,
            "盘符根下的 Temp 是用户自己建的目录，不能跳"
        );
        assert_ne!(
            unit_root_decision(&segments(&["Dump", "Microsoft"])),
            RootDecision::Skip,
            "不在 ProgramData 下的 Microsoft 不受这条规则影响"
        );
    }

    /// Windows 整体一个单元，内部（含 winsxs）一律跳过，不能拆出几百个单元。
    #[test]
    fn windows_subtree_is_skipped_and_reported_as_one_unit() {
        assert_eq!(
            unit_root_decision(&segments(&["Windows"])),
            RootDecision::Root(UnitKind::System)
        );
        assert_eq!(
            unit_root_decision(&segments(&["Windows", "WinSxS", "x64_abc"])),
            RootDecision::Skip
        );
        assert_eq!(
            unit_root_decision(&segments(&["Windows", "System32", "drivers"])),
            RootDecision::Skip
        );
    }

    /// 回收站、系统卷信息在任何层级都不产出单元。
    #[test]
    fn recycle_bin_and_system_volume_information_are_skipped() {
        assert_eq!(
            unit_root_decision(&segments(&["$Recycle.Bin", "S-1-5-21"])),
            RootDecision::Skip
        );
        assert_eq!(
            unit_root_decision(&segments(&["System Volume Information"])),
            RootDecision::Skip
        );
    }

    /// Windows 体积补算事件里的 path，必须和单元自己的 path 逐字节相同。
    ///
    /// 【为什么专门为这个写测试】
    /// 前端收到补算事件后是拿 `path` 去比对单元那一行的。这两处路径若各自
    /// `format!` 拼出来，一旦哪边反斜杠转义写错（多一个或少一个），前端就永远
    /// 匹配不上 —— 表现是「Windows 那一行一直显示 0 字节」，没有任何报错。
    /// 这个坑踩过一次（`C:\\Windows` vs `C:\Windows`），所以：
    ///   1. 生产代码两处都走 `windows_unit_path()`，从结构上杜绝不一致；
    ///   2. 这里直接断言这个函数产出的形状，防止有人改函数内部实现写出双斜杠。
    #[test]
    fn windows_backfill_path_matches_unit_path() {
        let path = windows_unit_path('C');
        // 单反斜杠的 `C:\Windows`，不是 `C:\\Windows`
        assert_eq!(path, "C:\\Windows");
        assert_eq!(path.matches('\\').count(), 1);

        // 前端的归一化是「反斜杠统一成斜杠再小写」，这里顺带确认归一化后形状稳定
        assert_eq!(path.replace('\\', "/").to_lowercase(), "c:/windows");
    }

    /// AppData 下的临时目录归「清垃圾」管，深度清理不能重复报一遍。
    ///
    /// 同一个 AppData 下的其他软件目录必须照旧成单元 —— 这条跳过只针对 `Temp`，
    /// 别把 AppData 整片都吃掉（那是清理大头）。
    #[test]
    fn appdata_temp_is_skipped_but_other_appdata_software_remains() {
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "AppData", "Local", "Temp"])),
            RootDecision::Skip
        );
        // Temp 里面的子目录也一起跳，否则会冒出「Temp\chrome_profile」这种单元
        assert_eq!(
            unit_root_decision(&segments(&[
                "Users", "TestUser", "AppData", "Local", "Temp", "ChromeProfile"
            ])),
            RootDecision::Skip
        );
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "AppData", "Roaming", "Temp"])),
            RootDecision::Skip
        );
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "AppData", "Local", "SomeApp"])),
            RootDecision::Root(UnitKind::UserData)
        );
        // 盘符根下用户自建的 Temp 不在规则里，它是正常目录
        assert_eq!(
            unit_root_decision(&segments(&["Temp", "SomeProject"])),
            RootDecision::Root(UnitKind::Other)
        );
    }

    /// ProgramData\Microsoft 里是 Defender、Store 这类系统组件，整块跳过。
    #[test]
    fn programdata_microsoft_is_skipped() {
        assert_eq!(
            unit_root_decision(&segments(&["ProgramData", "Microsoft"])),
            RootDecision::Skip
        );
        assert_eq!(
            unit_root_decision(&segments(&["ProgramData", "Microsoft", "Windows Defender"])),
            RootDecision::Skip
        );
        // ProgramData 下其他厂商的目录照旧按一级子目录切
        assert_eq!(
            unit_root_decision(&segments(&["ProgramData", "SomeVendor"])),
            RootDecision::Root(UnitKind::Program)
        );
    }

    /// 程序目录按一级子目录切；整个 Program Files 不作为一个单元。
    #[test]
    fn program_files_split_by_first_level_child() {
        assert_eq!(
            unit_root_decision(&segments(&["Program Files", "SomeApp"])),
            RootDecision::Root(UnitKind::Program)
        );
        assert_eq!(
            unit_root_decision(&segments(&["Program Files"])),
            RootDecision::NotRoot
        );
        assert_eq!(
            unit_root_decision(&segments(&["Program Files (x86)", "SomeApp"])),
            RootDecision::Root(UnitKind::Program)
        );
    }

    /// 用户目录要钻到「文档里的项目文件夹」这一层，整份用户配置不能当单元。
    #[test]
    fn user_profile_drills_down_to_project_folders() {
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser"])),
            RootDecision::NotRoot
        );
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "Documents"])),
            RootDecision::NotRoot
        );
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "Documents", "SomeProject"])),
            RootDecision::Root(UnitKind::UserData)
        );
    }

    /// `\Users\Default` 是新建账户的模板，不能当用户资料列出来。
    ///
    /// 真机实测：`C:\Users\Default\Pictures\Nitro`（15.8MB 的贴纸素材）被扫成了
    /// 「照片和文档」的一项。用户看到会以为那是自己的照片，实际上它属于模板账户。
    #[test]
    fn default_user_profile_is_skipped() {
        assert_eq!(
            unit_root_decision(&segments(&["Users", "Default", "Pictures", "Nitro"])),
            RootDecision::Skip
        );
        assert_eq!(
            unit_root_decision(&segments(&["Users", "Default User", "Documents"])),
            RootDecision::Skip
        );
        // 真实用户目录不受影响
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "Pictures", "Nitro"])),
            RootDecision::Root(UnitKind::UserData)
        );
    }

    /// 包管理器依赖目录里的链接不算「已在别处」。
    ///
    /// 真机实测：`.dsh\profiles\node_modules__stale-*\` 和几个前端项目的 `node_modules`
    /// 一共报出 2511 条，其中 2500 条是这类内部软链，真正被搬走的目录只有 11 个。
    /// 层级浅是挡不住它们的原因 —— 只靠深度上限治不了这个。
    #[test]
    fn dependency_tree_links_are_not_reported_as_moved() {
        for path in [
            "C:\\Users\\TestUser\\.dsh\\profiles\\node_modules__stale-2026-11-07\\@babel\\runtime",
            "C:\\Users\\TestUser\\.dsh\\profiles\\desktop\\node_modules\\@anthropic-ai\\sdk",
            "C:\\Users\\TestUser\\Downloads\\dsh-free-search-master\\node_modules\\@aws-sdk\\client-s3",
            "C:\\proj\\app\\NODE_MODULES\\pkg",
            "C:\\proj\\app\\bower_components\\lib",
        ] {
            assert!(
                is_inside_dependency_tree(path),
                "{} 应被认成依赖目录里的内部链接",
                path
            );
        }
        // 真正要报出来的那些不能被误伤
        for path in [
            "C:\\Users\\TestUser\\Documents\\Tencent Files",
            "C:\\Users\\TestUser\\Documents\\WeChat Files",
            "C:\\Program Files (x86)\\ByteDance\\douyin",
            "C:\\Program Files\\Cisco Packet Tracer 8.2.0",
        ] {
            assert!(
                !is_inside_dependency_tree(path),
                "{} 是真被搬走的目录，不能被当成依赖",
                path
            );
        }
    }

    /// 体积门槛：软件和游戏恰好 200MB 算达标，少 1 字节不算。
    #[test]
    fn unit_size_threshold_is_two_hundred_megabytes() {
        assert!(!is_unit_large_enough(UNIT_SIZE_THRESHOLD - 1, UnitKind::Program));
        assert!(is_unit_large_enough(UNIT_SIZE_THRESHOLD, UnitKind::Program));
        assert!(is_unit_large_enough(UNIT_SIZE_THRESHOLD, UnitKind::Game));
        assert_eq!(UNIT_SIZE_THRESHOLD, 200 * 1024 * 1024);
    }

    /// 用户资料按 20MB 这一档算。
    ///
    /// 修的是真机上的「文档照片扫不出来」：一整个作业文件夹、一整年的照片
    /// 都只有几十 MB，按软件的 200MB 卡，用户那一栏永远是空的。
    #[test]
    fn user_data_uses_the_lower_threshold() {
        // 200MB 的软件目录照样过，说明低门槛只作用于用户资料
        assert!(is_unit_large_enough(30 * 1024 * 1024, UnitKind::UserData));
        assert!(!is_unit_large_enough(30 * 1024 * 1024, UnitKind::Program));
        // 20MB 边界
        assert!(is_unit_large_enough(UNIT_SIZE_THRESHOLD_USER_DATA, UnitKind::UserData));
        assert!(!is_unit_large_enough(UNIT_SIZE_THRESHOLD_USER_DATA - 1, UnitKind::UserData));
        // 几 MB 的空文件夹和小截图仍然挡在外面，免得列表里全是碎片
        assert!(!is_unit_large_enough(5 * 1024 * 1024, UnitKind::UserData));
    }

    /// 个人文件夹里的东西按 5MB 算，AppData 里的软件数据仍按 200MB。
    ///
    /// 这条是防回归的关键：门槛一降，AppData 底下成百上千个软件目录会全冒出来，
    /// 缓存栏被几 MB 的碎片淹掉，真正占地方的反而看不见了。
    #[test]
    fn personal_folders_relax_the_threshold_but_appdata_does_not() {        // 用户自己整理的六个位置：5MB 就算数
        for dir in ["Documents", "Desktop", "Downloads", "Pictures", "Videos", "Music"] {
            let path = format!("C:\\Users\\TestUser\\{}\\作业", dir);
            assert!(
                passes_size_threshold(&path, 6 * 1024 * 1024, UnitKind::UserData),
                "{} 里的 6MB 目录应该能列出来",
                dir
            );
            assert!(
                !passes_size_threshold(&path, 4 * 1024 * 1024, UnitKind::UserData),
                "{} 里的 4MB 目录仍然要筛掉",
                dir
            );
        }
        // AppData 是软件私有数据，不享受低门槛
        assert!(!passes_size_threshold(
            "C:\\Users\\TestUser\\AppData\\Local\\SomeApp",
            6 * 1024 * 1024,
            UnitKind::UserData
        ));
        // 软件和游戏一律 200MB，和路径无关
        assert!(!passes_size_threshold(
            "C:\\Users\\TestUser\\Documents\\Something",
            6 * 1024 * 1024,
            UnitKind::Program
        ));
        // 别的盘上同样成立：不是只有 C 盘才认
        assert!(passes_size_threshold(
            "D:\\Users\\TestUser\\Documents\\作业",
            6 * 1024 * 1024,
            UnitKind::UserData
        ));
        // 名字像但不是那六个位置（例如 Downloads 的兄弟目录）不算
        assert!(!passes_size_threshold(
            "C:\\Users\\TestUser\\Downloads2\\x",
            6 * 1024 * 1024,
            UnitKind::UserData
        ));
    }

    /// 管理员模式（MFT）与普通模式（目录遍历）必须对个人目录给出一致结论。
    ///
    /// MFT 那边拿到的段数组不含盘符，普通模式拿的是完整路径。两条路各用各的判断函数，
    /// 这里把典型样本各验一遍，确保任何一边退化成「恒定 false」都会被立刻抓住。
    #[test]
    fn both_scan_paths_agree_on_personal_dir() {
        // MFT 段数组（无盘符）：命中六个位置之一就是 true，用户名随便什么都行
        for dir in ["Documents", "Desktop", "Downloads", "Pictures", "Videos", "Music"] {
            let segs = ["users", "someuser", dir, "作业"];
            assert!(
                is_under_personal_dir_segments(&segs),
                "MFT 段数组应认出 users/<名>/{}",
                dir
            );
        }
        // MFT：AppData 下不是个人目录；大小写不敏感
        assert!(!is_under_personal_dir_segments(&["users", "acer", "AppData", "Local"]));
        assert!(is_under_personal_dir_segments(&["USERS", "TestUser", "DOCUMENTS", "x"]));
        // 段数不够（没有第三段）不能崩，也不能误判为 true
        assert!(!is_under_personal_dir_segments(&["users", "acer"]));

        // 普通模式完整路径：同一类目录，判定结果必须和上面一致
        assert!(is_under_personal_dir("C:\\Users\\TestUser\\Documents\\作业"));
        assert!(!is_under_personal_dir("C:\\Users\\TestUser\\AppData\\Local\\腾讯"));
    }

    /// 注册表登记了三层布局里的软件目录时，要切到那一层，而不是只认第二层。
    ///
    /// 修的是真机上的漏扫：`Program Files\\Tencent\\WeGame`、
    /// `Program Files (x86)\\ByteDance\\douyin` 这类布局以前一条都扫不出来。
    #[test]
    fn registered_deep_install_location_becomes_a_unit() {
        let apps = AppRoots::from_locations(vec![
            "program files\\tencent\\wegame".to_string(),
            "program files (x86)\\bytedance\\douyin".to_string(),
        ]);
        assert_eq!(
            unit_root_decision_with(&segments(&["Program Files", "Tencent", "WeGame"]), Some(&apps)),
            RootDecision::Root(UnitKind::Program)
        );
        assert_eq!(
            unit_root_decision_with(
                &segments(&["Program Files (x86)", "ByteDance", "douyin"]),
                Some(&apps)
            ),
            RootDecision::Root(UnitKind::Program)
        );
        // 厂商抽屉本身底下还有登记，不能整块报成一个假软件
        assert_eq!(
            unit_root_decision_with(&segments(&["Program Files", "Tencent"]), Some(&apps)),
            RootDecision::NotRoot
        );
    }

    /// 公共运行时目录永远不单独成单元，哪怕它自己就有好几个 GB。
    #[test]
    fn shared_runtime_folders_never_become_units() {
        assert_eq!(
            unit_root_decision(&segments(&["Program Files (x86)", "Microsoft"])),
            RootDecision::NotRoot
        );
        assert_eq!(
            unit_root_decision(&segments(&["Program Files (x86)", "Windows Kits"])),
            RootDecision::NotRoot
        );
        assert_eq!(
            unit_root_decision(&segments(&["Program Files (x86)", "Common Files"])),
            RootDecision::NotRoot
        );
        assert_eq!(
            unit_root_decision(&segments(&["ProgramData", "Package Cache"])),
            RootDecision::NotRoot
        );
    }

    /// `AppData\\Local\\Programs` 是抽屉，里面的每个软件才是单元。
    ///
    /// 不把 programs 列进容器名单时，整个 Programs 会变成一个十几 GB 的用户数据单元，
    /// 里面装着的软件一个都看不到。
    #[test]
    /// `AppData\Local\Programs` 这个抽屉本身不是单元，里面每个软件目录才是。
    fn appdata_local_programs_drills_down_to_each_app() {
        assert_eq!(
            unit_root_decision(&segments(&["Users", "TestUser", "AppData", "Local", "Programs"])),
            RootDecision::NotRoot
        );
        // Windows 把这个抽屉专门留给按装即用的软件，里面装的就是程序而不是用户资料
        assert_eq!(
            unit_root_decision(&segments(&[
                "Users", "TestUser", "AppData", "Local", "Programs", "SomeApp"
            ])),
            RootDecision::Root(UnitKind::Program)
        );
        // 其他 AppData 子目录仍然按用户资料处理，不能一律当软件
        assert_eq!(
            unit_root_decision(&segments(&[
                "Users", "TestUser", "AppData", "Roaming", "SomeApp"
            ])),
            RootDecision::Root(UnitKind::UserData)
        );
    }

    /// 盘符前缀要剥干净，否则注册表里的绝对路径和切分逻辑手里的相对路径永远对不上。
    #[test]
    fn install_location_drops_drive_and_separators() {
        assert_eq!(strip_drive_prefix("c:\\program files\\tencent"), "program files\\tencent");
        assert_eq!(strip_drive_prefix("D:/Games/SomeGame/"), "Games\\SomeGame");
    }

    /// 注册表登记过的用户目录软件要按「软件」算，不能沉进大文件栏。
    ///
    /// `AppData\Local\Programs\DeepSeek Harness` 这种按装即用的软件把整个程序装在
    /// 自己家目录里，光看路径像用户数据；只有注册表知道它是一个装好的软件。
    #[test]
    fn registered_appdata_app_becomes_a_program_unit() {
        let apps = AppRoots::from_locations(vec![
            "users\\acer\\appdata\\local\\programs\\deepseek harness".to_string(),
        ]);
        assert_eq!(
            unit_root_decision_with(
                &segments(&["Users", "TestUser", "AppData", "Local", "Programs", "DeepSeek Harness"]),
                Some(&apps)
            ),
            RootDecision::Root(UnitKind::Program)
        );
        // 没登记的兄弟目录在 Programs 抽屉下同样算程序（Windows 把这个抽屉专门留给软件）
        assert_eq!(
            unit_root_decision_with(
                &segments(&["Users", "TestUser", "AppData", "Local", "Programs", "SomeApp"]),
                Some(&apps)
            ),
            RootDecision::Root(UnitKind::Program)
        );
        // 别的 AppData 子目录没有登记，仍然按用户资料处理
        assert_eq!(
            unit_root_decision_with(
                &segments(&["Users", "TestUser", "AppData", "Roaming", "SomeApp"]),
                Some(&apps)
            ),
            RootDecision::Root(UnitKind::UserData)
        );
    }

    /// 风险等级与盘符无关：同一个相对路径在 D 盘和 C 盘结论一致。
    #[test]
    fn unit_risk_level_is_drive_independent() {
        // Windows 整块永远锁定，且与盘符无关：D 盘的 Windows 一样是系统。
        assert_eq!(compute_unit_risk_level("D:\\Windows", "system"), 5, "Windows 单元必须锁定");

        // 游戏是本产品的主要清理对象，放行。
        assert_eq!(compute_unit_risk_level("E:\\Games\\SomeGame", "game"), 3, "游戏目录是主要清理对象");

        // 普通软件目录也放行 —— 用户要的就是卸载不用的程序。
        assert_eq!(
            compute_unit_risk_level("D:\\Program Files\\SomeApp", "program"),
            3,
            "普通软件目录是本产品的主要清理对象"
        );

        // 运行环境不一样：删了别的软件立刻起不来，给黄牌。
        assert_eq!(
            compute_unit_risk_level("C:\\Program Files\\Python311", "program"),
            4,
            "运行环境可删但不建议"
        );
        assert_eq!(
            compute_unit_risk_level("C:\\Program Files (x86)\\Microsoft\\EdgeWebView", "program"),
            4,
            "WebView2 运行时同样只给黄牌"
        );

        // 用户数据删了就真的没有了。
        assert_eq!(
            compute_unit_risk_level("D:\\Users\\Me\\Documents", "userdata"),
            4,
            "用户数据删了就找不回来"
        );

        // 盘符根下的同名文件才是系统文件本身；根下的散文件多是用户的视频镜像。
        assert_eq!(compute_unit_risk_level("C:\\pagefile.sys", "loose_file"), 5, "页面文件是系统关键文件");
        assert_eq!(compute_unit_risk_level("D:\\某个电影.mkv", "loose_file"), 2, "盘符根散文件多是用户媒体");
    }

    /// 联接删了不腾空间，还会让程序找不到数据，所以必须锁死。
    #[test]
    fn link_unit_is_locked() {
        // 联接从「锁死不给删」改成「可删但不建议」（4 档）：
        // 删它只是删掉指路牌，实体还在别的盘上，但那个软件从此找不到自己的数据。
        assert_eq!(
            compute_unit_risk_level("C:\\Users\\Me\\Documents\\Tencent Files", "link"),
            4
        );
        assert_eq!(UnitKind::Link.as_str(), "link");
    }

    /// 并行遍历与单线程遍历必须产出完全一致的单元。
    ///
    /// 【两层验证，缺一不可】
    /// 1) 严格层：自己搭一棵静态目录树（内容固定、扫描期间不会变），
    ///    并行与串行必须**逐字节相同**。这一层排除「并行漏算/重复算」。
    /// 2) 全盘层：扫真实 C 盘，只比「有哪些单元」的路径集合 —— 体积会因两次
    ///    扫描之间（相隔几十秒）磁盘自身在写日志/缓存而抖动，那是真机在动，
    ///    不是并行算错。若拿体积逐字节比，一条正在写的日志就能让测试误报。
    #[test]
    #[ignore]
    /// 临时基准：不调 entry.metadata()，只用 DirEntry 自带属性，量能省多少。
    fn diag_no_metadata() {
        use std::fs;
        let t0 = std::time::Instant::now();
        let mut n = 0u64;
        for entry in walkdir::WalkDir::new("C:\\")
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
        {
            // 只做 DirEntry 自带的事，不额外发系统调用
            let _ = entry.path();
            n += 1;
        }
        println!("DIAG bare-walk files={} elapsed={}ms", n, t0.elapsed().as_millis());

        let t1 = std::time::Instant::now();
        let mut n2 = 0u64;
        for entry in walkdir::WalkDir::new("C:\\")
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
        {
            if entry.metadata().is_ok() { n2 += 1; }
        }
        println!("DIAG with-metadata files={} elapsed={}ms", n2, t1.elapsed().as_millis());
    }

    /// 临时基准：只量并行扫描 C 盘的真实耗时，不比对内容。跑完即删。
    #[test]
    #[ignore]
    fn diag_parallel_timing() {
        let apps = AppRoots::from_index(&super::super::app_index::AppIndex::load());
        let root = "C:\\";
        let scanned = std::sync::atomic::AtomicU64::new(0);
        // 分段计时：先单独量 Windows 体积统计，再量其余遍历
        let win_t = std::time::Instant::now();
        let (wsize, wcount, _) = windows_volume_estimate(Path::new("C:\\Windows"));
        let win_ms = win_t.elapsed().as_millis();

        let t0 = std::time::Instant::now();
        let par = walk_dir_units(Path::new(root), root, 0, &apps, 'C', &scanned);
        let ms = t0.elapsed().as_millis();
        println!(
            "DIAG depth={} units={} files={} walk_elapsed={}ms win_estimate={}ms({}files) total={}ms",
            UNIT_FORK_DEPTH,
            par.aggregates.len(),
            scanned.load(AtomicOrdering::Relaxed),
            ms,
            win_ms,
            wcount,
            ms + win_ms
        );
        let _ = wsize;
    }

    /// 并行遍历与单线程遍历必须产出完全一致的单元。
    ///
    /// 两层验证：静态目录树逐字节比对；真实 C 盘比单元路径集合。
    #[test]
    #[ignore]
    fn parallel_walk_matches_sequential() {
        use std::collections::HashMap as Map;
        use std::io::Write;

        // ---- 第 1 层：静态目录树，严格逐字节 ----
        // 不放在系统 temp：这台机器上 temp 目录受沙箱限制不可写（会拒绝访问），
        // 改用 crate 自己的构建目录，测试结束清理。
        let base = std::env::current_dir()
            .unwrap()
            .join(".parity-fixture");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("a/b/c")).unwrap();
        std::fs::create_dir_all(base.join("d")).unwrap();
        std::fs::create_dir_all(base.join("e/f")).unwrap();
        // 个人目录根（depth 3 的 `Users\<名>\<六个之一>`）：专门验证
        // `accumulate_loose_file` 这条散文件路径在并行分叉后不被 merge 丢。
        // 之前 fixture 只有 a/d/e 三棵树，没有一棵命中 `is_personal_dir_root_path`，
        // 散文件路径等于没被严格层覆盖 —— 所以 real 层那个 635 vs 634 差一根查不到
        // 到底是「云占位口径」还是「并行 merge 丢键」。这里自己造一个非云占位散文件，
        // 让两条路径都必须把它收成 loose_file 单元，谁丢谁错，一目了然。
        std::fs::create_dir_all(base.join("Users/TestUser/Desktop")).unwrap();
        // 造不同扩展名、不同大小的文件，让单元判定（含类型占比）真正跑起来
        for (rel, size) in [
            ("a/one.png", 3000usize), ("a/b/two.jpg", 5000),
            ("a/b/c/three.docx", 8000), ("d/x.exe", 6000),
            ("d/y.dll", 4000), ("e/f/z.mp4", 12000), ("e/f/w.txt", 100),
            ("Users/TestUser/Desktop/我的书.pdf", 9000),
        ] {
            let mut f = std::fs::File::create(base.join(rel)).unwrap();
            f.write_all(&vec![b'x'; size]).unwrap();
        }
        let apps = AppRoots::from_index(&super::super::app_index::AppIndex::load());
        let root = base.to_string_lossy().to_string();
        let root = root.trim_end_matches('\\');
        let root_with_sep = format!("{}\\", root);

        // 串行参考（与并行用同一套 accumulate_walkdir_file 判定）
        fn walk_ref(dir: &Path, root: &str, apps: &AppRoots, drive_letter: char,
                    agg: &mut Map<String, UnitAggregate>, links: &mut Vec<DiskUnit>) {
            // 【为什么这一段不能省「本目录自己的路径段」】
            // 早前这里是逐文件拆路径，并且只在文件上算段。那样有两个漏洞：
            // 一是同一个目录几十万文件重复拆路径（慢，靠并行也补不回来）；
            // 二是「个人目录根」（Users\<名>\OneDrive 这类）下的散文件会被判成
            // 「无归属」——因为它只算了文件的父目录段，却没像生产代码那样
            // 单独处理这一类目录。实测参考实现因此少扫一个文件，把并行版误报成 bug。
            //
            // 现在参考实现与生产代码走同一套判定、但**路径算法仍然不同**
            //（这里逐层拼，生产代码按目录缓存），交叉验证的意义还在。
            let segs: Vec<String> = match dir.strip_prefix(root) {
                Ok(rel) => rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect(),
                Err(_) => Vec::new(),
            };
            let per_file = segs.is_empty() || is_personal_dir_root_path(&segs);
            let dir_unit = if per_file {
                None
            } else {
                resolve_dir_unit(root, &segs, Some(apps))
            };

            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for entry in rd.filter_map(|e| e.ok()) {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    // 联接要像生产代码一样收集成「已在别处」一行，不能直接丢。
                    let p = entry.path().to_string_lossy().to_string();
                    if !is_inside_dependency_tree(&p) {
                        if let Some(t) = cross_drive_link_target(&entry.path(), drive_letter) {
                            links.push(link_unit(p, entry.file_name().to_string_lossy().to_string(), t));
                        }
                    }
                    continue;
                }
                if ft.is_dir() {
                    // 与生产代码一致：Windows 整棵子树只算一个 System 单元，
                    // 用一次轻量统计拿体积，不再逐文件递归。
                    let mut child_segs = segs.clone();
                    child_segs.push(entry.file_name().to_string_lossy().to_string());
                    if child_segs.len() == 1
                        && child_segs[0].eq_ignore_ascii_case("windows")
                    {
                        let (size, count, modified) = windows_volume_estimate(&entry.path());
                        let path = format!("{}Windows", root);
                        let key = path.to_ascii_lowercase();
                        let aggregate = agg.entry(key).or_insert_with(|| UnitAggregate {
                            path: path.clone(),
                            kind: UnitKind::System,
                            size: 0,
                            file_count: 0,
                            modified: 0,
                            extensions: HashMap::new(),
                        });
                        aggregate.size = size;
                        aggregate.file_count = count;
                        aggregate.modified = modified;
                        continue;
                    }
                    walk_ref(&entry.path(), root, apps, drive_letter, agg, links);
                    continue;
                }
                if !ft.is_file() { continue; }
                let Ok(md) = entry.metadata() else { continue };
                // 云占位文件（OneDrive / 云盘「仅在线」）必须跳过：生产代码在
                // walk_dir_units 里就是这样过滤的。参考实现原先漏了这一步，
                // 于是把 `C:\Users\TestUser\OneDrive\OneDrive 入门.pdf` 收成单元，
                // 比生产实现多出 1 条（635 vs 634）。这是参考实现的缺陷，
                // 不是按目录优化引入的问题。补上后两条路径口径一致。
                if crate::scanner::big_files::has_cloud_placeholder_attributes(
                    file_metadata_attributes(&md),
                ) {
                    continue;
                }
                let modified = md.modified().ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64).unwrap_or(0);
                if per_file {
                    accumulate_loose_file(agg, &segs, md.len(), modified, &entry.path());
                } else {
                    // 与生产代码同一口径：只传扩展名，不传整条路径。
                    let file_name = entry.file_name();
                    let extension = file_name
                        .to_str()
                        .and_then(|name| name.rsplit_once('.'))
                        .map(|(_, ext)| ext);
                    accumulate_walkdir_file(agg, dir_unit.as_ref(), md.len(), modified, extension);
                }
            }
        }
        let mut ref_agg: Map<String, UnitAggregate> = Map::new();
        let mut ref_links: Vec<DiskUnit> = Vec::new();
        walk_ref(&base, &root_with_sep, &apps, 'C', &mut ref_agg, &mut ref_links);
        let scanned = std::sync::atomic::AtomicU64::new(0);
        let par = walk_dir_units(&base, &root_with_sep, 0, &apps, 'C', &scanned);

        let mut ref_sig: Vec<(String, u64, u64)> = ref_agg.values()
            .map(|a| (a.path.to_lowercase(), a.size, a.file_count)).collect();
        let mut par_sig: Vec<(String, u64, u64)> = par.aggregates.values()
            .map(|a| (a.path.to_lowercase(), a.size, a.file_count)).collect();
        ref_sig.sort();
        par_sig.sort();
        assert_eq!(ref_sig, par_sig, "静态目录树上并行与串行必须逐字节一致");
        // 文件数从 7 变 8：新增了 personal dir root 下的散文件 `我的书.pdf`
        assert!(scanned.load(AtomicOrdering::Relaxed) == 8, "并行扫描的文件计数应为 8");
        println!("DIAG fixture-ok {}", ref_sig.len());
        let _ = std::fs::remove_dir_all(&base);

        // ---- 第 2 层：真实 C 盘，只比单元路径集合 ----
        let croot = "C:\\";
        let mut cref: Map<String, UnitAggregate> = Map::new();
        let mut cref_links: Vec<DiskUnit> = Vec::new();
        walk_ref(Path::new(croot), croot, &apps, 'C', &mut cref, &mut cref_links);
        let scanned2 = std::sync::atomic::AtomicU64::new(0);
        let cpar = walk_dir_units(Path::new(croot), croot, 0, &apps, 'C', &scanned2);

        let mut ref_paths: Vec<String> = cref.values().map(|a| a.path.to_lowercase()).collect();
        let mut par_paths: Vec<String> = cpar.aggregates.values().map(|a| a.path.to_lowercase()).collect();

        ref_paths.sort();
        par_paths.sort();
        // 先报差异项再断言：只喊「不一致」没法定位是哪一类目录被判错。
        let only_ref: Vec<&String> = ref_paths.iter().filter(|x| !par_paths.contains(x)).collect();
        let only_par: Vec<&String> = par_paths.iter().filter(|x| !ref_paths.contains(x)).collect();
        if !only_ref.is_empty() || !only_par.is_empty() {
            println!("DIAG only_ref({}): {:?}", only_ref.len(), &only_ref[..only_ref.len().min(6)]);
            println!("DIAG only_par({}): {:?}", only_par.len(), &only_par[..only_par.len().min(6)]);
        }
        assert_eq!(ref_paths, par_paths, "C 盘单元集合必须一致（{} vs {}）", ref_paths.len(), par_paths.len());

        let mut ref_l: Vec<String> = cref_links.iter().map(|u| u.path.to_lowercase()).collect();
        let mut par_l: Vec<String> = cpar.links.iter().map(|u| u.path.to_lowercase()).collect();
        ref_l.sort(); par_l.sort();
        // 联接集合可能因两次扫描之间用户搬动而变化，这里只要求并行不凭空多/少：
        // 用差集报告，超过 3 条才算失败（正常是 0）。
        let only_par: Vec<&String> = par_l.iter().filter(|x| !ref_l.contains(x)).collect();
        assert!(only_par.len() <= 3, "并行多报了联接: {:?}", only_par);
        println!("DIAG real-ok units={} links_ref={} links_par={}", par_paths.len(), ref_l.len(), par_l.len());
    }

}



