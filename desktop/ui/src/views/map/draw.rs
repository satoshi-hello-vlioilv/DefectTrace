//! MAP を描く（帯・軸・多量の範囲・転写とピッチの線・記号・選んだ欠陥の枠）と、指した欠陥を引く。
//!
//! 点は数万点あり得るので、要素を点ごとに作らず canvas に直接描く。丸と四角は四角形（角の丸み）で描き（重なるほど濃く見える）、
//! ほかの形は図形で描く。点が多いときは同じ色の図形を 1 つにまとめる（図形を作る手間を減らす）。
//! 指した欠陥は、描いた位置を升目に分けて持ち、近くの升目だけを調べる。

use super::data::{col, shape_of, MapData, Mark, Pt, Shape};
use crate::theme::{pal, ui_font};
use gpui::{
    fill, font, point, px, quad, rgb, rgba, size, App, Background, BorderStyle, Bounds, FontWeight, Hsla, PathBuilder, Pixels, Point,
    SharedString, TextAlign, TextRun, Window,
};
use std::collections::HashMap;
use std::sync::Arc;

/// 点が多いときに色ごとにまとめて描く図形（鍵: 色の番号と、塗りか線か）。
type Batch = HashMap<(u32, bool), (Hsla, PathBuilder)>;

/// 図の中の範囲（面・横・縦。拡大して見せる範囲では面を使わない）。
#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub side: String,
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
}

impl Win {
    pub fn has(&self, p: &Pt) -> bool {
        (self.x0..=self.x1).contains(&p.x) && (self.y0..=self.y1).contains(&p.y)
    }
}

/// 帯の並び・軸の範囲（版 4.14 の mapGeom）。
#[derive(Clone, Debug)]
pub struct Geom {
    pub sides: Vec<String>,
    /// 帯 1 本の幅
    pub lw: f32,
    pub top: f32,
    pub left: f32,
    pub gap: f32,
    /// 帯の高さ
    pub ph: f32,
    /// 帯の内側の余白（端の記号が枠で切れないよう、記号の半径より広く）
    pub pad: f32,
    /// 記号を面の広さに合わせて大きくする倍率（自動のときだけ）
    pub mk: f32,
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
    /// 全体の横の範囲・縦の終わり（拡大しても変わらない）
    fx: (f64, f64),
    fy: f64,
}

/// 縦軸の数の幅・横軸の数の段・面の名前の段。
const TOP: f32 = 16.0;
const LEFT: f32 = 46.0;
const BOT: f32 = 18.0;
const GAP: f32 = 8.0;

impl Geom {
    /// w×h の枠に、sides の帯を並べる。n_all: 全部の点の数（記号の大きさで余白を決める）。
    pub fn new(w: f32, h: f32, sides: Vec<String>, pts: &[Pt], len_m: f64, mark: &Mark, n_all: usize) -> Geom {
        let ph = h - TOP - BOT;
        let n = sides.len().max(1) as f32;
        let lw = (w - LEFT - GAP * (n - 1.0).max(0.0)) / n;
        let (mut x0, mut x1, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in pts {
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        x0 = x0.min(0.0);
        if x0 == x1 || !x1.is_finite() {
            x1 = x0 + 1.0;
        }
        let y1 = y1.max(len_m).max(1.0);
        // 右の欄の MAP の帯（およそ 150×300）を 1 として 1〜2.2 倍
        let mk = ((lw * ph) / (150.0 * 300.0)).max(0.0).sqrt().clamp(1.0, 2.2);
        let mut g = Geom { sides, lw, top: TOP, left: LEFT, gap: GAP, ph, pad: 5.0, mk, x0, x1, y0: 0.0, y1, fx: (x0, x1), fy: y1 };
        g.pad = (mark_px(mark, &g, n_all) / 2.0 + 2.0).ceil().max(5.0);
        g
    }
    /// 拡大して見せる範囲を当てる。
    pub fn zoomed(mut self, w: Option<&Win>) -> Geom {
        if let Some(w) = w {
            (self.x0, self.x1, self.y0, self.y1) = (w.x0, w.x1, w.y0, w.y1);
        }
        self
    }
    fn lane(&self, side: &str) -> Option<usize> {
        self.sides.iter().position(|s| s == side)
    }
    /// 横の位置（枠の左上から）。面が描く帯に無ければ None。
    pub fn sx(&self, x: f64, side: &str) -> Option<f32> {
        let l = self.lane(side)? as f32;
        Some(self.left + l * (self.lw + self.gap) + self.pad + ((x - self.x0) / (self.x1 - self.x0)) as f32 * (self.lw - self.pad * 2.0))
    }
    pub fn sy(&self, y: f64) -> f32 {
        self.top + self.pad + ((y - self.y0) / (self.y1 - self.y0)) as f32 * (self.ph - self.pad * 2.0)
    }
    /// 描く位置（面が無い・拡大の外なら None）。
    pub fn at(&self, p: &Pt) -> Option<(f32, f32)> {
        if !((self.x0..=self.x1).contains(&p.x) && (self.y0..=self.y1).contains(&p.y)) {
            return None;
        }
        Some((self.sx(p.x, &p.side)?, self.sy(p.y)))
    }
    /// 全体を出したときの範囲。
    pub fn full(&self) -> Win {
        Win { side: String::new(), x0: self.fx.0, x1: self.fx.1, y0: 0.0, y1: self.fy }
    }
    /// 枠の中の位置 → (面, 横, 縦)。帯の外は、近い帯の端の値にする。lane: その面の帯の中で読む。
    pub fn back(&self, x: f32, y: f32, lane: Option<&str>) -> Option<(String, f64, f64)> {
        let l = match lane {
            Some(s) => self.lane(s)?,
            None => (((x - self.left) / (self.lw + self.gap)).floor().max(0.0) as usize).min(self.sides.len().checked_sub(1)?),
        };
        let frac = |v: f32, from: f32, len: f32| ((v - from) / len.max(1.0)).clamp(0.0, 1.0) as f64;
        let fx = frac(x, self.left + l as f32 * (self.lw + self.gap) + self.pad, self.lw - self.pad * 2.0);
        let fy = frac(y, self.top + self.pad, self.ph - self.pad * 2.0);
        Some((self.sides[l].clone(), self.x0 + (self.x1 - self.x0) * fx, self.y0 + (self.y1 - self.y0) * fy))
    }
    /// 枠の中の位置を動かさずに k 倍に拡大した範囲（k < 1 で縮小。全体まで縮めば None）。
    pub fn zoom(&self, x: f32, y: f32, k: f64) -> Option<Win> {
        let (_, cx, cy) = self.back(x, y, None)?;
        let f = self.full();
        let span = |a: f64, b: f64, c: f64, fa: f64, fb: f64| {
            // 縮小しすぎない・細かくしすぎない（全体の 1/200 まで）
            let w = ((b - a) / k).clamp((fb - fa) / 200.0, fb - fa);
            let a2 = (c - (c - a) / (b - a) * w).clamp(fa, fb - w);
            (a2, a2 + w)
        };
        let (x0, x1) = span(self.x0, self.x1, cx, f.x0, f.x1);
        let (y0, y1) = span(self.y0, self.y1, cy, f.y0, f.y1);
        let whole = (x1 - x0) > (f.x1 - f.x0) * 0.995 && (y1 - y0) > (f.y1 - f.y0) * 0.995;
        (!whole).then(|| Win { side: String::new(), x0, x1, y0, y1 })
    }
    /// 枠の中で dx・dy だけ引いて動かした範囲。
    pub fn pan(&self, from: &Win, dx: f32, dy: f32) -> Win {
        let f = self.full();
        let go = |a: f64, b: f64, d: f32, len: f32, fa: f64, fb: f64| {
            let a2 = (a - d as f64 / len.max(1.0) as f64 * (b - a)).clamp(fa, fb - (b - a));
            (a2, a2 + (b - a))
        };
        let (x0, x1) = go(from.x0, from.x1, dx, self.lw - self.pad * 2.0, f.x0, f.x1);
        let (y0, y1) = go(from.y0, from.y1, dy, self.ph - self.pad * 2.0, f.y0, f.y1);
        Win { side: String::new(), x0, x1, y0, y1 }
    }
    /// 範囲を描く四角（枠の左上から。見えている所だけ。見えなければ None）。
    pub fn rect(&self, w: &Win) -> Option<(f32, f32, f32, f32)> {
        let (x0, x1) = (w.x0.max(self.x0), w.x1.min(self.x1));
        let (y0, y1) = (w.y0.max(self.y0), w.y1.min(self.y1));
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let (a, b) = (self.sx(x0, &w.side)?, self.sx(x1, &w.side)?);
        Some((a, self.sy(y0), b, self.sy(y1)))
    }
}

/// 描く記号の大きさ（px）。自動なら面の広さに合わせて大きくする（手で決めた大きさは、つまみに出ている px のまま）。
pub fn mark_px(mark: &Mark, g: &Geom, n: usize) -> f32 {
    mark.look_of(n).0 * if mark.auto { g.mk } else { 1.0 }
}

/// 描いた点の位置（指した欠陥を引く）。枠の大きさが変わるたびに作り直す。
#[derive(Default)]
pub struct HitIndex {
    pub bounds: Option<Bounds<Pixels>>,
    /// 描いたときの図の割り付け（指した所を値に戻す）
    pub geom: Option<Geom>,
    /// points の位置と描いた位置
    pts: Vec<(usize, f32, f32)>,
    cells: HashMap<(i32, i32), Vec<u32>>,
    /// 当たる距離（記号が大きいときは、記号の端でも当たる）
    reach: f32,
}

const CELL: f32 = 16.0;

impl HitIndex {
    pub fn build(bounds: Bounds<Pixels>, pts: Vec<(usize, f32, f32)>, reach: f32) -> HitIndex {
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (k, &(_, x, y)) in pts.iter().enumerate() {
            cells.entry(((x / CELL).floor() as i32, (y / CELL).floor() as i32)).or_default().push(k as u32);
        }
        HitIndex { bounds: Some(bounds), geom: None, pts, cells, reach }
    }
    /// 窓の位置 → 枠の中の位置（図の割り付けと一緒に）。
    pub fn inside(&self, pos: Point<Pixels>) -> Option<(&Geom, f32, f32)> {
        let b = self.bounds?;
        Some((self.geom.as_ref()?, f32::from(pos.x - b.origin.x), f32::from(pos.y - b.origin.y)))
    }
    /// 描いた点の全部（points の位置と、枠の中の位置）。
    pub fn spots(&self) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        self.pts.iter().copied()
    }
    /// 点（points の位置 k）を描いた、窓の上の位置。
    pub fn pos_of(&self, k: usize) -> Option<Point<Pixels>> {
        let b = self.bounds?;
        self.pts.iter().find(|p| p.0 == k).map(|&(_, x, y)| point(b.origin.x + px(x), b.origin.y + px(y)))
    }
    /// 窓の位置 pos にいちばん近い点（points の位置と、窓の上の描いた位置）。近くに無ければ None。
    pub fn hit(&self, pos: Point<Pixels>) -> Option<(usize, Point<Pixels>)> {
        let b = self.bounds?;
        let (mx, my) = (f32::from(pos.x - b.origin.x), f32::from(pos.y - b.origin.y));
        let r = (self.reach / CELL).ceil() as i32;
        let (cx, cy) = ((mx / CELL).floor() as i32, (my / CELL).floor() as i32);
        let mut best: Option<(f32, usize)> = None;
        for i in cx - r..=cx + r {
            for j in cy - r..=cy + r {
                for &k in self.cells.get(&(i, j)).map(Vec::as_slice).unwrap_or(&[]) {
                    let (_, x, y) = self.pts[k as usize];
                    let d = (x - mx).powi(2) + (y - my).powi(2);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, k as usize));
                    }
                }
            }
        }
        let (d, k) = best?;
        if d >= self.reach * self.reach {
            return None;
        }
        let (pi, x, y) = self.pts[k];
        Some((pi, point(b.origin.x + px(x), b.origin.y + px(y))))
    }
}

/// 描く物（描く前に画面の糸で集める。canvas の中では状態を読まない）。
pub struct Scene {
    pub data: Arc<MapData>,
    /// 描く点（data.points の位置。小さい順）
    pub visible: Arc<Vec<usize>>,
    pub sides: Vec<String>,
    pub mark: Mark,
    /// 面の名前と色
    pub side_style: HashMap<String, (String, Hsla)>,
    /// 分類の色と記号
    pub kinds: HashMap<String, (Hsla, String)>,
    /// 線（転写候補の淡い線・選んだ組の線）: 両端の番号 i
    pub soft_lines: Vec<(i64, i64)>,
    pub sel_line: Option<(i64, i64)>,
    /// ピッチの並び（番号 i の列）と、選んだ並び・選んだ欠陥
    pub chains: Vec<Vec<i64>>,
    pub sel_chain: Option<(Vec<i64>, Option<i64>)>,
    /// 枠で示す欠陥（選んでいる画像〈青〉・選んだ転写候補〈橙〉）
    pub box_blue: Option<usize>,
    pub box_orange: Vec<i64>,
    /// 指している点（輪を描く）
    pub hover: Option<usize>,
    /// 拡大して見せる範囲（None なら全体）
    pub zoom: Option<Win>,
    /// 囲んだ範囲（絞っている範囲・囲んでいる途中の範囲）
    pub region: Option<Win>,
}

pub fn text(window: &mut Window, cx: &mut App, s: &str, at: Point<Pixels>, color: Hsla, bold: bool, align: TextAlign) {
    let mut f = font(ui_font());
    if bold {
        f.weight = FontWeight::BOLD;
    }
    let run = TextRun { len: s.len(), font: f, color, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(SharedString::from(s.to_string()), px(12.), &[run], None);
    let w = line.width();
    let x = match align {
        TextAlign::Left => at.x,
        TextAlign::Center => at.x - w / 2.,
        TextAlign::Right => at.x - w,
    };
    // at の y は字の下の線（canvas の fillText と同じ）。行の高さ 14 のうち、下の線はおよそ 11
    let _ = line.paint(point(x, at.y - px(11.)), px(14.), TextAlign::Left, None, window, cx);
}

fn stroke_rect(window: &mut Window, b: Bounds<Pixels>, w: f32, color: Hsla) {
    window.paint_quad(quad(b, px(0.), gpui::transparent_black(), px(w), color, BorderStyle::Solid));
}

fn sq(x: f32, y: f32, h: f32, o: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(point(o.x + px(x - h), o.y + px(y - h)), size(px(h * 2.), px(h * 2.)))
}

/// 図形（三角・ひし形・星）の頂点。
fn polygon(kind: Shape, x: f32, y: f32, r: f32) -> Vec<(f32, f32)> {
    match kind {
        Shape::Tri | Shape::TriDown => {
            let d = if kind == Shape::Tri { 1.0 } else { -1.0 };
            vec![(x, y - r * 1.15 * d), (x + r, y + r * 0.85 * d), (x - r, y + r * 0.85 * d)]
        }
        Shape::Diamond => vec![(x, y - r * 1.2), (x + r, y), (x, y + r * 1.2), (x - r, y)],
        _ => (0..10)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let q = if i % 2 == 1 { r * 0.5 } else { r * 1.25 };
                (x + q * a.cos(), y + q * a.sin())
            })
            .collect(),
    }
}

fn add_poly(b: &mut PathBuilder, pts: &[(f32, f32)], o: Point<Pixels>) {
    let v: Vec<Point<Pixels>> = pts.iter().map(|&(x, y)| point(o.x + px(x), o.y + px(y))).collect();
    b.add_polygon(&v, true);
}

/// 1 つの記号を描く（丸・四角は四角形、ほかは図形）。batch があれば図形をそこへ足す（点が多いとき）。
#[allow(clippy::too_many_arguments)]
pub fn paint_mark(
    window: &mut Window,
    kind: Shape,
    x: f32,
    y: f32,
    r: f32,
    color: Hsla,
    alpha: f32,
    look: &str,
    line_w: f32,
    o: Point<Pixels>,
    batch: Option<&mut Batch>,
) {
    let fillc = color.opacity(alpha);
    let linec = color.opacity((alpha * 2.0).min(1.0));
    let (do_fill, do_line) = (look != "line", look != "fill");
    match kind {
        Shape::Circle | Shape::Square => {
            let h = if kind == Shape::Square { r * 0.9 } else { r };
            let radius = if kind == Shape::Circle { px(h) } else { px(0.) };
            let bg: Background = if do_fill { fillc.into() } else { gpui::transparent_black().into() };
            let bw = if do_line { px(line_w) } else { px(0.) };
            window.paint_quad(quad(sq(x, y, h, o), radius, bg, bw, linec, BorderStyle::Solid));
        }
        _ => {
            let poly = polygon(kind, x, y, r);
            match batch {
                Some(batch) => {
                    // 同じ色・同じ濃さの図形を 1 つにまとめる（鍵: 色の値と、輪郭か）
                    let key = |c: Hsla| {
                        let r = c.to_rgb();
                        ((r.r * 255.0) as u32) << 24 | ((r.g * 255.0) as u32) << 16 | ((r.b * 255.0) as u32) << 8 | (r.a * 255.0) as u32
                    };
                    if do_fill {
                        let e = batch.entry((key(fillc), false)).or_insert_with(|| (fillc, PathBuilder::fill()));
                        add_poly(&mut e.1, &poly, o);
                    }
                    if do_line {
                        let e = batch.entry((key(linec), true)).or_insert_with(|| (linec, PathBuilder::stroke(px(line_w))));
                        add_poly(&mut e.1, &poly, o);
                    }
                }
                None => {
                    if do_fill {
                        let mut b = PathBuilder::fill();
                        add_poly(&mut b, &poly, o);
                        if let Ok(p) = b.build() {
                            window.paint_path(p, fillc);
                        }
                    }
                    if do_line {
                        let mut b = PathBuilder::stroke(px(line_w));
                        add_poly(&mut b, &poly, o);
                        if let Ok(p) = b.build() {
                            window.paint_path(p, linec);
                        }
                    }
                }
            }
        }
    }
}

/// 点をこの数より多く描くときは、図形を色ごとにまとめる。
const BATCH_OVER: usize = 2000;

fn frame(bounds: Bounds<Pixels>, window: &mut Window) {
    window.paint_quad(fill(bounds, rgb(col::MAP_BG)).corner_radii(px(4.)).border_widths(px(1.)).border_color(rgb(pal::LINE2)));
}

/// 描く物が無いときの MAP（地と枠だけ）。
pub fn paint_empty(bounds: Bounds<Pixels>, window: &mut Window) {
    frame(bounds, window);
}

/// MAP を描く（版 4.14 の drawMapOn）。→ 指した欠陥を引くための位置
pub fn paint(bounds: Bounds<Pixels>, s: &Scene, window: &mut Window, cx: &mut App) -> HitIndex {
    let o = bounds.origin;
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    frame(bounds, window);
    let d = &s.data;
    if d.points.is_empty() || w < 40.0 || h < 40.0 {
        return HitIndex::default();
    }
    let n_all = d.points.len();
    let g = Geom::new(w, h, s.sides.clone(), &d.points, d.len_m, &s.mark, n_all).zoomed(s.zoom.as_ref());
    let sub: Hsla = rgb(pal::SUB).into();
    let at = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
    // 帯（面ごと）: 地・面の色の枠・名前・横軸の数（帯の左端・真ん中・右端。帯が狭いときは両端だけ）
    for (i, side) in g.sides.iter().enumerate() {
        let x = g.left + i as f32 * (g.lw + g.gap);
        let (name, color) = s.side_style.get(side).cloned().unwrap_or_else(|| (side.clone(), rgb(col::SIDE).into()));
        let lane = Bounds::new(at(x, g.top), size(px(g.lw), px(g.ph)));
        window.paint_quad(fill(lane, rgba(col::LANE)));
        stroke_rect(window, lane, 1.5, color);
        text(window, cx, &name, at(x + 2.0, 12.0), color, true, TextAlign::Left);
        let ticks: &[f64] = if g.lw >= 140.0 { &[0.0, 0.5, 1.0] } else { &[0.0, 1.0] };
        for &f in ticks {
            let v = g.x0 + (g.x1 - g.x0) * f;
            let label = if v.abs() >= 100.0 { format!("{}", v.round()) } else { format!("{v:.1}") };
            let (align, dx) = if f == 0.0 {
                (TextAlign::Left, -5.0)
            } else if f == 1.0 {
                (TextAlign::Right, 5.0)
            } else {
                (TextAlign::Center, 0.0)
            };
            let sx = g.sx(v, side).unwrap_or(x);
            text(window, cx, &label, at(sx + dx, g.top + g.ph + 13.0), sub, false, align);
        }
    }
    // 縦軸の数（右寄せで帯の左に）
    for k in 0..=4 {
        let v = g.y0 + (g.y1 - g.y0) * k as f64 / 4.0;
        let y = g.top + g.pad + (g.ph - g.pad * 2.0) * k as f32 / 4.0;
        let label = if v >= 100.0 { format!("{}", v.round()) } else { format!("{v:.1}") };
        text(window, cx, &label, at(g.left - 5.0, y + 4.0), sub, false, TextAlign::Right);
    }
    let pos_of = |i: i64| -> Option<(f32, f32)> {
        let k = *d.by_i.get(&i)?;
        s.visible.binary_search(&k).ok()?;
        g.at(&d.points[k])
    };
    let line = |window: &mut Window, ids: &[(i64, i64)], color: Hsla, w: f32| {
        let mut b = PathBuilder::stroke(px(w));
        let mut any = false;
        for &(a, c) in ids {
            if let (Some(pa), Some(pc)) = (pos_of(a), pos_of(c)) {
                b.move_to(at(pa.0, pa.1));
                b.line_to(at(pc.0, pc.1));
                any = true;
            }
        }
        if any {
            if let Ok(p) = b.build() {
                window.paint_path(p, color);
            }
        }
    };
    let polyline = |window: &mut Window, chains: &[Vec<i64>], color: Hsla, w: f32| {
        let mut b = PathBuilder::stroke(px(w));
        let mut any = false;
        for ch in chains {
            let ps: Vec<(f32, f32)> = ch.iter().filter_map(|&i| pos_of(i)).collect();
            for (k, p) in ps.iter().enumerate() {
                if k == 0 {
                    b.move_to(at(p.0, p.1));
                } else {
                    b.line_to(at(p.0, p.1));
                    any = true;
                }
            }
        }
        if any {
            if let Ok(p) = b.build() {
                window.paint_path(p, color);
            }
        }
    };
    // 転写候補の線（表 ↔ 裏）
    if g.sides.len() > 1 {
        line(window, &s.soft_lines, rgba(col::PAIR_SOFT).into(), 1.0);
        if let Some(l) = s.sel_line {
            line(window, &[l], rgb(col::PAIR).into(), 2.5);
        }
    }
    // 多量（処理落ち）の範囲
    if !d.bands.is_empty() {
        let span = (g.ph - g.pad * 2.0) / ((g.y1 - g.y0) as f32).max(1e-9);
        for b in &d.bands {
            if b.y > g.y1 || b.y + b.len < g.y0 {
                continue;
            }
            let (Some(x1), Some(x2)) = (g.sx(b.xa, &b.side), g.sx(b.xb, &b.side)) else { continue };
            // 描く先の枠の外へ出さない（canvas の外は描かれなかった版 4.14 と同じ見え方に）。拡大しているときは、隣の帯にも出さない
            let (lo, hi) = match (&s.zoom, g.lane(&b.side)) {
                (Some(_), Some(l)) => (g.left + l as f32 * (g.lw + g.gap), g.left + l as f32 * (g.lw + g.gap) + g.lw),
                _ => (0.0, w),
            };
            let (x1, x2) = (x1.clamp(lo, hi), x2.clamp(lo, hi));
            let yy = g.sy(b.y.max(g.y0));
            let len = (b.y + b.len).min(g.y1) - b.y.max(g.y0);
            let r = Bounds::new(at(x1.min(x2), yy - 1.0), size(px((x2 - x1).abs().max(2.0)), px((len as f32 * span).max(2.0))));
            window.paint_quad(fill(r, rgba(col::BAND)));
        }
    }
    polyline(window, &s.chains, rgba(col::PITCH_SOFT).into(), 1.0);
    // 囲んだ範囲（地を淡い青に。欠陥の色を変えないよう、記号より下に）
    let region = s.region.as_ref().and_then(|r| g.rect(r));
    if let Some((x0, y0, x1, y1)) = region {
        window.paint_quad(fill(Bounds::new(at(x0, y0), size(px(x1 - x0), px(y1 - y0))), rgba(col::REGION)));
    }
    // 記号（自動の大きさは、いま見えている数で決める。拡大すると大きくなる）
    let n = match &s.zoom {
        Some(z) => s.visible.iter().filter(|&&k| z.has(&d.points[k])).count(),
        None => s.visible.len(),
    };
    let (size0, alpha) = s.mark.look_of(n);
    let msize = size0 * if s.mark.auto { g.mk } else { 1.0 };
    let r = (msize / 2.0).max(0.5);
    let mut hits = Vec::with_capacity(n);
    if s.mark.density {
        // 重なりの数で地を塗る（4px の升目ごとに数え、対数で濃さに）
        let mut cnt: HashMap<(i32, i32), u32> = HashMap::new();
        for &k in s.visible.iter() {
            if let Some((x, y)) = g.at(&d.points[k]) {
                *cnt.entry(((x / 4.0).floor() as i32, (y / 4.0).floor() as i32)).or_default() += 1;
            }
        }
        let max = cnt.values().copied().max().unwrap_or(1).max(1) as f32;
        for ((i, j), v) in cnt {
            let a = 0.12 + 0.78 * (v as f32).ln_1p() / max.ln_1p();
            let c: Hsla = rgb(col::DENSITY).into();
            window.paint_quad(fill(Bounds::new(at(i as f32 * 4.0, j as f32 * 4.0), size(px(4.), px(4.))), c.opacity(a)));
        }
    }
    let line_w = if msize >= 8.0 { 1.2 } else { 1.0 };
    let grey: Hsla = rgb(col::NOIMG).into();
    let mut batch: Batch = HashMap::new();
    let batching = n > BATCH_OVER;
    for &k in s.visible.iter() {
        let p = &d.points[k];
        let Some((x, y)) = g.at(p) else { continue };
        hits.push((k, x, y));
        let (kc, km) = s.kinds.get(&p.kind).cloned().unwrap_or_else(|| (rgb(0x333333).into(), "●".into()));
        let color = if p.img.is_some() { kc } else { grey };
        let a = alpha * if p.img.is_some() { 1.0 } else { 0.7 };
        if r <= 1.0 {
            // 2px 以下は四角 1 つ（形も輪郭も描けない）
            window.paint_quad(fill(sq(x, y, r, o), color.opacity(a)));
            continue;
        }
        let shape = if s.mark.shape == "dot" { Shape::Circle } else { shape_of(&km) };
        paint_mark(window, shape, x, y, r, color, a, &s.mark.look, line_w, o, batching.then_some(&mut batch));
    }
    for (_, (c, b)) in batch {
        if let Ok(p) = b.build() {
            window.paint_path(p, c);
        }
    }
    // 選んでいる欠陥の枠
    let hs = (msize * 0.65).max(7.0);
    let acc: Hsla = rgb(pal::ACC).into();
    let orange: Hsla = rgb(col::PAIR).into();
    if let Some(k) = s.box_blue.filter(|k| s.visible.binary_search(k).is_ok()) {
        if let Some((x, y)) = g.at(&d.points[k]) {
            stroke_rect(window, sq(x, y, hs, o), 2.0, acc);
        }
    }
    for &i in &s.box_orange {
        if let Some((x, y)) = pos_of(i) {
            stroke_rect(window, sq(x, y, hs, o), 2.0, orange);
        }
    }
    if let Some((ch, cur)) = &s.sel_chain {
        polyline(window, std::slice::from_ref(ch), rgb(col::PITCH).into(), 2.0);
        let purple: Hsla = rgb(col::PITCH).into();
        for &i in ch {
            if let Some((x, y)) = pos_of(i) {
                stroke_rect(window, sq(x, y, hs, o), 2.0, purple);
            }
        }
        if let Some((x, y)) = cur.and_then(pos_of) {
            stroke_rect(window, sq(x, y, hs + 2.0, o), 3.0, orange);
        }
    }
    if let Some((x0, y0, x1, y1)) = region {
        let b = Bounds::new(at(x0, y0), size(px(x1 - x0), px(y1 - y0)));
        window.paint_quad(quad(b, px(0.), gpui::transparent_black(), px(1.5), acc, BorderStyle::Dashed));
    }
    // 指している欠陥の輪（白い縁どりの青い輪）
    if let Some((x, y)) = s.hover.and_then(|k| g.at(&d.points[k])) {
        let white: Hsla = rgb(pal::PANE).into();
        window.paint_quad(quad(sq(x, y, 13.0, o), px(13.), gpui::transparent_black(), px(2.), white, BorderStyle::Solid));
        window.paint_quad(quad(sq(x, y, 11.0, o), px(11.), gpui::transparent_black(), px(2.), acc, BorderStyle::Solid));
    }
    let reach = mark_px(&s.mark, &g, n_all).max(12.0);
    let mut idx = HitIndex::build(bounds, hits, reach);
    idx.geom = Some(g);
    idx
}

/// 凡例の見本（図と同じ形・色の小さな図形。11px）。
pub fn paint_icon(bounds: Bounds<Pixels>, shape: Shape, color: Hsla, window: &mut Window) {
    let c = bounds.center();
    let r = f32::from(bounds.size.width) * 9.0 / 28.0;
    paint_mark(window, shape, f32::from(c.x), f32::from(c.y), r, color, 1.0, "fill", 1.0, point(px(0.), px(0.)), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f64, y: f64, side: &str, i: i64) -> Pt {
        Pt { x, y, side: side.into(), kind: "1".into(), img: None, no: String::new(), i }
    }

    #[test]
    fn lanes_split_the_width_and_axes_start_at_zero() {
        let pts = vec![pt(10.0, 100.0, "1", 0), pt(1600.0, 3000.0, "2", 1)];
        let g = Geom::new(400.0, 300.0, vec!["1".into(), "2".into()], &pts, 3021.5, &Mark::default(), 2);
        assert_eq!(g.lw, (400.0 - 46.0 - 8.0) / 2.0);
        assert_eq!((g.x0, g.x1, g.y0, g.y1), (0.0, 1600.0, 0.0, 3021.5));
        // 帯の左端と右端（余白の内側）
        assert!((g.sx(0.0, "1").unwrap() - (46.0 + g.pad)).abs() < 1e-3);
        assert!((g.sx(1600.0, "2").unwrap() - (400.0 - g.pad)).abs() < 1e-3);
        assert_eq!(g.sx(5.0, "3"), None);
    }

    #[test]
    fn zoom_keeps_the_pointed_place_and_stops_at_the_whole() {
        let pts = vec![pt(1000.0, 100.0, "1", 0)];
        let g = Geom::new(400.0, 300.0, vec!["1".into(), "2".into()], &pts, 3000.0, &Mark::default(), 1);
        // 裏の帯の中の位置を値に戻し、描く位置に直すと元の所
        let (side, x, y) = g.back(300.0, 120.0, None).unwrap();
        assert_eq!(side, "2");
        assert!((g.sx(x, "2").unwrap() - 300.0).abs() < 0.01 && (g.sy(y) - 120.0).abs() < 0.01);
        let z = g.zoom(300.0, 120.0, 4.0).unwrap();
        let g2 = g.clone().zoomed(Some(&z));
        assert!((g2.sx(x, "2").unwrap() - 300.0).abs() < 0.01 && (g2.sy(y) - 120.0).abs() < 0.01, "指した所は動かない");
        assert!((z.x1 - z.x0 - 250.0).abs() < 1e-6 && (z.y1 - z.y0 - 750.0).abs() < 1e-6);
        assert_eq!(g2.zoom(300.0, 120.0, 0.1), None, "縮めきったら全体");
        // 引いて動かしても、全体の外へは出ない
        let p = g2.pan(&z, 1e5, 1e5);
        assert_eq!((p.x0, p.y0), (0.0, 0.0));
        assert!(g2.at(&pt(1000.0, 2999.0, "1", 0)).is_none(), "拡大の外は描かない");
        assert_eq!(g2.rect(&Win { side: "1".into(), x0: 999.0, x1: 1000.0, y0: 0.0, y1: 1.0 }), None);
        // 帯の外まで引いても、囲み始めた面の帯の端で止まる
        assert_eq!(g.back(390.0, 1000.0, Some("1")).unwrap(), ("1".to_string(), 1000.0, 3000.0));
    }

    #[test]
    fn the_nearest_drawn_point_is_hit() {
        let b = Bounds::new(point(px(100.), px(50.)), size(px(300.), px(300.)));
        let idx = HitIndex::build(b, vec![(0, 20.0, 20.0), (1, 60.0, 20.0)], 12.0);
        assert_eq!(idx.hit(point(px(123.), px(72.))).map(|h| h.0), Some(0));
        assert_eq!(idx.hit(point(px(158.), px(70.))).map(|h| h.0), Some(1));
        assert_eq!(idx.hit(point(px(140.), px(70.))), None);
    }
}
