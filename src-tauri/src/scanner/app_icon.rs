// ============================================================================
// 软件图标提取 —— 把 exe/ico 里的图标抠成 PNG
// ----------------------------------------------------------------------------
// 用户在卸载列表里认的是图标，不是文件夹名。「Microsoft」「Image-Line」这两个
// 名字放在一起，谁也说不清是哪个软件，但图标一眼就能认出来。
//
// 取图标的链路（都是系统自带 API，不读文件格式）：
//   ExtractIconExW → HICON
//   GetIconInfo    → hbmColor（32 位带 alpha 的位图）
//   GetDIBits      → BGRA 像素
// 然后自己编码成 PNG。不引 png crate 是为了守住「不新增依赖」——
// 一个 32×32 的图标只有 4KB，手写一个「不压缩的 PNG」完全够用，
// 而且不压缩意味着不需要实现 deflate，只需要 zlib 的外壳和校验和。
// ============================================================================

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use winapi::shared::minwindef::{DWORD, LPVOID, UINT};
use winapi::shared::windef::{HBITMAP, HGDIOBJ, HICON};
use winapi::um::shellapi::ExtractIconExW;
use winapi::um::wingdi::{
    DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use winapi::um::winuser::{DestroyIcon, GetDC, GetIconInfo, ReleaseDC, ICONINFO};

/// 图标最大边长。系统大图标一般是 32，高 DPI 下个别主题会给到 48；
/// 超过 128 说明拿到的东西不对劲（某些 dll 会返回怪尺寸），直接放弃。
const MAX_ICON_EDGE: i32 = 128;

/// 从一个 exe / ico / dll 里取图标，返回 `data:image/png;base64,...`。
///
/// 取不到就返回 None —— 图标只是让用户好认，缺了不该影响任何功能，
/// 所以这里所有失败路径都静默降级，由前端用通用图标兜底。
pub fn icon_data_url(source: &str) -> Option<String> {
    let rgba = read_icon_rgba(source)?;
    let (width, height) = rgba.0;
    let png = encode_png(width as u32, height as u32, &rgba.1);
    Some(format!("data:image/png;base64,{}", BASE64.encode(png)))
}

/// 取像素，返回 (宽, 高) 与 RGBA 数据。
fn read_icon_rgba(source: &str) -> Option<((i32, i32), Vec<u8>)> {
    let wide: Vec<u16> = OsStr::new(source)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut large: HICON = std::ptr::null_mut();
    let mut small: HICON = std::ptr::null_mut();
    // 返回值是「取到的图标个数」，0 表示这个路径里没有图标
    let count = unsafe { ExtractIconExW(wide.as_ptr(), 0, &mut large, &mut small, 1) };
    if count == 0 {
        return None;
    }
    let icon = if !large.is_null() { large } else { small };
    if icon.is_null() {
        return None;
    }

    let result = icon_to_rgba(icon);
    // 两个句柄都要还回去：large 和 small 可能是同一份的两倍引用，各自 Destroy 一次
    unsafe {
        if !large.is_null() {
            DestroyIcon(large);
        }
        if !small.is_null() {
            DestroyIcon(small);
        }
    }
    result
}

fn icon_to_rgba(icon: HICON) -> Option<((i32, i32), Vec<u8>)> {
    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(icon, &mut info) } == 0 {
        return None;
    }

    let pixels = unsafe { bitmap_to_rgba(info.hbmColor) };

    unsafe {
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor as HGDIOBJ);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask as HGDIOBJ);
        }
    }
    pixels
}

/// hbmColor 是设备相关位图，只有 GetDIBits 能把它读成像素。
unsafe fn bitmap_to_rgba(bitmap: HBITMAP) -> Option<((i32, i32), Vec<u8>)> {
    if bitmap.is_null() {
        return None;
    }
    let mut header: BITMAP = std::mem::zeroed();
    let got = GetObjectW(
        bitmap as HGDIOBJ,
        std::mem::size_of::<BITMAP>() as i32,
        &mut header as *mut _ as LPVOID,
    );
    if got == 0 {
        return None;
    }
    let width = header.bmWidth;
    let height = header.bmHeight;
    if !(1..=MAX_ICON_EDGE).contains(&width) || !(1..=MAX_ICON_EDGE).contains(&height) {
        return None;
    }

    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as DWORD;
    info.bmiHeader.biWidth = width;
    // 负数表示「自上而下」的行序，省掉一次上下翻转（图标行序没有约定）
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;

    let mut buffer = vec![0u8; (width * height * 4) as usize];
    let dc = GetDC(std::ptr::null_mut());
    if dc.is_null() {
        return None;
    }
    let lines = GetDIBits(
        dc,
        bitmap,
        0,
        height as UINT,
        buffer.as_mut_ptr() as LPVOID,
        &mut info,
        DIB_RGB_COLORS,
    );
    ReleaseDC(std::ptr::null_mut(), dc);
    if lines == 0 {
        return None;
    }

    // GetDIBits 给的是 BGRA；顺带处理「整幅 alpha 全 0」的老图标
    // —— 那些图标的透明区是假的，全设成不透明才不会显示成一片空白。
    let mut any_alpha = false;
    for pixel in buffer.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        if pixel[3] != 0 {
            any_alpha = true;
        }
    }
    if !any_alpha {
        for pixel in buffer.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }

    Some(((width, height), buffer))
}

// ---------------------------------------------------------------------------
// PNG 编码（不压缩）
// ---------------------------------------------------------------------------

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 位、RGBA、无压缩/过滤/隔行
    write_chunk(&mut out, b"IHDR", &ihdr);

    // 每行前面要加一个过滤类型字节；全 0 表示「这一行原样」
    let stride = (width * 4) as usize;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for row in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[row * stride..(row + 1) * stride]);
    }
    write_chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

/// zlib 外壳 + 不压缩（BTYPE=00）的 deflate 块。
///
/// 不压缩是刻意的：图标只有几 KB，压不压看不出区别，但省掉了实现
/// deflate 和 Huffman 的一大堆代码。
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    // CMF=0x78（deflate, 32K 窗口）, FLG=0x01 —— 两者拼起来要能被 31 整除
    let mut out = vec![0x78, 0x01];
    let mut rest = data;
    loop {
        let take = rest.len().min(0xffff);
        let (block, tail) = rest.split_at(take);
        // BFINAL 只有最后一块才置 1
        out.push(if tail.is_empty() { 1 } else { 0 });
        out.extend_from_slice(&(take as u16).to_le_bytes());
        out.extend_from_slice(&(!(take as u16)).to_le_bytes());
        out.extend_from_slice(block);
        rest = tail;
        if rest.is_empty() {
            break;
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            // 多项式 0xEDB88320，逐位算是为了不维护 256 项常量表
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_header_and_chunks_are_well_formed() {
        let rgba = vec![255u8; 2 * 2 * 4];
        let png = encode_png(2, 2, &rgba);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        // 头块长度固定 13、类型 IHDR
        assert_eq!(u32::from_be_bytes([png[8], png[9], png[10], png[11]]), 13);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn crc32_matches_known_value() {
        // "IEND" 的 CRC 是 PNG 规范里公示的值
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
    }

    #[test]
    fn zlib_stored_round_trips_length() {
        let data = vec![7u8; 1000];
        let packed = zlib_stored(&data);
        // 2 字节 zlib 头 + 5 字节块头 + 1000 字节数据 + 4 字节 adler
        assert_eq!(packed.len(), 2 + 5 + 1000 + 4);
        assert_eq!(packed[0], 0x78);
        assert_eq!(packed[1], 0x01);
        assert_eq!(packed[2], 1, "单块且是最后一块");
    }

    /// 真图标提取。默认 ignore —— 它依赖本机某个 exe 有图标，
    /// CI 或干净环境上可能没有，跑它只为了改编码器时能快速验一次。
    /// 用法：`cargo test --lib real_icon -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_icon_can_be_extracted_and_decoded() {
        let source = r"C:\Windows\System32\notepad.exe";
        let data_url = icon_data_url(source).expect("notepad.exe 应该带图标");
        assert!(data_url.starts_with("data:image/png;base64,"));
        let encoded = data_url.trim_start_matches("data:image/png;base64,");
        let bytes = BASE64.decode(encoded).expect("base64 要能解回来");
        // 写成文件交给外部解码器验，只在这条 ignore 测试里做
        std::fs::write("target/icon_probe.png", &bytes).expect("写探针文件");
        println!("png bytes = {}", bytes.len());
    }
}
