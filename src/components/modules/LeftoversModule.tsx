// ============================================================================
// 残留&缓存扫描模块（原名「卸载残留」，支持模拟器、残留驱动深度检测）
// 扫描 AppData 和 ProgramData 中已卸载软件遗留的孤立文件夹
// ============================================================================

import { useState, useCallback, useMemo, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { createPortal } from 'react-dom';
import { Package, Loader2, Trash2, FolderOpen, Search, AlertTriangle, CheckCircle2, Smartphone, HardDrive, ChevronDown, ChevronUp, XCircle } from 'lucide-react';
import { ModuleCard } from '../ModuleCard';
import { ModuleOperationToolbar } from '../ModuleOperationToolbar';
import { ModuleScanProgress } from '../ModuleScanProgress';
import { ModuleDeleteProgress } from '../ModuleDeleteProgress';
import { ModuleStatStrip } from '../ModuleStatStrip';
import { SelectCheckbox } from '../ui/SelectCheckbox';
import { ConfirmDialog } from '../ConfirmDialog';
import { EmptyState } from '../EmptyState';
import { useToast } from '../Toast';
import { useModuleDashboard } from '../../contexts/DashboardContext';
import {
  scanUninstallLeftovers,
  deleteLeftoverFolders,
  deleteLeftoversPermanent,
  openInFolder,
  recordCleanupAction,
  type LeftoverScanResult,
  type LeftoverEntry,
  type PermanentDeleteResult,
  type CleanupLogEntryInput,
  getSafetyCheckMessage,
} from '../../api/commands';
import { formatSize } from '../../utils/format';
import { openSearchUrl } from '../../utils/searchEngine';
import { shouldSkipInactivePageRender, type ModuleRenderProps } from './moduleProps';

// ============================================================================
// 组件实现
// ============================================================================

/**
 * 删除类提示的停留时长。
 *
 * toast 默认 4 秒，但删除失败/被跳过的提示往往带一串补救办法
 * （「2 个文件夹里有程序文件，请改用深度清理…」），4 秒读不完就消失，
 * 用户只看到"闪了一下"，等于没提示。多给 3 秒。
 */
const DELETE_TOAST_DURATION_MS = 7000;

export function LeftoversModule({ layoutMode = 'cards', isPageActive = true }: ModuleRenderProps) {
  const { t: navT } = useTranslation('nav');
  const { t } = useTranslation('common');
  const { t: moduleT } = useTranslation('modules');
  const { moduleState, expandedModule, setExpandedModule, updateModuleState, triggerHealthRefresh, oneClickScanTrigger } = useModuleDashboard('leftovers');
  const { showToast } = useToast();

  const lastScanTriggerRef = useRef(0);

  // 本地状态
  const [scanResult, setScanResult] = useState<LeftoverScanResult | null>(null);
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(new Set());
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false);
  const [isDeleting, setIsDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [deleteErrors, setDeleteErrors] = useState<string[]>([]); // 详细错误列表
  /**
   * 与 `deleteErrors` **逐条对应**的路径（后端保证 `errors` 和 `failed_paths` 下标一致）。
   *
   * 不解析错误文本里的路径：那串中文说明随时会改，靠字符串反解迟早错位；
   * 有这一份独立数组，才能在每条错误旁边挂「打开目录」按钮。
   */
  const [deleteFailedPaths, setDeleteFailedPaths] = useState<string[]>([]);
  const [showErrorDetails, setShowErrorDetails] = useState(false); // 是否显示错误详情

  // 深度清理（永久删除）相关状态
  const [showDeepCleanWarning, setShowDeepCleanWarning] = useState(false); // 首次深度清理警告
  const [showDeepCleanConfirm, setShowDeepCleanConfirm] = useState(false); // 深度清理确认
  const [deepCleanResult, setDeepCleanResult] = useState<PermanentDeleteResult | null>(null); // 深度清理结果
  const [showDeepCleanResult, setShowDeepCleanResult] = useState(false); // 显示深度清理结果

  // 动画状态 - 深度清理警告弹窗
  const [isWarningVisible, setIsWarningVisible] = useState(false);
  const [isWarningAnimating, setIsWarningAnimating] = useState(false);
  const warningEnteredRef = useRef(false);
  if (isWarningVisible) warningEnteredRef.current = true;
  useEffect(() => {
    if (showDeepCleanWarning) {
      setIsWarningAnimating(true);
      setIsWarningVisible(true);
    } else {
      setIsWarningVisible(false);
      const timer = setTimeout(() => setIsWarningAnimating(false), 200);
      return () => clearTimeout(timer);
    }
  }, [showDeepCleanWarning]);

  // 动画状态 - 深度清理结果弹窗
  const [isResultVisible, setIsResultVisible] = useState(false);
  const [isResultAnimating, setIsResultAnimating] = useState(false);
  const resultEnteredRef = useRef(false);
  if (isResultVisible) resultEnteredRef.current = true;
  useEffect(() => {
    if (showDeepCleanResult && deepCleanResult) {
      setIsResultAnimating(true);
      setIsResultVisible(true);
    } else {
      setIsResultVisible(false);
      const timer = setTimeout(() => setIsResultAnimating(false), 200);
      return () => clearTimeout(timer);
    }
  }, [showDeepCleanResult, deepCleanResult]);

  // 计算选中大小
  const selectedSize = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers
      .filter(l => selectedPaths.has(l.path))
      .reduce((sum, l) => sum + l.size, 0);
  }, [scanResult, selectedPaths]);

  /**
   * 一键搜索：把完整路径交给默认搜索引擎，让用户自己确认这个目录的用途。
   * 与大文件清理、磁盘变化分析保持同一套交互（`openSearchUrl` + 失败提示）。
   * 问句里必须带完整路径 —— 用户要确认的是"这一串目录能不能删"，不是目录名。
   */
  const handleSearchLeftover = useCallback(async (path: string) => {
    try {
      await openSearchUrl(moduleT('leftovers.searchQuery', { path }));
    } catch (error) {
      console.error('搜索残留目录用途失败:', error);
      showToast({
        type: 'error',
        title: t('openSearchFailed'),
        description: String(error),
      });
    }
  }, [moduleT, showToast, t]);

  // 开始扫描
  const handleScan = useCallback(async () => {
    updateModuleState('leftovers', { status: 'scanning', error: null });
    setScanResult(null);
    setSelectedPaths(new Set());
    setDeleteError(null);
    setDeleteErrors([]);
    setDeleteFailedPaths([]);
    setShowErrorDetails(false);

    try {
      const result = await scanUninstallLeftovers();
      setScanResult(result);

      // 这类判定属于事后推断，即使高置信也可能误伤仍在使用的数据，因此首版结果全部交给用户主动确认。
      setSelectedPaths(new Set());

      updateModuleState('leftovers', {
        status: 'done',
        fileCount: result.leftovers.length,
        totalSize: result.total_size,
      });

      setExpandedModule('leftovers');
    } catch (err) {
      console.error('残留&缓存扫描失败:', err);
      updateModuleState('leftovers', { status: 'error', error: String(err) });
    }
  }, [updateModuleState, setExpandedModule]);

  // 监听一键扫描触发器
  useEffect(() => {
    if (oneClickScanTrigger > 0 && oneClickScanTrigger !== lastScanTriggerRef.current) {
      lastScanTriggerRef.current = oneClickScanTrigger;
      handleScan();
    }
  }, [oneClickScanTrigger, handleScan]);

  // 执行删除
  /**
   * 把成功删除的路径从列表和勾选里摘掉，并同步模块卡片上的统计。
   *
   * 普通删除和深度清理都要做这件事。抽一处是为了不让两份过滤逻辑漂移 ——
   * 漏改其中一份，就会出现"已经删了、列表里还勾着"。
   */
  const applyDeletedPaths = useCallback(
    (deletedPaths: string[]) => {
      if (!scanResult || deletedPaths.length === 0) return;
      const removed = new Set(deletedPaths);
      const remaining = scanResult.leftovers.filter((item) => !removed.has(item.path));
      const totalSize = remaining.reduce((sum, item) => sum + item.size, 0);
      setScanResult({ ...scanResult, leftovers: remaining, total_size: totalSize });
      setSelectedPaths((current) => new Set(Array.from(current).filter((path) => !removed.has(path))));
      updateModuleState('leftovers', { fileCount: remaining.length, totalSize });
    },
    [scanResult, updateModuleState],
  );

  const handleDelete = useCallback(async () => {
    if (selectedPaths.size === 0) return;

    setIsDeleting(true);
    setDeleteError(null);
    setDeleteErrors([]);
    setDeleteFailedPaths([]);
    setShowErrorDetails(false);

    try {
      const paths = Array.from(selectedPaths);
      const result = await deleteLeftoverFolders(paths);

      // 记录清理日志（所有操作都记录）
      const failedPathSet = new Set(result.failed_paths || []);
      const logEntries: CleanupLogEntryInput[] = paths.map((path) => {
        const entry = scanResult?.leftovers.find((l) => l.path === path);
        const errorIndex = result.failed_paths?.indexOf(path);
        return {
          // 写进清理日志的分类名，会显示在日志列表里，必须和模块名一致
          category: '残留&缓存',
          path,
          size: entry?.size || 0,
          success: !failedPathSet.has(path),
          error_message: errorIndex !== undefined && errorIndex >= 0 ? result.errors[errorIndex] : undefined,
        };
      });
      recordCleanupAction(logEntries).catch((err) => {
        console.warn('记录清理日志失败:', err);
      });

      if (result.errors.length > 0) {
        const skippedMsg = result.skipped_executables?.length
          ? moduleT('leftoversExtra.skippedExecutables', { count: result.skipped_executables.length })
          : '';
        setDeleteError(moduleT('leftoversExtra.deleteErrorSummary', { count: result.errors.length, skipped: skippedMsg }));
        setDeleteErrors(result.errors);
        // 后端保证 errors 与 failed_paths 下标一致，直接按位取，
        // 不去解析错误文本里的路径（那串中文随时会改）。
        setDeleteFailedPaths(result.failed_paths ?? []);
      }

      // 一定要给一次性反馈：跳过项只体现在列表上方的提示条里，
      // 用户滚在列表中间时根本看不到，表现就是「点了清理什么都没发生」。
      // 普通删除现在走软件自带的回收区，后端把成功条数记在 moved_to_trash_* 里，
      // deleted_count 保持 0（那是「永久删掉」的口径）。只看 deleted_count 会报
      // 「一个文件夹都没删」，但东西其实已经进回收区了 —— 必须两个都算。
      const trashedCount = result.moved_to_trash_count ?? 0;
      const trashedSize = result.moved_to_trash_size ?? 0;
      const doneCount = result.deleted_count + trashedCount;
      const doneSize = result.deleted_size + trashedSize;

      if (doneCount === 0) {
        const skippedCount = result.skipped_executables?.length ?? 0;
        showToast({
          type: 'warning',
          title: moduleT('leftoversExtra.nothingDeleted'),
          description:
            skippedCount > 0
              ? moduleT('leftoversExtra.nothingDeletedSkipped', { count: skippedCount })
              : moduleT('leftoversExtra.nothingDeletedFailed', { count: result.failed_paths.length }),
          duration: DELETE_TOAST_DURATION_MS,
        });
      } else {
        showToast({
          type: 'success',
          title: moduleT('leftoversExtra.deleteSuccess', {
            count: doneCount,
            size: formatSize(doneSize),
          }),
          // 这些东西在回收区里，磁盘空间还没真正回来。
          // 不说这一句，用户会以为清理完就多出了那 6 GB。
          description: moduleT('leftoversExtra.deleteSuccessDesc'),
        });
      }

      // 从结果中移除已删除的项（保留失败和因可执行文件跳过的项）
      if (scanResult) {
        const skippedSet = new Set(result.skipped_executables || []);
        const remainingLeftovers = scanResult.leftovers.filter(
          l => !selectedPaths.has(l.path)
            || result.failed_paths.includes(l.path)
            || skippedSet.has(l.path)
        );
        const newTotalSize = remainingLeftovers.reduce((sum, l) => sum + l.size, 0);

        setScanResult({
          ...scanResult,
          leftovers: remainingLeftovers,
          total_size: newTotalSize,
        });

        // 更新选中状态（仅保留未成功删除的项）
        const newSelected = new Set(
          Array.from(selectedPaths).filter(
            p => result.failed_paths.includes(p) || skippedSet.has(p)
          )
        );
        setSelectedPaths(newSelected);

        updateModuleState('leftovers', {
          fileCount: remainingLeftovers.length,
          totalSize: newTotalSize,
        });
      }

      triggerHealthRefresh();
    } catch (err) {
      console.error('删除失败:', err);
      setDeleteError(String(err));
      setDeleteErrors([String(err)]);
      setDeleteFailedPaths([]);
      // 命令层直接抛错时，以前只有列表上方那条内联提示 —— 用户滚在列表中间看不到，
      // 表现成"点了没反应"。这里补一条 toast，和「被跳过」走同一套反馈。
      showToast({
        type: 'error',
        title: moduleT('leftovers.deleteFailed'),
        description: String(err),
        duration: DELETE_TOAST_DURATION_MS,
      });
    } finally {
      setIsDeleting(false);
      setShowDeleteConfirm(false);
    }
  }, [selectedPaths, scanResult, updateModuleState, triggerHealthRefresh, moduleT, showToast]);

  /**
   * 待强制删除的路径：来自深度清理结果里「需人工审核」那批。
   * 非空即代表二次确认弹窗要显示。
   */
  const [forceTargets, setForceTargets] = useState<string[]>([]);

  /**
   * 用户确认后的强制删除。
   *
   * 只放行「目录里含可执行文件」这一条检查，系统目录保护仍然生效 ——
   * 这正是「深度清理遇到带 exe 的目录就停住」的那个出口。
   */
  const handleForceDelete = useCallback(async () => {
    if (forceTargets.length === 0) return;
    const paths = forceTargets;
    setForceTargets([]);
    try {
      const result = await deleteLeftoversPermanent(paths, true);
      applyDeletedPaths(result.details.filter((item) => item.success).map((item) => item.path));
      setShowDeepCleanResult(false);
      if (result.success_count === 0) {
        showToast({
          type: 'error',
          title: moduleT('leftoversExtra.nothingDeleted'),
          description: result.details.find((item) => item.failure_reason)?.failure_reason ?? '',
          duration: DELETE_TOAST_DURATION_MS,
        });
      } else {
        showToast({
          type: 'success',
          title: moduleT('leftoversExtra.forceDeleted', {
            count: result.success_count,
            size: formatSize(result.freed_size),
          }),
        });
      }
    } catch (error) {
      showToast({
        type: 'error',
        title: moduleT('leftoversExtra.nothingDeleted'),
        description: String(error),
        duration: DELETE_TOAST_DURATION_MS,
      });
    }
  }, [forceTargets, applyDeletedPaths, moduleT, showToast]);

  // 深度清理（永久删除）- 首次点击显示警告
  const handleDeepCleanClick = useCallback(() => {
    if (selectedPaths.size === 0) return;
    // 首次深度清理显示警告弹窗
    setShowDeepCleanWarning(true);
  }, [selectedPaths]);

  // 确认深度清理警告后显示最终确认
  const handleDeepCleanWarningConfirm = useCallback(() => {
    setShowDeepCleanWarning(false);
    setShowDeepCleanConfirm(true);
  }, []);

  // 执行深度清理（永久删除）
  const handleDeepClean = useCallback(async () => {
    if (selectedPaths.size === 0) return;

    setIsDeleting(true);
    setDeleteError(null);
    setDeleteErrors([]);
    setDeleteFailedPaths([]);
    setShowErrorDetails(false);
    setShowDeepCleanConfirm(false);

    try {
      const paths = Array.from(selectedPaths);
      const result = await deleteLeftoversPermanent(paths);

      setDeepCleanResult(result);
      setShowDeepCleanResult(true);

      // 从列表与勾选里摘掉成功的：与普通删除共用同一段逻辑，避免两处过滤条件漂移
      applyDeletedPaths(
        result.details.filter((item) => item.success).map((item) => item.path),
      );

      // 显示错误信息
      if (result.failed_count > 0 || result.manual_review_count > 0) {
        const errorMessages: string[] = [];
        result.details.forEach(d => {
          if (!d.success && d.failure_reason) {
            errorMessages.push(`${d.path}: ${d.failure_reason}`);
          }
          if (d.needs_manual_review) {
            errorMessages.push(`${d.path}: ${getSafetyCheckMessage(d.safety_check)}`);
          }
        });
        if (errorMessages.length > 0) {
          setDeleteErrors(errorMessages);
        }
      }

      triggerHealthRefresh();
    } catch (err) {
      console.error('深度清理失败:', err);
      setDeleteError(String(err));
      setDeleteErrors([String(err)]);
      setDeleteFailedPaths([]);
      showToast({
        type: 'error',
        title: moduleT('leftovers.deleteFailed'),
        description: String(err),
        duration: DELETE_TOAST_DURATION_MS,
      });
    } finally {
      setIsDeleting(false);
    }
  }, [selectedPaths, applyDeletedPaths, triggerHealthRefresh, showToast, moduleT]);

  // 切换选择
  const toggleSelect = useCallback((path: string) => {
    setSelectedPaths(prev => {
      const next = new Set(prev);
      if (next.has(path)) {
        next.delete(path);
      } else {
        next.add(path);
      }
      return next;
    });
  }, []);

  /**
   * 全选/取消全选。
   *
   * 「拿不准」（detection_category === 'Suspicious'）这一档不参与全选。
   * 理由是页面提示条自己给的承诺：那一档"没法保证百分之百准，所以默认都不勾"。
   * 原来这里一个过滤都没有，一键「全选」会把它们连回收站一样的不可逆项一起勾上，
   * 用户只看到数字变大，看不到自己刚刚答应了什么。
   *
   * 不排除 UpdaterCache / CacheDir：那两档后果已知（更新器重下、程序自己重建），
   * 属于"有代价但可预期"，和"没法确定是不是残留"不是一回事。
   *
   * 跳过的项必须说出来。静默少勾和静默多勾同样糟 —— 用户会以为列表里没有那几项。
   */
  const toggleSelectAll = useCallback(() => {
    if (!scanResult) return;

    const selectable = scanResult.leftovers.filter(l => l.detection_category !== 'Suspicious');
    const selectablePaths = new Set(selectable.map(l => l.path));
    // 用"可选集合"判断是否已是全选态，否则永远进不了取消分支
    const allSelectableSelected = selectable.length > 0
      && selectable.every(l => selectedPaths.has(l.path));

    if (allSelectableSelected) {
      setSelectedPaths(new Set());
      return;
    }

    setSelectedPaths(selectablePaths);

    const skipped = scanResult.leftovers.filter(l => l.detection_category === 'Suspicious');
    if (skipped.length > 0) {
      showToast({
        type: 'info',
        title: moduleT('leftovers.selectAllSkippedTitle', { count: skipped.length }),
        description: moduleT('leftovers.selectAllSkippedDesc'),
      });
    }
  }, [scanResult, selectedPaths, showToast, moduleT]);

  // 选择全部可疑项
  const selectAllSuspicious = useCallback(() => {
    if (!scanResult) return;
    const suspicious = new Set(
      scanResult.leftovers
        .filter(l => l.detection_category === 'Suspicious')
        .map(l => l.path)
    );
    setSelectedPaths(suspicious);
  }, [scanResult]);

  // 获取来源显示名称
  const getSourceName = (source: LeftoverEntry['source']) => {
    switch (source) {
      case 'LocalAppData': return moduleT('leftovers.source.local');
      case 'RoamingAppData': return moduleT('leftovers.source.roaming');
      case 'LocalLowAppData': return moduleT('leftovers.source.localLow');
      case 'ProgramData': return moduleT('leftovers.source.programData');
      case 'VirtualDiskFile': return moduleT('leftovers.source.virtualDisk');
      default: return source;
    }
  };

  // 统计模拟器和虚拟磁盘残留数量
  const emulatorCount = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers.filter(l => l.is_emulator).length;
  }, [scanResult]);

  const virtualDiskCount = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers.filter(l => l.is_virtual_disk).length;
  }, [scanResult]);

  // 统计各置信度级别数量
  const highConfidenceCount = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers.filter(l => l.detection_category === 'HighConfidenceLeftover').length;
  }, [scanResult]);

  const suspiciousCount = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers.filter(l => l.detection_category === 'Suspicious').length;
  }, [scanResult]);

  /**
   * 参与「全选」的项数 = 总数 - 拿不准的项数。
   *
   * 单独算出来是给按钮文案用的：它是全选还是取消全选，要按"可全选的那批"
   * 是否已经全勾上判断。直接用 selectedPaths.size === leftovers.length
   * 会永远不成立（拿不准的永远不勾），按钮就卡在「全选」上。
   */
  const selectableCount = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers.filter(l => l.detection_category !== 'Suspicious').length;
  }, [scanResult]);

  /**
   * 更新器缓存条目数。
   *
   * 与其他两档的区别是"后果已知"：删了只会让更新器下次重新下载，
   * 不影响已安装的程序。所以它在提示条里单独显示、用信息色而不是警示色。
   */
  const updaterCacheCount = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers.filter(l => l.detection_category === 'UpdaterCache').length;
  }, [scanResult]);

  /**
   * 普通缓存/日志目录数。
   *
   * 和上面那个分开统计：删更新缓存要重新下载几百 MB，删这个是程序自己重建，
   * 用户对两者的容忍度完全不同，混在一个数字里没法判断。
   */
  const cacheDirCount = useMemo(() => {
    if (!scanResult) return 0;
    return scanResult.leftovers.filter(l => l.detection_category === 'CacheDir').length;
  }, [scanResult]);

  // 提示条里的分类摘要。写成数组而不是三个相邻的三元表达式：
  // 加一档就要重算一次"谁和谁之间要加分隔符"，那种写法第三次改就乱了。
  // 不套 useMemo：几个整数比较，比 memo 的依赖比较还便宜。
  const confidenceSummary = [
    updaterCacheCount > 0 && {
      label: moduleT('leftovers.updaterCache', { count: updaterCacheCount }),
      className: 'text-[var(--color-info)]',
    },
    cacheDirCount > 0 && {
      label: moduleT('leftovers.cacheDir', { count: cacheDirCount }),
      className: 'text-[var(--color-success)]',
    },
    highConfidenceCount > 0 && {
      label: moduleT('leftovers.highConfidence', { count: highConfidenceCount }),
      className: 'text-[var(--color-danger)]',
    },
    suspiciousCount > 0 && {
      label: moduleT('leftovers.suspicious', { count: suspiciousCount }),
      className: 'text-[var(--color-warning)]',
    },
  ].filter((item): item is { label: string; className: string } => Boolean(item));

  // 置信度分类标签
  const getCategoryLabel = (category: string) => {
    switch (category) {
      case 'HighConfidenceLeftover': return moduleT('leftovers.category.high_confidence');
      case 'Suspicious': return moduleT('leftovers.category.suspicious');
      case 'LikelyAppData': return moduleT('leftovers.category.possibly_in_use');
      case 'SystemShared': return moduleT('leftovers.category.system_shared');
      case 'UpdaterCache': return moduleT('leftovers.category.updater_cache');
      case 'CacheDir': return moduleT('leftovers.category.cache_dir');
      default: return category;
    }
  };

  /**
   * 分类标签的配色。
   *
   * 全部走主题变量（`--color-*` / `--brand-green`），**不要用 `dark:`**
   * ——本项目的 `dark:` 绑的是系统深浅色，不是应用主题。
   * 每个标签是"同色描边 + 15% 底色 + 同色文字"的胶囊，比原来只有淡底色更醒目：
   * 原来「更新缓存」用的 `--color-info` 根本没定义，标签拿到的是继承色，看着和普通文字一样。
   */
  const getCategoryColor = (category: string) => {
    switch (category) {
      case 'HighConfidenceLeftover':
        return 'border-[var(--color-danger)]/35 bg-[var(--color-danger)]/15 text-[var(--color-danger)]';
      case 'Suspicious':
        return 'border-[var(--color-warning)]/35 bg-[var(--color-warning)]/15 text-[var(--color-warning)]';
      // 可重建，但代价不同：更新缓存要重新下载，普通缓存程序自己重建
      case 'UpdaterCache':
        return 'border-[var(--color-info)]/35 bg-[var(--color-info)]/15 text-[var(--color-info)]';
      case 'CacheDir':
        return 'border-[var(--color-success)]/35 bg-[var(--color-success)]/15 text-[var(--color-success)]';
      case 'LikelyAppData':
        return 'border-[var(--brand-green)]/35 bg-[var(--brand-green-10)] text-[var(--brand-green)]';
      case 'SystemShared':
      default:
        return 'border-[var(--border-default)] bg-[var(--bg-hover)] text-[var(--text-muted)]';
    }
  };

  const isExpanded = expandedModule === 'leftovers';
  /**
   * 底部操作条是否可见。
   *
   * ⚠️ 不能省：`ModuleOperationToolbar` 是 portal 到 body 的 fixed 浮层，
   * 不受模块容器约束 —— 少了这个开关，切到别的模块时它还浮在人家页面上。
   */
  const shouldShowOperationToolbar = layoutMode === 'pages' ? isPageActive : isExpanded;

  if (shouldSkipInactivePageRender(layoutMode, isPageActive)) {
    return null;
  }

  return (
    <>
      <ModuleCard
        variant={layoutMode === 'pages' ? 'page' : 'card'}
        forceExpanded={layoutMode === 'pages'}
        id="leftovers"
        title={navT('leftovers')}
        description={navT('leftoversDesc')}
        icon={<Package className="w-6 h-6 text-[var(--brand-green)]" />}
        status={moduleState.status}
        fileCount={moduleState.fileCount}
        totalSize={moduleState.totalSize}
        expanded={isExpanded}
        onToggleExpand={() => setExpandedModule(isExpanded ? null : 'leftovers')}
        onScan={handleScan}
        error={moduleState.error}
        // 不能沿用默认的「可以清」：22 个目录里有 8 个页面自己都说拿不准，
        // 页头一句「可以清」等于替用户把这一页判完了。
        doneBadgeText={moduleT('leftovers.doneBadge')}
      >
        {moduleState.status === 'idle' && !scanResult && (
          <div>
            <EmptyState
              illustration="/mascot/hello.png"
              illustrationAlt=""
              title={t('notScannedLeftovers')}
              description={moduleT('leftovers.idleDesc')}
            />
          </div>
        )}

        {moduleState.status === 'scanning' && !scanResult && (
          <div>
            <ModuleScanProgress
              title={moduleT('leftovers.scanning')}
              description={moduleT('leftovers.scanningDesc')}
              icon={<Loader2 className="h-7 w-7 animate-spin text-[var(--brand-green)]" />}
            />
          </div>
        )}

        {/* 扫描结果内容 */}
        {scanResult && scanResult.leftovers.length > 0 && (
          // pb-20：底部操作条是 fixed 悬浮层、不占文档流，末端留白免得压住最后一条
          <div className="space-y-3">
            {/* 统计条：四页共用同一个四格组件，位置固定在操作条之后、列表之前。
                这一页原先没有统计区，只有下面那张黄色提示卡，切标签时和清垃圾页差得最远。 */}
            <ModuleStatStrip
              // 这一页列表一行是一个残留文件夹，"选了 N 项"说的也是文件夹数。
              // 默认 label 写「发现文件 / 已选中」会和列表行数对不上，所以覆盖成「残留」。
              foundCount={scanResult.leftovers.length}
              foundLabel={moduleT('leftovers.foundLabel')}
              cleanableSize={scanResult.total_size}
              selectedCount={selectedPaths.size}
              selectedLabel={moduleT('leftovers.selectedLabel')}
              selectedSize={selectedSize}
              durationMs={scanResult.scan_duration_ms}
            />

            {/* 风险提示 + 置信度统计。这张卡是这一页特有的语义（"删之前请自己看一眼"），
                必须排在统计条之后 —— 统计条回答"有多少"，提示卡回答"该不该信"。 */}
            <div className="flex items-start gap-3 p-4 bg-[var(--color-warning)]/10 rounded-xl border border-[var(--color-warning)]/20">
              <AlertTriangle className="w-5 h-5 text-[var(--color-warning)] shrink-0 mt-0.5" />
              <div>
                <p className="fs-sm font-medium text-[var(--text-primary)]">{moduleT('leftovers.confidenceTitle')}</p>
                <p className="fs-xs text-[var(--text-muted)] mt-1">
                  {moduleT('leftovers.confidenceDesc')}
                  {confidenceSummary.map((item, index) => (
                    <span key={item.label}>
                      <span className={`font-medium ${item.className}`}>{item.label}</span>
                      {index < confidenceSummary.length - 1 && ' · '}
                    </span>
                  ))}
                  {` ${moduleT('leftovers.accuracy')}`}
                </p>
              </div>
            </div>

            {/* 操作条复用公共组件：全选 / 选择可疑 / 删除 / 深度清理 全在这里。
                它 portal 到 body、固定在视口底部，滚列表时也一直在 ——
                原来这一行放在滚动区域里，往下翻两屏就找不到了。 */}
            {shouldShowOperationToolbar && (
              <ModuleOperationToolbar
                moduleId="leftovers"
                busy={isDeleting}
                busyContent={
                  <ModuleDeleteProgress
                    variant="floating"
                    phaseLabel={moduleT('leftovers.deleting')}
                    progressLabel={`${moduleT('leftovers.deletingFolder')} (${selectedPaths.size})`}
                  />
                }
              >
                <button
                  type="button"
                  onClick={toggleSelectAll}
                  className="module-operation-toolbar__button module-operation-toolbar__button--muted"
                >
                  {selectedPaths.size > 0 && selectedPaths.size === selectableCount ? t('deselectAll') : t('selectAll')}
                </button>
                {suspiciousCount > 0 && (
                  <button
                    type="button"
                    onClick={selectAllSuspicious}
                    className="module-operation-toolbar__button module-operation-toolbar__button--muted"
                  >
                    {moduleT('leftovers.selectSuspicious')}
                  </button>
                )}
                <span className="whitespace-nowrap px-1 fs-xs tabular-nums text-[var(--text-muted)]">
                  {moduleT('leftovers.selected', { count: selectedPaths.size, size: formatSize(selectedSize) })}
                </span>
                {/* 普通删除会跳过含可执行文件的目录，用橙色：不可恢复，但不是最重的一档 */}
                <button
                  type="button"
                  onClick={() => setShowDeleteConfirm(true)}
                  disabled={selectedPaths.size === 0 || isDeleting}
                  className="module-operation-toolbar__button module-operation-toolbar__button--warning"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  {moduleT('leftovers.deleteSelected')}
                </button>
                {/* 深度清理是永久删除，红色保留在最重的一档 */}
                <button
                  type="button"
                  onClick={handleDeepCleanClick}
                  disabled={selectedPaths.size === 0 || isDeleting}
                  title={t('permanentDeleteWarning')}
                  className="module-operation-toolbar__button module-operation-toolbar__button--danger"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  {moduleT('leftovers.deepClean')}
                </button>
              </ModuleOperationToolbar>
            )}

            {/* 错误提示 */}
            {deleteError && (
              <div className="p-3 bg-[var(--color-danger)]/10 rounded-xl border border-[var(--color-danger)]/20">
                <div className="flex items-center justify-between">
                  <span className="fs-sm text-[var(--color-danger)]">{deleteError}</span>
                  {deleteErrors.length > 0 && (
                    <button
                      onClick={() => setShowErrorDetails(!showErrorDetails)}
                      className="fs-xs text-[var(--color-danger)] hover:underline"
                    >
                      {showErrorDetails ? moduleT('leftovers.collapseDetails') : moduleT('leftovers.viewDetails')}
                    </button>
                  )}
                </div>
                {showErrorDetails && deleteErrors.length > 0 && (
                  <div className="mt-2 pt-2 border-t border-[var(--color-danger)]/20 space-y-1 max-h-32 overflow-auto">
                    {deleteErrors.map((err, idx) => (
                      <div key={`${idx}-${err}`} className="flex items-start gap-2">
                        <p className="min-w-0 flex-1 fs-xs text-[var(--color-danger)]/80 break-all">
                          • {err}
                        </p>
                        {/* 失败的多半是「含可执行文件被跳过」那批：必须能一键打开目录，
                            否则用户只能照着错误文本里的路径自己去资源管理器里翻。 */}
                        {deleteFailedPaths[idx] && (
                          <button
                            type="button"
                            onClick={() => openInFolder(deleteFailedPaths[idx])}
                            title={t('openInFolder')}
                            className="shrink-0 rounded p-0.5 text-[var(--color-danger)]/70 transition-colors hover:bg-[var(--color-danger)]/10 hover:text-[var(--color-danger)]"
                          >
                            <FolderOpen className="h-3.5 w-3.5" />
                          </button>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* 模拟器/虚拟磁盘残留提示 */}
            {(emulatorCount > 0 || virtualDiskCount > 0) && (
              <div className="flex items-start gap-3 p-4 bg-[var(--color-danger)]/10 rounded-xl border border-[var(--color-danger)]/20">
                <Smartphone className="w-5 h-5 text-[var(--color-danger)] shrink-0 mt-0.5" />
                <div>
                  <p className="fs-sm font-medium text-[var(--text-primary)]">{moduleT('leftovers.emulatorTitle')}</p>
                  <p className="fs-xs text-[var(--text-muted)] mt-1">
                    {moduleT('leftovers.emulatorDesc', {
                      emulator: emulatorCount > 0 ? moduleT('leftovers.emulatorItem', { count: emulatorCount }) : '',
                      separator: emulatorCount > 0 && virtualDiskCount > 0 ? '、' : '',
                      virtualDisk: virtualDiskCount > 0 ? moduleT('leftovers.virtualDiskItem', { count: virtualDiskCount }) : '',
                    })}
                  </p>
                </div>
              </div>
            )}

            {/* 残留列表 */}
            <div className="space-y-2">
              {scanResult.leftovers.map((leftover) => (
                <div
                  key={leftover.path}
                  className={`
                    flex items-center gap-4 px-5 py-4 rounded-2xl shadow-sm overflow-hidden
                    cursor-pointer transition-colors
                    ${leftover.is_emulator || leftover.is_virtual_disk
                      ? 'border-2 border-[var(--color-danger)]/30'
                      : ''
                    }
                    ${selectedPaths.has(leftover.path)
                      ? 'bg-[var(--brand-green-10)]'
                      : 'bg-[var(--bg-card)] hover:bg-[var(--bg-hover)]'
                    }
                  `}
                  onClick={() => toggleSelect(leftover.path)}
                >
                  {/* 复选框：和另三页共用同一个组件 */}
                  <SelectCheckbox state={selectedPaths.has(leftover.path) ? 'checked' : 'unchecked'} />

                  {/* 图标 - 根据类型显示不同图标 */}
                  <div className={`w-10 h-10 rounded-xl flex items-center justify-center shrink-0 ${leftover.is_emulator
                      ? 'bg-[var(--color-danger)]/10'
                      : leftover.is_virtual_disk
                        ? 'bg-purple-500/10'
                        : 'bg-[var(--brand-green-10)]'
                    }`}>
                    {leftover.is_emulator ? (
                      <Smartphone className="w-5 h-5 text-[var(--color-danger)]" />
                    ) : leftover.is_virtual_disk ? (
                      <HardDrive className="w-5 h-5 text-purple-500" />
                    ) : (
                      <Package className="w-5 h-5 text-[var(--brand-green)]" />
                    )}
                  </div>

                  {/* 信息 */}
                  <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-2">
                      <p className="fs-sm font-medium text-[var(--text-primary)] truncate">
                        {leftover.app_name}
                      </p>
                      {/* 置信度分类标签 */}
                      <span className={`flex-shrink-0 inline-flex items-center rounded-full border px-1.5 py-0.5 fs-2xs font-medium ${getCategoryColor(leftover.detection_category)}`}>
                        {getCategoryLabel(leftover.detection_category)}
                      </span>
                      {/* 模拟器/虚拟磁盘标签 */}
                      {leftover.is_emulator && (
                        <span className="flex-shrink-0 fs-2xs px-1.5 py-0.5 rounded text-[var(--color-danger)] bg-[var(--color-danger)]/10">
                          {moduleT('leftovers.emulatorTag')}
                        </span>
                      )}
                      {leftover.is_virtual_disk && (
                        <span className="flex-shrink-0 fs-2xs px-1.5 py-0.5 rounded text-purple-500 bg-purple-500/10">
                          {moduleT('leftovers.virtualDiskTag')}
                        </span>
                      )}
                    </div>
                    <p className="fs-xs text-[var(--text-muted)] truncate mt-0.5" title={leftover.path}>
                      {leftover.path}
                    </p>
                    <div className="flex items-center gap-3 mt-1 fs-xs text-[var(--text-faint)]">
                      <span>{getSourceName(leftover.source)}</span>
                      <span>{leftover.file_count} {moduleT('leftovers.files')}</span>
                      {/* 更新缓存这一档不显示百分比：
                          它的分数只用来排序（删掉的后果跟"多久没改"无关），
                          同一个标签下出现 40% 和 75% 两种数字只会让人以为可信度差一截。 */}
                      {leftover.detection_category !== 'UpdaterCache' && (
                        <span title={leftover.reasons.join('\n')}>{moduleT('leftovers.confidence', { percent: Math.round(leftover.confidence * 100) })}</span>
                      )}
                    </div>
                  </div>

                  {/* 大小 - 大文件高亮 */}
                  <div className="text-right shrink-0">
                    <p className={`fs-sm font-bold tabular-nums ${leftover.size > 1024 * 1024 * 1024
                        ? 'text-[var(--color-danger)]'
                        : leftover.size > 100 * 1024 * 1024
                          ? 'text-[var(--color-warning)]'
                          : 'text-[var(--text-primary)]'
                      }`}>
                      {formatSize(leftover.size)}
                    </p>
                  </div>

                  {/* 一键搜索：按大文件清理的做法放在「打开文件夹」前面 ——
                      先确认这个目录是什么、能不能删，再决定要不要打开看。 */}
                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      handleSearchLeftover(leftover.path);
                    }}
                    className="p-2 rounded-lg text-[var(--text-muted)] hover:text-[var(--brand-green)] hover:bg-[var(--bg-hover)] transition-colors"
                    title={t('searchDeletionAdvice')}
                  >
                    <Search className="w-4 h-4" />
                  </button>

                  {/* 打开文件夹按钮 */}
                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      openInFolder(leftover.path);
                    }}
                    className="p-2 rounded-lg text-[var(--text-muted)] hover:text-[var(--brand-green)] hover:bg-[var(--bg-hover)] transition-colors"
              title={t('openInFolder')}
                  >
                    <FolderOpen className="w-4 h-4" />
                  </button>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* 空状态 */}
        {scanResult && scanResult.leftovers.length === 0 && (
          <div>
            <EmptyState
              illustration="/mascot/cheer.png"
              title={t('noLeftovers')}
              // 这个模块常年返回 0 条，用户没法区分「真的没有残留」和「扫描坏了」。
              // 把检查过的目录数、最高分和门槛报出来，等于给「它在跑」一个证据。
              description={
                scanResult.scanned_directories > 0
                  ? moduleT('leftovers.noResultDiagnostic', {
                      scanned: scanResult.scanned_directories,
                      scored: scanResult.below_threshold,
                      score: Math.round(scanResult.highest_confidence * 100),
                      threshold: Math.round(scanResult.confidence_threshold * 100),
                    })
                  : moduleT('leftovers.noResultDesc')
              }
              tone="success"
            />
          </div>
        )}
      </ModuleCard>

      {/* 删除确认对话框 */}
      <ConfirmDialog
        isOpen={showDeleteConfirm}
        onCancel={() => setShowDeleteConfirm(false)}
        onConfirm={handleDelete}
        title={t('confirmDeleteLeftovers')}
        description={moduleT('leftovers.confirmDesc', { count: selectedPaths.size, size: formatSize(selectedSize) })}
        warning={t('leftoversDeleteWarning')}
        confirmText={t('delete')}
        cancelText={t('cancel')}
        isDanger={true}
      />

      {/* 深度清理警告弹窗 - 微信风格 */}
      {isWarningAnimating && createPortal(
        <div className="fixed inset-0 z-[9999] flex items-center justify-center">
          <div className={`absolute inset-0 bg-black/50 backdrop-blur-sm glass-backdrop ${isWarningVisible ? 'modal-overlay-in' : warningEnteredRef.current ? 'modal-overlay-out' : 'opacity-0'}`} onClick={() => setShowDeepCleanWarning(false)} />
          {/* 尺寸用 em 跟随全局字号，25em 的上限对应原来的 max-w-md。
              高度叠加视口约束，避免矮窗口下标题与按钮被顶出可视区。 */}
          <div className={`relative bg-[var(--bg-card)] rounded-2xl p-[1.43em] glass-dialog shadow-2xl max-w-[25em] mx-[1em] max-h-[calc(100vh-2em)] overflow-y-auto ${isWarningVisible ? 'modal-content-in' : warningEnteredRef.current ? 'modal-content-out' : 'opacity-0'}`}>
            {/* 警告图标 */}
            <div className="flex justify-center mb-[1.14em]">
              <div className="w-[4.57em] h-[4.57em] rounded-full bg-[var(--color-danger)]/10 flex items-center justify-center">
                <AlertTriangle className="w-[2.29em] h-[2.29em] text-[var(--color-danger)]" />
              </div>
            </div>

            {/* 标题 */}
            <h3 className="fs-lg font-bold text-[var(--text-primary)] text-center mb-[0.86em]">
              {moduleT('leftovers.deepWarningTitle')}
            </h3>

            {/* 内容 */}
            <div className="space-y-[0.86em] mb-[1.71em]">
              <p className="fs-sm text-[var(--text-secondary)] text-center">
                {moduleT('leftovers.deepWarningDesc')}
              </p>
              <div className="bg-[var(--color-warning)]/10 rounded-xl p-[1.14em] border border-[var(--color-warning)]/20">
                <p className="fs-xs text-[var(--text-muted)]">
                  <span className="font-semibold text-[var(--color-warning)]">{moduleT('leftovers.safetyTitle')}</span>
                  {moduleT('leftovers.safetyDesc')}
                </p>
              </div>
            </div>

            {/* 按钮 */}
            <div className="flex gap-[0.86em]">
              <button
                onClick={() => setShowDeepCleanWarning(false)}
                className="flex-1 px-[1.14em] py-[0.86em] rounded-xl fs-sm font-medium bg-[var(--bg-hover)] text-[var(--text-primary)] hover:bg-[var(--bg-active)] transition-colors"
              >
                {t('cancel')}
              </button>
              <button
                onClick={handleDeepCleanWarningConfirm}
                className="flex-1 px-[1.14em] py-[0.86em] rounded-xl fs-sm font-medium bg-[var(--color-danger)] text-white hover:opacity-90 transition-colors"
              >
                {moduleT('leftovers.understood')}
              </button>
            </div>
          </div>
        </div>,
        document.body
      )}

      {/* 深度清理最终确认弹窗 */}
      <ConfirmDialog
        isOpen={showDeepCleanConfirm}
        onCancel={() => setShowDeepCleanConfirm(false)}
        onConfirm={handleDeepClean}
        title={t('confirmPermanentCleanup')}
        description={moduleT('leftovers.confirmDesc', { count: selectedPaths.size, size: formatSize(selectedSize) })}
        warning={t('permanentCleanupWarning')}
        confirmText={t('permanentDelete')}
        cancelText={t('cancel')}
        isDanger={true}
      />

      {/* 强制删除确认：从结果弹窗里的「需人工审核」发起，只在用户明确选择后才走这里 */}
      <ConfirmDialog
        isOpen={forceTargets.length > 0}
        onCancel={() => setForceTargets([])}
        onConfirm={handleForceDelete}
        title={moduleT('leftoversExtra.forceDeleteTitle')}
        description={moduleT('leftoversExtra.forceDeleteDesc')}
        warning={moduleT('leftoversExtra.forceDeleteWarning')}
        confirmText={t('permanentDelete')}
        cancelText={t('cancel')}
        isDanger={true}
      />

      {/* 深度清理结果弹窗 */}
      {isResultAnimating && deepCleanResult && createPortal(
        <DeepCleanResultModal
          result={deepCleanResult}
          isVisible={isResultVisible}
          hasEntered={resultEnteredRef.current}
          onClose={() => setShowDeepCleanResult(false)}
          onForceDelete={setForceTargets}
        />,
        document.body
      )}
    </>
  );
}

export default LeftoversModule;

// ============================================================================
// 深度清理结果弹窗组件
// ============================================================================

interface DeepCleanResultModalProps {
  result: PermanentDeleteResult;
  isVisible: boolean;
  hasEntered: boolean;
  onClose: () => void;
  /** 用户选择对「需人工审核」那批强制删除时调用；确认弹窗由父组件负责 */
  onForceDelete?: (paths: string[]) => void;
}

function DeepCleanResultModal({
  result,
  isVisible,
  hasEntered,
  onClose,
  onForceDelete,
}: DeepCleanResultModalProps) {
  const { t } = useTranslation('common');
  const { t: moduleT } = useTranslation('modules');
  const [expandedSection, setExpandedSection] = useState<'review' | 'failed' | null>(null);

  // 获取需要审核的项目
  const reviewItems = result.details.filter(d => d.needs_manual_review);
  // 获取失败的项目
  const failedItems = result.details.filter(d => !d.success && !d.needs_manual_review && !d.marked_for_reboot);

  // 底部是否要出「强制删除」：有审核项、且父组件提供了处理入口
  const canForceDelete = Boolean(onForceDelete) && reviewItems.length > 0;

  // 获取失败原因的友好描述
  const getFailureReason = (detail: typeof result.details[0]): string => {
    if (detail.failure_reason) {
      // 简化常见错误信息
      if (detail.failure_reason.includes('拒绝访问') || detail.failure_reason.includes('Access is denied')) {
        return moduleT('leftoversExtra.permissionDenied');
      }
      if (detail.failure_reason.includes('正由另一个进程使用') || detail.failure_reason.includes('being used')) {
        return moduleT('leftoversExtra.fileLocked');
      }
      if (detail.failure_reason.includes('找不到') || detail.failure_reason.includes('not find')) {
        return moduleT('leftoversExtra.fileMissing');
      }
      return detail.failure_reason;
    }
    return getSafetyCheckMessage(detail.safety_check);
  };

  // 获取文件夹名称
  const getFolderName = (path: string): string => {
    const parts = path.replace(/\\/g, '/').split('/');
    return parts[parts.length - 1] || path;
  };

  return (
    <div className="fixed inset-0 z-[9999] flex items-center justify-center">
      <div
        className={`absolute inset-0 bg-black/50 backdrop-blur-sm glass-backdrop ${isVisible ? 'modal-overlay-in' : hasEntered ? 'modal-overlay-out' : 'opacity-0'}`}
        onClick={onClose}
      />
      {/* 尺寸统一用 em：body 继承 :root 字号，弹窗随全局字号设置缩放，30em ≈ 420px。
          高度叠加视口约束：只写 57.14em 时窗口高度低于 832px 就会上下溢出，头部与底栏被切掉。 */}
      <div className={`relative bg-[var(--bg-card)] rounded-2xl p-[1.43em] glass-dialog shadow-2xl w-[30em] max-h-[min(57.14em,calc(100vh_-_2em))] overflow-hidden flex flex-col mx-[1em] ${isVisible ? 'modal-content-in' : hasEntered ? 'modal-content-out' : 'opacity-0'}`}>
        {/* 结果图标 */}
        <div className="flex justify-center mb-[1.14em]">
          <div className={`w-[4.57em] h-[4.57em] rounded-full flex items-center justify-center ${result.success_count > 0
              ? 'bg-[var(--brand-green)]/10'
              : 'bg-[var(--color-danger)]/10'
            }`}>
            {result.success_count > 0 ? (
              <CheckCircle2 className="w-[2.29em] h-[2.29em] text-[var(--brand-green)]" />
            ) : (
              <AlertTriangle className="w-[2.29em] h-[2.29em] text-[var(--color-danger)]" />
            )}
          </div>
        </div>

        {/* 标题 */}
        <h3 className="fs-lg font-bold text-[var(--text-primary)] text-center mb-[1.14em]">
          {moduleT('leftovers.completed')}
        </h3>

        {/* 统计信息 - 可滚动区域 */}
        <div className="flex-1 overflow-auto space-y-[0.86em] mb-[1.14em]">
          {/* 成功删除 */}
          {result.success_count > 0 && (
            <div className="flex items-center justify-between p-[0.86em] bg-[var(--brand-green)]/10 rounded-xl">
              <span className="fs-sm text-[var(--text-secondary)]">{moduleT('leftovers.successDeleted')}</span>
              <span className="fs-sm font-bold text-[var(--brand-green)]">
                {moduleT('leftoversExtra.successSummary', { count: result.success_count, size: formatSize(result.freed_size) })}
              </span>
            </div>
          )}

          {/* 需要人工审核 - 可展开 */}
          {reviewItems.length > 0 && (
            <div className="bg-[var(--color-warning)]/10 rounded-xl overflow-hidden">
              <button
                onClick={() => setExpandedSection(expandedSection === 'review' ? null : 'review')}
                className="w-full flex items-center justify-between p-[0.86em] hover:bg-[var(--color-warning)]/5 transition-colors"
              >
                <span className="fs-sm text-[var(--text-secondary)]">{moduleT('leftovers.manualReview')}</span>
                <div className="flex items-center gap-[0.57em]">
                  <span className="fs-sm font-bold text-[var(--color-warning)]">
                    {moduleT('leftoversExtra.count', { count: reviewItems.length })}
                  </span>
                  {expandedSection === 'review' ? (
                    <ChevronUp className="w-[1.14em] h-[1.14em] text-[var(--color-warning)]" />
                  ) : (
                    <ChevronDown className="w-[1.14em] h-[1.14em] text-[var(--color-warning)]" />
                  )}
                </div>
              </button>
              {expandedSection === 'review' && (
                <div className="px-[0.86em] pb-[0.86em] space-y-[0.57em]">
                  <p className="fs-xs text-[var(--text-muted)] mb-[0.57em]">
                    {moduleT('leftovers.manualReviewDesc')}
                  </p>
                  {reviewItems.map((item, idx) => (
                    <div key={idx} className="glass-block flex items-center justify-between gap-[0.57em] p-[0.57em] bg-[var(--bg-card)] rounded-lg">
                      <div className="flex-1 min-w-0">
                        <p className="fs-xs font-medium text-[var(--text-primary)] truncate" title={item.path}>
                          {getFolderName(item.path)}
                        </p>
                        <p className="fs-2xs text-[var(--text-muted)] truncate" title={item.path}>
                          {item.path}
                        </p>
                      </div>
                      <button
                        onClick={() => openInFolder(item.path)}
                        className="shrink-0 p-[0.43em] rounded-lg text-[var(--text-muted)] hover:text-[var(--brand-green)] hover:bg-[var(--bg-hover)] transition-colors"
                    title={t('openInFolder')}
                      >
                        <FolderOpen className="w-[1.14em] h-[1.14em]" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {/* 待重启删除 */}
          {result.reboot_pending_count > 0 && (
            <div className="flex items-center justify-between p-[0.86em] bg-[var(--color-info)]/10 rounded-xl">
              <span className="fs-sm text-[var(--text-secondary)]">{moduleT('leftovers.pendingReboot')}</span>
              <span className="fs-sm font-bold text-[var(--color-info)]">
                {moduleT('leftoversExtra.count', { count: result.reboot_pending_count })}
              </span>
            </div>
          )}

          {/* 删除失败 - 可展开 */}
          {failedItems.length > 0 && (
            <div className="bg-[var(--color-danger)]/10 rounded-xl overflow-hidden">
              <button
                onClick={() => setExpandedSection(expandedSection === 'failed' ? null : 'failed')}
                className="w-full flex items-center justify-between p-[0.86em] hover:bg-[var(--color-danger)]/5 transition-colors"
              >
                <span className="fs-sm text-[var(--text-secondary)]">{moduleT('leftovers.deleteFailed')}</span>
                <div className="flex items-center gap-[0.57em]">
                  <span className="fs-sm font-bold text-[var(--color-danger)]">
                    {moduleT('leftoversExtra.count', { count: failedItems.length })}
                  </span>
                  {expandedSection === 'failed' ? (
                    <ChevronUp className="w-[1.14em] h-[1.14em] text-[var(--color-danger)]" />
                  ) : (
                    <ChevronDown className="w-[1.14em] h-[1.14em] text-[var(--color-danger)]" />
                  )}
                </div>
              </button>
              {expandedSection === 'failed' && (
                <div className="px-[0.86em] pb-[0.86em] space-y-[0.57em]">
                  {failedItems.map((item, idx) => (
                    <div key={idx} className="glass-block flex items-center gap-[0.57em] p-[0.57em] bg-[var(--bg-card)] rounded-lg">
                      <XCircle className="w-[1.14em] h-[1.14em] text-[var(--color-danger)] shrink-0" />
                      <div className="flex-1 min-w-0">
                        <p className="fs-xs font-medium text-[var(--text-primary)] truncate" title={item.path}>
                          {getFolderName(item.path)}
                        </p>
                        <p className="fs-2xs text-[var(--color-danger)]">
                          {getFailureReason(item)}
                        </p>
                      </div>
                      <button
                        onClick={() => openInFolder(item.path)}
                        className="shrink-0 p-[0.43em] rounded-lg text-[var(--text-muted)] hover:text-[var(--brand-green)] hover:bg-[var(--bg-hover)] transition-colors"
                    title={t('openInFolder')}
                      >
                        <FolderOpen className="w-[1.14em] h-[1.14em]" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>

        {/* 底部操作区。
            强制删除必须和「确定」并排：它原来挂在「需人工审核」的展开列表末尾，
            用户不滚动到那里就永远看不到 —— 而没滚动的人恰恰是最需要这个出口的那部分。
            用危险色描边而不是实心红：确定才是这里的主操作，强制删除是补救路径。 */}
        <div className="flex shrink-0 items-stretch gap-[0.57em]">
          {canForceDelete && (
            <button
              type="button"
              onClick={() => onForceDelete?.(reviewItems.map((item) => item.path))}
              className="min-w-0 flex-1 rounded-xl border border-[var(--color-danger)]/40 bg-[var(--color-danger)]/10 px-[1.14em] py-[0.86em] fs-sm font-medium text-[var(--color-danger)] transition-colors hover:bg-[var(--color-danger)]/20"
            >
              {moduleT('leftoversExtra.forceDelete', { count: reviewItems.length })}
            </button>
          )}
          <button
            onClick={onClose}
            className={`min-w-0 rounded-xl px-[1.14em] py-[0.86em] fs-sm font-medium bg-[var(--brand-green)] text-white hover:opacity-90 transition-colors ${canForceDelete ? 'flex-1' : 'w-full'}`}
          >
            {moduleT('leftoversExtra.confirm')}
          </button>
        </div>
      </div>
    </div>
  );
}
