// ============================================================================
// 深海动态背景（纯装饰）
//
// 为什么是独立组件而不是写进 App.tsx 的 JSX：
// 它是唯一需要挂 12 个颗粒子节点的地方，抽出来 App.tsx 的布局代码就不会被装饰细节淹没；
// 同时把"这里全部是装饰、不能挡交互"这条约束收在一个文件里，改的时候一眼能看到。
//
// 性能约束：整个组件一次渲染后不再变化（没有 props、没有 state），
// 所有动画都是 CSS 关键帧，React 不参与逐帧计算。
// 层级：z-0 铺在最底下，内容区自己带 z-1 以上；pointer-events 全关，不吃点击。
// ============================================================================

/** 颗粒数量。12 个足够铺出厂区感，再多在低端机上白费合成开销。 */
const MOTE_COUNT = 12;

export function OceanBackdrop() {
  return (
    <div className="ocean-backdrop" aria-hidden="true">
      {/* 两条大光斑 + 一条细光带，构成"深海透光"的底子 */}
      <div className="ocean-backdrop__glow ocean-backdrop__glow--one" />
      <div className="ocean-backdrop__glow ocean-backdrop__glow--two" />
      <div className="ocean-backdrop__glow ocean-backdrop__glow--three" />

      {/* 悬浮颗粒：位置与动画参数全部写在 ocean.css 的 nth-child 里，
          这里只负责按数量铺出节点，不在 JS 里算随机值 —— 随机值每次挂载都变，
          会导致热更新时颗粒"跳一下"，也会让 SSR 对不上。 */}
      <div className="ocean-backdrop__motes">
        {Array.from({ length: MOTE_COUNT }, (_, index) => (
          <span key={index} className="ocean-backdrop__mote" />
        ))}
      </div>
    </div>
  );
}
