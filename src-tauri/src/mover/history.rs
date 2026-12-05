// ============================================================================
// 搬文件留账本：记下每个文件从哪搬到了哪
//
// 【为什么必须留账本】
// 「搬缓存」和「搬数据目录」都是把整个目录搬到新盘、原位置留一个联接 —— 所以
// 「哪些东西搬走了、原来在哪」这件事可以直接从联接上读出来，程序不用记事。
//
// 「搬文件」不一样：它是单个文件的「复制 → 校验 → 删源」，原位置什么都不留。
// 搬完之后，除了用户自己记得，没有第二个地方知道那个文件本来住在哪个目录。
// 要支持「搬回原处」，就只能搬的时候记一笔。
//
// 【为什么记在数据目录而不是目标盘】
// 用户可能把文件搬到移动硬盘，拔盘之后再插到别的电脑上。账本跟着软件走，才能
// 在列表里看到「上次搬走的东西」。目标盘那份在不在，账本里查得到。
//
// 【为什么记账失败不算搬家失败】
// 文件已经完整复制过去、源也删了，这时候因为写不了账本而报失败，用户会以为没搬成
// 又去重搬一次，反而危险。所以记账是尽力而为，失败了只写日志。
// ============================================================================

use std::fs;
use std::path::{Path, PathBuf};

/// 账本文件名。放在数据目录根部，和 config.json 同级。
const HISTORY_FILE: &str = "move-history.json";

/// 最多记多少条。搬几万个小文件时账本会膨胀到几 MB，读一次要几十毫秒；
/// 留最近五千条足够覆盖「最近搬走的东西」，更早的记录用户也不会回头找。
const HISTORY_LIMIT: usize = 5000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FileMoveRecord {
    /// 撤回时回传给后端的 id。
    pub id: String,
    /// 文件原来的位置。
    pub source: String,
    /// 现在躺在哪。
    pub target: String,
    pub size: u64,
    /// 搬走的时间戳（毫秒）。列表按它倒序，最近搬的在最上面。
    pub moved_at_ms: u64,
}

#[cfg(test)]
static TEST_PATH: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// 账本路径是进程级唯一的，测试并行跑会互相把对方的重定向覆盖掉 ——
/// 三个用例抢同一个 static，谁后写谁生效，前面那个就去读别人的目录了。
/// 用一个独占锁把「设路径 + 跑完整个用例」圈起来，就不会串。
#[cfg(test)]
static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn history_path() -> PathBuf {
    // 测试里把账本指到项目内的临时目录：否则跑一次测试就会往用户真实的
    // 数据目录里写一堆假记录，还会把用户自己的搬家历史覆盖掉。
    #[cfg(test)]
    if let Some(path) = TEST_PATH.lock().unwrap().as_ref() {
        return path.clone();
    }
    crate::data_dir::get_data_dir().join(HISTORY_FILE)
}

/// 跑一个用例，期间账本指向 `workspace`，并独占那把锁。
#[cfg(test)]
fn with_history<T>(workspace: &Path, body: impl FnOnce() -> T) -> T {
    let guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    *TEST_PATH.lock().unwrap() = Some(workspace.join(HISTORY_FILE));
    let outcome = body();
    *TEST_PATH.lock().unwrap() = None;
    drop(guard);
    outcome
}

fn load_records() -> Vec<FileMoveRecord> {
    let path = history_path();
    let Ok(json) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    // 账本坏了就当没有：它只是「方便搬回来」，不是用户数据本身。
    // 为此让整个搬家页面打不开，代价远大于收益。
    serde_json::from_str(&json).unwrap_or_default()
}

fn save_records(records: &[FileMoveRecord]) -> Result<(), String> {
    let path = history_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建目录失败: {}", error))?;
    }
    let json = serde_json::to_string_pretty(records)
        .map_err(|error| format!("序列化搬家记录失败: {}", error))?;
    fs::write(&path, json).map_err(|error| format!("写入搬家记录失败: {}", error))
}

/// 记一笔。从搬文件那条线成功之后调用。
///
/// 返回 `()` 而不是 `Result`：调用方此时文件已经搬完，没有「失败」这个选项。
pub fn record_move(source: &Path, target: &Path, size: u64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0);
    let mut records = load_records();
    records.push(FileMoveRecord {
        // id 用「时间戳 + 序号」拼：同一毫秒搬两个文件也不会撞。
        id: format!("file-{}-{}", now, records.len()),
        source: source.to_string_lossy().to_string(),
        target: target.to_string_lossy().to_string(),
        size,
        moved_at_ms: now,
    });
    if records.len() > HISTORY_LIMIT {
        let cut = records.len() - HISTORY_LIMIT;
        records.drain(0..cut);
    }
    if let Err(error) = save_records(&records) {
        // 记账失败不影响这次搬家，但要在日志里留下痕迹，方便回头排查「为什么列表里没有这一项」。
        log::warn!("写入搬家记录失败: {}", error);
    }
}

/// 列出还能撤回来的记录，最近搬的在前面。
///
/// 顺手把「新位置那份已经没了」的记录清掉 —— 用户可能自己去新盘删了、或者把移动硬盘
/// 拔了。留着它只会让界面出现一条点不动的死项。
pub fn list_records() -> Vec<FileMoveRecord> {
    let records = load_records();
    let before = records.len();
    let mut alive: Vec<FileMoveRecord> = records
        .into_iter()
        .filter(|record| Path::new(&record.target).is_file())
        .collect();
    // 只在真的删掉了死项时才回写，避免每次打开页面都重写一次账本。
    if alive.len() != before {
        let _ = save_records(&alive);
    }
    alive.sort_by(|left, right| right.moved_at_ms.cmp(&left.moved_at_ms));
    alive
}

/// 把一个文件搬回原处。
///
/// 【和搬出去的顺序对称】先复制回来、比字节数、再删新位置那份。
/// 反过来（先删新位置）一旦复制出错，用户就同时失去了两边。
pub fn restore_one(id: &str) -> Result<u64, String> {
    let mut records = load_records();
    let Some(position) = records.iter().position(|record| record.id == id) else {
        return Err("找不到这条搬家记录，可能已经搬回来了".to_string());
    };
    let record = records[position].clone();
    let target = PathBuf::from(&record.target);
    let source = PathBuf::from(&record.source);

    if !target.is_file() {
        return Err(format!(
            "新位置那份已经不见了，没有东西可以搬回来: {}",
            record.target
        ));
    }
    // 原位置已经有同名文件：可能是用户后来又在同一个目录存了一份。
    // 这时候覆盖就是把用户的新文件删掉，绝不能做。
    if source.exists() {
        return Err(format!("原位置已经有同名文件，没有覆盖: {}", record.source));
    }
    if let Some(parent) = source.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("无法建立原目录: {}", error))?;
    }

    let size = fs::metadata(&target).map(|meta| meta.len()).unwrap_or(0);
    fs::copy(&target, &source).map_err(|error| format!("复制回原处失败: {}", error))?;
    let copied = fs::metadata(&source).map(|meta| meta.len()).unwrap_or(0);
    if copied != size {
        let _ = fs::remove_file(&source);
        return Err(format!(
            "复制不完整（{} / {} 字节），新位置那份还在",
            copied, size
        ));
    }
    if let Err(error) = fs::remove_file(&target) {
        // 已经复制回原处了，但新位置那份删不掉。如实说，别假装成功 ——
        // 用户自己决定删哪份，总好过我们悄悄留两份。
        return Err(format!("已放回原处，但新位置那份删不掉: {}", error));
    }

    records.remove(position);
    if let Err(error) = save_records(&records) {
        log::warn!("更新搬家记录失败: {}", error);
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_workspace(tag: &str) -> PathBuf {
        // 不用 std::env::temp_dir()：这台机器的用户临时目录不可写，会被拦成 PermissionDenied。
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("history-test-tmp")
            .join(tag);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn restore_puts_the_file_back_and_clears_the_record() {
        // 真文件真往返：搬走 → 记录 → 搬回 → 原位置有内容、新位置没了、记录消失。
        let workspace = test_workspace("roundtrip");
        with_history(&workspace, || {
            let source = workspace.join("Pictures/photo.jpg");
            let target = workspace.join("other-drive/photo.jpg");
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(&source, vec![3u8; 1024]).unwrap();

            // 模拟搬文件：复制 + 删源 + 记账（和 transfer.rs 里的顺序一致）。
            fs::copy(&source, &target).unwrap();
            fs::remove_file(&source).unwrap();

            save_records(&[FileMoveRecord {
                id: "file-test-0".to_string(),
                source: source.to_string_lossy().to_string(),
                target: target.to_string_lossy().to_string(),
                size: 1024,
                moved_at_ms: 1,
            }])
            .unwrap();

            let restored = restore_one("file-test-0").unwrap();
            assert_eq!(restored, 1024);
            assert!(source.is_file(), "应该回到原位置");
            assert_eq!(fs::read(&source).unwrap().len(), 1024);
            assert!(!target.exists(), "新位置那份应该删掉");
            assert!(load_records().is_empty(), "记录应该被清掉");
        });
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn restore_refuses_to_overwrite_a_new_file() {
        // 用户后来又在原位置存了一份同名文件：覆盖它就是删用户的文件。
        let workspace = test_workspace("conflict");
        with_history(&workspace, || {
            let source = workspace.join("photo.jpg");
            let target = workspace.join("moved/photo.jpg");
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(&source, vec![1u8; 16]).unwrap();
            fs::write(&target, vec![2u8; 32]).unwrap();
            save_records(&[FileMoveRecord {
                id: "file-conflict-0".to_string(),
                source: source.to_string_lossy().to_string(),
                target: target.to_string_lossy().to_string(),
                size: 32,
                moved_at_ms: 2,
            }])
            .unwrap();

            let error = restore_one("file-conflict-0").unwrap_err();
            assert!(error.contains("已经有同名文件"), "{}", error);
            assert_eq!(fs::read(&source).unwrap().len(), 16, "原位置那份不能被动");
        });
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn stale_records_whose_target_is_gone_are_dropped() {
        // 用户自己去新盘把文件删了：这条记录点不动，不该留在列表里。
        let workspace = test_workspace("stale");
        with_history(&workspace, || {
            let target = workspace.join("gone/photo.jpg");
            save_records(&[FileMoveRecord {
                id: "file-stale-0".to_string(),
                source: workspace.join("photo.jpg").to_string_lossy().to_string(),
                target: target.to_string_lossy().to_string(),
                size: 8,
                moved_at_ms: 3,
            }])
            .unwrap();

            assert!(list_records().is_empty(), "目标不在了就不该列出来");
        });
        let _ = fs::remove_dir_all(&workspace);
    }
}
