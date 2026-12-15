// ============================================================================
// 搬家计划：路径规划与结果结构
//
// 【为什么目标路径要带上源盘符】
// 用户从 C 盘搬一批、又从 D 盘搬一批到同一个目标盘时，两批文件的相对路径可能撞车
// （C:\Users\A\Documents\x.docx 与 D:\Users\A\Documents\x.docx）。目标路径里带上源盘符
// 就永远不会撞，而且用户在目标盘里一眼能看出「这份是从哪个盘搬来的」。
// ============================================================================

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 搬家根目录名。用户打开目标盘就能看到，所以要用中文、且一眼知道是谁放的。
pub const MOVE_ROOT_NAME: &str = "肥鱼搬家";

/// 一次搬文件请求。
#[derive(Debug, Clone, Deserialize)]
pub struct MoveRequest {
    /// 要搬走的源文件绝对路径。
    pub paths: Vec<String>,
    /// 目标盘符，例如 `D:` 或 `D:\`。
    pub target_drive: String,
}

/// 单个文件搬失败的原因。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveFailure {
    pub path: String,
    pub reason: String,
}

/// 一次搬文件的结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MoveResult {
    /// 已经成功搬走（源已删除）的原路径。
    pub moved: Vec<String>,
    pub failed: Vec<MoveFailure>,
    pub moved_size: u64,
    pub elapsed_ms: u64,
    /// 用户中途点了「停下来」。没轮到的文件都还在原处，界面要如实这么说。
    #[serde(default)]
    pub cancelled: bool,
}

impl MoveResult {
    pub fn failed_count(&self) -> usize {
        self.failed.len()
    }
}

/// 把用户给的盘符收敛成 `X:` 形式。
///
/// 用户在界面上选的是 `C:` / `D:`，但也可能从配置里读到 `D:\` 或 `d`，
/// 统一在这里归一，后面的路径拼接就不用到处判断。
pub fn normalize_drive_letter(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let letter = trimmed
        .chars()
        .next()
        .ok_or_else(|| "目标磁盘为空".to_string())?;
    if !letter.is_ascii_alphabetic() {
        return Err(format!("无效的目标磁盘: {}", value));
    }
    Ok(format!("{}:", letter.to_ascii_uppercase()))
}

/// 算出某个源文件搬过去之后落在哪里。
///
/// 规则：`<目标盘>\肥鱼搬家\<源盘符>\<原相对路径>`。
/// 例如 `C:\Users\TestUser\Documents\报告.docx` 搬到 D 盘后是
/// `D:\肥鱼搬家\C\Users\TestUser\Documents\报告.docx`。
pub fn target_path_for(source: &Path, target_drive: &str) -> Result<PathBuf, String> {
    let drive = normalize_drive_letter(target_drive)?;

    // 源路径必须是绝对路径且带盘符，否则拿不到「相对哪」。
    let source_drive = source
        .components()
        .next()
        .and_then(|component| match component {
            std::path::Component::Prefix(prefix) => Some(prefix.as_os_str().to_string_lossy().to_string()),
            _ => None,
        })
        .ok_or_else(|| format!("无法识别源文件所在磁盘: {}", source.display()))?;

    // 用「盘符后的相对部分」重建路径。直接 strip_prefix 盘符前缀在不同写法下不稳，
    // 这里取第二个组件之后的部分，行为更可预测。
    let relative: PathBuf = source
        .components()
        .skip(1)
        .filter(|component| !matches!(component, std::path::Component::RootDir))
        .collect();
    if relative.as_os_str().is_empty() {
        return Err(format!("无法算出相对路径: {}", source.display()));
    }

    // 源盘符去掉冒号，作为分类目录名（`C:` → `C`）。
    let source_tag = source_drive
        .trim_end_matches([':', '\\', '/'])
        .to_ascii_uppercase();

    // `PathBuf::from("D:")` 只表示「D 盘的当前目录」，push 会拼成 `D:肥鱼搬家`
    // （缺分隔符），所以这里显式补上根分隔符，得到真正的 `D:\`。
    let mut target = PathBuf::from(format!("{}\\", drive));
    target.push(MOVE_ROOT_NAME);
    target.push(source_tag);
    target.push(relative);
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_path_keeps_source_structure() {
        let source = Path::new("C:\\Users\\TestUser\\Documents\\报告.docx");
        let target = target_path_for(source, "D:").unwrap();
        assert_eq!(
            target.to_string_lossy(),
            "D:\\肥鱼搬家\\C\\Users\\TestUser\\Documents\\报告.docx"
        );
    }

    #[test]
    fn target_path_separates_drives() {
        let from_c = target_path_for(Path::new("C:\\Users\\A\\a.txt"), "E:").unwrap();
        let from_d = target_path_for(Path::new("D:\\Users\\A\\a.txt"), "E:").unwrap();
        assert_ne!(from_c, from_d);
    }

    #[test]
    fn normalize_accepts_common_forms() {
        assert_eq!(normalize_drive_letter("d:").unwrap(), "D:");
        assert_eq!(normalize_drive_letter("D:\\").unwrap(), "D:");
        assert_eq!(normalize_drive_letter(" e ").unwrap(), "E:");
        assert!(normalize_drive_letter("1").is_err());
    }
}
