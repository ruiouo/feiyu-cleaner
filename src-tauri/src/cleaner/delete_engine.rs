// ============================================================================
// 删除引擎 - 核心删除逻辑实现
// 多层安全保护，确保不会误删重要文件
// ============================================================================

use log::{debug, error, info, warn};
use std::fs;
use std::path::Path;

use crate::scanner::DeleteResult;

// ============================================================================
// 安全保护配置 — 统一从共享模块引用
// ============================================================================

use super::safety_constants::{
    is_system_protected_path, is_system_windows_dir, PROTECTED_EXTENSIONS_IN_WINDOWS, PROTECTED_FILES,
};

/// 一条路径被处理成了什么结果
///
/// 「移进回收区」和「真的删掉了」对外是两件完全不同的事：前者没有释放磁盘
/// 空间（东西还在盘上，只是换了目录），后者才真腾出了地方。混成同一个计数，
/// 界面上「已释放 3.5 GB」就成了假话。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteOutcome {
    /// 从磁盘上真的删掉了，空间已释放
    Freed,
    /// 移进了自带回收区，**空间还没释放**（要等彻底清除）
    Trashed,
    /// 文件正被占用，已标记为重启后删除，此刻也没释放
    RebootPending,
}

/// 删除引擎
pub struct DeleteEngine {
    /// 是否把删掉的东西移进回收站。
    ///
    /// 同一个引擎同时服务两种诉求相反的场景：
    /// - 大文件页删的是**用户自己的文件**，删错了会心疼，要能反悔 → 进回收站；
    /// - 聊天缓存删的是可重建的缓存，进回收站只会占地方又不腾空间，
    ///   还会让界面的「已释放 X GB」变成假话 → 直接删。
    /// 所以由调用方明确指定，引擎不替它猜。
    use_recycle_bin: bool,
}

impl DeleteEngine {
    /// 创建新的删除引擎（默认直接删除，不经过回收站）
    pub fn new() -> Self {
        DeleteEngine {
            use_recycle_bin: false,
        }
    }

    /// 指定是否移入回收站
    pub fn with_recycle_bin(mut self, yes: bool) -> Self {
        self.use_recycle_bin = yes;
        self
    }


    /// 删除指定路径列表
    pub fn delete_paths(&self, paths: &[String]) -> DeleteResult {
        let mut result = DeleteResult::new();

        info!("开始删除 {} 个路径", paths.len());

        for path in paths {
            let file_path = Path::new(path);
            let size = self.get_path_size(file_path);

            match self.delete_single_file(path, size) {
                Ok((freed, outcome)) => match outcome {
                    DeleteOutcome::RebootPending => {
                        result.add_reboot_pending(freed);
                        debug!("已标记重启删除: {}", path);
                    }
                    DeleteOutcome::Trashed => {
                        // 进回收区**不算释放空间**，只是换了个目录放。
                        // 界面必须说「已移入回收区」，不能说「已释放」。
                        result.add_moved_to_trash(freed);
                        debug!("已移入回收区: {}", path);
                    }
                    DeleteOutcome::Freed => {
                        result.add_success(freed);
                        debug!("成功删除: {}", path);
                    }
                },
                Err(e) => {
                    result.add_failure(path.clone(), e);
                    warn!("删除失败: {}", path);
                }
            }
        }

        info!(
            "删除完成: 成功 {} 个, 失败 {} 个, 待重启 {} 个, 释放空间 {} 字节",
            result.success_count,
            result.failed_count,
            result.reboot_pending_count,
            result.freed_size
        );

        result
    }

    /// 删除单个文件或目录（多层安全检查）
    ///
    /// # 为什么返回三态而不是 bool
    ///
    /// 「移进回收区」和「真的删掉了」对外是两件完全不同的事：前者没有释放
    /// 磁盘空间（东西还在盘上，只是换了目录），后者才真腾出了地方。如果都
    /// 混成 success_count，界面上「已释放 3.5 GB」就成了假话 —— 用户去看
    /// 磁盘剩余空间会发现一点没变。
    fn delete_single_file(&self, path: &str, size: u64) -> Result<(u64, DeleteOutcome), String> {
        let file_path = Path::new(path);

        // 检查路径是否存在
        if !file_path.exists() {
            return Err("文件不存在".to_string());
        }

        // 安全检查第1层：检查是否为受保护路径
        if self.is_protected_path(file_path) {
            return Err("系统保护路径，禁止删除".to_string());
        }

        // 安全检查第2层：检查是否在允许删除的范围内
        if !self.is_in_allowed_scope(file_path) {
            warn!("路径不在允许删除范围内: {}", path);
        }

        // 需要能反悔的场景：先尝试移入自带回收区。
        //
        // 移不进去时**不退化成永久删除** —— 那正是这次要修的坏行为：用户勾了
        // 「能捡回来」，结果东西被抹掉。宁可这一条失败并告诉他为什么（比如回收区
        // 满了、跨卷复制失败），让他自己决定要不要改成永久删除。
        if self.use_recycle_bin {
            let single = crate::cleaner::local_trash::move_to_trash(&[path.to_string()]);
            if let Some(entry) = single.moved.first() {
                return Ok((entry.size, DeleteOutcome::Trashed));
            }
            let why = single
                .failed
                .first()
                .cloned()
                .unwrap_or_else(|| "无法移入回收区".to_string());
            return Err(format!("{}（为避免误删已中止，没有永久删除）", why));
        }

        // 尝试删除
        if file_path.is_dir() {
            self.delete_directory(file_path, size)
        } else {
            self.delete_file(file_path, size)
        }
    }

    /// 删除文件，返回 (大小, 处理结果)
    ///
    /// 这里只管「真的把文件从盘上抹掉」。需要能反悔的场景在
    /// `delete_single_file` 里就已经先走自带回收区了，走不到这里。
    fn delete_file(&self, path: &Path, size: u64) -> Result<(u64, DeleteOutcome), String> {
        match fs::remove_file(path) {
            Ok(_) => Ok((size, DeleteOutcome::Freed)),
            Err(e) => {
                // 检查是否是权限问题或文件正在使用
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    // 尝试移除只读属性后再删除
                    if let Ok(metadata) = fs::metadata(path) {
                        let mut permissions = metadata.permissions();
                        #[allow(clippy::permissions_set_readonly_false)]
                        permissions.set_readonly(false);
                        if fs::set_permissions(path, permissions).is_ok() {
                            if fs::remove_file(path).is_ok() {
                                return Ok((size, DeleteOutcome::Freed));
                            }
                        }
                    }
                    Err(format!("权限不足: {}", e))
                } else {
                    // 检测共享冲突（错误码 32，ERROR_SHARING_VIOLATION），
                    // 文件正被其他进程使用时无法直接删除，标记为重启后删除
                    #[cfg(windows)]
                    let is_sharing_violation = e.raw_os_error() == Some(32); // ERROR_SHARING_VIOLATION
                    #[cfg(not(windows))]
                    let is_sharing_violation = false;

                    if is_sharing_violation && self.is_in_allowed_scope(path) {
                        // 调用 MoveFileExW 标记为重启删除
                        #[cfg(windows)]
                        {
                            let path_str = path.to_string_lossy();
                            match super::enhanced_delete::windows_api::mark_for_delete_on_reboot(
                                &path_str,
                            ) {
                                Ok(_) => {
                                    info!("文件已标记为重启删除: {}", path_str);
                                    return Ok((size, DeleteOutcome::RebootPending));
                                }
                                Err(mark_err) => {
                                    warn!("标记重启删除失败: {} - {}", path_str, mark_err);
                                }
                            }
                        }
                        Err(format!("文件被系统占用: {}", e))
                    } else {
                        Err(format!("删除失败: {}", e))
                    }
                }
            }
        }
    }

    /// 删除目录，返回 (大小, 是否标记为重启删除)
    ///
    /// 注意这里**不排"重启后删除"**，与 delete_file 不同：
    /// MoveFileExW + MOVEFILE_DELAY_UNTIL_REBOOT 要求目录为空，
    /// 而 remove_dir_all 失败时里面通常还剩着内容，排了也不会生效，
    /// 只会让用户误以为"重启后就删掉了"。所以改做错误分类，把原因说清楚。
    fn delete_directory(&self, path: &Path, size: u64) -> Result<(u64, DeleteOutcome), String> {
        match fs::remove_dir_all(path) {
            Ok(_) => Ok((size, DeleteOutcome::Freed)),
            Err(e) => {
                // 错误分类对齐 delete_file：区分"权限不足"与"被占用"。
                // 权限不足时额外给一句可操作建议 —— 由系统托管的目录（如旧版 Windows 安装
                // Windows.old）本来就该交给系统磁盘清理，硬删还会丢掉回退旧版本的能力。
                #[cfg(windows)]
                let is_sharing_violation = e.raw_os_error() == Some(32); // ERROR_SHARING_VIOLATION
                #[cfg(not(windows))]
                let is_sharing_violation = false;

                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    Err(format!("权限不足: {}（系统托管的目录请改用系统磁盘清理）", e))
                } else if is_sharing_violation {
                    Err(format!("目录内有文件被占用: {}", e))
                } else {
                    Err(format!("删除目录失败: {}", e))
                }
            }
        }
    }

    /// 获取路径大小
    fn get_path_size(&self, path: &Path) -> u64 {
        if path.is_file() {
            fs::metadata(path).map(|m| m.len()).unwrap_or(0)
        } else if path.is_dir() {
            walkdir::WalkDir::new(path)
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_file())
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        } else {
            0
        }
    }

    /// 检查是否为受保护的路径（多层安全检查）
    fn is_protected_path(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy().to_lowercase();

        // 第1层：盘符无关的系统路径判定（剥盘符看第一层目录，防误锁 D 盘同名目录）
        if let Some(reason) = is_system_protected_path(&path_str) {
            error!("安全拦截: 尝试删除受保护路径 {} ({})", path_str, reason);
            return true;
        }

        // 第2层：检查文件名
        if let Some(file_name) = path.file_name() {
            let name = file_name.to_string_lossy().to_lowercase();
            for protected in PROTECTED_FILES {
                if name == *protected {
                    error!("安全拦截: 尝试删除系统关键文件 {}", name);
                    return true;
                }
            }
        }

        // 第3层：在Windows目录下保护特定扩展名（只认盘符后第一层是 windows 的路径，
        // 避免 D:\backup\windows\foo.dll 这类普通目录被误锁）
        if is_system_windows_dir(&path_str) {
            if let Some(ext) = path.extension() {
                let ext_str = ext.to_string_lossy().to_lowercase();
                if PROTECTED_EXTENSIONS_IN_WINDOWS.contains(&ext_str.as_str()) {
                    error!("安全拦截: 尝试删除Windows目录下的系统文件 {}", path_str);
                    return true;
                }
            }
        }

        // 第4层：检查是否是用户配置文件夹的根目录
        let user_critical_paths = [
            "\\appdata\\local",
            "\\appdata\\roaming",
            "\\documents",
            "\\desktop",
            "\\downloads",
        ];
        for critical in &user_critical_paths {
            // 只保护根目录，不保护子目录
            if path_str.ends_with(critical) {
                error!("安全拦截: 尝试删除用户关键目录 {}", path_str);
                return true;
            }
        }

        // 第5层：检查是否是驱动器根目录
        if path_str.len() <= 3 && path_str.ends_with("\\") {
            error!("安全拦截: 尝试删除驱动器根目录 {}", path_str);
            return true;
        }

        false
    }

    /// 验证路径是否在允许删除的范围内
    fn is_in_allowed_scope(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy().to_lowercase();

        // 允许删除的路径范围
        let allowed_scopes = [
            "\\temp",
            "\\tmp",
            "\\cache",
            "\\caches",
            "\\temporary",
            "\\appdata\\local\\temp",
            "\\appdata\\local\\microsoft\\windows\\temporary",
            "\\appdata\\local\\microsoft\\windows\\inetcache",
            "\\appdata\\local\\microsoft\\windows\\explorer", // 缩略图缓存
            "\\windows\\temp",
            "\\windows\\prefetch",
            "\\windows\\softwaredistribution\\download",
            "\\windows\\softwaredistribution\\deliveryoptimization",
            "\\deliveryoptimization\\",
            "\\programdata\\microsoft\\windows defender\\localcopy",
            "\\programdata\\microsoft\\windows defender\\support",
            "\\d3d_cache",
            "\\$recycle.bin", // 回收站内容
            "\\.log",
            "\\.tmp",
            "\\.bak",
            "\\crash",
            "\\dumps",
        ];

        for scope in &allowed_scopes {
            if path_str.contains(scope) {
                return true;
            }
        }

        // 检查文件扩展名是否在允许列表
        if let Some(ext) = path.extension() {
            let ext_str = ext.to_string_lossy().to_lowercase();
            let allowed_exts = ["tmp", "temp", "log", "bak", "old", "dmp", "etl"];
            if allowed_exts.contains(&ext_str.as_str()) {
                return true;
            }
        }

        false
    }
}

impl Default for DeleteEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 开了开关时，东西必须真的搬进自带回收区 —— 原位置没了，但内容还在、能还原。
    ///
    /// 为什么不测系统回收站：实测 `trash::delete` 在本机会返回 Ok 却永久删除，
    /// 回收站条目数根本不增加。测「条目数变多」等于测一个不存在的保证。
    /// 自己管回收区之后，这件事变成可断言的：文件搬到了确定目录。
    #[test]
    fn recycle_switch_moves_into_local_trash() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".tmp-test")
            .join("recycle_probe");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("建临时目录");

        let probe = dir.join("probe.txt");
        fs::write(&probe, b"feiyu recycle probe").expect("写探针文件");

        let engine = DeleteEngine::new().with_recycle_bin(true);
        let result = engine.delete_paths(&[probe.to_string_lossy().to_string()]);

        assert_eq!(result.failed_count, 0, "删除不该失败");
        assert!(!probe.exists(), "文件应从原位置消失");

        // 关键：算作「移入回收区」，不能算作「已释放」——
        // 东西还在盘上，说释放了就是骗人。
        assert_eq!(result.moved_to_trash_count, 1, "应记为移入回收区 1 条");
        assert!(result.moved_to_trash_size > 0, "应统计移入的字节数");
        assert_eq!(result.success_count, 0, "移入回收区不是删除");
        assert_eq!(result.freed_size, 0, "空间还没释放，不能报已释放");

        // 内容真的还在回收区里
        let entries = crate::cleaner::local_trash::list_trash();
        let mine: Vec<_> = entries
            .iter()
            .filter(|e| e.original_path.contains("recycle_probe"))
            .collect();
        assert_eq!(mine.len(), 1, "回收区里应该有 1 条记录");
        assert_eq!(
            fs::read(&mine[0].stored_path).unwrap(),
            b"feiyu recycle probe",
            "内容必须完整"
        );

        // 能还原回去
        let restored = crate::cleaner::local_trash::restore_trash(&[mine[0].id.clone()]);
        assert_eq!(restored.restored, 1);
        assert!(probe.exists(), "还原后原位置应有文件");

        let _ = fs::remove_dir_all(&dir);
    }

    /// 默认（不开开关）时走永久删除，且不该在自带回收区留下任何条目。
    #[test]
    fn direct_delete_leaves_no_trash_entry() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".tmp-test")
            .join("direct_probe");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("建临时目录");

        let probe = dir.join("probe.txt");
        fs::write(&probe, b"feiyu direct probe").expect("写探针文件");

        let before = crate::cleaner::local_trash::list_trash().len();

        let engine = DeleteEngine::new();
        let result = engine.delete_paths(&[probe.to_string_lossy().to_string()]);

        assert_eq!(result.failed_count, 0);
        assert!(!probe.exists());
        assert_eq!(result.success_count, 1, "应是真删掉了");
        assert_eq!(result.moved_to_trash_count, 0, "不该进回收区");

        let after = crate::cleaner::local_trash::list_trash().len();
        assert_eq!(after, before, "默认路径直接删，不该在回收区留条目");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_protected_paths() {
        let engine = DeleteEngine::new();

        assert!(engine.is_protected_path(Path::new("C:\\Windows\\System32\\test.dll")));
        // Program Files 本身是安装根，删了整台机器的软件全没，必须拦。
        assert!(engine.is_protected_path(Path::new("C:\\Program Files")));
        // 但它下面的一层软件目录必须放行 —— 深度清理的主要用途就是卸载不用的程序。
        assert!(!engine.is_protected_path(Path::new("C:\\Program Files\\SomeApp")));
        // 系统自己的子树仍然拦住。
        assert!(engine.is_protected_path(Path::new("C:\\Program Files\\WindowsApps\\x.dll")));
        // 只有 Windows 清理向导明确列出的可重建缓存子目录可以穿过系统目录保护。
        assert!(
            !engine.is_protected_path(Path::new("C:\\Windows\\System32\\d3d_cache\\shader.bin"))
        );
        assert!(!engine.is_protected_path(Path::new(
            "C:\\ProgramData\\Microsoft\\Windows Defender\\Support\\MPLog.log"
        )));
        assert!(engine.is_protected_path(Path::new(
            "C:\\ProgramData\\Microsoft\\Windows Defender\\Quarantine\\entry.bin"
        )));
        assert!(!engine.is_protected_path(Path::new("C:\\Temp\\test.tmp")));
        // 旧版 Windows 安装由系统托管：应用内删不掉，且中途失败会留下"删一半"的状态，
        // 只能走磁盘清理 / 存储感知，所以这里必须拦住（扫描侧不受影响，仍会照常列出大小）。
        assert!(engine.is_protected_path(Path::new("C:\\Windows.old")));
        assert!(engine.is_protected_path(Path::new(
            "C:\\Windows.old\\Windows\\System32\\old.dll"
        )));
        assert!(engine.is_protected_path(Path::new("C:\\$Windows.~BT")));
    }
}

// ============================================================================
// 回收站删除 —— 用户能看到、能捡回来的删除方式
// ============================================================================
//
// # 为什么这里没有「调系统回收站」的代码了
//
// 原先这里是 `trash::delete(path)`。实测证明它在 Windows 的部分进程上下文里
// 会**返回 Ok 却把文件永久删掉**：文件消失在原位置，回收站里也找不到，而
// `trash::os_limited::list()` 在同一进程里读到 0 条（用 Shell COM 枚举实际
// 有 29 条）—— 即回收站通道不通，API 把错误吞了。
//
// 对数据安全来说这是最坏的一种失败：调用方以为还能找回，其实已经没了。
// 所以改用 `crate::cleaner::local_trash` 自己管一个可验证的回收区 ——
// 「移入」就是真的搬到一个确定目录，「还原」就是搬回来，全程可断言。
