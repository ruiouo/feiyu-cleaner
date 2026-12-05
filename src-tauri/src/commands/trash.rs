// ============================================================================
// 回收区管理命令
// ============================================================================
//
// # 为什么要有这几个命令
//
// 删掉的东西进了自带回收区（见 `cleaner/local_trash.rs`），但用户得有地方
// 看到它、把它捡回来、以及清掉它来真正腾出空间。没有这层接口的话，回收区
// 就是一个只进不出的黑洞 —— 空间一直被占着，用户还不知道占在哪。
//
// # 三个动作的语义差异（界面必须如实区分）
//
// - `list`：只读，看有多少东西在等着处置
// - `restore`：搬回原位。原位已被占用的不覆盖，如实报失败
// - `purge`：真的删掉，这一步才释放磁盘空间

use crate::cleaner::local_trash::{
    self, TrashEntry, TrashPurgeResult, TrashRestoreResult,
};
use log::info;

/// 列出回收区里所有条目（最近的排前面）
#[tauri::command]
pub async fn list_trash_items() -> Result<Vec<TrashEntry>, String> {
    Ok(tokio::task::spawn_blocking(local_trash::list_trash)
        .await
        .map_err(|e| format!("读取回收区失败: {}", e))?)
}

/// 回收区当前占用了多少字节
///
/// 单独给一个命令，因为界面上要显示「回收区里还占着 X GB」——
/// 这个数字和「已清理」是两件事，混在一起用户会以为空间已经回来了。
#[tauri::command]
pub async fn get_trash_usage() -> Result<u64, String> {
    Ok(tokio::task::spawn_blocking(local_trash::trash_used_bytes)
        .await
        .map_err(|e| format!("统计回收区大小失败: {}", e))?)
}

/// 把指定条目搬回原位置
#[tauri::command]
pub async fn restore_trash_items(ids: Vec<String>) -> Result<TrashRestoreResult, String> {
    info!("准备还原 {} 个回收区条目", ids.len());
    let result = tokio::task::spawn_blocking(move || local_trash::restore_trash(&ids))
        .await
        .map_err(|e| format!("还原任务异常: {}", e))?;

    info!(
        "还原完成: 成功 {} 项, 失败 {} 项",
        result.restored,
        result.failed.len()
    );
    Ok(result)
}

/// 彻底清除指定条目 —— 这一步才真正释放磁盘空间
#[tauri::command]
pub async fn purge_trash_items(ids: Vec<String>) -> Result<TrashPurgeResult, String> {
    info!("准备彻底清除 {} 个回收区条目", ids.len());
    let result = tokio::task::spawn_blocking(move || local_trash::purge_trash(&ids))
        .await
        .map_err(|e| format!("清除任务异常: {}", e))?;

    info!(
        "清除完成: {} 项, 释放 {} 字节",
        result.purged, result.freed_size
    );
    Ok(result)
}

/// 清空整个回收区
#[tauri::command]
pub async fn purge_all_trash() -> Result<TrashPurgeResult, String> {
    info!("准备清空整个回收区");
    let result = tokio::task::spawn_blocking(local_trash::purge_all)
        .await
        .map_err(|e| format!("清空任务异常: {}", e))?;

    info!(
        "清空完成: {} 项, 释放 {} 字节",
        result.purged, result.freed_size
    );
    Ok(result)
}
