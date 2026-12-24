//! 紙面（Doc の 1 ページ）を絵にする（画像のコピー・保存。貼り付け先は Word・Excel・メールなど）。
//!
//! 紙面は PDF・印刷と同じ物（layout.rs）で、描く先が画素なだけ。字は PDF と同じ字のファイルの輪郭を塗る。
//! 検査の画像は、1 画素を整数倍の四角にそのまま写す（ぼかさない。欠陥の濃さを変えない）。

use super::{rgb, Align, Doc, ImgRef, Item, ASCENT};
use crate::report::font::FontFile;
use crate::thumb::Raster;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, PremultipliedColorU8, Rect, Stroke, Transform};

/// 字の輪郭を tiny-skia の道にする。
struct Pen(PathBuilder);

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn paint(c: &str) -> Paint<'static> {
    let (r, g, b) = rgb(c);
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(r, g, b, 255));
    p.anti_alias = true;
    p
}

/// ページ page を 1 mm = scale 画素で描く（地は白）。
pub fn draw(doc: &Doc, page: usize, scale: f32, font: &FontFile, load: &dyn Fn(&ImgRef) -> Option<Raster>) -> Result<Raster, String> {
    let face = ttf_parser::Face::parse(&font.data, font.index).map_err(|e| e.to_string())?;
    let (w, h) = ((doc.paper.w * scale).round() as u32, (doc.paper.h * scale).round() as u32);
    let mut pm = Pixmap::new(w, h).ok_or("絵の大きさが正しくありません")?;
    pm.fill(Color::WHITE);
    let t = Transform::from_scale(scale, scale);
    for it in &doc.pages.get(page).ok_or("ページがありません")?.items {
        match it {
            Item::Rect { x, y, w, h, width, color, fill } => {
                let Some(r) = Rect::from_xywh(*x, *y, *w, *h) else { continue };
                if let Some(f) = fill {
                    pm.fill_rect(r, &paint(f), t, None);
                }
                if *width > 0.0 {
                    stroke(&mut pm, &PathBuilder::from_rect(r), *width, color, t);
                }
            }
            Item::Line { x1, y1, x2, y2, width, color } => {
                let mut b = PathBuilder::new();
                b.move_to(*x1, *y1);
                b.line_to(*x2, *y2);
                if let Some(p) = b.finish() {
                    stroke(&mut pm, &p, *width, color, t);
                }
            }
            Item::Text { x, y, w, size, text, bold, align, color } => {
                let k = size / face.units_per_em() as f32;
                let gid = |c: char| face.glyph_index(c).unwrap_or(ttf_parser::GlyphId(0));
                let adv = |c: char| face.glyph_hor_advance(gid(c)).unwrap_or(face.units_per_em()) as f32 * k;
                let tw: f32 = text.chars().map(adv).sum();
                // 枠に入らない（見積もりより実際の字が広い）ときは横に縮める（PDF と同じ）
                let (sx, tw) = if tw > *w && tw > 0.0 { (w / tw, *w) } else { (1.0, tw) };
                let mut cx = match align {
                    Align::Left => *x,
                    Align::Center => x + (w - tw) / 2.0,
                    Align::Right => x + w - tw,
                };
                for c in text.chars() {
                    let mut pen = Pen(PathBuilder::new());
                    face.outline_glyph(gid(c), &mut pen);
                    if let Some(p) = pen.0.finish() {
                        let at = Transform::from_row(k * sx, 0.0, 0.0, -k, cx, y + size * ASCENT).post_concat(t);
                        pm.fill_path(&p, &paint(color), FillRule::Winding, at, None);
                        if *bold {
                            stroke(&mut pm, &p, size * 0.035 / k, color, at);
                        }
                    }
                    cx += adv(c) * sx;
                }
            }
            Item::Polys { polys, color } => {
                let mut b = PathBuilder::new();
                for p in polys {
                    for (i, v) in p.iter().enumerate() {
                        if i == 0 {
                            b.move_to(v[0], v[1]);
                        } else {
                            b.line_to(v[0], v[1]);
                        }
                    }
                    b.close();
                }
                if let Some(p) = b.finish() {
                    pm.fill_path(&p, &paint(color), FillRule::Winding, t, None);
                }
            }
            Item::Image { x, y, w, h, src } => {
                let Some(r) = doc.images.get(*src).and_then(load) else { continue };
                let at = |v: f32| (v * scale).round() as i64;
                put(&mut pm, &r, at(*x), at(*y), at(*w), at(*h));
            }
        }
    }
    let px = pm.pixels().iter().flat_map(|p| [p.red(), p.green(), p.blue()]).collect();
    Ok(Raster { w: w as usize, h: h as usize, ch: 3, px })
}

fn stroke(pm: &mut Pixmap, p: &Path, width: f32, color: &str, t: Transform) {
    pm.stroke_path(p, &paint(color), &Stroke { width, ..Default::default() }, t, None);
}

/// 絵 r を (x, y) から w × h 画素に写す（最近傍）。
fn put(pm: &mut Pixmap, r: &Raster, x: i64, y: i64, w: i64, h: i64) {
    let (pw, ph) = (pm.width() as i64, pm.height() as i64);
    if r.w == 0 || r.h == 0 {
        return;
    }
    let px = pm.pixels_mut();
    for j in (0..h).filter(|j| (0..ph).contains(&(y + j))) {
        let sy = (j * r.h as i64 / h) as usize;
        for i in (0..w).filter(|i| (0..pw).contains(&(x + i))) {
            let s = (sy * r.w + (i * r.w as i64 / w) as usize) * r.ch;
            let c = if r.ch == 3 { [r.px[s], r.px[s + 1], r.px[s + 2]] } else { [r.px[s]; 3] };
            px[((y + j) * pw + x + i) as usize] = PremultipliedColorU8::from_rgba(c[0], c[1], c[2], 255).unwrap();
        }
    }
}

/// PNG のバイト。
pub fn png(r: &Raster) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let ct = if r.ch == 3 { image::ExtendedColorType::Rgb8 } else { image::ExtendedColorType::L8 };
    let mut out = vec![];
    image::codecs::png::PngEncoder::new(&mut out).write_image(&r.px, r.w as u32, r.h as u32, ct).map_err(|e| e.to_string())?;
    Ok(out)
}
