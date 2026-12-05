// ============================================================================
// 命令模块 - 按功能域拆分
//
// 每个子模块对应一组相关的 Tauri 命令，避免单文件过大。
// 所有命令和公共类型通过 mod.rs 统一重新导出，
// lib.rs 只需 `use commands::*` 即可注册全部命令。
// ============================================================================

mod app;
mod data;
mod delete;
mod disk;
mod disk_health;
pub(crate) mod leftovers;
mod logger_cmd;
mod mover;
pub(crate) mod programs;
mod scan;
mod social;
mod system;
pub(crate) mod tools;
mod trash;

// 公共类型（供前端和其他模块使用）
pub use app::*;
pub use data::*;
pub use delete::*;
pub use disk::*;
pub use disk_health::*;
pub use leftovers::*;
pub use logger_cmd::*;
pub use mover::*;
pub use programs::*;
pub use scan::*;
pub use social::*;
pub use system::*;
pub use trash::*;
pub use tools::*;
