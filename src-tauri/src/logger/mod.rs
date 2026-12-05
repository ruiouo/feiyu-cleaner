// ============================================================================
// 清理日志模块 - 记录每次文件删除操作
// ============================================================================
//
// 功能说明：
// 1. 使用 serde_json 序列化日志数据到 JSON 文件
// 2. 通过 std::fs::read_dir 统计文件数量，实现日志轮转（默认只保留10份）
// 3. 异步写入日志，不阻塞主线程
// 4. 即使日志写入失败，清理逻辑也能继续运行
//
// 日志存储位置：AppData/Roaming/FeiyuCleaner/logs/
// 文件命名格式：cleanup_YYYYMMDD_HHMMSS.json
// ============================================================================

use chrono::Local;
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 默认最大保留的日志文件数量
const DEFAULT_MAX_LOG_FILES: usize = 10;
const MIN_LOG_FILES: usize = 1;
const MAX_LOG_FILES_LIMIT: usize = 100;

fn normalize_log_retention(max_log_files: Option<usize>) -> usize {
    // 日志保留数来自前端本地设置，后端再次收敛边界，防止手动篡改 localStorage 导致无限保留或清空过多日志。
    max_log_files
        .unwrap_or(DEFAULT_MAX_LOG_FILES)
        .clamp(MIN_LOG_FILES, MAX_LOG_FILES_LIMIT)
}

// ============================================================================
// 日志数据结构
// ============================================================================

/// 单条清理记录
///
/// 使用 serde 的 Serialize/Deserialize 特性实现 JSON 序列化：
/// - #[derive(Serialize, Deserialize)] 自动生成序列化代码
/// - serde_json::to_string_pretty() 将结构体转为格式化的 JSON 字符串
/// - serde_json::from_str() 将 JSON 字符串解析为结构体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupLogEntry {
    /// 操作时间戳 (ISO 8601 格式)
    pub timestamp: String,
    /// 清理模块分类 (如 "微信清理", "注册表残留", "大文件清理")
    pub category: String,
    /// 文件/注册表键的绝对路径
    pub path: String,
    /// 释放的空间大小（字节）
    pub size: u64,
    /// 操作结果: "Success" 或 "Failed" 或 "Locked_Pending_Reboot"
    pub result: String,
    /// 错误信息（如果有）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// 单次清理会话的完整日志
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupSession {
    /// 会话开始时间
    pub session_start: String,
    /// 会话结束时间
    pub session_end: String,
    /// 总清理文件数
    pub total_files: usize,
    /// 成功删除数
    pub success_count: usize,
    /// 失败数
    pub failed_count: usize,
    /// 总释放空间（字节）
    pub total_freed_bytes: u64,
    /// 详细清理记录
    pub entries: Vec<CleanupLogEntry>,
}

impl CleanupSession {
    /// 创建新的清理会话
    pub fn new() -> Self {
        Self {
            session_start: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            session_end: String::new(),
            total_files: 0,
            success_count: 0,
            failed_count: 0,
            total_freed_bytes: 0,
            entries: Vec::new(),
        }
    }

    /// 添加清理记录
    pub fn add_entry(&mut self, entry: CleanupLogEntry) {
        if entry.result == "Success" {
            self.success_count += 1;
            self.total_freed_bytes += entry.size;
        } else {
            self.failed_count += 1;
        }
        self.total_files += 1;
        self.entries.push(entry);
    }

    /// 完成会话
    pub fn finish(&mut self) {
        self.session_end = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    }
}

impl Default for CleanupSession {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// 日志管理器
// ============================================================================

/// 清理日志管理器
///
/// 负责：
/// 1. 将清理记录写入 JSON 文件
/// 2. 管理日志文件数量（轮转）
/// 3. 提供异步写入接口
pub struct CleanupLogger {
    /// 日志存储目录
    log_dir: PathBuf,
}

impl CleanupLogger {
    /// 创建日志管理器
    ///
    /// # Arguments
    /// * `app_data_dir` - 应用数据目录 (AppData/Roaming/FeiyuCleaner)
    pub fn new(app_data_dir: &Path) -> Self {
        let log_dir = app_data_dir.join("logs");

        // 确保日志目录存在
        if let Err(e) = fs::create_dir_all(&log_dir) {
            error!("创建日志目录失败: {:?}, 错误: {}", log_dir, e);
        }

        Self { log_dir }
    }

    /// 直接保存一批清理记录（不使用会话模式）
    ///
    /// 用于一次性记录多条清理结果
    pub async fn save_cleanup_results(
        &self,
        entries: Vec<CleanupLogEntry>,
        max_log_files: usize,
    ) -> Result<PathBuf, String> {
        if entries.is_empty() {
            return Err("没有清理记录".to_string());
        }

        let mut session = CleanupSession::new();
        for entry in entries {
            session.add_entry(entry);
        }
        session.finish();

        // 生成日志文件名
        let filename = format!("cleanup_{}.json", Local::now().format("%Y%m%d_%H%M%S"));
        let log_path = self.log_dir.join(&filename);

        // 序列化并写入
        let json_content =
            serde_json::to_string_pretty(&session).map_err(|e| format!("序列化失败: {}", e))?;

        fs::write(&log_path, json_content).map_err(|e| format!("写入失败: {}", e))?;

        info!("清理日志已保存: {:?}", log_path);

        // 执行日志轮转
        let log_dir = self.log_dir.clone();
        tokio::spawn(async move {
            if let Err(e) = rotate_logs(&log_dir, max_log_files).await {
                warn!("日志轮转失败: {}", e);
            }
        });

        Ok(log_path)
    }
}

// ============================================================================
// 日志轮转逻辑
// ============================================================================

/// 日志轮转 - 只保留最近 max_log_files 份日志
///
/// 实现逻辑：
/// 1. 使用 std::fs::read_dir() 遍历日志目录
/// 2. 过滤出 .json 文件并收集文件信息
/// 3. 按创建时间排序（最旧的在前）
/// 4. 如果文件数量超过 max_log_files，删除最旧的文件
async fn rotate_logs(log_dir: &Path, max_log_files: usize) -> Result<(), String> {
    debug!("开始日志轮转检查，目录: {:?}", log_dir);
    let max_log_files = max_log_files.clamp(MIN_LOG_FILES, MAX_LOG_FILES_LIMIT);

    // 使用 read_dir 遍历目录，收集所有 JSON 日志文件
    let entries: Vec<_> = match fs::read_dir(log_dir) {
        Ok(dir) => dir
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .map(|ext| ext == "json")
                    .unwrap_or(false)
            })
            .filter_map(|entry| {
                // 获取文件的创建时间（或修改时间作为备选）
                let metadata = entry.metadata().ok()?;
                let created = metadata.created().or_else(|_| metadata.modified()).ok()?;
                Some((entry.path(), created))
            })
            .collect(),
        Err(e) => {
            return Err(format!("读取日志目录失败: {}", e));
        }
    };

    let file_count = entries.len();
    debug!("当前日志文件数量: {}", file_count);

    // 如果文件数量未超过限制，无需轮转
    if file_count <= max_log_files {
        return Ok(());
    }

    // 按创建时间排序（最旧的在前）
    let mut sorted_entries = entries;
    sorted_entries.sort_by(|a, b| a.1.cmp(&b.1));

    // 计算需要删除的文件数量
    let files_to_delete = file_count - max_log_files;
    info!("日志轮转: 需要删除 {} 个旧文件", files_to_delete);

    // 删除最旧的文件
    for (path, _) in sorted_entries.into_iter().take(files_to_delete) {
        match fs::remove_file(&path) {
            Ok(_) => {
                info!("已删除旧日志: {:?}", path);
            }
            Err(e) => {
                warn!("删除旧日志失败: {:?}, 错误: {}", path, e);
            }
        }
    }

    Ok(())
}

// ============================================================================
// 日志命令函数（供 commands.rs 薄包装器调用）
// ============================================================================

/// 清理日志条目（前端传入格式）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupLogEntryInput {
    pub category: String,
    pub path: String,
    pub size: u64,
    pub success: bool,
    pub error_message: Option<String>,
}

/// 记录清理操作到日志文件
pub async fn record_cleanup_action(
    app_data_dir: &Path,
    entries: Vec<CleanupLogEntryInput>,
    max_log_files: Option<usize>,
) -> Result<String, String> {
    use log::info;

    info!("记录清理操作，共 {} 条记录", entries.len());

    if entries.is_empty() {
        return Ok("没有需要记录的清理操作".to_string());
    }

    let logger = CleanupLogger::new(app_data_dir);
    let max_log_files = normalize_log_retention(max_log_files);

    let log_entries: Vec<CleanupLogEntry> = entries
        .into_iter()
        .map(|e| CleanupLogEntry {
            timestamp: Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
            category: e.category,
            path: e.path,
            size: e.size,
            result: if e.success {
                "Success".to_string()
            } else {
                "Failed".to_string()
            },
            error_message: e.error_message,
        })
        .collect();

    match logger
        .save_cleanup_results(log_entries, max_log_files)
        .await
    {
        Ok(path) => {
            info!("清理日志已保存: {:?}", path);
            Ok(format!("日志已保存: {}", path.display()))
        }
        Err(e) => {
            log::warn!("保存清理日志失败: {}", e);
            Err(e)
        }
    }
}

/// 打开日志文件夹（explorer.exe）
pub fn open_logs_folder(app_data_dir: &Path) -> Result<(), String> {
    use log::info;

    info!("打开日志文件夹");

    let log_path = app_data_dir.join("logs");

    if !log_path.exists() {
        std::fs::create_dir_all(&log_path).map_err(|e| format!("创建日志目录失败: {}", e))?;
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&log_path)
            .spawn()
            .map_err(|e| format!("打开文件夹失败: {}", e))?;
    }

    #[cfg(not(target_os = "windows"))]
    {
        return Err("此功能仅支持 Windows 系统".to_string());
    }

    Ok(())
}
