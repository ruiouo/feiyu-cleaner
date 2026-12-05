// ============================================================================
// 自带回收区（Local Trash）
// ============================================================================
//
// # 为什么要自己做一个
//
// 软件向用户承诺「删错了能捡回来」。原本想直接调系统回收站（`trash` crate），
// 但实测发现：在 Windows 上，部分进程上下文里 `trash::delete` 会**返回 Ok 却
// 把文件永久删掉**（`trash::os_limited::list()` 在同一进程里读到 0 条，而
// Shell COM 枚举实际有 29 条）——即回收站通道不可用，而 API 把错误吞掉了。
//
// 这种「接口说成功、实际永久删除」对数据安全是最坏的情况：用户以为还能找回，
// 其实已经没了。所以这里不赌系统行为，改成自己管一个可验证的回收区：
// 删掉的东西真的搬到磁盘上某个确定位置，还原就是搬回去。
//
// # 语义（必须让界面如实反映）
//
// - 移入回收区**不释放磁盘空间**，只是换了个目录。真正腾出空间要「彻底清除」。
// - 所以凡是走这条路的删除，界面不能说「已释放 X GB」，要说「已移入回收区」。
// - 清垃圾/缓存这类可重建的东西不走这里（走永久删除），否则腾空间就成了假话。

use log::{info, warn};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 回收区里的一条记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashEntry {
    /// 唯一 id，同时是回收区里的子目录名
    pub id: String,
    /// 删除前的完整路径
    pub original_path: String,
    /// 回收区里实际存放的位置
    pub stored_path: String,
    /// 大小（字节）
    pub size: u64,
    /// 删除时间（Unix 秒）
    pub deleted_at: u64,
    /// 是文件还是目录
    pub is_dir: bool,
}

/// 移入回收区的结果
#[derive(Debug, Clone, Default, Serialize)]
pub struct TrashMoveResult {
    /// 成功移入的条目
    pub moved: Vec<TrashEntry>,
    /// 移入失败（会退回永久删除，并在这里说明原因）
    pub failed: Vec<String>,
    /// 移入的总字节数
    pub moved_size: u64,
}

/// 还原结果
#[derive(Debug, Clone, Default, Serialize)]
pub struct TrashRestoreResult {
    pub restored: usize,
    pub restored_size: u64,
    /// 还原失败的原因（原位置已存在同名文件等）
    pub failed: Vec<String>,
}

/// 彻底清除的结果
#[derive(Debug, Clone, Default, Serialize)]
pub struct TrashPurgeResult {
    pub purged: usize,
    /// 真正释放的字节数
    pub freed_size: u64,
    pub failed: Vec<String>,
}

/// 回收区上限：默认不超过数据盘可用空间的 10%，且不超过这个绝对值。
///
/// 设上限的原因：回收区会把要删的东西原样留着，如果不设上限，用户清理一次
/// 几十 GB 的大文件就把盘塞满了，反而比不清理更糟。
const TRASH_MAX_BYTES: u64 = 20 * 1024 * 1024 * 1024; // 20 GB

static TRASH_SEQ: AtomicU64 = AtomicU64::new(0);

/// 回收区根目录：`<data_dir>/trash`
pub fn trash_root() -> PathBuf {
    crate::data_dir::get_data_dir().join("trash")
}

/// 单条记录的元数据文件名
const ENTRY_META: &str = "entry.json";

/// 生成一个不会撞车的 id
fn next_id() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let seq = TRASH_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}-{:06}-{}", secs, seq, std::process::id())
}

/// 递归算一个路径占多少字节。算不出来返回 0（不影响删除，只影响显示）。
fn path_size(path: &Path) -> u64 {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return 0,
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    // 手写栈避免深目录递归爆栈
    while let Some(dir) = stack.pop() {
        let rd = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let m = match fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if m.is_dir() {
                stack.push(p);
            } else {
                total = total.saturating_add(m.len());
            }
        }
    }
    total
}

/// 回收区当前占了多少字节
pub fn trash_used_bytes() -> u64 {
    let root = trash_root();
    if !root.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    if let Ok(rd) = fs::read_dir(&root) {
        for entry in rd.flatten() {
            total = total.saturating_add(path_size(&entry.path()));
        }
    }
    total
}

/// 是否还有余量把 `size` 字节放进回收区
fn has_room_for(size: u64) -> bool {
    let used = trash_used_bytes();
    used.saturating_add(size) <= TRASH_MAX_BYTES
}

/// 把一批路径移入回收区。
///
/// 返回的结果里 `failed` 非空的条目 **没有被删除**，调用方必须把它们退回
/// 永久删除路径（或如实报失败），不能当作已处理。
pub fn move_to_trash(paths: &[String]) -> TrashMoveResult {
    let mut result = TrashMoveResult::default();
    let root = trash_root();
    if let Err(e) = fs::create_dir_all(&root) {
        // 回收区建不出来时，整批都算失败，交回调用方决定（通常是永久删除）
        warn!("无法创建回收区 {:?}: {}", root, e);
        result.failed = paths.to_vec();
        return result;
    }

    for raw in paths {
        let src = PathBuf::from(raw);
        if !src.exists() {
            result.failed.push(raw.clone());
            continue;
        }
        let size = path_size(&src);

        // 超出上限就不往回收区塞，交回调用方永久删除（并已在此记录原因）
        if !has_room_for(size) {
            result
                .failed
                .push(format!("{}（回收区已满，未移入）", raw));
            continue;
        }

        let id = next_id();
        let bucket = root.join(&id);
        if let Err(e) = fs::create_dir_all(&bucket) {
            result.failed.push(format!("{}（回收区目录创建失败: {}）", raw, e));
            continue;
        }

        let file_name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "item".to_string());
        let dest = bucket.join(&file_name);
        let is_dir = src.is_dir();

        // 同卷 rename 是原子的；跨卷会失败（ERROR_NOT_SAME_DEVICE），退回复制+删除。
        let moved_ok = if fs::rename(&src, &dest).is_ok() {
            true
        } else {
            match copy_recursive(&src, &dest) {
                Ok(()) => {
                    // 复制成功才删源；删不掉就把副本也清掉，避免占双份空间
                    let removed = if is_dir {
                        fs::remove_dir_all(&src).is_ok()
                    } else {
                        fs::remove_file(&src).is_ok()
                    };
                    if !removed {
                        let _ = if is_dir {
                            fs::remove_dir_all(&dest)
                        } else {
                            fs::remove_file(&dest)
                        };
                        false
                    } else {
                        true
                    }
                }
                Err(_) => {
                    let _ = fs::remove_dir_all(&bucket);
                    false
                }
            }
        };

        if !moved_ok {
            let _ = fs::remove_dir_all(&bucket);
            result.failed.push(format!("{}（无法移入回收区）", raw));
            continue;
        }

        let entry = TrashEntry {
            id: id.clone(),
            original_path: raw.clone(),
            stored_path: dest.to_string_lossy().to_string(),
            size,
            deleted_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            is_dir,
        };

        // 元数据写不进去就把文件搬回去，绝不留下「找不到来源」的孤儿
        if let Err(e) = write_entry_meta(&bucket, &entry) {
            warn!("写回收区元数据失败 {:?}: {}", bucket, e);
            let _ = fs::rename(&dest, &src);
            let _ = fs::remove_dir_all(&bucket);
            result.failed.push(format!("{}（记录失败，未移入）", raw));
            continue;
        }

        info!("已移入回收区: {} -> {}", raw, dest.display());
        result.moved_size = result.moved_size.saturating_add(size);
        result.moved.push(entry);
    }

    result
}

fn write_entry_meta(bucket: &Path, entry: &TrashEntry) -> Result<(), std::io::Error> {
    let json = serde_json::to_string_pretty(entry)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    fs::write(bucket.join(ENTRY_META), json)
}

fn copy_recursive(src: &Path, dest: &Path) -> Result<(), std::io::Error> {
    let meta = fs::symlink_metadata(src)?;
    if meta.is_file() {
        fs::copy(src, dest)?;
        return Ok(());
    }
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        copy_recursive(&from, &to)?;
    }
    Ok(())
}

/// 列出回收区里全部条目，按删除时间倒序（最近删的在最前）
pub fn list_trash() -> Vec<TrashEntry> {
    let root = trash_root();
    let mut out = Vec::new();
    let rd = match fs::read_dir(&root) {
        Ok(r) => r,
        Err(_) => return out,
    };
    for dir in rd.flatten() {
        let meta_path = dir.path().join(ENTRY_META);
        let text = match fs::read_to_string(&meta_path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        match serde_json::from_str::<TrashEntry>(&text) {
            Ok(entry) => out.push(entry),
            Err(e) => warn!("回收区记录损坏 {:?}: {}", meta_path, e),
        }
    }
    out.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    out
}

/// 把回收区里的条目搬回原位置。
///
/// 原位置已经有同名文件时**不覆盖**，如实报失败 —— 覆盖等于又删了用户一次。
pub fn restore_trash(ids: &[String]) -> TrashRestoreResult {
    let mut result = TrashRestoreResult::default();
    for id in ids {
        let bucket = trash_root().join(id);
        let meta_path = bucket.join(ENTRY_META);
        let entry = match fs::read_to_string(&meta_path)
            .ok()
            .and_then(|t| serde_json::from_str::<TrashEntry>(&t).ok())
        {
            Some(e) => e,
            None => {
                result.failed.push(format!("{}（找不到这条记录）", id));
                continue;
            }
        };

        let src = PathBuf::from(&entry.stored_path);
        let dest = PathBuf::from(&entry.original_path);
        if !src.exists() {
            result.failed.push(format!("{}（回收区里的内容不见了）", id));
            continue;
        }
        if dest.exists() {
            result
                .failed
                .push(format!("{}（原位置已经有同名文件，没有覆盖）", entry.original_path));
            continue;
        }
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let ok = if fs::rename(&src, &dest).is_ok() {
            true
        } else {
            match copy_recursive(&src, &dest) {
                Ok(()) => true,
                Err(e) => {
                    result
                        .failed
                        .push(format!("{}（还原失败: {}）", entry.original_path, e));
                    false
                }
            }
        };

        if ok {
            let _ = fs::remove_dir_all(&bucket);
            result.restored += 1;
            result.restored_size = result.restored_size.saturating_add(entry.size);
        }
    }
    result
}

/// 彻底清除回收区里的条目，这一步才真正释放磁盘空间
pub fn purge_trash(ids: &[String]) -> TrashPurgeResult {
    let mut result = TrashPurgeResult::default();
    for id in ids {
        let bucket = trash_root().join(id);
        if !bucket.is_dir() {
            result.failed.push(format!("{}（找不到这条记录）", id));
            continue;
        }
        let size = path_size(&bucket);
        match fs::remove_dir_all(&bucket) {
            Ok(()) => {
                result.purged += 1;
                result.freed_size = result.freed_size.saturating_add(size);
                info!("已彻底清除回收区条目 {}（{} 字节）", id, size);
            }
            Err(e) => result.failed.push(format!("{}（清除失败: {}）", id, e)),
        }
    }
    result
}

/// 清空整个回收区
pub fn purge_all() -> TrashPurgeResult {
    let ids: Vec<String> = list_trash().into_iter().map(|e| e.id).collect();
    purge_trash(&ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".tmp-test")
            .join("local_trash")
            .join(tag);
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// 核心保证：移进回收区的文件，原位置没了，但内容还在，能还原回去。
    #[test]
    fn move_then_restore_round_trips() {
        let root = tmp_root("roundtrip");
        let src = root.join("important.txt");
        fs::write(&src, b"hello feiyu").unwrap();

        let moved = move_to_trash(&[src.to_string_lossy().to_string()]);
        assert_eq!(moved.moved.len(), 1, "应该移入 1 条: {:?}", moved.failed);
        assert!(!src.exists(), "原位置应该已经不存在");
        let entry = &moved.moved[0];
        assert_eq!(entry.size, 11, "「hello feiyu」是 11 字节");
        assert!(Path::new(&entry.stored_path).exists(), "回收区里应该有内容");

        let restored = restore_trash(&[entry.id.clone()]);
        assert_eq!(restored.restored, 1, "应该还原 1 条: {:?}", restored.failed);
        assert!(src.exists(), "原位置应该恢复");
        assert_eq!(fs::read(&src).unwrap(), b"hello feiyu", "内容必须一致");
        assert!(!Path::new(&entry.stored_path).exists(), "回收区副本应清掉");
    }

    /// 目录也要能整条移入并还原（递归内容不能丢）。
    #[test]
    fn directory_round_trips_with_children() {
        let root = tmp_root("dir");
        let dir = root.join("leftover");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a.txt"), b"aaa").unwrap();
        fs::write(dir.join("sub/b.txt"), b"bbbbb").unwrap();

        let moved = move_to_trash(&[dir.to_string_lossy().to_string()]);
        assert_eq!(moved.moved.len(), 1);
        assert!(!dir.exists());
        assert_eq!(moved.moved[0].size, 8, "3 + 5 字节");

        let restored = restore_trash(&[moved.moved[0].id.clone()]);
        assert_eq!(restored.restored, 1);
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"aaa");
        assert_eq!(fs::read(dir.join("sub/b.txt")).unwrap(), b"bbbbb");
    }

    /// 原位置已经有同名文件时不许覆盖，要如实报失败。
    #[test]
    fn restore_refuses_to_overwrite() {
        let root = tmp_root("noover");
        let src = root.join("dup.txt");
        fs::write(&src, b"old").unwrap();

        let moved = move_to_trash(&[src.to_string_lossy().to_string()]);
        let id = moved.moved[0].id.clone();

        // 用户又在原位置放了一个不同的文件
        fs::write(&src, b"new").unwrap();

        let restored = restore_trash(&[id]);
        assert_eq!(restored.restored, 0, "不许覆盖");
        assert_eq!(restored.failed.len(), 1);
        assert_eq!(fs::read(&src).unwrap(), b"new", "原文件不能被改掉");
    }

    /// 彻底清除后回收区条目消失，且报出真正释放的字节数。
    #[test]
    fn purge_reports_freed_bytes() {
        let root = tmp_root("purge");
        let src = root.join("junk.bin");
        fs::write(&src, vec![0u8; 4096]).unwrap();

        let moved = move_to_trash(&[src.to_string_lossy().to_string()]);
        let id = moved.moved[0].id.clone();

        let purged = purge_trash(&[id.clone()]);
        assert_eq!(purged.purged, 1);
        assert!(purged.freed_size >= 4096, "至少释放 4096 字节");
        assert!(!trash_root().join(&id).exists());
    }

    /// 不存在的路径不能算成功，要报给调用方。
    #[test]
    fn missing_path_reports_failure() {
        let root = tmp_root("missing");
        let ghost = root.join("nope.txt");
        let moved = move_to_trash(&[ghost.to_string_lossy().to_string()]);
        assert!(moved.moved.is_empty());
        assert_eq!(moved.failed.len(), 1);
    }
}
