// ============================================================================
// 扫描结果摘要组件 - 支持主题切换
// 支持增强删除结果显示（物理大小、跳过原因、重启待删除）
// ============================================================================

import { useState, useRef, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, motion } from 'framer-motion';
import { CheckCircle2, X, AlertTriangle, RefreshCw } from 'lucide-react';
import { ModuleStatStrip } from './ModuleStatStrip';
import { useVirtualizer } from '@tanstack/react-virtual';
import type { ScanResult } from '../types';
import type { EnhancedDeleteResult, FileDeleteResult } from '../api/commands';
import { getFailureReasonMessage, getFailureReasonTooltip } from '../api/commands';
import { formatSize } from '../utils/format';
import { MODAL_BACKDROP_MOTION, MODAL_CARD_MOTION } from '../utils/modalMotion';
import { useTranslation } from 'react-i18next';

interface ScanSummaryProps {
  scanResult: ScanResult | null;
  deleteResult: EnhancedDeleteResult | null;
  selectedCount: number;
  selectedSize: number;
  /** 「扫描耗时」卡右上角的附加入口（耗时明细浮层），不传则不渲染 */
  timingDetail?: ReactNode;
}

// 失败明细弹窗组件
function FailedFilesModal({
  isOpen,
  onClose,
  failedFiles
}: {
  isOpen: boolean;
  onClose: () => void;
  failedFiles: FileDeleteResult[];
}) {
  const { t } = useTranslation('common');
  const parentRef = useRef<HTMLDivElement>(null);

  const virtualizer = useVirtualizer({
    count: failedFiles.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 44,
    overscan: 10,
  });

  return createPortal(
    <AnimatePresence>
      {isOpen && (
        <motion.div
          className="fixed inset-0 z-[9999] flex items-center justify-center"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16, ease: 'easeOut' }}
        >
          {/* 遮罩层 */}
          <motion.div
            className="absolute inset-0 bg-black/50 backdrop-blur-sm glass-backdrop"
            onClick={onClose}
            {...MODAL_BACKDROP_MOTION}
          />

          {/* 弹窗 */}
          <motion.div
            className="relative bg-[var(--bg-elevated)] rounded-xl glass-dialog shadow-2xl border border-[var(--border-default)] w-[42.86rem] max-w-[90vw] max-h-[80vh] flex flex-col overflow-hidden"
            {...MODAL_CARD_MOTION}
          >
            {/* 头部 */}
            <div className="flex items-center justify-between px-5 py-4 border-b border-[var(--border-default)] shrink-0">
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-full bg-amber-500/15 flex items-center justify-center">
                  <AlertTriangle className="w-5 h-5 text-amber-500" />
                </div>
                <div>
                  <h3 className="fs-sm font-semibold text-[var(--fg-primary)]">
                    {t('incompleteDetails')}
                  </h3>
                  <p className="fs-xs text-[var(--fg-muted)]">
                    {t('incompleteCount', { count: failedFiles.length.toLocaleString() })}
                  </p>
                </div>
              </div>
              <button
                onClick={onClose}
                className="p-1.5 rounded-lg text-[var(--fg-muted)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-hover)] transition-colors"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            {/* 列表头部 */}
            <div className="glass-bar flex items-center px-5 py-2 border-b border-[var(--border-default)] bg-[var(--bg-card)] fs-xs font-medium text-[var(--fg-muted)] shrink-0">
              <span className="flex-1">{t('filePath')}</span>
              <span className="w-32 text-right">{t('processingResult')}</span>
            </div>

            {/* 虚拟滚动列表 */}
            <div
              ref={parentRef}
              className="overflow-auto"
              style={{ height: '400px', maxHeight: 'calc(80vh - 180px)' }}
            >
              <div
                style={{
                  height: `${virtualizer.getTotalSize()}px`,
                  width: '100%',
                  position: 'relative',
                }}
              >
                {virtualizer.getVirtualItems().map((virtualItem) => {
                  const item = failedFiles[virtualItem.index];
                  return (
                    <div
                      key={virtualItem.key}
                      style={{
                        position: 'absolute',
                        top: 0,
                        left: 0,
                        width: '100%',
                        height: `${virtualItem.size}px`,
                        transform: `translateY(${virtualItem.start}px)`,
                      }}
                      className="flex items-center px-5 py-2 border-b border-[var(--border-default)] hover:bg-[var(--bg-hover)]"
                    >
                      <span
                        className="flex-1 fs-xs text-[var(--fg-secondary)] truncate pr-4"
                        title={item.path}
                      >
                        {item.path}
                      </span>
                      <span
                        className={`w-40 fs-xs text-right shrink-0 ${item.marked_for_reboot ? 'text-blue-500' : 'text-amber-500'}`}
                        title={getFailureReasonTooltip(item.failure_reason)}
                      >
                        {getFailureReasonMessage(item.failure_reason)}
                      </span>
                    </div>
                  );
                })}
              </div>
            </div>

            {/* 底部 */}
            <div className="glass-bar flex items-center justify-end px-5 py-3 border-t border-[var(--border-default)] bg-[var(--bg-card)] shrink-0">
              <button
                onClick={onClose}
                className="px-4 py-2 rounded-lg fs-sm font-medium bg-[var(--bg-hover)] text-[var(--fg-primary)] hover:bg-[var(--bg-base)] transition-colors"
              >
                {t('close')}
              </button>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body
  );
}

export function ScanSummary({
  scanResult,
  deleteResult,
  selectedCount,
  selectedSize,
  timingDetail,
}: ScanSummaryProps) {
  const { t } = useTranslation('common');
  const [showFailedModal, setShowFailedModal] = useState(false);

  // 待重启条目也是本次删除尝试的结果，必须保留在明细中供用户核对。
  const failedFiles = deleteResult?.file_results.filter(f => !f.success) || [];

  // 清理完成后 scanResult 会被清空；此时若仍有删除结果，单独展示结果卡，
  // 扫描统计（发现/可清理/已选/耗时）仅在存在扫描数据时渲染。
  if (!scanResult && !deleteResult) return null;

  return (
    <div className="space-y-3">
      {/* 统计条：四格的内边距、字号、图标色统一收在 ModuleStatStrip 里。
          这里原先自己铺了一套四格，和大文件/聊天缓存/卸载残留各写各的表达方式
          对不上；四个模块共用同一个组件后，切标签时第一块内容才长得一样。 */}
      {scanResult && scanResult.total_file_count > 0 && (
        <ModuleStatStrip
          foundCount={scanResult.total_file_count}
          cleanableSize={scanResult.total_size}
          selectedCount={selectedCount}
          selectedSize={selectedSize}
          durationMs={scanResult.scan_duration_ms}
          durationDetail={timingDetail}
        />
      )}

      {/* 删除结果提示 - 成功色主题，主体表达"成功释放"语义；
          未完成的记录（失败/待重启）仅在各自明细区使用警告色/蓝色 */}
      {deleteResult && (
        <div
          className="flex flex-col rounded-lg border border-emerald-500/30 bg-emerald-500/10 p-5"
          style={scanResult ? undefined : { minHeight: '65vh' }}
        >
          {/* 主信息区：清理完成后（无扫描数据）撑满卡片居中展示，避免底部留白 */}
          <div className="flex flex-1 flex-col items-center justify-center gap-2 text-center">
            <div className="w-14 h-14 rounded-full bg-emerald-500/15 flex items-center justify-center shrink-0">
              <CheckCircle2 className="w-7 h-7 text-emerald-500" />
            </div>
            <span className="fs-md font-semibold text-emerald-600 dark:text-emerald-400">
              {deleteResult.summary_message || t('cleanCompleted')}
            </span>
            {/* 详细统计 */}
            <div className="fs-sm text-[var(--fg-muted)]">
              {t('deleteStats', { success: deleteResult.success_count, size: formatSize(deleteResult.freed_physical_size) })}
              {deleteResult.skipped_size > 0 && (
                <>{t('skippedSize', { size: formatSize(deleteResult.skipped_size) })}</>
              )}
              {deleteResult.reboot_pending_count > 0 && (
                <>{t('rebootPending', { count: deleteResult.reboot_pending_count })}</>
              )}
            </div>
          </div>

          {/* 需要重启提示（待完成记录，使用蓝色区分） */}
          {deleteResult.needs_reboot && (
            <div className="mt-4 pt-4 border-t border-blue-500/20 flex items-center gap-2">
              <RefreshCw className="w-4 h-4 text-blue-500" />
              <span className="fs-xs text-blue-500">
                {t('rebootPendingDesc')}
              </span>
            </div>
          )}

          {/* 失败原因详情：默认折叠为一行聚合提示，点击展开明细，
              避免冗长的系统错误（如 os error 5）逐条铺满结果卡打扰用户 */}
          {failedFiles.length > 0 && (
            <div className="mt-4 pt-4 border-t border-amber-500/20">
              <button
                onClick={() => setShowFailedModal(true)}
                className="flex items-center gap-2 fs-xs text-amber-600 dark:text-amber-400 hover:text-amber-500 transition-colors"
              >
                <AlertTriangle className="w-3.5 h-3.5" />
                <span>{t('incompleteSummary', { count: failedFiles.length })}</span>
              </button>
            </div>
          )}
        </div>
      )}

      {/* 失败明细弹窗 */}
      {failedFiles.length > 0 && (
        <FailedFilesModal
          isOpen={showFailedModal}
          onClose={() => setShowFailedModal(false)}
          failedFiles={failedFiles}
        />
      )}
    </div>
  );
}
