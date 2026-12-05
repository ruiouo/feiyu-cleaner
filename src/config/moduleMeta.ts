// ============================================================================
// 功能模块元信息
// 这里只放纯配置，避免设置状态依赖具体模块组件造成循环引用。
//
// 【肥鱼优化 改造说明】
// 原版 13 个模块，现只保留 5 个「面向电脑小白、清磁盘」的功能：
//   junk-clean（垃圾清理）· big-files（深度清理）· move（搬家）
//   social-clean（社交软件清理）· leftovers（残留&缓存）
// 已剔除：AI 工具清理 / 系统瘦身 / 旧驱动清理 / 注册表冗余 / 右键菜单清理 /
//         外壳图标管理 / 大目录分析 / 磁盘变化分析 / AI 模型空间。
// 剔除理由：要么面向懂技术的用户（注册表、驱动包、外壳图标），
// 要么是"只读分析"不解决小白最迫切的「C 盘满了」。
//
// 【为什么「搬家」要单独成一个模块，而不是继续当深度清理的子标签】
// 子标签只适合「同一件事的不同做法」（比如清大文件 / 搬家）。但用户的心智是
// 「深度清理 = 删东西，搬家 = 挪东西」，是两件互不相关的事，摆在一起导致：
// 想搬家得先进"清理"，以为搬家也会删东西，不敢点。拆成两个标签条上的平级入口后，
// 两边各自扫描、各自勾选，用户看一眼名字就知道自己去哪一页。
// ============================================================================

import { FileBox, FolderOutput, MessageCircle, Package, Trash2 } from 'lucide-react';
import type { ComponentType } from 'react';

// 'sidebar' 是历史取值，只为兼容老用户 localStorage 里存下的值而保留：
// 它的行为现在与 'pages' 完全一致（一次一页 + 上方标签条），设置界面里已不再出现这一档。
export type LayoutMode = 'cards' | 'pages' | 'sidebar';

/** 布局模式默认值：首次启动用卡片流（所有模块铺在同一屏向下滚，信息量最大），
 *  窗口尺寸策略与设置默认值必须共用这一个来源。 */
export const DEFAULT_LAYOUT_MODE: LayoutMode = 'cards';

export type AppModuleId =
  | 'junk-clean'
  | 'big-files'
  | 'move'
  | 'social-clean'
  | 'leftovers';

export interface AppModuleMeta {
  /** 模块在页面和导航里的稳定 ID，必须和 data-module-id 保持一致。 */
  id: AppModuleId;
  label: string;
  icon: ComponentType<{ className?: string }>;
}

export const APP_MODULE_META: AppModuleMeta[] = [
  { id: 'junk-clean', label: 'junkClean', icon: Trash2 },
  { id: 'big-files', label: 'bigFiles', icon: FileBox },
  // 搬家放在深度清理后面：两者扫的是同一批东西，用户刚看完"哪些能删"，
  // 顺手就能看到"哪些可以挪走腾空间"，不用在标签条上隔开老远。
  { id: 'move', label: 'move', icon: FolderOutput },
  { id: 'social-clean', label: 'socialClean', icon: MessageCircle },
  { id: 'leftovers', label: 'leftovers', icon: Package },
];

export const DEFAULT_ACTIVE_MODULE_ID: AppModuleId = 'junk-clean';
