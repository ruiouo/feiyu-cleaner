// ============================================================================
// 组件导出索引
// ============================================================================

export { ScanSummary } from './ScanSummary';
export { CategoryCard } from './CategoryCard';
export { ErrorAlert } from './ErrorAlert';
// 渲染期异常兜底：WebView 里没有刷新按钮，出错必须给用户一条自救路径
export { ErrorBoundary } from './ErrorBoundary';
export { EmptyState } from './EmptyState';
export { SettingsModal } from './SettingsModal';
export { TitleBar } from './TitleBar';
export { ModuleScanProgress } from './ModuleScanProgress';
export { ModuleOperationToolbar } from './ModuleOperationToolbar';
export { ConfirmDialog } from './ConfirmDialog';
// BackButton 已废弃删除（全项目零引用，页面返回统一用顶栏的返回入口）
export { BackToTopButton } from './BackToTopButton';
export { ToastProvider, useToast } from './Toast';
export type { ToastType, ToastItem } from './Toast';
// 开屏欢迎弹窗已按需求移除（用户明确说不用每次启动都讲一遍说明）
export { ModuleCard } from './ModuleCard';
// 驾驶舱主面板：取代早先那条细顶栏。左边吉祥物+问候，中间每块盘一张小卡，右边一键扫。
export { CockpitHeader } from './CockpitHeader';
// 横向功能标签条：取代早先左侧那列竖向菜单。每格带「这一项扫出了多少」。
export { TopTabs } from './TopTabs';
export { SplashScreen } from './SplashScreen';
export { Footer } from './Footer';
// 左侧纸飞机浮标导航 AnchorNav 已按需求移除（功能少，上方 TopTabs 已够用）
// 回收区抽屉：删除进去的东西放这儿，能还原，清空才真正释放空间
export { TrashModal } from './TrashModal';
// 深海动态背景：纯装饰层，铺在最底下，不参与任何交互
export { OceanBackdrop } from './OceanBackdrop';
export * from './modules';
