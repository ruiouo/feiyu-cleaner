// ============================================================================
// 磁盘清理工具 - 主应用组件
// 单页仪表盘布局，支持浅色/深色/跟随系统主题
// ============================================================================

import { useState, useCallback, useEffect, useRef } from 'react';
import { motion } from 'framer-motion';
import { Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { 
  SettingsModal, 
  TitleBar, 
  ToastProvider, 
  CockpitHeader,
  TopTabs,
  SplashScreen,
  BackToTopButton,
  OceanBackdrop,
  TrashModal,
} from './components';
import { DashboardProvider, useDashboardActions, FontSizeProvider, SettingsProvider, useSettings } from './contexts';
import { APP_MODULES } from './config/modules';
import { useWindowStatePersistence } from './utils/windowState';
import './App.css';

function PageTransitionAccent({ active }: { active: boolean }) {
  if (!active) return null;

  return (
    <motion.div
      // 只动画一条轻量流光，不让大结果 DOM 参与复杂过渡，兼顾质感和性能。
      className="pointer-events-none absolute inset-x-3 top-0 z-20 h-1 overflow-hidden rounded-full"
      initial={{ opacity: 0 }}
      animate={{ opacity: [0, 1, 0.85, 0] }}
      transition={{ duration: 0.56, ease: 'easeOut' }}
    >
      <motion.div
        className="h-full w-2/3 rounded-full bg-gradient-to-r from-transparent via-[var(--brand-green)] to-transparent shadow-[0_0_18px_color-mix(in_srgb,var(--brand-green)_65%,transparent)]"
        initial={{ x: '-130%' }}
        animate={{ x: '170%' }}
        transition={{ duration: 0.56, ease: [0.22, 1, 0.36, 1] }}
      />
    </motion.div>
  );
}

// ============================================================================
// 仪表盘内容组件
// ============================================================================

function DashboardContent() {
  const { triggerOneClickScan } = useDashboardActions();
  const { settings, isLayoutSwitching } = useSettings();
  const { t: commonT } = useTranslation('common');

  // 设置弹窗状态
  const [showSettings, setShowSettings] = useState(false);
  // 回收区抽屉状态：侧栏底部那个入口打开它
  const [showTrash, setShowTrash] = useState(false);
  // 三种布局共用同一个内容滚动区，模块实例不会因为模式切换被卸载，扫描结果和展开状态才能保留。
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  // 导航容器已经统一成上方的 TopTabs，不再是「侧栏 / 无侧栏」两种结构，
  // 所以这里只剩「一次看一页」与「一屏看所有卡」这一个区别。
  const isSinglePageLayout = settings.layoutMode !== 'cards';
  // 模块内部沿用页面模式语义，侧边栏只改变导航容器，不重复改动每个功能模块。
  const moduleLayoutMode = isSinglePageLayout ? 'pages' : 'cards';
  const [visibleModuleId, setVisibleModuleId] = useState(settings.activeModuleId);
  const [transitionModuleId, setTransitionModuleId] = useState(settings.activeModuleId);
  const [pageTransitionSequence, setPageTransitionSequence] = useState(0);
  const visibleModuleIdRef = useRef(settings.activeModuleId);

  // 一键扫描：通过触发器并发启动所有模块扫描
  const handleOneClickScan = useCallback(() => {
    triggerOneClickScan();
  }, [triggerOneClickScan]);

  useEffect(() => {
    if (!isSinglePageLayout) {
      setVisibleModuleId(settings.activeModuleId);
      setTransitionModuleId(settings.activeModuleId);
      visibleModuleIdRef.current = settings.activeModuleId;
      return;
    }

    const previousModuleId = visibleModuleIdRef.current;
    if (settings.activeModuleId === previousModuleId) return;

    // 页面模式下只让新页面做轻量入场动画，旧页面立即隐藏。
    // 大目录/全盘分析这类结果 DOM 很重，如果旧页面也参与离场动画，会触发大面积合成和掉帧。
    // 切换前先回到顶部，防止从长页面切到短页面时继承旧 scrollTop，出现大段空白和多余滚动条。
    scrollContainerRef.current?.scrollTo({ top: 0, behavior: 'auto' });
    visibleModuleIdRef.current = settings.activeModuleId;
    // 用序号切换两组等价 class，避免重新挂载模块也能稳定重播 CSS 入场动画。
    setPageTransitionSequence((current) => current + 1);
    setTransitionModuleId(settings.activeModuleId);
    setVisibleModuleId(settings.activeModuleId);
  }, [isSinglePageLayout, settings.activeModuleId]);

  useEffect(() => {
    if (!isSinglePageLayout) return;

    // 从卡片模式进入页面模式时也回到顶部，避免继承卡片总览的滚动位置。
    scrollContainerRef.current?.scrollTo({ top: 0, behavior: 'auto' });
  }, [isSinglePageLayout]);

  return (
    <div
      data-layout-mode={settings.layoutMode}
      aria-busy={isLayoutSwitching}
      // 根容器不再铺 --bg-base：底色改由 OceanBackdrop 那层（z-index:-1）负责，
      // 这里若保留不透明底色会把整层动态背景完全盖住。
      className={`relative h-screen flex flex-col overflow-hidden select-none${isLayoutSwitching ? ' layout-switching' : ''}`}
    >
      {/* 深海动态背景：纯装饰，铺在所有内容之下，pointer-events 全关 */}
      <OceanBackdrop />

      {/* 自定义标题栏 */}
      <TitleBar onSettingsClick={() => setShowSettings(true)} />

      {/* 驾驶舱主面板：吉祥物 + 问候 + 评分 + 每块盘一张小卡 + 一键扫。
          这一块取代了旧的那条 40px 细顶栏，也是「功能位置整体换掉」的第一处。 */}
      <CockpitHeader
        onOneClickScan={handleOneClickScan}
        // 【肥鱼改造】不再传 hideOneClickScan。
        // 早先在页面模式下藏掉一键扫描，理由是「怕用户以为只扫当前页」——
        // 那时功能入口在左侧竖菜单里，用户看不到其他模块的状态。
        // 现在四个模块并排成上方标签条，点一下就能看到每一格都在跑进度，
        // 「在扫全部」这件事本身就写在界面上，再藏掉按钮只会让右栏空一块。
        onOpenTrash={() => setShowTrash(true)}
      />

      {/* 横向功能标签条：取代旧的左侧那列竖向菜单。
          导航从「左边一列」搬到「内容上方一条」，是这次改造的核心位移。
          只在「一次看一页」的布局下出现 —— 卡片布局下所有模块已经铺在同一屏，
          点标签不会切换任何东西，留着就是一个点了没反应的死控件；
          那种布局该由锚点导航负责「跳到第几张卡」。 */}
      {isSinglePageLayout && <TopTabs />}

      {/* 设置弹窗 */}
      <SettingsModal isOpen={showSettings} onClose={() => setShowSettings(false)} />

      {/* 回收区抽屉：删掉的大文件和卸载残留先放这儿，能还原；清空才真正释放空间 */}
      <TrashModal isOpen={showTrash} onClose={() => setShowTrash(false)} />

      {/* 左侧纸飞机浮标导航已移除：功能本来就少，四页切换交给上方 TopTabs 就够，
          卡片布局也只是往下滚几张卡，留个浮标反而挡内容。 */}
      <BackToTopButton scrollContainerRef={scrollContainerRef} />
      {/* 主内容区 - 页面模式下模块实例仍常驻，但 inactive 模块会自行跳过重结果 DOM。
          这里不再铺 --bg-base：主内容区占满窗口，铺不透明底色会把 OceanBackdrop 完全盖住，
          那条动态背景就白做了。留空让它透出底层。
          侧栏模式已经取消：导航移到上方 TopTabs，这里不再渲染 SidebarNav。 */}
      <main className="flex-1 min-h-0 overflow-hidden">
        <div className="h-full min-h-0 min-w-0 flex flex-1 flex-col">
          <div ref={scrollContainerRef} className="flex-1 min-h-0 overflow-auto">
            <div className={`${isSinglePageLayout ? 'min-h-full box-border' : 'space-y-5'} relative p-6 dashboard-container module-stage`}>
              {APP_MODULES.map((moduleConfig) => {
                const ModuleComponent = moduleConfig.component;
                const isActivePage = visibleModuleId === moduleConfig.id;
                const shouldPlayPageEnter = isSinglePageLayout && isActivePage && transitionModuleId === moduleConfig.id;
                const pageEnterClass = shouldPlayPageEnter
                  ? pageTransitionSequence % 2 === 0
                    ? 'page-content-enter-even'
                    : 'page-content-enter-odd'
                  : '';
                return (
                  <div
                    key={moduleConfig.id}
                    data-module-id={moduleConfig.id}
                    className={
                      isSinglePageLayout
                        ? isActivePage
                          ? `relative z-10 overflow-visible ${pageEnterClass}`
                          : 'hidden'
                        : 'relative'
                    }
                    style={isActivePage && isSinglePageLayout ? { contentVisibility: 'auto' } : undefined}
                  >
                    <PageTransitionAccent active={isSinglePageLayout && isActivePage && transitionModuleId === moduleConfig.id} />
                    <ModuleComponent layoutMode={moduleLayoutMode} isPageActive={isActivePage} />
                  </div>
                );
              })}

              {/* 底部留白只给卡片总览使用，页面模式由固定 Footer 承接底部空间。 */}
              {!isSinglePageLayout && <div className="h-4" />}
            </div>
          </div>

          {/* Footer 不放进滚动区，短页面不会因为版权区参与滚动而出现额外空白。 */}
          {/* <Footer /> */}
        </div>
      </main>

      {isLayoutSwitching && (
        <div className="layout-switching-overlay" role="status" aria-live="polite">
          <div className="layout-switching-overlay__content">
            <Loader2 className="layout-switching-overlay__icon" aria-hidden="true" />
            <span>{commonT('layoutSwitching')}</span>
          </div>
        </div>
      )}
    </div>
  );
}

// ============================================================================
// 主应用组件
// ============================================================================

function App() {
  const [showSplash, setShowSplash] = useState(true);
  const handleSplashComplete = useCallback(() => setShowSplash(false), []);

  // 在启动屏期间恢复窗口尺寸，避免主界面出现后才突然改变布局。
  useWindowStatePersistence();

  // 启动屏和主界面共用同一个 WebView，避免双窗口初始化和窗口切换开销。
  if (showSplash) {
    return <SplashScreen onComplete={handleSplashComplete} />;
  }

  // 主窗口
  return (
    <FontSizeProvider>
      <SettingsProvider>
        <ToastProvider>
          <DashboardProvider>
            <DashboardContent />
          </DashboardProvider>
        </ToastProvider>
      </SettingsProvider>
    </FontSizeProvider>
  );
}

export default App;
