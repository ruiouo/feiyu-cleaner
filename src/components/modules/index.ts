// ============================================================================
// 清理模块组件导出
// 肥鱼优化只保留 5 个清理相关模块（含搬家的独立入口），其余模块组件不再导出，
// 避免被 modules.ts 误引用后又悄悄回到界面上。
// ============================================================================

export { JunkCleanModule } from './JunkCleanModule';
export { BigFilesModule } from './BigFilesModule';
export { MoveModule } from './MoveModule';
export { SocialCleanModule } from './SocialCleanModule';
export { LeftoversModule } from './LeftoversModule';
