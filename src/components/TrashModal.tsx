// ============================================================================
// 回收区弹窗
// ----------------------------------------------------------------------------
// 【肥鱼优化 改造说明】
// 早先把删除结果说成"已移入回收站"，但代码里从来没走过系统回收站：四条删除路径
// 全是 std::fs 永久删除，欢迎页那句"删错了还能从回收站捡回来"其实做不到。
//
// 后来实测确认系统回收站这条路走不通：非 explorer 派生的进程调 trash crate /
// IFileOperation / SHFileOperationW 全都返回成功却直接永久删除（shell COM 枚举
// 的条目数删前删后一样）。对数据安全这是最坏的失败模式 —— 调用方以为还能找回，
// 其实文件已经没了。所以改成软件自己管一个回收区，这个弹窗就是它的界面。
//
// 这个弹窗要守住两件事：
// 1. 数字必须说清"还没释放"。回收区里的东西仍然占着磁盘，真正腾空间要彻底清除。
// 2. 还原不能覆盖。原位置已经有同名文件时如实报错，而不是悄悄盖掉用户的文件。
// ============================================================================

import { useCallback, useEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, motion } from 'framer-motion';
import { AlertCircle, Loader2, RotateCcw, Trash2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  getTrashUsage,
  listTrashItems,
  purgeAllTrash,
  purgeTrashItems,
  restoreTrashItems,
} from '../api/commands';
import type { TrashEntry } from '../types';
import { formatSize } from '../utils/format';
import { MODAL_BACKDROP_MOTION, MODAL_CARD_MOTION } from '../utils/modalMotion';

interface TrashModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export function TrashModal({ isOpen, onClose }: TrashModalProps) {
  const { t } = useTranslation('modules');
  const [entries, setEntries] = useState<TrashEntry[]>([]);
  const [usage, setUsage] = useState(0);
  const [isLoading, setIsLoading] = useState(false);
  const [isWorking, setIsWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const refresh = useCallback(async () => {
    setIsLoading(true);
    // 这里**不能**顺手 setError(null)：操作（还原/清除）结束后会调 refresh 重读列表，
    // 而失败原因是在调 refresh 之前刚写进 state 的，在这里清掉就等于把话咽回去了
    // —— 用户点了还原，界面一动不动，看起来像没生效。清提示是调用方的职责。
    try {
      const [items, used] = await Promise.all([listTrashItems(), getTrashUsage()]);
      setEntries(items);
      setUsage(used);
      // 列表变了就把选中项收敛到还存在的那些，避免对已清除的 id 发请求。
      setSelected((current) => {
        const alive = new Set(items.map((item) => item.id));
        return new Set(Array.from(current).filter((id) => alive.has(id)));
      });
    } catch (err) {
      setError(String(err));
    } finally {
      setIsLoading(false);
    }
  }, []);

  // 每次打开都重新读一遍：用户可能在别的页面删过东西，缓存会显示旧列表。
  useEffect(() => {
    if (!isOpen) return;
    setNotice(null);
    void refresh();
  }, [isOpen, refresh]);

  useEffect(() => {
    if (!isOpen) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !isWorking) onClose();
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, isWorking, onClose]);

  const toggleOne = (id: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const allSelected = entries.length > 0 && selected.size === entries.length;
  const toggleAll = () => {
    setSelected(allSelected ? new Set() : new Set(entries.map((item) => item.id)));
  };

  const handleRestore = async (ids: string[]) => {
    if (ids.length === 0 || isWorking) return;
    setIsWorking(true);
    setError(null);
    setNotice(null);
    try {
      const result = await restoreTrashItems(ids);
      if (result.failed.length > 0) {
        // 失败原因逐条给出来：最常见的是"原位置已经有同名文件"，用户需要知道
        // 该先处理哪个，而不是只看到一句"还原失败"。
        setError(result.failed.join('\n'));
      }
      if (result.restored > 0) {
        setNotice(t('trash.restoredNotice', { count: result.restored, size: formatSize(result.restored_size) }));
      }
      await refresh();
    } catch (err) {
      setError(String(err));
    } finally {
      setIsWorking(false);
    }
  };

  const handlePurge = async (ids: string[]) => {
    if (ids.length === 0 || isWorking) return;
    setIsWorking(true);
    setError(null);
    setNotice(null);
    try {
      const result = await purgeTrashItems(ids);
      if (result.failed.length > 0) {
        setError(result.failed.join('\n'));
      }
      if (result.purged > 0) {
        setNotice(t('trash.purgedNotice', { count: result.purged, size: formatSize(result.freed_size) }));
      }
      await refresh();
    } catch (err) {
      setError(String(err));
    } finally {
      setIsWorking(false);
    }
  };

  const handlePurgeAll = async () => {
    if (entries.length === 0 || isWorking) return;
    setIsWorking(true);
    setError(null);
    setNotice(null);
    try {
      const result = await purgeAllTrash();
      if (result.failed.length > 0) {
        setError(result.failed.join('\n'));
      }
      if (result.purged > 0) {
        setNotice(t('trash.purgedNotice', { count: result.purged, size: formatSize(result.freed_size) }));
      }
      await refresh();
    } catch (err) {
      setError(String(err));
    } finally {
      setIsWorking(false);
    }
  };

  return createPortal(
    <AnimatePresence>
      {isOpen && (
        <motion.div
          className="fixed inset-0 z-[9999] flex items-center justify-center p-4"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16, ease: 'easeOut' }}
        >
          <motion.div
            className="absolute inset-0 bg-black/50 backdrop-blur-sm glass-backdrop"
            onClick={() => { if (!isWorking) onClose(); }}
            {...MODAL_BACKDROP_MOTION}
          />
          <motion.div
            className="relative flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-xl bg-[var(--bg-card)] glass-dialog shadow-2xl"
            {...MODAL_CARD_MOTION}
          >
            {/* 头部 */}
            <div className="flex items-start gap-3 border-b border-[var(--border-color)] p-5">
              <span className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-[var(--brand-green-10)]">
                <RotateCcw className="h-5 w-5 text-[var(--brand-green)]" />
              </span>
              <div className="min-w-0 flex-1">
                <h3 className="fs-sm font-semibold text-[var(--text-primary)]">{t('trash.title')}</h3>
                <p className="mt-1 fs-xs leading-relaxed text-[var(--text-muted)]">
                  {/* 这句是整个弹窗的核心：不说清"还占着空间"，用户会以为清理已经生效 */}
                  {t('trash.subtitle', { size: formatSize(usage) })}
                </p>
              </div>
              <button
                type="button"
                onClick={onClose}
                disabled={isWorking}
                className="shrink-0 rounded-lg p-1.5 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-50"
                aria-label={t('common:close')}
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {/* 提示条：还原/清除结果都走这里，用户操作完立刻知道发生了什么 */}
            {(error || notice) && (
              <div className="border-b border-[var(--border-color)] px-5 py-3">
                {notice && (
                  <p className="break-all rounded-lg bg-[var(--brand-green-10)] p-2.5 fs-xs text-[var(--brand-green)]">{notice}</p>
                )}
                {error && (
                  <p className="mt-2 flex items-start gap-2 whitespace-pre-line break-all rounded-lg bg-[var(--color-danger)]/10 p-2.5 fs-xs text-[var(--color-danger)]">
                    <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                    <span className="min-w-0">{error}</span>
                  </p>
                )}
              </div>
            )}

            {/* 工具条 */}
            <div className="flex flex-wrap items-center gap-2 border-b border-[var(--border-color)] px-5 py-2.5">
              <button
                type="button"
                onClick={toggleAll}
                disabled={entries.length === 0 || isWorking}
                className="rounded-lg border border-[var(--border-color)] px-3 py-1.5 fs-xs text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {allSelected ? t('common:deselectAll') : t('common:selectAll')}
              </button>
              <span className="fs-xs text-[var(--text-muted)]">
                {t('trash.selectedCount', { count: selected.size })}
              </span>
              <div className="ml-auto flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => void handleRestore(Array.from(selected))}
                  disabled={selected.size === 0 || isWorking}
                  className="flex items-center gap-1.5 rounded-lg bg-[var(--brand-green)] px-3 py-1.5 fs-xs font-medium text-white hover:bg-[var(--brand-green-hover)] disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <RotateCcw className="h-3.5 w-3.5" />
                  {t('trash.restoreSelected', { count: selected.size })}
                </button>
                <button
                  type="button"
                  onClick={() => void handlePurge(Array.from(selected))}
                  disabled={selected.size === 0 || isWorking}
                  className="flex items-center gap-1.5 rounded-lg border border-[var(--color-danger)]/40 px-3 py-1.5 fs-xs font-medium text-[var(--color-danger)] hover:bg-[var(--color-danger)]/10 disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  {t('trash.purgeSelected', { count: selected.size })}
                </button>
                <button
                  type="button"
                  onClick={() => void handlePurgeAll()}
                  disabled={entries.length === 0 || isWorking}
                  className="rounded-lg px-2.5 py-1.5 fs-xs text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--color-danger)] disabled:cursor-not-allowed disabled:opacity-40"
                >
                  {t('trash.purgeAll')}
                </button>
              </div>
            </div>

            {/* 列表 */}
            <div className="min-h-0 flex-1 overflow-y-auto p-5">
              {isLoading ? (
                <div className="flex items-center justify-center gap-2 py-12 fs-sm text-[var(--text-muted)]">
                  <Loader2 className="h-4 w-4 animate-spin" />
                  {t('common:loading')}
                </div>
              ) : entries.length === 0 ? (
                <div className="py-12 text-center">
                  <p className="fs-sm font-medium text-[var(--text-primary)]">{t('trash.emptyTitle')}</p>
                  <p className="mt-2 fs-xs text-[var(--text-muted)]">{t('trash.emptyDesc')}</p>
                </div>
              ) : (
                <div className="space-y-2">
                  {entries.map((entry) => {
                    const checked = selected.has(entry.id);
                    return (
                      <div
                        key={entry.id}
                        className={`glass-block flex items-center gap-3 rounded-lg p-3 transition-colors ${
                          checked ? 'bg-[var(--bg-active)]' : 'bg-[var(--bg-main)]'
                        }`}
                      >
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => toggleOne(entry.id)}
                          disabled={isWorking}
                          className="h-4 w-4 shrink-0 accent-[var(--brand-green)]"
                          aria-label={entry.original_path}
                        />
                        <div className="min-w-0 flex-1">
                          {/* 路径可能很长，单行省略 + title 兜底，不让一行撑破弹窗 */}
                          <p className="truncate fs-sm text-[var(--text-primary)]" title={entry.original_path}>
                            {entry.original_path}
                          </p>
                          <p className="mt-1 fs-xs text-[var(--text-muted)]">
                            {entry.is_dir ? t('trash.folderLabel') : t('trash.fileLabel')}
                            {' · '}
                            {formatSize(entry.size)}
                            {' · '}
                            {formatDeletedAt(entry.deleted_at)}
                          </p>
                        </div>
                        <button
                          type="button"
                          onClick={() => void handleRestore([entry.id])}
                          disabled={isWorking}
                          className="shrink-0 rounded-lg p-2 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--brand-green)] disabled:opacity-50"
                          title={t('trash.restoreOne')}
                        >
                          <RotateCcw className="h-4 w-4" />
                        </button>
                        <button
                          type="button"
                          onClick={() => void handlePurge([entry.id])}
                          disabled={isWorking}
                          className="shrink-0 rounded-lg p-2 text-[var(--text-muted)] hover:bg-[var(--color-danger)]/10 hover:text-[var(--color-danger)] disabled:opacity-50"
                          title={t('trash.purgeOne')}
                        >
                          <Trash2 className="h-4 w-4" />
                        </button>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>

            {/* 底部 */}
            <div className="flex items-center justify-between gap-3 border-t border-[var(--border-color)] p-4">
              <p className="min-w-0 flex-1 fs-2xs leading-relaxed text-[var(--text-muted)]">
                {t('trash.footerHint')}
              </p>
              <button
                type="button"
                onClick={onClose}
                disabled={isWorking}
                className="shrink-0 rounded-lg bg-[var(--bg-hover)] px-4 py-2 fs-sm font-medium text-[var(--text-primary)] hover:bg-[var(--bg-active)] disabled:opacity-50"
              >
                {t('common:close')}
              </button>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}

/** 后端给的是 Unix 秒，本地化显示成「2026/11/12 00:31」。 */
function formatDeletedAt(deletedAt: number): string {
  if (!Number.isFinite(deletedAt) || deletedAt <= 0) return '—';
  return new Date(deletedAt * 1000).toLocaleString();
}
