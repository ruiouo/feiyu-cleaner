// ============================================================================
// 状态 / 风险徽章（四页共用）
//
// 原来四页各写一套：
//   CategoryCard.getRiskBadgeStyle   五档数字 → 类名
//   SocialCleanModule.riskLevelConfig  四档字符串 → {color,bgColor,borderColor}
//   SocialCleanModule.categoryColors   分类 → 类名
//   大文件页行内手写                    bg-rose-500/10 text-rose-600
// 同一个"不能删 / 高风险"在四页是三副脸（红 X、rose 底、灰降透明），
// 用户切标签一眼就看穿。
//
// 这里收成一份"语义 → 配色"的唯一真值。调用方只回答"这是什么性质"，
// 不再各自挑 Tailwind 色阶。
// ============================================================================

import type { ReactNode } from 'react';

/** 语义档位。选档位，不选颜色。 */
export type BadgeTone = 'safe' | 'info' | 'warning' | 'danger' | 'neutral';

const TONE_CLASS: Record<BadgeTone, string> = {
  // 安全：品牌绿
  safe: 'bg-[var(--brand-green-10)] text-[var(--brand-green)] border-[var(--brand-green-20)]',
  // 信息：主题蓝
  info: 'bg-[var(--color-info)]/10 text-[var(--color-info)] border-[var(--color-info)]/20',
  // 提醒：柔和橙
  warning: 'bg-[var(--color-warning)]/10 text-[var(--color-warning)] border-[var(--color-warning)]/20',
  // 危险：柔和红
  danger: 'bg-[var(--color-danger)]/10 text-[var(--color-danger)] border-[var(--color-danger)]/20',
  // 中性：仅用于"软件 / 文件夹"这类不含判断的标签
  neutral: 'bg-[var(--bg-hover)] text-[var(--fg-muted)] border-transparent',
};

interface RiskBadgeProps {
  tone: BadgeTone;
  children: ReactNode;
  /** 悬停说明（例如"系统托管，不可勾选"） */
  title?: string;
  className?: string;
}

export function RiskBadge({ tone, children, title, className = '' }: RiskBadgeProps) {
  return (
    <span
      className={`shrink-0 whitespace-nowrap px-2 py-0.5 fs-2xs font-medium rounded border ${TONE_CLASS[tone]} ${className}`}
      title={title}
    >
      {children}
    </span>
  );
}

/**
 * 数字风险等级（1~5，后端统一口径）→ 档位。
 * 1/2 安全、3/4 提醒、5 及以上危险 —— 与 CategoryCard 原来的五档映射等价，
 * 只是把"每档挑一次颜色"变成"每档选一次语义"。
 */
export function riskTone(level: number): BadgeTone {
  if (level <= 2) return 'safe';
  if (level <= 4) return 'warning';
  return 'danger';
}
