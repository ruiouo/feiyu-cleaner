// 布局切换时的窗口尺寸协调
// 一次一页（pages）需要两块并排内容的宽度，因此在切换前先完成窗口约束。

import { currentMonitor, getCurrentWindow, LogicalSize } from '@tauri-apps/api/window';
import { DEFAULT_LAYOUT_MODE, type LayoutMode } from '../config/moduleMeta';

export const BASE_WINDOW_MIN_SIZE = { width: 820, height: 610 } as const;
// 一次一页布局里内容上方多一条标签条（66px）和一块驾驶舱面板，
// 高度给到 680 才不至于让模块卡片的底部动作条一进来就被压掉。
export const PAGES_WINDOW_MIN_SIZE = { width: 1024, height: 680 } as const;
// 预留少量工作区边距，避免窗口贴边时被任务栏或系统缩放误判为超出屏幕。
export const WINDOW_WORK_AREA_MARGIN = 24;

interface WindowLayoutSize {
  width: number;
  height: number;
}

export function getSavedLayoutMode(): LayoutMode {
  try {
    const savedSettings = JSON.parse(localStorage.getItem('feiyu-settings') ?? '{}') as { layoutMode?: unknown };
    // 没有缓存（首次启动）时与设置默认值保持一致，否则窗口最小尺寸会按卡片模式准备，
    // 而界面已经渲染标签条，导致标签被裁切。
    return savedSettings.layoutMode === 'pages' || savedSettings.layoutMode === 'sidebar'
      ? savedSettings.layoutMode
      : savedSettings.layoutMode === 'cards'
        ? 'cards'
        : DEFAULT_LAYOUT_MODE;
  } catch (error) {
    // 设置损坏时使用默认布局，避免启动阶段因尺寸策略阻断主界面。
    console.warn('读取窗口布局设置失败:', error);
    return DEFAULT_LAYOUT_MODE;
  }
}

function toLogicalSize(physicalSize: { width: number; height: number }, scaleFactor: number): WindowLayoutSize {
  return {
    width: physicalSize.width / scaleFactor,
    height: physicalSize.height / scaleFactor,
  };
}

export function getWindowMinimumSize(layoutMode: LayoutMode) {
  // 'sidebar' 是历史取值（用户 localStorage 里可能还存着）：它的行为现在与 'pages' 完全一致，
  // 所以尺寸也按 pages 算，不能掉回更小的卡片尺寸。
  return layoutMode === 'cards' ? BASE_WINDOW_MIN_SIZE : PAGES_WINDOW_MIN_SIZE;
}

export function getMaximumLogicalWindowSize(
  workArea: { width: number; height: number },
  scaleFactor: number,
): WindowLayoutSize | null {
  if (!Number.isFinite(scaleFactor) || scaleFactor <= 0) return null;

  // 工作区尺寸来自物理像素，边距也先按物理像素扣除，保证不同 DPI 下规则一致。
  return {
    width: Math.max(1, Math.floor((workArea.width - WINDOW_WORK_AREA_MARGIN) / scaleFactor)),
    height: Math.max(1, Math.floor((workArea.height - WINDOW_WORK_AREA_MARGIN) / scaleFactor)),
  };
}

export function getEffectiveWindowMinimumSize(
  layoutMode: LayoutMode,
  maximumSize: WindowLayoutSize | null,
): WindowLayoutSize {
  const configuredMinimum = getWindowMinimumSize(layoutMode);
  if (!maximumSize) return configuredMinimum;

  // 小分辨率设备无法达到设计目标时服从工作区，避免最小尺寸大于屏幕可用空间。
  return {
    width: Math.max(1, Math.min(configuredMinimum.width, maximumSize.width)),
    height: Math.max(1, Math.min(configuredMinimum.height, maximumSize.height)),
  };
}

interface WindowBounds {
  currentSize: WindowLayoutSize;
  maximumSize: WindowLayoutSize | null;
}

async function readWindowBounds(): Promise<WindowBounds> {
  const appWindow = getCurrentWindow();
  const scaleFactor = await appWindow.scaleFactor();
  if (!Number.isFinite(scaleFactor) || scaleFactor <= 0) {
    throw new Error('无法读取当前窗口缩放比例');
  }

  const [physicalInnerSize, monitor] = await Promise.all([
    appWindow.innerSize(),
    currentMonitor(),
  ]);

  return {
    currentSize: toLogicalSize(physicalInnerSize, scaleFactor),
    maximumSize: monitor
      ? getMaximumLogicalWindowSize({ width: monitor.workArea.size.width, height: monitor.workArea.size.height }, scaleFactor)
      : null,
  };
}

async function setWindowMinimumSize(layoutMode: LayoutMode, maximumSize: WindowLayoutSize | null) {
  const minimumSize = getEffectiveWindowMinimumSize(layoutMode, maximumSize);
  await getCurrentWindow().setMinSize(new LogicalSize(minimumSize.width, minimumSize.height));
}

export async function prepareWindowForLayout(layoutMode: LayoutMode): Promise<void> {
  const bounds = await readWindowBounds();

  // 只设最小尺寸，不再主动撑大窗口。
  // 原来的 expandWindowForSidebar 是「切到侧栏就把窗口撑到 1080×720」——
  // 侧栏没了以后这一步等于「用户点一下设置，窗口自己变大」，很突兀；
  // 而且它还要处理保持窗口中心、限制在工作区内，一整套逻辑只为一个已删除的布局服务。
  await setWindowMinimumSize(layoutMode, bounds.maximumSize);
}

export async function prepareWindowForSavedLayout(): Promise<LayoutMode> {
  const savedLayoutMode = getSavedLayoutMode();
  await prepareWindowForLayout(savedLayoutMode);
  return savedLayoutMode;
}
