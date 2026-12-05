// ============================================================================
// 设置页面共享类型
// ============================================================================

import type { LucideIcon } from 'lucide-react';

// 「扫描范围 / 从哪儿下的 / 说两句」三档已从设置界面移除，联合类型同步收敛；
// 对应用户要求的裁剪（界面只保留 general / guide / disk-info / about）。
export type SettingsTab = 'general' | 'guide' | 'disk-info' | 'about';

export interface SettingsTabDefinition {
  id: SettingsTab;
  label: string;
  icon: LucideIcon;
}
