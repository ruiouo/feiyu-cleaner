// ============================================================================
// 类型定义 - 与Rust后端数据结构对应
// ============================================================================

/** 垃圾文件分类 */
export type JunkCategory =
  | 'WindowsTemp'
  | 'SystemCache'
  | 'BrowserCache'
  | 'RecycleBin'
  | 'WindowsUpdate'
  | 'DeliveryOptimization'
  | 'WindowsDefenderCache'
  | 'ThumbnailCache'
  | 'LogFiles'
  | 'MemoryDump'
  | 'OldWindowsInstallation'
  | 'AppCache'
  | 'FontCache'
  | 'WindowsErrorReports'
  | 'InstallerTemp'
  | 'ClipboardCache'
  | 'ShaderCache';

/** 单个文件信息 */
export interface FileInfo {
  /** 文件完整路径 */
  path: string;
  /** 文件名 */
  name: string;
  /** 文件大小（字节） */
  size: number;
  /** 文件被删除前的原始路径（仅回收站条目有值） */
  original_path?: string | null;
  /** 最后修改时间（Unix时间戳） */
  modified_time: number;
  /** 是否为目录 */
  is_dir: boolean;
  /** 所属分类 */
  category: JunkCategory;
}

/** 分类扫描结果 */
export interface CategoryScanResult {
  /** 分类 */
  category: JunkCategory;
  /** 分类显示名称 */
  display_name: string;
  /** 分类描述 */
  description: string;
  /** 风险等级 */
  risk_level: number;
  /** 是否由系统托管：为 true 时不提供直接删除，只引导用户使用系统磁盘清理 */
  system_managed: boolean;
  /** 该分类下的所有文件 */
  files: FileInfo[];
  /** 总大小（字节） */
  total_size: number;
  /** 文件数量 */
  file_count: number;
  /** 深度扫描是否还有未加载的文件 */
  has_more?: boolean;
}

/** 完整扫描结果 */
export interface ScanResult {
  /** 各分类的扫描结果 */
  categories: CategoryScanResult[];
  /** 总大小（字节） */
  total_size: number;
  /** 总文件数量 */
  total_file_count: number;
  /** 扫描耗时（毫秒） */
  scan_duration_ms: number;
  /** 扫描时间戳 */
  scan_timestamp: number;
}

/** 深度垃圾扫描的分区摘要。 */
export interface DeepJunkDriveSummary {
  drive_letter: string;
  file_system: string;
  backend: 'mft' | 'walkdir';
  matched_file_count: number;
  matched_size: number;
  warning?: string | null;
  /** 各阶段耗时，用来定位一次扫描慢在哪一段 */
  stage_durations?: { stage: string; duration_ms: number }[];
  /** 本盘总耗时 */
  total_duration_ms?: number;
  /** $MFT 的 data run 个数，段数越多说明表越碎 */
  mft_fragments?: number;
  /** 读 $MFT 等磁盘的时间 */
  mft_io_ms?: number;
  /** 解析 $MFT 记录的时间 */
  mft_parse_ms?: number;
}

/** 深度垃圾扫描结果，分类文件结构与普通扫描保持一致。 */
export interface DeepJunkScanResult extends ScanResult {
  scan_mode: 'deep';
  scan_id: string;
  drives: DeepJunkDriveSummary[];
  /** 各盘之外的开销：发现分区 / 回收站 / 并行等待 / 汇总 */
  outer_stages?: { stage: string; duration_ms: number }[];
  /** 进度上报累计等待（多线程求和） */
  emit_wait_ms?: number;
}

/** 深度垃圾扫描阶段进度。 */
export interface DeepJunkScanProgress {
  stage: string;
  drive_letter: string;
  message: string;
  processed: number;
  matched_count: number;
  elapsed_ms: number;
}

/** 垃圾清理删除阶段的批量进度事件。 */
export interface EnhancedDeleteProgress {
  /** 当前阶段：准备中或清理中。核验由前端在命令完成后单独展示。 */
  phase: 'preparing' | 'cleaning';
  /** 已处理的文件数量。 */
  processed_count: number;
  /** 去重后的待处理文件总数。 */
  total_count: number;
  /** 已成功删除的文件数量。 */
  success_count: number;
  /** 已失败的文件数量。 */
  failed_count: number;
  /** 已标记为重启删除的文件数量。 */
  reboot_pending_count: number;
  /** 已确认释放的物理空间。 */
  freed_physical_size: number;
  /** 后端删除耗时（毫秒）。 */
  elapsed_ms: number;
}

/** 删除结果 */
export interface DeleteResult {
  /** 成功删除的文件数 */
  success_count: number;
  /** 删除失败的文件数 */
  failed_count: number;
  /** 标记为重启后删除的文件数 */
  reboot_pending_count: number;
  /** 释放的空间大小（字节） */
  freed_size: number;
  /**
   * 移入回收区的文件数。
   * 注意：这些**没有释放磁盘空间**，只是换了个目录放，要等清空回收区才真正腾出来。
   */
  moved_to_trash_count: number;
  /** 移入回收区的总大小（字节），同样没有释放空间 */
  moved_to_trash_size: number;
  /** 是否需要重启完成清理 */
  needs_reboot: boolean;
  /** 失败的文件列表及原因 */
  failed_files: DeleteError[];
}

/** 回收区里的一条记录 */
export interface TrashEntry {
  /** 记录 ID，还原与清除都用它 */
  id: string;
  /** 删之前它在哪儿 */
  original_path: string;
  /** 现在存在哪儿（软件自己的目录里） */
  stored_path: string;
  /** 大小（字节） */
  size: number;
  /** 删除时间（Unix 时间戳，秒） */
  deleted_at: number;
  /** 原来是文件还是文件夹 */
  is_dir: boolean;
}

/** 移入回收区的结果 */
export interface TrashMoveResult {
  moved: TrashEntry[];
  failed: string[];
  moved_size: number;
}

/** 从回收区还原的结果 */
export interface TrashRestoreResult {
  restored: number;
  restored_size: number;
  failed: string[];
}

/** 从回收区彻底清除的结果 */
export interface TrashPurgeResult {
  purged: number;
  freed_size: number;
  failed: string[];
}

/** 删除错误信息 */
export interface DeleteError {
  /** 文件路径 */
  path: string;
  /** 错误原因 */
  reason: string;
}

/** 磁盘信息 */
export interface DiskInfo {
  /** 磁盘总容量（字节） */
  total_space: number;
  /** 已用空间（字节） */
  used_space: number;
  /** 可用空间（字节） */
  free_space: number;
  /** 使用百分比 */
  usage_percent: number;
  /** 磁盘盘符 */
  drive_letter: string;
}

/** 分类信息 */
export interface CategoryInfo {
  /** 分类名称 */
  name: string;
  /** 分类描述 */
  description: string;
  /** 风险等级 */
  risk_level: number;
}

/** 扫描请求参数 */
export interface ScanRequest {
  /** 要扫描的分类列表 */
  categories?: string[];
}

/** 删除请求参数 */
export interface DeleteRequest {
  /** 要删除的文件路径列表 */
  paths: string[];

  /** 是否移入回收站：删用户自己的文件时传 true，删可重建缓存时传 false */
  use_recycle_bin?: boolean;
}

/** 大文件扫描结果条目 */
export interface LargeFileEntry {
  /** 文件路径 */
  path: string;
  /** 文件大小（字节） */
  size: number;
  /** 最后修改时间（Unix时间戳，秒） */
  modified: number;
  /** 风险等级 (1-5)，由后端路径规则计算 */
  risk_level: number;
  /** 来源标签（如"微信文件"、"虚拟机磁盘"、"系统临时文件"） */
  source_label: string;
}

/**
 * 深度清理 / 搬家 的最小操作单元。
 *
 * 【为什么不是「文件」而是「单元」】
 * 早先这一页列的是「最大的 N 个文件」，用户看到的是一堆看不懂的 dll、dat，
 * 根本不知道该不该删。而真实需求是「把这个不用的游戏卸掉」—— 那是一个目录，
 * 不是某几个文件。所以扫描结果按目录聚合成「一个东西」：整个游戏、整个软件、
 * 某个用户的资料文件夹。删就整块删，搬就整块搬，用户只需要看懂「这是什么」。
 *
 * unit_kind 与 risk_level 都由后端算，前端只负责解释和摆样式：
 *   risk 1 安全 / 3 普通 / 4 可删但不建议（python、WebView2、运行库这类，
 *   删了当前倒是不崩，但别的软件可能起不来）/ 5 系统关键（根本不给出删除入口）。
 */
export interface DiskUnit {
  /** 单元的根路径 */
  path: string;
  /** 给用户看的名字，通常是目录名 */
  name: string;
  /** 整个单元的字节数 */
  size: number;
  /** 整个单元里的文件数 */
  file_count: number;
  /** 最近一次修改（Unix 时间戳，秒）；读不到时为 null */
  modified: number | null;
  /** program / game / userdata / system / other / loose_file / link */
  unit_kind: string;
  /** 1-5，5 = 系统关键，不允许删 */
  risk_level: number;
  /** 占空间最大的三个扩展名，形如 [[".mp4", 1234567], ...] */
  top_extensions: [string, number][];
  /**
   * 注册表里登记的软件名。对不上任何已安装软件时为 null，
   * 界面退回用 name 显示 —— 文件夹叫 Microsoft 时用户认不出那是 Office。
   */
  display_name: string | null;
  /** 从程序文件里抠出来的图标，`data:image/png;base64,...`；取不到时为 null */
  icon: string | null;
  /**
   * 这一项其实是个目录联接，值是它指向的路径。
   *
   * 别的工具（腾讯电脑管家、360 搬家）会把「我的文档」整块挪到别的盘，原位只留
   * 一根线。以前扫描器当它不存在，用户会以为十几 GB 的聊天记录丢了。现在把它
   * 单独列一行，并写清实体在哪个盘。
   *
   * 带这个值的项一律不给勾选：删掉联接不释放任何空间，还会让软件找不到数据。
   */
  link_target?: string | null;
}

/** 已安装程序（注册表里的卸载项，用来给大文件归组） */
export interface InstalledProgram {
  /** 显示名称，取注册表 DisplayName 原文 */
  name: string;
  /** 安装目录，已去掉尾部反斜杠 */
  install_location: string;
}

/** 大文件扫描进度事件负载 */
export interface LargeFileScanProgress {
  /** 当前正在扫描的文件路径 */
  current_path: string;
  /** 已扫描的文件数 */
  scanned_count: number;
  /** 当前 Top N 已收集的文件数 */
  found_count: number;
  /** 扫描引擎: "mft" | "walkdir" */
  backend: string;
  /** MFT 扫描阶段，用于定位耗时瓶颈 */
  stage?: string;
  /** 后端阶段说明 */
  message?: string;
  /** 后端已耗时（毫秒） */
  elapsed_ms?: number;
  /** 当前阶段的关键数字（分段/读盘/解析、记录数、候选数…），用于定位瓶颈 */
  detail?: string;
}

/** 应用状态 */
export type AppStatus = 'idle' | 'scanning' | 'deleting';
