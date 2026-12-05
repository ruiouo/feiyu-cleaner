// ============================================================================
// 仪表盘状态管理 Context
// 管理所有清理模块的扫描状态，支持并发扫描和实时进度更新
// ============================================================================

import { createContext, useContext, useState, useCallback, useEffect, useMemo, ReactNode } from 'react';
import {
  cancelLargeFileScan,
  getDiskInfo,
} from '../api/commands';
import type { DiskInfo } from '../types';

// ============================================================================
// 类型定义
// ============================================================================

/** 模块扫描状态 */
export type ModuleStatus = 'idle' | 'scanning' | 'done' | 'error';

/** 单个模块的状态 */
export interface ModuleState {
  /** 模块状态 */
  status: ModuleStatus;
  /** 扫描进度（0-100） */
  progress: number;
  /** 发现的文件数量 */
  fileCount: number;
  /** 可清理的总大小 */
  totalSize: number;
  /** 错误信息 */
  error: string | null;
  /** 最后更新时间 */
  lastUpdated: number;
}

/** 所有模块的状态映射 */
export interface ModulesState {
  /** 垃圾清理模块 */
  junk: ModuleState;
  /** 深度清理模块（原大文件清理） */
  bigFiles: ModuleState;
  /** 搬家模块：和深度清理扫同一批东西，但只挪不删 */
  move: ModuleState;
  /** 社交软件清理模块 */
  social: ModuleState;
  /** 卸载残留模块 */
  leftovers: ModuleState;
}

/** 仪表盘 Context 值类型 */
export interface DashboardContextValue {
  /** 磁盘信息 */
  diskInfo: DiskInfo | null;
  /** 所有模块的状态 */
  modules: ModulesState;
  /** 当前展开的模块ID */
  expandedModule: string | null;
  /** 设置展开的模块 */
  setExpandedModule: (moduleId: string | null) => void;
  /** 更新模块状态 */
  updateModuleState: (moduleId: keyof ModulesState, state: Partial<ModuleState>) => void;
  /** 刷新磁盘信息 */
  refreshDiskInfo: () => Promise<void>;
  /** 是否有任何模块正在扫描 */
  isAnyScanning: boolean;
  /**
   * 刷新右上角那排盘符数字。
   * 名字里的 Health 是历史遗留：健康评分功能已删，但「清理完要把可用空间重读一遍」
   * 这个副作用留着，模块文件里的调用点不用改。
   */
  triggerHealthRefresh: () => void;
  /** 一键扫描触发器（递增数字，各模块监听此值变化来启动扫描） */
  oneClickScanTrigger: number;
  /** 触发一键扫描 */
  triggerOneClickScan: () => void;
  /** 停止所有扫描 */
  stopAllScans: () => void;
  /** 全局停止触发器，模块用它丢弃被取消任务的异步返回。 */
  stopScanTrigger: number;
}

interface DashboardActionsValue {
  setExpandedModule: (moduleId: string | null) => void;
  updateModuleState: (moduleId: keyof ModulesState, state: Partial<ModuleState>) => void;
  refreshDiskInfo: () => Promise<void>;
  triggerHealthRefresh: () => void;
  triggerOneClickScan: () => void;
  stopAllScans: () => void;
}

interface DashboardSignalsValue {
  expandedModule: string | null;
  oneClickScanTrigger: number;
  stopScanTrigger: number;
}

interface DashboardSummaryValue {
  diskInfo: DiskInfo | null;
  isAnyScanning: boolean;
}

// ============================================================================
// 初始状态
// ============================================================================

/** 模块初始状态 */
const initialModuleState: ModuleState = {
  status: 'idle',
  progress: 0,
  fileCount: 0,
  totalSize: 0,
  error: null,
  lastUpdated: 0,
};

/** 所有模块初始状态 */
const initialModulesState: ModulesState = {
  junk: { ...initialModuleState },
  bigFiles: { ...initialModuleState },
  move: { ...initialModuleState },
  social: { ...initialModuleState },
  leftovers: { ...initialModuleState },
};

// ============================================================================
// Context 创建
// ============================================================================

const DashboardContext = createContext<DashboardContextValue | null>(null);
const DashboardActionsContext = createContext<DashboardActionsValue | null>(null);
const DashboardSignalsContext = createContext<DashboardSignalsValue | null>(null);
const DashboardSummaryContext = createContext<DashboardSummaryValue | null>(null);

const ModuleStateContexts: { [K in keyof ModulesState]: React.Context<ModuleState | null> } = {
  junk: createContext<ModuleState | null>(null),
  bigFiles: createContext<ModuleState | null>(null),
  move: createContext<ModuleState | null>(null),
  social: createContext<ModuleState | null>(null),
  leftovers: createContext<ModuleState | null>(null),
};

// ============================================================================
// Provider 组件
// ============================================================================

interface DashboardProviderProps {
  children: ReactNode;
}

export function DashboardProvider({ children }: DashboardProviderProps) {
  // 磁盘信息
  const [diskInfo, setDiskInfo] = useState<DiskInfo | null>(null);
  // 模块状态
  const [modules, setModules] = useState<ModulesState>(initialModulesState);
  // 当前展开的模块
  const [expandedModule, setExpandedModule] = useState<string | null>(null);
  // 一键扫描触发器
  const [oneClickScanTrigger, setOneClickScanTrigger] = useState(0);
  const [stopScanTrigger, setStopScanTrigger] = useState(0);

  // 刷新磁盘信息
  const refreshDiskInfo = useCallback(async () => {
    try {
      const info = await getDiskInfo();
      setDiskInfo(info);
    } catch (error) {
      console.error('获取磁盘信息失败:', error);
    }
  }, []);

  // 刷新右上角那排盘符数字。
  // 名字里的 Health 是历史遗留：这里原本还会连带刷新健康评分，评分已经删掉，
  // 但「清理完要把可用空间重读一遍」这件事没变，所以函数名保持不动，只留磁盘这一段。
  // ⚠️ 各模块清理完成后调的都是这个函数，而右上角数字来自本组件挂载时
  // 读的那一次快照 —— 不重读就会出现「已经清理出空间、资源管理器里也变了，
  // 但右上角数字不动，要重启软件才对」。
  const triggerHealthRefresh = useCallback(() => {
    void getDiskInfo()
      .then(setDiskInfo)
      .catch(error => console.error('刷新磁盘信息失败:', error));
  }, []);

  // 触发一键扫描
  const triggerOneClickScan = useCallback(() => {
    setOneClickScanTrigger(n => n + 1);
  }, []);

  // 停止所有扫描
  const stopAllScans = useCallback(() => {
    // 先通知支持取消的后端任务，避免 UI 已停止但 MFT/文件扫描仍在后台占用 IO。
    void cancelLargeFileScan().catch(error => console.error('停止大文件扫描失败:', error));
    setStopScanTrigger(n => n + 1);

    // 将所有正在扫描的模块状态重置为 idle
    setModules(prev => {
      const newModules = { ...prev };
      (Object.keys(newModules) as Array<keyof ModulesState>).forEach(key => {
        if (newModules[key].status === 'scanning') {
          newModules[key] = { ...newModules[key], status: 'idle', progress: 0 };
        }
      });
      return newModules;
    });
  }, []);

  // 更新模块状态
  const updateModuleState = useCallback((moduleId: keyof ModulesState, state: Partial<ModuleState>) => {
    setModules(prev => ({
      ...prev,
      [moduleId]: {
        ...prev[moduleId],
        ...state,
        lastUpdated: Date.now(),
      },
    }));
  }, []);

  // 计算是否有任何模块正在扫描
  const isAnyScanning = useMemo(
    () => Object.values(modules).some(m => m.status === 'scanning'),
    [modules]
  );

  // 初始化加载
  useEffect(() => {
    refreshDiskInfo();
  }, [refreshDiskInfo]);

  const actionsValue = useMemo<DashboardActionsValue>(() => ({
    setExpandedModule,
    updateModuleState,
    refreshDiskInfo,
    triggerHealthRefresh,
    triggerOneClickScan,
    stopAllScans,
  }), [
    setExpandedModule,
    updateModuleState,
    refreshDiskInfo,
    triggerHealthRefresh,
    triggerOneClickScan,
    stopAllScans,
  ]);

  const signalsValue = useMemo<DashboardSignalsValue>(() => ({
    expandedModule,
    oneClickScanTrigger,
    stopScanTrigger,
  }), [expandedModule, oneClickScanTrigger, stopScanTrigger]);

  const summaryValue = useMemo<DashboardSummaryValue>(() => ({
    diskInfo,
    isAnyScanning,
  }), [diskInfo, isAnyScanning]);

  const value = useMemo<DashboardContextValue>(() => ({
    diskInfo,
    modules,
    expandedModule,
    setExpandedModule,
    updateModuleState,
    refreshDiskInfo,
    isAnyScanning,
    triggerHealthRefresh,
    oneClickScanTrigger,
    triggerOneClickScan,
    stopAllScans,
    stopScanTrigger,
  }), [
    diskInfo,
    modules,
    expandedModule,
    setExpandedModule,
    updateModuleState,
    refreshDiskInfo,
    isAnyScanning,
    triggerHealthRefresh,
    oneClickScanTrigger,
    triggerOneClickScan,
    stopAllScans,
    stopScanTrigger,
  ]);

  return (
    <DashboardContext.Provider value={value}>
      <DashboardActionsContext.Provider value={actionsValue}>
        <DashboardSignalsContext.Provider value={signalsValue}>
          <DashboardSummaryContext.Provider value={summaryValue}>
            {/* 只保留五个模块的状态 Provider（含搬家的独立入口）。
                原版这里有 12 层嵌套，已删模块（系统瘦身/驱动/注册表/右键菜单/外壳图标/
                大目录分析/磁盘变化/AI 模型）的层一并去掉 —— 少一层 Provider 就少一次
                Context 传播，也让这段嵌套重新可读。 */}
            <ModuleStateContexts.junk.Provider value={modules.junk}>
              <ModuleStateContexts.bigFiles.Provider value={modules.bigFiles}>
                <ModuleStateContexts.move.Provider value={modules.move}>
                  <ModuleStateContexts.social.Provider value={modules.social}>
                    <ModuleStateContexts.leftovers.Provider value={modules.leftovers}>
                      {children}
                    </ModuleStateContexts.leftovers.Provider>
                  </ModuleStateContexts.social.Provider>
                </ModuleStateContexts.move.Provider>
              </ModuleStateContexts.bigFiles.Provider>
            </ModuleStateContexts.junk.Provider>
          </DashboardSummaryContext.Provider>
        </DashboardSignalsContext.Provider>
      </DashboardActionsContext.Provider>
    </DashboardContext.Provider>
  );
}

// ============================================================================
// Hook
// ============================================================================

export function useDashboard(): DashboardContextValue {
  const context = useContext(DashboardContext);
  if (!context) {
    throw new Error('useDashboard 必须在 DashboardProvider 内部使用');
  }
  return context;
}

export function useDashboardActions(): DashboardActionsValue {
  const context = useContext(DashboardActionsContext);
  if (!context) {
    throw new Error('useDashboardActions 必须在 DashboardProvider 内部使用');
  }
  return context;
}

export function useDashboardSummary(): DashboardSummaryValue {
  const context = useContext(DashboardSummaryContext);
  if (!context) {
    throw new Error('useDashboardSummary 必须在 DashboardProvider 内部使用');
  }
  return context;
}

export function useDashboardSignals(): DashboardSignalsValue {
  const context = useContext(DashboardSignalsContext);
  if (!context) {
    throw new Error('useDashboardSignals 必须在 DashboardProvider 内部使用');
  }
  return context;
}

export function useDashboardModuleState(moduleId: keyof ModulesState): ModuleState {
  const context = useContext(ModuleStateContexts[moduleId]);
  if (!context) {
    throw new Error('useDashboardModuleState 必须在 DashboardProvider 内部使用');
  }
  return context;
}

export function useModuleDashboard(moduleId: keyof ModulesState) {
  const moduleState = useDashboardModuleState(moduleId);
  const actions = useDashboardActions();
  const signals = useDashboardSignals();

  // 模块只订阅自己的扫描状态；全局触发信号仍单独订阅，保持一键扫描/停止扫描行为不变。
  return {
    moduleState,
    expandedModule: signals.expandedModule,
    oneClickScanTrigger: signals.oneClickScanTrigger,
    stopScanTrigger: signals.stopScanTrigger,
    setExpandedModule: actions.setExpandedModule,
    updateModuleState: actions.updateModuleState,
    triggerHealthRefresh: actions.triggerHealthRefresh,
  };
}

export default DashboardContext;
