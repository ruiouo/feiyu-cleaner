// ============================================================================
// 删除安全保护常量（delete_engine 和 enhanced_delete 共享）
// 避免两个引擎各自维护不一致的保护列表
// ============================================================================

/// 盘符后紧跟的第一层系统根目录（小写，不含盘符、不含前导反斜杠），整根锁死。
///
/// 只有 `<盘符>:\<根目录>...` 才算系统路径：`D:\program files\...` 会被拦，
/// `D:\backup\c\program files\...` 这种普通目录不会（program files 前还有一层）。
/// 旧实现把前缀写成 `c:\...` 写死盘符，D/E 盘上的同名目录一条都不受保护。
///
/// 注意 `windows` **不在**这一列：windows 根下只有 system32/winsxs 等核心子目录
/// 是不可删的，`windows\temp`、`windows\prefetch`、`windows\softwaredistribution\download`
/// 本来就是清理引擎允许清的目标，整根锁死会把它们一起误杀。
const PROTECTED_ROOT_DIRS: &[&str] = &[
    "recovery",
    "$recycle.bin",
    // 旧版 Windows 安装（系统升级后保留约 10 天用于回退旧版本）。
    // 这些目录归系统所有、内部权限不一致：直接 remove_dir_all 会在中途失败并留下
    // "删一半"的状态，而清理它们只有磁盘清理 / 存储感知两个受支持的入口。
    // 前端已把该分类标为系统托管、不提供删除，这里是第二道闸门，防止有别的路径绕过去。
    "windows.old",
    "$windows.~bt",
    "$windows.~ws",
];

/// `Program Files` 下不能整个删掉的系统子树（不含盘符、不含前导反斜杠）。
///
/// 为什么不能把 `program files` 整根锁死：深度清理的主要用途就是帮用户卸载不用的
/// 程序和游戏，而绝大多数软件都装在 `Program Files` 下。整根锁死等于把功能做废。
/// 反过来，`Program Files` 本身、以及下面这几棵系统自己的子树，删了会直接坏系统，
/// 必须拦住。其余一层子目录（`Program Files\某个软件`）一律放行。
const PROGRAM_FILES_SYSTEM_SUBDIRS: &[&str] = &[
    "program files\\windowsapps",
    "program files\\windows defender",
    "program files\\windows defender advanced threat protection",
    "program files\\windows nt",
    "program files\\windows media player",
    "program files\\internet explorer",
    "program files\\common files",
    "program files\\windows sidebar",
    "program files\\windows journal",
    "program files\\windows mail",
    "program files\\reference assemblies",
    "program files\\msbuild",
    "program files (x86)\\windowsapps",
    "program files (x86)\\windows defender",
    "program files (x86)\\windows defender advanced threat protection",
    "program files (x86)\\windows nt",
    "program files (x86)\\windows media player",
    "program files (x86)\\internet explorer",
    "program files (x86)\\common files",
    "program files (x86)\\windows sidebar",
    "program files (x86)\\windows journal",
    "program files (x86)\\windows mail",
    "program files (x86)\\reference assemblies",
    "program files (x86)\\msbuild",
];

/// 「目录本身不能删，但内部子目录可以清」的软件安装根。
///
/// 【为什么从 `PROGRAM_FILES_SYSTEM_SUBDIRS` 里挪出来】
/// 原来 `microsoft office` 放在上面那张「整棵子树都锁」的表里，于是
/// `Program Files\Microsoft Office\root\Office16\msipc\zh-CN` 这类语言包、
/// 组件目录全被判成「系统程序目录」，界面上直接灰掉、点不动。
/// 但 Office 是用户自己装的软件，不是 Windows 系统组件 —— 用户想清掉多余的
/// 语言包是很正常的需求，把整棵树锁死属于误伤。
///
/// 正确口径和 `Program Files` 本身一致：安装根不能整个删（那是卸载，得走
/// 系统卸载流程），但里面的一层子目录要放行。这样「清语言包 / 清缓存」能做，
/// 「误删整个 Office」仍然被拦。
const PROGRAM_FILES_APP_ROOTS: &[&str] = &[
    "program files\\microsoft office",
    "program files (x86)\\microsoft office",
];

/// 只保护系统根目录下的特定子路径（不含盘符、不含前导反斜杠）。
/// 例：users\default、users\public\desktop、programdata\microsoft\windows。
/// `programdata\microsoft\windows defender` 单独一条 —— 它和 `programdata\microsoft\windows`
/// 之间是空格不是反斜杠，`\` 边界判断会漏掉 defender 整支，必须显式列出。
const PROTECTED_SUB_PATHS: &[&str] = &[
    "users\\default",
    "users\\public\\desktop",
    "programdata\\microsoft\\windows",
    "programdata\\microsoft\\windows defender",
    // windows 根下的核心子目录：system32 等整支锁死，其余（temp/prefetch/
    // softwaredistribution 等）留给清理引擎。
    "windows\\system32",
    "windows\\syswow64",
    "windows\\winsxs",
    "windows\\servicing",
    "windows\\assembly",
    "windows\\boot",
    "windows\\fonts",
    "windows\\inf",
    "windows\\microsoft.net",
    "windows\\security",
];

/// 路径分隔符。写成常量是为了让下面那些字面量不必数反斜杠。
const SEP: &str = "\\";

/// 用户配置目录前缀，`users\<用户名>` 的判定要用到它。
const USERS_PREFIX: &str = "users\\";

/// `path` 是否等于 `prefix`，或紧跟着 `\` 分隔符。
/// 必须校验边界：否则 "program files" 会误配 "program files (x86)"。
fn starts_with_dir(path: &str, prefix: &str) -> bool {
    if path == prefix {
        return true;
    }
    path.starts_with(prefix) && path.as_bytes().get(prefix.len()) == Some(&b'\\')
}

/// 剥掉盘符（`c:` / `c:\`），返回根后的路径；不是盘符路径返回 None。
/// UNC 路径（`\\server\...`）不在其列 —— 它本来就不属于本地系统盘。
fn strip_drive_root(lower: &str) -> Option<&str> {
    let bytes = lower.as_bytes();
    if bytes.len() < 2 || bytes.get(1) != Some(&b':') {
        return None;
    }
    let rest = lower[2..].trim_start_matches('\\');
    if rest.is_empty() {
        None
    } else {
        Some(rest)
    }
}

/// 判断是否需要拦截删除的系统路径（盘符无关），命中时返回拦截原因。
///
/// 先放行 Windows 清理向导明确允许重建的系统缓存子目录（D3D 缓存等），
/// 再剥盘符看第一层目录是否命中系统根 / 受保护子路径。
pub fn is_system_protected_path(path: &str) -> Option<&'static str> {
    if is_rebuildable_system_cache_path(path) {
        return None;
    }
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    let Some(rest) = strip_drive_root(&normalized) else {
        return None;
    };
    for root in PROTECTED_ROOT_DIRS {
        if starts_with_dir(rest, root) {
            return Some("系统根目录");
        }
    }
    // 这几个根目录「本身」不能删，但下面要能清：windows	emp 之类是清理目标，
    // users\某用户\AppData 下的缓存也要能删。所以这里只做精确匹配，不往下传染。
    const ROOT_DIRS_THEMSELVES_ONLY: &[&str] = &[
        "windows",
        "programdata",
        "users",
        "system volume information",
        "perflogs",
        "recovery",
    ];
    if ROOT_DIRS_THEMSELVES_ONLY.iter().any(|name| rest == *name) {
        return Some("系统根目录");
    }
    // 整个用户配置文件夹（users\<用户名>）本身也不能删：里面是桌面、文档、存档，
    // 删了等于把这个人在这台电脑上的东西全抹掉。再往下一层（文档、下载、某个游戏存档）
    // 才是用户真正想清的东西，放行。
    if let Some(profile) = rest.strip_prefix(USERS_PREFIX) {
        if !profile.is_empty() && !profile.contains(SEP) {
            return Some("用户配置目录");
        }
    }

    // Program Files 只锁「这一层本身」和系统自己的子树：
    // 前者是安装根，后者删了会坏系统；`Program Files\某个软件` 是要放行的。
    if rest == "program files" || rest == "program files (x86)" {
        return Some("程序安装根目录");
    }
    for sub in PROGRAM_FILES_SYSTEM_SUBDIRS {
        if starts_with_dir(rest, sub) {
            return Some("系统程序目录");
        }
    }
    // Office 这类「用户装的软件」只锁安装根本身：整根删等于卸载，要走系统卸载流程；
    // 但里面的语言包 / 组件目录要放行（见 PROGRAM_FILES_APP_ROOTS 的说明）。
    for sub in PROGRAM_FILES_APP_ROOTS {
        if rest == *sub {
            return Some("软件安装根目录");
        }
    }
    for sub in PROTECTED_SUB_PATHS {
        if starts_with_dir(rest, sub) {
            return Some("系统子目录");
        }
    }
    None
}

/// 盘符后第一层目录是不是 `windows`。
///
/// 删除引擎用它在「windows 目录下保护特定扩展名」的判定里替代 `contains("\\windows\\")`：
/// 后者不认盘符根，会把 `D:\backup\windows\foo.dll` 这类普通目录当成系统目录锁死。
pub fn is_system_windows_dir(path: &str) -> bool {
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    match strip_drive_root(&normalized) {
        Some(rest) => starts_with_dir(rest, "windows"),
        None => false,
    }
}

/// 绝对禁止删除的文件名（小写，精确匹配）
pub const PROTECTED_FILES: &[&str] = &[
    // Windows 核心系统文件
    "ntoskrnl.exe",
    "hal.dll",
    "ntdll.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "user32.dll",
    "gdi32.dll",
    "advapi32.dll",
    "shell32.dll",
    "ole32.dll",
    "bootmgr",
    "bcd",
    "ntldr",
    "boot.ini",
    "pagefile.sys",
    "hiberfil.sys",
    "swapfile.sys",
    "desktop.ini",
    "ntuser.dat",
    "usrclass.dat",
    // 社交软件配置文件（防止误删导致数据丢失）
    // 注意：聊天记录数据库文件名（msg.db / micromsg.db / contact.db / publicmsg.db）
    // 已从保护名单移除 —— 聊天记录允许用户主动删除（SocialCleanModule 勾选后走强确认），
    // 这里若继续拦着，界面上的「可删」就永远执行不了。配置类文件保留：
    // 删了 config.data / accinfo.dat 会导致登录态丢失，属于「损坏软件」而非「清理缓存」。
    "config.data",
    "accinfo.dat",
    "emotion.db",
    "favorite.db",
    "nt_db",
    "nt_config",
];

/// 在 Windows 目录下禁止删除的扩展名（小写）
pub const PROTECTED_EXTENSIONS_IN_WINDOWS: &[&str] = &[
    "sys", "dll", "exe", "drv", "ocx", "cpl", "msi", "msp", "msu", "cat", "mum", "manifest",
];

/// 判断是否为 Windows 清理向导明确允许重建的系统缓存子目录。
/// 这些目录位于受保护的系统根目录下，因此删除引擎必须只放行精确子路径，不能放宽整个父目录。
pub fn is_rebuildable_system_cache_path(path: &str) -> bool {
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    [
        "\\windows\\system32\\d3d_cache",
        "\\programdata\\microsoft\\windows defender\\localcopy",
        "\\programdata\\microsoft\\windows defender\\support",
        "\\programdata\\microsoft\\windows defender\\scans\\history\\service",
        // Windows 错误报告的队列与归档目录：只存放崩溃报告，系统会在下次崩溃时重建。
        // 深度扫描会命中 ReportQueue/ReportArchive，这里必须同样放行，否则会扫出来却删不掉。
        "\\programdata\\microsoft\\windows\\wer\\reportqueue",
        "\\programdata\\microsoft\\windows\\wer\\reportarchive",
    ]
    .iter()
    .any(|marker| {
        let Some(start) = normalized.find(marker) else {
            return false;
        };
        let suffix = &normalized[start + marker.len()..];
        let has_drive_root_boundary = start > 0 && normalized.as_bytes()[start - 1] == b':';
        // 必须同时匹配系统盘根目录和完整目录名，避免误放行嵌套伪造路径或 Support2。
        has_drive_root_boundary && (suffix.is_empty() || suffix.starts_with('\\'))
    })
}

#[cfg(test)]
mod tests {
    use super::{is_rebuildable_system_cache_path, is_system_protected_path, is_system_windows_dir};

    /// Office 是用户装的软件，不是 Windows 系统组件。
    /// 安装根本身要锁（整根删等于卸载，得走系统卸载流程），
    /// 但里面的语言包 / 组件目录必须能清 —— 否则用户想删多余的 zh-CN
    /// 语言包时，界面会直接灰掉点不动。
    #[test]
    fn office_install_root_is_locked_but_subdirectories_are_deletable() {
        // 安装根本身：锁
        assert!(is_system_protected_path(r"C:\Program Files\Microsoft Office").is_some());
        assert!(is_system_protected_path(r"C:\Program Files (x86)\Microsoft Office").is_some());

        // 内部子目录：放行（这是本次修复的核心）
        assert!(
            is_system_protected_path(
                r"C:\Program Files\Microsoft Office\root\Office16\msipc\zh-CN"
            )
            .is_none(),
            "Office 的语言包目录不能被当成受保护的系统目录，否则界面会灰掉"
        );
        assert!(
            is_system_protected_path(r"C:\Program Files\Microsoft Office\root\Office16").is_none()
        );

        // 真正的系统子树仍然要锁，别因为改了 Office 就松掉这些
        assert!(is_system_protected_path(r"C:\Program Files\WindowsApps\SomeUwp").is_some());
        assert!(is_system_protected_path(r"C:\Program Files\Common Files\microsoft shared\x").is_some());
    }

    #[test]
    fn matches_only_explicit_cache_directory_boundaries() {
        // 只允许清理向导明确列出的目录，避免相似目录名被误放行。
        assert!(is_rebuildable_system_cache_path(
            r"C:\ProgramData\Microsoft\Windows Defender\Support\MPLog.log"
        ));
        assert!(is_rebuildable_system_cache_path(
            r"C:\ProgramData\Microsoft\Windows Defender\Scans\History\Service\DetectionHistory\entry.bin"
        ));
        assert!(!is_rebuildable_system_cache_path(
            r"C:\ProgramData\Microsoft\Windows Defender\Support2\MPLog.log"
        ));
        // 仿冒目录名不得放行删除。
        assert!(!is_rebuildable_system_cache_path(
            r"C:\ProgramData\Microsoft\Windows Defender\Scans\History\ServiceEvil\entry.bin"
        ));
        assert!(!is_rebuildable_system_cache_path(
            r"C:\ProgramData\Microsoft\Windows Defender\Quarantine\entry.bin"
        ));
        assert!(!is_rebuildable_system_cache_path(
            r"C:\Temp\ProgramData\Microsoft\Windows Defender\Support\entry.bin"
        ));
    }

    /// 保护规则必须盘符无关：D 盘上的 Program Files 同样是程序安装目录。
    #[test]
    fn protected_paths_do_not_depend_on_drive_letter() {
        assert!(is_system_protected_path(r"D:\Program Files\SomeApp\a.dll").is_none());
        assert!(is_system_protected_path(r"D:\Program Files").is_some());
        assert!(is_system_protected_path(r"D:\Program Files\WindowsApps\x").is_some());
        assert!(is_system_protected_path(r"E:\Recovery\boot").is_some());
    }

    /// 深度清理要能卸载软件，Program Files 下的一层软件目录必须放行；
    /// 但同时不能因为放行就把「名字像」的普通目录也当成系统目录锁死/放行。
    #[test]
    fn program_files_subdirectories_are_deletable() {
        assert!(is_system_protected_path(r"C:\Program Files\Steam").is_none());
        assert!(is_system_protected_path(r"C:\Program Files (x86)\SomeGame").is_none());
        // 但 Program Files 本身删了就整台机器的软件全没了，必须拦。
        assert!(is_system_protected_path(r"C:\Program Files").is_some());
        assert!(is_system_protected_path(r"C:\Program Files (x86)").is_some());
    }

    /// `D:ackup\c\windows\system32` 只是名字像，不是系统目录，不能锁死。
    #[test]
    fn lookalike_nested_paths_are_not_protected() {
        assert!(is_system_protected_path(r"D:\backup\c\windows\system32\a.dll").is_none());
        assert!(!is_system_windows_dir(r"D:\backup\windows\foo.dll"));
        assert!(is_system_windows_dir(r"D:\Windows\System32\a.dll"));
    }

    /// 根目录本身要拦，但下面要能清：深度清理扫的就是这些目录里的东西。
    #[test]
    fn root_directories_are_protected_but_their_contents_are_not() {
        assert!(is_system_protected_path(r"C:\Windows").is_some());
        assert!(is_system_protected_path(r"C:\Users").is_some());
        assert!(is_system_protected_path(r"C:\ProgramData").is_some());
        // 整个用户配置目录本身也不能删，但往下一层就是用户自己要清的东西。
        assert!(is_system_protected_path(r"C:\Users\TestUser").is_some());
        assert!(is_system_protected_path(r"C:\Users\TestUser\Downloads\setup.exe").is_none());
        // windows 下的清理目标不该被根目录规则连坐。
        assert!(is_system_protected_path(r"C:\Windows\Temp\a.tmp").is_none());
    }
}


