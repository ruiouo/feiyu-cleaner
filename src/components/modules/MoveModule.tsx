// ============================================================================
// 搬家模块（标签条上的独立一栏）
//
// 【为什么单独成页，而不是留在深度清理里当子标签】
// 深度清理的语义是「挑出来删掉」，搬家的语义是「挪到别的盘，东西还在」。
// 两者放在同一个入口里，用户会以为"进了清理页，点下去就要删东西"，从而不敢用搬家；
// 反过来想清空间的人又会看到一堆跟删除无关的搬家选项，被劝退。
// 拆成平级入口后，两页各自扫描、各自勾选，名字本身就说明了区别。
//
// 【这一层为什么这么薄】
// 真正的搬移逻辑全在 MovePanel（只做一件事：把扫出来的整块软件/文件夹挪到别的盘）。
// 这里只做"把 MovePanel 装进一张模块卡片"这一件事：卡片头部统一提供标题、
// 统计、扫描按钮，卡片内容是 MovePanel。搬家页和另外四个模块长得一致，
// 用户不用为同一件事学两套界面。
// ============================================================================

import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { FolderOutput } from 'lucide-react';
import { ModuleCard } from '../ModuleCard';
import MovePanel from './MovePanel';
import { useModuleDashboard } from '../../contexts/DashboardContext';
import { shouldSkipInactivePageRender, type ModuleRenderProps } from './moduleProps';

export function MoveModule({ layoutMode = 'cards', isPageActive = true }: ModuleRenderProps) {
    const { t: navT } = useTranslation('nav');
    const { t } = useTranslation('common');
    const { moduleState, expandedModule, setExpandedModule, updateModuleState } = useModuleDashboard('move');

    const isExpanded = expandedModule === 'move' || layoutMode === 'pages';

    /**
     * 卡片头部的扫描按钮，和面板内部那个「先看看有什么」是同一件事。
     * 用自增数字当信号，而不是往 MovePanel 里塞 ref：面板已经有自己的扫描函数，
     * 信号变化就调它，面板内部逻辑一行都不用动；也不用把 handleScan 提升到外面。
     */
    const [scanSignal, setScanSignal] = useState(0);
    const scanSignalRef = useRef(0);

    const handleScan = useCallback(() => {
        // 卡片没展开时先展开：点「扫描」却发现什么都没变，是很典型的困惑来源。
        if (expandedModule !== 'move') setExpandedModule('move');
        scanSignalRef.current += 1;
        setScanSignal(scanSignalRef.current);
    }, [expandedModule, setExpandedModule]);

    /** 面板扫完把结果量交给卡片，标签条下面那行「3.2 GB」才有数可显示。 */
    const handleScanResult = useCallback((fileCount: number, totalSize: number) => {
        updateModuleState('move', {
            status: 'done',
            progress: 100,
            fileCount,
            totalSize,
            error: null,
        });
    }, [updateModuleState]);

    const handleScanStart = useCallback(() => {
        updateModuleState('move', { status: 'scanning', progress: 0, error: null });
    }, [updateModuleState]);

    const handleScanFail = useCallback((message: string) => {
        updateModuleState('move', { status: 'error', error: message });
    }, [updateModuleState]);

    // 离开页面模式时把状态收回 idle 之外的终态不变，只保证切换回来时不残留"扫描中"。
    useEffect(() => {
        if (!isPageActive && moduleState.status === 'scanning') {
            updateModuleState('move', { status: 'idle', progress: 0 });
        }
    }, [isPageActive, moduleState.status, updateModuleState]);

    if (shouldSkipInactivePageRender(layoutMode, isPageActive)) {
        return null;
    }

    return (
        <ModuleCard
            variant={layoutMode === 'pages' ? 'page' : 'card'}
            forceExpanded={layoutMode === 'pages'}
            id="move"
            title={navT('move')}
            description={navT('moveDesc')}
            icon={<FolderOutput className="w-6 h-6 text-[var(--brand-green)]" />}
            status={moduleState.status}
            fileCount={moduleState.fileCount}
            totalSize={moduleState.totalSize}
            expanded={isExpanded}
            onToggleExpand={() => setExpandedModule(isExpanded ? null : 'move')}
            onScan={handleScan}
            error={moduleState.error}
            allowStickyContent
            /* 搬家扫出来的东西和深度清理一样杂（游戏、软件、用户文件都有），
               不能沿用"可以清"这个默认徽章 —— 这里一个字节都不会被删。 */
            doneBadgeText={t('bigFiles.doneBadge')}
        >
            <MovePanel
                scanSignal={scanSignal}
                onScanStart={handleScanStart}
                onScanResult={handleScanResult}
                onScanFail={handleScanFail}
            />
        </ModuleCard>
    );
}

export default MoveModule;
