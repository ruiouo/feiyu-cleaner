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
import { X } from 'lucide-react';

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
        className="w-full max-w-md rounded-2xl bg-[var(--bg-card)] shadow-2xl"
        // 点内容区不该把浮层关掉
        onClick={(event) => event.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-3 px-5 pt-5">
          <div>
            <h3 className="fs-md font-semibold text-[var(--text-primary)]">{t('support.title')}</h3>
            <p className="fs-xs text-[var(--text-muted)] mt-1">{t('support.subtitle')}</p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="shrink-0 rounded-lg p-1 text-[var(--text-muted)] transition-colors hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
            aria-label={t('close')}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* 微信 / 支付宝切换 */}
        <div className="mt-4 flex gap-2 px-5">
          {tabs.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setTab(item.id)}
              className={`rounded-lg px-3 py-1.5 fs-xs font-medium transition-colors ${tab === item.id
                ? 'bg-[var(--brand-green-10)] text-[var(--brand-green)]'
                : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
                }`}
            >
              {item.label}
            </button>
          ))}
        </div>

        <div className="px-5 pb-5 pt-4">
          <div className="flex justify-center rounded-xl bg-white p-2">
            {/* 图没放好时只会显示一个破损图，不会把整页搞坏 */}
            <img
              src={active.src}
              alt={t('support.imageAlt', { name: active.label })}
              className="h-64 w-auto rounded object-contain"
            />
          </div>
          <p className="mt-4 fs-xs leading-relaxed text-[var(--text-muted)]">{t('support.desc')}</p>
          <p className="mt-2 fs-xs text-center text-[var(--text-faint)]">{t('support.footnote')}</p>
        </div>
      </div>
    </div>,
    document.body,
  );
}