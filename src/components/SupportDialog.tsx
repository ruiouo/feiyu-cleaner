// ============================================================================
// 赞助打赏弹窗
//
// 【为什么放在标题栏、挨着设置】
// 上一版把收款码放在「设置 → 关于」里，用户要先点设置、再点关于、再展开，
// 三层才能看到。位置太深等于没有。这里和设置并排，一眼能看到，但默认不弹出来 ——
// 只占一个图标的位置，不打断任何操作。
//
// 【为什么两张码】
// 微信和支付宝各有各的码，分开列，用户用哪个扫哪个。
// 图片放在 public/donate 下，不进代码 —— 二进制内联会把安装包撑大，换码还得重编译。
// ============================================================================

import { useEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';
import { Star, X } from 'lucide-react';
import { openUrl } from '@tauri-apps/plugin-opener';

/** 项目仓库地址。和「关于」页用的是同一个，改地址只需要改这两处。 */
const GITHUB_REPO_URL = 'https://github.com/ruiouo/feiyu-cleaner';

type PayTab = 'wechat' | 'alipay';

export function SupportDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation('common');
  const [tab, setTab] = useState<PayTab>('wechat');

  // 浮层打开时锁住底层滚动，并支持 Esc 关闭 —— 和项目里其它浮层同一套行为。
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
    };
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    window.addEventListener('keydown', onKeyDown);
    return () => {
      document.body.style.overflow = previousOverflow;
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [onClose]);

  const tabs: { id: PayTab; label: string; src: string }[] = [
    { id: 'wechat', label: t('support.wechat'), src: '/donate/wechat.png' },
    { id: 'alipay', label: t('support.alipay'), src: '/donate/alipay.jpg' },
  ];
  const active = tabs.find((item) => item.id === tab) ?? tabs[0];

  return createPortal(
    // 挂在 body 上、fixed 定位：卡片上的 backdrop-filter 会创建层叠上下文，
    // 只在卡片内部用 z-index 会被后面的卡片盖住。
    <div
      className="fixed inset-0 z-[80] flex items-center justify-center bg-black/40 p-4"
      onClick={onClose}
    >
      <div
        /* 【为什么背景不用 --bg-card】
          玻璃主题下 --bg-card 是半透明的（rgba(255,255,255,0.45)），拿它当浮层底色
           会把后面的页面文字透上来，二维码旁边糊着一层别人的字，很难看。
           浮层必须自己是不透明的。
           【为什么暗色模式不用纯深蓝】
           之前用的 #17324E 太沉，整块像块铁板，二维码贴在中间又白得刺眼，
           一明一暗反差过大显得突兀。现在底色提亮一档，二维码不再用纯白底，
           两边往中间靠，看着才是一体的。 */
        className="w-full max-w-md rounded-2xl border border-[var(--border-default)] bg-white shadow-2xl support-shell"
        // 点内容区不该把浮层关掉
        onClick={(event) => event.stopPropagation()}
      >
        {/* 标题一行；下面是邀请句，占原来「基于 DSH 打造…」那段的位置。
            那段软件介绍已按作者要求删掉 —— 进这个窗口的人已经知道自己在用什么，
            再念一遍简介只是挡路。 */}
        <div className="px-5 pt-5">
          <div className="flex items-start justify-between gap-3">
            <h3 className="fs-md font-semibold tracking-wide support-title">{t('support.title')}</h3>
            <button
              type="button"
              onClick={onClose}
              className="shrink-0 rounded-lg p-1 text-[var(--text-muted)] transition-colors hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] support-icon"
              aria-label={t('close')}
            >
              <X className="h-4 w-4" />
            </button>
          </div>
          <p className="mt-2 fs-sm leading-relaxed text-[var(--text-muted)] support-lead">{t('support.desc')}</p>
        </div>

        {/* 微信 / 支付宝切换 */}
        <div className="mt-4 flex gap-2 px-5">
          {tabs.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setTab(item.id)}
              className={`rounded-lg px-3 py-1.5 fs-xs font-medium transition-colors ${tab === item.id
                ? 'bg-[var(--brand-green-10)] text-[var(--brand-green)] support-tab-on'
                : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] support-tab-off'
                }`}
            >
              {item.label}
            </button>
          ))}
        </div>

        <div className="px-5 pb-5 pt-4">
          <div className="flex justify-center">
            {/* 二维码外框：
                【为什么套一层不是纯白的底】
                二维码本身必须是深色码点 + 浅底，扫得动；但纯白方块贴在暗底弹窗里
                反差过大，像贴了张纸。这里用一层带暖调的近白底 + 圆角 + 细边 + 内阴影，
                让它看起来是嵌在弹窗里的一块，而不是浮在上面。
                底色刻意不取 #FFFFFF（用 #F3F5F8），暗底下面反光感弱一些。 */}
            <div
              className="support-qr-mat rounded-2xl border border-black/5 bg-[#F3F5F8] p-3"
              style={{ boxShadow: 'inset 0 1px 3px rgba(0,0,0,0.06)' }}
            >
              <img
                src={active.src}
                alt={t('support.imageAlt', { name: active.label })}
                className="h-56 w-56 rounded-lg object-contain"
              />
            </div>
          </div>
          {/* 二维码下面只留免责说明。原来那句邀请已经移到标题下面了，
              同一句话在这儿再说一遍是重复。 */}
          <p className="mt-4 fs-xs leading-relaxed text-[var(--text-faint)] support-note">{t('support.desc2')}</p>

          {/* 不花钱的支持：去仓库点个 star。
              【为什么放在打赏窗口里】进到这里的人已经愿意帮忙了，顺手告诉他还有一个
              零成本的帮忙方式；不想点的人划过去就行，没有打断任何操作。
              用按钮而不是纯文字链接：这是一个明确的动作，点完会直接跳浏览器。 */}
          <div className="mt-4 flex flex-col items-center gap-2 border-t border-[var(--border-default)] pt-4">
            <p className="fs-xs leading-relaxed text-[var(--text-muted)] text-center">
              {t('support.starHint')}
            </p>
            <button
              type="button"
              onClick={() => void openUrl(GITHUB_REPO_URL)}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[var(--bg-hover)] px-3 py-1.5 fs-xs font-medium text-[var(--text-secondary)] transition-colors hover:text-[var(--brand-green)]"
            >
              <Star className="h-3.5 w-3.5" />
              {t('support.starAction')}
            </button>
          </div>
        </div>
      </div>
    </div>,
    document.body,
  );
}