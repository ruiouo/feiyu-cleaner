// ============================================================================
// 页面级统计条
//
// 四个功能页（清垃圾 / 大文件 / 聊天缓存 / 卸载残留）过去各写各的统计表达：
// 清垃圾是四格卡，大文件是一条细条 + 排序条，聊天缓存只有一行字，
// 卸载残留只有一张黄提示卡 —— 切标签时「头部下面第一块是什么」完全不一样，
// 看起来就是四个不同的软件拼在一起。
//
// 现在四页统一：操作条之后、列表之前，第一位永远是这条四格统计。
// 数据由各模块自己算好传进来，这里只管展示，不认识任何扫描业务。
// ============================================================================

import type { ReactNode } from 'react';
import { FileSearch, Clock, Trash2, CheckCircle2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatSize, formatDuration } from '../utils/format';

interface ModuleStatStripProps {
  /** 发现条目数（文件数或分组数，按模块语义） */
  foundCount: number;
  /** 可清理的总字节数 */
  cleanableSize: number;
  /** 已选中的条目数 */
  selectedCount: number;
  /** 已选中的总字节数 */
  selectedSize: number;
  /** 扫描耗时（毫秒） */
  durationMs: number;
  /**
   * 「扫描耗时」格右上角的附加入口。
   * 耗时明细浮层、扫描引擎徽章这类"想知道才看"的东西都塞这里，
   * 免得它们各自在页面上另起一行、把四页结构又拉开。
   */
  durationDetail?: ReactNode;
  /** 覆盖默认文案；缺省用 common 命名空间里的通用词 */
  foundLabel?: string;
  cleanableLabel?: string;
  selectedLabel?: string;
  durationLabel?: string;
}

interface StatCellProps {
  icon: ReactNode;
  label: ReactNode;
  value: ReactNode;
  /** 数值颜色，默认主文字色；「可清理」用橙色、「已选中」用绿色 */
  valueClassName?: string;
  extra?: ReactNode;
}

/** 统计条里的单格。四格共用同一套内边距与字号，避免各模块再调一次。 */
function StatCell({ icon, label, value, valueClassName, extra }: StatCellProps) {
  return (
    <div className="bg-[var(--bg-card)] rounded-xl border border-[var(--border-default)] px-4 py-3">
      <div className="flex items-center gap-2 mb-1">
        {icon}
        <span className="fs-xs text-[var(--fg-muted)]">{label}</span>
        {extra && <span className="ml-auto -mr-1 flex items-center">{extra}</span>}
      </div>
      <p className={`fs-md font-bold tabular-nums ${valueClassName ?? 'text-[var(--fg-primary)]'}`}>
        {value}
      </p>
    </div>
  );
}

export function ModuleStatStrip({
  foundCount,
  cleanableSize,
  selectedCount,
  selectedSize,
  durationMs,
  durationDetail,
  foundLabel,
  cleanableLabel,
  selectedLabel,
  durationLabel,
}: ModuleStatStripProps) {
  const { t } = useTranslation('common');

  return (
    <div className="grid grid-cols-4 gap-3">
      <StatCell
        icon={<FileSearch className="w-4 h-4 text-[var(--color-success)]" />}
        label={foundLabel ?? t('filesFound')}
        value={foundCount.toLocaleString()}
      />
      <StatCell
        icon={<Trash2 className="w-4 h-4 text-[var(--color-warning)]" />}
        label={cleanableLabel ?? t('cleanable')}
        value={formatSize(cleanableSize)}
        valueClassName="text-[var(--color-warning)]"
      />
      <StatCell
        icon={<CheckCircle2 className="w-4 h-4 text-[var(--color-success)]" />}
        label={selectedLabel ?? t('selected')}
        value={
          <>
            {selectedCount.toLocaleString()}
            <span className="fs-sm font-normal text-[var(--fg-muted)] ml-1">
              ({formatSize(selectedSize)})
            </span>
          </>
        }
        valueClassName="text-[var(--color-success)]"
      />
      <StatCell
        icon={<Clock className="w-4 h-4 text-[var(--color-info)]" />}
        label={durationLabel ?? t('scanDuration')}
        value={formatDuration(durationMs)}
        extra={durationDetail}
      />
    </div>
  );
}
