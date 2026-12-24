//! 紙面（Doc）を Windows の印刷で描く（GDI）。PDF と同じ紙面・同じ字（字の名前で CreateFontW）を使う。
//!
//! 置き場を中身（dt_core）にした理由: 紙面・字・画像の読み方が中身にあり、問い合わせの道（POST /api/report/print）も中身にある。
//! 窓（ui の exe）から要るのは印刷の小窓の持ち主の窓だけで、それは本文の hwnd で受け取れる（無ければ前にある窓）。
//! また、中身は Linux から Windows 向けに型を確かめられる（cargo clippy --target x86_64-pc-windows-msvc）。
//!
//! 流れ: 印刷の小窓（PrintDlgExW。印刷先・部数を選ぶ）→ 選んだ印刷先の DEVMODE に用紙と向きを書いて ResetDCW →
//! StartDocW → ページごとに StartPage・描く・EndPage → EndDoc。
//! 小窓は COM の部屋（STA）が要るので、別の糸で開く（呼ぶ側の糸の COM の決まりに左右されない）。
//! 座標: mm → 印刷先の画素（LOGPIXELS）。原点は紙の端ではなく刷れる所の端なので PHYSICALOFFSET を引く。
//! 印刷先が用紙を変えられなかった（A3 を選んだが A4 しか無い など）ときは、紙に入るよう全体を縮める。

use super::{rgb, Align, Doc, ImgRef, Item, ASCENT};
use crate::thumb::Raster;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GlobalFree, COLORREF, HGLOBAL, HWND, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn color(c: &str) -> COLORREF {
    let (r, g, b) = rgb(c);
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

/// mm → 印刷先の画素
struct Dev {
    sx: f32,
    sy: f32,
    ox: f32,
    oy: f32,
}

impl Dev {
    fn x(&self, mm: f32) -> i32 {
        (mm * self.sx - self.ox).round() as i32
    }
    fn y(&self, mm: f32) -> i32 {
        (mm * self.sy - self.oy).round() as i32
    }
    fn len(&self, mm: f32) -> i32 {
        ((mm * self.sx).round() as i32).max(1)
    }
}

/// 印刷する。家族（family）: 字の名前（PDF と同じ字）。owner: 印刷の小窓の持ち主（0 なら前にある窓）。
/// 答え: 刷った印刷先の名前。やめた（小窓で取り消した）なら None。
pub fn print(doc: &Doc, family: &str, owner: isize, load: &(dyn Fn(&ImgRef) -> Option<Raster> + Sync)) -> Result<Option<String>, String> {
    std::thread::scope(|s| {
        s.spawn(|| unsafe { run(doc, family, owner, load) }).join().unwrap_or_else(|_| Err("印刷の途中で止まりました".into()))
    })
}

unsafe fn run(doc: &Doc, family: &str, owner: isize, load: &dyn Fn(&ImgRef) -> Option<Raster>) -> Result<Option<String>, String> {
    let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
    let r = dialog_and_print(doc, family, owner, load);
    if com {
        CoUninitialize();
    }
    r
}

unsafe fn dialog_and_print(
    doc: &Doc,
    family: &str,
    owner: isize,
    load: &dyn Fn(&ImgRef) -> Option<Raster>,
) -> Result<Option<String>, String> {
    let owner = if owner != 0 { HWND(owner as *mut _) } else { GetForegroundWindow() };
    let mut pd = PRINTDLGEXW {
        lStructSize: std::mem::size_of::<PRINTDLGEXW>() as u32,
        hwndOwner: owner,
        Flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION | PD_NOCURRENTPAGE | PD_USEDEVMODECOPIESANDCOLLATE,
        nCopies: 1,
        nStartPage: START_PAGE_GENERAL,
        ..Default::default()
    };
    PrintDlgExW(&mut pd).map_err(|e| format!("印刷の小窓を開けません: {e}"))?;
    let free = |pd: &PRINTDLGEXW| {
        if !pd.hDC.is_invalid() {
            let _ = DeleteDC(pd.hDC);
        }
        for h in [pd.hDevMode, pd.hDevNames] {
            if !h.is_invalid() {
                let _ = GlobalFree(Some(h));
            }
        }
    };
    if pd.dwResultAction != PD_RESULT_PRINT || pd.hDC.is_invalid() {
        free(&pd);
        return Ok(None);
    }
    let printer = printer_name(pd.hDevNames);
    let r = draw_doc(pd.hDC, pd.hDevMode, doc, family, load);
    free(&pd);
    r.map(|_| Some(printer))
}

/// 選んだ印刷先の名前（DEVNAMES）。
unsafe fn printer_name(h: HGLOBAL) -> String {
    if h.is_invalid() {
        return String::new();
    }
    let p = GlobalLock(h) as *const u16;
    if p.is_null() {
        return String::new();
    }
    let dn = &*(p as *const DEVNAMES);
    let s = p.add(dn.wDeviceOffset as usize);
    let n = (0..).take_while(|&i| *s.add(i) != 0).count();
    let name = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
    let _ = GlobalUnlock(h);
    name
}

unsafe fn draw_doc(dc: HDC, devmode: HGLOBAL, doc: &Doc, family: &str, load: &dyn Fn(&ImgRef) -> Option<Raster>) -> Result<(), String> {
    // 用紙と向き（選んだ印刷先の DEVMODE に書く）
    if !devmode.is_invalid() {
        let dm = GlobalLock(devmode) as *mut DEVMODEW;
        if !dm.is_null() {
            (*dm).dmFields |= DM_ORIENTATION | DM_PAPERSIZE;
            (*dm).Anonymous1.Anonymous1.dmOrientation = if doc.paper.landscape { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT } as i16;
            (*dm).Anonymous1.Anonymous1.dmPaperSize = match doc.paper.size {
                super::PaperSize::A3 => DMPAPER_A3,
                super::PaperSize::A4 => DMPAPER_A4,
            } as i16;
            ResetDCW(dc, dm);
            let _ = GlobalUnlock(devmode);
        }
    }
    let cap = |i| GetDeviceCaps(Some(dc), i) as f32;
    let (dpx, dpy) = (cap(LOGPIXELSX) / 25.4, cap(LOGPIXELSY) / 25.4);
    // 紙に入らなければ縮める（印刷先が用紙を変えられなかった）
    let fit = (cap(PHYSICALWIDTH) / (doc.paper.w * dpx)).min(cap(PHYSICALHEIGHT) / (doc.paper.h * dpy)).min(1.0);
    let dev = Dev { sx: dpx * fit, sy: dpy * fit, ox: cap(PHYSICALOFFSETX), oy: cap(PHYSICALOFFSETY) };
    let name = wide(&doc.title);
    let di = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(name.as_ptr()), ..Default::default() };
    if StartDocW(dc, &di) <= 0 {
        return Err("印刷を始められません（印刷先を確かめてください）".into());
    }
    let face = wide(family);
    SetBkMode(dc, TRANSPARENT);
    SetStretchBltMode(dc, HALFTONE);
    let _ = SetBrushOrgEx(dc, 0, 0, None);
    for page in &doc.pages {
        if StartPage(dc) <= 0 {
            AbortDoc(dc);
            return Err("ページを始められません".into());
        }
        for it in &page.items {
            draw(dc, &dev, it, &face, doc, load);
        }
        if EndPage(dc) <= 0 {
            AbortDoc(dc);
            return Err("ページを送れません（印刷先を確かめてください）".into());
        }
    }
    EndDoc(dc);
    Ok(())
}

unsafe fn font(height: i32, width: i32, bold: bool, face: &[u16]) -> HFONT {
    CreateFontW(
        -height,
        width,
        0,
        0,
        if bold { FW_BOLD.0 } else { FW_NORMAL.0 } as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_TT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY,
        0,
        PCWSTR(face.as_ptr()),
    )
}

unsafe fn draw(dc: HDC, d: &Dev, it: &Item, face: &[u16], doc: &Doc, load: &dyn Fn(&ImgRef) -> Option<Raster>) {
    match it {
        Item::Text { x, y, w, size, text, bold, align, color: c } => {
            let s: Vec<u16> = text.encode_utf16().collect();
            let (h, box_w) = (d.len(*size), d.len(*w));
            let mut f = font(h, 0, *bold, face);
            let old = SelectObject(dc, f.into());
            let mut ext = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &s, &mut ext);
            // 枠に入らない（見積もりより実際の字が広い）ときは字の幅を縮める（PDF と同じ）
            if ext.cx > box_w {
                let mut tm = TEXTMETRICW::default();
                let _ = GetTextMetricsW(dc, &mut tm);
                let nw = ((tm.tmAveCharWidth as f32) * box_w as f32 / ext.cx as f32).floor().max(1.0) as i32;
                SelectObject(dc, old);
                let _ = DeleteObject(f.into());
                f = font(h, nw, *bold, face);
                SelectObject(dc, f.into());
            }
            SetTextColor(dc, color(c));
            let (ax, ta) = match align {
                Align::Left => (d.x(*x), TA_LEFT),
                Align::Center => (d.x(x + w / 2.0), TA_CENTER),
                Align::Right => (d.x(x + w), TA_RIGHT),
            };
            SetTextAlign(dc, ta | TA_BASELINE);
            let _ = TextOutW(dc, ax, d.y(y + size * ASCENT), &s);
            SelectObject(dc, old);
            let _ = DeleteObject(f.into());
        }
        Item::Line { x1, y1, x2, y2, width, color: c } => {
            let pen = CreatePen(PS_SOLID, d.len(*width), color(c));
            let old = SelectObject(dc, pen.into());
            let _ = MoveToEx(dc, d.x(*x1), d.y(*y1), None);
            let _ = LineTo(dc, d.x(*x2), d.y(*y2));
            SelectObject(dc, old);
            let _ = DeleteObject(pen.into());
        }
        Item::Rect { x, y, w, h, width, color: c, fill } => {
            let (l, t, r, b) = (d.x(*x), d.y(*y), d.x(x + w), d.y(y + h));
            if let Some(fl) = fill {
                let br = CreateSolidBrush(color(fl));
                FillRect(dc, &windows::Win32::Foundation::RECT { left: l, top: t, right: r, bottom: b }, br);
                let _ = DeleteObject(br.into());
            }
            if *width > 0.0 {
                let pen = CreatePen(PS_SOLID, d.len(*width), color(c));
                let old_p = SelectObject(dc, pen.into());
                let old_b = SelectObject(dc, GetStockObject(NULL_BRUSH));
                let _ = Rectangle(dc, l, t, r, b);
                SelectObject(dc, old_b);
                SelectObject(dc, old_p);
                let _ = DeleteObject(pen.into());
            }
        }
        Item::Polys { polys, color: c } => {
            let br = CreateSolidBrush(color(c));
            let old_b = SelectObject(dc, br.into());
            let old_p = SelectObject(dc, GetStockObject(NULL_PEN));
            for p in polys {
                let v: Vec<windows::Win32::Foundation::POINT> =
                    p.iter().map(|q| windows::Win32::Foundation::POINT { x: d.x(q[0]), y: d.y(q[1]) }).collect();
                let _ = Polygon(dc, &v);
            }
            SelectObject(dc, old_p);
            SelectObject(dc, old_b);
            let _ = DeleteObject(br.into());
        }
        Item::Image { x, y, w, h, src } => {
            let (l, t, r, b) = (d.x(*x), d.y(*y), d.x(x + w), d.y(y + h));
            match doc.images.get(*src).and_then(load) {
                Some(img) => image(dc, &img, l, t, r - l, b - t),
                // 読めない画像: × の枠（PDF と同じ）
                None => {
                    let pen = CreatePen(PS_SOLID, d.len(0.2), COLORREF(0x999999));
                    let old = SelectObject(dc, pen.into());
                    for (a, bb, c2, d2) in [(l, t, r, b), (r, t, l, b)] {
                        let _ = MoveToEx(dc, a, bb, None);
                        let _ = LineTo(dc, c2, d2);
                    }
                    SelectObject(dc, old);
                    let _ = DeleteObject(pen.into());
                }
            }
        }
    }
}

/// 画素を描く（灰色は 8 ビットのまま灰色の色表で、色は 24 ビット。上の行から: 高さを負に）。
unsafe fn image(dc: HDC, r: &Raster, x: i32, y: i32, w: i32, h: i32) {
    let bits = if r.ch == 1 { 8 } else { 24 };
    let stride = (r.w * bits / 8).div_ceil(4) * 4;
    let mut px = vec![0u8; stride * r.h];
    for row in 0..r.h {
        let src = &r.px[row * r.w * r.ch..(row + 1) * r.w * r.ch];
        let dst = &mut px[row * stride..row * stride + r.w * r.ch];
        if r.ch == 1 {
            dst.copy_from_slice(src);
        } else {
            for (d3, s3) in dst.as_chunks_mut::<3>().0.iter_mut().zip(src.as_chunks::<3>().0) {
                *d3 = [s3[2], s3[1], s3[0]];
            }
        }
    }
    // BITMAPINFO の後ろに色表（灰色の 256 色）を続ける
    let head = std::mem::size_of::<BITMAPINFOHEADER>();
    let mut bmi = vec![0u32; (head + 256 * 4).div_ceil(4)];
    let info = bmi.as_mut_ptr() as *mut BITMAPINFO;
    (*info).bmiHeader = BITMAPINFOHEADER {
        biSize: head as u32,
        biWidth: r.w as i32,
        biHeight: -(r.h as i32),
        biPlanes: 1,
        biBitCount: bits as u16,
        biCompression: BI_RGB.0,
        biClrUsed: if r.ch == 1 { 256 } else { 0 },
        ..Default::default()
    };
    if r.ch == 1 {
        let pal = (info as *mut u8).add(head) as *mut RGBQUAD;
        for i in 0..256 {
            *pal.add(i) = RGBQUAD { rgbBlue: i as u8, rgbGreen: i as u8, rgbRed: i as u8, rgbReserved: 0 };
        }
    }
    StretchDIBits(dc, x, y, w, h, 0, 0, r.w as i32, r.h as i32, Some(px.as_ptr() as *const _), info, DIB_RGB_COLORS, SRCCOPY);
}
