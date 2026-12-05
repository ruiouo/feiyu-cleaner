// ============================================================================
// 大文件扫描模块
// 负责遍历用户选择的磁盘，用最小堆收集 Top N 最大文件
// ============================================================================

use serde::{Deserialize, Serialize};
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use tauri::{Emitter, Window};
use walkdir::WalkDir;

#[cfg(target_os = "windows")]
pub(crate) const CLOUD_PLACEHOLDER_ATTRIBUTES: u32 = 0x0004_0000 // FILE_ATTRIBUTE_RECALL_ON_OPEN
    | 0x0040_0000; // FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS

#[cfg(target_os = "windows")]
pub(crate) fn has_cloud_placeholder_attributes(file_attributes: u32) -> bool {
    (file_attributes & CLOUD_PLACEHOLDER_ATTRIBUTES) != 0
}

#[cfg(target_os = "windows")]
fn is_cloud_placeholder(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    // 仅依据“访问时需要从云端召回数据”的属性，避免误伤其他类型的离线文件。
    has_cloud_placeholder_attributes(metadata.file_attributes())
}

// 全局取消标志，跨线程共享
static LARGE_FILE_SCAN_CANCELLED: AtomicBool = AtomicBool::new(false);

// ============================================================================
// 数据结构
// ============================================================================

/// 大文件扫描结果条目
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct LargeFileEntry {
    pub path: String,
    pub size: u64,
    pub modified: i64,
    /// 风险等级 (1-5)，由后端路径规则计算
    pub risk_level: u8,
    /// 来源标签（如"微信文件"、"虚拟机磁盘"、"系统临时文件"）
    pub source_label: String,
}

impl Ord for LargeFileEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.size
            .cmp(&other.size)
            .then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for LargeFileEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 扫描进度事件负载
#[derive(Debug, Clone, Serialize)]
pub struct LargeFileScanProgress {
    pub current_path: String,
    pub scanned_count: u64,
    pub found_count: usize,
    /// 扫描引擎标识: "mft" / "walkdir"
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub elapsed_ms: u64,
    /// 当前阶段的关键数字（分段/读盘/解析、记录数、候选数…）
    #[serde(default)]
    pub detail: String,
}

// ============================================================================
// 命令入口
// ============================================================================

/// 重置取消标志
pub fn reset_cancelled() {
    LARGE_FILE_SCAN_CANCELLED.store(false, AtomicOrdering::SeqCst);
}

/// 设置取消标志
pub fn cancel() {
    log::info!("收到取消大文件扫描请求");
    LARGE_FILE_SCAN_CANCELLED.store(true, AtomicOrdering::SeqCst);
}

pub(crate) fn is_cancelled() -> bool {
    LARGE_FILE_SCAN_CANCELLED.load(AtomicOrdering::SeqCst)
}

/// 执行大文件扫描（阻塞，应在 spawn_blocking 中调用）
pub fn scan(
    window: &Window,
    top_n: usize,
    drive_letter: char,
) -> Result<Vec<LargeFileEntry>, String> {
    #[cfg(target_os = "windows")]
    {
        use std::time::Instant;

        let drive_letter = drive_letter.to_ascii_uppercase();
        // 所有扫描引擎共享同一个盘符根路径，避免前端切盘后 MFT 与 WalkDir 扫描目标不一致。
        let root = format!("{}:\\", drive_letter);

        log::info!("开始扫描大文件: {} (Top {})", root, top_n);

        // ========================================================================
        // 尝试 MFT 全量直读引擎（管理员 + NTFS 时秒级完成）
        // ========================================================================
        {
            use crate::scanner::big_files_engine::mft_core;
            let is_admin = mft_core::is_elevated();
            let is_ntfs_drive = mft_core::is_ntfs(drive_letter);

            // 通过 progress event 告知前端 MFT 状态（release 无控制台）
            let _ = window.emit(
                "large-file-scan:progress",
                LargeFileScanProgress {
                    current_path: format!(
                        "管理员:{}, NTFS:{}, 引擎:{}",
                        if is_admin { "是" } else { "否" },
                        if is_ntfs_drive { "是" } else { "否" },
                        if is_admin && is_ntfs_drive {
                            "MFT"
                        } else {
                            "常规"
                        }
                    ),
                    scanned_count: 0,
                    found_count: 0,
                    backend: if is_admin && is_ntfs_drive {
                        "mft".into()
                    } else {
                        "walkdir".into()
                    },
                    stage: "detect".into(),
                    message: "正在检测扫描引擎".into(),
                    elapsed_ms: 0,
                    detail: String::new(),
                },
            );
            if is_admin && is_ntfs_drive {
                log::info!("[BigFiles] 尝试 MFT 全量直读引擎...");
                let _ = window.emit(
                    "large-file-scan:progress",
                    LargeFileScanProgress {
                        current_path: "正在初始化 MFT 全量扫描引擎...".into(),
                        scanned_count: 0,
                        found_count: 0,
                        backend: "mft".into(),
                        stage: "init".into(),
                        message: "正在初始化 MFT 全量扫描引擎".into(),
                        elapsed_ms: 0,
                        detail: String::new(),
                    },
                );

                match crate::scanner::big_files_engine::mft_bigfiles::scan_top_files_via_mft(
                    top_n,
                    drive_letter,
                    |progress| {
                        let _ = window.emit(
                            "large-file-scan:progress",
                            LargeFileScanProgress {
                                current_path: progress.message.clone(),
                                scanned_count: progress.processed as u64,
                                found_count: progress.found_count,
                                backend: "mft".into(),
                                stage: progress.stage.clone(),
                                message: progress.message,
                                elapsed_ms: progress.elapsed_ms,
                                detail: progress.detail,
                            },
                        );
                    },
                ) {
                    Ok(results) if !results.is_empty() => {
                        log::info!("[BigFiles] MFT 全量扫描完成，返回 {} 个文件", results.len());
                        return Ok(results);
                    }
                    Ok(_empty) => {
                        let _ = window.emit(
                            "large-file-scan:progress",
                            LargeFileScanProgress {
                                current_path: "MFT 返回空结果，降级到常规扫描...".into(),
                                scanned_count: 0,
                                found_count: 0,
                                backend: "walkdir".into(),
                                stage: "fallback".into(),
                                message: "MFT 返回空结果，降级到常规扫描".into(),
                                elapsed_ms: 0,
                                detail: String::new(),
                            },
                        );
                    }
                    Err(e) => {
                        if is_cancelled() || e.contains("扫描已取消") {
                            log::info!("[BigFiles] MFT 全量扫描被用户取消");
                            let _ = window.emit("large-file-scan:cancelled", ());
                            return Ok(Vec::new());
                        }
                        let _ = window.emit(
                            "large-file-scan:progress",
                            LargeFileScanProgress {
                                current_path: format!("MFT 失败: {}，降级到常规扫描...", e),
                                scanned_count: 0,
                                found_count: 0,
                                backend: "walkdir".into(),
                                stage: "fallback".into(),
                                message: format!("MFT 失败: {}，降级到常规扫描", e),
                                elapsed_ms: 0,
                                detail: String::new(),
                            },
                        );
                    }
                }
            }
        }

        // ========================================================================
        // 降级：WalkDir 遍历（原有方案）
        // ========================================================================
        let mut heap: BinaryHeap<Reverse<LargeFileEntry>> = BinaryHeap::new();
        let mut file_count: u64 = 0;
        let mut last_emit = Instant::now();

        for entry in WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                if e.file_type().is_dir() {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    if name == "$recycle.bin" || name == "system volume information" {
                        return false;
                    }
                    if name == "winsxs" {
                        if let Some(parent) = e.path().parent() {
                            if parent
                                .to_string_lossy()
                                .to_lowercase()
                                .ends_with("\\windows")
                            {
                                return false;
                            }
                        }
                    }
                }
                true
            })
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
        {
            if LARGE_FILE_SCAN_CANCELLED.load(AtomicOrdering::SeqCst) {
                log::info!("大文件扫描被用户取消，已扫描 {} 个文件", file_count);
                let _ = window.emit("large-file-scan:cancelled", ());
                let mut results: Vec<LargeFileEntry> =
                    heap.into_iter().map(|item| item.0).collect();
                results.sort_by(|a, b| b.size.cmp(&a.size));
                return Ok(results);
            }

            let path = entry.path().to_path_buf();
            let path_str = path.to_string_lossy().to_string();

            if let Ok(metadata) = entry.metadata() {
                if is_cloud_placeholder(&metadata) {
                    continue;
                }

                let size = metadata.len();
                let modified = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);

                file_count += 1;

                if last_emit.elapsed().as_millis() >= 200 || file_count % 1000 == 0 {
                    let progress = LargeFileScanProgress {
                        current_path: path_str.clone(),
                        scanned_count: file_count,
                        found_count: heap.len(),
                        backend: "walkdir".into(),
                        stage: "walkdir".into(),
                        message: format!("正在遍历 {} 盘文件", drive_letter),
                        elapsed_ms: 0,
                        detail: String::new(),
                    };
                    let _ = window.emit("large-file-scan:progress", &progress);
                    last_emit = Instant::now();
                }

                let risk_level = compute_file_risk_level(&path_str);
                let source_label = compute_source_label(&path_str);

                heap.push(Reverse(LargeFileEntry {
                    path: path_str,
                    size,
                    modified,
                    risk_level,
                    source_label,
                }));

                if heap.len() > top_n {
                    heap.pop();
                }
            }
        }

        let mut results: Vec<LargeFileEntry> = heap.into_iter().map(|item| item.0).collect();
        results.sort_by(|a, b| b.size.cmp(&a.size));

        log::info!(
            "大文件扫描完成: 扫描 {} 个文件, 返回 {} 项 (Top {})",
            file_count,
            results.len(),
            top_n,
        );
        Ok(results)
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("此功能仅支持Windows系统".to_string())
    }
}

// ============================================================================
// 风险等级 & 来源标签
// ============================================================================

/// 根据文件路径计算风险等级 (1-5)
///
/// 1 = 安全 (临时文件/缓存)
/// 2 = 低风险 (媒体文件/下载)
/// 3 = 中等风险 (数据库/文档)
/// 4 = 可删但不建议 (程序本体/运行时/大型软件)
/// 5 = 系统关键 (System32/驱动/页面文件)
///
/// 4 和 5 的判定都基于「盘符后第一层目录」，而不是裸 contains：
/// 旧实现 `lower.contains("\\windows\\")` 会把 `D:\backup\windows\foo.dll` 这种
/// 普通目录当成 C 盘系统目录锁死，现在先剥盘符、只看根后的第一层。

/// 盘符后第一层目录名（小写）；非盘符路径（UNC、相对路径）返回 None。
/// `C:\windows\...` → "windows"，`C:\` → None。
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

/// 5 分：系统关键，绝对不可删。
fn is_critical_system_path(lower: &str, root: Option<&str>, file_name_lower: &str, ext: &str) -> bool {
    // 升级残留 / 回收站 / 恢复分区：整根系统托管，不看子目录直接锁死
    let whole_root_locked = matches!(
        root,
        Some("windows.old") | Some("$recycle.bin") | Some("$windows.~bt")
            | Some("$windows.~ws") | Some("recovery")
    );
    if whole_root_locked {
        return true;
    }
    // windows 根下只有核心子目录是「系统关键」，其余是「可删但不建议」（4 分）
    if root == Some("windows") {
        let core = [
            "\\system32\\", "\\syswow64\\", "\\winsxs\\", "\\servicing\\", "\\boot\\",
        ];
        if core.iter().any(|segment| lower.contains(segment)) {
            return true;
        }
    }
    let critical_files = [
        "pagefile.sys", "hiberfil.sys", "swapfile.sys", "ntoskrnl.exe", "bootmgr",
    ];
    if critical_files.contains(&file_name_lower) {
        return true;
    }
    // sys 驱动：system32/syswow64/drivers 下才算，Temp 下的 .sys 临时文件不算
    ext == "sys"
        && (lower.contains("\\system32\\")
            || lower.contains("\\syswow64\\")
            || lower.contains("\\drivers\\"))
}

/// 4 分：可删但不建议。程序本体 / 运行时 / 大型软件。
fn is_discouraged_program_path(lower: &str, root: Option<&str>, ext: &str) -> bool {
    let is_program_file = ["exe", "dll", "ocx", "msi"].contains(&ext);
    // program files 下的程序文件本体（VC++、显卡驱动、.NET、Office/Adobe 等都在这一层）
    if is_program_file && matches!(root, Some("program files") | Some("program files (x86)")) {
        return true;
    }
    // 第一层就是运行时/大软件目录名（Python 常装 C:\Python312、用户目录或 Anaconda，
    // 不在 program files 下，得单独认）。按「第一层目录名前缀」匹配而不是 contains：
    // 后者会把 D:\game\python_mods\run.exe 这类普通目录也判成软件本体。
    let runtime_roots = [
        "python", "anaconda", "miniconda", "nodejs", "dotnet", "ruby", "golang",
    ];
    if is_program_file && root.is_some_and(|r| runtime_roots.iter().any(|n| r.starts_with(n))) {
        return true;
    }
    // windows 根下非 temp 的其他文件（升级缓存等）——可删但不建议
    root == Some("windows") && !lower.contains("\\temp\\")
}

pub(crate) fn compute_file_risk_level(path: &str) -> u8 {
    let lower = path.to_lowercase();
    let file_name = std::path::Path::new(path)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("");
    let file_name_lower = file_name.to_lowercase();
    let ext = file_name_lower.rsplit('.').next().unwrap_or("");
    let root = first_dir(&lower);

    // Windows 更新缓存可安全清理，必须在系统根判定之前放行
    if lower.contains("\\windows\\softwaredistribution\\download\\") {
        return 1;
    }
    if is_critical_system_path(&lower, root, file_name_lower.as_str(), ext) {
        return 5;
    }
    if is_discouraged_program_path(&lower, root, ext) {
        return 4;
    }

    // 3 — 中等风险
    let data_exts = [
        "db", "sqlite", "mdf", "ldf", "accdb", "mdb", "vmdk", "vdi", "vhd", "vhdx", "doc", "docx",
        "xls", "xlsx", "ppt", "pptx", "pdf",
    ];
    if data_exts.contains(&ext) {
        return 3;
    }

    // 2 — 低风险
    let media_exts = [
        "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mp3", "wav", "flac",
    ];
    if media_exts.contains(&ext) {
        return 2;
    }
    if lower.contains("\\downloads\\") || lower.contains("\\desktop\\") {
        return 2;
    }

    // 1 — 安全
    if lower.contains("\\temp\\") || lower.contains("\\tmp\\") || lower.contains("\\cache\\") {
        return 1;
    }
    let safe_exts = ["log", "tmp", "bak", "old", "dmp"];
    if safe_exts.contains(&ext) {
        return 1;
    }

    3
}

/// 根据文件路径识别来源标签
pub(crate) fn compute_source_label(path: &str) -> String {
    let lower = path.to_lowercase();
    let file_name = std::path::Path::new(path)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("");
    let file_name_lower = file_name.to_lowercase();
    let ext = file_name_lower.rsplit('.').next().unwrap_or("");

    // 按扩展名识别
    if ["vmdk", "vdi", "vhd", "vhdx"].contains(&ext) {
        return "虚拟机磁盘".to_string();
    }
    if ext == "dmp" || file_name_lower == "memory.dmp" {
        return "内存转储".to_string();
    }
    if ["iso", "img"].contains(&ext) {
        return "光盘镜像".to_string();
    }
    if ["db", "sqlite", "mdf", "ldf", "accdb", "mdb"].contains(&ext) {
        return "数据库文件".to_string();
    }
    if [
        "zip", "rar", "7z", "tar", "gz", "bz2", "xz", "zst", "cab", "tar.gz",
    ]
    .contains(&ext)
    {
        return "压缩包".to_string();
    }
    if ext == "log" {
        return "日志文件".to_string();
    }

    // 按路径模式识别
    if lower.contains("\\windows\\temp\\") || lower.contains("\\appdata\\local\\temp\\") {
        return "系统临时文件".to_string();
    }
    if lower.contains("\\windows\\softwaredistribution\\") {
        return "Windows 更新缓存".to_string();
    }
    if lower.contains("\\steam\\") {
        return "Steam 游戏文件".to_string();
    }
    if lower.contains("\\wechat files\\") {
        return "微信文件".to_string();
    }
    if lower.contains("\\chrome\\") || lower.contains("\\google\\chrome\\") {
        return "Chrome 浏览器".to_string();
    }
    if lower.contains("\\edge\\") || lower.contains("\\microsoft\\edge\\") {
        return "Edge 浏览器".to_string();
    }
    if lower.contains("\\firefox\\") {
        return "Firefox 浏览器".to_string();
    }
    if lower.contains("\\downloads\\") {
        return "下载文件".to_string();
    }
    if lower.contains("\\desktop\\") {
        return "桌面文件".to_string();
    }
    if lower.contains("\\recycle") || file_name_lower.starts_with("$r") {
        return "回收站".to_string();
    }

    // 媒体文件
    if ["mp4", "mkv", "avi", "mov", "wmv"].contains(&ext) {
        return "视频文件".to_string();
    }
    if ["mp3", "wav", "flac", "aac"].contains(&ext) {
        return "音频文件".to_string();
    }
    if ["jpg", "jpeg", "png", "gif", "bmp"].contains(&ext) {
        return "图片文件".to_string();
    }

    "未知来源".to_string()
}
