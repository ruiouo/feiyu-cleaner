// ============================================================================
// 磁盘单元分组
// ----------------------------------------------------------------------------
// 【为什么要分组】
// 扫描结果里，"这个不用了的游戏"和"这个放错地方的大压缩包"是两类完全不同的
// 决定：前者要整块卸掉，后者只是挪走或删掉。混在一张按大小排的表里，
// 用户得逐个看路径才知道这一行是软件还是杂物。
//
// 所以列表按「这是什么」分成几栏，用户先看自己关心的那一栏。
//
// 【为什么不加新的后端字段来判缓存】
// 后端 unit_kind 只说明"这块东西是什么目录"（软件/游戏/我的资料/系统/其他/
// 单个文件/联接），判断不了"一堆 png 是不是照片"、"这个目录是不是缓存"。
// 这些只能按扩展名和目录名推，属于展示层的事，推错了最多是分错栏，
// 不影响删除范围 —— 所以放在前端算，不进扫描结果。
// （"已在别处"那一栏例外：联接是文件系统事实，后端已经明确标了 unit_kind=link。）
// ============================================================================

import type { DiskUnit } from '../types';

/** 五栏的键。顺序即界面上的先后顺序，对齐用户提的说法。 */
export type UnitGroupKey = 'app' | 'moved' | 'large' | 'cache' | 'media';

export const UNIT_GROUP_ORDER: UnitGroupKey[] = ['app', 'moved', 'large', 'cache', 'media'];

/** 一栏就是一个标题 + 一条列表，标题文案走 i18n。 */
const GROUP_LABEL_KEY: Record<UnitGroupKey, string> = {
    app: 'bigFiles.groupApp',
    moved: 'bigFiles.groupMoved',
    large: 'bigFiles.groupLarge',
    cache: 'bigFiles.groupCache',
    media: 'bigFiles.groupMedia',
};

export function unitGroupLabelKey(group: UnitGroupKey): string {
    return GROUP_LABEL_KEY[group];
}

/**
 * 大文件栏里「大头」和「零碎小项」的分界（20MB）。
 *
 * 深度清理和搬家两个页面都要切这一刀，数字放在这里只写一份 —— 两边各写一个，
 * 改一处忘一处就会变成「同一个文件在两页里一个算大项一个算小项」。
 */
export const LARGE_SPLIT_BYTES = 20 * 1024 * 1024;

/**
 * 把一栏拆成「大头」和「小项」两段，两边共用。
 *
 * 【为什么只对大文件栏做】
 * 软件/缓存/照片三栏要么本来就不多（几十项以内），要么每一项都值得看；
 * 只有大文件栏会一口气铺出上百项，其中一半是 20MB 以下的小东西。
 */
export function splitLargeSection(units: DiskUnit[]): { big: DiskUnit[]; small: DiskUnit[] } {
    const big: DiskUnit[] = [];
    const small: DiskUnit[] = [];
    for (const unit of units) {
        if (unit.size >= LARGE_SPLIT_BYTES) big.push(unit);
        else small.push(unit);
    }
    return { big, small };
}

/** 照片、视频、办公文档 —— 用户自己创建或下载的内容，归到「照片和文档」那一栏。 */
const MEDIA_EXTENSIONS = new Set([
    // 图片
    'jpg', 'jpeg', 'png', 'gif', 'bmp', 'webp', 'heic', 'heif', 'raw', 'cr2', 'nef', 'arw',
    'dng', 'tif', 'tiff', 'svg', 'ico', 'avif', 'psd', 'ai',
    // 照相机/手机常见的原图格式，用户拍照存下来的多半是这些
    'orf', 'rw2', 'sr2', 'pef', 'raf',
    // 视频。`.ts` 不收：它同时是 TypeScript 的扩展名，开发目录里一堆 .ts
    // 配上 .js/.map 会被误判成视频。真正的 MPEG-TS 录像一般是 .mts/.m2ts。
    'mp4', 'mkv', 'avi', 'mov', 'wmv', 'flv', 'webm', 'm4v', 'mpg', 'mpeg', 'rmvb', '3gp',
    'mts', 'm2ts', 'vob', 'ogv', 'asf',
    // 办公文档
    'doc', 'docx', 'xls', 'xlsx', 'ppt', 'pptx', 'pdf', 'txt', 'md', 'rtf', 'csv',
    'odt', 'ods', 'odp', 'wps', 'et', 'dps',
    // 电子书：桌面那本 epub 就是要找的东西，别处还有 azw3 / mobi / fb2 等
    'epub', 'mobi', 'azw3', 'azw', 'fb2', 'lit', 'djvu', 'cbz', 'cbr',
    // 排版/导出类文档
    'tex', 'pages', 'numbers', 'key',
]);

/** 目录名里带这些词的就是攒下来的临时东西，不是用户自己整理的内容。 */
const CACHE_DIR_MARKERS = [
    'cache', 'caches', 'cached', 'gpucache', 'shadercache', 'code cache',
    'temp', 'tmp', 'logs', 'crashpad', 'cachestorage', 'thumbcache',
    '缩略图', '缓存',
];

/**
 * 缓存栏的体积门槛。
 *
 * 缓存是「攒出来的、删了会自己重建」的东西，通常都上几百 MB；盘根下十几 KB 的
 * `DumpStack.log.tmp`、几十 MB 的 `cache.db` 只是名字带 cache/tmp，其实是系统文件
 * 或数据库，放进缓存栏会让用户以为能随手删。所以小的不认。
 */
const CACHE_MIN_BYTES = 50 * 1024 * 1024;

/**
 * AppData 下这几个目录里放的是用户自己的东西，不是软件攒的缓存。
 *
 * 真实扫描里只碰到 `.minecraft`：游戏本体可以重下，存档重下不回来，
 * 把它摆在缓存栏等于告诉用户「删了没事」。
 */
const APPDATA_USER_CONTENT_SEGMENTS = ['.minecraft'];

/**
 * 「照片和文档」栏要求这类文件至少占一半体积。
 *
 * 后端给的 `top_extensions` 只是「体积最大的几类」，占比可能很低：
 * `AppData\Local\Packages` 里 .jpg 碰巧排第一，可它整体是 UWP 应用数据（.dll/.edb），
 * 只看排第一的扩展名就会被错当成相册。
 */
const MEDIA_DOMINANT_SHARE = 0.5;

/**
 * 程序本体占比达到这个比例，就不算「照片和文档」。
 *
 * 门槛比照片那一半更低（三成）：一个文件夹里三成是 exe/dll，基本可以断定它是个
 * 工具目录，剩下那七成很可能是它的资源和附带文档。
 */
const PROGRAM_DOMINANT_SHARE = 0.3;

/**
 * 单元里「用户自己的文档和照片」占多大比例。
 *
 * 【为什么不能只看第一名是谁】
 * 后端只给最占体积的三类扩展名。一个目录的冠军是 `.jpg`，可它可能只占两成，
 * 剩下八成是 `.dll` 和 `.dat` —— 那是个软件的素材包，不是相册。
 *
 * 【为什么要累加多个扩展名】
 * 一张相册目录里常常同时有 .jpg 和 .png，一段备份里 doc 和 pdf 混着。
 * 只看第一名会低估，把它们挡在照片栏外面。所以把落在白名单里的那几类
 * 体积加起来，看总和够不够一半。
 *
 * 代价是「后三名之外」的白名单类型（比如第四名的 .txt）不计入。这不会造成
 * 误判：漏算只会让比例偏低、更严格，不会把无关目录放进照片栏。
 */
function mediaShare(unit: DiskUnit): number {
    if (unit.size <= 0) return 0;
    let mediaBytes = 0;
    for (const [extension, bytes] of unit.top_extensions) {
        if (MEDIA_EXTENSIONS.has(extension.toLowerCase())) {
            mediaBytes += bytes;
        }
    }
    return mediaBytes / unit.size;
}

/** 可执行文件和动态库的扩展名。它们占大头就说明这是程序，不是资料。 */
const PROGRAM_EXTENSIONS = new Set([
    'exe', 'dll', 'so', 'dylib', 'sys', 'ocx', 'cpl', 'msi', 'msix', 'appx', 'jar', 'node',
]);

/**
 * 这个单元里「程序本体」占多大比例。
 *
 * 【为什么需要这条】
 * 桌面上那个 `guokaobm` 文件夹里有 exe + dll，加起来七成，它其实是个小工具。
 * 只看「文档照片占比够不够一半」的话，它会因为里面附带几张图和一份 doc 被算进
 * 「照片和文档」—— 用户去那栏找自己的文件，翻出来的却是个程序，反而更困惑。
 *
 * 判断用「程序占比 ≥ 程序一半以上」，宁可漏判成一个普通文件夹，也不要让它冒充资料。
 */
function programShare(unit: DiskUnit): number {
    if (unit.size <= 0) return 0;
    let programBytes = 0;
    for (const [extension, bytes] of unit.top_extensions) {
        if (PROGRAM_EXTENSIONS.has(extension.toLowerCase())) {
            programBytes += bytes;
        }
    }
    return programBytes / unit.size;
}

/**
 * 是不是软件自己的数据目录。
 *
 * `%LocalAppData%` 底下几乎都是程序运行时写的东西（数据库、缩略图、缓存），
 * 偶尔出现的图片也只是界面素材。这类目录该由「游戏和软件」「缓存」两栏认领，
 * 不该出现在让用户挑照片的栏里。
 */
function isUnderAppData(unit: DiskUnit): boolean {
    return unit.path.toLowerCase().includes('\\appdata\\');
}

/**
 * 用户自己整理资料的几个位置（`\Users\<名>\` 下一层）。
 *
 * 和后端 `PERSONAL_DATA_DIRS` 是同一份名单：那边决定「多大的才列出来」，
 * 这边决定「列出来之后放哪一栏」。两处不一致，用户就会遇到「扫描说有、翻不到」。
 */
const PERSONAL_DIR_NAMES = [
    'documents',
    'desktop',
    'downloads',
    'pictures',
    'videos',
    'music',
    'saved games',
    'onedrive',
];

/**
 * AppData 里的软件数据目录，绝大多数是程序自己攒的运行时数据。
 *
 * 【为什么不能只看目录名】
 * 名字带 cache/temp 的只是少数。真实扫一遍 C 盘就能看到，占地方的恰恰是
 * `AppData\Roaming\Tencent`、`AppData\Local\Microsoft` 这种 —— 名字里一个
 * cache 都没有，可里面装的是聊天图片、缩略图、安装包和解压出来的临时文件。
 * 只看名字就把它们全丢进「大文件」栏，用户会以为那是自己放的杂物。
 *
 * 【为什么只认 AppData，不认家目录下的点目录】
 * `.cargo`、`.rustup`、`.vscode` 同样不是用户整理的东西，但它们更像「装在家目录
 * 里的软件本体或工具链」，删了得重装，不是清一下就能自己长回来，归进缓存会误导。
 * AppData 才是 Windows 上约定俗成的程序数据区。
 */
function isAppDataCacheDir(unit: DiskUnit): boolean {
    if (unit.unit_kind !== 'userdata') return false;
    if (!isUnderAppData(unit)) return false;
    // 存档类目录删了就找不回来，不能顶着「缓存」的名义摆出来
    const segments = unit.path.toLowerCase().split('\\');
    return !APPDATA_USER_CONTENT_SEGMENTS.some((name) => segments.includes(name));
}

function looksLikeCache(unit: DiskUnit): boolean {
    // 散落在盘符根下的文件是用户自己放的东西，不是任何软件攒的缓存
    if (unit.unit_kind === 'loose_file') return false;
    if (unit.size < CACHE_MIN_BYTES) return false;
    if (isAppDataCacheDir(unit)) return true;
    const name = unit.name.toLowerCase();
    if (CACHE_DIR_MARKERS.some((marker) => name.includes(marker))) return true;
    // 路径里任意一层叫缓存也算：有的软件把缓存放在 data\Default\Cache 这种子目录里，
    // 单元根名字看不出来。
    const path = unit.path.toLowerCase();
    return CACHE_DIR_MARKERS.some((marker) => path.includes(`\\${marker}`));
}

/**
 * 一个单元该进哪一栏。
 *
 * 判定顺序是有意为之：软件和游戏的身份最确定（后端已经算好 unit_kind），
 * 先认掉；再看是不是缓存；最后看「里面主要是用户自己的文档和照片吗」。
 */
/**
 * 这个单元是不是躺在「我自己的文件夹」里（含直接放在它根下的散文件）。
 *
 * 只认 `\Users\<名>\<六个之一>\...` 这个形状。用在两处：
 *   - 盘符根散文件不参与照片栏；个人目录里的散文件（桌面那本 epub）要参与
 *   - 缓存判定里排除存档目录
 */
function isUnderPersonalDir(unit: DiskUnit): boolean {
    const segments = unit.path.toLowerCase().split('\\').filter(Boolean);
    if (segments.length < 4) return false;
    if (!segments[0].endsWith(':')) return false;
    if (segments[1] !== 'users') return false;
    return PERSONAL_DIR_NAMES.includes(segments[3]);
}

export function unitGroupOf(unit: DiskUnit): UnitGroupKey {
    // 联接单独一栏：它既不是能删的东西，也不是能搬的东西，
    // 和「游戏和软件」混在一起会让人以为那十几个 G 还在本盘。
    if (unit.unit_kind === 'link') return 'moved';
    if (unit.unit_kind === 'program' || unit.unit_kind === 'game') return 'app';
    if (looksLikeCache(unit)) return 'cache';
    // Office 打开文档时会留一个 `~$xxx.doc` 的锁文件，只有一百多字节。
    // 它扩展名是文档，但内容不是任何东西，摆进照片栏只会让人以为多了份资料。
    if (unit.name.startsWith('~$')) return 'large';
    // 盘符根下的散文件不参与照片栏：那里是用户随手放东西的地方，
    // `DumpStack.log`、`cache.db` 这类系统遗留会凭扩展名挤进去。
    //
    // 但**个人目录里的散文件要参与** —— 桌面上那本 epub、下载里那份 pdf
    // 正是用户要找的东西，把它们当「盘符根散文件」排除掉，用户就永远看不到。
    if (unit.unit_kind === 'loose_file' && !isUnderPersonalDir(unit)) return 'large';
    // 只认「主要装的是自己的文档和照片」。
    //
    // 【为什么不满足「程序占大头」这个前提】
    // 桌面上那个 guokaobm 里 exe+dll 占了七成，是个小工具；只看文档照片占比，
    // 它会因为附带几张图和一份 doc 混进照片栏。用户去那栏找自己的文件，
    // 翻出来一个程序，比找不到更让人困惑。
    if (programShare(unit) >= PROGRAM_DOMINANT_SHARE) return 'large';
    if (mediaShare(unit) >= MEDIA_DOMINANT_SHARE && !isUnderAppData(unit)) {
        return 'media';
    }
    return 'large';
}
