// ============================================================================
// 通用下拉选择组件 - 适配主题配色
// ============================================================================

import { useState, useRef, useEffect, useLayoutEffect, useCallback } from 'react';
import { createPortal } from 'react-dom';
import { ChevronDown } from 'lucide-react';

export interface SelectOption<T extends string = string> {
  value: T;
  label: string;
  /** 完整提示文本；下拉项需要短标签时，用 title 保留完整信息。 */
  title?: string;
}

interface SelectProps<T extends string = string> {
  /** 当前选中值 */
  value: T;
  /** 选项列表 */
  options: SelectOption<T>[];
  /** 选中回调 */
  onChange: (value: T) => void;
  /** 宽度类名，默认 w-28 */
  widthClass?: string;
  /** 尺寸模式，小尺寸用于模块筛选条，默认保持设置页现有观感 */
  size?: 'sm' | 'md';
  /** 下拉列表高度类名，长列表需要限制高度避免撑破模块布局 */
  menuMaxHeightClass?: string;
  /** 是否禁用 */
  disabled?: boolean;
}

/** 下拉大致需要的高度；低于这个值就认为"下方放不下"。 */
const MENU_MIN_SPACE = 180;
/** 菜单最大高度上限，和原来 max-h-64（16rem）保持一致。 */
const MENU_MAX_HEIGHT = 224;
/** 菜单与触发器之间的间距。 */
const MENU_GAP = 6;

interface MenuAnchor {
  left: number;
  top: number;
  minWidth: number;
  maxHeight: number;
  openUpward: boolean;
  zIndex: number;
}

/**
 * 菜单该用多少层级。
 *
 * 菜单挂到 body 之后，就脱离了原先所在弹窗的层叠上下文 —— 设置页那种
 * `z-[9999]` 的模态里如果还用固定值，菜单会被模态的遮罩盖住。
 * 所以往上找祖先里最高的 z-index（只认已定位元素，静态元素的 z-index 不生效），
 * 取它 +10 盖住自己所在的容器；没有祖先层级时用 1000（高于模块内容与底部工具栏 20）。
 */
function resolveMenuZIndex(trigger: HTMLElement | null): number {
  let max = 1000;
  let el: HTMLElement | null = trigger;
  while (el && el !== document.body) {
    const cs = getComputedStyle(el);
    if (cs.position !== 'static') {
      const z = Number.parseInt(cs.zIndex, 10);
      if (Number.isFinite(z) && z + 10 > max) max = z + 10;
    }
    el = el.parentElement;
  }
  return max;
}

/**
 * 量出菜单该贴在哪儿。
 *
 * 之所以按"上方剩余空间"动态限高：菜单挂到 body 之后不再受卡片裁剪，
 * 但窗口本身仍会裁 —— 贴底的控制项向下展开会被切掉半个菜单。
 */
function measureAnchor(trigger: HTMLElement | null): MenuAnchor | null {
  if (!trigger) return null;
  const rect = trigger.getBoundingClientRect();
  const below = window.innerHeight - rect.bottom - MENU_GAP;
  const above = rect.top - MENU_GAP;
  // 下方够用就往下弹；不够再看上方是否更宽裕，否则仍然往下（宁可滚动也别翻到看不见的地方）
  const openUpward = below < MENU_MIN_SPACE && above > below;
  const space = openUpward ? above : below;
  return {
    left: rect.left,
    top: openUpward ? rect.top - MENU_GAP : rect.bottom + MENU_GAP,
    minWidth: rect.width,
    maxHeight: Math.max(MENU_MAX_HEIGHT > space ? space : MENU_MAX_HEIGHT, 96),
    openUpward,
    zIndex: resolveMenuZIndex(trigger),
  };
}

export function Select<T extends string = string>({
  value,
  options,
  onChange,
  widthClass = 'w-28',
  size = 'md',
  menuMaxHeightClass = 'max-h-64',
  disabled = false,
}: SelectProps<T>) {
  const [open, setOpen] = useState(false);
  /**
   * 菜单的定位信息。
   *
   * ⚠️ 菜单必须挂到 document.body，不能用 `absolute` 留在组件里。
   * 原因：模块卡是 `.glass-surface`，它带 backdrop-filter —— 按 CSS 规范这会创建
   * **层叠上下文**，于是菜单的 `z-50` 只能在这张卡片内部比较层级，跨到卡片外就输了。
   * 表现就是深度清理页的盘符下拉只露出第一行，其余被下面那张「搬家」卡片盖住。
   * 悬挂到 body 才能脱离那个上下文。
   */
  const [anchor, setAnchor] = useState<MenuAnchor | null>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const reposition = useCallback(() => {
    setAnchor(measureAnchor(containerRef.current));
  }, []);

  // 打开时量一次，之后跟着滚动/窗口尺寸重算；用 layout effect 避免先画到错误位置再跳
  useLayoutEffect(() => {
    if (!open) {
      setAnchor(null);
      return;
    }
    reposition();
  }, [open, reposition]);

  useEffect(() => {
    if (!open) return;
    // scroll 用捕获阶段：能收到所有可滚动祖先的滚动，不必逐个 attach
    window.addEventListener('scroll', reposition, true);
    window.addEventListener('resize', reposition);
    return () => {
      window.removeEventListener('scroll', reposition, true);
      window.removeEventListener('resize', reposition);
    };
  }, [open, reposition]);

  // 点击外部关闭。菜单已经不在 container 里，必须单独判 menuRef。
  const handleClickOutside = useCallback((e: MouseEvent) => {
    const target = e.target as Node;
    if (containerRef.current?.contains(target)) return;
    if (menuRef.current?.contains(target)) return;
    setOpen(false);
  }, []);

  useEffect(() => {
    if (open) {
      document.addEventListener('mousedown', handleClickOutside);
      return () => document.removeEventListener('mousedown', handleClickOutside);
    }
  }, [open, handleClickOutside]);

  // ESC 关闭
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open]);

  const selectedOption = options.find(o => o.value === value);
  const triggerSizeClass = size === 'sm' ? 'px-2.5 py-1.5 rounded-lg' : 'px-3 py-2 rounded-xl';
  const optionSizeClass = size === 'sm' ? 'px-2.5 py-1.5' : 'px-3 py-2';

  return (
    <div ref={containerRef} className={`relative ${widthClass}`}>
      {/* 触发器 */}
      <button
        type="button"
        disabled={disabled}
        onClick={() => setOpen(!open)}
        className={`w-full flex items-center justify-between gap-2 ${triggerSizeClass} fs-sm
          bg-[var(--bg-card)]
          border ${open ? 'border-[var(--brand-green)] ring-2 ring-[var(--brand-green)]/20' : 'border-[var(--border-color)]'}
          hover:border-[var(--brand-green)]/50 hover:bg-[var(--bg-hover)]
          text-[var(--text-primary)] font-medium
          focus:outline-none focus:ring-2 focus:ring-[var(--brand-green)]/20
          transition-all duration-200
          ${disabled ? 'opacity-50 cursor-not-allowed' : 'cursor-pointer'}`}
      >
        <span className="min-w-0 truncate" title={selectedOption?.title ?? selectedOption?.label ?? value}>
          {selectedOption?.label ?? value}
        </span>
        <ChevronDown
          className={`w-4 h-4 text-[var(--text-muted)] transition-transform duration-200 ${
            open ? 'rotate-180' : ''
          }`}
        />
      </button>

      {/* 下拉列表：挂到 body，脱离卡片的层叠上下文 */}
      {open && anchor && createPortal(
        <div
          ref={menuRef}
          /* ⚠️ 宽度不能是 w-full：那是"跟着触发器宽度走"，
             触发器一旦是自适应（w-auto，比如顶栏那个盘符选择器只有 "C: ⌄" 那么宽），
             菜单项就会被截成 "D: o..."。这里「至少和触发器一样宽，内容更多时按最长项撑开」。 */
          className={`glass-overlay fixed py-1 rounded-xl
            bg-[var(--glass-overlay-bg,var(--bg-card))] border border-[var(--border-color)]
            shadow-lg shadow-black/5 overflow-y-auto ${menuMaxHeightClass}
            animate-in fade-in duration-150`}
          style={{
            left: anchor.left,
            // 向上弹时改用 bottom 定位：maxHeight 会变化，用 top 会有累积误差
            top: anchor.openUpward ? undefined : anchor.top,
            bottom: anchor.openUpward ? window.innerHeight - anchor.top : undefined,
            minWidth: anchor.minWidth,
            maxHeight: anchor.maxHeight,
            zIndex: anchor.zIndex,
          }}
        >
          {/* 筛选项可能来自平台/模型类型，数量不可控；截断与滚动能避免下拉层挤压结果区。 */}
          {options.map((option) => {
            const isSelected = option.value === value;
            return (
              <button
                key={option.value}
                type="button"
                onClick={() => {
                  onChange(option.value);
                  setOpen(false);
                }}
                className={`w-full flex items-center justify-between gap-2 ${optionSizeClass} fs-sm
                  transition-colors duration-100
                  ${isSelected
                    ? 'bg-[var(--brand-green)]/10 text-[var(--brand-green)] font-medium'
                    : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
                  }`}
              >
                <span className="min-w-0 truncate" title={option.title ?? option.label}>{option.label}</span>
                {isSelected && (
                  <span className="w-1.5 h-1.5 shrink-0 rounded-full bg-[var(--brand-green)]" />
                )}
              </button>
            );
          })}
        </div>,
        document.body,
      )}
    </div>
  );
}
