// ============================================================================
// 「这一项能不能搬」的判断
// ----------------------------------------------------------------------------
// 【前端为什么要判断一次】
// 后端在真正动手前会把关，可它只有在搬的那一刻才知道被拒 —— 用户勾了一串、
// 按下按钮、等几秒，才收到「这一项不行」。而这一页的每一行都带勾选框，不能搬的
// 东西必须在点之前就是灰的，否则用户等于在跟一个会临时反悔的界面打交道。
//
// 【判断口径：只拦「搬了会救不回来」的】
// 搬家会在原位置留一个联接，程序、系统按原路径照旧读得到。所以「搬了程序起不来」
// 这个担心，在留联接之后不成立 —— 用户要的是「所有东西都能搬」，规则就该这么宽。
// 真正会搬坏、且留联接也救不回来的只有：Windows / 恢复分区 / 回收站 / 升级残留，
// 这些不是「某个程序的数据」，是机器本身。再加上「整块盘符根」这种没有意义的目标。
//
// 【为什么规则写在这里，而不是后端传下来】
// 扫描结果里本来就有 `unit_kind` 和完整路径，判断所需的全部信息已经在手上；
// 为「能不能搬」再往扫描结果里加一个字段，等于把同一条规则存两遍。
// 代价是这份名单要和后端 `mover/units.rs` 的 `WHOLE_ROOT_FORBIDDEN` 保持一致
// —— 改动任何一边都要同步另一边，两边对不上时后端永远是最后一道闸，不会真搬坏。
// ============================================================================

import type { DiskUnit } from '../types';

/**
 * 盘符后第一层就叫这些名字的，整块不能搬（搬了机器起不来，留联接也救不回）。
 *
 * 与后端 `WHOLE_ROOT_FORBIDDEN` 同一份名单。只认第一层：`D:\backup\windows`
 * 只是一个名字像的普通目录，不在其中。
 */
const FORBIDDEN_ROOT_DIRS = [
    'windows',
    'recovery',
    '$recycle.bin',
    'windows.old',
    'system volume information',
];

/**
 * 盘符根下这几个系统文件不能搬：页面文件、休眠文件、交换文件、内核、引导管理器。
 *
 * 与后端 `CRITICAL_ROOT_FILES` 同一份名单。它们只在「盘符根」这个位置才是系统文件
 * 本身 —— 备份目录里的同名文件只是普通副本（`D:\backup\pagefile.sys` 不是真页面文件）。
 * 搬走它们等于把系统赖以启动的内存/引导文件挪走，机器会坏，而且这几个文件正被
 * 系统独占锁着，根本复制不动。「其它系统盘上的东西都能搬」这条不适用于它们。
 *
 * 深度清理那一页把这类判成 risk 5（锁定）；搬家要「除了系统相关全都可搬」，
 * 那几个系统文件正是「系统相关」，所以这里也锁。两页锁定清单对齐到同一批。
 */
const CRITICAL_ROOT_FILES = [
    'pagefile.sys',
    'hiberfil.sys',
    'swapfile.sys',
    'ntoskrnl.exe',
    'bootmgr',
];

/** 把路径拆成「盘符之后」的目录段（全部小写）。 */
function segmentsAfterDrive(path: string): string[] {
    const normalized = path.replace(/\//g, '\\').toLowerCase();
    // 去掉盘符（`c:`）与紧随其后的斜杠
    const withoutDrive = normalized.length >= 2 && normalized[1] === ':'
        ? normalized.slice(2)
        : normalized;
    return withoutDrive.split('\\').filter((segment) => segment.length > 0);
}

/**
 * 这一项在搬家页能不能勾。
 *
 * 判的是「搬了会不会让机器救不回来」，不是「删了安不安全」，也不是「程序会不会
 * 暂时找不到」—— 搬家只挪位置、原位置留联接，程序按原路径照旧读得到。
 * 所以除了系统本身和「整块盘」这类没有意义的项，其余全部可搬。
 *
 * 【与深度清理对齐】深度清理里被锁的是 risk>=5 的那批（系统目录 + 盘符根下
 * 系统关键文件）。搬家要做的是「除了系统相关全都能搬」，所以这里拦的正是同一批：
 * 系统目录（含子目录）、盘符根、盘符根下的系统关键文件。除此之外全放行。
 *
 * 返回 false 的项在界面上应该是灰的、点不动的，不能等用户点了才说不行。
 */
export function canMoveUnit(unit: DiskUnit): boolean {
    // 系统单元整块搬走等于把机器搬废
    if (unit.unit_kind === 'system') return false;

    const segments = segmentsAfterDrive(unit.path);
    // 盘符根本身（`D:\`）—— 几百 G 起、必然含系统目录，而且「整块盘搬到另一块盘」没意义
    if (segments.length === 0) return false;

    if (FORBIDDEN_ROOT_DIRS.includes(segments[0])) return false;

    // 盘符根下的系统关键文件（pagefile.sys 等）：只有「只有一段路径」才是根下的文件
    if (segments.length === 1 && CRITICAL_ROOT_FILES.includes(segments[0])) return false;

    // 其余（含 Program Files / ProgramData / Users 这些容器本身）一律可搬：
    // 搬它们同样会在原位置留联接，里面的程序按原路径照旧读得到。
    return true;
}
