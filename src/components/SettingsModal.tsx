// ============================================================================
// 设置弹窗组件
// 只负责弹窗生命周期、分类标签和页面路由；具体设置页面按功能拆分维护。
//
// 布局：顶部横向标签条 + 下方单栏居中内容（参考 macOS 系统设置）。
// 历史版本是「左侧竖排导航 + 可拖拽改宽」，窄窗口下要维护一堆宽度边界逻辑；
// 换成顶部分类后不再需要拖拽宽度，代码和交互都简单一档。
// ============================================================================

import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useTheme } from '../contexts';
import { AboutSettings } from './settings/AboutSettings';
import { GeneralSettings } from './settings/GeneralSettings';
import { GuideSettings } from './settings/GuideSettings';
import { DiskInfoSettings } from './settings/DiskInfoSettings';
import { SETTINGS_TABS } from './settings/constants';
import type { SettingsTab } from './settings/types';

interface SettingsModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export function SettingsModal({ isOpen, onClose }: SettingsModalProps) {
  const { t } = useTranslation('settings');
  const [activeTab, setActiveTab] = useState<SettingsTab>('general');
  const { mode, setMode } = useTheme();
  const [isVisible, setIsVisible] = useState(false);
  const [isAnimating, setIsAnimating] = useState(false);
  // 记录是否曾经进入可见状态，用于区分首次挂载预隐藏和关闭动画。
  const enteredRef = useRef(false);
  if (isVisible) enteredRef.current = true;

  useEffect(() => {
    if (isOpen) {
      setIsAnimating(true);
      setIsVisible(true);
      return;
    }

    setIsVisible(false);
    const timer = setTimeout(() => setIsAnimating(false), 190);
    return () => clearTimeout(timer);
  }, [isOpen]);

  if (!isOpen && !isAnimating) return null;

  return createPortal(
    <div className="fixed inset-0 z-[9999] flex items-center justify-center">
      <div
        className={`absolute inset-0 bg-black/40 backdrop-blur-sm glass-backdrop ${isVisible ? 'modal-overlay-in' : enteredRef.current ? 'modal-overlay-out' : 'opacity-0'}`}
        onClick={onClose}
      />

      <div className={`glass-dialog relative flex h-[80vh] w-[76vw] min-h-0 min-w-0 max-h-[calc(100vh-24px)] max-w-[calc(100vw-24px)] flex-col overflow-hidden rounded-2xl bg-[var(--bg-card)] shadow-2xl ${isVisible ? 'modal-content-in' : enteredRef.current ? 'modal-content-out' : 'opacity-0'}`}>
        {/* 顶部分类条：图标 + 文字横向排开，窗口再窄也只是横向滚动，不会挤压内容区 */}
        <header className="glass-nav-pane shrink-0 border-b border-[var(--border-color)] bg-[var(--bg-main)]">
          {/* 顶部条与下方正文共用同一条居中栏宽：标题、标签、内容左缘对齐，
              否则标签贴着窗口左边、正文缩在中间，会读成两块没关系的区域。 */}
          <div className="mx-auto w-full max-w-3xl px-6 pt-4">
            <div className="flex items-center justify-between gap-4">
              <h2 className="fs-sm font-semibold text-[var(--text-primary)]">{t('title')}</h2>
              {/* 关闭按钮：原来只有一个 25px 的裸 X（p-1.5 + h-4 w-4），
                  在 920px 宽的弹窗右上角小到几乎看不见，用户的第一反应是
                  "设置面板怎么关不掉"，而不是"右上角那个叉就是关闭"。
                  改成实心描边 + 文字：36px 高、带「关掉设置」四个字，
                  和标签条同一行右端对齐；同时保留 X 图标，认得图标的人也一眼能找到。
                  min-w 用 em 跟随用户字号设置，最大字号下不会被文字撑破。 */}
              <button
                type="button"
                onClick={onClose}
                className="flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-main)] px-3 fs-xs font-medium text-[var(--text-secondary)] transition-colors hover:border-[var(--border-strong)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                aria-label={t('close', { defaultValue: 'Close settings' })}
                title={t('close', { defaultValue: 'Close settings' })}
              >
                <X className="h-4 w-4" />
                <span className="whitespace-nowrap">{t('close', { defaultValue: 'Close settings' })}</span>
              </button>
            </div>

            <nav
              className="mt-2 flex items-stretch gap-1 overflow-x-auto pb-3 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
              role="tablist"
              aria-label={t('title')}
            >
              {SETTINGS_TABS.map(({ id, label, icon: Icon }) => {
                const isActive = activeTab === id;
                return (
                  <button
                    key={id}
                    type="button"
                    role="tab"
                    aria-selected={isActive}
                    onClick={() => setActiveTab(id)}
                    /* 选中态额外挂一个语义类：玻璃主题下要换成"玻璃胶囊"，
                       样式写在 App.css 的 html.glass 下 —— 不在 JSX 里判断外观，
                       换成别的主题时这条类名自然没有样式，原样保留。 */
                    className={`settings-tab${isActive ? ' settings-tab--active' : ''} flex shrink-0 items-center gap-2 rounded-xl px-3 py-2 fs-sm transition-colors ${isActive
                      ? 'bg-[var(--brand-green-10)] font-medium text-[var(--brand-green)]'
                      : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]'
                    }`}
                  >
                    <Icon className="h-4 w-4 shrink-0" />
                    <span className="whitespace-nowrap">{t(label)}</span>
                  </button>
                );
              })}
            </nav>
          </div>
        </header>

        <section className="settings-content min-h-0 flex-1 overflow-auto bg-[var(--bg-card)]">
          {/* 单栏居中：宽屏下正文不会拉成一整行，读起来更接近系统设置的排版。
              这里不再重复打印当前分类名——上方标签条已经把选中项显示出来了。 */}
          <div className="mx-auto w-full max-w-3xl px-6 py-6">
            {activeTab === 'general' && <GeneralSettings mode={mode} setMode={setMode} />}
            {activeTab === 'disk-info' && <DiskInfoSettings />}
            {activeTab === 'guide' && <GuideSettings />}
            {activeTab === 'about' && <AboutSettings />}
          </div>
        </section>
      </div>
    </div>,
    document.body,
  );
}

export default SettingsModal;
