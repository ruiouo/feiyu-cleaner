// ============================================================================
// 深度清理：一行一个「东西」
// ----------------------------------------------------------------------------
// 【为什么单独拆出来】
// 这一行要显示的东西比别的页多一层：先认注册表里的软件名和图标，
// 认不出才退回目录名和通用图标。放在主文件里会把那个已经很长的主组件
// 再撑大一截，所以单独成文件，主文件只管分组和勾选。
//
// 【为什么图标用 img 而不是 lucide】
// 后端从 exe 里抠出来的图标是真实图标，用户一眼能认出"这是我的那个软件"。
// 抠不到时（目录对不上任何已安装软件）才退回通用类型图标 —— 空白比错认好。
// ============================================================================

import { Copy, Folder, FolderOpen, Package, Search } from 'lucide-react';
import { SelectCheckbox } from '../ui/SelectCheckbox';
import { ExpandChevron } from '../ui/ExpandChevron';
import { RiskBadge } from '../ui/RiskBadge';
import { formatSize, formatDate, getRiskLevelColor, getRiskLevelBgColor } from '../../utils/format';
import type { DiskUnit } from '../../types';

interface UnitRowProps {
    unit: DiskUnit;
    locked: boolean;
    selected: boolean;
    open: boolean;
    /**
     * 体积是否还在后台统计（目前只有「Windows 系统」这一项会这样）。
     *
     * 【为什么由外层传，而不是根据 size===0 自己猜】
     * 「体积为 0」也可能是真的空单元、或读不到权限。只有外层才知道「这一项是 Windows、
     * 后端正在后台算」这个上下文 —— 由它明确告诉我们，比在下层用 0 值瞎猜可靠。
     * 为 true 时体积位置显示「正在计算体积…」，而不是「0 B」。
     */
    sizeComputing?: boolean;
    /** 种类文案，已由外层翻译好 */
    kindLabel: string;
    /** 解锁态文案：删这一项会影响什么 */
    scopeLabel: string;
    /** 「主要是 .mp4 / .png」，没有扩展名时为空串 */
    extensions: string;
    labels: {
        blocked: string;
        riskyBadge: string;
        riskyHint: string;
        extensions: string;
        detailPath: string;
        detailSize: string;
        detailExtensions: string;
        /** 「实体在 D:\...」；只有联接那一行用得上 */
        linkTarget: string;
        openInFolder: string;
        copyPath: string;
        search: string;
        expand: string;
        collapse: string;
        /**
         * 体积还在后台统计时的占位文案（如「正在计算体积…」）。
         * 是否用它由 `sizeComputing` 决定 —— 只有外层知道这一项是「体积待补算」，
         * 下层不靠 size===0 自己猜（0 也可能是真的空）。
         */
        computingSize: string;
    };
    onToggleSelect: () => void;
    onToggleExpand: () => void;
    onOpenInFolder: () => void;
    onCopyPath: () => void;
    onSearch: () => void;
}

/** 认出了软件就用软件图标，认不出才用通用图标。 */
function UnitIcon({ unit }: { unit: DiskUnit }) {
    if (unit.icon) {
        return <img src={unit.icon} alt="" className="w-6 h-6 object-contain" draggable={false} />;
    }
    return unit.unit_kind === 'loose_file'
        ? <Folder className="w-4 h-4" />
        : <Package className="w-4 h-4" />;
}

export function UnitRow({
    unit,
    locked,
    selected,
    open,
    sizeComputing = false,
    kindLabel,
    scopeLabel,
    extensions,
    labels,
    onToggleSelect,
    onToggleExpand,
    onOpenInFolder,
    onCopyPath,
    onSearch,
}: UnitRowProps) {
    // 注册表认出来的名字优先：文件夹叫 Microsoft，用户认不出那是 Office。
    const title = unit.display_name ?? unit.name;

    return (
        <div className="bg-[var(--bg-card)] rounded-2xl overflow-hidden shadow-sm">
            <div
                onClick={onToggleSelect}
                className={`
                    px-5 py-4 flex items-start gap-3 transition-colors
                    ${locked ? 'bg-rose-500/5 cursor-not-allowed'
                        : selected ? 'bg-[var(--brand-green-10)] cursor-pointer'
                            : 'hover:bg-[var(--bg-hover)] cursor-pointer'}
                `}
            >
                {/* 展开箭头：和清垃圾、聊天缓存两页放在同一个位置、用同一个图标 */}
                <div
                    onClick={(event) => { event.stopPropagation(); onToggleExpand(); }}
                    className="shrink-0 pt-1"
                    title={open ? labels.collapse : labels.expand}
                >
                    <ExpandChevron expanded={open} />
                </div>

                {/* 复选框：锁定态统一走 blocked（红叉 + 淡红底） */}
                <div className="pt-0.5 shrink-0">
                    <SelectCheckbox
                        state={locked ? 'blocked' : selected ? 'checked' : 'unchecked'}
                        title={locked ? labels.blocked : undefined}
                    />
                </div>

                {/* 图标块：底色仍按风险等级，认不出软件时里面是通用图标 */}
                <div className={`w-10 h-10 rounded-xl flex items-center justify-center shrink-0 ${getRiskLevelBgColor(unit.risk_level)}`}>
                    <span className={getRiskLevelColor(unit.risk_level)}><UnitIcon unit={unit} /></span>
                </div>

                <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-2">
                        <p className="fs-sm text-[var(--fg-primary)] truncate font-medium" title={unit.path}>
                            {title}
                        </p>
                        <RiskBadge tone="neutral">{kindLabel}</RiskBadge>
                        {locked && <RiskBadge tone="danger">{labels.blocked}</RiskBadge>}
                        {!locked && unit.risk_level === 4 && (
                            <RiskBadge tone="warning" title={labels.riskyHint}>{labels.riskyBadge}</RiskBadge>
                        )}
                    </div>
                    {/* 删什么，写在这一行。必须在勾选之前说清楚，不能等点了删除才解释。 */}
                    <p className="fs-xs text-[var(--fg-secondary)] mt-0.5">
                        {scopeLabel}
                        {extensions && (
                            <span className="text-[var(--fg-muted)]">
                                {` · ${labels.extensions.replace('{{ext}}', extensions)}`}
                            </span>
                        )}
                    </p>
                    <p className="fs-2xs text-[var(--fg-muted)] truncate mt-0.5" title={unit.path}>
                        {unit.path}
                    </p>
                    {/* 「东西在哪」必须摊在列表上：用户看这一栏就是为了找那十几 GB 的聊天记录，
                        让他先展开明细才知道实体在别的盘，等于没告诉他。 */}
                    {unit.link_target && (
                        <p className="fs-2xs text-[var(--brand-green)] truncate mt-0.5" title={unit.link_target}>
                            {labels.linkTarget.replace('{{path}}', unit.link_target)}
                        </p>
                    )}
                </div>

                <div className="text-right shrink-0">
                    {sizeComputing ? (
                        // 体积待补算：显示带呼吸动画的占位，而不是「0 B」——
                        // 0 B 会让人以为这一项是空的，占位文字才说得清「还在算」。
                        <p className="fs-xs font-medium text-[var(--fg-muted)] animate-pulse tabular-nums">
                            {labels.computingSize}
                        </p>
                    ) : (
                        <p className="fs-md font-bold text-[var(--fg-primary)] tabular-nums">{formatSize(unit.size)}</p>
                    )}
                    <p className="fs-2xs text-[var(--fg-muted)] mt-0.5">
                        {unit.modified ? formatDate(unit.modified) : ''}
                    </p>
                </div>
            </div>

            {/* 展开后的明细：这一层告诉用户「这是哪儿、里面主要是什么」，
                勾选仍然以「块」为单位 —— 不给单个文件开勾选框，否则又回到
                「删一半把软件删坏」的老路上。 */}
            {open && (
                <div className="bg-[var(--bg-hover)]/40 border-t border-[var(--border-default)] px-5 py-3 space-y-2">
                    <div className="flex items-start gap-3">
                        <span className="fs-2xs text-[var(--fg-muted)] shrink-0 w-20 pt-0.5">{labels.detailPath}</span>
                        <p className="fs-xs text-[var(--fg-primary)] break-all flex-1">{unit.path}</p>
                    </div>
                    <div className="flex items-start gap-3">
                        <span className="fs-2xs text-[var(--fg-muted)] shrink-0 w-20 pt-0.5">{labels.detailSize}</span>
                        <p className="fs-xs text-[var(--fg-secondary)] flex-1">
                            {sizeComputing ? labels.computingSize : formatSize(unit.size)}
                            {` · ${scopeLabel}`}
                        </p>
                    </div>
                    {extensions && (
                        <div className="flex items-start gap-3">
                            <span className="fs-2xs text-[var(--fg-muted)] shrink-0 w-20 pt-0.5">{labels.detailExtensions}</span>
                            <p className="fs-xs text-[var(--fg-secondary)] flex-1">{extensions}</p>
                        </div>
                    )}
                    <div className="flex items-center gap-1 pt-1">
                        <button
                            onClick={(event) => { event.stopPropagation(); onOpenInFolder(); }}
                            className="flex items-center gap-1 px-2 py-1 rounded-lg fs-2xs text-[var(--fg-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--brand-green)] transition"
                        >
                            <FolderOpen className="w-3.5 h-3.5" />
                            {labels.openInFolder}
                        </button>
                        <button
                            onClick={(event) => { event.stopPropagation(); onCopyPath(); }}
                            className="flex items-center gap-1 px-2 py-1 rounded-lg fs-2xs text-[var(--fg-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--brand-green)] transition"
                        >
                            <Copy className="w-3.5 h-3.5" />
                            {labels.copyPath}
                        </button>
                        <button
                            onClick={(event) => { event.stopPropagation(); onSearch(); }}
                            className="flex items-center gap-1 px-2 py-1 rounded-lg fs-2xs text-[var(--fg-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--brand-green)] transition"
                        >
                            <Search className="w-3.5 h-3.5" />
                            {labels.search}
                        </button>
                    </div>
                </div>
            )}
        </div>
    );
}
