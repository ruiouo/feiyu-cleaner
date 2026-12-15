// ============================================================================
// 搬家面板（挂在独立的「搬家」模块里）
//
// 为什么和「深度清理」分开：搬家的语义是"把这个盘的东西挪到别的盘，
// 腾出空间但东西还在"，而深度清理是"挑出来删掉"。两者扫的是同一批东西，
// 但操作和风险完全不同 —— 早先当成子标签塞在清理页里，结果想搬家的人以为
// 点进去就要删东西，不敢用；想清空间的人又被一堆搬家选项劝退。
// 现在它是标签条上的独立一栏，和深度清理平级。
//
// 列表与深度清理完全同源：同一套扫描、同一套五栏分组、同一档大文件折叠。
// 唯一的不同是动作 —— 那边删，这边搬（原位置留联接，随时能搬回）。
// ============================================================================

import { useState, useCallback, useEffect, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Loader2, FolderOutput, Package, Folder, ArrowUpDown, StopCircle } from 'lucide-react';
import { listen } from '@tauri-apps/api/event';
import { ModuleOperationToolbar } from '../ModuleOperationToolbar';
import { ModuleDeleteProgress } from '../ModuleDeleteProgress';
import { ModuleStatStrip } from '../ModuleStatStrip';
import { ConfirmDialog } from '../ConfirmDialog';
import { SelectCheckbox } from '../ui/SelectCheckbox';
import { RiskBadge } from '../ui/RiskBadge';
import { ExpandChevron } from '../ui/ExpandChevron';
import {
    UNIT_GROUP_ORDER,
    unitGroupLabelKey,
    unitGroupOf,
    splitLargeSection,
    type UnitGroupKey,
} from '../../utils/unitGroups';
import { EmptyState } from '../EmptyState';
import { AdminSpeedHint } from '../AdminSpeedHint';
import { Select } from '../ui/Select';
import type { DiskUnit } from '../../types';
import {
    DriveSelect,
    defaultDriveLetter,
    driveOptionLabel,
    driveOptionTitle,
    normalizeDriveLetter,
    useLocalDrives,
} from '../ui/DriveSelect';
import { useToast } from '../Toast';
import { getCachedUnits, invalidateCachedUnits, setCachedUnits, patchCachedUnit } from '../../utils/diskUnitCache';
import { canMoveUnit } from '../../utils/movableUnit';
import {
    scanDiskUnits,
    moveDiskUnits,
    cancelDiskUnitMove,
    cancelDiskUnitScan,
    restoreMovedUnit,
    listMovedItems,
    restoreAllMoved,

    type UnitMoveFailure,
    type UnitMoveResult,

    type MovedItem,
    type RevertResult,
} from '../../api/commands';
import { formatSize, formatDate } from '../../utils/format';

// Rust 命令接上之前先用 mock，接好后置 false。放文件顶部：这是整个面板唯一需要改的开关。
const MOVE_USE_MOCK = false;

/** `disk-unit-scan:progress` 事件的负载。后端逐盘、逐阶段推，这里只取文案。 */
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
 * 统计 C:\Windows 整棵树要 9~16 秒，扫描不等它：Windows 那项先返回 size=0，
 * 算完之后后端推这个事件过来，前端把数字补上。
 */
interface WindowsVolumeBackfill {
    path: string;
    size: number;
    file_count: number;
    modified: number | null;
}

/** 后端补算 Windows 体积完成后推送的事件名。 */
const WINDOWS_VOLUME_BACKFILL_EVENT = 'disk-unit-scan:windows-volume';

/** `unit-move:batch-progress` 事件的负载：整批搬到第几项了。 */
interface UnitBatchProgressPayload {
    /** 正常是 `unit`，被叫停时终态是 `cancelled` */
    phase: string;
    processed: number;
    total: number;
    success: number;
    failed: number;
    moved_size: number;
    elapsed_ms: number;
    /** 正在搬的那一项的原始路径 */
    current_path: string;
}

/** 从完整路径里取文件名。Windows 路径用反斜杠，这里不引 path 库。 */
function baseName(path: string): string {
    if (!path) return '';
    // 用码点判断分隔符，避免在源码里写反斜杠转义（多一层少一层都容易错）。
    let cut = -1;
    for (let i = path.length - 1; i >= 0; i -= 1) {
        const code = path.charCodeAt(i);
        if (code === 92 || code === 47) {
            cut = i;
            break;
        }
    }
    return cut >= 0 ? path.slice(cut + 1) : path;
}

/** 单元种类 → 界面文案 key。和深度清理页共用同一套标签，两页看到的是同一种东西。 */
const UNIT_KIND_LABEL_KEY: Record<string, string> = {
    program: 'bigFiles.unitKindProgram',
    game: 'bigFiles.unitKindGame',
    userdata: 'bigFiles.unitKindUserdata',
    system: 'bigFiles.unitKindSystem',
    other: 'bigFiles.unitKindOther',
    loose_file: 'bigFiles.unitKindLooseFile',
};

/** 整块目录用 Package、散落的单个文件用 Folder，和深度清理页保持同一套语汇。 */
function unitIcon(kind: string) {
    return kind === 'loose_file'
        ? <Folder className="w-4 h-4" />
        : <Package className="w-4 h-4" />;
}

// ============================================================================
// mock 数据：接 Rust 前用来把 UI 跑通。结构必须与 commands.ts 里的类型一致。
// ============================================================================

function buildMockUnits(drive: string): DiskUnit[] {
    const base = drive || 'C:';
    const day = 86_400;
    const now = Math.floor(Date.now() / 1000);
    return [
        {
            path: `${base}\\Games\\SomeGame`,
            name: 'SomeGame',
            size: 48_234_567_890,
            file_count: 12_345,
            modified: now - day * 40,
            unit_kind: 'game',
            risk_level: 3,
            top_extensions: [['.pak', 30_000_000_000], ['.exe', 1_200_000_000]],
            display_name: null,
            icon: null,
        },
        {
            path: `${base}\\Program Files\\SomeApp`,
            name: 'SomeApp',
            size: 3_456_789_012,
            file_count: 2_345,
            modified: now - day * 12,
            unit_kind: 'program',
            risk_level: 4,
            top_extensions: [['.dll', 1_500_000_000], ['.exe', 900_000_000]],
            display_name: null,
            icon: null,
        },
        {
            path: `${base}\\Users\\Demo\\Videos`,
            name: 'Videos',
            size: 12_345_678_901,
            file_count: 88,
            modified: now - day * 200,
            unit_kind: 'userdata',
            risk_level: 4,
            top_extensions: [['.mp4', 9_000_000_000], ['.mov', 2_000_000_000]],
            display_name: null,
            icon: null,
        },
        {
            path: `${base}\\某个电影.mkv`,
            name: '某个电影.mkv',
            size: 4_567_890_123,
            file_count: 1,
            modified: now - day * 300,
            unit_kind: 'loose_file',
            risk_level: 2,
            top_extensions: [['.mkv', 4_567_890_123]],
            display_name: null,
            icon: null,
        },
    ];
}

function buildMockMoveResult(paths: string[]): UnitMoveResult {
    return {
        moved: paths,
        failed: [],
        moved_size: 123_456_789,
        elapsed_ms: 2000,
        cancelled: false,
    };
}

// ============================================================================
// 子组件：单元行、单元列表
// ============================================================================

interface UnitRowProps {
    unit: DiskUnit;
    selected: boolean;
    onToggle: (path: string) => void;
}

/**
 * 一条「可以搬走的东西」。
 *
 * 和深度清理页看到的是同一种行：一个游戏、一个软件目录、一个资料文件夹各占一行。
 * 区别只在右边的动作 —— 那边是删，这边是搬；所以这一行右边放的是体积和状态，
 * 搬的按钮统一在底部操作条上，避免每行两个危险动作。
 */
function UnitRow({ unit, selected, onToggle }: UnitRowProps) {
    const { t } = useTranslation('common');
    const kindLabel = t(UNIT_KIND_LABEL_KEY[unit.unit_kind] ?? 'bigFiles.unitKindOther');
    // 搬家页不显示「不给删」「不建议删」这类风险标记 —— 这里不删东西，只挪位置。
    // 但「搬不了」的项必须点不动，且和搬走时的判断用同一个函数：
    // 后端会在动手前拦系统目录、共用容器的根、用户目录本身；前端如果只锁 system，
    // 用户勾上一整行系统盘里的 Program Files，按了按钮才被告知不行。
    const locked = !canMoveUnit(unit);
    // 体积还没算出来的那一项：Windows 单元在扫描时只给了 0，真实大小由后台补算。
    // 判定只认「盘符 + Windows」这一种形状，和深度清理页同一口径 ——
    // 别的单元 size 为 0 就是真的空目录，不该显示「计算中」。
    const isSizePending =
        unit.size === 0 && /^[a-z]:[\\/]windows$/i.test(unit.path);
    const extensions = unit.top_extensions
        .slice(0, 3)
        .map(([ext]) => (ext.startsWith('.') ? ext : `.${ext}`))
        .join(' / ');
    return (
        <div
            onClick={() => {
                if (!locked) onToggle(unit.path);
            }}
            // 灰掉的项要能说出原因：只变灰会让人以为界面卡住了。
            title={locked ? t('bigFiles.move.cannotMoveHint') : unit.path}
            className={`
                flex items-center gap-3 px-4 py-2.5 transition-colors
                ${locked ? 'opacity-60 cursor-not-allowed' : 'cursor-pointer hover:bg-[var(--bg-hover)]'}
            `}
        >
            <SelectCheckbox state={locked ? 'blocked' : selected ? 'checked' : 'unchecked'} />
            <span className="text-[var(--fg-muted)] shrink-0">{unitIcon(unit.unit_kind)}</span>
            <div className="flex-1 min-w-0">
                <div className="flex items-center gap-2 flex-wrap">
                    <p className="fs-xs font-medium text-[var(--fg-primary)] truncate" title={unit.path}>
                        {unit.name}
                    </p>
                    <RiskBadge tone="neutral">{kindLabel}</RiskBadge>
                </div>
                <p className="fs-2xs text-[var(--fg-faint)] truncate" title={unit.path}>
                    {/* 搬家页只说「搬」，不能说「删」：这一页一个字节都不会删，
                        复用深度清理那条「删整个文件夹」会让用户以为按下去就没了。 */}
                    {unit.unit_kind === 'loose_file'
                        ? t('bigFiles.moveScopeFile')
                        : t('bigFiles.moveScopeDir', { count: unit.file_count })}
                    {extensions && ` · ${t('bigFiles.unitExtensions', { ext: extensions })}`}
                </p>
            </div>
            <span className="fs-2xs text-[var(--fg-muted)] shrink-0">
                {unit.modified ? formatDate(unit.modified) : '—'}
            </span>
            <span className="fs-xs font-semibold text-[var(--fg-secondary)] shrink-0 w-20 text-right tabular-nums">
                {/* Windows 这一项的体积是扫描后异步补算的，没回来之前显示「计算中」，
                    不要摆一个「0 B」让人以为算错了。判定口径和深度清理页一致。 */}
                {isSizePending ? (
                    <span className="text-[var(--fg-muted)] animate-pulse">{t('bigFiles.unitSizeComputing')}</span>
                ) : (
                    formatSize(unit.size)
                )}
            </span>
        </div>
    );
}

interface UnitListProps {
    units: DiskUnit[];
    selectedPaths: Set<string>;
    onToggle: (path: string) => void;
}

/** 每栏默认摆多少项。和深度清理同一个数：一屏能看清四五项，十项已经两三屏。 */
const GROUP_PAGE_SIZE = 10;

/**
 * 按「这是什么」分栏列出可搬的东西。
 *
 * 【为什么和深度清理用同一套分栏】
 * 两个页面扫的是同一批单元（同一套判定），只是动作不同：一个删、一个搬。
 * 两边如果一份按栏、一份平铺，用户切过去会以为看到的是两份不同的清单，
 * 同一项还要重新找一遍。分栏函数直接用 `unitGroups` 那一份，规则只存在一处。
 */
function GroupedUnitList({
    units,
    selectedPaths,
    onToggle,
}: UnitListProps) {
    const { t } = useTranslation('common');
    // 收起了哪几栏。按栏记，展开一栏不会把别的也拉开。
    const [collapsed, setCollapsed] = useState<Set<UnitGroupKey>>(new Set());
    // 哪几栏点过「还有 N 项」，展开了就别再截断。
    const [expandedGroups, setExpandedGroups] = useState<Set<UnitGroupKey>>(new Set());
    // 大文件栏的「零碎小项」展开了哪几栏（目前只有大文件栏用得上）。
    const [expandedSmall, setExpandedSmall] = useState<Set<UnitGroupKey>>(new Set());

    const sections = useMemo(() => {
        const buckets = new Map<UnitGroupKey, DiskUnit[]>();
        for (const unit of units) {
            const key = unitGroupOf(unit);
            const list = buckets.get(key);
            if (list) list.push(unit);
            else buckets.set(key, [unit]);
        }
        // 空栏整栏不显示 —— 空栏只会让人以为扫漏了。
        return UNIT_GROUP_ORDER
            .map((key) => ({ key, units: buckets.get(key) ?? [] }))
            .filter((section) => section.units.length > 0);
    }, [units]);

    if (sections.length === 0) return null;

    return (
        <div className="space-y-4">
            {sections.map((section) => {
                const isCollapsed = collapsed.has(section.key);
                const isExpanded = expandedGroups.has(section.key);
                const smallExpanded = expandedSmall.has(section.key);
                // 大文件栏再切一刀：20MB 以上直接列，以下的收进「零碎小项」。
                // 其它栏（软件/缓存/照片）本来就没那么多，不用切。和深度清理走同一个函数。
                const { big, small } = section.key === 'large'
                    ? splitLargeSection(section.units)
                    : { big: section.units, small: [] as DiskUnit[] };
                const shown = isExpanded ? big : big.slice(0, GROUP_PAGE_SIZE);
                const hidden = big.length - shown.length;
                const sectionSize = section.units.reduce((sum, unit) => sum + unit.size, 0);
                return (
                    <div key={section.key} className="space-y-2">
                        {/* 栏头：名字 + 多少项 + 合计多大。点一下收起。 */}
                        <div className="flex items-center gap-2 px-1">
                            <button
                                onClick={() => {
                                    setCollapsed((prev) => {
                                        const next = new Set(prev);
                                        if (next.has(section.key)) next.delete(section.key);
                                        else next.add(section.key);
                                        return next;
                                    });
                                }}
                                className="flex items-center gap-1.5 fs-sm font-semibold text-[var(--fg-primary)] hover:text-[var(--brand-green)] transition"
                            >
                                <ExpandChevron expanded={!isCollapsed} />
                                {t(unitGroupLabelKey(section.key))}
                            </button>
                            <span className="fs-2xs text-[var(--fg-muted)]">
                                {t('bigFiles.groupSummary', {
                                    count: section.units.length,
                                    size: formatSize(sectionSize),
                                })}
                            </span>
                            {/* 小项有多少个也写在这儿：不用展开就知道还剩多少杂物。 */}
                            {small.length > 0 && (
                                <span className="fs-2xs text-[var(--fg-faint)]">
                                    {t('bigFiles.smallItemsHint', { count: small.length })}
                                </span>
                            )}
                        </div>

                        {!isCollapsed && (
                            <div className="bg-[var(--bg-card)] rounded-2xl overflow-hidden shadow-sm divide-y divide-[var(--border-muted)]">
                                {shown.map((unit) => (
                                    <UnitRow
                                        key={unit.path}
                                        unit={unit}
                                        selected={selectedPaths.has(unit.path)}
                                        onToggle={onToggle}
                                    />
                                ))}
                            </div>
                        )}

                        {!isCollapsed && hidden > 0 && (
                            <div className="text-center">
                                <button
                                    onClick={() => setExpandedGroups((prev) => new Set(prev).add(section.key))}
                                    className="px-3 py-1.5 rounded-lg fs-xs font-medium bg-[var(--bg-hover)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)] transition"
                                >
                                    {t('bigFiles.showMoreGroups', { count: hidden })}
                                </button>
                            </div>
                        )}

                        {/* 零碎小项：20MB 以下的一堆，默认收起。和深度清理一致。 */}
                        {!isCollapsed && small.length > 0 && (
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
                                    <div className="mt-2 bg-[var(--bg-card)] rounded-2xl overflow-hidden shadow-sm divide-y divide-[var(--border-muted)]">
                                        {small.map((unit) => (
                                            <UnitRow
                                                key={unit.path}
                                                unit={unit}
                                                selected={selectedPaths.has(unit.path)}
                                                onToggle={onToggle}
                                            />
                                        ))}
                                    </div>
                                )}
                            </div>
                        )}
                    </div>
                );
            })}
        </div>
    );
}

// ============================================================================
// 空间预检 / 保护目录说明 / 失败清单
//
// 这三块都只在「用户已经选了东西」时才出现，属于搬家流程的护栏，不是常规陈列：
// 预检是最后一个能拦住误操作的地方（搬比删更难找回），保护说明是解释「我的游戏
// 目录怎么没列出来」，失败清单是告诉用户「没搬的都还在原处」。
// ============================================================================

interface SpaceCheckProps {
    totalSize: number;
    targetDrive: string;
    /** 目标盘剩余字节；拿不到时为 0，此时不判定 */
    targetFree: number;
}

function SpaceCheck({ totalSize, targetDrive, targetFree }: SpaceCheckProps) {
    const { t } = useTranslation('common');
    const shortfall = targetFree > 0 ? totalSize - targetFree : 0;
    const notEnough = shortfall > 0;

    const cell = (label: string, value: string, danger = false) => (
        <div className="min-w-0">
            <p className="fs-2xs text-[var(--fg-muted)] truncate">{label}</p>
            <p
                className={`fs-sm font-semibold tabular-nums truncate ${
                    danger ? 'text-[var(--color-danger)]' : 'text-[var(--fg-primary)]'
                }`}
                title={value}
            >
                {value}
            </p>
        </div>
    );

    return (
        <div className="rounded-2xl bg-[var(--bg-card)] px-4 py-3 shadow-sm">
            <div className="grid grid-cols-3 gap-3">
                {cell(t('bigFiles.move.previewMoveSize', { defaultValue: '要搬走' }), formatSize(totalSize))}
                {cell(
                    t('bigFiles.move.previewTargetFree', { defaultValue: '目标盘还剩' }),
                    targetDrive ? formatSize(targetFree) : '—',
                    notEnough,
                )}
                {/* 「腾出」就是搬走的量：搬文件时源盘立刻空出这么多，两者同值但对用户是两件事 */}
                {cell(t('bigFiles.move.previewFreed', { defaultValue: '源盘腾出' }), formatSize(totalSize))}
            </div>
            {notEnough && (
                <div className="mt-2">
                    <p className="fs-2xs font-medium text-[var(--color-danger)]">
                        {t('bigFiles.move.previewNotEnough', {
                            size: formatSize(shortfall),
                            defaultValue: `目标盘放不下，还差 ${formatSize(shortfall)}`,
                        })}
                    </p>
                    <p className="fs-2xs text-[var(--fg-muted)]">
                        {t('bigFiles.move.previewNotEnoughHint', { defaultValue: '换个盘，或者少选一些' })}
                    </p>
                </div>
            )}
        </div>
    );
}

function FailedList({ failures }: { failures: UnitMoveFailure[] }) {
    const { t } = useTranslation('common');
    return (
        <div className="rounded-2xl border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/5 px-4 py-3">
            <p className="fs-xs font-medium text-[var(--fg-primary)]">
                {t('bigFiles.move.failedTitle', {
                    count: failures.length,
                    defaultValue: `${failures.length} 项没搬成`,
                })}
            </p>
            {/* 这句话是这里最重要的一行：失败 = 没动过，用户不用去检查「我的文件还在吗」 */}
            <p className="fs-2xs text-[var(--fg-muted)] mt-1">
                {t('bigFiles.move.failedDesc', { defaultValue: '没搬成的都还在原处，一个都没少。' })}
            </p>
            <div className="mt-2 space-y-1.5">
                {failures.map((item) => (
                    <div key={item.path} className="fs-2xs leading-relaxed">
                        <span className="text-[var(--fg-secondary)] break-all">{item.path}</span>
                        <span className="text-[var(--color-warning)]"> · {item.reason}</span>
                    </div>
                ))}
            </div>
        </div>
    );
}

/// 「搬家」搬走的整块东西。
///
/// 【为什么用账本而不是扫联接】
/// 搬整块东西时原位置会留一个联接，理论上能扫出来；但用户的直觉是「我搬了什么」，
/// 应该和「能不能退」摆在一起，而不是让他去磁盘上找联接。账本里记着原名、原位置、
/// 体积和搬走时间，比扫联接更准。
function MovedUnitList({
    items,
    restoringId,
    onRestore,
}: {
    items: MovedItem[];
    restoringId: string | null;
    onRestore: (id: string) => void;
}) {
    const { t } = useTranslation('common');
    if (items.length === 0) return null;
    return (
        <div className="rounded-2xl border border-[var(--border-muted)] bg-[var(--bg-card)]">
            <div className="px-4 pt-3 pb-1">
                <p className="fs-xs font-medium text-[var(--fg-primary)]">
                    {t('bigFiles.move.movedUnitsTitle', {
                        count: items.length,
                        defaultValue: `之前搬走的 ${items.length} 块`,
                    })}
                </p>
                <p className="fs-2xs text-[var(--fg-muted)] mt-1">
                    {t('bigFiles.move.movedUnitsDesc', {
                        defaultValue: '原位置现在是个联接，软件照旧能用。想放回来点右边。',
                    })}
                </p>
            </div>
            <div className="divide-y divide-[var(--border-muted)]">
                {items.map((item) => (
                    <div key={item.id} className="flex items-center gap-3 px-4 py-2.5">
                        <div className="flex-1 min-w-0">
                            <p className="fs-sm text-[var(--fg-primary)] truncate" title={item.path}>{item.label}</p>
                            <p className="fs-2xs text-[var(--fg-faint)] truncate" title={item.path}>
                                {t('bigFiles.move.movedUnitFrom', {
                                    path: item.path,
                                    defaultValue: `原位置 ${item.path}`,
                                })}
                            </p>
                        </div>
                        <span className="fs-sm font-semibold text-[var(--fg-muted)] shrink-0 w-20 text-right tabular-nums">
                            {formatSize(item.size)}
                        </span>
                        <button
                            onClick={() => onRestore(item.id)}
                            disabled={restoringId === item.id}
                            className="shrink-0 px-3 py-1 rounded-lg fs-2xs font-medium bg-[var(--bg-card)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)] border border-[var(--border-muted)] transition disabled:opacity-50"
                        >
                            {restoringId === item.id
                                ? t('bigFiles.move.restoring', { defaultValue: '正在搬回…' })
                                : t('bigFiles.move.restore', { defaultValue: '搬回原处' })}
                        </button>
                    </div>
                ))}
            </div>
        </div>
    );
}

// ============================================================================
// 主组件
// ============================================================================

/**
 * 搬家面板。列表和深度清理完全同源，动作只有「搬走」一种。
 *
 * 【为什么扫描由外面的卡片按钮触发，而不是只在面板内部放按钮】
 * 搬家独立成模块后，用户看到的是一张卡片：标题 + 一行说明 + 右上角「扫描」。
 * 五个模块的卡片长得一样，用户已经形成「点右上角扫描」的习惯。如果搬家页的
 * 扫描按钮只藏在面板里面，用户会以为这张卡不能用。
 *
 * 所以卡片按钮通过 scanSignal 这个自增数字把「该扫了」传进来：数字一变就扫，
 * 面板原有的扫描函数一行都不用改。四个回调都是可选的 —— 不传时行为完全不变，
 * 老调用方（如果还有）不受影响。
 */
export interface MovePanelProps {
    /** 外部（卡片头部按钮）发出的扫描信号；每次递增触发一次扫描 */
    scanSignal?: number;
    onScanStart?: () => void;
    onScanResult?: (fileCount: number, totalSize: number) => void;
    onScanFail?: (message: string) => void;
}

export function MovePanel({
    scanSignal,
    onScanStart,
    onScanResult,
    onScanFail,
}: MovePanelProps = {}) {
    const { t } = useTranslation('common');
    const { showToast } = useToast();
    // refresh：搬完之后各盘剩余空间全变了。不刷新的话，界面上的「空间预检」
    // 还拿搬之前的数字算，用户会看到「目标盘只剩 2 GB」而实际已经有 16 GB。
    const { drives, refresh: refreshDrives } = useLocalDrives();

    // 搬家现在只做「搬程序与文件」一件事，没有子标签了。
    // 缓存和数据目录两个子标签已按用户要求去掉（那两块的入口和说明都不在这里了），
    // 它们的状态、清单加载、搬移与搬回逻辑也一并删掉，避免留下没人用的死代码。
    // 源盘一次只有一个：和深度清理同一口径 —— 分开扫，先出系统盘的结果，
    // 想搬别的盘的东西再切过去。初始留空，等盘列表回来校正。
    const [sourceDrive, setSourceDrive] = useState('');
    const [targetDrive, setTargetDrive] = useState('');
    /** 扫出来的磁盘单元。一个游戏、一个软件目录、一个资料文件夹各占一行。 */
    const [units, setUnits] = useState<DiskUnit[]>([]);
    const [isScanning, setIsScanning] = useState(false);
    /** 扫描进度文字（「正在读文件目录」这类），比干转的圈有用。 */
    const [scanStage, setScanStage] = useState('');
    const [selectedPaths, setSelectedPaths] = useState<Set<string>>(new Set());

    /**
     * 排序方式，和深度清理页同一套口径。
     *
     * 默认按大小 —— 来搬家页的目的就是腾空间，最大的几块先看。
     * 「最久没用」是另一种问法：盘里哪些是老死不再动的东西。
     * 两页必须都提供这两个问法，否则用户从深度清理切过来会发现少了排序。
     */
    const [sortMode, setSortMode] = useState<'size' | 'idle'>('size');
    /** 后端本次扫描用时（毫秒）。有值就优先用它，比本地墙钟更准。 */
    const [backendElapsedMs, setBackendElapsedMs] = useState(0);
    /**
     * 这次扫描走的是哪种方式：`mft`（管理员，读主文件表，快）还是 `walkdir`（逐个翻文件夹，慢）。
     * 深度清理页早就有这个值，搬家页原来没记 —— 而「扫得慢要不要劝用户提权」正需要它。
     */
    const [scanBackend, setScanBackend] = useState('');
    const scanStartRef = useRef(0);

    /** 正在搬回的那一条。搬回是逐个进行的，用单值就够，也方便只禁用那一行。 */
    const [restoringId, setRestoringId] = useState<string | null>(null);

    /** 已经搬走、还能撤回的项。用户只需要看到一个「能不能退」。 */
    const [movedItems, setMovedItems] = useState<MovedItem[]>([]);
    const [isRevertingAll, setIsRevertingAll] = useState(false);
    const [showRevertConfirm, setShowRevertConfirm] = useState(false);

    const [showFileConfirm, setShowFileConfirm] = useState(false);
    const [isMoving, setIsMoving] = useState(false);
    const [isStopping, setIsStopping] = useState(false);
    /** 单元搬家的进度：搬到第几项了。 */
    const [unitProgress, setUnitProgress] = useState<UnitBatchProgressPayload | null>(null);
    /** 上一轮搬家失败的项，搬完才出现。成功和失败分开列，别用一个「部分失败」含糊过去。 */
    const [lastFailures, setLastFailures] = useState<UnitMoveFailure[]>([]);
    /** 上一轮是否被用户叫停，用于给出「没搬的都还在原处」的确认语。 */
    const [lastCancelled, setLastCancelled] = useState(false);

    // 源盘初始为空，或原来选中的盘被拔掉了（U 盘），都回落到系统盘。
    useEffect(() => {
        if (drives.length === 0) return;
        setSourceDrive((current) => {
            if (!current) return defaultDriveLetter(drives);
            const normalized = normalizeDriveLetter(current);
            return drives.some((drive) => drive.drive_letter === normalized)
                ? normalized
                : defaultDriveLetter(drives);
        });
    }, [drives]);

    // 目标盘必须是「除了源盘以外的盘」，否则搬了等于没搬。
    const targetDriveOptions = useMemo(
        () => drives.filter((drive) => drive.drive_letter !== sourceDrive),
        [drives, sourceDrive],
    );

    useEffect(() => {
        if (targetDriveOptions.length === 0) {
            setTargetDrive('');
            return;
        }
        setTargetDrive((current) => {
            const normalized = normalizeDriveLetter(current);
            return targetDriveOptions.some((drive) => drive.drive_letter === normalized)
                ? normalized
                : targetDriveOptions[0].drive_letter;
        });
    }, [targetDriveOptions]);

    /** 目标盘的剩余字节。磁盘列表里没有这个盘（刚拔了 U 盘）时返回 0，此时不做空间判定。 */
    const targetFreeSpace = useMemo(
        () => drives.find((drive) => drive.drive_letter === targetDrive)?.free_space ?? 0,
        [drives, targetDrive],
    );

    // 搬家进度由 Rust 后台线程推事件，不占界面；这里只订阅，不轮询。
    // 只订阅「单元搬到第几项」这一条事件。缓存/数据目录那两条随子标签一起去掉了。
    useEffect(() => {
        let unlistenUnit: (() => void) | null = null;
        void (async () => {
            unlistenUnit = await listen<UnitBatchProgressPayload>('unit-move:batch-progress', (event) => {
                setUnitProgress(event.payload);
            });
        })();
        return () => {
            if (unlistenUnit) unlistenUnit();
        };
    }, []);

    /**
     * 扫一个盘的单元清单。
     *
     * `force` 为真表示用户亲手点了扫描按钮，要看的是此刻的盘面，不能拿缓存糊弄。
     * 为假则是卡片上的扫描信号带起来的，这时复用另一个页面刚扫过的结果更划算。
     */
    const handleScan = useCallback(async (force = false) => {
        if (isScanning) return;
        setIsScanning(true);
        setScanStage('');
        setBackendElapsedMs(0);
        // 方式要跟着清空：上一次可能是 mft，这次重新判断，不能用旧值误导提示条。
        setScanBackend('');
        scanStartRef.current = performance.now();
        onScanStart?.();
        if (!sourceDrive) {
            setIsScanning(false);
            return;
        }

        try {
            // 深度清理可能刚扫过同一个盘。两边要的是同一份清单（同一套单元判定），
            // 直接拿来用，省掉一次全盘扫描。用户亲手点扫描时除外。
            const cached = force ? null : getCachedUnits(sourceDrive);
            if (cached) {
                setUnits(cached);
                setSelectedPaths(new Set());
                onScanResult?.(cached.length, cached.reduce((sum, unit) => sum + unit.size, 0));
                return;
            }

            const result = MOVE_USE_MOCK
                ? buildMockUnits(sourceDrive)
                : await scanDiskUnits(sourceDrive);
            setUnits(result);
            if (!MOVE_USE_MOCK) setCachedUnits(sourceDrive, result);
            setSelectedPaths(new Set());
            onScanResult?.(result.length, result.reduce((sum, unit) => sum + unit.size, 0));
        } catch (err) {
            showToast({
                type: 'error',
                title: t('bigFiles.move.scanFailed', { defaultValue: '扫描失败' }),
                description: String(err),
            });
            onScanFail?.(String(err));
        } finally {
            setIsScanning(false);
            setScanStage('');
        }
    }, [isScanning, sourceDrive, showToast, t, onScanStart, onScanResult, onScanFail]);

    /* 外部扫描信号：只认「变了」，不认初始值。       初始值几乎总是 0，如果直接依赖 scanSignal，挂载时就会白扫一遍；用户切到
       别的标签再切回来，面板重新挂载又会扫一遍 —— 而这类扫描要遍历整个磁盘，
       这两次白扫很贵。所以用一个 ref 记住上次处理过的信号。 */
    const lastScanSignalRef = useRef(scanSignal ?? 0);
    useEffect(() => {
        if (scanSignal === undefined) return;
        if (scanSignal === lastScanSignalRef.current) return;
        lastScanSignalRef.current = scanSignal;
        // 卡片上的扫描按钮也优先用缓存：深度清理常常刚扫过同一个盘，
        // 再全盘跑一遍纯属白等。真想重扫的用户可以点列表上方那个按钮。
        void handleScan();
    }, [scanSignal, handleScan]);

    // 扫描进度：后端逐盘、逐阶段推事件，这里只把文案摆到按钮下方。
    useEffect(() => {
        let unlisten: (() => void) | null = null;
        void (async () => {
            unlisten = await listen<DiskUnitScanProgress>('disk-unit-scan:progress', (event) => {
                const payload = event.payload;
                setScanStage(payload.message || '');
                // 后端每推一条都带当前累计耗时，取最后一条就是整次扫描用时。
                // 统计条上的「扫描耗时」用它，比自己掐表准（网络/渲染都不算进去）。
                if (payload.elapsed_ms > 0) setBackendElapsedMs(payload.elapsed_ms);
                // 记下扫描方式：`walkdir` 说明在逐个翻文件夹（慢），提权后会是 `mft`。
                // 「扫得慢要不要劝提权」这条提示需要它来判断。
                if (payload.backend) setScanBackend(payload.backend);
            });
        })();
        return () => {
            if (unlisten) unlisten();
        };
    }, []);

    // 「Windows 系统」体积是异步补算的，扫完才推事件过来。
    //
    // 【为什么搬家页也要听】
    // 这一页和深度清理页共用同一份按盘缓存。如果只在深度清理页监听，用户扫完之后
    // 立刻切到搬家页 —— 那时补算还没跑完，搬家页从缓存读到的是 size=0，
    // Windows 那一行就一直卡在「正在计算体积…」，直到他再切回去才补上。
    // 两页各挂一个监听，切到哪一页都能吃到这份数据。
    useEffect(() => {
        let unlisten: (() => void) | null = null;
        let cancelled = false;

        void (async () => {
            const dispose = await listen<WindowsVolumeBackfill>(
                WINDOWS_VOLUME_BACKFILL_EVENT,
                (event) => {
                    const { path, size, file_count, modified } = event.payload;
                    if (!path || size <= 0) return;
                    // 盘符从 path 自己解析，不用界面当前选的盘 ——
                    // 补算要跑 9~16 秒，这期间用户可能已经切到别的盘了。
                    const driveFromPath = path.replace(/\\/g, '/').split('/')[0].slice(0, 1);
                    patchCachedUnit(driveFromPath, path, {
                        size,
                        file_count,
                        ...(modified != null ? { modified } : {}),
                    });
                    // 只更新「当前正看着这个盘」的那份列表，别的盘不去动
                    setUnits((previous) => {
                        const normalize = (value: string) => value.replace(/\\/g, '/').toLowerCase();
                        const wanted = normalize(path);
                        let matched = false;
                        const next = previous.map((unit) => {
                            if (normalize(unit.path) !== wanted) return unit;
                            matched = true;
                            return { ...unit, size, file_count, modified: modified ?? unit.modified };
                        });
                        if (!matched) return previous;
                        return next.sort((left, right) => right.size - left.size);
                    });
                },
            );
            if (cancelled) {
                dispose();
            } else {
                unlisten = dispose;
            }
        })();

        return () => {
            cancelled = true;
            if (unlisten) unlisten();
        };
    }, []);

    const allUnits = units;

    /**
     * 哪些项不能搬 —— 判定交给 `canMoveUnit`，和行内灰显用同一份。
     *
     * 【为什么不再按 risk_level 判】
     * 搬家不删东西，只是换个地方放。「不建议删」那批（开发运行时、共享组件、
     * 用户数据）搬走并不会坏，用户只要自己接受变慢就行。
     *
     * 【为什么不能只锁 system】
     * 后端动手前还会拦「所有软件共用的容器目录本身」和「用户目录本身」——
     * `C:\Program Files`、`C:\ProgramData`、`C:\Users\TestUser` 整块搬走会让
     * 那一层所有程序一起找不到自己。前端只锁 system 的话，用户能把它们勾上、
     * 按下按钮，等几秒才收到失败。「全选」尤其危险，它一次性把这些都选中。
     */
    const selectableUnits = allUnits.filter((unit) => canMoveUnit(unit));

    const toggleFile = useCallback((path: string) => {
        setSelectedPaths((prev) => {
            const next = new Set(prev);
            if (next.has(path)) {
                next.delete(path);
            } else {
                next.add(path);
            }
            return next;
        });
    }, []);

    const toggleSelectAllFiles = useCallback(() => {
        if (selectableUnits.length === 0) return;
        if (selectedPaths.size === selectableUnits.length) {
            setSelectedPaths(new Set());
        } else {
            setSelectedPaths(new Set(selectableUnits.map((unit) => unit.path)));
        }
    }, [selectableUnits, selectedPaths.size]);

    const selectedUnits = allUnits.filter((unit) => selectedPaths.has(unit.path));
    const selectedTotalSize = selectedUnits.reduce((sum, unit) => sum + unit.size, 0);

    /**
     * 排序结果。和深度清理同一套口径：可搬的排前面，不能搬的（系统目录那几项）
     * 永远沉底 —— 这一页是来腾地方的，首屏摆一堆点不动的项等于让用户白翻。
     */
    const sortedUnits = useMemo(() => {
        const copy = [...allUnits];
        copy.sort((a, b) => {
            const aLocked = !canMoveUnit(a);
            const bLocked = !canMoveUnit(b);
            if (aLocked !== bLocked) return aLocked ? 1 : -1;
            if (sortMode === 'size') {
                if (b.size !== a.size) return b.size - a.size;
                return a.name.localeCompare(b.name);
            }
            // 「最久没用」：读不到时间的排最后，别当成年份最早。
            const aIdle = a.modified ?? Number.MAX_SAFE_INTEGER;
            const bIdle = b.modified ?? Number.MAX_SAFE_INTEGER;
            if (aIdle !== bIdle) return aIdle - bIdle;
            return b.size - a.size;
        });
        return copy;
    }, [allUnits, sortMode]);

    /** 能搬走的总量：不能搬的项（系统目录）不算进去，否则这个数字虚高。 */
    const movableSize = useMemo(
        () => allUnits.reduce((sum, unit) => (canMoveUnit(unit) ? sum + unit.size : sum), 0),
        [allUnits],
    );

    /** 本次扫描用时。后端报过就用后端那个，没报就退回本地墙钟。 */
    const scanElapsedMs = backendElapsedMs > 0
        ? backendElapsedMs
        : (scanStartRef.current > 0 ? Math.round(performance.now() - scanStartRef.current) : 0);

    /**
     * 停下来正在跑的扫描。
     *
     * 全盘扫一遍要一分钟上下，这段时间界面只会转圈。没有这个按钮，
     * 用户选错盘之后只能干等 —— 深度清理页有这个入口，这边也得有。
     */
    const handleStopScan = useCallback(async () => {
        try {
            await cancelDiskUnitScan();
            showToast({
                type: 'info',
                title: t('bigFiles.scanStopped'),
                description: t('bigFiles.scanStoppedDesc'),
            });
        } catch (err) {
            showToast({
                type: 'error',
                title: t('bigFiles.move.stopFailed', { defaultValue: '停不下来' }),
                description: String(err),
            });
        }
    }, [showToast, t]);

    /**
     * 读一次「已经搬走的东西」。
     *
     * 为什么单独一个请求而不是复用两个标签的列表：搬家是三块分开的功能，
     * 但「我搬了什么、能不能退」是一件事，用户不该为了撤回而在三个标签里翻。
     */
    const loadMovedItems = useCallback(async () => {
        try {
            setMovedItems(await listMovedItems());
        } catch {
            // 读不到就当没有可撤回的：这一块是附加信息，不该因为它失败去打断主流程。
            setMovedItems([]);
        }
    }, []);

    // 挂载时读一次「搬过什么」。「搬了哪些」在每次搬完/搬回后都会单独重读，
    // 所以这里不再依赖子标签 —— 搬家只剩一个动作，没有切标签这件事了。
    useEffect(() => {
        void loadMovedItems();
    }, [loadMovedItems]);

    const handleMoveFiles = useCallback(async () => {
        const paths = Array.from(selectedPaths);
        if (paths.length === 0 || !targetDrive) return;
        setIsMoving(true);
        setIsStopping(false);
        setLastFailures([]);
        setLastCancelled(false);
        try {
            // 把扫描时已算好的体积一起带过去：后端据此跳过两次全量目录遍历，
            // 大目录搬家时不会在「算空间 / 算进度分母」这一步白卡十几秒。
            const knownSizes: Record<string, number> = {};
            for (const unit of units) {
                if (selectedPaths.has(unit.path) && unit.size > 0) {
                    knownSizes[unit.path] = unit.size;
                }
            }
            const result = MOVE_USE_MOCK
                ? buildMockMoveResult(paths)
                : await moveDiskUnits(paths, targetDrive, knownSizes);
            if (result.moved.length > 0) {
                const movedSet = new Set(result.moved);
                // 搬走的整块东西原位置已经成了联接，留着只会让人以为还能搬一次。
                setUnits((current) => current.filter((unit) => !movedSet.has(unit.path)));
                // 共享缓存同步摘掉：否则切回深度清理，那页还列着刚搬走的目录，
                // 用户点删除就是在删一个只剩联接的空壳。
                invalidateCachedUnits(sourceDrive, result.moved);
                setSelectedPaths(new Set());
                // 各个盘剩余空间都变了，预检卡上的数字得跟着变
                void refreshDrives();
                // 这次搬走的都进了账本，列表要跟着长出来，否则用户找不到搬回入口
                void loadMovedItems();
                showToast({
                    type: 'success',
                    title: t('bigFiles.move.moveSuccess', {
                        count: result.moved.length,
                        defaultValue: `已搬走 ${result.moved.length} 项`,
                    }),
                });
            }
            // 失败项和「被叫停」都留在页面上继续可见：toast 一闪而过，
            // 用户回过神来找不到「刚才哪项没搬成」，等于没告诉。
            if (result.failed.length > 0) {
                setLastFailures(result.failed);
                showToast({
                    type: 'warning',
                    title: t('bigFiles.move.movePartial', {
                        count: result.failed.length,
                        defaultValue: `${result.failed.length} 项搬移失败`,
                    }),
                });
            }
            if (result.cancelled) {
                setLastCancelled(true);
                showToast({
                    type: 'info',
                    title: t('bigFiles.move.stoppedHint', {
                        defaultValue: '已停下，没搬的都还在原处',
                    }),
                });
            }
        } catch (err) {
            showToast({
                type: 'error',
                title: t('bigFiles.move.moveFailed', { defaultValue: '搬移失败' }),
                description: String(err),
            });
        } finally {
            setIsMoving(false);
            setIsStopping(false);
            setUnitProgress(null);
        }
    }, [selectedPaths, targetDrive, refreshDrives, showToast, t, loadMovedItems]);

    const handleStopMove = useCallback(async () => {
        if (!isMoving || isStopping) return;
        setIsStopping(true);
        try {
            await cancelDiskUnitMove();
        } catch (err) {
            setIsStopping(false);
            showToast({
                type: 'error',
                title: t('bigFiles.move.stopFailed', { defaultValue: '停不下来' }),
                description: String(err),
            });
        }
    }, [isMoving, isStopping, showToast, t]);

    const handleRestoreUnit = useCallback(
        async (id: string) => {
            setRestoringId(id);
            try {
                const size = await restoreMovedUnit(id);
                await loadMovedItems();
                void refreshDrives();
                showToast({
                    type: 'success',
                    title: t('bigFiles.move.fileRestoreSuccess', {
                        size: formatSize(size),
                        defaultValue: `已放回原处，共 ${formatSize(size)}`,
                    }),
                });
            } catch (err) {
                showToast({
                    type: 'error',
                    title: t('bigFiles.move.fileRestoreFailed', { defaultValue: '搬回失败' }),
                    description: String(err),
                });
            } finally {
                setRestoringId(null);
            }
        },
        [loadMovedItems, refreshDrives, showToast, t],
    );

    const handleRevertAll = useCallback(async () => {
        setIsRevertingAll(true);
        try {
            const result: RevertResult = MOVE_USE_MOCK
                ? { restored: movedItems.map((item) => item.id), failed: [], restored_size: 0, elapsed_ms: 0 }
                : await restoreAllMoved();
            await loadMovedItems();
            if (result.restored.length > 0) {
                void refreshDrives();
                showToast({
                    type: 'success',
                    title: t('bigFiles.move.revertAllSuccess', {
                        count: result.restored.length,
                        size: formatSize(result.restored_size),
                        defaultValue: `已把 ${result.restored.length} 项搬回原处，共 ${formatSize(result.restored_size)}`,
                    }),
                });
            }
            if (result.failed.length > 0) {
                showToast({
                    type: 'warning',
                    title: t('bigFiles.move.revertAllPartial', {
                        count: result.failed.length,
                        defaultValue: `${result.failed.length} 项没能搬回`,
                    }),
                    description: `${result.failed[0].label}：${result.failed[0].reason}`,
                });
            }
        } catch (err) {
            showToast({
                type: 'error',
                title: t('bigFiles.move.revertAllFailed', { defaultValue: '撤回失败' }),
                description: String(err),
            });
        } finally {
            setIsRevertingAll(false);
        }
    }, [movedItems, loadMovedItems, refreshDrives, showToast, t]);

    const unitPercent = unitProgress && unitProgress.total > 0
        ? Math.min(100, Math.round((unitProgress.processed / unitProgress.total) * 100))
        : undefined;

    // 进度条旁边挂「停下来」。为什么要给按钮而不是只给百分比：
    // 搬一整个游戏目录时百分比会长时间卡在同一个数（大文件拖尾），用户会以为卡死，
    // 只有「已搬 N / M + 当前搬的是哪块」和这个按钮能证明它还在动、且随时能叫停。
    const unitProgressContent = () => (
        <div className="flex items-center gap-2">
            <ModuleDeleteProgress
                variant="floating"
                phaseLabel={t('bigFiles.move.movingTitle', { defaultValue: '正在搬家' })}
                progressLabel={
                    unitProgress
                        ? t('bigFiles.move.movingProgress', {
                            processed: unitProgress.processed,
                            total: unitProgress.total,
                            defaultValue: `已处理 ${unitProgress.processed} / ${unitProgress.total}`,
                        })
                        : t('bigFiles.move.moving', { defaultValue: '正在处理…' })
                }
                percent={unitPercent}
                hint={
                    unitProgress?.current_path
                        ? t('bigFiles.move.currentFile', {
                            name: baseName(unitProgress.current_path),
                            defaultValue: `当前：${baseName(unitProgress.current_path)}`,
                        })
                        : undefined
                }
            />
            <button
                onClick={() => void handleStopMove()}
                disabled={isStopping}
                className="module-operation-toolbar__button module-operation-toolbar__button--muted"
            >
                {isStopping
                    ? t('bigFiles.move.stopping', { defaultValue: '正在停…' })
                    : t('bigFiles.move.stopMove', { defaultValue: '停下来' })}
            </button>
        </div>
    );

    return (
        // pb-20：底部操作条是 position: fixed 的悬浮层，不占文档流。
        // 页面模式靠 module-card__body 的 1rem/5rem 内边距兜住，卡片模式没有那条规则，
        // 这里是唯一能让最后一块（保护提示 / 空间预检）滚到操作条上方的地方。
        <div className="space-y-3 pb-20">
            {/* 撤回入口： 「我搬了什么、能不能退」是一件独立的事，和挑东西搬是两回事。
                没有搬过任何东西时整块不出现，不占版面。 */}
            {movedItems.length > 0 && (
                <div className="flex items-center gap-3 flex-wrap rounded-2xl border border-[var(--border-muted)] bg-[var(--bg-card)] px-4 py-3">
                    <div className="flex-1 min-w-0">
                        <p className="fs-sm text-[var(--fg-primary)]">
                            {t('bigFiles.move.revertBarTitle', {
                                count: movedItems.length,
                                size: formatSize(movedItems.reduce((sum, item) => sum + item.size, 0)),
                                defaultValue: `已搬走 ${movedItems.length} 项，共 ${formatSize(movedItems.reduce((sum, item) => sum + item.size, 0))}`,
                            })}
                        </p>
                        <p className="fs-2xs text-[var(--fg-faint)] truncate">
                            {t('bigFiles.move.revertBarDesc', {
                                defaultValue: '原位置现在是个联接，软件照旧能用。想全部放回原处就点右边这个按钮。',
                            })}
                        </p>
                    </div>
                    <button
                        onClick={() => setShowRevertConfirm(true)}
                        disabled={isRevertingAll}
                        className="module-operation-toolbar__button module-operation-toolbar__button--muted shrink-0"
                    >
                        {isRevertingAll
                            ? t('bigFiles.move.reverting', { defaultValue: '正在撤回…' })
                            : t('bigFiles.move.revertAll', { defaultValue: '一键撤回' })}
                    </button>
                </div>
            )}

            <>
                    <div className="flex items-center gap-3 flex-wrap">
                        <label className="fs-xs text-[var(--fg-muted)] shrink-0">
                            {t('bigFiles.move.sourceDrive', { defaultValue: '源盘' })}
                        </label>
                        {/* 一次只扫一个盘：和深度清理同一口径。 */}
                        <Select
                            value={sourceDrive}
                            options={[
                                ...drives.map((drive) => ({
                                    value: drive.drive_letter,
                                    label: driveOptionLabel(drive),
                                    title: driveOptionTitle(drive),
                                })),
                            ]}
                            onChange={(next) => {
                                // 换盘就把上一盘的清单清掉：留着会让用户以为这些还是新盘的，
                                // 而且勾选的是路径，拿旧清单去搬就是在对别的盘下手。
                                setSourceDrive(next);
                                setUnits([]);
                                setSelectedPaths(new Set());
                                            }}
                            disabled={isScanning}
                            /* 同深度清理：默认 w-28 会把卷标截成「C: · A」。 */
                            widthClass="w-auto min-w-[7rem]"
                        />
                        <label className="fs-xs text-[var(--fg-muted)] shrink-0">
                            {t('bigFiles.move.targetDrive', { defaultValue: '目标盘' })}
                        </label>
                        <DriveSelect
                            value={targetDrive}
                            drives={targetDriveOptions}
                            onChange={setTargetDrive}
                            disabled={isScanning || targetDriveOptions.length === 0}
                        />
                    </div>

                    <div className="flex items-center gap-3 flex-wrap">
                        <button
                            onClick={() => void handleScan()}
                            disabled={isScanning}
                            className="flex items-center gap-2 px-4 py-2 rounded-lg fs-xs font-medium bg-[var(--bg-hover)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)] transition disabled:opacity-50"
                        >
                            {isScanning ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <FolderOutput className="w-3.5 h-3.5" />}
                            {t('bigFiles.move.loadButton', { defaultValue: '看看有什么' })}
                        </button>
                        {/* 强制重扫：上面那个按钮优先用深度清理刚扫出来的结果，
                            盘上的东西确实变了（装了新软件、删了目录）时点这个。 */}
                        <button
                            onClick={() => void handleScan(true)}
                            disabled={isScanning}
                            className="flex items-center gap-2 px-3 py-2 rounded-lg fs-xs font-medium text-[var(--fg-faint)] hover:text-[var(--fg-primary)] transition disabled:opacity-50"
                        >
                            {t('bigFiles.move.rescanButton', { defaultValue: '重新扫描' })}
                        </button>
                        {/* 扫描要遍历整盘，光转圈看不出在动，把后端那句进度摆出来。 */}
                        {isScanning && scanStage && (
                            <span className="fs-2xs text-[var(--fg-muted)]">{scanStage}</span>
                        )}
                        {/* 扫一遍要一分钟，选错盘不该只能干等。和深度清理页同一个入口。 */}
                        {isScanning && (
                            <button
                                onClick={() => void handleStopScan()}
                                className="flex items-center gap-1.5 px-3 py-2 rounded-lg fs-xs font-medium bg-amber-500/10 hover:bg-amber-500/20 text-amber-600 transition"
                            >
                                <StopCircle className="w-3.5 h-3.5" />
                                {t('stop')}
                            </button>
                        )}
                    </div>

                    {!isScanning && allUnits.length === 0 && (
                        <EmptyState
                            compact
                            title={t('bigFiles.move.noMovableFiles', { defaultValue: '还没扫到东西' })}
                            description={t('bigFiles.move.noMovableFilesDesc', {
                                defaultValue: '点上面的按钮扫一遍，会把占地方的东西按软件和文件夹列出来',
                            })}
                        />
                    )}

                    {/* 「这次扫得慢，提权能快很多」。和深度清理页同一条提示、同一个判定：
                        走的是 walkdir（非 MFT）+ 超过 60 秒 + 非管理员才出现，且本次会话只提一次。
                        放统计条之前，和深度清理页位置一致。 */}
                    <AdminSpeedHint
                        scanBackend={scanBackend}
                        elapsedMs={scanElapsedMs}
                        visible={!isScanning && !isMoving && allUnits.length > 0}
                    />

                    {/* 统计条：和深度清理共用同一个四格组件，位置也一致 ——
                        操作条之后、列表之前。两个页面第一眼看到的第一块内容必须一样，
                        否则切过来会以为少了一半东西。搬迁期间不显示（那批数字是搬之前的）。 */}
                    {!isScanning && !isMoving && allUnits.length > 0 && (
                        <ModuleStatStrip
                            foundCount={allUnits.length}
                            foundLabel={t('bigFiles.foundLabel')}
                            cleanableSize={movableSize}
                            cleanableLabel={t('bigFiles.move.movableSizeLabel', { defaultValue: '可搬走' })}
                            selectedCount={selectedPaths.size}
                            selectedLabel={t('bigFiles.selectedLabel')}
                            selectedSize={selectedTotalSize}
                            durationMs={scanElapsedMs}
                        />
                    )}

                    {/* 排序。和深度清理同一套按钮与口径：按大小 / 按最久没用。
                        只在有数据时出现 —— 空列表上摆排序没有意义。 */}
                    {allUnits.length > 0 && !isScanning && (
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

                    {allUnits.length > 0 && (
                        <GroupedUnitList
                            units={sortedUnits}
                            selectedPaths={selectedPaths}
                            onToggle={toggleFile}
                        />
                    )}

                    {lastFailures.length > 0 && <FailedList failures={lastFailures} />}

                    {/* 搬走之后原位置是联接，扫出来会被当成「已经搬走了」跳过 ——
                        所以这里靠搬的时候记的账本把它们列回界面上，否则用户再也找不到搬回入口。 */}
                    <MovedUnitList
                        items={movedItems.filter((item) => item.kind === 'unit')}
                        restoringId={restoringId}
                        onRestore={handleRestoreUnit}
                    />

                    {/* 被叫停过就明说「没搬的还在原处」，否则用户看到列表里剩一堆
                        会怀疑自己是不是丢文件了。 */}
                    {lastCancelled && (
                        <div className="rounded-2xl border border-[var(--border-muted)] bg-[var(--bg-card)] px-4 py-2.5">
                            <p className="fs-2xs text-[var(--fg-muted)]">
                                {t('bigFiles.move.stoppedHint', {
                                    defaultValue: '已停下，没搬的都还在原处',
                                })}
                            </p>
                        </div>
                    )}

                    {allUnits.length > 0 && !isScanning && selectedPaths.size > 0 && (
                        <SpaceCheck
                            totalSize={selectedTotalSize}
                            targetDrive={targetDrive}
                            targetFree={targetFreeSpace}
                        />
                    )}

                    {allUnits.length > 0 && !isScanning && (
                        <ModuleOperationToolbar moduleId="bigFiles" busy={isMoving} busyContent={unitProgressContent()}>
                            <button
                                onClick={toggleSelectAllFiles}
                                className="module-operation-toolbar__button module-operation-toolbar__button--muted"
                            >
                                {selectedPaths.size === selectableUnits.length && selectableUnits.length > 0
                                    ? t('deselectAll')
                                    : t('selectAll')}
                            </button>
                            <button
                                onClick={() => setShowFileConfirm(true)}
                                disabled={
                                    selectedPaths.size === 0 ||
                                    !targetDrive ||
                                    (targetFreeSpace > 0 && selectedTotalSize > targetFreeSpace)
                                }
                                className="module-operation-toolbar__button module-operation-toolbar__button--danger"
                            >
                                <FolderOutput className="w-3.5 h-3.5" />
                                {t('bigFiles.move.moveSelected', {
                                    count: selectedPaths.size,
                                    size: formatSize(selectedTotalSize),
                                    defaultValue: `搬走选中的 ${selectedPaths.size} 项，共 ${formatSize(selectedTotalSize)}`,
                                })}
                            </button>
                        </ModuleOperationToolbar>
                    )}
            </>

            {/* 搬整块东西的确认：要建联接，必须说清搬到哪、软件还能不能用。 */}
            <ConfirmDialog
                isOpen={showFileConfirm}
                title={t('bigFiles.move.confirmFileTitle', { defaultValue: '确认搬走这些？' })}
                description={t('bigFiles.move.confirmFileDesc', {
                    count: selectedPaths.size,
                    drive: targetDrive,
                    size: formatSize(selectedTotalSize),
                    defaultValue: `将把 ${selectedPaths.size} 项搬到 ${targetDrive}\\肥鱼搬家\\...，共 ${formatSize(selectedTotalSize)}。原位置会留一个联接，软件照旧能用。`,
                })}
                warning={
                    // 搬家不删东西，没必要再按「能不能删」分档提醒。
                    // 唯一要说的是：搬之前先关掉正在用这些文件的程序。
                    t('bigFiles.move.confirmFileWarning', { defaultValue: '搬移前请关闭正在使用这些文件的程序。' })
                }
                confirmText={t('bigFiles.move.confirmMove', { defaultValue: '搬走' })}
                cancelText={t('cancel')}
                onConfirm={() => {
                    setShowFileConfirm(false);
                    void handleMoveFiles();
                }}
                onCancel={() => setShowFileConfirm(false)}
                isDanger
            />

            {/* 一键撤回二次确认。这里不写「危险」：把东西放回原处的风险方向和搬走相反，
                加红色危险样式反而会让用户以为要删东西。 */}
            <ConfirmDialog
                isOpen={showRevertConfirm}
                title={t('bigFiles.move.confirmRevertTitle', { defaultValue: '把搬走的东西全部放回原处？' })}
                description={t('bigFiles.move.confirmRevertDesc', {
                    count: movedItems.length,
                    defaultValue: `将把 ${movedItems.length} 项搬回原来的位置，新盘上的那份会在复制校验通过后删除。软件的路径和设置都不用改。`,
                })}
                warning={t('bigFiles.move.confirmRevertWarning', {
                    defaultValue: '搬回时对应的软件最好先退出，正在读写的文件可能复制不全。失败的项会原样留在新盘，不会丢。',
                })}
                confirmText={t('bigFiles.move.revertAll', { defaultValue: '一键撤回' })}
                cancelText={t('cancel')}
                onConfirm={() => {
                    setShowRevertConfirm(false);
                    void handleRevertAll();
                }}
                onCancel={() => setShowRevertConfirm(false)}
            />
        </div>
    );
}

export default MovePanel;
