// ============================================================================
// 扫描器模块 - 负责扫描Windows系统中的垃圾文件
// ============================================================================

pub(crate) mod app_icon;
pub(crate) mod app_index;
pub(crate) mod big_files;
pub(crate) mod big_files_engine;
mod categories;
pub(crate) mod deep_junk;
pub mod disk_units;
mod file_info;
mod leftovers;
mod recycle_bin;
mod scan_engine;
mod social_scanner;

pub use categories::*;
pub use file_info::*;
pub use leftovers::*;
pub use scan_engine::*;
pub use social_scanner::*;
