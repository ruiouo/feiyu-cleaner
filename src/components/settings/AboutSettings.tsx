// ============================================================================
// 关于页面
//
// 本页只讲软件自己：版本、运行方式、系统信息、名字由来。
// 官网入口、更新日志入口、以及任何指向外部渠道的字段都不在这里出现。
// ============================================================================

import { useEffect, useState } from 'react';
import { Cpu, HardDrive, HelpCircle, Info, Monitor as MonitorIcon, RefreshCw, User, Clock, Heart, ChevronDown } from 'lucide-react';
import { getVersion } from '@tauri-apps/api/app';
import { getDistributionChannel, getSystemInfo, type DistributionChannel, type SystemInfo } from '../../api/commands';
import { formatSize } from '../../utils/format';
import { useTranslation } from 'react-i18next';
import i18n from '../../i18n';

export function AboutSettings() {
  const { t } = useTranslation('settings');
  const [appVersion, setAppVersion] = useState('');
  const [systemInfo, setSystemInfo] = useState<SystemInfo | null>(null);
  const [loadingSystemInfo, setLoadingSystemInfo] = useState(true);
  const [distributionChannel, setDistributionChannel] = useState<DistributionChannel>('installer');
  /** 赞助打赏那块是否展开。默认收起 —— 用户来关于页多半只看版本，不该一进来就被收款码挡着。 */
  const [showSupport, setShowSupport] = useState(false);

  // 获取应用版本号和系统信息
  useEffect(() => {
    getVersion().then(setAppVersion).catch(() => setAppVersion(i18n.t('unknown', { ns: 'common' })));

    // 获取系统信息
    getSystemInfo()
      .then(setSystemInfo)
      .catch(err => console.error('获取系统信息失败:', err))
      .finally(() => setLoadingSystemInfo(false));

    // 先问清楚这套程序是怎么装上的，下面那行版本号才写得出「安装版」还是「便携版」。
    getDistributionChannel()
      .then(setDistributionChannel)
      .catch(err => console.error('获取发行渠道失败:', err));
  }, []);

  return (
    <div className="space-y-6">
      <div className="space-y-3">
        <h4 className="fs-xs font-medium text-[var(--text-muted)] uppercase tracking-wider flex items-center gap-2">
          <Info className="w-3.5 h-3.5" />
          {t('about.appInfo')}
        </h4>
        <div className="glass-block bg-[var(--bg-main)] rounded-2xl p-5">
          <div className="flex items-center gap-4">
            {/* 和标题栏、欢迎弹窗统一用项目 logo：之前这里是绿底 + C: 文字，
                rounded-2xl 的圆角（16/64 = 25%）比 logo 自身的 18.75% 更圆。
                logo 自带底色与圆角，容器只控制尺寸。 */}
            <img src="/logo-256.png" alt="" aria-hidden="true" className="h-16 w-16 shrink-0 object-contain" />
            <div>
              <h3 className="fs-md font-semibold text-[var(--text-primary)]">肥鱼清理</h3>
              <p className="fs-sm text-[var(--text-muted)]">{t('about.appDescription')}</p>
              <p className="fs-xs text-[var(--text-faint)] mt-1">
                {t('about.version', { version: appVersion || '...' })} · {distributionChannel === 'portable' ? t('about.portable') : t('about.installer')}
              </p>
            </div>
          </div>
          {/* 自动更新已在本地化改造中移除：它的检查端点指向外部仓库，
              留着会把别的版本装到本应用头上。关于页只保留版本与系统信息。 */}
        </div>
      </div>

      {/* 系统信息 */}
      <div className="space-y-3">
        <h4 className="fs-xs font-medium text-[var(--text-muted)] uppercase tracking-wider flex items-center gap-2">
          <MonitorIcon className="w-3.5 h-3.5" />
          {t('about.systemInfo')}
        </h4>
        <div className="glass-block bg-[var(--bg-main)] rounded-2xl p-5">
          {loadingSystemInfo ? (
            <div className="flex items-center justify-center py-4">
              <RefreshCw className="w-5 h-5 text-[var(--brand-green)] animate-spin" />
              <span className="ml-2 fs-sm text-[var(--text-muted)]">{t('about.loadingSystemInfo')}</span>
            </div>
          ) : systemInfo ? (
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <MonitorIcon className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.operatingSystem')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)] text-right max-w-[20.0rem] truncate" title={systemInfo.os_version}>
                  {systemInfo.os_version}
                </span>
              </div>
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <HardDrive className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.architecture')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)]">{systemInfo.os_arch}</span>
              </div>
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <Cpu className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.processor')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)] text-right max-w-[20.0rem] truncate" title={systemInfo.cpu_info}>
                  {systemInfo.cpu_info}
                </span>
              </div>
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <Cpu className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.cpuCores')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)]">{systemInfo.cpu_cores} {t('about.cpuCores')}</span>
              </div>
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <HardDrive className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.memory')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)]">
                  {t('about.memoryValue', { free: formatSize(systemInfo.available_memory), total: formatSize(systemInfo.total_memory) })}
                </span>
              </div>
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <User className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.computerName')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)]">{systemInfo.computer_name}</span>
              </div>
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <User className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.currentUser')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)]">{systemInfo.user_name}</span>
              </div>
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <Clock className="w-4 h-4 text-[var(--text-muted)]" />
                  <span className="fs-sm text-[var(--text-secondary)]">{t('about.uptime')}</span>
                </div>
                <span className="fs-sm font-medium text-[var(--text-primary)]">
                  {t('about.uptimeValue', { days: Math.floor(systemInfo.uptime_seconds / 86400), hours: Math.floor((systemInfo.uptime_seconds % 86400) / 3600), minutes: Math.floor((systemInfo.uptime_seconds % 3600) / 60) })}
                </span>
              </div>
            </div>
          ) : (
            <p className="fs-sm text-[var(--text-muted)] text-center py-4">{t('about.systemInfoFailed')}</p>
          )}
        </div>
      </div>

      <div className="space-y-3">
        <h4 className="fs-xs font-medium text-[var(--text-muted)] uppercase tracking-wider flex items-center gap-2">
          <HelpCircle className="w-3.5 h-3.5" />
          {t('about.nameSection')}
        </h4>
        <div className="glass-block bg-[var(--bg-main)] rounded-2xl p-5">
          <p className="fs-sm text-[var(--text-secondary)] leading-relaxed">{t('about.nameDescription')}</p>
        </div>
      </div>

      {/* 作者署名：单独一块，而不是只写在页脚印版权行里。
          「这软件是谁做的」是用户看到好用时最先想知道的一句话，藏在页脚小字里等于没写。 */}
      <div className="space-y-3">
        <h4 className="fs-xs font-medium text-[var(--text-muted)] uppercase tracking-wider flex items-center gap-2">
          <User className="w-3.5 h-3.5" />
          {t('about.authorSection')}
        </h4>
        <div className="glass-block bg-[var(--bg-main)] rounded-2xl p-5">
          <div className="flex items-center justify-between">
            <span className="fs-sm text-[var(--text-secondary)]">{t('about.author')}</span>
            <span className="fs-sm font-semibold text-[var(--text-primary)]">ruiouo</span>
          </div>
          <p className="fs-xs text-[var(--text-faint)] mt-2 leading-relaxed">{t('about.authorNote')}</p>
        </div>
      </div>

      {/* 赞助打赏。
          【为什么用折叠，而不是直接摊开二维码】
          这是个工具软件，用户打开关于页多半只是想看看版本号；一进来就撞上一张收款码，
          像是被拦着要钱。默认收起，愿意的人自己点开，两边都不别扭。
          【为什么图放在 public/donate 而不是打包进代码】
          图片是二进制，内联进 js 会把安装包撑大，而且以后换收款码还得重新编译。 */}
      <div className="space-y-3">
        <h4 className="fs-xs font-medium text-[var(--text-muted)] uppercase tracking-wider flex items-center gap-2">
          <Heart className="w-3.5 h-3.5" />
          {t('about.supportSection')}
        </h4>
        <div className="glass-block bg-[var(--bg-main)] rounded-2xl p-5">
          <button
            type="button"
            onClick={() => setShowSupport((current) => !current)}
            className="flex w-full items-center justify-between gap-3 text-left"
          >
            <span>
              <span className="fs-sm text-[var(--text-primary)]">{t('about.supportTitle')}</span>
              <span className="fs-xs text-[var(--text-faint)] mt-0.5 block">{t('about.supportHint')}</span>
            </span>
            <ChevronDown
              className={`w-4 h-4 shrink-0 text-[var(--text-muted)] transition-transform ${showSupport ? 'rotate-180' : ''}`}
            />
          </button>
          {showSupport && (
            <div className="mt-4 space-y-3">
              <p className="fs-sm text-[var(--text-secondary)] leading-relaxed">{t('about.supportDesc')}</p>
              {/* 收款码：路径固定为 public 下的 donate/wechat.png。
                  用户把自己的微信收款码存成这个文件名即可，不需要改代码。
                  图没放好时浏览器只显示一个破损图，不会把页面搞坏。 */}
              <div className="flex justify-center">
                <img
                  src="/donate/wechat.png"
                  alt={t('about.supportImageAlt')}
                  className="h-52 w-52 rounded-xl border border-[var(--border-muted)] object-contain"
                />
              </div>
              <p className="fs-xs text-[var(--text-faint)] text-center leading-relaxed">
                {t('about.supportFootnote')}
              </p>
            </div>
          )}
        </div>
      </div>

      {/* 更新日志与"更多工具"入口已按需求移除，只保留版权行。 */}

      <div className="text-center pt-4">
        <p className="fs-xs text-[var(--text-faint)]">
          Copyright &copy; {new Date().getFullYear()} ruiouo. All rights reserved.
        </p>
      </div>
    </div>
  );
}
