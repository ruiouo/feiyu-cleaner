// ============================================================================
// 真正搬文件：复制 → 校验 → 删源
//
// 【顺序为什么不能变】
// 用户把文件交给我们搬，最怕的是「搬着搬着原文件没了」。所以整个流程只有一个安全
// 顺序：先把内容完整写到新位置，确认字节数对得上，再删源。任一步失败就停在原地，
// 源文件原封不动 —— 代价是可能留下半个副本，那比丢文件好得多，且下次重搬会覆盖。
//
// 【校验为什么只比字节数】
// 全量哈希对几十 GB 的视频要读两遍磁盘，搬家的时间会翻倍。字节数相等 + 复制过程没有
// 报错，已经足够排除「复制被截断」这个最常见的失败形态。真正需要逐位校验的是备份，
// 不是搬家。
// ============================================================================

use super::plan::{target_path_for, MoveFailure, MoveRequest, MoveResult};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tauri::{Emitter, Window};

/// 进度事件名。前端按这个名字监听。
pub const MOVE_PROGRESS_EVENT: &str = "move:progress";

/// 把系统错误翻译成用户能看懂、且能照着做的原因说明。
///
/// 【为什么要翻译】
/// `fs::copy` / `fs::remove_dir_all` 失败时，`io::Error` 的 Display 是
/// 「拒绝访问。(os error 5)」这类系统原话。用户看到「os error 5」只会以为程序坏了，
/// 而真实原因通常是「有程序正开着这个文件夹」或者「后台服务占着它」——这两件事
/// 他自己就能解决。
///
/// 【为什么放在这里】
/// 搬家和删除两条路径都会失败，而且失败原因完全同类（占用、权限、空间）。
/// 同一个判定写两处，迟早会出现「搬家说人话、删除说 os error」的不一致。
/// 所以统一放这个共用模块，两边都调它。
pub(crate) fn explain_io_error(error: &std::io::Error) -> String {
    // Windows 的系统错误码：
    //   5   ERROR_ACCESS_DENIED      权限不足或文件被独占
    //   32  ERROR_SHARING_VIOLATION  别的进程正打开着它
    //   33  ERROR_LOCK_VIOLATION     文件被锁住一块区域
    match error.raw_os_error() {
        Some(5) | Some(32) | Some(33) => {
            // 这三种的共同点：文件本身没坏，是有别的进程占着它。
            "有程序或后台服务正开着它，操作到一半被拦下了。\
             关掉相关的软件（Office、杀毒、同步盘）再试一次"
                .to_string()
        }
        Some(3) => "找不到这个路径了，可能刚被别的程序删掉或改名。重新扫一遍再试".to_string(),
        Some(112) | Some(39) => "目标盘空间不够了，换个盘或者少选几项".to_string(),
        Some(19) => "目标盘写不进去（只读或者被保护了），换一个能写的盘".to_string(),
        _ => format!("{}", error),
    }
}

/// 按错误文本识别原因。有些删除路径把错误提前转成了 String，拿不到错误码。
///
/// 【为什么不统一改成 io::Error】
/// `try_remove_dir_all` 内部会按顺序试多种策略（去只读属性、重启删除等），
/// 每一步的错误都要拼进最终消息里，中途转成 String 是有意为之。为了不改那套
/// 已有逻辑，这里退一步按文本特征认，认出常见几类就够用了。
pub(crate) fn explain_error_text(message: &str) -> String {
    let lower = message.to_lowercase();
    // 中文系统报「拒绝访问」，英文系统报 "Access is denied"，都要认。
    if lower.contains("os error 5")
        || lower.contains("拒绝访问")
        || lower.contains("access is denied")
        || lower.contains("os error 32")
        || lower.contains("os error 33")
        || lower.contains("being used by another process")
        || lower.contains("正被另一进程使用")
    {
        return "有程序或后台服务正开着它，关掉相关的软件（Office、杀毒、同步盘）再试一次"
            .to_string();
    }
    if lower.contains("os error 112") || lower.contains("os error 39") || lower.contains("磁盘空间不足")
    {
        return "目标盘空间不够了，换个盘或者少选几项".to_string();
    }
    if lower.contains("os error 3") || lower.contains("找不到") || lower.contains("not found") {
        return "找不到这个路径了，可能刚被别的程序删掉或改名。重新扫一遍再试".to_string();
    }
    message.to_string()
}

/// 进度事件间隔。500ms 和删除引擎保持一致，用户能感到「在动」又不至于刷爆 IPC。
const PROGRESS_INTERVAL_MS: u128 = 500;

/// 用户点了「停下来」的标记。
///
/// 【为什么用 static 而不是让 move_files 收一个句柄】
/// 搬文件跑在 spawn_blocking 里，命令层拿不到它的栈；而用户可能在几万个文件的中途喊停。
/// 一个进程级的原子布尔就够用，且不必为一个「停止」发明一套通道。
static MOVE_CANCELLED: AtomicBool = AtomicBool::new(false);

/// 每次开始搬之前清掉上一轮的停止标记，否则上次点了停，这次刚启动就会立刻退。
pub fn reset_cancelled() {
    MOVE_CANCELLED.store(false, Ordering::SeqCst);
}

/// 用户要求停止。
pub fn cancel() {
    MOVE_CANCELLED.store(true, Ordering::SeqCst);
}

fn is_cancelled() -> bool {
    MOVE_CANCELLED.load(Ordering::SeqCst)
}

/// 搬家进度。字段名沿用 EnhancedDeleteProgress 的风格，前端不用记两套。
#[derive(Debug, Clone, serde::Serialize)]
pub struct MoveProgress {
    pub phase: String,
    pub processed: usize,
    pub total: usize,
    pub success: usize,
    pub failed: usize,
    pub moved_size: u64,
    pub elapsed_ms: u64,
    /// 当前正在处理的文件，界面上显示出来比只转圈更让人安心。
    pub current_path: String,
}

/// 执行搬文件。
pub fn move_files(window: &Window, request: &MoveRequest) -> Result<MoveResult, String> {
    let started = Instant::now();
    let target_drive = super::plan::normalize_drive_letter(&request.target_drive)?;

    // 先把能提前判死的错误判掉，别让用户等十分钟才被告知空间不够。
    let needed: u64 = request
        .paths
        .iter()
        .filter_map(|path| fs::metadata(path).ok())
        .map(|meta| meta.len())
        .sum();
    let free = query_free_space(&target_drive)?;
    if free < needed {
        return Err(format!(
            "{} 盘放不下：还需要 {}，现在只剩 {}",
            target_drive,
            format_size(needed),
            format_size(free)
        ));
    }

    let total = request.paths.len();
    let mut result = MoveResult::default();
    let mut last_emit = Instant::now();

    for (index, source_path) in request.paths.iter().enumerate() {
        // 停下来要在「下一个文件」的边界上生效，不能打断正在复制的那个文件 ——
        // 半截副本比多等几秒糟得多。已经搬完的保持搬完，没轮到的原样留在原处。
        if is_cancelled() {
            result.cancelled = true;
            break;
        }

        let source = PathBuf::from(source_path);
        let outcome = move_one_file(&source, &target_drive);

        match outcome {
            Ok(moved_file) => {
                result.moved.push(source_path.clone());
                result.moved_size = result.moved_size.saturating_add(moved_file.size);
                // 搬文件是「复制 + 删源」，原位置什么都不留。不留账本就再也没法搬回来，
                // 所以每成功一个就记一笔 —— 记账失败只写日志，不影响这次搬家。
                super::history::record_move(&moved_file.source, &moved_file.target, moved_file.size);
            }
            Err(reason) => result.failed.push(MoveFailure {
                path: source_path.clone(),
                reason,
            }),
        }

        if last_emit.elapsed().as_millis() >= PROGRESS_INTERVAL_MS || index + 1 == total {
            let _ = window.emit(
                MOVE_PROGRESS_EVENT,
                MoveProgress {
                    phase: "moving".to_string(),
                    processed: index + 1,
                    total,
                    success: result.moved.len(),
                    failed: result.failed.len(),
                    moved_size: result.moved_size,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    current_path: source_path.clone(),
                },
            );
            last_emit = Instant::now();
        }
    }

    // 被叫停时也发一次终态，否则界面会永远停在「正在搬」。
    if result.cancelled {
        let _ = window.emit(
            MOVE_PROGRESS_EVENT,
            MoveProgress {
                phase: "cancelled".to_string(),
                processed: result.moved.len() + result.failed.len(),
                total,
                success: result.moved.len(),
                failed: result.failed.len(),
                moved_size: result.moved_size,
                elapsed_ms: started.elapsed().as_millis() as u64,
                current_path: String::new(),
            },
        );
    }

    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

/// 搬成功后要记进账本的三样东西。搬文件原位置不留联接，只能靠账本反推。
struct MovedFile {
    source: PathBuf,
    target: PathBuf,
    size: u64,
}

/// 搬一个文件。成功返回它从哪搬到哪、多大。
///
/// 失败时必须保证源文件还在 —— 所有错误分支都在删源之前返回。
fn move_one_file(source: &Path, target_drive: &str) -> Result<MovedFile, String> {
    let metadata = fs::metadata(source).map_err(|error| format!("读不到文件: {}", error))?;
    if !metadata.is_file() {
        return Err("不是普通文件".to_string());
    }
    // 素材目录和 AppData 里的文件不再拦。
    //
    // 【为什么放宽到连注册表登记的安装目录也不拦】
    // 用户的判断很直接：不会让程序坏就该允许搬，慢一点是他自己选的盘造成的。
    // 目录搬家会在原位置留联接，程序按原路径照旧读得到；单文件搬家每一步都记账，
    // 「搬回原处」能原样放回去。以前拦安装目录是怕程序起不来，但留联接之后
    // 那个前提不成立了。
    //
    // 仍然硬拦的只剩云盘占位文件 —— 它在本地根本没有实体内容。
    //
    // 云盘占位文件在本地没有实体数据，复制它会触发一次云端下载，
    // 而且删掉本地占位符会让用户在别的设备上看不到这个文件。
    if is_cloud_placeholder(&metadata) {
        return Err("这个文件在云端，本地没有实体内容".to_string());
    }
    let size = metadata.len();

    let target = target_path_for(source, target_drive)?;
    if target.exists() {
        return Err(format!("目标已有同名文件，没有覆盖: {}", target.display()));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("无法建立目标目录: {}", error))?;
    }

    // 第一步：复制。失败就直接返回，源文件还没动。
    fs::copy(source, &target).map_err(|error| format!("复制失败: {}", error))?;

    // 第二步：校验。字节数不一致说明复制被截断，删掉残片并保留源文件。
    let copied = fs::metadata(&target).map(|meta| meta.len()).unwrap_or(0);
    if copied != size {
        let _ = fs::remove_file(&target);
        return Err(format!(
            "复制不完整（{} / {} 字节），已保留原文件",
            copied, size
        ));
    }

    // 第三步：删源。前面都成功了才走到这里。
    if let Err(error) = fs::remove_file(source) {
        // 源删不掉时目标副本已经存在，两份都在 —— 这不算搬成功，如实报失败，
        // 让用户自己决定删哪份。绝不能假装成功。
        return Err(format!("已复制到新位置，但原文件删不掉: {}", error));
    }
    Ok(MovedFile {
        source: source.to_path_buf(),
        target,
        size,
    })
}

/// 查询某个盘的可用空间。
///
/// 搬缓存和搬数据目录都要在动手前先问一次 —— 一个 14 GB 的聊天记录搬到只剩 3 GB 的盘，
/// 复制到一半才失败，虽然会回滚，但用户白等十几分钟。
pub(crate) fn query_free_space(drive_letter: &str) -> Result<u64, String> {
    let root = format!("{}\\", drive_letter.trim_end_matches('\\'));
    #[cfg(windows)]
    {
        use winapi::um::fileapi::GetDiskFreeSpaceExW;
        use winapi::um::winnt::ULARGE_INTEGER;

        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let mut available: ULARGE_INTEGER = unsafe { std::mem::zeroed() };
        let mut total: ULARGE_INTEGER = unsafe { std::mem::zeroed() };
        let mut free: ULARGE_INTEGER = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut available,
                &mut total,
                &mut free,
            )
        };
        if ok == 0 {
            return Err(format!("无法读取 {} 的剩余空间", root));
        }
        Ok(unsafe { *free.QuadPart() })
    }
    #[cfg(not(windows))]
    {
        let _ = root;
        Err("此功能仅支持 Windows".to_string())
    }
}

/// 判断是不是云盘占位文件。
fn is_cloud_placeholder(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        return crate::scanner::big_files::has_cloud_placeholder_attributes(
            metadata.file_attributes(),
        );
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[unit])
    } else {
        format!("{:.2} {}", value, UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.00 KB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.00 GB");
    }
}
