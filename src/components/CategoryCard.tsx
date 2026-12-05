// ============================================================================
// 分类卡片组件 - 支持主题切换
// 使用虚拟列表优化大量文件的渲染性能
// ============================================================================

import { useState, useRef, useMemo, memo, useCallback } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { AnimatePresence, motion } from 'framer-motion';
import {
  Folder,
  File,
  AlertTriangle,
  FolderOpen,
  ExternalLink,
  Search,
} from 'lucide-react';
import { openInFolder, openFile, openRecycleBin, openDiskCleanup } from '../api/commands';
import { stripWindowsDevicePrefix } from '../utils/searchEngine';
import type { CategoryScanResult, FileInfo } from '../types';
import { formatSize } from '../utils/format';
import { SelectCheckbox } from './ui/SelectCheckbox';
import { ExpandChevron } from './ui/ExpandChevron';
import { RiskBadge, riskTone } from './ui/RiskBadge';
import { useTranslation } from 'react-i18next';

// 风险等级只留「几档 → 什么文案」，配色统一由 ui/RiskBadge 决定。
const getRiskText = (level: number) => {
  switch (level) {
    case 1: return 'safe';
    case 2: return 'lowRisk';
    case 3: return 'mediumRisk';
    case 4: return 'highRisk';
    default: return 'criticalRisk';
  }
};

interface CategoryCardProps {
  category: CategoryScanResult;
  selectedPaths: Set<string>;
  onToggleFile: (path: string) => void;
  onToggleCategory: (categoryName: string, files: FileInfo[], selected: boolean) => void;
  onSearchFile: (file: FileInfo) => void;
  hasMore?: boolean;
  onLoadMore?: () => void;
  isLoadingMore?: boolean;
}

/**
 * 分类卡片组件 - 桌面应用风格
 */
export function CategoryCard({
  category,
  selectedPaths,
  onToggleFile,
  onToggleCategory,
  onSearchFile,
  hasMore = false,
  onLoadMore,
  isLoadingMore = false,
}: CategoryCardProps) {
  const { t: commonT } = useTranslation('common');
  const { t } = useTranslation('junkClean');
  const categoryName = t(`categories.${category.category}.name`, { defaultValue: category.display_name });
  const categoryDescription = t(`categories.${category.category}.description`, { defaultValue: category.description });
  const [expanded, setExpanded] = useState(false);
  const parentRef = useRef<HTMLDivElement>(null);

  // 使用useMemo缓存计算结果，避免重复计算
  const { selectedCount, selectedSize, isAllSelected, isPartialSelected } = useMemo(() => {
    let count = 0;
    let size = 0;
    for (const f of category.files) {
      if (selectedPaths.has(f.path)) {
        count++;
        size += f.size;
      }
    }
    return {
      selectedCount: count,
      selectedSize: size,
      isAllSelected: count === category.files.length && category.files.length > 0,
      isPartialSelected: count > 0 && count < category.files.length,
    };
  }, [category.files, selectedPaths]);

  // 虚拟列表配置
  const virtualizer = useVirtualizer({
    count: category.files.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 44, // 每行高度
    overscan: 10, // 预渲染数量
  });

  // 由系统托管的分类（旧版 Windows 安装）：应用内删不掉，也不该由应用删 ——
  // 删了用户就失去回退旧版本的能力。这里统一拦掉勾选，只保留
  // 「看占用大小 + 引导到系统磁盘清理」两条路径。
  const isSystemManaged = category.system_managed === true;

  const handleCategoryToggle = useCallback(() => {
    if (isSystemManaged) return;
    onToggleCategory(category.display_name, category.files, !isAllSelected);
  }, [category.display_name, category.files, isAllSelected, onToggleCategory, isSystemManaged]);

  const handleExpand = useCallback(() => {
    setExpanded(prev => !prev);
  }, []);

  if (category.files.length === 0) return null;

  return (
    <div className="bg-[var(--bg-card)] rounded-2xl overflow-hidden shadow-sm">
      {/* 分类头部 - 增加内边距 */}
      <div
        className="px-5 py-4 cursor-pointer hover:bg-[var(--bg-hover)] transition-colors select-none"
        onClick={handleExpand}
      >
        {/* 多语言分类名称长度不同，允许窄窗口换行，避免风险标签和统计信息互相挤压。 */}
        <div className="flex flex-wrap items-start gap-3 sm:flex-nowrap sm:gap-4">
          {/* 展开图标 —— 与另三页共用同一个组件，收起朝右、展开朝下 */}
          <ExpandChevron expanded={expanded} />

          {/* 复选框：与另三页共用同一个组件。系统托管的分类不提供勾选，走 blocked 态（红叉），
              不再用"灰色降透明"——那样用户只看到一块淡掉的方块，不知道是不能删还是没加载出来。 */}
          <div onClick={(e) => { e.stopPropagation(); handleCategoryToggle(); }}>
            <SelectCheckbox
              state={isSystemManaged ? 'blocked' : isAllSelected ? 'checked' : isPartialSelected ? 'partial' : 'unchecked'}
              title={isSystemManaged ? commonT('systemManagedHint') : undefined}
            />
          </div>

          {/* 分类图标 - 微信绿 10% 透明度圆角容器 */}
          <div className="w-10 h-10 rounded-xl bg-[var(--brand-green-10)] flex items-center justify-center text-[var(--brand-green)]">
            <Folder className="w-5 h-5" />
          </div>

          {/* 分类信息 */}
          <div className="min-w-[10.0rem] flex-1 sm:min-w-0">
            <div className="flex min-w-0 items-center gap-2">
              <span className="fs-sm font-medium text-[var(--text-primary)] truncate">
                {categoryName}
              </span>
              <RiskBadge tone={riskTone(category.risk_level)}>
                {commonT(getRiskText(category.risk_level))}
              </RiskBadge>
            </div>
            {/* 分类说明允许两行：删了会怎样的后半句正是用户判断的依据，行高由父级决定，两行不会撑破卡片。 */}
            <p className="fs-xs text-[var(--text-muted)] line-clamp-2 mt-1">{categoryDescription}</p>
          </div>

          {/* 统计信息 - tabular-nums 确保数字稳定 */}
          <div className="ml-auto shrink-0 text-right">
            <p className="fs-md font-bold text-[var(--text-primary)] tabular-nums">
              {formatSize(category.total_size)}
            </p>
            <p className="fs-xs text-[var(--text-muted)] tabular-nums">
              {commonT('fileCount', { count: category.file_count.toLocaleString() })}
              {selectedCount > 0 && (
                <span className="text-[var(--brand-green)] ml-1">
                  {/* 深度分类分页时提示完整删除口径，避免把当前页大小误认为分类总量。 */}
                  {hasMore && selectedCount === category.files.length
                    ? commonT('selectedPage', { count: selectedCount.toLocaleString() })
                    : commonT('selectedFiles', { count: selectedCount.toLocaleString(), size: formatSize(selectedSize) })}
                </span>
              )}
            </p>
          </div>
        </div>
      </div>

      {/* 文件列表 - 虚拟滚动。用高度动画包住列表，展开/折叠时不会再硬切。 */}
      <AnimatePresence initial={false}>
        {expanded && (
          <motion.div
            className="overflow-hidden border-t border-[var(--border-color)]"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: 'auto', opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={{ duration: 0.26, ease: [0.22, 1, 0.36, 1] }}
          >
            {/* 系统托管的分类：不给删除入口，改为引导系统磁盘清理。
                这类目录应用内删不掉（权限/占用），而且删掉会让用户失去回退旧版本的能力，
                所以规范做法是交给 Windows 自带的磁盘清理。 */}
            {isSystemManaged ? (
              <div className="px-5 py-2.5 bg-[var(--color-warning)]/10 border-b border-[var(--color-warning)]/20 flex flex-wrap items-center gap-2 fs-xs text-[var(--color-warning)]">
                <AlertTriangle className="w-4 h-4 shrink-0" />
                <span className="flex-1 min-w-[12em]">{commonT('systemManagedHint')}</span>
                <button
                  onClick={() => openDiskCleanup()}
                  className="shrink-0 px-2.5 py-1 rounded-lg border border-[var(--color-warning)]/40 hover:bg-[var(--color-warning)]/15 transition fs-xs font-medium"
                >
                  {commonT('openDiskCleanup')}
                </button>
              </div>
            ) : category.risk_level >= 3 && (
              <div className="px-5 py-2.5 bg-[var(--color-warning)]/10 border-b border-[var(--color-warning)]/20 flex items-center gap-2 fs-xs text-[var(--color-warning)]">
                <AlertTriangle className="w-4 h-4" />
                <span>{commonT('highRiskWarning')}</span>
              </div>
            )}

            {/* 虚拟列表容器 */}
            <div ref={parentRef} className="h-64 overflow-auto bg-[var(--bg-main)]">
              <div style={{ height: `${virtualizer.getTotalSize()}px`, width: '100%', position: 'relative' }}>
                {virtualizer.getVirtualItems().map((virtualRow) => {
                  const file = category.files[virtualRow.index];
                  const isSelected = selectedPaths.has(file.path);
                  return (
                      <VirtualFileItem
                        key={file.path}
                        file={file}
                        selected={isSelected}
                        selectable={!isSystemManaged}
                        onToggle={() => onToggleFile(file.path)}
                        onSearch={() => onSearchFile(file)}
                      style={{
                        position: 'absolute',
                        top: 0,
                        left: 0,
                        width: '100%',
                        height: `${virtualRow.size}px`,
                        transform: `translateY(${virtualRow.start}px)`,
                      }}
                    />
                  );
                })}
              </div>
            </div>
            {hasMore && onLoadMore && (
              <div className="px-5 py-2.5 border-t border-[var(--border-color)] flex justify-center">
                <button
                  onClick={onLoadMore}
                  disabled={isLoadingMore}
                  className="fs-xs text-[var(--brand-green)] hover:text-[var(--brand-green-hover)] disabled:text-[var(--text-faint)] transition"
                >
                  {isLoadingMore ? commonT('loading') : commonT('loadMore', { shown: category.files.length.toLocaleString(), total: category.file_count.toLocaleString() })}
                </button>
              </div>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

// ============================================================================
// 虚拟文件项组件 - 使用memo优化
// ============================================================================
interface VirtualFileItemProps {
  file: FileInfo;
  selected: boolean;
  /** 该项是否可勾选。系统托管的分类整片不可选，行也不显示可点光标。 */
  selectable?: boolean;
  onToggle: () => void;
  onSearch: () => void;
  style: React.CSSProperties;
}

const VirtualFileItem = memo(function VirtualFileItem({ file, selected, selectable = true, onToggle, onSearch, style }: VirtualFileItemProps) {
  const { t } = useTranslation('common');
  // 回收站的真实删除路径是隐藏的 $R 文件，界面展示元数据中的原始文件名，避免与 Explorer 看到的内容脱节。
  const displayPath = file.category === 'RecycleBin'
    ? file.name
    : stripWindowsDevicePrefix(file.path);
  const displayTitle = file.category === 'RecycleBin' && file.original_path
    ? t('originalLocation', { path: stripWindowsDevicePrefix(file.original_path) })
    : displayPath;

  return (
    <div
      style={style}
      className={`px-5 flex items-center gap-4 transition-colors
        ${selectable ? 'cursor-pointer' : 'cursor-default'}
        ${selected ? 'bg-[var(--brand-green-10)]' : 'hover:bg-[var(--bg-hover)]'}`}
      onClick={() => { if (selectable) onToggle(); }}
    >
      {/* 复选框：明细行也是 w-5，和行级同尺寸 ——
          原来这里是 w-4，展开后子行的勾选框比父行小一号，看着像两个控件。 */}
      <SelectCheckbox state={selected ? 'checked' : 'unchecked'} />

      {/* 文件图标 */}
      <div className="text-[var(--text-faint)]">
        {file.is_dir ? <Folder className="w-4 h-4" /> : <File className="w-4 h-4" />}
      </div>

      {/* 文件路径 */}
      <div className="flex-1 min-w-0">
        <p className="fs-xs text-[var(--text-secondary)] truncate" title={displayTitle}>
          {displayPath}
        </p>
      </div>

      {/* 文件大小 */}
      <div className="fs-xs text-[var(--text-muted)] tabular-nums">
        {formatSize(file.size)}
      </div>

      {/* 操作按钮 */}
      <div className="flex items-center gap-1 shrink-0">
        <button
          onClick={(e) => {
            e.stopPropagation();
            onSearch();
          }}
          className="p-1.5 hover:bg-[var(--bg-active)] rounded-lg transition text-[var(--text-muted)] hover:text-[var(--brand-green)]"
          title={t('searchDeletionAdvice')}
        >
          <Search className="w-4 h-4" />
        </button>
        <button
          onClick={(e) => {
            e.stopPropagation();
            if (file.category === 'RecycleBin') {
              openRecycleBin();
            } else {
              openInFolder(file.path);
            }
          }}
          className="p-1.5 hover:bg-[var(--bg-active)] rounded-lg transition text-[var(--text-muted)] hover:text-[var(--brand-green)]"
          title={file.category === 'RecycleBin' ? t('openRecycleBin') : t('openInFolder')}
        >
          <FolderOpen className="w-4 h-4" />
        </button>
        <button
          onClick={(e) => {
            e.stopPropagation();
            if (file.category === 'RecycleBin') {
              openRecycleBin();
            } else {
              openFile(file.path);
            }
          }}
          className="p-1.5 hover:bg-[var(--bg-active)] rounded-lg transition text-[var(--text-muted)] hover:text-[var(--brand-green)]"
          title={file.category === 'RecycleBin' ? t('openRecycleBin') : t('openFile')}
        >
          <ExternalLink className="w-4 h-4" />
        </button>
      </div>
    </div>
  );
});
