// ============================================================================
// 勾选框（四页共用）
//
// 为什么要有这个组件：四个清理模块各自手写了一份勾选框，尺寸从 w-3.5 / w-4 / w-5
// 三种都有，选中色还有 emerald-500（Tailwind 默认绿）和 --brand-green（品牌绿）两套。
// 用户切标签时最直观的"这不是同一个软件"就来自这里 —— 同一层级的勾选框，四个页面四个大小。
//
// 规格收在这里一处：边长 w-5、选中品牌绿、半选显示横杠、不可勾统一 soft-danger（base.css:84，
// 底色由 --color-danger 推导、深浅主题自动适配）。
//
// ⚠️ 本组件**不挂 onClick**：调用方一般让整行处理点击，勾选框自己再挂一个会导致
// 「点一下勾上、冒泡到行又取消」，表现为点了没反应（SocialCleanModule.tsx:1287 那段注释记的就是这个坑）。
// 需要独立点击时由调用方包一层。
// ============================================================================

import { Check, Minus, X } from 'lucide-react';

export type SelectCheckboxState = 'checked' | 'partial' | 'unchecked' | 'blocked';

interface SelectCheckboxProps {
  /** checked 全选、partial 半选、unchecked 未选、blocked 不可勾（画红叉） */
  state: SelectCheckboxState;
  /** 复选框尺寸，默认 w-5。只有"行内第二级"这种地方才该传小一号 */
  size?: 'sm' | 'md';
  /** 不可勾时的悬停说明 */
  title?: string;
  className?: string;
}

const BOX_CLASS: Record<SelectCheckboxState, string> = {
  // 选中 / 半选都用品牌绿：半选靠 50% 透明度区分，形状再叠一条横杠
  checked: 'bg-[var(--brand-green)] border-[var(--brand-green)]',
  partial: 'bg-[var(--brand-green)]/50 border-[var(--brand-green)]',
  unchecked: 'border-[var(--text-faint)]',
  // 不可勾：淡红底 + 淡红边（soft-danger 只改颜色，宽度类要自己带）
  blocked: 'soft-danger border-2 cursor-not-allowed',
};

export function SelectCheckbox({ state, size = 'md', title, className = '' }: SelectCheckboxProps) {
  const box = size === 'sm' ? 'w-4 h-4' : 'w-5 h-5';
  const mark = size === 'sm' ? 'w-2.5 h-2.5' : 'w-3 h-3';

  return (
    <div
      className={`${box} shrink-0 rounded border-2 flex items-center justify-center transition-colors ${BOX_CLASS[state]} ${className}`}
      title={title}
    >
      {state === 'checked' && <Check className={`${mark} text-white`} strokeWidth={3} />}
      {state === 'partial' && <Minus className={`${mark} text-white`} strokeWidth={3} />}
      {state === 'blocked' && <X className={`${mark} text-[var(--color-danger)]`} strokeWidth={3} />}
    </div>
  );
}
