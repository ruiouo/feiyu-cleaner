// ============================================================================
// 错误边界 - 兜住渲染期异常，避免整窗白屏
//
// 为什么需要：Tauri 的 WebView 里没有地址栏也没有刷新按钮，一旦某个组件在渲染时抛错，
// React 会卸载整棵子树，用户看到的只是一片空白，既不知道出了什么事，也没法自救。
// 这里把它降级成一张可读的提示卡：说明发生了什么、给出重新加载的入口、附上原始错误信息。
// 只能捕获渲染 / 生命周期 / 构造函数中的同步错误；事件回调与异步错误不在 React 的捕获范围内。
// ============================================================================

import { Component, type ErrorInfo, type ReactNode } from 'react';
import type { TFunction } from 'i18next';
import { AlertTriangle, RotateCcw } from 'lucide-react';
import i18n from '../i18n';

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): Partial<State> {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    // 组件栈只进控制台：对用户没意义，排查时才有用。
    console.error('[ErrorBoundary]', error, info.componentStack);
  }

  private reload = () => {
    window.location.reload();
  };

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;

    // getFixedT 把命名空间钉死成 ui，否则会落到默认的 common 里找不到键。
    const t: TFunction<'ui'> = i18n.getFixedT(null, 'ui');
    return (
      <div className="flex min-h-screen items-center justify-center p-6">
        <div className="w-full max-w-xl rounded-2xl border border-[var(--border-color)] bg-[var(--bg-card)] p-6 shadow-lg">
          <div className="mb-3 flex items-center gap-2">
            <AlertTriangle className="h-5 w-5 text-[var(--color-warning)]" />
            <h1 className="fs-lg font-semibold text-[var(--text-primary)]">{t('errorBoundaryTitle')}</h1>
          </div>
          <p className="mb-4 fs-sm leading-relaxed text-[var(--text-muted)]">
            {t('errorBoundaryDesc')}
          </p>
          <button
            onClick={this.reload}
            className="mb-4 inline-flex items-center gap-2 rounded-lg bg-[var(--brand-green)] px-4 py-2 fs-sm font-medium text-white transition-opacity hover:opacity-90"
          >
            <RotateCcw className="h-4 w-4" />
            {t('errorBoundaryReload')}
          </button>
          <details className="fs-xs text-[var(--text-muted)]">
            <summary className="cursor-pointer select-text">{t('errorBoundaryDetails')}</summary>
            <pre className="mt-2 max-h-48 select-text overflow-auto whitespace-pre-wrap break-all rounded-lg bg-black/5 p-3">
              {error.message}
            </pre>
          </details>
        </div>
      </div>
    );
  }
}
