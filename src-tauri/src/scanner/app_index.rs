// ============================================================================
// 已安装软件索引 —— 把磁盘目录对回「用户装的那个软件」
// ----------------------------------------------------------------------------
// 扫描器按目录切单元，切出来的名字是文件夹名：`Microsoft Office`、
// `Image-Line`、`Microsoft VS Code`。用户在卸载列表里看到的是「Microsoft 365」
// 「FL Studio」，两边对不上，他就不知道自己删的到底是哪个软件。
//
// 注册表的卸载项是唯一权威对照表：目录名可以随便起，DisplayName 是安装时
// 程序自己写下的。所以这里读三处 Uninstall 键，拿到「安装目录 → 显示名 + 图标」，
// 扫描结束后给每个单元配一次名字和图标。
//
// 和 commands/programs.rs 的区别：那边只服务大文件页的分组，要求必须有
// InstallLocation；这里额外收 DisplayIcon，因为没登记的软件（绿色软件、
// 只写图标的安装包）也能凭图标被认出来。
// ============================================================================

use winreg::enums::*;
use winreg::{RegKey, HKEY};

/// 一条注册表里的软件记录。
#[derive(Debug, Clone)]
pub struct AppEntry {
    /// 安装时写下的显示名，用户装完看到的就是这个
    pub name: String,
    /// 小写安装目录，前缀匹配用；为空表示注册表既没写 InstallLocation
    pub install_location_lower: String,
    /// 图标来源文件（.exe / .ico / .dll）
    pub icon_source: Option<String>,
    /// 小写图标路径，只有 InstallLocation 缺失时才拿来做匹配
    pub icon_lower: String,
}

/// 全部软件记录，按安装目录长度倒序排列。
///
/// 长路径优先是为了「最具体的那个赢」：`C:\Program Files\Foo` 和
/// `C:\Program Files\Foo\Bar` 都登记时，后者的目录必须归后者。
pub struct AppIndex {
    entries: Vec<AppEntry>,
}

impl AppIndex {
    /// 读三处卸载注册表。读不到某个根键不算错误 —— 32 位系统没有
    /// WOW6432Node 是常态。
    pub fn load() -> Self {
        let mut entries: Vec<AppEntry> = Vec::new();
        for (hkey_raw, path) in crate::commands::programs::uninstall_roots() {
            collect_root(hkey_raw, path, &mut entries);
        }
        // 长路径优先：同一个软件可能在注册表里登记了多层目录，最具体的那条要赢。
        // 没有 InstallLocation 的条目排在最后，它们只在别处都对不上时才兜底。
        entries.sort_by(|a, b| {
            b.install_location_lower
                .len()
                .cmp(&a.install_location_lower.len())
        });
        Self { entries }
    }

    /// 给一个单元路径找它所属的软件。
    ///
    /// 三步，先紧后松：
    /// 1. 路径和安装目录一模一样；
    /// 2. 单元在安装目录下面（软件把数据放子目录里也算同一个软件）；
    /// 3. 单元是安装目录的上级 —— **只在这个上级底下只登记了一个软件时才用**。
    ///
    /// 第三步必须加这条限制：`C:\Program Files (x86)\Microsoft` 这种公共目录
    /// 底下装着 Edge、WebView2、VS 安装器等一堆东西，按"第一个命中"去改名，
    /// 这个文件夹就会被贴上其中任意一个的名字，用户看了更糊涂。
    ///
    /// 有些安装包只写 DisplayIcon 不写 InstallLocation（QQ 就是），
    /// 那就退一步用图标文件所在目录当安装目录 —— 图标一定在程序自己那层。
    ///
    /// 【保留但当前无调用方】给单元配名统一改走 `lookup_owner`（不做宽松归属），
    /// 这条宽松版本留着是因为它对「单元就是软件数据子目录」这类判断仍然有效，
    /// 以后要认子目录归属时直接能用，不必再写一遍。
    #[allow(dead_code)]
    pub fn lookup(&self, unit_path_lower: &str) -> Option<&AppEntry> {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.match_location_lower() == Some(unit_path_lower))
        {
            return Some(entry);
        }

        // entries 在 load() 时按安装目录长度倒序，第一个命中的就是最贴近单元的那条。
        if let Some(entry) = self.entries.iter().find(|entry| {
            entry
                .match_location_lower()
                .is_some_and(|location| unit_path_lower.starts_with(&format!("{}\\", location)))
        }) {
            return Some(entry);
        }

        self.lookup_sole_app_below(unit_path_lower)
    }

    /// 只按「路径与安装目录精确对应」给单元配名，不做「在安装目录下面」的宽松匹配。
    ///
    /// 【为什么要和 lookup 分开】去重时必须用这条：`D:\WeGameApps\rail_apps`、
    /// `D:\SteamLibrary\steamapps\workshop` 这些目录物理上确实落在平台的安装目录里，
    /// 但它们装的是另一个东西，贴上 WeGame / Steam 的名字就会让用户看到
    /// 「好几个 WeGame」——这正是他要修的问题。
    pub fn lookup_owner(&self, unit_path_lower: &str) -> Option<&AppEntry> {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.match_location_lower() == Some(unit_path_lower))
        {
            return Some(entry);
        }
        self.lookup_sole_app_below(unit_path_lower)
    }

    /// 全部登记过的安装目录（小写、去尾斜杠、去重）。
    ///
    /// 深度清理的切分逻辑要用它判断「这一层是不是某个软件自己的家」，
    /// 只看名字永远不知道 `Program Files\Tencent\WeGame` 到底该切到哪一层。
    pub fn location_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = Vec::new();
        for entry in &self.entries {
            let Some(location) = entry.match_location_lower() else {
                continue;
            };
            if location.is_empty() {
                continue;
            }
            if !paths.iter().any(|known| known == location) {
                paths.push(location.to_string());
            }
        }
        paths
    }

    /// 单元是安装目录的上级时，只有这个上级底下确实只住着一个软件才认。
    fn lookup_sole_app_below(&self, unit_path_lower: &str) -> Option<&AppEntry> {
        let prefix = format!("{}\\", unit_path_lower);
        let mut found: Option<&AppEntry> = None;
        // entries 按目录长度排序，同目录的记录不一定相邻，所以这里老实存下来比对。
        let mut locations: Vec<&str> = Vec::new();
        for entry in &self.entries {
            let Some(location) = entry.match_location_lower() else {
                continue;
            };
            if !location.starts_with(&prefix) {
                continue;
            }
            if !locations.contains(&location) {
                if !locations.is_empty() {
                    // 已经住着第二个软件了，这个上级目录名字说不了是谁，别猜。
                    return None;
                }
                locations.push(location);
            }
            found = Some(entry);
        }
        found
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl AppEntry {
    /// 用来做前缀匹配的目录：优先 InstallLocation，其次图标文件所在目录。
    fn match_location_lower(&self) -> Option<&str> {
        let location = self.install_location_lower.trim_end_matches('\\');
        if !location.is_empty() {
            return Some(location);
        }
        let icon = self.icon_source.as_deref()?;
        let separator = icon.rfind('\\')?;
        if separator == 0 {
            return None;
        }
        Some(&self.icon_lower[..separator])
    }
}

fn collect_root(hkey_raw: HKEY, path: &str, out: &mut Vec<AppEntry>) {
    let hkey = RegKey::predef(hkey_raw);
    let Ok(root) = hkey.open_subkey_with_flags(path, KEY_READ) else {
        return;
    };
    for subkey_name in root.enum_keys().filter_map(|k| k.ok()) {
        let Ok(subkey) = root.open_subkey_with_flags(&subkey_name, KEY_READ) else {
            continue;
        };
        let name = read_string(&subkey, "DisplayName");
        if name.is_empty() {
            continue;
        }
        let install_location = clean_path(&read_string(&subkey, "InstallLocation"));
        let icon_source = parse_display_icon(&read_string(&subkey, "DisplayIcon"));
        // 两样都没有的条目对识别毫无用处（补丁包、纯运行库），留着只是噪音
        if install_location.is_empty() && icon_source.is_none() {
            continue;
        }
        out.push(AppEntry {
            name,
            install_location_lower: install_location.to_lowercase(),
            icon_lower: icon_source
                .as_deref()
                .map(|value| value.to_lowercase())
                .unwrap_or_default(),
            icon_source,
        });
    }
}

fn read_string(key: &RegKey, name: &str) -> String {
    key.get_value::<String, _>(name)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// 注册表里的路径常带引号和尾斜杠（`"E:\vpn"`、`E:\下载\7-Zip\`），
/// 直接拿去比前缀一条都对不上。
fn clean_path(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .trim()
        .trim_end_matches('\\')
        .to_string()
}

/// DisplayIcon 形如 `C:\...\QQ.exe,0`、`"C:\...\QQPCTray.exe",0`、
/// `C:\...\app.ico`。取逗号前的路径，只有盘符冒号后面那个逗号才是索引分隔符。
fn parse_display_icon(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let path = match trimmed.rfind(',') {
        // 负数索引（`,-1`）同样要剥掉；`:443` 这种端口不在图标值里出现
        Some(index) if trimmed[index + 1..].trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => {
            &trimmed[..index]
        }
        _ => trimmed,
    };
    let cleaned = clean_path(path);
    if cleaned.is_empty() || !cleaned.contains(':') {
        return None;
    }
    Some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_icon_strips_index_and_quotes() {
        assert_eq!(
            parse_display_icon(r"C:\Program Files\Tencent\QQNT\QQ.exe,0").as_deref(),
            Some(r"C:\Program Files\Tencent\QQNT\QQ.exe")
        );
        assert_eq!(
            parse_display_icon(r#""E:\下载\QQPCMgr\QQPCTray.exe",0"#).as_deref(),
            Some(r"E:\下载\QQPCMgr\QQPCTray.exe")
        );
        assert_eq!(
            parse_display_icon("E:\\VM\\vmware.exe").as_deref(),
            Some("E:\\VM\\vmware.exe")
        );
        assert_eq!(parse_display_icon(""), None);
    }

    #[test]
    fn clean_path_drops_quotes_and_trailing_slash() {
        assert_eq!(clean_path(r#""E:\vpn""#), r"E:\vpn");
        assert_eq!(clean_path(r"E:\下载\7-Zip\"), r"E:\下载\7-Zip");
    }

    #[test]
    fn lookup_prefers_longer_install_location() {
        let index = AppIndex {
            entries: vec![
                AppEntry {
                    name: "Bar".into(),
                    install_location_lower: r"c:\program files\foo\bar".into(),
                    icon_source: None,
                    icon_lower: String::new(),
                },
                AppEntry {
                    name: "Foo".into(),
                    install_location_lower: r"c:\program files\foo".into(),
                    icon_source: None,
                    icon_lower: String::new(),
                },
            ],
        };
        assert_eq!(
            index
                .lookup(r"c:\program files\foo\bar")
                .map(|entry| entry.name.as_str()),
            Some("Bar")
        );
        // 单元比安装目录浅一层时也要能认出来
        assert_eq!(
            index
                .lookup(r"c:\program files\foo\baz")
                .map(|entry| entry.name.as_str()),
            Some("Foo")
        );
    }

    #[test]
    /// 公共目录底下住着多个软件时，不能拿其中任意一个去给目录改名。
    /// 之前 `C:\Program Files (x86)\Microsoft` 被叫成 Edge WebView2，就是这么来的。
    fn shared_parent_keeps_its_own_name() {
        let index = AppIndex {
            entries: vec![
                AppEntry {
                    name: "Edge WebView2 Runtime".into(),
                    install_location_lower: r"c:\program files (x86)\microsoft\edgewebview".into(),
                    icon_source: None,
                    icon_lower: String::new(),
                },
                AppEntry {
                    name: "Visual Studio Installer".into(),
                    install_location_lower: r"c:\program files (x86)\microsoft\visual studio\installer".into(),
                    icon_source: None,
                    icon_lower: String::new(),
                },
            ],
        };
        assert!(index.lookup(r"c:\program files (x86)\microsoft").is_none());
        // 但各自的真身仍然认得出来
        assert_eq!(
            index
                .lookup(r"c:\program files (x86)\microsoft\edgewebview")
                .map(|entry| entry.name.as_str()),
            Some("Edge WebView2 Runtime")
        );
    }

    /// 只有一个软件的上级目录仍然可以顶名 —— 这条得留着，
    /// 否则「安装位置写得比实际目录更深」的软件永远认不出来。
    #[test]
    fn sole_child_still_names_its_parent() {
        let index = AppIndex {
            entries: vec![AppEntry {
                name: "WPS Office".into(),
                install_location_lower: r"c:\program files (x86)\kingsoft\wps office\11.1".into(),
                icon_source: None,
                icon_lower: String::new(),
            }],
        };
        assert_eq!(
            index
                .lookup(r"c:\program files (x86)\kingsoft")
                .map(|entry| entry.name.as_str()),
            Some("WPS Office")
        );
    }

    #[test]
    fn lookup_falls_back_to_icon_directory() {
        // QQ 这类安装包只写 DisplayIcon 不写 InstallLocation，
        // 那就用图标文件所在目录当安装目录，否则它永远认不出来
        let index = AppIndex {
            entries: vec![AppEntry {
                name: "QQ".into(),
                install_location_lower: String::new(),
                icon_source: Some(r"C:\Program Files\Tencent\QQNT\QQ.exe".into()),
                icon_lower: r"c:\program files\tencent\qqnt\qq.exe".into(),
            }],
        };
        assert_eq!(
            index
                .lookup(r"c:\program files\tencent\qqnt")
                .map(|entry| entry.name.as_str()),
            Some("QQ")
        );
        assert!(index.lookup(r"c:\program files\tencent\wx").is_none());
    }

    /// 平台安装目录底下的旁支目录不能顶着平台的名字 —— 这正是「好几个 WeGame」的来源。
    ///
    /// `lookup` 认为「单元在安装目录下面」也算归属，用来起名太宽：
    /// `D:\WeGameApps\rail_apps`、`D:\SteamLibrary\steamapps\workshop`
    /// 都是「平台装在这、里面放的是别的东西」，贴平台名会让用户看到重复条目。
    #[test]
    fn owner_lookup_ignores_units_below_the_install_location() {
        let index = AppIndex {
            entries: vec![AppEntry {
                name: "WeGame".into(),
                install_location_lower: r"d:\wegameapps".into(),
                icon_source: None,
                icon_lower: String::new(),
            }],
        };
        // 单元比安装目录深：不给它贴 WeGame 的名字
        assert!(index.lookup_owner(r"d:\wegameapps\rail_apps").is_none());
        // 安装目录本身仍然认得出来
        assert_eq!(
            index
                .lookup_owner(r"d:\wegameapps")
                .map(|entry| entry.name.as_str()),
            Some("WeGame")
        );
        // 原有的宽容归属保留给别的用途，不受影响
        assert_eq!(
            index
                .lookup(r"d:\wegameapps\rail_apps")
                .map(|entry| entry.name.as_str()),
            Some("WeGame")
        );
    }

    /// 登记过的安装目录要去重、去掉盘符和尾斜杠，供切分逻辑按相对路径比对。
    #[test]
    fn location_paths_are_deduped_and_relative() {
        let index = AppIndex {
            entries: vec![
                AppEntry {
                    name: "WeGame".into(),
                    install_location_lower: r"c:\program files\tencent\wegame".into(),
                    icon_source: None,
                    icon_lower: String::new(),
                },
                AppEntry {
                    name: "WeGame 副本".into(),
                    install_location_lower: r"c:\program files\tencent\wegame\".into(),
                    icon_source: None,
                    icon_lower: String::new(),
                },
                AppEntry {
                    name: "没有安装位置".into(),
                    install_location_lower: String::new(),
                    icon_source: None,
                    icon_lower: String::new(),
                },
            ],
        };
        let paths = index.location_paths();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0], r"c:\program files\tencent\wegame");
    }
}
