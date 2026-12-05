// ============================================================================
// 展开箭头（四页共用）
//
// 原来四个模块各写一套：清垃圾和大文件用 ChevronDown 配 style transform，
// 聊天缓存用 ChevronRight 配 rotate。视觉勉强等价，但代码两套、动画时长也不同。
//
// 统一成：ChevronDown，收起时 -90deg（指向右），展开时 0deg（指向下）。
// 这样"收起的行箭头朝右、展开后朝下"在全站是同一件事。
// ============================================================================

import { ChevronDown } from 'lucide-react';

interface ExpandChevronProps {
  expanded: boolean;
  className?: string;
}

export function ExpandChevron({ expanded, className = '' }: ExpandChevronProps) {
  return (
    <div
      className={`text-[var(--text-faint)] transition-transform duration-200 ${className}`}
      style={{ transform: expanded ? 'rotate(0deg)' : 'rotate(-90deg)' }}
    >
      <ChevronDown className="w-5 h-5" />
    </div>
  );
}
