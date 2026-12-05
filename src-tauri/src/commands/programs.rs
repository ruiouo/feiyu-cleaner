// ============================================================================
// 已安装程序清单
// ----------------------------------------------------------------------------
// 大文件页要按「同一个软件」归组，先得知道哪些目录属于已装程序。
// 注册表的卸载项（Uninstall）是唯一可靠来源：用户自己建的文件夹不会登记在
// 这里，所以「查得到 = 程序」「查不到 = 用户的东西」这条分界线是干净的。
//
// 为什么不扫 Program Files 猜：那里的目录名和真实程序名经常对不上
// （Microsoft VS Code 装在 `Program Files\Microsoft VS Code`，而显示名是
// 「Microsoft Visual Studio Code」），猜出来的组名用户看不懂。
// ============================================================================

use serde::Serialize;
use std::collections::HashSet;
use winreg::enums::*;
use winreg::{RegKey, HKEY};

/// 三处卸载注册表位置，给扫描器的软件索引复用。
///
/// 扫描器要把「目录」对回「用户装的那个软件」，用的必须是同一份注册表来源；
/// 各写一份常量迟早会漂移（比如这里加了新的根键，那边忘了加）。
pub(crate) fn uninstall_roots() -> [(HKEY, &'static str); 3] {
    UNINSTALL_ROOTS
}

/// 一个已安装程序
#[derive(Debug, Clone, Serialize)]
pub struct InstalledProgram {
    /// 显示名称，取注册表 DisplayName 原文（用户装完看到的就是这个）
    pub name: String,
    /// 安装目录，已去掉尾部反斜杠；注册表没写 InstallLocation 时为空
    pub install_location: String,
}

/// 三处卸载注册表位置。
///
/// 64 位程序在 `SOFTWARE\...`，32 位程序在 `WOW6432Node\...`，只给当前用户装的
/// 在 `HKCU`。三处都读才能覆盖完整 —— 少读一处就会出现「明明装了却归错组」。
const UNINSTALL_ROOTS: [(HKEY, &str); 3] = [
    (
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        HKEY_CURRENT_USER,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
];

/// 这些安装目录属于 Windows 自己，把它们当成「程序」会让归组结果荒唐
/// （整个 C:\Windows 变成一组，里面所有大文件都被锁住）。
const SYSTEM_LOCATION_PREFIXES: [&str; 4] = [
    r"c:\windows",
    r"c:\programdata",
    r"c:\users\public",
    r"c:\$",
];

fn is_system_location(lower: &str) -> bool {
    SYSTEM_LOCATION_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

/// 读注册表拿全部已安装程序。
///
/// 只保留「有 InstallLocation」的条目：没有安装目录的（补丁包、运行库、驱动）
/// 无法用来归组，留着只会让前端多比对几千次。空名称的也丢掉。
#[tauri::command]
pub fn list_installed_programs() -> Result<Vec<InstalledProgram>, String> {
    let mut programs: Vec<InstalledProgram> = Vec::new();
    // 同一个程序可能在 64 位键和 WOW6432Node 键里各登记一次，按安装目录去重。
    let mut seen: HashSet<String> = HashSet::new();

    for (hkey_raw, path) in UNINSTALL_ROOTS {
        let hkey = RegKey::predef(hkey_raw);
        let Ok(root) = hkey.open_subkey_with_flags(path, KEY_READ) else {
            // 某个根键读不到不算错误：32 位系统没有 WOW6432Node 是正常的。
            continue;
        };

        for subkey_name in root.enum_keys().filter_map(|k| k.ok()) {
            let Ok(subkey) = root.open_subkey_with_flags(&subkey_name, KEY_READ) else {
                continue;
            };

            let name: String = subkey
                .get_value::<String, _>("DisplayName")
                .unwrap_or_default()
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }

            let raw_location: String = subkey
                .get_value::<String, _>("InstallLocation")
                .unwrap_or_default();
            let location = raw_location.trim().trim_end_matches('\\').to_string();
            if location.is_empty() {
                continue;
            }

            let lower = location.to_lowercase();
            if is_system_location(&lower) {
                continue;
            }
            // 安装目录至少要像一条完整路径，否则拿去做前缀匹配会误伤
            // （见过只写盘符或写相对路径的条目）。
            if !lower.contains(':') || lower.len() < 4 {
                continue;
            }

            if !seen.insert(lower) {
                continue;
            }

            programs.push(InstalledProgram {
                name,
                install_location: location,
            });
        }
    }

    // 长路径排前面：前端按顺序做前缀匹配，长的优先命中。
    // 否则 `C:\Program Files\Foo` 会先吃掉 `C:\Program Files\Foo\Bar` 的文件，
    // 让 Bar 自己的组永远是空的。
    programs.sort_by(|a, b| {
        b.install_location
            .len()
            .cmp(&a.install_location.len())
            .then_with(|| a.install_location.cmp(&b.install_location))
    });

    Ok(programs)
}
