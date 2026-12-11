// ============================================================================
// 深度清理模块
// ----------------------------------------------------------------------------
// 【为什么不是「最大的 N 个文件」】
// 这一页最早的形态是「扫出最占地方的 50 个文件」。但用户点开看到的是一堆
// torch_cuda.dll、index.db、data_0.vmdk 这种名字 —— 他既不知道这是干什么的，
// 也不知道删了会不会把某个软件弄坏。真正想做的事是「把这个不用的游戏卸了」。
//
// 所以扫描结果改成「磁盘单元」：按软件目录 / 用户资料目录聚合成一整块，
// 删就整块删，用户只需要判断「这东西我还要不要」。
//
// 【风险分成四档，因为「能不能删」不是二元的】
//   5 系统关键 —— 不给删除入口（Windows 目录、pagefile.sys 这类）
//   4 可删但不建议 —— python、WebView2、VC++ 运行库、显卡驱动、.NET 运行时。
//       删了当前不一定立刻崩，但别的软件可能起不来，所以给红字标签 + 更强确认，
//       但不禁止 —— 用户可能真的就是在清理一个废弃的 python 环境。
//   3 普通 —— 软件、游戏、资料，正常勾选
//   1 安全 —— 缓存、临时文件
// 锁死 4 档会让「卸载 python」这件事变得做不了，而不锁又要提醒到位。
// ============================================================================

import { useState, useCallback, useEffect, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import {
    FileBox,
    Trash2,
    Loader2,
    StopCircle,
    ArrowUpDown,
} from 'lucide-react';
import { ScanTimingPopover } from '../ScanTimingPopover';
import { ModuleStatStrip } from '../ModuleStatStrip';
import { ExpandChevron } from '../ui/ExpandChevron';
import { Select } from '../ui/Select';
import { listen } from '@tauri-apps/api/event';
import { ModuleCard } from '../ModuleCard';
import { ModuleDeleteProgress } from '../ModuleDeleteProgress';
import { ModuleOperationToolbar } from '../ModuleOperationToolbar';
import { ConfirmDialog } from '../ConfirmDialog';
import { EmptyState } from '../EmptyState';
import { AdminSpeedHint } from '../AdminSpeedHint';
import { useToast } from '../Toast';
import {
    defaultDriveLetter,
    driveDisplayName,
    driveOptionLabel,
    driveOptionTitle,
    useLocalDrives,
} from '../ui/DriveSelect';
import { useModuleDashboard } from '../../contexts/DashboardContext';
import {
    scanDiskUnits,
    cancelDiskUnitScan,
    deleteFiles,
    openInFolder,
    recordCleanupAction,
    type CleanupLogEntryInput,
} from '../../api/commands';
import { formatSize } from '../../utils/format';
import { UNIT_GROUP_ORDER, unitGroupLabelKey, unitGroupOf, splitLargeSection, type UnitGroupKey } from '../../utils/unitGroups';
import { getCachedUnits, invalidateCachedUnits, setCachedUnits, patchCachedUnit } from '../../utils/diskUnitCache';
import { UnitRow } from './UnitRow';
import { openSearchUrl } from '../../utils/searchEngine';
import type { DiskUnit } from '../../types';
import { shouldSkipInactivePageRender, type ModuleRenderProps } from './moduleProps';

// 一屏大约能看清 4~5 项。四栏各摆十项已经是两三屏，再多用户只会往下滚到迷路。
// 放组件外：它是常量，每次渲染重建没有意义。
const GROUP_PAGE_SIZE = 10;

/** 磁盘单元扫描的进度事件负载，字段对齐后端 DiskUnitScanProgress。 */
interface DiskUnitScanProgress {
    stage: string;
    drive_letter: string;
    message: string;
    processed: number;
    unit_count: number;
    backend: string;
    elapsed_ms: number;
}

/**
 * 「Windows 系统」单元的异步体积补算结果，对齐后端 WindowsVolumeBackfill。
 *
 * 【为什么单独一个事件】
 * 统计 C:\Windows 整棵树（18 万文件）要 9~16 秒。如果扫描时同步算，用户就得
 * 干等这一段；所以后端改成扫描先返回（Windows 那项 size 先给 0），算完再推这个
 * 事件过来，前端把数字补上。Windows 单元本来就不能删不能搬，晚几秒出现无所谓。
 */
interface WindowsVolumeBackfill {
    /** 固定是 `<盘符>:\Windows`，用来定位是哪一项 */
    path: string;
    size: number;
    file_count: number;
    modified: number | null;
}

/** 后端补算 Windows 体积完成后推送的事件名。 */
const WINDOWS_VOLUME_BACKFILL_EVENT = 'disk-unit-scan:windows-volume';

/** 单元种类 → 界面文案 key。 */
const UNIT_KIND_LABEL_KEY: Record<string, string> = {
    program: 'bigFiles.unitKindProgram',
    game: 'bigFiles.unitKindGame',
    userdata: 'bigFiles.unitKindUserdata',
    system: 'bigFiles.unitKindSystem',
    other: 'bigFiles.unitKindOther',
    loose_file: 'bigFiles.unitKindLooseFile',
    link: 'bigFiles.unitKindLink',
};

/**
 * 这一行名字旁边那个小标签写什么。
 *
 * 「我的资料」是给用户自己整理的东西用的。AppData 下的软件数据虽然在后端也算
 * userdata，可归进缓存栏之后再标「我的资料」，一行里就自相矛盾了 —— 栏头说
 * 缓存、标签说资料，用户不知道该信哪个。
 */
function unitKindLabelKey(unit: DiskUnit, group: UnitGroupKey): string {
    if (group === 'cache' && unit.unit_kind === 'userdata') return 'bigFiles.groupCache';
    return UNIT_KIND_LABEL_KEY[unit.unit_kind] ?? 'bigFiles.unitKindOther';
}

export function BigFilesModule({ layoutMode = 'cards', isPageActive = true }: ModuleRenderProps) {
    const { t: navT } = useTranslation('nav');
    const { t } = useTranslation('common');
    const { moduleState, expandedModule, setExpandedModule, updateModuleState, triggerHealthRefresh, oneClickScanTrigger } = useModuleDashboard('bigFiles');
    const { showToast } = useToast();
    const { drives } = useLocalDrives();

    // 防止重复扫描
    const scanningRef = useRef(false);
    // 扫描开始时间
    const scanStartRef = useRef(0);
    // 用于跟踪是否已处理过当前的一键扫描触发
    const lastScanTriggerRef = useRef(0);

    // 本地状态
    const [units, setUnits] = useState<DiskUnit[]>([]);
    // 勾选的是「单元」，不是文件。整块一起删才不会把软件删成半残。
    const [selectedUnits, setSelectedUnits] = useState<Set<string>>(new Set());
    // 展开看了哪些单元的明细
    const [expandedUnits, setExpandedUnits] = useState<Set<string>>(new Set());
    // 每栏默认先摆十项，想看全的点该栏底部的按钮。按栏记，展开一栏不会把另三栏也拉开。
    const [expandedGroups, setExpandedGroups] = useState<Set<UnitGroupKey>>(new Set());
    /** 哪些栏的「零碎小项」被展开了。按栏记，展开一栏不影响别的。 */
    const [expandedSmall, setExpandedSmall] = useState<Set<UnitGroupKey>>(new Set());
    // 收起了哪几栏。默认全展开 —— 藏起来的东西用户不会主动去找。
    const [collapsedGroups, setCollapsedGroups] = useState<Set<UnitGroupKey>>(new Set());
    const [scanBackend, setScanBackend] = useState(''); // "mft" | "walkdir"
    const [scanStage, setScanStage] = useState('');
    const [scanDetail, setScanDetail] = useState('');
    const [backendElapsedMs, setBackendElapsedMs] = useState(0);
    // 本地实测耗时。MFT 引擎快到最后一条进度事件的 elapsed_ms 是 0，
    // 直接拿它显示会写「扫描耗时 0 毫秒」，像是没扫。这里记一份墙钟时间兜底。
    const [localElapsedMs, setLocalElapsedMs] = useState(0);
    const [scannedCount, setScannedCount] = useState(0);
    const [scanElapsed, setScanElapsed] = useState(0);
    const [showDeleteConfirm, setShowDeleteConfirm] = useState(false);
    const [isDeleting, setIsDeleting] = useState(false);
    // 一次只扫一个盘：全盘连扫要好几分钟，中途看到一半的结果也没法动手，
    // 而且换个盘就得从头再来。分开扫，先出 C 盘的结果，用户想清 D 盘再切过去。
    // 初始留空，等盘列表回来校正成系统盘（见下面的 effect）。
    const [selectedDrive, setSelectedDrive] = useState('');
    // 当前选中的盘，给「事件监听」这类只挂一次、却要读最新盘符的 effect 用。
    // 【为什么用 ref 而不是把 selectedDrive 塞进依赖】把 selectedDrive 放进监听 effect
    // 的依赖里，会让每换一次盘就重新解绑/绑定一次监听；而 ref 始终指向最新值，
    // 监听只需挂一次就能读到当前盘。
    const selectedDriveRef = useRef('');
    useEffect(() => {
        selectedDriveRef.current = selectedDrive;
    }, [selectedDrive]);
    // 排序：默认按大小 —— 来这一页就是为了腾空间；按最久没用，是另一种问法（"这些我多久没碰过"）。
    const [sortMode, setSortMode] = useState<'size' | 'idle'>('size');
    /**
     * 「只看能放心删的」。
     *
     * 扫出来的东西里，标着「不建议删」的那批（开发运行时、共享框架、用户数据）
     * 往往占掉一大半屏幕，用户真正想动手的普通项被挤到下面。一键收起，
     * 页面立刻只剩能直接删的，决策成本从「逐个看风险标签」降到「直接挑」。
     *
     * 默认关：藏起来的东西用户不会主动去找，第一次看到完整列表才知道自己有什么。
     */
    const [hideRisky, setHideRisky] = useState(false);

    const selectedDriveLabel = selectedDrive ? driveDisplayName(selectedDrive) : '';

    const driveOptions = useMemo(
        () => [
            ...drives.map((drive) => ({
                value: drive.drive_letter,
                label: driveOptionLabel(drive),
                title: driveOptionTitle(drive),
            })),
        ],
        [drives, t],
    );

    // 盘列表第一次回来时校正一次：初始为空，或原来选中的盘被拔掉了。
    useEffect(() => {
        if (drives.length > 0) {
            setSelectedDrive((current) => {
                if (!current) return defaultDriveLetter(drives);
                return drives.some((drive) => drive.drive_letter === current)
                    ? current
                    : defaultDriveLetter(drives);
            });
        }
    }, [drives]);

    const resetResult = useCallback(() => {
        // 切换磁盘后旧结果已经不再对应当前目标盘，必须清空避免用户误删其他盘文件。
        setUnits([]);
        setSelectedUnits(new Set());
        setExpandedUnits(new Set());
        setExpandedGroups(new Set());
        setCollapsedGroups(new Set());
        setScanStage('');
        setScanBackend('');
        setBackendElapsedMs(0);
        setScannedCount(0);
        updateModuleState('bigFiles', { status: 'idle', error: null, fileCount: 0, totalSize: 0, progress: 0 });
    }, [updateModuleState]);

    const handleDriveChange = useCallback((driveLetter: string) => {
        if (scanningRef.current) return;
        setSelectedDrive(driveLetter);
        resetResult();
    }, [resetResult]);

    // 监听扫描进度事件
    //
    // 【为什么要节流到 ~400ms 再渲染】
    // 后端每 200ms 发一次进度，walkdir 一次全盘扫描要发几百次（实测 123 秒发了 588 次）。
    // 每次都 setState 会让整个 BigFilesModule 重渲染，列表长了（几百个单元）时这部分
    // 开销实打实吃在主线程上，反而拖慢扫描。这里收下每条事件、只保留最新一份，
    // 用 400ms 的节流窗口统一刷一次界面 —— 数字照样在跳，重渲染却少了一半多。
    useEffect(() => {
        let unlisten: (() => void) | null = null;
        // 最近一条还没渲染的进度；节流窗口到点就把它刷上去
        let pending: DiskUnitScanProgress | null = null;
        let flushTimer: ReturnType<typeof setTimeout> | null = null;
        let lastFlush = 0;
        const THROTTLE_MS = 400;

        const flush = () => {
            flushTimer = null;
            lastFlush = Date.now();
            if (!pending) return;
            const { processed, unit_count, backend, stage, elapsed_ms, message } = pending;
            pending = null;
            setScannedCount(processed || 0);
            setScanStage(stage || '');
            setBackendElapsedMs(elapsed_ms || 0);
            setScanDetail(message || '');
            if (backend) {
                setScanBackend(backend);
            }
            // 归类阶段已经能知道有多少个单元，顺便把进度条上的数字顶上去。
            if (unit_count > 0) {
                updateModuleState('bigFiles', { fileCount: unit_count });
            }
        };

        const setupListener = async () => {
            unlisten = await listen<DiskUnitScanProgress>('disk-unit-scan:progress', (event) => {
                pending = event.payload;
                // 【收尾那条必须立刻刷，不能被节流吞掉】
                // 扫描结束时组件会卸载，卸载时会 clearTimeout 把还没到点的那次刷新
                // 取消掉。后端在最后会补发一条 stage=done 的事件，它带着整次扫描的
                // 真实耗时；如果它正好落在 400ms 节流窗口里，就会连同 timer 一起被
                // 丢掉 —— 结果页显示的还是上一条事件的旧时间（MFT 路径上那就是
                // 3 秒多，而实际可能跑了两分钟）。所以收尾事件直接同步刷。
                if (event.payload.stage === 'done') {
                    if (flushTimer !== null) {
                        clearTimeout(flushTimer);
                        flushTimer = null;
                    }
                    flush();
                    return;
                }
                const since = Date.now() - lastFlush;
                if (since >= THROTTLE_MS) {
                    flush();
                } else if (flushTimer === null) {
                    // 窗口内不再重排定时器，保证「最迟 400ms 一定刷一次」
                    flushTimer = setTimeout(flush, THROTTLE_MS - since);
                }
            });
        };

        setupListener();

        return () => {
            if (flushTimer !== null) clearTimeout(flushTimer);
            if (unlisten) {
                unlisten();
            }
        };
    }, [updateModuleState]);

    // 扫描计时器
    useEffect(() => {
        if (moduleState.status !== 'scanning') { setScanElapsed(0); return; }
        const interval = setInterval(() => {
            if (scanStartRef.current > 0) {
                setScanElapsed(Math.floor((performance.now() - scanStartRef.current) / 1000));
            }
        }, 200);
        return () => clearInterval(interval);
    }, [moduleState.status]);

    // 接收「Windows 系统」体积的异步补算结果
    //
    // 【为什么这个监听要独立于扫描】
    // 后端扫完就把结果返回了（Windows 那项 size 是 0），9~16 秒后体积才算完并推
    // 这个事件。所以监听必须一直挂着，不能只挂在「扫描中」那段时间里 —— 否则事件
    // 到达时监听已经解绑了，数字永远补不上。
    //
    // 收到之后要做两件事：替换那一项的体积/文件数，然后**重新排序**。因为 Windows
    // 从 0 变成几十 GB 之后，它在「按大小」视图里应该排到最前面去。
    useEffect(() => {
        let dispose: (() => void) | null = null;
        let cancelled = false;

        const setup = async () => {
            const unlisten = await listen<WindowsVolumeBackfill>(
                WINDOWS_VOLUME_BACKFILL_EVENT,
                (event) => {
                    const { path, size, file_count, modified } = event.payload;
                    if (!path || size <= 0) return;
                    // 先把体积写回共享缓存，再更新界面。
                    //
                    // 【为什么必须写回缓存】
                    // 补算事件只发一次。如果只改组件 state，用户切到搬家页、或离开这一页
                    // 再回来（此时 handleScan 走的是缓存分支 getCachedUnits），读到的还是
                    // size=0 那份旧快照，而事件不会为它再发一遍 —— Windows 就永远停在
                    // 「正在计算体积…」。
                    //
                    // 【盘符必须从 path 里取，不能用界面上当前选中的盘】
                    // 补算要跑 9~16 秒，这几秒里用户完全可能切到别的盘去看。如果用
                    // 「当前选中」的盘，这份体积就会被写进另一个盘的缓存槽，用户在 D 盘
                    // 的结果里看到 C 盘的 Windows 大小。事件自带的 path（`C:\Windows`）
                    // 第一位就是盘符，用它才稳。
                    const driveFromPath = path.replace(/\\/g, '/').split('/')[0].slice(0, 1);
                    patchCachedUnit(driveFromPath || selectedDriveRef.current, path, {
                        size,
                        file_count,
                        // modified 可能为 null：null 时不覆盖缓存里的旧值（与下面更新 state 的口径一致）
                        ...(modified != null ? { modified } : {}),
                    });
                    setUnits((previous) => {
                        let matched = false;
                        // 路径比较：统一斜杠方向再小写。
                        // 【为什么不直接比字符串】后端在不同地方拼路径，可能给
                        // 单反斜杠或双反斜杠；只做小写比较会漏。把反斜杠统一成斜杠
                        // 再比较，形状差异就抹平了。
                        const normalize = (value: string) =>
                            value.replace(/\\/g, '/').toLowerCase();
                        const wanted = normalize(path);
                        const next = previous.map((unit) => {
                            if (normalize(unit.path) !== wanted) return unit;
                            matched = true;
                            return {
                                ...unit,
                                size,
                                file_count,
                                modified: modified ?? unit.modified,
                            };
                        });
                        // 没匹配到说明用户已经切走了或重新扫过了，直接原样返回不制造新数组
                        if (!matched) return previous;
                        // 体积变了要重排，否则 Windows 会一直卡在「0 字节」那个位置
                        return next.sort((left, right) => right.size - left.size);
                    });
                },
            );
            if (cancelled) {
                unlisten();
            } else {
                dispose = unlisten;
            }
        };

        setup();

        return () => {
            cancelled = true;
            if (dispose) dispose();
        };
    }, []);

    // 开始扫描 (带防抖 — scanningRef 防止重复触发)
    /**
     * 扫一个盘的单元清单。
     *
     * `force` 为真时一定是用户亲手点了「扫描」：他要看的是现在的盘，不能拿缓存糊弄。
     * 为假则是「切到这一页、发现另一个页面刚扫过同一个盘」，这时直接复用结果，
     * 省掉一次十几秒的全盘扫描。
     */
    const handleScan = useCallback(async (force = false) => {
        if (scanningRef.current) return;
        scanningRef.current = true;

        updateModuleState('bigFiles', { status: 'scanning', error: null });
        setUnits([]);
        setScanBackend('');
        setScanStage('');
        setBackendElapsedMs(0);
        setLocalElapsedMs(0);
        setScannedCount(0);
        setScanElapsed(0);
        scanStartRef.current = performance.now();
        setSelectedUnits(new Set());
        setExpandedUnits(new Set());
        setExpandedGroups(new Set());
        setCollapsedGroups(new Set());

        if (!selectedDrive) {
            scanningRef.current = false;
            updateModuleState('bigFiles', { status: 'idle', error: null });
            return;
        }

        try {
            // 搬家页可能刚扫过同一个盘。那份结果和这里要的完全一样（同一套单元判定），
            // 直接拿来用，不用再等十几秒重扫一遍。用户亲手点扫描时除外。
            const cached = force ? null : getCachedUnits(selectedDrive);
            if (cached) {
                setUnits(cached);
                const totalSize = cached.reduce(
                    (sum, unit) => (unit.unit_kind === 'link' ? sum : sum + unit.size),
                    0,
                );
                updateModuleState('bigFiles', {
                    status: 'done',
                    fileCount: cached.length,
                    totalSize,
                });
                setExpandedModule('bigFiles');
                return;
            }

            const results = await scanDiskUnits(selectedDrive);
            setUnits(results);
            setCachedUnits(selectedDrive, results);

            // 联接那一行的大小区的是「实体在目标盘有多大」，不是本盘占用；
            // 算进总量会凭空多出十几 GB，用户会以为自己盘满了。
            const totalSize = results.reduce(
                (sum, unit) => (unit.unit_kind === 'link' ? sum : sum + unit.size),
                0,
            );
            // 这一页的「发现」按单元算（一行一项），不是文件数：
            // 列表只有 20 行、统计条却写「发现 8 万个文件」，用户会以为漏扫了。
            updateModuleState('bigFiles', {
                status: 'done',
                fileCount: results.length,
                totalSize,
            });

            setExpandedModule('bigFiles');
        } catch (err) {
            console.error('扫描磁盘单元失败:', err);
            updateModuleState('bigFiles', { status: 'error', error: String(err) });
        } finally {
            setLocalElapsedMs(scanStartRef.current > 0 ? Math.round(performance.now() - scanStartRef.current) : 0);
            scanningRef.current = false;
        }
    }, [updateModuleState, setExpandedModule, selectedDrive]);

    // 监听一键扫描触发器
    useEffect(() => {
        if (oneClickScanTrigger > 0 && oneClickScanTrigger !== lastScanTriggerRef.current) {
            lastScanTriggerRef.current = oneClickScanTrigger;
            // 一键扫描是用户主动发起的，必须真扫：他按下按钮就是想要最新的盘面。
            handleScan(true);
        }
    }, [oneClickScanTrigger, handleScan]);

    // 停止扫描
    const handleStopScan = useCallback(async () => {
        try {
            await cancelDiskUnitScan();
            showToast({ type: 'info', title: t('bigFiles.scanStopped'), description: t('bigFiles.scanStoppedDesc') });
        } catch (err) {
            console.error('停止扫描失败:', err);
        }
    }, [showToast, t]);

    const handleSearchUnit = useCallback(async (path: string) => {
        try {
            // 搜索时带上完整路径，帮助用户在删除前确认这是什么。
            await openSearchUrl(t('bigFiles.searchQuery', { path }));
        } catch (err) {
            console.error('搜索单元用途失败:', err);
            showToast({
                type: 'error',
                title: t('openSearchFailed'),
                description: String(err),
            });
        }
    }, [showToast, t]);

    const copyPath = useCallback(async (path: string) => {
        try {
            await navigator.clipboard.writeText(path);
            showToast({ type: 'success', title: t('copyFilePathSuccess') });
        } catch (error) {
            showToast({ type: 'error', title: t('copyFilePathFailed'), description: String(error) });
        }
    }, [showToast, t]);

    /** 风险 5 不给删除入口；其余（含 4 可删但不建议）都能勾。 */
    const isLocked = useCallback((unit: DiskUnit) => unit.risk_level >= 5, []);

    /**
     * 这一项的体积是不是还在后台统计。
     *
     * 【为什么只认「Windows 系统」这一种】
     * 后端把 Windows 整棵树的体积改成异步补算（18 万文件要 9~16 秒），扫描刚返回时
     * 它 size/file_count 都是 0，等 `disk-unit-scan:windows-volume` 事件回来才替换。
     * 这段时间里界面要显示「正在计算体积…」而不是「0 B」。
     *
     * 后端所有单元里只有 Windows 是这种「先 0 占位、后台补算」的（System 单元只由
     * Windows 目录产生，见 disk_units.rs 的 unit_kind_of）。用「0 字节 + 路径第一层是
     * windows」两个条件一起判，比单看 size===0 稳 —— 万一别的单元真读到 0 也不会误显示。
     */
    const isSizePending = useCallback(
        (unit: DiskUnit) => unit.size === 0 && /^[a-z]:[\\/]windows$/i.test(unit.path),
        [],
    );

    const toggleUnitSelection = useCallback((unit: DiskUnit) => {
        // 不能选的项点了没反应：界面上已经写着原因，比弹框打断更省事。
        if (isLocked(unit)) return;
        setSelectedUnits((prev) => {
            const next = new Set(prev);
            if (next.has(unit.path)) {
                next.delete(unit.path);
            } else {
                next.add(unit.path);
            }
            return next;
        });
    }, [isLocked]);

    const toggleUnitExpanded = useCallback((path: string) => {
        setExpandedUnits((prev) => {
            const next = new Set(prev);
            if (next.has(path)) {
                next.delete(path);
            } else {
                next.add(path);
            }
            return next;
        });
    }, []);

    const selectableUnits = units.filter((unit) => !isLocked(unit));

    // 「全选」只在能选的项里选。锁定项永远进不来 ——
    // 否则全选就成了绕过限制的后门（清理页的「全选」踩过这个坑）。
    const toggleSelectAll = useCallback(() => {
        if (selectedUnits.size === selectableUnits.length && selectableUnits.length > 0) {
            setSelectedUnits(new Set());
        } else {
            setSelectedUnits(new Set(selectableUnits.map((unit) => unit.path)));
        }
    }, [selectedUnits.size, selectableUnits]);

    // 选中项汇总：大小按单元体积，条数按单元数（列表一行一项）
    const selectedList = units.filter((unit) => selectedUnits.has(unit.path));
    const selectedSize = selectedList.reduce((sum, unit) => sum + unit.size, 0);
    const selectedFileCount = selectedList.reduce((sum, unit) => sum + unit.file_count, 0);

    // 「可以清」必须是用户真能删掉的那部分：锁定项积起来会让这个数字虚高。
    const cleanableSize = units.reduce(
        (sum, unit) => (isLocked(unit) ? sum : sum + unit.size),
        0,
    );

    // 选中里有没有「可删但不建议」的：有的话确认弹窗要换一套更重的措辞。
    const riskySelected = selectedList.filter((unit) => unit.risk_level === 4);
    /** 选中里的「已在别处」联接，决定确认框要不要专门讲清「删的是指路牌」。 */
    const linkSelected = selectedList.filter((unit) => unit.unit_kind === 'link');

    // 执行删除
    const handleDelete = useCallback(async () => {
        const targets = units.filter(
            (unit) => selectedUnits.has(unit.path) && !isLocked(unit),
        );
        // 一个单元就是一条路径：目录删整个目录，散落的文件删那个文件。
        const paths = targets.map((unit) => unit.path);
        if (paths.length === 0) return;

        setIsDeleting(true);

        try {
            // 这一页删的是整块软件、游戏和资料，动辄几十 GB。走回收区有两个硬伤：
            // 回收区上限只有 20GB（装不下一个大游戏，会直接报「回收区已满」），
            // 而且「放进回收区」不释放任何空间 —— 用户点了卸载、磁盘还剩那么多，
            // 这个功能就白做了。所以这里直接永久删除，用确认弹窗把后果讲清楚。
            const result = await deleteFiles(paths, false);

            // 记录清理日志（所有操作都记录）
            const failedPathSet = new Set(result.failed_files?.map((f) => f.path) || []);
            const logEntries: CleanupLogEntryInput[] = paths.map((path) => {
                const unit = targets.find((item) => item.path === path);
                const failedFile = result.failed_files?.find((f) => f.path === path);
                return {
                    category: '深度清理',
                    path,
                    size: unit?.size || 0,
                    success: !failedPathSet.has(path),
                    error_message: failedFile?.reason,
                };
            });
            recordCleanupAction(logEntries).catch((err) => {
                console.warn('记录清理日志失败:', err);
            });

            // 直接永久删除，所以「成功」就是 success_count，释放的就是 freed_size。
            // 不再有「移进回收区」这个中间态 —— 那既不释放空间，也装不下几十 GB 的游戏。
            const doneCount = result.success_count;
            const failedCount = result.failed_count;

            if (failedCount === 0) {
                showToast({
                    type: 'success',
                    title: t('bigFiles.unitsDeleted', { count: doneCount }),
                    description: t('bigFiles.deleteFreedDesc', { size: formatSize(result.freed_size) }),
                });
            } else if (doneCount === 0) {
                showToast({
                    type: 'error',
                    title: t('bigFiles.deleteFailed'),
                    description: t('bigFiles.deleteFailedDesc', { count: failedCount }),
                });
            } else {
                showToast({
                    type: 'warning',
                    title: t('bigFiles.deletePartial'),
                    description: t('bigFiles.deletePartialDesc', { success: doneCount, failed: result.failed_count }),
                });
            }

            // 从列表里移除已经处理掉的单元，以返回结果为准重建状态。
            // 整块删的只要有一个文件失败，这块就留着 —— 否则用户会以为删干净了，
            // 实际软件目录还残缺在那里。
            if (doneCount > 0) {
                const removedPaths = new Set(
                    targets
                        .filter((unit) => !failedPathSet.has(unit.path))
                        .map((unit) => unit.path),
                );

                const remaining = units.filter((unit) => !removedPaths.has(unit.path));
                setUnits(remaining);
                // 共享缓存里也摘掉这些 —— 否则切到搬家页，它还拿旧清单，
                // 上面列着刚被删掉的目录，一点「搬走」就报路径不存在。
                invalidateCachedUnits(selectedDrive, Array.from(removedPaths));
                setSelectedUnits(new Set());
                setExpandedUnits(new Set());

                updateModuleState('bigFiles', {
                    fileCount: remaining.length,
                    totalSize: remaining.reduce((sum, unit) => sum + unit.size, 0),
                });

                triggerHealthRefresh();
            }
        } catch (err) {
            console.error('删除磁盘单元失败:', err);
            showToast({
                type: 'error',
                title: t('bigFiles.deleteFailed'),
                description: String(err),
            });
        } finally {
            setIsDeleting(false);
        }
    }, [selectedUnits, units, isLocked, updateModuleState, triggerHealthRefresh, showToast, t]);

    // 排序。锁定项永远排后面 —— 这一页是来腾地方的，首屏摆一堆点不动的项等于让用户白翻。
    const sortedUnits = useMemo(() => {
        const copy = [...units];
        copy.sort((a, b) => {
            const aLocked = isLocked(a);
            const bLocked = isLocked(b);
            if (aLocked !== bLocked) return aLocked ? 1 : -1;
            if (sortMode === 'size') {
                if (b.size !== a.size) return b.size - a.size;
                return a.name.localeCompare(b.name);
            }
            // 「最久没用」：modified 为 null（读不到时间）的排最后，别当成年份最早
            const aIdle = a.modified ?? Number.MAX_SAFE_INTEGER;
            const bIdle = b.modified ?? Number.MAX_SAFE_INTEGER;
            if (aIdle !== bIdle) return aIdle - bIdle;
            return b.size - a.size;
        });
        return copy;
    }, [units, sortMode, isLocked]);

    // 分成五栏：要卸载的软件 / 已在别的盘 / 无关的大文件 / 缓存 / 照片文档。
    // 顺序固定，某一栏为空就整栏不显示 —— 空栏只会让人以为扫漏了。
    const groupSections = useMemo(() => {
        const buckets = new Map<UnitGroupKey, DiskUnit[]>();
        for (const unit of sortedUnits) {
            // 「只看能放心删的」打开时，risk 4（不建议删）的项不进任何一栏。
            // 判断在分组之前做，这样栏头的「N 项」和底下实际摆出来的行数一致 ——
            // 只在渲染时跳过，栏头会写着 29 项却只显示 8 行，用户会以为列表出错。
            if (hideRisky && unit.risk_level === 4) continue;
            const key = unitGroupOf(unit);
            const list = buckets.get(key);
            if (list) list.push(unit);
            else buckets.set(key, [unit]);
        }
        return UNIT_GROUP_ORDER
            .map((key) => ({ key, units: buckets.get(key) ?? [] }))
            .filter((section) => section.units.length > 0);
    }, [sortedUnits, hideRisky]);

    /**
     * 把一栏拆成「大头」和「小项」两段 —— 实现搬到 `unitGroups.splitLargeSection`，
     * 和搬家页共用一份，避免两边各写一个 20MB 分界而慢慢走样。
     */
    const splitSection = useCallback(
        (list: DiskUnit[]) => splitLargeSection(list),
        [],
    );

    // 被这个开关藏起来的条数，摆在开关旁边；用户才知道自己少看了多少东西。
    const hiddenRiskyCount = useMemo(
        () => (hideRisky ? units.filter((unit) => unit.risk_level === 4).length : 0),
        [units, hideRisky],
    );

    const expandGroupList = useCallback((key: UnitGroupKey) => {
        setExpandedGroups((prev) => new Set(prev).add(key));
    }, []);

    const toggleGroupCollapsed = useCallback((key: UnitGroupKey) => {
        setCollapsedGroups((prev) => {
            const next = new Set(prev);
            if (next.has(key)) next.delete(key);
            else next.add(key);
            return next;
        });
    }, []);

    const isExpanded = expandedModule === 'bigFiles';
    // 页面模式由当前模块控制可见性，卡片模式则沿用手风琴展开状态，确保操作区跟随各自结果。
    const shouldShowOperationToolbar = layoutMode === 'pages' ? isPageActive : isExpanded;
    const isScanning = moduleState.status === 'scanning';
    // 后端没报耗时（或报了 0）时退回本地墙钟，避免显示「0 毫秒」。
    const finalElapsedMs = backendElapsedMs > 0 ? backendElapsedMs : localElapsedMs;
    const displayElapsedSeconds = isScanning
        ? scanElapsed
        : Math.round(finalElapsedMs / 1000);
    // 后端所有进度分支都提供稳定 stage，未知阶段统一回退到本地化提示，避免显示历史中文 message。
    const localizedScanStage = scanStage
        ? t(`bigFilesStages.${scanStage}`, { defaultValue: t('bigFiles.detecting') })
        : t('bigFiles.detecting');
    const driveSelector = (
        <div className="flex items-center gap-2 shrink-0" onClick={(event) => event.stopPropagation()}>
            <Select
                value={selectedDrive}
                options={driveOptions}
                onChange={handleDriveChange}
                size="sm"
                disabled={isScanning}
                /* 不写死 w-28：那点宽度只够放下「C: · A」，卷标会被截成省略号。 */
                widthClass="w-auto min-w-[7rem]"
            />
        </div>
    );

    if (shouldSkipInactivePageRender(layoutMode, isPageActive) && !isDeleting && !showDeleteConfirm) {
        return null;
    }

    return (
        <>
            {/* 删除确认弹窗 */}
            <ConfirmDialog
                isOpen={showDeleteConfirm}
                title={t('bigFiles.confirmGroupsTitle')}
                description={t('bigFiles.confirmUnitsDesc', {
                    units: selectedUnits.size,
                    count: selectedFileCount,
                    size: formatSize(selectedSize),
                })}
                warning={
                    // 选中里混着「已在别处」的联接时，最要紧的是说清：删掉的是那根
                    // 指路牌，实体还在别的盘上、一点空间都不会腾出来，但对应的软件
                    // 从此找不到自己的数据。不说这句，用户会以为这部分体积真能清掉。
                    linkSelected.length > 0
                        ? t('bigFiles.confirmLinkWarning', { count: linkSelected.length })
                        : riskySelected.length > 0
                            ? t('bigFiles.confirmRiskyWarning', { count: riskySelected.length })
                            : t('largeFileDeleteWarning')
                }
                confirmText={t('confirmDelete')}
                cancelText={t('cancel')}
                onConfirm={() => {
                    setShowDeleteConfirm(false);
                    handleDelete();
                }}
                onCancel={() => setShowDeleteConfirm(false)}
                isDanger
            />

            <ModuleCard
                variant={layoutMode === 'pages' ? 'page' : 'card'}
                forceExpanded={layoutMode === 'pages'}
                id="bigFiles"
                title={navT('bigFiles')}
                description={selectedDriveLabel ? `${navT('bigFilesDesc')} (${selectedDriveLabel})` : navT('bigFilesDesc')}
                icon={<FileBox className="w-6 h-6 text-[var(--brand-green)]" />}
                status={moduleState.status}
                fileCount={moduleState.fileCount}
                totalSize={moduleState.totalSize}
                expanded={isExpanded}
                onToggleExpand={() => setExpandedModule(isExpanded ? null : 'bigFiles')}
                onScan={() => handleScan(true)}
                error={moduleState.error}
                /* 盘符选择器放 headerExtra 而不是 titleExtra：标题行塞进一个下拉后整条
                   flex-wrap 会换行，头部从 91px 涨到 100px，和另外几个页面差一行。 */
                headerExtra={
                    <>
                        {driveSelector}
                        {isScanning && (
                            <button
                                onClick={handleStopScan}
                                className="flex items-center gap-1.5 px-3 py-1.5 bg-amber-500/10 hover:bg-amber-500/20 rounded-lg fs-xs font-medium text-amber-600 transition"
                            >
                                <StopCircle className="w-3.5 h-3.5" />
                                {t('stop')}
                            </button>
                        )}
                    </>
                }
                allowStickyContent
                /* 这一页列的是用户自己的东西，不能沿用"可以清"这个默认徽章 ——
                   那等于替用户判断这些软件都能删。 */
                doneBadgeText={t('bigFiles.doneBadge')}
            >
                {/* 删除进度改挂在悬浮操作区上：那是 position: fixed 的层，
                    不占文档流，所以列表既不被撑开也没有位移。 */}
                {/* pb-20：底部操作条是 fixed 悬浮层，末端留白免得最后一行被它压住 */}
                <div className="space-y-3">
                    {/* 搬家已经拆成标签条上的独立一栏（MoveModule），这里只负责删。 */}
                    {shouldShowOperationToolbar && units.length > 0 && !isScanning && (
                        <ModuleOperationToolbar
                            moduleId="bigFiles"
                            busy={isDeleting}
                            busyContent={
                                <ModuleDeleteProgress
                                    variant="floating"
                                    phaseLabel={t('bigFiles.deleting')}
                                    progressLabel={t('bigFiles.deletingDesc', { count: selectedFileCount.toLocaleString() })}
                                />
                            }
                        >
                            <button
                                onClick={() => setHideRisky((current) => !current)}
                                title={t('bigFiles.hideRiskyHint')}
                                className={`module-operation-toolbar__button ${hideRisky ? 'module-operation-toolbar__button--active' : 'module-operation-toolbar__button--muted'}`}
                            >
                                {hideRisky ? t('bigFiles.showRisky') : t('bigFiles.hideRisky')}
                                {hideRisky && hiddenRiskyCount > 0 && ` (${hiddenRiskyCount})`}
                            </button>
                            <button
                                onClick={toggleSelectAll}
                                className="module-operation-toolbar__button module-operation-toolbar__button--muted"
                            >
                                {selectedUnits.size === selectableUnits.length && selectableUnits.length > 0
                                    ? t('deselectAll')
                                    : t('selectAll')}
                            </button>
                            <button
                                onClick={() => setShowDeleteConfirm(true)}
                                disabled={selectedUnits.size === 0}
                                className="module-operation-toolbar__button module-operation-toolbar__button--danger"
                            >
                                <Trash2 className="w-3.5 h-3.5" />
                                {t('bigFiles.cleanGroups', { count: selectedUnits.size })}
                            </button>
                        </ModuleOperationToolbar>
                    )}

                    {/* 只有「已经有结果、又点了重新扫」这种情况才需要这条细进度条：
                        此时下面是旧列表（用户要保住参照），扫描块不出现，进度得有地方说。
                        首次扫描时进度全由下面的扫描块表达，这里不再重复一条。 */}
                    {isScanning && units.length > 0 && (
                        <div className={`px-4 py-2 rounded-lg fs-xs flex items-center gap-2 ${
                            scanBackend === 'mft' ? 'bg-[var(--brand-green-10)]' : 'bg-[var(--bg-hover)]'
                        }`}>
                            {/* 左边这段必须单独包一层：truncate 带 overflow-hidden，会把浮层裁掉 */}
                            <div className="truncate flex items-center gap-3 min-w-0 flex-1">
                                <span className="truncate text-[var(--fg-muted)]">
                                    {`${t('bigFiles.scanningPrefix')} ${localizedScanStage}`}
                                </span>
                                {scanBackend && (
                                    <span className={`shrink-0 fs-2xs px-1.5 py-0.5 rounded font-medium ${
                                        scanBackend === 'mft'
                                            ? 'bg-[var(--brand-green)] text-white'
                                            : 'bg-[var(--bg-hover)] text-[var(--text-muted)]'
                                    }`}>
                                        {scanBackend === 'mft' ? t('bigFiles.mftFullScan') : t('bigFiles.normalScan')}
                                    </span>
                                )}
                                <span className="shrink-0 text-[var(--fg-faint)]">{t('fileCount', { count: scannedCount.toLocaleString() })}</span>
                                {displayElapsedSeconds > 0 && (
                                    <span className="shrink-0 text-[var(--fg-faint)]">{displayElapsedSeconds}s</span>
                                )}
                            </div>
                            <ScanTimingPopover
                                groups={scanDetail ? [{ title: '', rows: [], note: scanDetail }] : []}
                            />
                        </div>
                    )}

                    {/* 「这次扫得慢，提权能快很多」。
                        只有「结果已出（status=done）+ 走的是 walkdir + 耗时超 60 秒 + 非管理员」
                        才显示，且同一次会话只提示一次。判定逻辑都在组件内部，这里只负责摆位置：
                        放在统计条之前、操作条之后，不挡列表也不打断操作。 */}
                    <AdminSpeedHint
                        scanBackend={scanBackend}
                        elapsedMs={finalElapsedMs}
                        visible={moduleState.status === 'done' && !isScanning && !isDeleting}
                    />

                    {/* 统计条：和聊天缓存/卸载残留共用同一个四格组件，
                        位置固定在操作条之后、列表之前，切标签时第一块内容才一致。
                        删除期间不显示 —— 那批数字是"删除前"的，继续摆着会让人以为没删干净。 */}
                    {!isScanning && !isDeleting && units.length > 0 && (
                        <ModuleStatStrip
                            // 列表一行是一个单元（一个软件 / 一个资料目录），勾选也按项勾。
                            foundCount={units.length}
                            foundLabel={t('bigFiles.foundLabel')}
                            cleanableSize={cleanableSize}
                            selectedCount={selectedUnits.size}
                            selectedLabel={t('bigFiles.selectedLabel')}
                            selectedSize={selectedSize}
                            durationMs={finalElapsedMs}
                            durationDetail={
                                <span className="flex items-center gap-1.5">
                                    {scanBackend && (
                                        <span className={`fs-2xs px-1.5 py-0.5 rounded font-medium ${
                                            scanBackend === 'mft'
                                                ? 'bg-[var(--brand-green)] text-white'
                                                : 'bg-[var(--bg-hover)] text-[var(--text-muted)]'
                                        }`}>
                                            {scanBackend === 'mft' ? t('bigFiles.mftFullScan') : t('bigFiles.normalScan')}
                                        </span>
                                    )}
                                    <ScanTimingPopover
                                        groups={scanDetail ? [{ title: '', rows: [], note: scanDetail }] : []}
                                    />
                                </span>
                            }
                        />
                    )}

                    {/* 排序。只在有数据时出现 —— 空列表上摆排序按钮没有意义。 */}
                    {units.length > 0 && !isScanning && (
                        <div className="px-4 py-2 rounded-lg bg-[var(--bg-hover)] fs-xs flex items-center gap-2 flex-wrap">
                            <span className="flex items-center gap-1 text-[var(--fg-muted)] shrink-0">
                                <ArrowUpDown className="w-3.5 h-3.5" />
                                {t('bigFiles.sortBy')}
                            </span>
                            <div className="flex items-center gap-1 shrink-0">
                                <button
                                    onClick={() => setSortMode('size')}
                                    className={`px-2 py-0.5 rounded-md transition ${
                                        sortMode === 'size'
                                            ? 'bg-[var(--brand-green)] text-white'
                                            : 'bg-[var(--bg-hover)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)]'
                                    }`}
                                >
                                    {t('bigFiles.sortBySize')}
                                </button>
                                <button
                                    onClick={() => setSortMode('idle')}
                                    className={`px-2 py-0.5 rounded-md transition ${
                                        sortMode === 'idle'
                                            ? 'bg-[var(--brand-green)] text-white'
                                            : 'bg-[var(--bg-hover)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)]'
                                    }`}
                                >
                                    {t('bigFiles.sortByIdle')}
                                </button>
                            </div>
                        </div>
                    )}

                    {/* 空状态 */}
                    {moduleState.status === 'idle' && units.length === 0 && (
                        <div>
                            <EmptyState
                                illustration="/mascot/hello.png"
                                illustrationAlt=""
                                title={t('notScannedLargeFiles')}
                                description={t('bigFiles.emptyDesc')}
                            />
                        </div>
                    )}

                    {/* 扫完但一个都没找到。这条分支必须存在：status 变成 done、
                        units 是空数组时，上面 idle 不命中、扫描块不命中、列表也不渲染 ——
                        整页一片空白，用户只会以为功能坏了。 */}
                    {moduleState.status === 'done' && units.length === 0 && (
                        <div>
                            <EmptyState
                                illustration="/mascot/cheer.png"
                                illustrationAlt=""
                                title={t('nothingToClean')}
                                description={t('bigFiles.noResultDesc')}
                            />
                        </div>
                    )}

                    {/* 扫到了东西，但「只看能放心删的」把每一项都藏了起来。
                        这时列表为空、上面两条空状态也都不命中 —— 必须专门说一句，
                        否则用户面对一片空白，只会以为刚才那次扫描根本没结果。 */}
                    {moduleState.status === 'done' && units.length > 0 && groupSections.length === 0 && (
                        <div>
                            <EmptyState
                                illustration="/mascot/cheer.png"
                                illustrationAlt=""
                                title={t('bigFiles.allRiskyTitle')}
                                description={t('bigFiles.allRiskyDesc', { count: units.length })}
                            />
                        </div>
                    )}

                    {/* 扫描中状态 */}
                    {isScanning && units.length === 0 && (
                        <div className="module-scan-progress-area flex flex-col items-center justify-center p-5 text-center sm:p-6">
                            <div className="w-14 h-14 bg-[var(--brand-green-10)] rounded-2xl flex items-center justify-center mb-3">
                                <Loader2 className="w-7 h-7 text-[var(--brand-green)] animate-spin" />
                            </div>
                            {scanBackend === 'mft' && (
                                <span className="mb-2 px-3 py-1 rounded-full fs-xs font-semibold bg-[var(--brand-green-10)] text-[var(--brand-green)] border border-[var(--brand-green-20)]">
                                    {t('bigFiles.mftFullScan')}
                                </span>
                            )}
                            <p className="fs-sm font-medium text-[var(--fg-secondary)]">
                                {scanBackend === 'mft' ? t('bigFiles.mftScanning', { drive: selectedDriveLabel })
                                    : scanBackend === 'walkdir' ? t('bigFiles.walkdirScanning', { drive: selectedDriveLabel })
                                        : t('scanningShort')}
                            </p>
                            <p className="fs-xs text-[var(--fg-muted)] mt-1">
                                {t('bigFiles.engineLabel')}: {scanBackend === 'mft' ? t('bigFiles.mft') : scanBackend === 'walkdir' ? t('bigFiles.walkdir') : t('bigFiles.detecting')}
                            </p>

                            {/* 【为什么要单独把「已处理文件数」做大】
                                之前这个数字缩在 fs-xs + fg-faint 的一行小字里，和阶段文案挤在一起，
                                用户根本注意不到，于是觉得「界面卡住了、没在动」。文件数是扫描时唯一
                                持续增长的量，它跳动就是「我在干活」最直接的信号 —— 所以提到主视觉：
                                大字号、品牌色、数字位宽固定（tabular-nums），一秒钟跳好几次。 */}
                            <div className="mt-4 flex items-baseline justify-center gap-2 tabular-nums">
                                <span className="fs-xl font-bold text-[var(--brand-green)]">
                                    {scannedCount.toLocaleString()}
                                </span>
                                <span className="fs-xs text-[var(--fg-muted)]">{t('files')}</span>
                                {displayElapsedSeconds > 0 && (
                                    <span className="fs-xs text-[var(--fg-faint)] ml-1">{displayElapsedSeconds}s</span>
                                )}
                            </div>

                            {/* 滚动条纹：拿不到总量、画不出确定进度条，就用一条一直在走的斜纹
                                表达「在动」。纯 CSS 背景位移，不占 JS 帧。 */}
                            <div className="mt-3 w-full max-w-sm h-1.5 rounded-full overflow-hidden bg-[var(--bg-hover)]">
                                <div className="h-full w-full animate-scan-stripes" />
                            </div>

                            {localizedScanStage && (
                                <p className="fs-xs text-[var(--fg-faint)] mt-2 max-w-md truncate">
                                    {localizedScanStage}
                                </p>
                            )}
                            {scanDetail && (
                                <p className="fs-2xs text-[var(--fg-faint)] mt-1 flex items-center gap-1">
                                    <ScanTimingPopover groups={[{ title: '', rows: [], note: scanDetail }]} />
                                    <span className="truncate max-w-md">{scanDetail}</span>
                                </p>
                            )}
                        </div>
                    )}

                    {/* 单元列表：按「这是什么东西」分成五栏。
                        用户来这一页通常只关心其中一类 —— 想卸载软件的看第一栏，
                        想腾空间的看第三栏，找照片的看最后一栏。混成一长串就得自己筛。

                        判定用 `groupSections.length > 0` 而不是 `units.length > 0`：
                        开了「只看能放心删的」之后，如果这份清单里每一项都是「不建议删」，
                        分组结果会是空的，可 `units` 仍有内容 —— 用 units 判就会渲染一个
                        空的容器，整页一片空白，用户只会以为功能坏了。 */}
                    {groupSections.length > 0 && (
                        <div className="space-y-5">
                            {groupSections.map((section) => {
                                const collapsed = collapsedGroups.has(section.key);
                                const listExpanded = expandedGroups.has(section.key);
                                const smallExpanded = expandedSmall.has(section.key);
                                const sectionSize = section.units.reduce((sum, unit) => sum + unit.size, 0);
                                // 大文件栏再切一刀：20MB 以上直接列，以下的收进「零碎小项」。
                                // 其它栏（软件/缓存/照片）本来就没那么多，不用切。
                                const { big, small } = section.key === 'large'
                                    ? splitSection(section.units)
                                    : { big: section.units, small: [] as DiskUnit[] };
                                const shown = listExpanded ? big : big.slice(0, GROUP_PAGE_SIZE);
                                const hidden = big.length - shown.length;

                                return (
                                    <div key={section.key} className="space-y-2">
                                        {/* 栏头：名字 + 多少项 + 合计多大。点一下收起，不想看的那栏不占屏幕。 */}
                                        <div className="flex items-center gap-2 px-1">
                                            <button
                                                onClick={() => toggleGroupCollapsed(section.key)}
                                                className="flex items-center gap-1.5 fs-sm font-semibold text-[var(--fg-primary)] hover:text-[var(--brand-green)] transition"
                                            >
                                                <ExpandChevron expanded={!collapsed} />
                                                {t(unitGroupLabelKey(section.key))}
                                            </button>
                                            <span className="fs-2xs text-[var(--fg-muted)]">
                                                {t('bigFiles.groupSummary', {
                                                    count: section.units.length,
                                                    size: formatSize(sectionSize),
                                                })}
                                            </span>
                                            {/* 小项有多少个也写在这儿：用户不用展开就知道还剩多少杂物。 */}
                                            {small.length > 0 && (
                                                <span className="fs-2xs text-[var(--fg-faint)]">
                                                    {t('bigFiles.smallItemsHint', { count: small.length })}
                                                </span>
                                            )}
                                        </div>

                                        {!collapsed && shown.map((unit) => {
                                            const locked = isLocked(unit);
                                            const extensions = unit.top_extensions.length > 0
                                                ? unit.top_extensions.map(([ext]) => `.${ext}`).join(' / ')
                                                : '';

                                            return (
                                                <UnitRow
                                                    key={unit.path}
                                                    unit={unit}
                                                    locked={locked}
                                                    sizeComputing={isSizePending(unit)}
                                                    selected={selectedUnits.has(unit.path)}
                                                    open={expandedUnits.has(unit.path)}
                                                    kindLabel={t(unitKindLabelKey(unit, section.key))}
                                                    scopeLabel={
                                                        // 联接一行说的是「东西不在本盘」，
                                                        // 拿文件数当说法会让人以为这里还占着空间
                                                        unit.unit_kind === 'loose_file'
                                                            ? t('bigFiles.unitScopeFile')
                                                            : unit.unit_kind === 'link'
                                                                ? t('bigFiles.unitScopeLink', { path: unit.link_target ?? '' })
                                                                : t('bigFiles.unitScopeDir', { count: unit.file_count.toLocaleString() })
                                                    }
                                                    extensions={extensions}
                                                    labels={{
                                                        blocked: t('bigFiles.unitBlockedSystem'),
                                                        riskyBadge: t('bigFiles.unitRiskyBadge'),
                                                        riskyHint: t('bigFiles.unitRiskyHint'),
                                                        extensions: t('bigFiles.unitExtensions', { ext: '{{ext}}' }),
                                                        detailPath: t('bigFiles.unitDetailPath'),
                                                        detailSize: t('bigFiles.unitDetailSize'),
                                                        detailExtensions: t('bigFiles.unitDetailExtensions'),
                                                        linkTarget: t('bigFiles.unitLinkTarget', { path: '{{path}}' }),
                                                        openInFolder: t('openInFolder'),
                                                        copyPath: t('copyFilePath'),
                                                        search: t('searchDeletionAdvice'),
                                                        expand: t('bigFiles.groupExpand'),
                                                        collapse: t('bigFiles.groupCollapse'),
                                                        computingSize: t('bigFiles.unitSizeComputing'),
                                                    }}
                                                    onToggleSelect={() => toggleUnitSelection(unit)}
                                                    onToggleExpand={() => toggleUnitExpanded(unit.path)}
                                                    onOpenInFolder={() => void openInFolder(unit.path)}
                                                    onCopyPath={() => void copyPath(unit.path)}
                                                    onSearch={() => void handleSearchUnit(unit.path)}
                                                />
                                            );
                                        })}

                                        {/* 这一栏还有多少没摆出来。不做分页器 —— 用法是"从上往下挑几坨大的"。 */}
                                        {!collapsed && hidden > 0 && (
                                            <div className="text-center">
                                                <button
                                                    onClick={() => expandGroupList(section.key)}
                                                    className="px-3 py-1.5 rounded-lg fs-xs font-medium bg-[var(--bg-hover)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)] transition"
                                                >
                                                    {t('bigFiles.showMoreGroups', { count: hidden })}
                                                </button>
                                            </div>
                                        )}

                                        {/* 零碎小项：20MB 以下的一堆，默认收起。
                                            用户想「看还有什么」时再展开，平时不占屏幕。 */}
                                        {!collapsed && small.length > 0 && (
                                            <div>
                                                <button
                                                    onClick={() => {
                                                        setExpandedSmall((prev) => {
                                                            const next = new Set(prev);
                                                            if (next.has(section.key)) next.delete(section.key);
                                                            else next.add(section.key);
                                                            return next;
                                                        });
                                                    }}
                                                    className="flex items-center gap-1.5 px-1 fs-2xs text-[var(--fg-muted)] hover:text-[var(--brand-green)] transition"
                                                >
                                                    <ExpandChevron expanded={smallExpanded} />
                                                    {smallExpanded
                                                        ? t('bigFiles.smallItemsHide', { count: small.length })
                                                        : t('bigFiles.smallItemsShow', { count: small.length })}
                                                </button>
                                                {smallExpanded && (
                                                    <div className="mt-2 space-y-2">
                                                        {small.map((unit) => {
                                                            const locked = isLocked(unit);
                                                            const extensions = unit.top_extensions.length > 0
                                                                ? unit.top_extensions.map(([ext]) => `.${ext}`).join(' / ')
                                                                : '';
                                                            return (
                                                                <UnitRow
                                                                    key={unit.path}
                                                                    unit={unit}
                                                                    locked={locked}
                                                                    sizeComputing={isSizePending(unit)}
                                                                    selected={selectedUnits.has(unit.path)}
                                                                    open={expandedUnits.has(unit.path)}
                                                                    kindLabel={t(unitKindLabelKey(unit, section.key))}
                                                                    scopeLabel={
                                                                        unit.unit_kind === 'loose_file'
                                                                            ? t('bigFiles.unitScopeFile')
                                                                            : unit.unit_kind === 'link'
                                                                                ? t('bigFiles.unitScopeLink', { path: unit.link_target ?? '' })
                                                                                : t('bigFiles.unitScopeDir', { count: unit.file_count.toLocaleString() })
                                                                    }
                                                                    extensions={extensions}
                                                                    labels={{
                                                                        blocked: t('bigFiles.unitBlockedSystem'),
                                                                        riskyBadge: t('bigFiles.unitRiskyBadge'),
                                                                        riskyHint: t('bigFiles.unitRiskyHint'),
                                                                        extensions: t('bigFiles.unitExtensions', { ext: '{{ext}}' }),
                                                                        detailPath: t('bigFiles.unitDetailPath'),
                                                                        detailSize: t('bigFiles.unitDetailSize'),
                                                                        detailExtensions: t('bigFiles.unitDetailExtensions'),
                                                                        linkTarget: t('bigFiles.unitLinkTarget', { path: '{{path}}' }),
                                                                        openInFolder: t('openInFolder'),
                                                                        copyPath: t('copyFilePath'),
                                                                        search: t('searchDeletionAdvice'),
                                                                        expand: t('bigFiles.groupExpand'),
                                                                        collapse: t('bigFiles.groupCollapse'),
                                                                        computingSize: t('bigFiles.unitSizeComputing'),
                                                                    }}
                                                                    onToggleSelect={() => toggleUnitSelection(unit)}
                                                                    onToggleExpand={() => toggleUnitExpanded(unit.path)}
                                                                    onOpenInFolder={() => void openInFolder(unit.path)}
                                                                    onCopyPath={() => void copyPath(unit.path)}
                                                                    onSearch={() => void handleSearchUnit(unit.path)}
                                                                />
                                                            );
                                                        })}
                                                    </div>
                                                )}
                                            </div>
                                        )}
                                    </div>
                                );
                            })}
                        </div>
                    )}
                </div>
            </ModuleCard>
        </>
    );
}

export default BigFilesModule;
