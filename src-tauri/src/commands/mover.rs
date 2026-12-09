// ============================================================================
// 搬家命令
//
// 【为什么这些命令都返回 Result<... , String>】
// 搬家的失败原因必须原样交给界面：「目标盘空间不够」「请先退出 msedge.exe」
// 这类话比一句「操作失败」有用得多。所以底层每个函数都把具体原因拼好往上抛，
// 命令层只做参数校验和线程切换。
// ============================================================================

use crate::mover::{
    app_data, cache_dirs, cancel_move as halt_move, move_files as run_move_files, protect,
    reset_move_cancelled, revert, scan, units, AppDataMoveResult, AppDataTarget, CacheMoveResult,
    CacheTarget, MoveRequest, MoveResult, MovableScanResult, MovedItem, ProtectedRoot, RevertResult,
};
use log::info;
use std::time::Instant;
use tauri::{Emitter, Window};

/// 搬缓存 / 搬数据目录的分段进度事件名。
///
/// 与搬文件的 `move:progress` 分开：一个是「第几个文件」，一个是「第几项里的第多少字节」，
/// 字段和含义都不一样，混在一条事件里前端要写一堆 if。
pub const BATCH_PROGRESS_EVENT: &str = "move:batch-progress";

/// 进度推送间隔，和搬文件保持一致。
const BATCH_PROGRESS_INTERVAL_MS: u128 = 500;

/// 扫描某个盘里可以搬走的个人文件（文档 / 照片 / 视频）。
#[tauri::command]
pub async fn scan_movable_files(
    drive_letter: String,
    kinds: Vec<String>,
) -> Result<MovableScanResult, String> {
    info!("开始扫描可搬家文件: {} {:?}", drive_letter, kinds);
    let parsed = scan::MovableKind::parse_list(&kinds);
    scan::reset_cancelled();

    let result = tokio::task::spawn_blocking(move || scan::scan_movable_files(&drive_letter, &parsed))
        .await
        .map_err(|error| format!("扫描任务异常: {}", error))??;

    info!(
        "可搬家文件扫描完成: {} 个, {} 字节",
        result.total_files, result.total_size
    );
    Ok(result)
}

/// 取消正在进行的可搬家文件扫描。
#[tauri::command]
pub fn cancel_movable_scan() {
    scan::cancel();
}

/// 搬走选中的个人文件。
#[tauri::command]
pub async fn move_files(window: Window, request: MoveRequest) -> Result<MoveResult, String> {
    info!("开始搬文件: {} 个 → {}", request.paths.len(), request.target_drive);
    if request.paths.is_empty() {
        return Err("没有选中要搬的文件".to_string());
    }
    // 清掉上一轮可能残留的停止标记，否则这次一点开始就会立刻退出。
    reset_move_cancelled();
    let result = tokio::task::spawn_blocking(move || run_move_files(&window, &request))
        .await
        .map_err(|error| format!("搬家任务异常: {}", error))??;

    info!(
        "搬文件完成: 成功 {}, 失败 {}",
        result.moved.len(),
        result.failed_count()
    );
    Ok(result)
}

/// 中途停止搬文件。
///
/// 生效点在「两个文件之间」：正在复制的那个会写完再停，绝不会留下半个文件。
/// 已经搬走的保持搬走，没轮到的原样留在原处。
#[tauri::command]
pub fn cancel_move_files() {
    info!("用户要求停止搬文件");
    halt_move();
}

/// 列出所有「因为有程序在用而不搬」的目录，界面上展示给用户看。
///
/// 这不是必须的接口，但用户会问「我游戏目录里的图为什么没列出来」，
/// 与其在界面上含糊地说「已跳过一些」，不如把清单摆给他。
#[tauri::command]
pub async fn list_protected_roots() -> Result<Vec<ProtectedRoot>, String> {
    tokio::task::spawn_blocking(protect::protected_roots_for_ui)
        .await
        .map_err(|error| format!("读取受保护目录异常: {}", error))
}

/// 列出可以搬的缓存目录（含「现在能不能搬」的状态）。
#[tauri::command]
pub async fn list_movable_caches() -> Result<Vec<CacheTarget>, String> {
    tokio::task::spawn_blocking(cache_dirs::list_cache_targets)
        .await
        .map_err(|error| format!("读取缓存列表异常: {}", error))
}

/// 搬走选中的缓存目录（会在原位置留联接）。
#[tauri::command]
pub async fn move_cache_dirs(
    window: Window,
    ids: Vec<String>,
    target_drive: String,
) -> Result<CacheMoveResult, String> {
    info!("开始搬缓存: {:?} → {}", ids, target_drive);
    if ids.is_empty() {
        return Err("没有选中要搬的缓存".to_string());
    }
    let result = tokio::task::spawn_blocking(move || {
        let mut last = Instant::now();
        cache_dirs::move_caches_tracked(&ids, &target_drive, &mut |progress| {
            // 节流：一个缓存目录动辄几千个文件，每个文件都推一次会把 IPC 打满。
            if last.elapsed().as_millis() >= BATCH_PROGRESS_INTERVAL_MS {
                last = Instant::now();
                let _ = window.emit(BATCH_PROGRESS_EVENT, &progress);
            }
        })
    })
    .await
    .map_err(|error| format!("搬缓存任务异常: {}", error))??;

    info!(
        "搬缓存完成: 成功 {}, 跳过 {}, 失败 {}",
        result.moved.len(),
        result.skipped.len(),
        result.failed.len()
    );
    Ok(result)
}

/// 列出可以连索引一起搬走的软件数据目录（QQ / 微信 / 游戏存档等）。
#[tauri::command]
pub async fn list_app_data_dirs() -> Result<Vec<AppDataTarget>, String> {
    tokio::task::spawn_blocking(app_data::list_app_data_targets)
        .await
        .map_err(|error| format!("读取数据目录列表异常: {}", error))
}

/// 把选中的数据目录整块搬到目标盘，原位置留联接。
#[tauri::command]
pub async fn move_app_data_dirs(
    window: Window,
    ids: Vec<String>,
    target_drive: String,
) -> Result<AppDataMoveResult, String> {
    info!("开始搬数据目录: {:?} → {}", ids, target_drive);
    if ids.is_empty() {
        return Err("没有选中要搬的数据目录".to_string());
    }
    let result = tokio::task::spawn_blocking(move || {
        let mut last = Instant::now();
        app_data::move_app_datas_tracked(&ids, &target_drive, &mut |progress| {
            if last.elapsed().as_millis() >= BATCH_PROGRESS_INTERVAL_MS {
                last = Instant::now();
                let _ = window.emit(BATCH_PROGRESS_EVENT, &progress);
            }
        })
    })
    .await
    .map_err(|error| format!("搬数据目录任务异常: {}", error))??;

    info!(
        "搬数据目录完成: 成功 {}, 失败 {}",
        result.moved.len(),
        result.failed.len()
    );
    Ok(result)
}

/// 把搬走的数据目录搬回原位置。
#[tauri::command]
pub async fn restore_app_data_dir(id: String) -> Result<u64, String> {
    info!("开始搬回数据目录: {}", id);
    tokio::task::spawn_blocking(move || app_data::restore_app_data(&id))
        .await
        .map_err(|error| format!("搬回数据目录任务异常: {}", error))?
}

/// 搬回一个缓存目录（把新盘那份复制回原位置、摘掉联接）。
#[tauri::command]
pub async fn restore_cache_dir(id: String) -> Result<u64, String> {
    info!("开始搬回缓存: {}", id);
    tokio::task::spawn_blocking(move || cache_dirs::restore_cache(&id))
        .await
        .map_err(|error| format!("搬回缓存任务异常: {}", error))?
}

/// 搬回一个「搬文件」搬走的文件。
///
/// 和搬缓存 / 搬数据目录分开：那两条线靠联接反推，这条只能靠账本。
#[tauri::command]
pub async fn restore_moved_file(id: String) -> Result<u64, String> {
    tokio::task::spawn_blocking(move || crate::mover::history::restore_one(&id))
        .await
        .map_err(|error| format!("搬回文件任务异常: {}", error))?
}

/// 列出「搬文件」搬走的文件（最近搬的在前面）。
#[tauri::command]
pub async fn list_moved_files() -> Result<Vec<crate::mover::FileMoveRecord>, String> {
    tokio::task::spawn_blocking(crate::mover::history::list_records)
        .await
        .map_err(|error| format!("列出搬家记录任务异常: {}", error))
}

/// 列出所有已经搬走、还能撤回的项（缓存和数据目录合在一起）。
#[tauri::command]
pub async fn list_moved_items() -> Result<Vec<MovedItem>, String> {
    tokio::task::spawn_blocking(revert::list_moved_items)
        .await
        .map_err(|error| format!("读取已搬清单异常: {}", error))
}

/// 一键把搬走的东西全部放回原位置。
#[tauri::command]
pub async fn restore_all_moved() -> Result<RevertResult, String> {
    info!("开始一键撤回全部搬家内容");
    let result = tokio::task::spawn_blocking(revert::restore_everything)
        .await
        .map_err(|error| format!("撤回任务异常: {}", error))??;
    info!(
        "撤回完成: 成功 {}, 失败 {}",
        result.restored.len(),
        result.failed.len()
    );
    Ok(result)
}

/// 把深度清理扫出来的磁盘单元整块搬到另一个盘。
///
/// 【为什么和 move_files 分成两个命令】
/// 搬文件是「复制+删源、原位置什么都不留」，而单元搬家目录要留联接、软件照旧能跑。
/// 两种语义混在一个命令里，前端得靠参数猜行为，出错时也说不清是哪条路的问题。
#[tauri::command]
pub async fn move_disk_units(
    window: Window,
    paths: Vec<String>,
    target_drive: String,
    known_sizes: Option<std::collections::HashMap<String, u64>>,
) -> Result<units::UnitMoveResult, String> {
    info!("开始搬磁盘单元: {} 项 → {}", paths.len(), target_drive);
    if paths.is_empty() {
        return Err("没有选中要搬走的内容".to_string());
    }
    // 清掉上一轮可能残留的停止标记，否则这次一开始就会被判成已取消。
    units::reset_cancelled();
    // 前端带了扫描时的体积就省掉两次全量遍历（见 move_units_with_sizes 的说明）。
    let sizes = known_sizes.unwrap_or_default();
    let result = tokio::task::spawn_blocking(move || {
        units::move_units_with_sizes(&window, paths, target_drive, &sizes)
    })
    .await
    .map_err(|error| format!("搬磁盘单元任务异常: {}", error))??;

    info!(
        "搬磁盘单元完成: 成功 {}, 失败 {}",
        result.moved.len(),
        result.failed.len()
    );
    Ok(result)
}

/// 中途停止搬磁盘单元。
///
/// 生效点在「两项之间」：正在搬的那项会做完，不会留半截数据。
#[tauri::command]
pub async fn cancel_disk_unit_move() -> Result<(), String> {
    units::cancel();
    Ok(())
}

/// 把一个搬走的磁盘单元搬回原位置。
#[tauri::command]
pub async fn restore_moved_unit(id: String) -> Result<u64, String> {
    info!("开始搬回磁盘单元: {}", id);
    tokio::task::spawn_blocking(move || units::restore_one(&id))
        .await
        .map_err(|error| format!("搬回磁盘单元任务异常: {}", error))?
}
