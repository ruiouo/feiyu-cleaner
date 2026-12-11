// ============================================================================
// 「这次扫得慢，提权能快很多」提示条
//
// 【为什么要这条提示】
// 实测同一份扫描代码连跑三次：105 秒 / 13 秒 / 34 秒，差别全在 Windows 文件系统
// 缓存有没有命中。普通权限只能逐个文件夹 read_dir 去问系统「这里面有什么」，
// 冷缓存下这一步要占掉 99.98% 的时间。管理员模式下走的是 MFT —— 直接读 NTFS
// 主文件表，一次拿到全盘清单，冷启动也是秒级。
//
// 这个能力代码里早就有（scanBackend === 'mft' 就是它），缺的只是「告诉用户」。
// 用户看到扫了一分钟，不知道换个身份重开就能快，自然不会去点标题栏那个按钮。
//
// 【为什么不做成弹窗】
// 提权是一次重启，会打断用户当前的操作。做成结果页顶部一条不挡路的提示条：
// 想快的人点一下，不在乎的人当没看见继续干活，谁都不被打断。
//
// 【为什么同一次会话只提示一次】
// 每次扫描都弹一遍「你该提权」等于骚扰。记住「已经提示过」，这次会话里不再提；
// 用户真想提权，标题栏那个常驻按钮一直在。
// ============================================================================

import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ShieldAlert, X } from 'lucide-react';
import { relaunchAsAdmin } from '../api/commands';
import { probeAdminOnce } from './AdminRelaunchButton';

/**
 * 慢到什么程度才值得提示。
 *
 * 60 秒是实测出来的分界：缓存命中时整盘扫描十几秒就完，不会触发；冷缓存才会到
 * 一两分钟。低于这个数还去劝人重启，属于没事找事。
 */
const SLOW_SCAN_THRESHOLD_MS = 60_000;

/**
 * 同一次会话里是否已经提示过。
 *
 * 放模块级而不是 localStorage：用户说的「别重复打扰」是指这一次使用过程中，
 * 重开程序后再提示一次是合理的（他那会儿可能已经习惯性用管理员开了）。
 * 模块级变量随页面刷新/重开就重置，正好是这个粒度。
 */
let remindedThisSession = false;

interface AdminSpeedHintProps {
    /** 这次用的是哪种扫描方式；`mft` 说明已经提权，不该再劝 */
    scanBackend: string;
    /** 本次扫描耗时（毫秒） */
    elapsedMs: number;
    /** 扫描是否已经结束 —— 结束后才展示，避免扫描中就弹出来打断 */
    visible: boolean;
    /** 关闭后回调，由父组件把这条提示的可见性关掉 */
    onDismiss?: () => void;
}

export function AdminSpeedHint({ scanBackend, elapsedMs, visible, onDismiss }: AdminSpeedHintProps) {
    const { t } = useTranslation('common');
    const [isAdmin, setIsAdmin] = useState<boolean | null>(null);
    const [dismissed, setDismissed] = useState(remindedThisSession);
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
            // false = 用户在 UAC 里点了「否」，恢复按钮让用户可以再试
            if (!started) setRelaunching(false);
        } catch (error) {
            setRelaunching(false);
            console.error('请求管理员权限失败:', error);
        }
    }, [relaunching]);

    const handleDismiss = useCallback(() => {
        remindedThisSession = true;
        setDismissed(true);
        onDismiss?.();
    }, [onDismiss]);

    // 判定这条提示此刻是否真的会显示。抽成一个值，渲染和「标记已提示」共用同一份条件，
    // 避免两处判断走样。
    const willShow =
        isAdmin === false &&
        scanBackend === 'walkdir' &&
        visible &&
        elapsedMs >= SLOW_SCAN_THRESHOLD_MS &&
        !dismissed;

    // 【为什么要在这里标记「本次会话已提示」】
    // 只在用户点关闭/按钮时标记是不够的：用户可能看一眼没点、直接切到搬家页，
    // 那边组件重新挂载时本地 dismissed 又是初始值，会再弹一次 —— 就成了重复打扰。
    // 只要它真的显示出来了（无论用户点没点），就记下「提示过」，本次会话不再提。
    useEffect(() => {
        if (willShow) remindedThisSession = true;
    }, [willShow]);

    if (!willShow) return null;

    const seconds = Math.round(elapsedMs / 1000);

    return (
        <div className="flex items-start gap-3 rounded-xl border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/10 px-4 py-3">
            <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-[var(--color-warning)]" />
            <div className="min-w-0 flex-1">
                <p className="fs-sm font-medium text-[var(--fg-primary)]">
                    {t('adminSpeedHintTitle', { seconds })}
                </p>
                <p className="mt-0.5 fs-xs text-[var(--fg-muted)]">
                    {t('adminSpeedHintDesc')}
                </p>
            </div>
            <div className="flex shrink-0 items-center gap-2">
                <button
                    type="button"
                    onClick={handleRelaunch}
                    disabled={relaunching}
                    className="rounded-lg bg-[var(--color-warning)] px-2.5 py-1 fs-xs font-medium text-white transition-colors hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-60"
                >
                    {relaunching ? t('adminRequesting') : t('adminRelaunchShort')}
                </button>
                <button
                    type="button"
                    onClick={handleDismiss}
                    title={t('close')}
                    className="rounded-lg p-1 text-[var(--fg-muted)] transition-colors hover:bg-[var(--bg-hover)] hover:text-[var(--fg-primary)]"
                >
                    <X className="h-3.5 w-3.5" />
                </button>
            </div>
        </div>
    );
}

export default AdminSpeedHint;
