// ============================================================================
// 文件搬家模块
//
// 【为什么单独开一个模块】
// 「搬家」要碰用户最真实的数据，任何一步做错都不是丢缓存而是丢文件。所以它不能
// 混进 cleaner（那个模块的语义是「删掉」）里：删除错了顶多找回收站，搬家错了源文件
// 可能已经没了。这里把「扫描可搬项」「搬文件」「搬缓存目录」三件事自己收着，
// 每一步都写成「前有条件、后有验证」的形式，宁可慢也不许出现「复制没成但源没了」。
//
// 【两类搬家的区别，决定了实现必须分成两条路】
//  · 个人文件（文档/照片/视频）：搬完用户不会再从原路径打开它，所以复制校验完成后
//    删源即可，不需要在原位置留任何东西。
//  · 程序缓存 / 浏览器缓存：软件里写死了原路径。直接搬走它就会以为缓存丢了 ——
//    轻则重新下载，重则打不开配置。所以原位置必须留一个目录联接（junction）指向新
//    位置，让程序照旧从原路径读写，实际数据落在新盘。
// ============================================================================

pub(crate) mod app_data;
pub(crate) mod cache_dirs;
pub(crate) mod history;
pub(crate) mod junction;
pub(crate) mod plan;
pub(crate) mod protect;
pub(crate) mod revert;
pub(crate) mod scan;
pub(crate) mod transfer;
// 按磁盘单元整块搬家：深度清理扫出来的单元原样搬走、原样搬回。
// 和上面几条链路并列，因为它自己一套账本、一套目标路径、目录/文件双路分派。
pub mod units;

// 这几个类型是命令层的入参/出参，同时又是各自子模块的公共面孔，
// 统一在这里 re-export，命令层就不用记住它们分别住在哪个文件。
#[allow(unused_imports)]
pub use app_data::{AppDataFailure, AppDataMoveResult, AppDataTarget};
#[allow(unused_imports)]
pub use cache_dirs::{CacheMoveFailure, CacheMoveResult, CacheTarget};
pub use plan::MoveRequest;
#[allow(unused_imports)]
pub use plan::{MoveFailure, MoveResult};
#[allow(unused_imports)]
pub use protect::ProtectedRoot;
#[allow(unused_imports)]
pub use history::FileMoveRecord;
pub use revert::{MovedItem, RevertResult};
#[allow(unused_imports)]
pub use scan::{MovableFile, MovableKind, MovableKindSummary, MovableScanResult};
pub use transfer::{cancel as cancel_move, move_files, reset_cancelled as reset_move_cancelled};
