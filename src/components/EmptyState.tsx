// ============================================================================
// 通用空数据占位组件
// ============================================================================

import type { ComponentType, ReactNode } from 'react';
import { CheckCircle2, Sparkles } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface EmptyStateProps {
  /** 用图标承载当前状态，避免不同模块各自写一套空白占位。 */
  icon?: ComponentType<{ className?: string }>;
  title?: string;
  description?: string;
  action?: ReactNode;
  tone?: 'neutral' | 'success';
  compact?: boolean;
  className?: string;
  /** 插画地址（/xxx.svg）。传了就用插画替代小图标 —— 空状态面积大，
   *  只放一个图标会显得空洞；插画还能承载产品形象，比纯色块有效得多。 */
  illustration?: string;
  /** 插画的替代文本，仅在传 illustration 时生效。 */
  illustrationAlt?: string;
}

/**
 * 通用空状态。
 *
 * 底板为什么用「深色内嵌渐变」而不是亮色：
 * 空状态占屏面积最大，如果它是最亮的一块，整个界面就缺暗部（实测亮度直方图
 * 92% 的像素挤在 lum 40~90 一条窄带里，画面读作均匀扁平），
 * 而且插画的浅蓝会和板底糊在一起。深底 + 虚线边读作"深海里的一个舱窗"，
 * 插画就是窗里的东西 —— 衬托关系一旦成立，同样的配色立刻有层次。
 *
 * 虚线边的颜色不写在 className 里：Tailwind v4 没为
 * border-[color-mix(...)] 这种任意值生成规则，computed 出来是透明色，
 * 边框实际上一条都没画。改由 layout.css 的 .empty-state--outlined 承担。
 *
 * 底板也不写在 className 里：写死深色在浅色主题下会变成一块脏灰，
 * 改由 .empty-state--surface 读 --empty-surface-* 变量，两套主题各自给值。
 */
export function EmptyState({
  icon,
  title,
  description,
  action,
  tone = 'neutral',
  compact = false,
  className = '',
  illustration,
  illustrationAlt = '',
}: EmptyStateProps) {
  const { t } = useTranslation('common');
  // 默认空状态由公共语言包提供，业务页面传入的专属标题仍然优先保留。
  const resolvedTitle = title ?? t('noData');
  const resolvedDescription = description ?? t('emptyDescription');
  const Icon = icon ?? (tone === 'success' ? CheckCircle2 : Sparkles);
  const iconClassName = tone === 'success'
    ? 'bg-[var(--brand-green-10)] text-[var(--brand-green)]'
    : 'bg-[var(--brand-green-10)] text-[var(--brand-green)]';

  return (
    <div
      className={`empty-state relative overflow-hidden flex flex-col items-center justify-center rounded-xl empty-state--outlined border border-dashed empty-state--surface px-6 text-center ${
        compact ? 'empty-state--compact min-h-[18.57rem] py-8' : 'min-h-[22.86rem] py-14'
      } ${className}`}
    >
      {/* 装饰圆斑只在「没有插画」时出现：
          有插画时它们会在深底上显成两块莫名的浅色方块（截图验证过），
          而插画本身已经承担了视觉锚点的作用。 */}
      {!illustration && (
        <>
          <div className="pointer-events-none absolute -left-10 -top-10 h-32 w-32 rounded-full bg-[var(--brand-green)]/10" />
          <div className="pointer-events-none absolute -right-12 bottom-4 h-28 w-28 rounded-full bg-[var(--brand-green)]/10" />
        </>
      )}
      {illustration ? (
        // 插画高度跟着 compact 走：紧凑态（列表上方的小空状态）不能占掉半屏，
        // 常规态给足尺寸才有视觉锚点的作用。
        <img
          src={illustration}
          alt={illustrationAlt}
          className={`relative mb-2 select-none ${compact ? 'h-24' : 'h-52'}`}
          draggable={false}
        />
      ) : (
        <div className={`relative mb-3 flex h-14 w-14 items-center justify-center rounded-2xl shadow-sm ${iconClassName}`}>
          <Icon className="h-6 w-6" />
        </div>
      )}
      {/* 字号走统一阶梯（var(--text-*)），不用 Tailwind 的 fs-sm/fs-xs：
          后者背后是另一套 rem 阶梯，两套并存会让"同一视觉层级"的字在不同组件里不一样大。 */}
      <p className="relative fs-md font-semibold text-[var(--text-primary)]">
        {resolvedTitle}
      </p>
      {resolvedDescription && (
        <p className="relative mt-1.5 max-w-md fs-xs leading-relaxed text-[var(--text-muted)]">
          {resolvedDescription}
        </p>
      )}
      {action && <div className="relative mt-4">{action}</div>}
    </div>
  );
}
