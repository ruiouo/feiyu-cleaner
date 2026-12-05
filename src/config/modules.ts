import type { ComponentType } from 'react';
import {
  BigFilesModule,
  JunkCleanModule,
  LeftoversModule,
  MoveModule,
  SocialCleanModule,
} from '../components/modules';
import { APP_MODULE_META, type AppModuleId, type LayoutMode } from './moduleMeta';

export interface AppModuleConfig {
  id: AppModuleId;
  label: string;
  component: ComponentType<{ layoutMode?: LayoutMode; isPageActive?: boolean }>;
}

// 只登记保留的 5 个模块组件。剔除的 9 个模块已从 moduleMeta 的类型里去掉，
// 这里若继续保留映射会直接编译失败，因此必须与 APP_MODULE_META 保持一一对应。
const moduleComponents: Record<AppModuleId, ComponentType<{ layoutMode?: LayoutMode; isPageActive?: boolean }>> = {
  'junk-clean': JunkCleanModule,
  'big-files': BigFilesModule,
  // 搬家：和深度清理扫同一批东西，但只挪不删，所以是平级的独立一栏
  move: MoveModule,
  'social-clean': SocialCleanModule,
  leftovers: LeftoversModule,
};

export const APP_MODULES: AppModuleConfig[] = APP_MODULE_META.map(moduleMeta => ({
  id: moduleMeta.id,
  label: moduleMeta.label,
  component: moduleComponents[moduleMeta.id],
}));

export type { AppModuleId, LayoutMode };
