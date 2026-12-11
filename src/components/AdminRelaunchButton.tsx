// ============================================================================
// 管理员权限入口（标题栏）
//
// 【为什么要从功能里搬出来】
// 原先每个模块内部各挂一条提示条（磁盘分析、垃圾清理深度发现…），提示条一会儿出现一会儿
// 消失，位置还随模块滚动跑，用户根本记不住「哪里能提权」。而且它只说「需要权限」，
// 没说清不提权到底损失什么 —— 大部分人看完全程不知道不点也没事，或者不知道点了会变好。
//
// 现在统一收在标题栏常驻：没提权才出现，点一下走系统 UAC 重开，提权后自己消失。
//
// 【为什么只剩一行实心按钮】（用户反馈「字有点看不清」后改的）
// 原先是两行：第一行 12.5px 橙字「以管理员身份重开」，第二行 10px + 70% 透明的
// 「不提权有些东西删不掉」。那个 10px 半透明字在深蓝玻璃标题栏上实测发虚，
// 放大看边缘都糊了 —— 一行 10px 的字本来就已经是这套 UI 的下限，还压了透明度，
// 等于把「不说清代价用户就不会点」这个初衷反过来做成了「看不清所以干脆不点」。
// 现在把代价说明挪到 title 提示（鼠标悬停能看到完整一句），
// 按钮本体改成实心橙底 + 白字：标题栏是深色玻璃，实心块是唯一能扛住背景的形态，
// 半透明描边款在滚动内容透上来时会一阵一阵地变色。
//
// 【为什么不弹窗】
// 权限是状态，不是错误。开机就弹一个「请用管理员运行」的框会把人吓走，
// 而且用户可能只是进来清个缓存，根本用不上管理员。常驻小按钮 + 明确的代价说明，
// 让用户自己判断更合适。
// ============================================================================

import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ShieldAlert } from 'lucide-react';
import { checkAdminPrivilege, relaunchAsAdmin } from '../api/commands';

/**
 * 权限查询只做一次：标题栏只有一个入口，但组件重挂载（布局切换）时不该重发 IPC。
 * 提权重启后是新进程，缓存自然失效。
 *
 * 导出给别处复用：「扫描太慢、建议提权」那条提示也要判断当前是不是管理员，
 * 直接用它就不会多打一次 IPC、也不会和标题栏按钮的判断结果打架。
 */
let adminProbe: Promise<boolean> | null = null;

export function probeAdminOnce(): Promise<boolean> {
  adminProbe ??= checkAdminPrivilege().catch(() => false);
  return adminProbe;
}

export function AdminRelaunchButton() {
  const { t } = useTranslation('common');
  const [isAdmin, setIsAdmin] = useState<boolean | null>(null);
  /** 已发出提权请求、正在等 UAC。成功时窗口会被关掉，所以不解除忙碌态 */
  const [relaunching, setRelaunching] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void probeAdminOnce().then((result) => {
      if (!cancelled) setIsAdmin(result);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const handleRelaunch = useCallback(async () => {
    if (relaunching) return;
    setRelaunching(true);
    try {
      const started = await relaunchAsAdmin();
      // false = 用户在 UAC 里点了「否」（或本来就是管理员）。取消是正常选择，恢复按钮即可
      if (!started) setRelaunching(false);
    } catch (error) {
      setRelaunching(false);
      console.error('请求管理员权限失败:', error);
    }
  }, [relaunching]);

  // 查询中（null）和已有权限（true）都不渲染：有权限就不要在旁边挂个「已提权」的牌子占地方
  if (isAdmin !== false) return null;

  return (
    <button
      type="button"
      // 标记成窗口控件，否则点在它身上会被标题栏拖拽逻辑吞掉（拖窗口里点按钮不触发 click）
      data-window-control
      data-titlebar-control
      onClick={handleRelaunch}
      disabled={relaunching}
      title={t('adminRelaunchTip')}
      className="ml-2 flex h-7 shrink-0 items-center gap-1.5 rounded-lg bg-[var(--color-warning)] px-2.5 text-left transition-colors hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-60"
    >
      <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-white" />
      <span className="fs-xs font-medium leading-none text-white">
        {relaunching ? t('adminRequesting') : t('adminRelaunchShort')}
      </span>
      {/* 按钮右边挂一句「有什么好处」，不用悬停就能看见。
          【为什么值得占这个位置】用户看到「以管理员身份重开」时并不知道换身份能得到
          什么 —— 有人以为只是能删更多东西，有人怕麻烦干脆不点。把两个好处（扫得快、
          能删得更多）摆出来，点不点他自己判断。
          宽度用 max-w 限住并允许省略，标题栏窄的时候不会把右边的按钮挤走。 */}
      <span
        className="fs-2xs hidden max-w-[9rem] truncate leading-none text-white/80 sm:inline"
        title={t('adminRelaunchTip')}
      >
        {t('adminRelaunchShortWhy')}
      </span>
    </button>
  );
}
