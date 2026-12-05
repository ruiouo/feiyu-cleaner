// ============================================================================
// 系统工具命令（格式化、打开系统设置等）
// ============================================================================

use log::info;

/// 打开Windows磁盘清理工具
#[tauri::command]
pub fn open_disk_cleanup() -> Result<(), String> {
    info!("打开Windows磁盘清理工具");

    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        // 盘符不能写死 C：Windows 可以装在别的盘上。这里与垃圾清理分类扫描（SYSTEMDRIVE）
        // 用同一个来源，否则非 C 盘系统上打开磁盘清理会定位到 C 盘，用户找不到目标项。
        // cleanmgr /d 只接受盘符字母、不带冒号，system_drive_letter() 返回的正是字母。
        let drive_letter = crate::system_info::system_drive_letter().to_string();
        Command::new("cleanmgr")
            .arg("/d")
            .arg(drive_letter)
            .spawn()
            .map_err(|e| format!("无法启动磁盘清理工具: {}", e))?;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("此功能仅支持Windows系统".to_string())
    }
}

/// 在文件资源管理器中打开路径
/// - 如果是目录，直接钻入该目录
/// - 如果是文件，打开所在目录并选中该文件
#[tauri::command]
pub fn open_in_folder(path: String) -> Result<(), String> {
    info!("打开路径: {}", path);

    #[cfg(target_os = "windows")]
    {
        use std::path::Path;
        use std::process::Command;
        // Windows explorer 需要反斜杠路径，正斜杠会导致打开桌面而非目标目录
        let windows_path = path.replace('/', "\\");
        let p = Path::new(&windows_path);
        if p.is_dir() {
            // 目录：直接打开钻入
            Command::new("explorer")
                .arg(&windows_path)
                .spawn()
                .map_err(|e| format!("无法打开文件夹: {}", e))?;
        } else {
            // 文件：打开所在目录并选中
            Command::new("explorer")
                .arg("/select,")
                .arg(&windows_path)
                .spawn()
                .map_err(|e| format!("无法打开文件夹: {}", e))?;
        }
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("此功能仅支持Windows系统".to_string())
    }
}

/// 直接打开文件（使用系统默认程序）
#[tauri::command]
pub fn open_file(path: String) -> Result<(), String> {
    info!("打开文件: {}", path);

    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        // cmd 的 start 会把路径中的正斜杠当作开关分隔符解析，混用分隔符的路径会被拆坏
        // （例如 "...\Local/Programs\Zed\Zed.exe" 会报"Windows 找不到文件"），
        // 与 open_in_folder 保持一致，先统一成反斜杠再交给 cmd。
        let windows_path = path.replace('/', "\\");
        let quoted_path = format!("\"{}\"", windows_path);
        Command::new("cmd")
            .args(["/C", "start", "", &quoted_path])
            .spawn()
            .map_err(|e| format!("无法打开文件: {}", e))?;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("此功能仅支持Windows系统".to_string())
    }
}

/// 打开 Windows 系统回收站视图，而不是物理 `$Recycle.Bin` 内部目录。
#[tauri::command]
pub fn open_recycle_bin() -> Result<(), String> {
    info!("打开系统回收站");

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg("shell:RecycleBinFolder")
            .spawn()
            .map_err(|error| format!("无法打开系统回收站: {}", error))?;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("此功能仅支持Windows系统".to_string())
    }
}

