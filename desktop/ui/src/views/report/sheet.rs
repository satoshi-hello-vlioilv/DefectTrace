//! 見本: 紙面の JSON（POST /api/report/layout の答え。mm・左上が原点）を、そのまま縮めて描く。
//!
//! 紙面は中身（dt_core::report::layout）が 1 つだけ組み、PDF・印刷・見本が同じ物を描く。ここは mm を px に置き換えて並べるだけで、
//! 組み直さない（見本と紙がずれない）。字の下の線（ベースライン）は中身と同じく `y + size × ASCENT`: 字の枠を
//! 高さ size・行の高さ size で置くと、日本語の字体（上 0.88・下 0.12）ではその位置に下の線が来る
//! （中身の report::ASCENT。字の枠の上と高さだけを渡せば、見本でも同じ所に字が並ぶ）。

use super::{ReportWindow, Shot};
use crate::theme::{css_color, fs, pal, u};
use gpui::prelude::*;
use gpui::{canvas, div, point, px, rgb, AnyElement, Bounds, Context, Div, FontWeight, Hsla, ObjectFit, PathBuilder, Pixels, Window};
use serde::Deserialize;
use std::sync::Arc;

/// 見本の欄の内側の余白・ページの間・ページの上の札の高さ（px）
pub const PAD: f32 = 16.0;
pub const GAP: f32 = 16.0;
pub const LABEL_H: f32 = 22.0;
/// 縮小画像（/thumb）の大きさの目安。枠がこれより大きく描かれるときは原寸（/img）で描く（ぼやけないように）
pub const THUMB_PX: f32 = 260.0;

// ---------------------------------------------------------------- 紙面の JSON（中身の Doc と同じ形）
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Doc {
    pub paper: Paper,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub images: Vec<ImgRef>,
    #[serde(default)]
    pub pages: Vec<Page>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Paper {
    pub size: String,
    pub landscape: bool,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ImgRef {
    pub g: String,
    pub cab: String,
    pub name: String,
    #[serde(default)]
    pub px_w: u32,
    #[serde(default)]
    pub px_h: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Page {
    pub items: Vec<Item>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Item {
    Text {
        x: f32,
        y: f32,
        w: f32,
        size: f32,
        text: String,
        #[serde(default)]
        bold: bool,
        #[serde(default)]
        align: Align,
        #[serde(default)]
        color: String,
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        src: usize,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        #[serde(default)]
        color: String,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        width: f32,
        #[serde(default)]
        color: String,
        #[serde(default)]
        fill: Option<String>,
    },
    /// 同じ色で塗る図形の集まり（1 枚まとめの MAP の点）
    Polys {
        polys: Arc<Vec<Vec<[f32; 2]>>>,
        #[serde(default)]
        color: String,
    },
}

// ---------------------------------------------------------------- mm → px
/// 見本の見方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    /// 1 ページが欄に丸ごと入る大きさ（ページは横に並べ、入らなければ次の段へ）
    Page,
    /// 欄の幅いっぱい（ページは縦に並べて送る。字を読むとき）
    Width,
}

/// 1 mm を何 px で描くか。aw・ah: 見本の欄の幅・高さ（px。送りの棒の空きを除いた物）。
pub fn scale(paper_w: f32, paper_h: f32, aw: f32, ah: f32, zoom: Zoom) -> f32 {
    if paper_w <= 0.0 || paper_h <= 0.0 {
        return 1.0;
    }
    let by_w = (aw - 2.0 * PAD).max(40.0) / paper_w;
    match zoom {
        Zoom::Width => by_w,
        Zoom::Page => by_w.min((ah - 2.0 * PAD - LABEL_H).max(40.0) / paper_h),
    }
}

/// 枠（px。見本のページの左上から）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bx {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 四角（mm）を px に。
pub fn bx(x: f32, y: f32, w: f32, h: f32, s: f32) -> Bx {
    Bx { x: x * s, y: y * s, w: w * s, h: h * s }
}

/// 線の太さ（px）。細い線も 1 px は残す（縮めて消えないように）。
pub fn stroke(width: f32, s: f32) -> f32 {
    (width * s).max(1.0)
}

/// 線（mm）を、太さのある細い四角（px）に。紙面の線は横か縦だけ（斜めは長い方の向きの線として描く）。
pub fn line_box(x1: f32, y1: f32, x2: f32, y2: f32, width: f32, s: f32) -> Bx {
    let t = stroke(width, s);
    if (x2 - x1).abs() >= (y2 - y1).abs() {
        Bx { x: x1.min(x2) * s, y: (y1 + y2) / 2.0 * s - t / 2.0, w: (x2 - x1).abs() * s, h: t }
    } else {
        Bx { x: (x1 + x2) / 2.0 * s - t / 2.0, y: y1.min(y2) * s, w: t, h: (y2 - y1).abs() * s }
    }
}

/// ページの札（「2 / 3 ページ」）。
pub fn page_label(i: usize, n: usize) -> String {
    format!("{} / {n} ページ", i + 1)
}

/// 1 枚に per 画像で n 枚を並べたときのページの数（中身の layout と同じ数え方。0 枚でも 1 ページ）。
pub fn pages_of(n: usize, per: usize) -> usize {
    n.div_ceil(per.max(1)).max(1)
}

/// 何番目の画像が何ページ目か（0 から）。
pub fn page_of(i: usize, per: usize) -> usize {
    i / per.max(1)
}

/// 枠の幅（px）から、原寸（/img）で描くか。
pub fn wants_full(frame_w: f32) -> bool {
    frame_w > THUMB_PX
}

fn color_of(c: &str, or: u32) -> Hsla {
    css_color(c).unwrap_or_else(|| rgb(or).into())
}

fn place(d: Div, b: Bx) -> Div {
    d.absolute().left(px(b.x)).top(px(b.y)).w(px(b.w)).h(px(b.h))
}

// ---------------------------------------------------------------- 描く
/// 図形の集まりを塗る（1 つの物に頂点を持ちすぎないよう、まとまりに分ける）。
fn paint_polys(b: Bounds<Pixels>, polys: &[Vec<[f32; 2]>], color: Hsla, s: f32, window: &mut Window) {
    let at = |v: &[f32; 2]| point(b.origin.x + px(v[0] * s), b.origin.y + px(v[1] * s));
    for some in polys.chunks(1000) {
        let mut path = PathBuilder::fill();
        for p in some {
            path.add_polygon(&p.iter().map(at).collect::<Vec<_>>(), true);
        }
        if let Ok(p) = path.build() {
            window.paint_path(p, color);
        }
    }
}

impl ReportWindow {
    /// 1 ページを scale s（px/mm）で描く。
    pub(super) fn render_page(&mut self, doc: &Doc, i: usize, s: f32, cx: &mut Context<Self>) -> AnyElement {
        let (pw, ph) = (doc.paper.w * s, doc.paper.h * s);
        let mut kids: Vec<AnyElement> = vec![];
        for it in doc.pages.get(i).map(|p| p.items.as_slice()).unwrap_or(&[]) {
            let el = match it {
                Item::Text { x, y, w, size, text, bold, align, color } => {
                    let f = size * s;
                    let d = place(div(), bx(*x, *y, *w, *size, s))
                        .text_size(px(f))
                        .line_height(px(f))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_color(color_of(color, pal::TXT))
                        .when(*bold, |d| d.font_weight(FontWeight::BOLD));
                    let d = match align {
                        Align::Left => d,
                        Align::Center => d.text_center(),
                        Align::Right => d.text_right(),
                    };
                    d.child(text.clone()).into_any_element()
                }
                Item::Line { x1, y1, x2, y2, width, color } => {
                    place(div(), line_box(*x1, *y1, *x2, *y2, *width, s)).bg(color_of(color, pal::LINE)).into_any_element()
                }
                Item::Rect { x, y, w, h, width, color, fill } => {
                    let d = place(div(), bx(*x, *y, *w, *h, s));
                    let d = match fill.as_deref().and_then(css_color) {
                        Some(c) => d.bg(c),
                        None => d,
                    };
                    let d = if *width > 0.0 { d.border(px(stroke(*width, s))).border_color(color_of(color, pal::LINE)) } else { d };
                    d.into_any_element()
                }
                Item::Polys { polys, color } => {
                    let (polys, c) = (polys.clone(), color_of(color, pal::TXT));
                    canvas(|_, _, _| {}, move |b, _, window, _| paint_polys(b, &polys, c, s, window))
                        .absolute()
                        .size_full()
                        .into_any_element()
                }
                Item::Image { x, y, w, h, src } => {
                    let b = bx(*x, *y, *w, *h, s);
                    let shot = doc.images.get(*src).map(|r| self.picture(r, wants_full(b.w), cx)).unwrap_or(Shot::Failed);
                    let d = place(div(), b).overflow_hidden().bg(rgb(pal::SURFACE_4));
                    match shot {
                        Shot::Ready(img) => d.child(gpui::img(img).size_full().object_fit(ObjectFit::Contain)),
                        Shot::Loading => d,
                        Shot::Failed => d
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px((3.0 * s).clamp(8.0, fs::SM)))
                            .text_color(rgb(pal::SUB))
                            .child("画像を読めません"),
                    }
                    .into_any_element()
                }
            };
            kids.push(el);
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(u(4.))
            .child(
                div()
                    .h(px(LABEL_H - 4.0))
                    .flex()
                    .items_end()
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .child(page_label(i, doc.pages.len())),
            )
            .child(
                div()
                    .id(("rpPage", i))
                    .relative()
                    .flex_none()
                    .w(px(pw))
                    .h(px(ph))
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .shadow_md()
                    .overflow_hidden()
                    .children(kids),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dt_core::report::{Cell, ImgRef as CoreImg, Input, Opts, PaperSize};

    fn input(n: usize, per: usize, paper: PaperSize, landscape: bool) -> Input {
        let images: Vec<CoreImg> =
            (0..n).map(|i| CoreImg { g: "img".into(), cab: "0001".into(), name: format!("{i}.bmp"), px_w: 640, px_h: 480 }).collect();
        Input {
            opts: Opts { paper, landscape, per_page: per, ..Default::default() },
            lot: "2026_10_25_22_03_53".into(),
            head: vec![("設備".into(), "LS3".into())],
            cells: images.iter().map(|_| Cell { title: "欠陥No:1".into(), ..Default::default() }).collect(),
            images,
            made: "2026-10-25 22:03".into(),
            summary: None,
        }
    }

    /// 中身が書く紙面の JSON を、見本がそのまま読める（形の取り決めが崩れていない）。
    #[test]
    fn reads_the_layout_the_core_writes() {
        let doc = dt_core::report::layout(&input(5, 2, PaperSize::A4, false));
        let v = serde_json::to_value(&doc).unwrap();
        let d: Doc = serde_json::from_value(v).unwrap();
        assert_eq!((d.paper.w, d.paper.h, d.paper.size.as_str()), (210.0, 297.0, "A4"));
        assert_eq!(d.pages.len(), 3, "5 枚を 1 枚に 2 つ → 3 ページ");
        assert_eq!(d.pages.len(), pages_of(5, 2));
        assert_eq!(d.images.len(), 5);
        let imgs: Vec<usize> =
            d.pages[2].items.iter().filter_map(|it| if let Item::Image { src, .. } = it { Some(*src) } else { None }).collect();
        assert_eq!(imgs, vec![4], "最後のページは 5 枚目だけ");
        assert!(d.pages[0].items.iter().any(|it| matches!(it, Item::Text { bold: true, .. })));
        assert!(d.pages[0].items.iter().any(|it| matches!(it, Item::Line { .. })));
    }

    #[test]
    fn a3_landscape_is_wide() {
        let doc = dt_core::report::layout(&input(8, 8, PaperSize::A3, true));
        let d: Doc = serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
        assert_eq!((d.paper.w, d.paper.h, d.paper.landscape), (420.0, 297.0, true));
        assert_eq!(d.pages.len(), 1);
    }

    #[test]
    fn scale_fits_the_page_or_the_width() {
        // 幅 900・高さ 600 の欄に A4 縦: ページ全体なら高さで決まり、幅に合わせるなら幅で決まる
        let page = scale(210.0, 297.0, 900.0, 600.0, Zoom::Page);
        assert!((page - (600.0 - 2.0 * PAD - LABEL_H) / 297.0).abs() < 1e-4);
        assert!(297.0 * page + LABEL_H + 2.0 * PAD <= 600.0 + 1e-3, "1 ページが欄に丸ごと入る");
        let wide = scale(210.0, 297.0, 900.0, 600.0, Zoom::Width);
        assert!((wide - (900.0 - 2.0 * PAD) / 210.0).abs() < 1e-4);
        assert!(wide > page);
        // A3 横は幅で決まる（横長の欄でも、はみ出さない）
        let a3 = scale(420.0, 297.0, 900.0, 600.0, Zoom::Page);
        assert!(420.0 * a3 <= 900.0 - 2.0 * PAD + 1e-3);
        assert_eq!(scale(0.0, 297.0, 900.0, 600.0, Zoom::Page), 1.0, "壊れた紙面でも 0 で割らない");
    }

    #[test]
    fn mm_become_px() {
        assert_eq!(bx(10.0, 20.0, 30.0, 40.0, 2.0), Bx { x: 20.0, y: 40.0, w: 60.0, h: 80.0 });
        // 横の線: 太さの真ん中が線の位置
        let l = line_box(10.0, 50.0, 200.0, 50.0, 0.5, 4.0);
        assert_eq!(l, Bx { x: 40.0, y: 199.0, w: 760.0, h: 2.0 });
        // 縦の線（向きが逆でも同じ）
        let v = line_box(30.0, 100.0, 30.0, 20.0, 0.25, 4.0);
        assert_eq!(v, Bx { x: 119.5, y: 80.0, w: 1.0, h: 320.0 });
        assert_eq!(stroke(0.1, 2.0), 1.0, "細い線も 1 px は残す");
    }

    #[test]
    fn pages_are_counted_like_the_core() {
        assert_eq!(pages_of(0, 4), 1);
        assert_eq!(pages_of(4, 4), 1);
        assert_eq!(pages_of(5, 4), 2);
        assert_eq!(pages_of(8, 8), 1);
        assert_eq!(pages_of(3, 0), 3, "0 は 1 とみなす");
        assert_eq!((page_of(0, 4), page_of(3, 4), page_of(4, 4)), (0, 0, 1));
        assert_eq!(page_label(1, 3), "2 / 3 ページ");
        assert!(!wants_full(200.0) && wants_full(400.0));
    }
}
