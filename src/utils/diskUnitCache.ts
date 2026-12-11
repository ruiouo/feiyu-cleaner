// ============================================================================
// 磁盘单元扫描结果缓存（深度清理 / 搬家共用）
// ----------------------------------------------------------------------------
// 【为什么要共用】
// 深度清理和搬家扫的是同一批东西：同一个盘、同一套单元判定、同一次 MFT 读取。
// 全盘扫一遍要一两秒到十几秒，用户在两个页面之间切换时各扫一次，等于白等一遍，
// 而且两次扫之间盘上内容一变，两个页面显示的东西还不一样，看着像有 bug。
//
// 【为什么不做成「合并成一个页面」】
// 两个页面的动作完全不同：一个删、一个搬。合成一张表就得为每一行放两种按钮，
// 或者再点一次进二级菜单，本来就紧张的界面更挤。共用扫描结果、界面各留各的，
// 是既省时间又不挤的方案。
//
// 【为什么放在模块级而不是 Context】
// 它只是一份按盘索引的临时快照，没有任何组件需要「订阅它的变化」——
// 谁要用谁读一次就够了。放 Context 会让每个模块的状态更新都触发全局重渲染，
// 为一份缓存付这个代价不值。
// ============================================================================

import type { DiskUnit } from '../types';

/** 一份扫描快照：哪个盘、什么时候扫的、扫出来什么。 */
interface CachedScan {
    units: DiskUnit[];
    scannedAt: number;
}

/**
 * 快照的有效期。
 *
 * 【为什么要过期】
 * 这份数据会被拿去删、拿去搬。如果用户半小时前扫过一次，这中间装了新软件、
 * 删了旧目录，再拿旧清单去操作就是在对不存在的路径下手 —— 报错还算是好的，
 * 最坏的情况是把路径复用给了别的东西。十分钟足够覆盖「两个页面来回切」这个场景，
 * 再久就该重新扫一遍。
 */
const CACHE_TTL_MS = 10 * 60 * 1000;

/** 按盘缓存的扫描结果。键是大写盘符（`C`、`D`），和命令层的参数口径一致。 */
const cache = new Map<string, CachedScan>();

function normalizeDrive(drive: string): string {
    return drive.trim().replace(':', '').toUpperCase();
}

/**
 * 取这个盘上次扫出来的结果。
 *
 * 返回 null 的三种情况：没扫过、已经过期、空结果（空结果当作没扫过，
 * 免得一次失败的扫描让另一个页面永远拿到空列表）。
 */
export function getCachedUnits(drive: string): DiskUnit[] | null {
    const key = normalizeDrive(drive);
    if (!key) return null;
    const entry = cache.get(key);
    if (!entry) return null;
    if (entry.units.length === 0) return null;
    if (Date.now() - entry.scannedAt > CACHE_TTL_MS) {
        cache.delete(key);
        return null;
    }
    return entry.units;
}

/** 记下扫完的结果，供另一个页面直接取用。 */
export function setCachedUnits(drive: string, units: DiskUnit[]): void {
    const key = normalizeDrive(drive);
    if (!key) return;
    cache.set(key, { units, scannedAt: Date.now() });
}

/**
 * 从缓存里摘掉已经处理过的项（删掉或搬走的）。
 *
 * 【为什么不能直接清空整个缓存】
 * 用户常常是一次只处理清单里的一两项。清空之后切到另一个页面，它会重新扫一遍
 * 全盘 —— 明明大部分内容都没变，却要再等十几秒。只摘掉真正动过的路径，
 * 剩下的继续共用。
 *
 * 摘到空了就连同这个盘的条目一起删掉（`getCachedUnits` 本来也会把空结果当没扫过）。
 */
export function invalidateCachedUnits(drive: string, removedPaths: string[]): void {
    const key = normalizeDrive(drive);
    if (!key) return;
    const entry = cache.get(key);
    if (!entry) return;
    if (removedPaths.length === 0) return;
    const removed = new Set(removedPaths.map((path) => path.toLowerCase()));
    const remaining = entry.units.filter((unit) => !removed.has(unit.path.toLowerCase()));
    if (remaining.length === entry.units.length) return;
    if (remaining.length === 0) {
        cache.delete(key);
        return;
    }
    cache.set(key, { units: remaining, scannedAt: entry.scannedAt });
}

/**
 * 就地更新缓存里某一项的字段（例如「Windows 系统」的体积后台算完了）。
 *
 * 【为什么需要单独一个函数，而不是拿 get + set 拼】
 * 后台补算的事件只发一次。如果只更新了组件里那份 state、没写回缓存，
 * 用户切到搬家页、或离开这一页再回来（走的是缓存分支）时读到的还是 size=0，
 * 而那个补算事件不会为这份旧快照再发一遍 —— Windows 就会永远停在「正在计算」。
 *
 * 【为什么保留原来的 scannedAt】
 * 这不是一次新的扫描，只是把一项的体积补上。延长过期时间会让这份旧清单
 * 活得更久，反而增加「拿旧数据去删」的风险。
 */
export function patchCachedUnit(drive: string, path: string, patch: Partial<DiskUnit>): void {
    const key = normalizeDrive(drive);
    if (!key) return;
    const entry = cache.get(key);
    if (!entry) return;
    const target = path.replace(/\//g, '\\').toLowerCase();
    let changed = false;
    const units = entry.units.map((unit) => {
        if (unit.path.replace(/\//g, '\\').toLowerCase() !== target) return unit;
        changed = true;
        return { ...unit, ...patch };
    });
    if (!changed) return;
    // 体积变了要重排，和界面上的排序保持一致
    units.sort((left, right) => right.size - left.size);
    cache.set(key, { units, scannedAt: entry.scannedAt });
}

/** 整个盘的内容都变了（例如刚搬家把一批目录挪走），下次必须重扫。 */
export function dropCachedUnits(drive: string): void {
    const key = normalizeDrive(drive);
    if (!key) return;
    cache.delete(key);
}

/** 清空全部（退出登录、切换数据目录这类场景用）。 */
export function clearUnitsCache(): void {
    cache.clear();
}
