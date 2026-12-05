// ============================================================================
// 驾驶舱主面板（肥鱼改造）
//
// 【为什么不是原来的顶栏】
// 早先的顶栏是「一条 40px 高的细条，塞一个评分环 + 一条磁盘进度」，
// 左侧再配一列竖向菜单。用户明确说过「你别只换颜色，布局和功能位置都要换」。
// 所以这里把它拆成两段：
//   第一段（本文件）—— 一整块宽幅主面板：吉祥物 + 问候 + 每个盘各一张小卡 + 动作。
//   第二段（TopTabs.tsx）—— 横向标签条，每一格能显示这一项扫到了多少。
// 竖向菜单整块不再出现，功能入口从「左边一列」变成「下面一条」。
//
// 【为什么每个盘都摆出来，而不是一个下拉框】
// 原先只有一个盘符下拉 + 一条进度。用户机器上 C/D/E 三块盘，
// 下拉意味着另外两块盘的状态被藏起来了 —— 而「哪个盘快满了」恰恰是清理工具最该先回答的事。
// 三块盘并排摆，一眼扫完，不用点。
// ============================================================================

import { useCallback, useMemo, useState } from 'react';
import { RefreshCw, RotateCcw, Square, Zap } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDashboardActions, useDashboardSummary } from '../contexts/DashboardContext';
import { formatSize } from '../utils/format';
import { useToast } from './Toast';
import { defaultDriveLetter, useLocalDrives } from './ui/DriveSelect';

interface CockpitHeaderProps {
  onOneClickScan: () => void;
  hideOneClickScan?: boolean;
  /** 打开回收区。放在这里而不是标签条里：卡片布局下没有标签条，入口不能跟着消失。 */
  onOpenTrash?: () => void;
}

export function CockpitHeader({
  onOneClickScan,
  hideOneClickScan = false,
  onOpenTrash,
}: CockpitHeaderProps) {
  const { diskInfo, isAnyScanning } = useDashboardSummary();
  const { stopAllScans } = useDashboardActions();
  const { t } = useTranslation('common');
  // 回收区那两个词在 nav 命名空间下（原本挂在左侧菜单底部），这里单独取一次
  const { t: tNav } = useTranslation('nav');
  const { showToast } = useToast();

  const { drives, loading: drivesLoading, refresh: refreshDrives } = useLocalDrives();
  const [selectedDrive, setSelectedDrive] = useState('');

  // 选中的盘只影响「主卡」的数字；其余盘仍按各自容量并排显示。
  const activeDrive = useMemo(() => {
    const letter = selectedDrive || (drives.length > 0 ? defaultDriveLetter(drives) : 'C:');
    return drives.find((d) => d.drive_letter === letter) ?? null;
  }, [drives, selectedDrive]);

  const disk = activeDrive
    ? {
        drive_letter: activeDrive.drive_letter,
        free_space: activeDrive.free_space,
        total_space: activeDrive.total_space,
        usage_percent: activeDrive.usage_percent,
      }
    : diskInfo;

  const handleRefreshDrives = useCallback(async () => {
    const ok = await refreshDrives();
    showToast({
      type: ok ? 'success' : 'error',
      title: t(ok ? 'refreshDiskInfoDone' : 'refreshDiskInfoFailed'),
    });
  }, [refreshDrives, showToast, t]);

  // 三连击彩蛋已经跟着欢迎弹窗一起移除：弹窗没了，点了也不会发生任何事，
  // 留着一个「按了没反应」的按钮比没有按钮更糟。吉祥物改回纯展示。
  const greeting = useMemo(() => {
    const hour = new Date().getHours();
    if (hour < 11) return t('cockpitGreetingMorning');
    if (hour < 18) return t('cockpitGreetingAfternoon');
    return t('cockpitGreetingEvening');
  }, [t]);

  // 主卡那句提示：优先说「还剩多少」，读不到就说正在读。
  const headline = disk
    ? t('cockpitFreeHeadline', {
        drive: disk.drive_letter.replace(':', ''),
        free: formatSize(disk.free_space),
        total: formatSize(disk.total_space),
      })
    : t('cockpitReadingDisk');

  return (
    <section className="cockpit" aria-label={t('machineStatus')}>
      {/* ---- 左：吉祥物 + 问候 ---- */}
      <div className="cockpit__intro">
        {/* 吉祥物是纯装饰，不挂任何点击事件（原来的三连击彩蛋随欢迎弹窗一起删掉了）。
            用 div 而不是 button：没有交互的图片不该出现在键盘 Tab 序列里。 */}
        <div className="cockpit__mascot-wrap">
          <img className="cockpit__mascot" src="/mascot/hello.png" alt="" aria-hidden="true" />
        </div>

        <div className="cockpit__intro-text">
          <p className="cockpit__greeting">{greeting}</p>

          <p className="cockpit__headline">{headline}</p>
        </div>
      </div>

      {/* ---- 中：每个盘一张小卡 ---- */}
      <div className="cockpit__drives">
        {drivesLoading && drives.length === 0 && <div className="cockpit__drive is-loading">{t('cockpitReadingDisk')}</div>}

        {drives.map((drive) => {
          const pct = Math.min(100, Math.max(0, drive.usage_percent));
          const danger = pct > 90;
          const warn = pct > 75;
          const isActive = disk && drive.drive_letter === disk.drive_letter;
          return (
            <button
              key={drive.drive_letter}
              type="button"
              className={`cockpit__drive${isActive ? ' is-active' : ''}${danger ? ' is-danger' : warn ? ' is-warn' : ''}`}
              onClick={() => setSelectedDrive(drive.drive_letter)}
              title={
                drive.volume_name
                  ? `${drive.volume_name} · ${t('freeOfTotal', { free: formatSize(drive.free_space), total: formatSize(drive.total_space) })}`
                  : t('freeOfTotal', { free: formatSize(drive.free_space), total: formatSize(drive.total_space) })
              }
            >
              {/* 一行里塞不下「图标 + 盘符 + 卷标 + 百分比」：
                  三块盘并排后每块只有 140px 左右，卷标会被压成「A..」「新.」这种残片，
                  比不显示还难认。所以把卷标挪到下面那行，和「还剩多少」并排；
                  上面这行只留盘符和占用率，两者都要一眼看清。
                  硬盘图标也去掉 —— 一排三块卡都顶着同一个图标，纯属占地方。 */}
              <span className="cockpit__drive-top">
                <span className="cockpit__drive-letter">{drive.drive_letter}</span>
                <span className="cockpit__drive-pct">{Math.round(pct)}%</span>
              </span>
              <span className="cockpit__drive-bar">
                <span className="cockpit__drive-bar-fill" style={{ width: `${pct}%` }} />
              </span>
              <span className="cockpit__drive-foot">
                <span className="cockpit__drive-free">{formatSize(drive.free_space)}</span>
              </span>
            </button>
          );
        })}

        <button
          type="button"
          className="cockpit__refresh"
          onClick={handleRefreshDrives}
          disabled={drivesLoading}
          title={t('refreshDiskInfo')}
          aria-label={t('refreshDiskInfo')}
        >
          <RefreshCw className={`cockpit__refresh-icon${drivesLoading ? ' is-spinning' : ''}`} aria-hidden="true" />
        </button>
      </div>

      {/* ---- 右：动作 ---- */}
      <div className="cockpit__actions">
        {!hideOneClickScan && (
          isAnyScanning ? (
            <button type="button" className="cockpit__cta cockpit__cta--stop" onClick={stopAllScans}>
              <Square className="cockpit__cta-icon" aria-hidden="true" />
              {t('stopScan')}
            </button>
          ) : (
            <button type="button" className="cockpit__cta" onClick={onOneClickScan}>
              <Zap className="cockpit__cta-icon" aria-hidden="true" />
              {t('oneClickScan')}
            </button>
          )
        )}

        {/* 回收区入口固定挂在这里，不挂标签条。
            标签条在「卡片」布局下是不渲染的，入口跟着它走就等于那种布局下没有回收区；
            回收区是删错东西时的唯一退路，它不能因为换个看法就消失。 */}
        {onOpenTrash && (
          <button type="button" className="cockpit__trash" onClick={onOpenTrash} title={tNav('trashLabelDesc')}>
            <RotateCcw className="cockpit__trash-icon" aria-hidden="true" />
            {tNav('trashLabel')}
          </button>
        )}

      </div>
    </section>
  );
}

export default CockpitHeader;
