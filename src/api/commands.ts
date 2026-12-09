// ============================================================================
// Tauri 命令调用封装
// Tauri 命令调用封装
// ============================================================================

import { invoke } from '@tauri-apps/api/core';
import type {
  DiskInfo,
  ScanResult,
  DeepJunkScanResult,
  CategoryScanResult,
  DeleteResult,
  ScanRequest,
  DeleteRequest,
  LargeFileEntry,
  DiskUnit,
  InstalledProgram,
  TrashEntry,
  TrashRestoreResult,
  TrashPurgeResult,
} from '../types';

export type DistributionChannel = 'installer' | 'portable';
/** 获取当前发行渠道；后端兼容旧 marker 和新版 manifest。 */
export async function getDistributionChannel(): Promise<DistributionChannel> {
  return invoke<DistributionChannel>('get_distribution_channel');
}

export interface StorageLocationInfo {
  distribution_channel: DistributionChannel;
  config_directory: string;
  config_file: string;
  default_data_directory: string;
  current_data_directory: string;
  data_directory_is_custom: boolean;
  portable_root?: string | null;
  webview_data_directory?: string | null;
  legacy_data_directory?: string | null;
  can_write: boolean;
  migration_available: boolean;
  migration_completed: boolean;
}

/** 获取统一的配置、数据目录和便携版迁移状态。 */
export async function getStorageLocationInfo(): Promise<StorageLocationInfo> {
  return invoke<StorageLocationInfo>('get_storage_location_info');
}

/** 便携目录写入能力诊断：不可写时数据只能临时放在 AppData。 */
export interface StorageWriteDiagnostic {
  /** 便携包（exe）所在目录，安装版为 null。 */
  portable_root?: string | null;
  /** 期望写入的数据目录（便携版即 exe 目录下的 data）。 */
  preferred_data_directory: string;
  /** 期望目录是否真的可写。 */
  preferred_writable: boolean;
  /** 是否发生了"便携目录不可写 → 回落到 AppData"。 */
  fell_back_to_app_data: boolean;
  /** 当前实际使用的数据目录是否可写。 */
  active_writable: boolean;
  reason?: string | null;
}

export async function getStorageWriteDiagnostic(): Promise<StorageWriteDiagnostic> {
  return invoke<StorageWriteDiagnostic>('get_storage_write_diagnostic');
}

/** 重试旧版便携数据迁移，后端只复制肥鱼清理自有数据且保留源文件。 */
export async function migrateLegacyPortableData(): Promise<StorageLocationInfo> {
  return invoke<StorageLocationInfo>('migrate_legacy_portable_data');
}

/**
  * 获取 C 盘磁盘信息 */
export async function getDiskInfo(): Promise<DiskInfo> {
  return invoke<DiskInfo>('get_disk_info');
}

/** 本机固定磁盘分区信息，供多盘分析模块复用。 */
export interface LocalDriveInfo {
  /** 磁盘盘符，例如 C: */
  drive_letter: string;
  /** 根路径，例如 C:\ */
  root_path: string;
  /** 卷标，可能为空 */
  volume_name: string;
  /** 文件系统，例如 NTFS */
  file_system: string;
  /** 磁盘总容量 */
  total_space: number;
  /** 已用空间 */
  used_space: number;
  /** 可用空间 */
  free_space: number;
  /** 使用率百分比 */
  usage_percent: number;
  /** 是否为系统盘 */
  is_system: boolean;
  /** MFT 扫描当前仅支持 NTFS */
  is_ntfs: boolean;
}

/** 获取本机固定磁盘分区列表。 */
export async function getLocalDrives(): Promise<LocalDriveInfo[]> {
  return invoke<LocalDriveInfo[]>('get_local_drives');
}

export interface DiskVolumeInfo {
  drive_letter: string;
  volume_name: string;
  file_system: string;
  total_space: number;
  used_space: number;
  free_space: number;
  usage_percent: number;
}

export interface DiskHealthInfo {
  number: number | null;
  model: string;
  serial_number: string;
  firmware_version: string;
  media_type: string;
  bus_type: string;
  health_status: 'Healthy' | 'Warning' | 'Unhealthy' | 'Unknown';
  operational_status: string;
  size: number;
  drive_letters: string[];
  volumes: DiskVolumeInfo[];
}

/** 获取物理磁盘基础信息和 Windows Storage 报告的健康状态。 */
export async function getDiskHealth(): Promise<DiskHealthInfo[]> {
  return invoke<DiskHealthInfo[]>('get_disk_health');
}

/**
 * 执行垃圾文件扫描
 * @param request 扫描请求参数（可选）
 */
export async function scanJunkFiles(request?: ScanRequest): Promise<ScanResult> {
  return invoke<ScanResult>('scan_junk_files', { request });
}

/** 扫描所有固定分区的深度垃圾，NTFS 分区优先使用 MFT。 */
/**
 * 深度扫描垃圾文件。
 * @param maxDepth 目录递归层数上限，来自设置页的「深度发现扫描深度」。
 *                 后端还会再收敛一次（1-24 内兜底），传异常值不会让扫描失控。
 */
export async function scanDeepJunkFiles(maxDepth: number): Promise<DeepJunkScanResult> {
  return invoke<DeepJunkScanResult>('scan_deep_junk_files', { maxDepth });
}

/** 取消深度垃圾扫描。 */
export async function cancelDeepJunkScan(): Promise<void> {
  return invoke<void>('cancel_deep_junk_scan');
}

/** 按需读取深度扫描分类的下一页文件。 */
export async function getDeepJunkCategoryPage(
  scanId: string,
  categoryName: string,
  offset: number,
  limit = 500,
): Promise<CategoryScanResult> {
  return invoke<CategoryScanResult>('get_deep_junk_category_page', {
    scanId,
    categoryName,
    offset,
    limit,
  });
}

/**
 * 删除指定文件
 * @param paths 要删除的文件路径列表
 */
export async function deleteFiles(
  paths: string[],
  useRecycleBin = false,
): Promise<DeleteResult> {
  const request: DeleteRequest = { paths, use_recycle_bin: useRecycleBin };
  return invoke<DeleteResult>('delete_files', { request });
}

// ============================================================================
// 回收区（软件自己管的，不是系统回收站）
// ----------------------------------------------------------------------------
// 为什么不用系统回收站：实测这台机器上，非 explorer 交互式派生的进程调
// trash crate / IFileOperation / SHFileOperationW 全部返回成功却直接永久删除
// （shell COM 枚举的回收站条目数删前删后一样）。对数据安全这是最坏的失败模式：
// 调用方以为能找回，其实文件已经没了。所以自己管一个能验证的回收区，
// 列表、还原、清除都能读到真实状态。
// ============================================================================

/** 列出回收区里的所有条目（按删除时间倒序） */
export async function listTrashItems(): Promise<TrashEntry[]> {
  return invoke<TrashEntry[]>('list_trash_items');
}

/** 回收区当前占用的字节数（这些空间还没释放） */
export async function getTrashUsage(): Promise<number> {
  return invoke<number>('get_trash_usage');
}

/** 把指定条目还原回原来的位置（原位置有同名文件时不覆盖） */
export async function restoreTrashItems(ids: string[]): Promise<TrashRestoreResult> {
  return invoke<TrashRestoreResult>('restore_trash_items', { ids });
}

/** 彻底清除指定条目，这一步才真正释放磁盘空间 */
export async function purgeTrashItems(ids: string[]): Promise<TrashPurgeResult> {
  return invoke<TrashPurgeResult>('purge_trash_items', { ids });
}

/** 清空整个回收区 */
export async function purgeAllTrash(): Promise<TrashPurgeResult> {
  return invoke<TrashPurgeResult>('purge_all_trash');
}

/**
 * 打开Windows磁盘清理工具
 */
export async function openDiskCleanup(): Promise<void> {
  return invoke<void>('open_disk_cleanup');
}

/**
 * 扫描指定磁盘的大文件
 * @param topN 返回前 N 个最大文件（10-500，默认 50）
 * @param driveLetter 目标盘符，如 C: / D:
 */
export async function scanLargeFiles(topN?: number, driveLetter?: string): Promise<LargeFileEntry[]> {
  return invoke<LargeFileEntry[]>('scan_large_files', { topN, driveLetter });
}

/**
 * 取消大文件扫描 */
export async function cancelLargeFileScan(): Promise<void> {
  return invoke<void>('cancel_large_file_scan');
}

/**
 * 扫描磁盘单元（深度清理 / 搬家 共用的扫描口径）
 *
 * @param driveLetter 目标盘符，如 C: / D:；不传则扫所有固定盘
 *
 * 和大文件扫描的区别：大文件给的是「最大的 N 个文件」，这里是「按软件/文件夹
 * 聚好的整块东西」，并且是全量的（不截断）。用户要的是「把这个游戏卸了」，
 * 一个目录就能对应上，而不是从 500 个 dll 里自己拼。
 */
export async function scanDiskUnits(driveLetter?: string): Promise<DiskUnit[]> {
  return invoke<DiskUnit[]>('scan_disk_units', { driveLetter });
}

/** 取消磁盘单元扫描 */
export async function cancelDiskUnitScan(): Promise<void> {
  return invoke<void>('cancel_disk_unit_scan');
}

/** 单个单元搬失败的原因 */
export interface UnitMoveFailure {
  path: string;
  reason: string;
}

/** 一次单元搬家的结果 */
export interface UnitMoveResult {
  /** 已经搬成功的原路径 */
  moved: string[];
  failed: UnitMoveFailure[];
  moved_size: number;
  elapsed_ms: number;
  /** 用户中途点了停止，没轮到的都还在原处 */
  cancelled: boolean;
}

/** 一条已搬走的单元账目。directory 为 true 时原位置留着一个联接。 */
export interface UnitMoveRecord {
  id: string;
  source: string;
  target: string;
  size: number;
  moved_at_ms: number;
  /** 当初搬的是目录还是单文件，决定撤回走哪条路 */
  is_dir: boolean;
}

/**
 * 把深度清理扫出来的磁盘单元整块搬到另一个盘。
 *
 * 和 moveFiles 的区别：目录搬完原位置留联接，软件照旧从原路径读写；
 * 单文件照老规矩复制校验后删源。两种单元混在一批里也能一次搬完。
 */
export async function moveDiskUnits(
  paths: string[],
  targetDrive: string,
  knownSizes?: Record<string, number>,
): Promise<UnitMoveResult> {
  // known_sizes：扫描阶段已经算好的每个单元体积。带过去后端就不用再全量遍历
  // 一遍目录来预估空间和进度分母 —— 大目录（如含数万小文件的系统组件）
  // 少走这两趟能省十几秒，用户不会觉得「点搬走后卡住」。
  return invoke<UnitMoveResult>('move_disk_units', { paths, targetDrive, knownSizes });
}

/** 中途停止搬单元。生效点在两项之间，正在搬的那项会做完。 */
export async function cancelDiskUnitMove(): Promise<void> {
  return invoke<void>('cancel_disk_unit_move');
}

/** 把一个搬走的磁盘单元搬回原位置 */
export async function restoreMovedUnit(id: string): Promise<number> {
  return invoke<number>('restore_moved_unit', { id });
}

/**
 * 列出已安装程序（从注册表卸载项里读名称与安装目录）
 *
 * 大文件页要按「同一个软件」归组，靠的就是这里的安装目录做前缀匹配。
 * 只返回有安装目录的条目 —— 补丁包、运行库没法用来归组。
 */
export async function listInstalledPrograms(): Promise<InstalledProgram[]> {
  return invoke<InstalledProgram[]>('list_installed_programs');
}

/**
  * 在文件资源管理器中打开文件所在目录 */
export async function openInFolder(path: string): Promise<void> {
  return invoke<void>('open_in_folder', { path });
}

/**
 * 直接打开文件（使用系统默认程序）
 */
export async function openFile(path: string): Promise<void> {
  return invoke<void>('open_file', { path });
}

/** 打开 Windows 系统回收站视图，避免暴露内部 SID 目录。 */
export async function openRecycleBin(): Promise<void> {
  return invoke<void>('open_recycle_bin');
}

// ============================================================================
// 系统瘦身相关
// ============================================================================

/** 系统瘦身项状态 */
export interface SlimItemStatus {
  id: string;
  name: string;
  description: string;
  warning: string;
  status_text: string;
  enabled: boolean;
  size: number;
  actionable: boolean;
  action_text: string;
}

/** 系统瘦身状态汇总 */
export interface SystemSlimStatus {
  is_admin: boolean;
  items: SlimItemStatus[];
  total_reclaimable: number;
}

/**
  * 检查是否以管理员权限运行 */
export async function checkAdminPrivilege(): Promise<boolean> {
  return invoke<boolean>('check_admin_privilege');
}

/**
 * 以管理员权限重新启动当前程序。
 *
 * 走系统 UAC，用户要在弹窗里点确认。
 * @returns true = 管理员实例已拉起（当前进程随后自动退出）；false = 用户取消了 UAC
 */
export async function relaunchAsAdmin(): Promise<boolean> {
  return invoke<boolean>('relaunch_as_admin');
}

/**
 * 系统瘦身操作进度（后端事件 system-slim:progress）。
 */
export interface SlimOperationProgress {
  /** 操作项 id（hibernation / winsxs / winsxs_resetbase）。 */
  item_id: string;
  /** 阶段：preparing / running / waiting / done / error。 */
  phase: string;
  /** 面向用户的阶段说明。 */
  message: string;
  /** 0-100，0 表示暂时无法估算。 */
  percent: number;
  /** running / done / error。 */
  status: 'running' | 'done' | 'error';
  /** 已用时间（毫秒）。 */
  elapsed_ms: number;
}

// ============================================================================
// 旧驱动清理 API
// ============================================================================

export interface DriverPackageInfo {
  published_name: string;
  original_name: string;
  provider_name: string;
  class_name: string;
  driver_version: string;
  family_id: string;
  signer_name: string;
  driver_store_path: string;
  device_count: number;
  active_device_count: number;
  installed_device_count: number;
  outranked_device_count: number;
  file_count: number;
  /** 驱动包目录的估算占用（字节），0 表示无法读取 */
  total_size: number;
  status: 'old_confirmed' | 'recommended' | 'in_use' | 'no_newer_version' | 'unknown';
  actionable: boolean;
  reason: string;
}

export interface DriverScanResult {
  is_admin: boolean;
  packages: DriverPackageInfo[];
  total_count: number;
  candidate_count: number;
  high_confidence_count: number;
  device_match_data_available: boolean;
}

export interface DriverDeleteDetail {
  published_name: string;
  success: boolean;
  verified_removed: boolean;
  error_message: string | null;
}

export interface DriverDeleteResult {
  backup_directory: string;
  success_count: number;
  failed_count: number;
  needs_reboot: boolean;
  details: DriverDeleteDetail[];
}

export interface DriverRestoreResult {
  backup_directory: string;
  success: boolean;
  needs_reboot: boolean;
  message: string;
}

// ============================================================================
// 社交软件扫描 - 带风险分级
// ============================================================================

/** 风险等级 */
export type RiskLevel = 'critical' | 'medium' | 'low' | 'none';

/** 文件分类 */
export type FileCategory = 'chat_database' | 'image_video' | 'file_transfer' | 'temp_cache' | 'moments_cache';

/** 社交软件文件条目 */
export interface SocialFileEntry {
  /** 文件完整路径 */
  path: string;
  /** 文件大小（字节） */
  size: number;
    /** 所属应用名称 */
  app_name: string;
  /** 文件分类 */
  category: FileCategory;
  /** 风险等级 */
  risk_level: RiskLevel;
    /** 是否可删除（Critical 级别强制为 false） */
  deletable: boolean;
}

/** 社交软件分类统计 */
export interface SocialCategoryStats {
  /** 分类ID */
  id: string;
  /** 分类名称 */
  name: string;
  /** 分类描述 */
  description: string;
  /** 文件数量 */
  file_count: number;
    /** 总大小（字节） */
  total_size: number;
  /** 可删除的文件数量 */
  deletable_count: number;
  /** 可删除的文件大小 */
  deletable_size: number;
  /** 文件列表 */
  files: SocialFileEntry[];
}

/** 社交软件扫描结果 V2 */
export interface SocialScanResult {
  /** 鎸夊垎绫荤粺璁?*/
  categories: SocialCategoryStats[];
  /** 总文件数 */
  total_files: number;
  /** 总大小 */
  total_size: number;
    /** 可删除的文件数 */
  deletable_files: number;
  /** 可删除的文件大小 */
  deletable_size: number;
    /** 检测到的社交软件列表 */
  detected_apps: string[];
  /** 阶段耗时明细（排查性能用，前端收在「耗时明细」浮层里） */
  phase_durations: SocialPhaseDuration[];
  /** 最慢的几条扫描路径（最多 5 条），按耗时降序 */
  slow_paths: SocialSlowPath[];
}

/** 社交扫描的单个阶段耗时 */
export interface SocialPhaseDuration {
  /** 阶段标识：detect（路径探测）/ categorize（遍历并分级）/ total（合计） */
  stage: string;
  /** 阶段耗时，单位毫秒 */
  duration_ms: number;
}

/**
 * 单条扫描路径的耗时明细。
 *
 * `directory_count` 是排查关键：这个模块的开销主要在「列目录」而不是「读文件」，
 * 目录数远大于文件数时（例如 QQ 的 Image：4388 个目录只有 1803 个文件），
 * 慢的原因就是 readdir 次数，看这一项就能判断。
 */
export interface SocialSlowPath {
  /** 扫描路径 */
  path: string;
  /** 所属应用 */
  app_name: string;
  /** 耗时，单位毫秒 */
  duration_ms: number;
  /** 该路径下的文件数 */
  file_count: number;
  /** 该路径下的目录数（含自身） */
  directory_count: number;
}

/**
 * 扫描社交软件缓存（带风险分级）。
 *
 * 这里保留中文说明，是为了让前端风险标签和后端分类语义保持一致，避免后续维护时误改删除策略。
 */
export async function scanSocialCache(): Promise<SocialScanResult> {
  return invoke<SocialScanResult>('scan_social_cache');
}

/** 获取风险等级的中文描述，用于社交专清列表里的风险标签展示。 */
// ============================================================================
// 卸载残留扫描相关
// ============================================================================

/** 卸载残留扫描结果 */
export interface LeftoverScanResult {
  /** 发现的残留文件夹列表 */
  leftovers: LeftoverEntry[];
    /** 总大小（字节） */
  total_size: number;
  /** 扫描耗时（毫秒） */
  scan_duration_ms: number;
  /** 实际检查过的一级目录数（含被系统目录保护 / 体积阈值挡掉的） */
  scanned_directories: number;
  /** 进入评分、但低于门槛被丢弃的条数 */
  below_threshold: number;
  /** 参与评分的目录里的最高置信度（0~1） */
  highest_confidence: number;
  /** 当前判定门槛（0~1），和后端同源，前端不要另写死 */
  confidence_threshold: number;
}

/** 残留类型 */
export type LeftoverType = 'Normal' | 'Emulator' | 'VirtualDisk' | 'RegistryOrphan';

/** 妫€娴嬪垎绫伙紙缃俊搴﹀垎绾э級 */
export type DetectionCategory = 'HighConfidenceLeftover' | 'Suspicious' | 'LikelyAppData' | 'SystemShared' | 'UpdaterCache' | 'CacheDir';

/** 单个残留条目 */
export interface LeftoverEntry {
    /** 文件夹路径 */
  path: string;
    /** 文件夹大小（字节） */
  size: number;
    /** 可能的软件名称 */
  app_name: string;
  /** 来源类型 */
  source: 'LocalAppData' | 'RoamingAppData' | 'LocalLowAppData' | 'ProgramData' | 'VirtualDiskFile';
    /** 最后修改时间（Unix 时间戳） */
  last_modified: number;
    /** 包含的文件数量 */
  file_count: number;
  /** 是否为模拟器残留 */
  is_emulator: boolean;
    /** 是否为虚拟磁盘文件 */
  is_virtual_disk: boolean;
  /** 残留类型 */
  leftover_type: LeftoverType;
    /** 置信度分数 (0.0 ~ 1.0)，越高越可能是残留 */
  confidence: number;
  /** 妫€娴嬪垎绫?*/
  detection_category: DetectionCategory;
  /** 评分理由列表（中文） */
  reasons: string[];
}

/** 卸载残留删除结果 */
export interface LeftoverDeleteResult {
    /** 成功删除的文件夹数 */
  deleted_count: number;
    /** 释放的空间大小（字节） */
  deleted_size: number;
    /** 删除失败的路径 */
  failed_paths: string[];
  /** 错误信息列表 */
  errors: string[];
    /** 因包含可执行文件被跳过的路径（需通过深度清理处理） */
  skipped_executables: string[];

  /** 移入回收区的条数。这些没有释放磁盘空间，只是换了个地方放。 */
  moved_to_trash_count?: number;
  /** 移入回收区的总大小（字节），同样没有释放空间 */
  moved_to_trash_size?: number;
}

/**
 * 扫描卸载残留
  * 扫描 AppData 和 ProgramData 中已卸载软件残留的孤立文件夹
  * @param deepScan 是否启用深度扫描模式（扫描模拟器残留、虚拟磁盘文件等） */
export async function scanUninstallLeftovers(deepScan?: boolean): Promise<LeftoverScanResult> {
  return invoke<LeftoverScanResult>('scan_uninstall_leftovers', { deepScan });
}

/**
  * 删除卸载残留文件夹
 * @param paths 要删除的文件夹路径列表 */
export async function deleteLeftoverFolders(paths: string[]): Promise<LeftoverDeleteResult> {
  return invoke<LeftoverDeleteResult>('delete_leftover_folders', { paths });
}

// ============================================================================
// 注册表冗余扫描相关（v3：硬过滤收敛）
// ============================================================================

/** 娉ㄥ唽琛ㄦ壂鎻忕粨鏋?*/
export interface RegistryScanResult {
  entries: RegistryEntry[];
  total_count: number;
  scan_duration_ms: number;
}

/** 单个注册表条目 */
export interface RegistryEntry {
  /** HKCR\Applications 下的完整路径 */
  path: string;
  /** 应用程序名 */
  name: string;
  /** 关联的不存在的可执行文件路径 */
  associated_path: string;
  /** 问题描述 */
  issue: string;
}

/** 注册表删除结果 */
export interface RegistryDeleteResult {
  backup_path: string;
  deleted_count: number;
  failed_entries: string[];
  errors: string[];
}

// ============================================================================
// 增强删除 API - 支持锁定文件处理和物理大小计算
// ============================================================================

/** 删除失败原因 */
export type DeleteFailureReason = 
  | 'NotFound'
  | 'PermissionDenied'
  | 'FileLocked'
  | 'SystemProtected'
  | 'OutOfScope'
  | 'MarkedForReboot'
  | { Other: string };

/** 单个文件删除结果 */
export interface FileDeleteResult {
  /** 文件路径 */
  path: string;
  /** 是否成功删除 */
  success: boolean;
  /** 逻辑大小（文件内容大小） */
  logical_size: number;
  /** 物理大小（实际磁盘占用） */
  physical_size: number;
  /** 失败原因 */
  failure_reason: DeleteFailureReason | null;
    /** 是否标记为重启删除 */
  marked_for_reboot: boolean;
}

/** 增强删除结果 */
export interface EnhancedDeleteResult {
  /** 成功删除的文件数 */
  success_count: number;
  /** 失败的文件数 */
  failed_count: number;
    /** 标记为重启删除的文件数 */
  reboot_pending_count: number;
    /** 实际释放的物理空间（字节） */
  freed_physical_size: number;
  /** 逻辑大小总计 */
  freed_logical_size: number;
    /** 跳过的文件大小 */
  skipped_size: number;
    /** 详细的文件删除结果 */
  file_results: FileDeleteResult[];
    /** 是否需要重启完成清理 */
  needs_reboot: boolean;
  /** 汇总消息（WeChat 风格） */
  summary_message: string;
  /** 清理过程的警告提示（如深度扫描会话过期导致的降级），正常删除时为 null */
  warning?: string | null;
}

/**
 * 增强删除文件
  * 支持物理大小计算、锁定文件处理、详细失败原因反馈
 * @param paths 要删除的文件路径列表
 */
export async function enhancedDeleteFiles(paths: string[]): Promise<EnhancedDeleteResult> {
  return invoke<EnhancedDeleteResult>('enhanced_delete_files', { paths });
}

export interface DeepJunkDeleteOptions {
  /** 深度扫描会话 ID，用于在后端取出未分页返回的完整分类文件。 */
  scanId?: string;
  /** 当前页全部选中且分类仍有分页时，按分类删除完整扫描结果。 */
  categoryNames?: string[];
  /** 用户在完整分类中取消选中的路径，保留接口以避免误删。 */
  excludedPaths?: string[];
}

/** 删除深度扫描结果，后端会重新校验路径规则并展开完整分类。 */
export async function deleteDeepJunkFiles(
  paths: string[],
  options: DeepJunkDeleteOptions = {},
): Promise<EnhancedDeleteResult> {
  return invoke<EnhancedDeleteResult>('delete_deep_junk_files', {
    paths,
    // Tauri 命令参数默认使用 camelCase；传 snake_case 会被命令层忽略，导致只删除当前页。
    scanId: options.scanId,
    categoryNames: options.categoryNames,
    excludedPaths: options.excludedPaths,
  });
}

/**
  * 获取失败原因的用户友好描述 */
export function getFailureReasonMessage(reason: DeleteFailureReason | null): string {
  if (!reason) return '';
  switch (reason) {
    case 'NotFound': return '文件不存在';
    case 'PermissionDenied': return '权限不足';
    case 'FileLocked': return '文件被系统占用';
    case 'SystemProtected': return '系统保护文件';
    case 'OutOfScope': return '不在清理范围内';
    case 'MarkedForReboot': return '已标记重启后删除';
    // Other 携带后端逐层尝试的原始错误（如 os error 5），仅在 tooltip 展示；
    // 列表内统一显示简短"删除失败"，避免冗长的系统错误打扰用户。
    default: return '删除失败';
  }
}

/**
  * 获取失败原因的详细提示（用于 tooltip） */
export function getFailureReasonTooltip(reason: DeleteFailureReason | null): string {
  if (!reason) return '';
  switch (reason) {
    case 'NotFound': return '该文件可能已被其他程序删除';
    case 'PermissionDenied': return '需要管理员权限才能删除此文件';
    case 'FileLocked': return '文件正在被系统或其他程序使用，将在重启后删除';
    case 'SystemProtected': return '这是系统关键文件，删除可能导致系统不稳定';
    case 'OutOfScope': return '该文件不在安全清理范围内';
    case 'MarkedForReboot': return '文件已标记，将在下次重启时自动删除';
    default: return typeof reason === 'object' && 'Other' in reason ? reason.Other : '未知错误';
  }
}

// ============================================================================
// 永久删除 API - 卸载残留深度清理
// ============================================================================

/** 瀹夊叏妫€鏌ョ粨鏋滅被鍨?*/
export type SafetyCheckResult = 
    | 'Safe'  // 通过所有检查，可以安全删除
  | { FoundInRegistry: { matched_field: string; matched_value: string } }
  | { ContainsExecutables: { files: string[] } }
  | { InProtectedPath: { reason: string } };

  /** 单个残留的永久删除结果 */
export interface LeftoverPermanentDeleteDetail {
    /** 文件夹路径 */
  path: string;
  /** 是否成功删除 */
  success: boolean;
    /** 删除的文件数量 */
  deleted_files: number;
    /** 释放的空间（字节） */
  freed_size: number;
  /** 失败原因 */
  failure_reason: string | null;
    /** 是否标记为重启删除 */
  marked_for_reboot: boolean;
    /** 是否需要人工审核 */
  needs_manual_review: boolean;
  /** 瀹夊叏妫€鏌ョ粨鏋?*/
  safety_check: SafetyCheckResult;
}

  /** 永久删除的总体结果 */
export interface PermanentDeleteResult {
    /** 成功删除的文件夹数 */
  success_count: number;
    /** 失败的文件夹数 */
  failed_count: number;
  /** 需要人工审核的数量 */
  manual_review_count: number;
  /** 标记为重启删除的数量 */
  reboot_pending_count: number;
    /** 实际释放的空间（字节） */
  freed_size: number;
    /** 各文件夹的详细结果 */
  details: LeftoverPermanentDeleteDetail[];
  /** 删除耗时（毫秒） */
  duration_ms: number;
}

/**
 * 永久删除卸载残留（深度清理）
 * 
  * ⚠️ 警告：此操作将直接从磁盘永久删除文件，不可恢复！
 * 
  * 执行删除前会进行三重安全检查：
  * 1. 注册表检查 - 确认目录不在任何已安装程序中
  * 2. 可执行文件检查 - 扫描 .exe/.dll/.sys 文件，发现则跳过
  * 3. 核心白名单检查 - 确保路径不在系统关键目录内
  * @param paths 要永久删除的文件夹路径列表 */
export async function deleteLeftoversPermanent(
  paths: string[],
  /**
   * 是否放行「目录里含可执行文件」。默认 false。
   *
   * 只在用户在结果弹窗里明确点过「强制删除」时为 true：系统目录保护
   * 始终生效，放开的只是「有 .exe/.dll/.sys 就拒绝」这一道。
   */
  allowExecutables = false,
): Promise<PermanentDeleteResult> {
  return invoke<PermanentDeleteResult>('delete_leftovers_permanent', { paths, allowExecutables });
}

/**
  * 获取安全检查结果的用户友好描述 */
export function getSafetyCheckMessage(result: SafetyCheckResult): string {
  if (result === 'Safe') return '安全';
  if (typeof result === 'object') {
    if ('FoundInRegistry' in result) {
      return `注册表中存在匹配: ${result.FoundInRegistry.matched_field} = ${result.FoundInRegistry.matched_value}`;
    }
    if ('ContainsExecutables' in result) {
      const files = result.ContainsExecutables.files;
      const count = files.length;
      const preview = files.slice(0, 3).join(', ');
      return count > 3 
        ? `包含 ${count} 个可执行文件: ${preview} 等`
        : `包含可执行文件：${preview}`;
    }
    if ('InProtectedPath' in result) {
      return `系统保护路径: ${result.InProtectedPath.reason}`;
    }
  }
  return '未知状态';
}

/**
  * 判断安全检查结果是否通过 */
// ============================================================================
// 系统信息 API
// ============================================================================

/** 系统信息 */
export interface SystemInfo {
  /** 操作系统名称 */
  os_name: string;
  /** 操作系统版本 */
  os_version: string;
  /** 系统架构 */
  os_arch: string;
  /** 璁＄畻鏈哄悕绉?*/
  computer_name: string;
    /** 用户名 */
  user_name: string;
  /** CPU 信息 */
  cpu_info: string;
  /** CPU 核心数 */
  cpu_cores: number;
    /** 总内存（字节） */
  total_memory: number;
  /** 可用内存（字节） */
  available_memory: number;
    /** 系统启动时间（秒） */
  uptime_seconds: number;
}

/**
 * 获取系统信息
 */
export async function getSystemInfo(): Promise<SystemInfo> {
  return invoke<SystemInfo>('get_system_info');
}

// ============================================================================
// 清理日志相关 API
// ============================================================================

/**
 * 清理日志条目输入
 */
export interface CleanupLogEntryInput {
  /** 清理模块分类 */
  category: string;
  /** 文件路径 */
  path: string;
  /** 文件大小（字节） */
  size: number;
  /** 是否成功 */
  success: boolean;
  /** 错误信息（可选） */
  error_message?: string;
}

/**
 * 清理历史摘要
 */
export interface CleanupHistorySummary {
    /** 日志文件名 */
  filename: string;
    /** 会话开始时间 */
  session_start: string;
  /** 会话结束时间 */
  session_end: string;
  /** 总文件数 */
  total_files: number;
    /** 成功数 */
  success_count: number;
    /** 失败数 */
  failed_count: number;
    /** 总释放空间（字节） */
  total_freed_bytes: number;
}

const APP_SETTINGS_STORAGE_KEY = 'feiyu-settings';
const DEFAULT_CLEANUP_LOG_RETENTION = 10;

function getCleanupLogRetentionSetting(): number {
  if (typeof window === 'undefined') {
    return DEFAULT_CLEANUP_LOG_RETENTION;
  }

  try {
    const raw = window.localStorage.getItem(APP_SETTINGS_STORAGE_KEY);
    if (!raw) return DEFAULT_CLEANUP_LOG_RETENTION;
    const parsed = JSON.parse(raw) as { cleanupLogRetention?: unknown };
    const count = Math.floor(Number(parsed.cleanupLogRetention) || DEFAULT_CLEANUP_LOG_RETENTION);
    // 前端读取本地设置时也做边界收敛，后端仍会二次校验，避免手动篡改 localStorage。
    return Math.min(100, Math.max(1, count));
  } catch {
    return DEFAULT_CLEANUP_LOG_RETENTION;
  }
}

/**
  * 记录清理操作到日志文件
 * @param entries 清理记录数组
 */
export async function recordCleanupAction(entries: CleanupLogEntryInput[]): Promise<string> {
  return invoke<string>('record_cleanup_action', {
    entries,
    maxLogFiles: getCleanupLogRetentionSetting(),
  });
}

/**
  * 打开日志文件夹 */
export async function openLogsFolder(): Promise<void> {
  return invoke<void>('open_logs_folder');
}

// ============================================================================
// 大目录分析相关 API
// ============================================================================

/**
  * 大目录条目信息 */
export interface HotspotEntry {
    /** 文件夹完整路径 */
  path: string;
    /** 文件夹名称 */
  name: string;
    /** 总大小（字节） */
  total_size: number;
  /** 文件数量 */
  file_count: number;
    /** 最后修改时间（Unix 时间戳，毫秒） */
  last_modified: number;
  /** 父目录类型（Local/Roaming/LocalLow/System/Program 等） */
  parent_type: string;
    /** 是否为缓存目录 */
  is_cache: boolean;
    /** 是否为程序目录 */
  is_program: boolean;
    /** 是否可安全清理（深度扫描模式下强制为 false） */
  is_safe_to_clean: boolean;
  /** 是否为系统保护目录（黑名单目录） */
  is_protected: boolean;
    /** 子目录列表（智能下钻：当目录 >5GB 且 >1000 文件时，展示前 3 个最大子目录） */
  children: HotspotEntry[];
    /** 当前目录的下钻深度（0 = 顶级目录） */
  depth: number;
}

/**
  * 大目录扫描结果 */
export interface HotspotScanResult {
    /** 大目录列表（已按大小降序排列） */
  entries: HotspotEntry[];
    /** 扫描的总文件夹数 */
  total_folders_scanned: number;
  /** 扫描耗时（毫秒） */
  scan_duration_ms: number;
    /** 扫描范围总大小（AppData 或 C 盘总计） */
  scanned_total_size: number;
    /** 是否为深度扫描模式 */
  is_full_scan: boolean;
}

/**
  * 扫描进度事件（仅深扫描时推送） */
export interface HotspotScanProgress {
    /** 当前正在扫描的目录 */
  current_dir: string;
  /** 已扫描的文件夹数 */
  scanned_dirs: number;
    /** 发现的大目录数（≥100MB） */
  found_entries: number;
    /** 已扫描范围的总大小（字节） */
  total_size: number;
    /** 一级目录总数（用于进度百分比） */
  total_first_level_dirs: number;
    /** 已完成的一级目录数（用于精确进度百分比） */
  completed_roots: number;
  /** 当前扫描后端：mft / walkdir */
  backend?: string;
  /** 当前阶段：mft / index / metadata / aggregate / result / walkdir */
  stage?: string;
  /** 当前阶段说明，用于前端展示瓶颈 */
  message?: string;
  /** 扫描总耗时，单位毫秒 */
  elapsed_ms?: number;
  /** 当前阶段耗时，单位毫秒 */
  stage_elapsed_ms?: number;
  /** 当前阶段的关键数字（分段/读盘/解析、目录数、回退 stat 数…），用于定位瓶颈 */
  detail?: string;
}

/**
 * 目录清理结果
 */
export interface CleanupDirectoryResult {
    /** 成功删除的文件/目录数 */
  deleted_count: number;
    /** 删除失败的数量 */
  failed_count: number;
    /** 释放的空间大小（字节） */
  freed_size: number;
  /** 错误信息列表 */
  errors: string[];
}

// ============================================================================
// 右键菜单清理相关 API
// ============================================================================

/** 单个右键菜单条目 */
export interface ContextMenuEntry {
    /** 唯一 ID（reg_root + "||" + reg_subpath） */
  id: string;
  /** 菜单显示名称（已解析 MUIVerb 间接字符串） */
  display_name: string;
  /** 注册表子键名 */
  key_name: string;
    /** 完整注册表路径（用于 UI 展示） */
  registry_path: string;
  /** 注册表根 ("HKCU" | "HKLM") */
  reg_root: 'HKCU' | 'HKLM';
  /** 相对于根的子路径 */
  reg_subpath: string;
    /** 作用范围（"任意文件", "文件夹", "桌面背景", "磁盘驱动器", "库文件夹"） */
  scope: string;
    /** 图标路径（原始值，可能含 ,index 后缀） */
  icon_path: string | null;
    /** 原始命令字符串 */
  command: string | null;
    /** 从命令中提取的 exe 路径 */
  exe_path: string | null;
    /** exe 文件是否存在于磁盘 */
  exe_exists: boolean;
    /** 是否需要管理员权限才能删除 */
  needs_admin: boolean;
    /** 是否为系统保护条目（不可选中删除） */
  is_system_protected: boolean;
    /** 风险等级（"safe" | "caution" | "danger"） */
  risk_level: string;
}

/** 右键菜单扫描结果 */
export interface ContextMenuScanResult {
    /** 所有扫描到的条目 */
  entries: ContextMenuEntry[];
  /** 其中无效（exe 不存在）的条目数 */
  invalid_count: number;
  /** 扫描耗时（毫秒） */
  scan_duration_ms: number;
}

/** 右键菜单条目删除请求 */
export interface ContextMenuDeleteRequest {
  /** 条目唯一 ID */
  id: string;
  /** 注册表根 */
  reg_root: 'HKCU' | 'HKLM';
  /** 相对于根的子路径 */
  reg_subpath: string;
}

  /** 单个条目的删除详情 */
export interface ContextMenuDeleteDetail {
  /** 条目 ID */
  id: string;
  /** 是否成功 */
  success: boolean;
  /** 失败原因 */
  error: string | null;
}

/** 右键菜单删除结果 */
export interface ContextMenuDeleteResult {
  /** 成功删除的条目数 */
  deleted_count: number;
  /** 删除失败的条目数 */
  failed_count: number;
    /** 每个条目的详细结果 */
  details: ContextMenuDeleteDetail[];
}

// ============================================================================
// 多盘全盘变化分析 API
// ============================================================================

/** 全盘变化条目 */
export interface DiskGrowthDetailEntry {
  /** 发生变化的直接子目录路径 */
  path: string;
  /** 子目录名称，用于弹窗列表展示 */
  name: string;
  /** 上次快照大小 */
  old_size: number;
  /** 本次快照大小 */
  new_size: number;
  /** 与上次快照相比的变化量，正数为新增，负数为减少 */
  diff: number;
  /** 该目录子树内最新文件修改时间，Unix 秒；旧快照缺失时为 0 */
  modified: number;
  /** 明细变化级别 */
  level: 'significant' | 'fast' | 'minor' | 'stable' | 'decreased' | 'new';
}

export interface DiskGrowthFileDetailEntry {
  /** 发生变化的文件路径 */
  path: string;
  /** 文件名，用于弹窗列表展示 */
  name: string;
  /** 上次快照大小 */
  old_size: number;
  /** 本次快照大小 */
  new_size: number;
  /** 与上次快照相比的变化量，正数为新增，负数为减少 */
  diff: number;
  /** 文件最后修改时间，Unix 秒；旧快照缺失时为 0 */
  modified: number;
  /** 文件变化级别 */
  level: 'significant' | 'fast' | 'minor' | 'stable' | 'decreased' | 'new';
}

export interface DiskGrowthFileDetailsResponse {
  /** 查询目录 */
  path: string;
  /** 上次扫描时间 */
  previous_scan_time: string;
  /** 本次扫描时间 */
  current_scan_time: string;
  /** 文件级变化明细 */
  entries: DiskGrowthFileDetailEntry[];
  /** 实际变化文件数量 */
  total_changed_files: number;
  /** 本次返回文件数量 */
  returned_files: number;
  /** 分页偏移 */
  offset: number;
  /** 是否还有更多文件 */
  has_more: boolean;
}

export interface DiskGrowthDirectoryDetailsResponse {
  /** 查询目录 */
  path: string;
  /** 上次扫描时间 */
  previous_scan_time: string;
  /** 本次扫描时间 */
  current_scan_time: string;
  /** 目录级变化明细 */
  entries: DiskGrowthDetailEntry[];
  /** 实际变化目录数量 */
  total_changed_dirs: number;
  /** 本次返回目录数量 */
  returned_dirs: number;
  /** 分页偏移 */
  offset: number;
  /** 是否还有更多目录 */
  has_more: boolean;
}

export interface DiskGrowthEntry {
  /** 目录路径 */
  path: string;
  /** 上次快照大小，首次出现时为 0 */
  old_size: number;
  /** 本次快照大小 */
  new_size: number;
  /** 与上次快照相比的变化量，正数为新增，负数为减少 */
  diff: number;
  /** 该目录子树内最新文件修改时间，Unix 秒；旧快照缺失时为 0 */
  modified: number;
  /** 相对上次快照的变化百分比 */
  diff_percent: number;
  /** 用于前端提示强弱，避免把小波动渲染成高风险 */
  level: 'significant' | 'fast' | 'minor' | 'stable' | 'decreased' | 'new';
  /** 后端根据路径和变化方向生成的说明 */
  explanation: string;
  /** 排查建议，不代表该目录可以直接清理 */
  suggestion: string;
  /** 该目录下一级子目录的变化明细，后端默认最多返回 50 条 */
  details: DiskGrowthDetailEntry[];
}

/** HTML 导出用的多级目录变化树，最多由后端返回三级子目录。 */
export interface DiskGrowthExportNode {
  path: string;
  name: string;
  old_size: number;
  new_size: number;
  diff: number;
  modified: number;
  level: 'significant' | 'fast' | 'minor' | 'stable' | 'decreased' | 'new';
  children: DiskGrowthExportNode[];
}

/** HTML 导出目录树响应，明确告知是否触发了极端数据量保护上限。 */
export interface DiskGrowthExportTreeResponse {
  nodes: DiskGrowthExportNode[];
  total_nodes: number;
  truncated: boolean;
}

/** 全盘变化报告 */
export interface DiskGrowthReport {
  /** 变化目录按绝对变化量排序，后端最多返回 300 项 */
  entries: DiskGrowthEntry[];
  /** 所选磁盘净变化量，正数为新增，负数为减少 */
  total_growth: number;
  /** 显著增长目录数量 */
  significant_count: number;
  /** 快速增长目录数量 */
  fast_count: number;
  /** 新增目录数量 */
  new_count: number;
  /** 减少目录数量 */
  decreased_count: number;
  /** 两次快照的时间跨度 */
  time_span: string;
  /** 用户可读的变化摘要 */
  summary: string;
}

/** 全盘目录分析条目 */
export interface DiskGrowthAnalyzeEntry {
  /** 目录路径 */
  path: string;
  /** 当前目录聚合大小 */
  size: number;
  /** 全盘扫描聚合深度 */
  depth?: number;
  /** 目录分类，仅用于帮助用户定位来源 */
  category: string;
  /** 该目录子树内最新文件修改时间，Unix 秒；旧快照缺失时为 0 */
  modified: number;
  /** 变化或占用原因说明 */
  reason: string;
  /** 排查建议，不承诺可删除 */
  suggestion: string;
  /** 兼容 ModuleCard 行组件的展示字段，全盘分析不做风险判定 */
  risk?: 'safe' | 'warning' | 'dangerous';
  /** 兼容旧行数据结构，全盘分析不提供清理动作 */
  action?: 'delete' | 'suggest' | 'ignore' | 'protect';
  /** 全盘分析不匹配清理规则，保留空值便于旧展示逻辑复用 */
  matched_rule_id?: string | null;
  /** 全盘分析暂无规则标签 */
  tags?: string[];
}

/** 全盘目录分析结果 */
export interface DiskGrowthAnalyzeResult {
  /** 变化目录；首次扫描时回退为当前占用较大的目录 */
  entries: DiskGrowthAnalyzeEntry[];
  /** 本次变化绝对值 */
  changed_size: number;
  /** 本次新增空间 */
  increased_size: number;
  /** 本次减少空间 */
  decreased_size: number;
}

/** 所选磁盘全盘变化扫描响应 */
export interface DiskGrowthScanResponse {
  /** 本次扫描的磁盘盘符 */
  drive_letter: string;
  /** 本次通过 MFT 聚合到的所选磁盘文件总大小 */
  total_size: number;
  /** 本次成功读取大小的文件数量 */
  total_files_scanned: number;
  /** 扫描耗时，单位毫秒 */
  scan_duration_ms: number;
  /** 扫描根路径 */
  root_path: string;
  /** 上一次快照时间，首次扫描时为空 */
  previous_scan_time?: string | null;
  /** 本次快照时间 */
  current_scan_time: string;
  /** 扫描后端，当前应为 mft */
  backend: string;
  /** 后端各阶段耗时，用于判断性能瓶颈 */
  phase_durations: DiskGrowthPhaseDuration[];
  /** 直接从 MFT FILE record 解析到大小的文件数量 */
  mft_size_count: number;
  /** MFT 大小解析失败后回退 metadata 的文件数量 */
  metadata_fallback_count: number;
  /** $MFT 的 data run 段数 */
  mft_fragments?: number;
  /** 读 $MFT 等磁盘的时间 */
  mft_io_ms?: number;
  /** 解析 $MFT 记录的时间 */
  mft_parse_ms?: number;
  /** 分析结果 */
  analyze: DiskGrowthAnalyzeResult;
  /** 与上次快照相比的变化报告 */
  growth: DiskGrowthReport;
}

/** 后端扫描阶段耗时 */
export interface DiskGrowthPhaseDuration {
  /** 阶段标识：mft/path/metadata/aggregate */
  stage: string;
  /** 阶段耗时，单位毫秒 */
  duration_ms: number;
}

/** 后端扫描阶段进度事件 */
export interface DiskGrowthScanProgress {
  /** 阶段标识：mft/path/metadata/aggregate */
  stage: string;
  /** 当前阶段说明 */
  message: string;
  /** 已处理数量 */
  processed: number;
  /** 总数量，无法预估时为空 */
  total?: number | null;
  /** 扫描总已用时，单位毫秒 */
  elapsed_ms: number;
}
// ============================================================================
// AI资产分析 API
// ============================================================================

/** AI资产中的单个模型或缓存条目 */
export interface AiModelItem {
  name: string;
  size: number;
  path: string;
}

/** 按平台或深度发现来源聚合后的 AI资产来源 */
export interface AiAssetSource {
  name: string;
  path: string;
  total_size: number;
  model_count: number;
  models: AiModelItem[];
}

/** AI资产扫描结果，前端基于它派生首页洞察和列表 */
export interface AiModelScanResult {
  total_size: number;
  total_model_count: number;
  source_count: number;
  sources: AiAssetSource[];
  warnings: string[];
  scan_duration_ms: number;
  discovery_mode: 'quick' | 'deep';
  phase_durations: AiModelPhaseDuration[];
}

/** AI模型空间扫描阶段耗时，用于解释 MFT 兜底瓶颈 */
export interface AiModelPhaseDuration {
  stage: string;
  label: string;
  duration_ms: number;
}

/** AI模型空间扫描实时阶段反馈 */
export interface AiModelScanProgress {
  stage: string;
  message: string;
  elapsed_ms: number;
  stage_elapsed_ms: number;
  /** 当前阶段涉及的盘符（MFT 阶段才有），用于阶段文案插值 */
  drive_label?: string | null;
}

// ============================================================================
// 外壳图标清理 API
// ============================================================================

export interface ShellIconInfo {
  entryKind: 'myComputer' | 'navigationPane' | string;
  clsid: string;
  name: string;
  applicationName?: string | null;
  regPath: string;
  hive: string;
  registryView: string;
  sourcePath?: string | null;
  riskLevel: 'safe' | 'protected' | 'unknown' | 'locked' | string;
  riskReason: string;
  isSystemProtected: boolean;
  isLocked: boolean;
}

export interface ShellIconTarget {
  clsid: string;
  hive: string;
  registryView: string;
  entryKind: 'myComputer' | 'navigationPane';
}

export interface ShellIconOperationResult {
  success: boolean;
  message: string;
  backupPath?: string | null;
  needsExplorerRefresh: boolean;
}

// ============================================================================
// 数据目录管理 API
// ============================================================================

/**
  * 设置数据目录并迁移已有数据
 * @param path 新的数据目录路径
 */
export async function setDataDirectory(path: string): Promise<string> {
  return invoke<string>('set_data_directory', { path });
}

export interface ClearableDataItem {
  id: string;
  label: string;
  description: string;
  path: string;
  item_type: 'file' | 'directory';
  exists: boolean;
  file_count: number;
  size: number;
  warning?: string | null;
}

export interface ClearLocalDataResult {
  deleted_files: number;
  freed_bytes: number;
  /** 成功清理的项数 */
  cleared_items: number;
  /**
   * 清理失败的项。
   *
   * 单项失败不会中断整批：其余项照常清理，这里只带回失败的那几项，
   * 界面据此提示「哪一项没删掉、为什么」。
   */
  failed_items: ClearLocalDataFailure[];
}

/** 单个清理项的失败原因 */
export interface ClearLocalDataFailure {
  /** 清理项标识 */
  item: string;
  /** 失败原因（可直接展示） */
  reason: string;
}

export async function listClearableDataItems(): Promise<ClearableDataItem[]> {
  return invoke<ClearableDataItem[]>('list_clearable_data_items');
}

export async function clearSelectedLocalData(itemIds: string[]): Promise<ClearLocalDataResult> {
  return invoke<ClearLocalDataResult>('clear_selected_local_data', { itemIds });
}

/**
  * 打开系统文件夹选择对话框
 * @returns 用户选择的文件夹路径，取消则返回 null
 */
export async function pickFolderDialog(): Promise<string | null> {
  return invoke<string | null>('pick_folder_dialog');
}

// ============================================================================
// 搬家：文件 / 缓存跨盘搬迁
// ----------------------------------------------------------------------------
// 把用户自己的文件（文档 / 照片 / 视频）或软件缓存从一个盘搬到另一个盘，
// 搬完原位置腾出空间；缓存类还要在原位置建联接，让软件仍能从原路径找到它。
// 类型契约由 Rust 侧定义，这里只做透传封装，字段名必须与 Rust 序列化结果一致。
// ============================================================================

/** 可搬文件分类：文档 / 照片 / 视频 */
export type MovableKind = 'document' | 'photo' | 'video';

/** 单个可搬文件 */
export interface MovableFile {
  /** 文件完整路径 */
  path: string;
  /** 文件大小（字节） */
  size: number;
  /** 最后修改时间（Unix 秒） */
  modified: number;
  /** 分类 */
  kind: MovableKind;
  /** 扩展名（含点，如 ".mp4"） */
  ext: string;
  /** 风险等级（数字，1 低 5 高） */
  risk_level: number;
}

/** 某一分类的汇总 */
export interface MovableKindSummary {
  kind: MovableKind;
  /** 该分类文件数 */
  files: number;
  /** 该分类总大小（字节） */
  size: number;
}

/** 可搬文件扫描结果 */
export interface MovableScanResult {
  files: MovableFile[];
  total_files: number;
  total_size: number;
  /** 按分类的汇总 */
  by_kind: MovableKindSummary[];
  scanned_dirs: number;
  elapsed_ms: number;
  /** 因为有程序在用而整支跳过的目录数（游戏库、程序安装目录、素材目录） */
  protected_dirs?: number;
  /** 被跳过的目录明细，最多 200 条。展开「看看是哪些」时直接显示这份。 */
  protected_items?: ProtectedRoot[];
}

/** 因为有程序在用，一律不搬的目录 */
export interface ProtectedRoot {
  path: string;
  /** 为什么保护它，例如「Steam 游戏库」「注册表登记的安装目录」 */
  reason: string;
}

/** 搬文件请求 */
export interface MoveRequest {
  /** 要搬走的文件完整路径列表 */
  paths: string[];
  /** 目标盘符，如 "D:" */
  target_drive: string;
}

/** 单个搬移失败项 */
export interface MoveFailure {
  path: string;
  reason: string;
}

/** 搬文件结果 */
export interface MoveResult {
  /** 成功搬走的原路径 */
  moved: string[];
  failed: MoveFailure[];
  moved_size: number;
  elapsed_ms: number;
  /** 用户中途点了停止。没轮到的文件都还在原处。 */
  cancelled?: boolean;
}

/** 可搬缓存目录目标 */
export interface CacheTarget {
  id: string;
  /** 给用户看的名字，如「Edge 浏览器缓存」 */
  label: string;
  /** 缓存目录完整路径 */
  path: string;
  size: number;
  file_count: number;
  /** 需要先关掉的进程 exe 名 */
  process_names: string[];
  /** 现在是否有进程在跑 */
  running: boolean;
  /** 之前已经搬走过（原位置现在是个联接）。这些项仍会列出，好让用户能搬回来。 */
  already_moved: boolean;
  /** 已搬走时联接指向的新位置，否则为空 */
  link_target: string;
  /** 联接还在，但它指向的那份缓存已经没了（用户自己去新盘删的） */
  link_broken: boolean;
}

/** 单个缓存搬移失败 / 跳过项 */
export interface CacheMoveFailure {
  id: string;
  label: string;
  reason: string;
}

/** 搬缓存结果 */
export interface CacheMoveResult {
  /** 成功搬走的 cache id */
  moved: string[];
  skipped: CacheMoveFailure[];
  failed: CacheMoveFailure[];
  moved_size: number;
  elapsed_ms: number;
}

export async function scanMovableFiles(driveLetter: string, kinds: MovableKind[]): Promise<MovableScanResult> {
  return invoke<MovableScanResult>('scan_movable_files', { driveLetter, kinds });
}

export async function moveFiles(request: MoveRequest): Promise<MoveResult> {
  return invoke<MoveResult>('move_files', { request });
}

/** 中途停止搬文件。正在复制的那个会写完再停，不会留下半个文件。 */
export async function cancelMoveFiles(): Promise<void> {
  return invoke<void>('cancel_move_files');
}

/** 列出因为有程序在用而一律不搬的目录。 */
export async function listProtectedRoots(): Promise<ProtectedRoot[]> {
  return invoke<ProtectedRoot[]>('list_protected_roots');
}

export async function listMovableCaches(): Promise<CacheTarget[]> {
  return invoke<CacheTarget[]>('list_movable_caches');
}

export async function moveCacheDirs(ids: string[], targetDrive: string): Promise<CacheMoveResult> {
  return invoke<CacheMoveResult>('move_cache_dirs', { ids, targetDrive });
}

/** 可连索引一起搬走的软件数据目录 */
export interface AppDataTarget {
  id: string;
  /** 给用户看的名字，如「QQ 聊天数据（2867496077）」 */
  label: string;
  /** 数据目录完整路径 */
  path: string;
  size: number;
  file_count: number;
  /** 需要先关掉的进程 exe 名 */
  process_names: string[];
  /** 现在是否有相关进程在跑 */
  running: boolean;
  /** 已经搬到别的盘了（本身是联接），只能搬回 */
  already_moved: boolean;
  /** 搬回来时用：联接实际指向哪个目录 */
  link_target: string;
  /** 联接还在，但它指向的那份数据已经没了（用户自己去新盘删的） */
  link_broken: boolean;
  /** 为什么把它列为一条数据目录 */
  reason: string;
}

/** 单条数据目录搬移失败 */
export interface AppDataFailure {
  id: string;
  label: string;
  reason: string;
}

/** 搬数据目录结果 */
export interface AppDataMoveResult {
  moved: string[];
  failed: AppDataFailure[];
  moved_size: number;
  elapsed_ms: number;
}

/** 列出可以连索引一起搬走的软件数据目录。 */
export async function listAppDataDirs(): Promise<AppDataTarget[]> {
  return invoke<AppDataTarget[]>('list_app_data_dirs');
}

/** 把数据目录整块搬到目标盘，原位置留联接，软件照旧能用。 */
export async function moveAppDataDirs(ids: string[], targetDrive: string): Promise<AppDataMoveResult> {
  return invoke<AppDataMoveResult>('move_app_data_dirs', { ids, targetDrive });
}

/** 把搬走的数据目录搬回原位置。 */
export async function restoreAppDataDir(id: string): Promise<number> {
  return invoke<number>('restore_app_data_dir', { id });
}

/** 一条已经搬走、可以撤回的记录 */
export interface MovedItem {
  /** 撤回时回传给后端的 id */
  id: string;
  /** cache / appdata / file / unit，决定走哪条撤回路径 */
  kind: 'cache' | 'appdata' | 'file' | 'unit';
  label: string;
  path: string;
  /** 联接指向的新位置 */
  target: string;
  size: number;
}

/** 单条撤回失败原因 */
export interface RevertFailure {
  id: string;
  label: string;
  reason: string;
}

/** 一键撤回的结果 */
export interface RevertResult {
  restored: string[];
  failed: RevertFailure[];
  restored_size: number;
  elapsed_ms: number;
}

/** 列出所有已经搬走、还能撤回的项 */
export async function listMovedItems(): Promise<MovedItem[]> {
  return invoke<MovedItem[]>('list_moved_items');
}

/** 搬回一个缓存目录 */
export async function restoreCacheDir(id: string): Promise<number> {
  return invoke<number>('restore_cache_dir', { id });
}

/** 一键把搬走的东西全部放回原位置 */
export async function restoreAllMoved(): Promise<RevertResult> {
  return invoke<RevertResult>('restore_all_moved');
}

/** 一条「搬文件」留下的搬家记录。搬文件原位置不留联接，只能靠这份账本反推。 */
export interface FileMoveRecord {
  id: string;
  /** 文件原来的位置 */
  source: string;
  /** 现在躺在哪 */
  target: string;
  size: number;
  /** 搬走的时间戳（毫秒） */
  moved_at_ms: number;
}

/** 列出「搬文件」搬走的文件，最近搬的在前面 */
export async function listMovedFiles(): Promise<FileMoveRecord[]> {
  return invoke<FileMoveRecord[]>('list_moved_files');
}

/** 把一个「搬文件」搬走的文件放回原处 */
export async function restoreMovedFile(id: string): Promise<number> {
  return invoke<number>('restore_moved_file', { id });
}
