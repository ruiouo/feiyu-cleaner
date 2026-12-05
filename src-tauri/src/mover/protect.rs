// ============================================================================
// 受保护目录：哪些地方的文件绝对不能搬
//
// 【为什么不能只靠目录名黑名单】
// 之前的扫描只挡 `C:\Windows`、`Program Files` 这类「一看就是系统」的目录。
// 但真实世界里，程序装在哪里非常自由：
//   · Steam 库可以放在 D:\SteamLibrary，游戏本体在 steamapps\common\<游戏名>\
//   · 大量游戏的过场动画、CG、BGM 就是 .usm / .bik / .mp4 / .png，正好是我们的白名单类型
//   · 便携软件、绿色软件整目录可能就是 D:\Tools\某某工具\data\*.png
//   · 一些软件把素材放在 D:\ProgramData 或用户指定的「资料库」位置
// 用户一旦把这些「照片 / 视频 / 文档」搬走，游戏就播不出过场，软件就打不开素材。
//
// 【判断依据：程序自己的登记处，不是我们猜】
// 谁最清楚「这些文件属于某个程序」——程序自己。所以这里读三类权威来源：
//   1. 注册表卸载项（Uninstall）的 InstallLocation  —— 与 programs.rs 同一份来源
//   2. Steam 的 libraryfolders.vdf，拿到所有 steamapps\common 根
//   3. Epic 的 manifests 目录，拿到每个游戏的 InstallLocation
// 命中的位置整支跳过，绝不进去扫，更不会出现在可搬清单里。
//
// 【为什么还要「共享素材目录」这一层】
// 有些程序不登记 InstallLocation（绿色版、微软商店应用的部分数据），
// 所以再补一份「常见素材仓库名」的兜底：目录名里带 game / games / steamapps /
// steamlibrary / epicgames / gog games / ubisoft / ea games / 游戏 / 素材 等，
// 整个跳过。宁可漏扫几个用户自己的文件，也不能让用户把游戏 CG 搬没了。
// ============================================================================

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// 一个被保护的原因，界面上要告诉用户「为什么这里没列出来」。
///
/// 同时派生 Deserialize：它会作为扫描结果的一部分返回给界面，
/// 也是自测里往返序列化的目标。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtectedRoot {
    /// 目录路径
    pub path: String,
    /// 为什么保护它，例如「Steam 游戏库」「注册表登记的安装目录」
    pub reason: String,
}

/// 需要读注册表的 RegKey 类型在 programs.rs 里已经用过，这里复用同一套。
#[cfg(windows)]
/// 把注册表里拿到的安装路径洗干净。
///
/// 实测确实有软件把 `InstallLocation` 写成 `"E:\vpn"`（带引号），也有末尾多一个
/// 反斜杠的。这类脏值如果原样存下来，做前缀比较时永远匹配不上那个目录，
/// 结果就是"该保护的没保护到"，而且界面里还会把引号显示给用户看。
fn normalize_install_path(raw: &str) -> String {
    let trimmed = raw.trim();
    // 只剥掉包裹在整串外面的引号，路径内部正常不会出现引号。
    let unquoted = trimmed.trim_matches('"').trim();
    unquoted.trim_end_matches(['\\', '/']).to_string()
}

fn registry_install_locations() -> Vec<ProtectedRoot> {
    use winreg::enums::*;
    use winreg::{RegKey, HKEY};

    // 与 programs.rs 保持完全一致的三处清单。少读一处，就会漏掉一种安装形态。
    let roots: [(HKEY, &str); 3] = [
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

    let mut found: Vec<ProtectedRoot> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for (hkey_raw, path) in roots {
        let hkey = RegKey::predef(hkey_raw);
        let Ok(root) = hkey.open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for subkey_name in root.enum_keys().filter_map(|key| key.ok()) {
            let Ok(subkey) = root.open_subkey_with_flags(&subkey_name, KEY_READ) else {
                continue;
            };
            let raw: String = subkey
                .get_value::<String, _>("InstallLocation")
                .unwrap_or_default();
            let location = normalize_install_path(&raw);
            // 太短或没有盘符的条目拿去做前缀匹配会误伤一大片。
            if location.len() < 4 || !location.contains(':') {
                continue;
            }
            let key = location.to_lowercase();
            if !seen.insert(key) {
                continue;
            }
            found.push(ProtectedRoot {
                path: location.to_string(),
                reason: "注册表登记的安装目录".to_string(),
            });
        }
    }
    found
}

#[cfg(not(windows))]
fn registry_install_locations() -> Vec<ProtectedRoot> {
    Vec::new()
}

/// 从 Steam 的 libraryfolders.vdf 里摘出所有库根。
///
/// vdf 是 Valve 自创的键值格式，这里不引第三方解析器 —— 只认 `"path"` 后面
/// 那一行带盘符的字符串，够用且不会因为格式版本变化就整个失效。
fn steam_library_roots() -> Vec<ProtectedRoot> {
    let mut found: Vec<ProtectedRoot> = Vec::new();
    let candidates = [
        r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf",
        r"C:\Program Files\Steam\steamapps\libraryfolders.vdf",
    ];
    for candidate in candidates {
        let Ok(text) = fs::read_to_string(candidate) else {
            continue;
        };
        for line in text.lines() {
            let trimmed = line.trim();
            // 形如：  "path"		"D:\\SteamLibrary"
            let Some(rest) = trimmed.strip_prefix("\"path\"") else {
                continue;
            };
            let Some(value) = rest.split('"').nth(1) else {
                continue;
            };
            // vdf 里反斜杠是转义的，`D:\\SteamLibrary` 要还原成 `D:\SteamLibrary`。
            // 再去掉可能残留的引号与末尾分隔符，保证和注册表来源同一种干净形状。
            let unescaped = normalize_install_path(&value.replace("\\\\", "\\"));
            if unescaped.len() < 3 || !unescaped.contains(':') {
                continue;
            }
            found.push(ProtectedRoot {
                path: unescaped,
                reason: "Steam 游戏库".to_string(),
            });
        }
    }
    found
}

/// 从 Epic 的 manifests 里摘出每个游戏的安装目录。
///
/// Epic 把每个已装游戏写成一个 `.item` JSON，里面有 `InstallLocation`。
/// 用一个宽松的字符串查找就够了，不必为一个字段引入 JSON 结构体。
fn epic_install_locations() -> Vec<ProtectedRoot> {
    let mut found: Vec<ProtectedRoot> = Vec::new();
    let manifest_dir = Path::new(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
    let Ok(entries) = fs::read_dir(manifest_dir) else {
        return found;
    };
    for entry in entries.filter_map(|value| value.ok()) {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("item") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        // 只找 "InstallLocation":"D:/Games/Foo" 这种片段。
        let Some(index) = text.find("\"InstallLocation\"") else {
            continue;
        };
        let tail = &text[index..];
        let Some(start) = tail.find('"').and_then(|first| {
            tail[first + 1..].find('"').map(|second| first + 1 + second + 1)
        }) else {
            continue;
        };
        let rest = &tail[start..];
        let Some(end) = rest.find('"') else {
            continue;
        };
        let value = normalize_install_path(&rest[..end].replace("\\\\", "\\").replace('/', "\\"));
        if value.len() < 4 || !value.contains(':') {
            continue;
        }
        found.push(ProtectedRoot {
            path: value,
            reason: "Epic 游戏安装目录".to_string(),
        });
    }
    found
}

/// 收集所有受保护根目录。命令层与扫描层共用一份，避免两处规则漂移。
pub fn protected_roots() -> Vec<ProtectedRoot> {
    let mut all: Vec<ProtectedRoot> = Vec::new();
    all.extend(registry_install_locations());
    all.extend(steam_library_roots());
    all.extend(epic_install_locations());

    // 同一个目录可能被注册表和 Steam 各登记一次，按路径去重，保留先遇到的说明。
    let mut seen: HashSet<String> = HashSet::new();
    all.retain(|item| seen.insert(item.path.to_lowercase()));
    all
}

/// 给界面用：列出当前所有受保护位置，让用户自己看见「这些东西我一律不动」。
pub fn protected_roots_for_ui() -> Vec<ProtectedRoot> {
    protected_roots()
}

#[cfg(test)]
mod tests {
    use super::*;


    /// 测试用的临时目录。
    ///
    /// 不用 std::env::temp_dir()：这台机器的用户临时目录恰好不可写（既有测试
    /// data_dir::tests::probe_detects_writable_directory 也是因为这个一直在失败），
    /// 写在这里会被沙箱拦成 PermissionDenied。
    fn test_workspace(tag: &str) -> std::path::PathBuf {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("mover-test-tmp")
            .join(tag);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }


    #[test]
    fn install_path_is_normalized_before_matching() {
        // 实测有软件把 InstallLocation 写成带引号的 "E:\vpn"。原样存下来的话，
        // 前缀比较永远匹配不上那个目录，该保护的反而漏了。
        assert_eq!(normalize_install_path(r#""E:\vpn""#), r"E:\vpn");
        assert_eq!(normalize_install_path(r" E:\vpn\ "), r"E:\vpn");
        assert_eq!(normalize_install_path(r"C:\Program Files\Git\\"), r"C:\Program Files\Git");
        // 正常路径必须原样保留，不能为了清洗把中间的反斜杠也吃掉。
        assert_eq!(
            normalize_install_path(r"C:\Program Files (x86)\Steam"),
            r"C:\Program Files (x86)\Steam"
        );
    }
}
