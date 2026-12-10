// ============================================================================
// 撤回：把搬走的东西放回原位置
//
// 【为什么单独一个文件】
// 「搬数据目录」和「搬缓存」用的是同一套搬法（整目录搬到新盘 + 原位置留联接），
// 那么撤回也必须是同一套：先确认原位置是个联接 → 把新盘那份完整复制回原位置的
// 临时名 → 双比对 → 摘掉联接 → 改名成正名 → 才删新盘副本。
// 两个功能各写一遍，早晚会出现「缓存搬得回、数据目录搬不回」这种不一致。
//
// 【顺序为什么一步都不能换】
// 先删联接再复制回来是安全的（联接只是个指路牌，删它不动数据）；
// 但如果先删新盘那份再复制，就是直接删用户数据。所以「删新盘」只能是最后一步。
// ============================================================================

use super::cache_dirs::measure_dir;
use super::transfer::{explain_io_error, format_size};
use super::junction::{create_junction, is_junction, remove_junction, verify_junction_readable};
use std::fs;
use std::path::{Path, PathBuf};

/// 搬家中间产物的后缀。用后缀而不是前缀，文件管理器里排序不会跳走。
pub(crate) const BACKUP_SUFFIX: &str = ".feiyu-bak";

/// 原目录改名成这个名字，作为回滚退路。
pub(crate) fn backup_path(source: &Path) -> PathBuf {
    let mut name = source
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "data".to_string());
    name.push_str(BACKUP_SUFFIX);
    source.with_file_name(name)
}

/// 递归复制目录，遇到联接就原样重建一个联接而不是跳过去。
///
/// 【为什么不能像搬缓存那样直接跳过联接】
/// 真实的软件数据目录里经常挂着联接 —— 比如 QQ 把收到的文件放到另一个盘又用联接
/// 挂回来。跳过它，搬完之后那部分数据就再也连不上了。重建联接则保持原来的指向。
pub(crate) fn copy_dir_preserving_links(source: &Path, destination: &Path) -> std::io::Result<()> {
    copy_dir_with_progress(source, destination, &mut |_| {})
}

/// 带进度回调的版本。每复制完一个文件回调一次已复制的字节数。
///
/// 【为什么把回调做成参数而不是全局变量】
/// 搬家可能同时在跑「搬缓存」和「搬数据目录」两条线，全局计数会互相污染。
/// 回调由命令层传入，各自闭包各自计数，天然隔离。
pub(crate) fn copy_dir_with_progress(
    source: &Path,
    destination: &Path,
    on_bytes: &mut dyn FnMut(u64),
) -> std::io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let entry_path = entry.path();
        let meta = fs::symlink_metadata(&entry_path)?;
        let target = destination.join(entry.file_name());
        if meta.file_type().is_symlink() {
            let link_to = fs::read_link(&entry_path)?;
            let _ = create_junction(&target, &link_to);
            continue;
        }
        if meta.is_dir() {
            copy_dir_with_progress(&entry_path, &target, on_bytes)?;
        } else if meta.is_file() {
            fs::copy(&entry_path, &target)?;
            on_bytes(meta.len());
        }
    }
    Ok(())
}

/// 把搬走的目录放回原位置。source 现在必须是个联接。
///
/// 返回恢复正常的数据体积。
/// 把一个真实目录搬到目的地并留联接。拆出来是为了能用测试目录完整跑一遍六步，
/// 而不是只测其中几个纯函数。
/// 不带进度的搬家。
///
/// 只给测试用：正式路径都走带回调的那个版本（界面要显示进度）。
/// 测试里关心的是「六步做完没做对」，不需要进度，所以留这个薄壳。
#[cfg(test)]
pub(crate) fn move_dir_with_junction(source: &Path, destination: &Path) -> Result<u64, String> {
    move_dir_with_junction_tracked(source, destination, &mut |_| {})
}

/// 带进度回调的搬法。回调收到的是「已经复制过去的字节数」。
pub(crate) fn move_dir_with_junction_tracked(
    source: &Path,
    destination: &Path,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<u64, String> {
    // 第 1 步：状态检查。
    if is_junction(source) {
        return Err("这个目录已经搬走了，不需要再搬".to_string());
    }
    if destination.exists() {
        return Err(format!("{} 上已经有一份同名数据，先把它挪开再试", destination.display()));
    }

    // 第 2 步：复制。目录里的联接会被原样重建，不会漏掉挂在别处的那部分数据。
    copy_dir_with_progress(source, destination, on_bytes)
        .map_err(|error| format!("复制失败: {}", explain_io_error(&error)))?;

    // 第 3 步：双比对。数量或体积对不上就删掉副本，原目录分毫未动。
    let (source_size, source_count) = measure_dir(source);
    let (destination_size, destination_count) = measure_dir(destination);
    if source_size != destination_size || source_count != destination_count {
        let _ = fs::remove_dir_all(destination);
        return Err("复制不完整，原来的数据一点没动".to_string());
    }

    // 第 4 步：原目录改名留退路。
    let backup = backup_path(source);
    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }
    fs::rename(source, &backup).map_err(|error| {
        let _ = fs::remove_dir_all(destination);
        format!("无法给原目录改名（可能有程序正开着它）: {}", explain_io_error(&error))
    })?;

    // 第 5 步：建联接。
    if let Err(error) = create_junction(source, destination) {
        let _ = fs::rename(&backup, source);
        let _ = fs::remove_dir_all(destination);
        return Err(format!("建立联接失败，已还原: {}", error));
    }

    // 第 6 步：验证。读不到内容就整体回滚。
    if !verify_junction_readable(source) {
        let _ = remove_junction(source);
        let _ = fs::rename(&backup, source);
        let _ = fs::remove_dir_all(destination);
        return Err("联接建好了但读不到内容，已还原".to_string());
    }

    let _ = fs::remove_dir_all(&backup);
    Ok(source_size)
}

pub(crate) fn restore_dir_with_link(source: &Path) -> Result<u64, String> {
    if !is_junction(source) {
        return Err("这个目录现在就在原位置，不需要搬回".to_string());
    }
    let new_location = fs::read_link(source)
        .map_err(|error| format!("读不到联接指向哪里: {}", error))?;
    if !new_location.is_dir() {
        return Err(format!(
            "找不到搬过去的那个目录了（{}），先别删它，重新扫描一次看看",
            new_location.display()
        ));
    }

    // 数据先落回原位置的临时名，确认完整后再改成正名。
    let staging = backup_path(source);
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }

    // 原盘（一般是 C 盘）可能装不下搬出去的那份。先问一句，别复制到一半才失败。
    let (needed, _) = measure_dir(&new_location);
    let drive = source
        .components()
        .next()
        .map(|value| value.as_os_str().to_string_lossy().to_string())
        .unwrap_or_default();
    if let Ok(free) = super::transfer::query_free_space(&drive) {
        if free < needed {
            return Err(format!(
                "{} 盘装不下：搬回来需要 {}，现在只剩 {}",
                drive,
                format_size(needed),
                format_size(free)
            ));
        }
    }

    if let Err(error) = copy_dir_preserving_links(&new_location, &staging) {
        // 复制失败留下的半截目录必须清掉：它占着空间，而且下次复制前也得先删。
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("复制回来失败: {}", error));
    }

    let (origin_size, origin_count) = measure_dir(&new_location);
    let (back_size, back_count) = measure_dir(&staging);
    if origin_size != back_size || origin_count != back_count {
        let _ = fs::remove_dir_all(&staging);
        return Err("复制回来不完整，原位置保持不变".to_string());
    }

    // 只摘联接，不动新盘数据。
    remove_junction(source)?;

    // 这一步会失败：原位置可能被杀毒软件、索引服务或者用户自己刚打开的窗口占着。
    // 联接已经摘了，此时原位置是空的、数据在 staging 里 —— 用户看到的会是「东西没了」。
    // 所以失败时必须把联接重新建回去，让系统退回到「还没搬回」的状态：软件照旧能从
    // 新盘读到数据，staging 里那份完整副本也还在，怎么都不会丢。
    if let Err(error) = fs::rename(&staging, source) {
        let _ = create_junction(source, &new_location);
        let _ = fs::remove_dir_all(&staging);
        return Err(format!(
            "放回原位置失败（可能被其它程序占着），已经恢复成搬走前的样子: {}",
            error
        ));
    }

    // 复制回来了，新盘那份可以删了。
    let _ = fs::remove_dir_all(&new_location);

    Ok(origin_size)
}

/// 批量搬运过程中的进度快照。
///
/// 【为什么是「第几项 + 这一项复制了多少」，而不是一个总百分比】
/// 一次搬十项，每项几百兆到十几 G，总百分比会被最大那项拖着不动 —— 用户看到
/// 3% 卡十分钟，就会以为死了。分开报「现在是第 3/10 项、这项复制了 1.2/8.4 GB」，
/// 每一项都在动，才有意义。
#[derive(Debug, Clone, serde::Serialize)]
pub struct BatchProgress {
    /// `cache` 或 `appdata`，界面据此决定显示在哪一段。
    pub phase: String,
    /// 第几项，从 1 开始。
    pub index: usize,
    pub total: usize,
    pub label: String,
    /// 这一项已经复制过去的字节数。
    pub copied: u64,
    /// 这一项总共要复制多少字节。
    pub total_size: u64,
}

/// 一条「已经搬走、可以撤回」的记录。
///
/// 缓存和数据目录分开收在各自模块里，但用户心里的问题是同一个：「我搬走的东西
/// 在哪儿，能不能全放回去」。所以这里把两边的已搬项合成一张表给界面。
#[derive(Debug, Clone, serde::Serialize)]
pub struct MovedItem {
    /// 撤回时回传给后端的 id。
    pub id: String,
    /// `cache` 或 `appdata`，决定走哪条撤回路径。
    pub kind: String,
    pub label: String,
    pub path: String,
    /// 联接指向的新位置。
    pub target: String,
    pub size: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RevertFailure {
    pub id: String,
    pub label: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RevertResult {
    pub restored: Vec<String>,
    pub failed: Vec<RevertFailure>,
    pub restored_size: u64,
    pub elapsed_ms: u64,
}

/// 列出所有已经搬走、原位置现在是联接的项。
pub fn list_moved_items() -> Vec<MovedItem> {
    let mut items = Vec::new();
    for target in super::cache_dirs::list_cache_targets() {
        if !target.already_moved {
            continue;
        }
        items.push(MovedItem {
            id: target.id,
            kind: "cache".to_string(),
            label: target.label,
            path: target.path,
            target: target.link_target,
            size: target.size,
        });
    }
    for target in super::app_data::list_app_data_targets() {
        if !target.already_moved {
            continue;
        }
        items.push(MovedItem {
            id: target.id,
            kind: "appdata".to_string(),
            label: target.label,
            path: target.path,
            target: target.link_target,
            size: target.size,
        });
    }
    // 搬文件那条线原位置不留联接，只能从账本里读。放进同一个清单，
    // 用户才能在一个地方看到「我一共搬走了多少、还有多少能撤回来」。
    for record in super::history::list_records() {
        items.push(MovedItem {
            id: record.id,
            kind: "file".to_string(),
            label: record
                .source
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&record.source)
                .to_string(),
            path: record.source,
            target: record.target,
            size: record.size,
        });
    }
    // 按磁盘单元整块搬走的那批（目录留联接、单文件靠账本）。
    // 和上面三条走同一个清单：用户心里只有「我搬走了什么」，不该关心它属于哪个功能。
    for record in super::units::list_records() {
        items.push(MovedItem {
            id: record.id,
            kind: "unit".to_string(),
            label: record
                .source
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&record.source)
                .to_string(),
            path: record.source,
            target: record.target,
            size: record.size,
        });
    }
    items.sort_by(|left, right| right.size.cmp(&left.size));
    items
}

/// 一键撤回：把所有搬走的项放回原位置。
///
/// 【为什么一条失败不影响其它条】
/// 撤回是逐项独立的过程（每一项自己复制、自己校验、自己摘联接）。某一项因为
/// 文件被占用而失败时，其它项照样能回去 —— 一次全失败反而让用户以为出了大事。
pub fn restore_everything() -> Result<RevertResult, String> {
    let started = std::time::Instant::now();
    let mut result = RevertResult::default();

    for item in list_moved_items() {
        let outcome = match item.kind.as_str() {
            "cache" => super::cache_dirs::restore_cache(&item.id),
            "appdata" => super::app_data::restore_app_data(&item.id),
            "unit" => super::units::restore_one(&item.id),
            _ => super::history::restore_one(&item.id),
        };
        match outcome {
            Ok(size) => {
                result.restored.push(item.id);
                result.restored_size = result.restored_size.saturating_add(size);
            }
            Err(reason) => result.failed.push(RevertFailure {
                id: item.id,
                label: item.label,
                reason,
            }),
        }
    }

    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 复制到工作目录下的临时子目录。不用 std::env::temp_dir()：这台机器的
    /// 用户临时目录恰好不可写，写进去会被拦成 PermissionDenied。
    fn test_workspace(tag: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("revert-test-tmp")
            .join(tag);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("建测试目录");
        root
    }

    /// 进度回调必须把每个文件的字节数都报出来，且总和等于真实总量。
    /// 界面上那个「已复制 1.2 / 8.4 GB」就是靠这个数字，报少了会永远到不了 100%。
    #[test]
    fn copy_reports_every_byte() {
        let root = test_workspace("progress");
        let source = root.join("src");
        fs::create_dir_all(source.join("Image")).expect("建源目录");
        fs::write(source.join("a.jpg"), vec![1u8; 1024]).expect("写 a.jpg");
        fs::write(source.join("Image").join("b.png"), vec![2u8; 2048]).expect("写 b.png");

        let destination = root.join("dst");
        let mut reported: Vec<u64> = Vec::new();
        copy_dir_with_progress(&source, &destination, &mut |bytes| reported.push(bytes))
            .expect("复制成功");

        let (size, count) = super::measure_dir(&destination);
        assert_eq!(size, 3072, "复制后的总字节数");
        assert_eq!(count, 2, "复制后的文件数");
        assert_eq!(reported.len(), 2, "应该为每个文件各回调一次");
        assert_eq!(
            reported.iter().sum::<u64>(),
            3072,
            "回调累加的字节数必须等于真实总量"
        );
    }
}
