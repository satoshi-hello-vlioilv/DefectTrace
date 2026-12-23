//! 絵をクリップボードへ（Windows）。
//!
//! GPUI の書き方は「PNG」の形だけを置く。Office・メールは貼れるが、昔からの形（CF_DIB）しか読まないアプリには貼れないので、
//! 両方の形で置く。置けなければ false（呼ぶ側が GPUI の書き方で置き直す）。

/// PNG → CF_DIB（BITMAPINFOHEADER ＋ 下から上へ並ぶ 24bit の画素。行は 4 バイトにそろえる）。
pub fn dib_of(png: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(png).ok()?.to_rgb8();
    let (w, h) = img.dimensions();
    let stride = (w as usize * 3).div_ceil(4) * 4;
    let size = stride * h as usize;
    let mut out = Vec::with_capacity(40 + size);
    out.extend(40u32.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((h as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // BI_RGB
    out.extend((size as u32).to_le_bytes());
    out.extend([0u8; 16]); // 解像度・色の数（決めない）
    for y in (0..h).rev() {
        let row = out.len();
        for x in 0..w {
            let [r, g, b] = img.get_pixel(x, y).0;
            out.extend([b, g, r]);
        }
        out.resize(row + stride, 0);
    }
    Some(out)
}

#[cfg(windows)]
pub fn set_image(png: &[u8]) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_DIB: u32 = 8;
    let Some(dib) = dib_of(png) else { return false };
    // SAFETY: 開けた間だけ置き、必ず閉じる。渡した場所（HGLOBAL）は、置けたら OS の物になり、置けなければ自分で返す
    unsafe {
        let put = |format: u32, bytes: &[u8]| -> bool {
            let Ok(mem): Result<HGLOBAL, _> = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
            let at = GlobalLock(mem);
            if at.is_null() {
                let _ = GlobalFree(Some(mem));
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
            let _ = GlobalUnlock(mem);
            let ok = SetClipboardData(format, Some(HANDLE(mem.0))).is_ok();
            if !ok {
                let _ = GlobalFree(Some(mem));
            }
            ok
        };
        if OpenClipboard(None).is_err() {
            return false;
        }
        let ok = EmptyClipboard().is_ok() && {
            let a = put(RegisterClipboardFormatW(w!("PNG")), png);
            let b = put(CF_DIB, &dib);
            a || b
        };
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(not(windows))]
pub fn set_image(_: &[u8]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_is_bottom_up_and_padded() {
        let r = crate::thumb::Raster { w: 1, h: 2, ch: 3, px: vec![1, 2, 3, 4, 5, 6] };
        let d = dib_of(&crate::report::raster::png(&r).unwrap()).unwrap();
        assert_eq!((d.len(), d[0], d[4], d[8], d[14]), (40 + 8, 40, 1, 2, 24));
        assert_eq!(d[40..], [6, 5, 4, 0, 3, 2, 1, 0], "下の行から・青緑赤の順・行は 4 バイト");
        assert!(dib_of(b"not a picture").is_none());
    }
}
