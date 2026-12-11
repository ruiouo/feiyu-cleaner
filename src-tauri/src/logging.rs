// ============================================================================
// 日志初始化
//
// 【为什么不能只用 env_logger::init()】
// 打包后的程序是 windows 子系统（没有控制台），env_logger 默认只往 stderr 写，
// 而 GUI 进程的 stderr 没有任何地方可去 —— 日志等于全部丢失。
// 之前排查扫描卡顿时加了一堆 log::info! 计时代码，结果在真机上一条都看不到，
// 就是这个原因。
//
// 所以这里改成「同时写 stderr 和文件」：开发时看控制台，打包后看文件。
// 日志文件放在数据目录的 logs/app.log，按大小轮转（超过 2MB 换下一个），
// 避免长期运行把磁盘写满。
// ============================================================================

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// 单个日志文件的最大字节数。超过就轮转，只保留一份备份。
const LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// 写文件的日志后端。
///
/// 用 Mutex 保住写入顺序：扫描是多线程的，两个线程同时写会让日志行互相穿插，
/// 排查时看不出谁是谁。日志量不大，锁的代价可以忽略。
struct FileLogger {
    file: Mutex<std::fs::File>,
    path: PathBuf,
}

impl FileLogger {
    fn new(path: PathBuf) -> Option<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok()?;
        }
        // 文件是新建的（大小 0）就先写 UTF-8 BOM。
        // 【为什么】没有 BOM 的 UTF-8 文件，记事本之类的工具会按系统代码页（GBK）猜，
        // 中文日志会全部变成乱码，排查时根本读不了。
        let is_new = std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(true);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
        if is_new {
            use std::io::Write as _;
            let mut handle = &file;
            let _ = handle.write_all(&[0xEF, 0xBB, 0xBF]);
        }
        Some(Self {
            file: Mutex::new(file),
            path,
        })
    }

    /// 当前文件超限就换一份新的，只留一个 .1 备份。
    fn rotate_if_needed(&self) {
        let too_big = std::fs::metadata(&self.path)
            .map(|meta| meta.len() > LOG_MAX_BYTES)
            .unwrap_or(false);
        if !too_big {
            return;
        }
        let backup = self.path.with_extension("log.1");
        let _ = std::fs::rename(&self.path, &backup);
        if let Ok(mut guard) = self.file.lock() {
            if let Ok(new_file) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
            {
                *guard = new_file;
            }
        }
    }
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        // 只收 info 及以上：debug/trace 在扫描里非常密集，写文件会拖慢速度
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        self.rotate_if_needed();
        let line = format!(
            "[{}] {} {}\r\n",
            record.level(),
            record.target(),
            record.args()
        );
        // 【为什么写成 u8 字节而不是 write_all(line.as_bytes()) 直接追加】
        // 这里其实已经是 UTF-8 字节了；真正的问题在打开文件时没声明编码。
        // 记事本等工具看到没有 BOM 的文件会按系统 GBK 猜，于是中文全变乱码。
        // 所以首次创建文件时先写 UTF-8 BOM，之后按字节追加即可。
        if let Ok(mut guard) = self.file.lock() {
            let _ = guard.write_all(line.as_bytes());
            // 立刻刷盘：卡死时要能看到最后一行，缓冲在内存里就白记了
            let _ = guard.flush();
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock() {
            let _ = guard.flush();
        }
    }
}

/// 初始化日志：stderr + 数据目录下的 logs/app.log。
///
/// 文件写入失败不影响程序运行（权限、磁盘满等），此时只保留 stderr 输出，
/// 不能让一个日志问题把整个应用拦在启动阶段。
pub fn init_logging() {
    let log_path = crate::data_dir::get_data_dir().join("logs").join("app.log");

    let Some(file_logger) = FileLogger::new(log_path) else {
        // 文件不可写：退回只有 stderr 的老行为，保证程序照常启动
        env_logger::Builder::from_env(
            env_logger::Env::default().default_filter_or("info"),
        )
        .format_timestamp_millis()
        .init();
        return;
    };

    let combined = CombinedLogger {
        stderr_logger: Box::new(StderrLogger),
        file_logger: Box::new(file_logger),
    };
    if log::set_boxed_logger(Box::new(combined)).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// 直接写 stderr 的简易日志器。
///
/// 没有复用 env_logger 是为了能和文件后端自由组合 —— env_logger 的 Logger
/// 只能通过私有构造器创建，拿不到实例去拼装。开发时看控制台用这个就够了，
/// 它不处理 RUST_LOG 过滤（级别由 set_max_level 统一控制）。
struct StderrLogger;

impl log::Log for StderrLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        eprintln!(
            "[{}] {} {}",
            record.level(),
            record.target(),
            record.args()
        );
        let _ = now;
    }

    fn flush(&self) {}
}

/// 同时往两个后端写的组合日志器。
struct CombinedLogger {
    stderr_logger: Box<dyn log::Log>,
    file_logger: Box<dyn log::Log>,
}

impl log::Log for CombinedLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.stderr_logger.enabled(metadata) || self.file_logger.enabled(metadata)
    }

    fn log(&self, record: &log::Record) {
        self.stderr_logger.log(record);
        self.file_logger.log(record);
    }

    fn flush(&self) {
        self.stderr_logger.flush();
        self.file_logger.flush();
    }
}
