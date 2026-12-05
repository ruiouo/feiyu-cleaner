// 使用说明页面
//
// 【肥鱼优化 改造说明】说明列表原来覆盖 12 个模块，模块裁到 4 个之后
// 必须同步裁掉，否则用户会在这里看到界面上已经不存在的功能。

import { BookOpen, FileBox, HardDrive, MessageCircle, Package, Shield, ShieldCheck, Zap } from 'lucide-react';
import { useTranslation } from 'react-i18next';

const GUIDE_ITEMS = [
  { key: 'scan', icon: Zap },
  { key: 'bigFiles', icon: FileBox },
  { key: 'diskInfo', icon: HardDrive },
  { key: 'social', icon: MessageCircle },
  { key: 'leftovers', icon: Package },
] as const;

export function GuideSettings() {
  const { t } = useTranslation('settings');

  return (
    <div className="space-y-6">
      <section className="space-y-3">
        <h4 className="flex items-center gap-2 fs-xs font-medium uppercase tracking-wider text-[var(--text-muted)]">
          <BookOpen className="h-3.5 w-3.5" />
          {t('guide.title')}
        </h4>
        <div className="glass-block space-y-4 rounded-2xl bg-[var(--bg-main)] p-5">
          {GUIDE_ITEMS.map(({ key, icon: Icon }) => (
            <div key={key}>
              <p className="mb-2 flex items-center gap-2 fs-sm font-medium text-[var(--text-primary)]">
                <Icon className="h-4 w-4 text-[var(--brand-green)]" />
                {t(`guide.items.${key}.title`)}
              </p>
              <p className="pl-6 fs-xs leading-relaxed text-[var(--text-muted)]">
                {t(`guide.items.${key}.desc`)}
              </p>
            </div>
          ))}
        </div>
      </section>

      <section className="space-y-3">
        <h4 className="flex items-center gap-2 fs-xs font-medium uppercase tracking-wider text-[var(--text-muted)]">
          <ShieldCheck className="h-3.5 w-3.5" />
          {t('guide.permissionsTitle')}
        </h4>
        <div className="glass-block space-y-3 rounded-2xl bg-[var(--bg-main)] p-5">
          <p className="fs-sm font-medium text-[var(--text-primary)]">{t('guide.permissionsHeading')}</p>
          <p className="fs-xs leading-relaxed text-[var(--text-muted)]">{t('guide.permissionsDesc')}</p>
          <p className="fs-sm font-medium text-[var(--text-primary)]">{t('guide.securityTitle')}</p>
          <p className="fs-xs leading-relaxed text-[var(--text-muted)]">{t('guide.securityDesc')}</p>
        </div>
      </section>

      <section className="space-y-3">
        <h4 className="flex items-center gap-2 fs-xs font-medium uppercase tracking-wider text-[var(--text-muted)]">
          <Shield className="h-3.5 w-3.5" />
          {t('guide.notesTitle')}
        </h4>
        <div className="glass-block space-y-1 rounded-2xl bg-[var(--bg-main)] p-5 fs-xs leading-relaxed text-[var(--text-muted)]">
          {(t('guide.notes', { returnObjects: true }) as string[]).map((note) => (
            <p key={note}>• {note}</p>
          ))}
        </div>
      </section>

      <section className="space-y-3">
        <h4 className="flex items-center gap-2 fs-xs font-medium uppercase tracking-wider text-[var(--text-muted)]">
          <ShieldCheck className="h-3.5 w-3.5" />
          {t('guide.disclaimerTitle')}
        </h4>
        <p className="glass-block rounded-2xl bg-[var(--bg-main)] p-5 fs-xs leading-relaxed text-[var(--text-muted)]">
          {t('guide.disclaimer')}
        </p>
      </section>
    </div>
  );
}
