// ============================================================================
// 横向功能标签条（肥鱼改造）
//
// 【为什么要动导航本身】
// 早先是「左侧固定一列竖向菜单 + 右侧内容」。用户看过之后的要求是
// 整个排版的布局和功能位置都要重做，不能只是换个颜色。
// 只改颜色不算换位置 —— 所以这里把导航整块搬到内容上方，做成一条横向的标签带。
//
// 【为什么还要在标签里显示扫到了多少】
// 竖向菜单的每一格只有「图标 + 名字 + 一句说明」，用户想比较各功能扫出了多少，
// 只能一个个点进去看。横向标签带横向空间更宽裕，顺手把每项的结果量摆在名字下面，
// 一眼就能看出「哪一项值得先清」。
// ============================================================================

import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { APP_MODULE_META } from '../config/moduleMeta';
import { useSettings } from '../contexts';
import { useDashboard } from '../contexts/DashboardContext';
import { formatSize } from '../utils/format';

/** 模块 id → DashboardContext 里的 key。名字不一样是因为历史原因，不能硬拼。 */
const MODULE_STATE_KEY = {
  'junk-clean': 'junk',
  'big-files': 'bigFiles',
  move: 'move',
  'social-clean': 'social',
  leftovers: 'leftovers',
} as const;

/**
 * 每个模块「还没扫过」时那行小字该怎么说。
 * 不能直接沿用 nav.json 的 xxxDesc —— 那是给侧栏一整列看的说明句，
 * 二十来个字放到标签下面会被 text-overflow 切成一串省略号，
 * 反而比什么都不写更难看。这里只留一句「还没扫过」量级的话。
 */
const NOT_SCANNED_KEY = {
  'junk-clean': 'notScanned',
  'big-files': 'notScannedLargeFiles',
  move: 'notScannedMove',
  'social-clean': 'notScannedSocialCache',
  leftovers: 'notScannedLeftovers',
} as const;

export function TopTabs() {
  const { t } = useTranslation('nav');
  // 「还没扫过」类文案在 common 命名空间下，和 nav 分开取
  const { t: tCommon } = useTranslation('common');
  const { settings, updateSettings } = useSettings();
  const { modules } = useDashboard();
  const listRef = useRef<HTMLDivElement>(null);
  const [indicator, setIndicator] = useState({ left: 0, width: 0 });

  const activeId = settings.activeModuleId;

  // 滑块位置：跟着当前选中项的真实 rect 走。
  // 【为什么不能只依赖 [activeId]】
  // 每格下面的小字会随扫描状态变化（「还没扫过」→「3.2 GB」），文字一变整格宽度就变，
  // 而 activeId 没变 —— 只用 [activeId] 当依赖，滑块就会停在旧位置，
  // 在界面上表现为「选中项左边好好的，右边却挂着一个灰色圆角块」。
  // 所以这里用 ResizeObserver 盯住列表本身，宽度一变就重量一次。
  useEffect(() => {
    const container = listRef.current;
    if (!container) return;

    const measure = () => {
      const el = container.querySelector<HTMLElement>(`[data-tab-id="${activeId}"]`);
      if (!el) return;
      setIndicator((prev) => {
        const next = { left: el.offsetLeft, width: el.offsetWidth };
        // 位置没变就不要 setState，否则每次观察回调都触发一次重渲染
        return prev.left === next.left && prev.width === next.width ? prev : next;
      });
    };

    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(container);
    // 字体加载完宽度会再变一次，这跟容器尺寸无关，得单独听一耳朵
    document.fonts?.ready.then(measure).catch(() => {});
    window.addEventListener('resize', measure);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', measure);
    };
  }, [activeId]);

  // 外部改了 activeModuleId（比如设置里恢复默认）时，把选中项滚进视野。
  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    const el = container.querySelector<HTMLElement>(`[data-tab-id="${activeId}"]`);
    el?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [activeId]);

  return (
    <nav className="top-tabs" aria-label={t('sidebarLabel')}>
      <div className="top-tabs__list" ref={listRef} role="tablist">
        {/* 滑块只是一层半透明底，绝对定位，不参与布局，所以不会因为它的宽度变化挤动标签 */}
        <span
          className="top-tabs__indicator"
          style={{ transform: `translateX(${indicator.left}px)`, width: indicator.width }}
          aria-hidden="true"
        />

        {APP_MODULE_META.map((module) => {
          const Icon = module.icon;
          const state = modules[MODULE_STATE_KEY[module.id]];
          const isActive = module.id === activeId;
          const scanning = state?.status === 'scanning';
          const done = state?.status === 'done' && state.fileCount > 0;

          return (
            <button
              key={module.id}
              type="button"
              role="tab"
              data-tab-id={module.id}
              aria-selected={isActive}
              className={`top-tabs__tab${isActive ? ' is-active' : ''}`}
              onClick={() => updateSettings({ activeModuleId: module.id })}
            >
              <span className="top-tabs__tab-icon-wrap">
                <Icon className="top-tabs__tab-icon" aria-hidden="true" />
                {scanning && <span className="top-tabs__tab-pulse" aria-hidden="true" />}
              </span>

              <span className="top-tabs__tab-text">
                <span className="top-tabs__tab-label">{t(module.label)}</span>
                <span className="top-tabs__tab-meta">
                  {scanning
                    ? `${state.progress}%`
                    : done
                      ? formatSize(state.totalSize)
                      : tCommon(NOT_SCANNED_KEY[module.id])}
                </span>
              </span>
            </button>
          );
        })}
      </div>
    </nav>
  );
}

export default TopTabs;
