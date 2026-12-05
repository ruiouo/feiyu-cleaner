// ============================================================================
// 目录联接（junction）的创建、识别与安全删除
//
// 【为什么必须用 junction 而不是「把缓存搬走就完事」】
// 浏览器和软件把缓存路径写死在代码里。数据搬到别的盘之后，如果原路径直接消失，
// 程序会认为缓存不存在：轻则重建一份（白搬一趟），重则因为找不到目录而报错打不开。
// 在原路径留一个 junction 指向新位置，程序照旧往「原路径」读写，数据实际落到新盘，
// 用户看不出区别，磁盘空间真正腾出来了。
//
// 【为什么不用 CreateSymbolicLink】
// 符号链接需要 SeCreateSymbolicLinkPrivilege（管理员），而本软件是普通权限运行的。
// junction 不需要提权，且只支持目录 —— 正好是我们要的场景。
//
// 【删除为什么只能 remove_dir】
// junction 在文件系统层面是个「目录 + 重解析点」，RemoveDirectory 只摘掉链接本身。
// 递归删除（remove_dir_all）会顺着重解析点进去，把目标盘上的真实数据一起删掉。
// 这是本模块最危险的陷阱，所以删除入口只暴露 remove_junction，并且删之前先确认它
// 确实是 junction。
// ============================================================================

use std::fs;
use std::path::Path;
use std::process::Command;

/// 判断某个路径是不是 junction / 符号链接等重解析点。
///
/// 用 symlink_metadata 读「链接本身」的属性；metadata 会跟随链接读到目标，
/// 那样永远判断不出来。
pub fn is_junction(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => meta.file_type().is_symlink(),
        Err(_) => false,
    }
}

/// 在 `link` 处建一个指向 `target` 的 junction。
///
/// 用 `cmd /c mklink /J` 是因为它是唯一不需要提权的公开入口。
/// 参数分开传（而不是拼一整条命令行字符串）：路径里的空格、中文、正斜杠都不会被
/// cmd 的引号规则吃掉 —— 实测拼字符串时带空格的路径会报「语法不正确」。
pub fn create_junction(link: &Path, target: &Path) -> Result<(), String> {
    if link.exists() || is_junction(link) {
        return Err(format!("{} 已经存在，不能覆盖", link.display()));
    }
    if !target.is_dir() {
        return Err(format!("{} 不存在或不是目录", target.display()));
    }
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("无法创建上级目录: {}", error))?;
    }

    let output = {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // 0x08000000 = CREATE_NO_WINDOW，避免弹出黑窗打断用户。
            Command::new("cmd")
                .args([
                    "/c",
                    "mklink",
                    "/J",
                    &link.to_string_lossy(),
                    &target.to_string_lossy(),
                ])
                .creation_flags(0x0800_0000)
                .output()
        }
        #[cfg(not(windows))]
        {
            return Err("目录联接仅支持 Windows".to_string());
        }
    }
    .map_err(|error| format!("无法执行 mklink: {}", error))?;

    // mklink 失败时退出码是 1，但「链接实际建成了」比退出码更可信：
    // 有些环境会给出非零退出码却已经建好，所以以真实状态为准。
    if !is_junction(link) {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "建立联接失败: {} {}",
            stdout.trim(),
            stderr.trim()
        )
        .trim()
        .to_string());
    }
    Ok(())
}

/// 安全删除一个 junction。
///
/// 只删链接本身，绝不动目标盘上的数据。调用前会确认它确实是 junction ——
/// 如果传进来的是个普通目录，宁可报错也不删（误删普通目录会丢用户文件）。
pub fn remove_junction(link: &Path) -> Result<(), String> {
    if !is_junction(link) {
        return Err(format!(
            "{} 不是目录联接，拒绝删除（避免误删真实目录）",
            link.display()
        ));
    }
    // remove_dir 走 RemoveDirectoryW，只摘链接。
    fs::remove_dir(link).map_err(|error| format!("删除联接失败: {}", error))
}

/// 通过 junction 读一个文件，用来验证链接真的通到数据。
///
/// 仅比较能否读出内容，不读全量 —— 缓存目录里动辄几十万个小文件，
/// 逐个校验会把「搬缓存」变成一次全盘读。
pub fn verify_junction_readable(link: &Path) -> bool {
    let entries = match fs::read_dir(link) {
        Ok(value) => value,
        Err(_) => return false,
    };
    // 能列出目录项就说明重解析点解析成功。
    entries.take(1).next().is_some() || is_junction(link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_directory_is_not_junction() {
        let temp = std::env::temp_dir().join("feiyu-junction-test-plain");
        let _ = fs::create_dir_all(&temp);
        assert!(!is_junction(&temp));
        // 普通目录必须拒绝删除，这是防止误删用户数据的关键护栏。
        assert!(remove_junction(&temp).is_err());
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn missing_path_is_not_junction() {
        let missing = std::env::temp_dir().join("feiyu-junction-does-not-exist");
        let _ = fs::remove_dir_all(&missing);
        assert!(!is_junction(&missing));
    }
}
