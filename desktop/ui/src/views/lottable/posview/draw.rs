//! 幅位置の推移の図を描く: 左にロットの名前（と向きの印）・右に 1 枚から 2 枚の面（同じ行の並び）。

use super::*;

/// 濃さの色（薄い → 濃い。1 色相で、少ない・多いだけを表す）
pub(super) const RAMP: [u32; 6] = [0xd6e4f5, 0xa9c8ea, 0x74a5da, 0x4580c4, 0x1e5aa8, 0x123b73];
/// 行の高さ（多ければ縮め、それでも入らなければ縦に送る）・左のロットの名前の幅・向きの印の列の幅・面の間・右の空き・上の目盛りの高さ
pub(super) const ROW_MIN: f32 = 15.0;
pub(super) const ROW_MAX: f32 = 30.0;
const NAMES: f32 = 168.0;
const WAY: f32 = 36.0;
const GAP: f32 = 24.0;
/// 図がこれより狭ければ、面の間を詰める
const TIGHT: f32 = 760.0;
const RIGHT: f32 = 12.0;
pub(super) const TOP: f32 = 34.0;
pub(super) const TITLE: f32 = 20.0;
/// 筋の番号の地（白い字が読める濃さの橙）
pub(super) const BADGE: u32 = 0xb45309;

/// 件数の色（0 は None）。少ない方の違いが見えるよう、対数で段を分ける。
fn shade(n: i64, max: i64) -> Option<u32> {
    if n <= 0 {
        return None;
    }
    let t = if max <= 1 { 0.0 } else { (n as f64).ln() / (max as f64).ln() };
    Some(RAMP[((t * (RAMP.len() - 1) as f64).round() as usize).min(RAMP.len() - 1)])
}

/// 図の割り付け（描くときも、指した所を引くときも、これ 1 つで決める）。row は上から（新しい順）。
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub b: Option<Bounds<Pixels>>,
    /// 升目 1 つの幅・行の高さ
    pub cw: f32,
    pub rh: f32,
    /// 面 1 枚の升目の数・面の数・行の数
    pub cols: usize,
    pub sheets: usize,
    pub rows: usize,
    /// 向きの印の列があるか
    ways: bool,
}

/// 指した所（行と、あれば〈面の番号, 升目〉）
pub(super) type Spotted = (usize, Option<(usize, usize)>);

impl Frame {
    /// 割り付ける（狭すぎて描けなければ None）
    pub fn of(b: Bounds<Pixels>, cols: usize, sheets: usize, rows: usize, ways: bool) -> Option<Self> {
        let mut f = Frame { b: Some(b), cw: 0.0, rh: 0.0, cols, sheets: sheets.max(1), rows, ways };
        let wide = f32::from(b.size.width) - f.left() - RIGHT - f.gap() * (f.sheets - 1) as f32;
        if cols == 0 || rows == 0 || wide < 80.0 {
            return None;
        }
        f.cw = (wide / (cols * f.sheets) as f32).max(0.5);
        f.rh = f32::from(b.size.height) / rows as f32;
        Some(f)
    }

    /// 図の左の端（名前と向きの印の幅）
    pub fn left(&self) -> f32 {
        NAMES + if self.ways { WAY * 2.0 + 4.0 } else { 0.0 }
    }

    /// 面の間
    fn gap(&self) -> f32 {
        if self.b.is_some_and(|b| f32::from(b.size.width) < TIGHT) {
            16.0
        } else {
            GAP
        }
    }

    /// 面 s の左の端
    pub fn sheet(&self, s: usize) -> f32 {
        self.left() + s as f32 * (self.wide() + self.gap())
    }

    /// 面 1 枚の幅
    pub fn wide(&self) -> f32 {
        self.cw * self.cols as f32
    }

    pub fn cell(&self, p: Point<Pixels>) -> Option<Spotted> {
        let b = self.b.filter(|b| b.contains(&p))?;
        let (x, y) = (f32::from(p.x - b.origin.x), f32::from(p.y - b.origin.y));
        let row = (y / self.rh.max(1.0)) as usize;
        // 名前の上・面の間に指を乗せたときも、その行のロット（升目は無し）
        let c = (0..self.sheets).find_map(|s| {
            let c = (x - self.sheet(s)) / self.cw.max(0.1);
            (c >= 0.0 && (c as usize) < self.cols).then_some((s, c as usize))
        });
        (y >= 0.0 && row < self.rows).then_some((row, c))
    }

    /// 筋の番号を置く所の真ん中（面の左の端から）。枠の右・左を上の行から順に見て、欠陥の升目に被らない最初の所。無ければ枠の右上
    fn badge(&self, g: &Grid, st: &Streak) -> (f32, f32) {
        const R: f32 = 9.0;
        let (x0, x1) = (g.col(st.x0) as f32 * self.cw - 12.0, g.col(st.x1) as f32 * self.cw + 12.0);
        let (top, end) = (g.rows.len() - 1 - st.to, g.rows.len() - st.from);
        let y = |row: usize| row as f32 * self.rh + R;
        let free = |x: f32, y: f32| {
            let cols = ((x - R) / self.cw).max(0.0) as usize..(((x + R) / self.cw).max(0.0).ceil() as usize).min(self.cols);
            let rows = ((y - R) / self.rh).max(0.0) as usize..(((y + R) / self.rh).ceil() as usize).min(self.rows);
            let inside = x - R >= 0.0 && x + R <= self.wide();
            inside && rows.into_iter().all(|r| g.rows[g.rows.len() - 1 - r][cols.clone()].iter().all(|n| *n == 0))
        };
        let spots = (top..end).flat_map(|row| [(x1, y(row)), (x0, y(row))]);
        spots.into_iter().find(|p| free(p.0, p.1)).unwrap_or((x1, y(top)))
    }

    /// 升目の真ん中（撮影で指を乗せる所）
    pub fn middle(&self, row: usize, s: usize, c: usize) -> Point<Pixels> {
        let o = self.b.map(|b| b.origin).unwrap_or_default();
        point(o.x + px(self.sheet(s) + (c as f32 + 0.5) * self.cw), o.y + px((row as f32 + 0.5) * self.rh))
    }
}

/// 行 1 つの名前と向き
#[derive(Clone)]
pub(super) struct Row {
    /// 日時（10/25 22:03。並びの時刻）・ロットNo
    pub at: String,
    pub no: String,
    /// 検査したときからの向きの違い（分からなければ、そのわけの短い言葉）
    pub pose: Result<Pose, &'static str>,
}

/// 図に描く面 1 枚
#[derive(Clone)]
pub(super) struct Sheet {
    /// 面の名前（吹き出し）と、図の見出し（どの向きで見た面か）
    pub name: &'static str,
    pub title: String,
    pub grid: Arc<Grid>,
    /// この面に枠を出す筋（一覧の番号。番号を出さない薄い枠は None）
    pub marks: Vec<(Option<usize>, Streak)>,
}

pub(super) struct Paint {
    pub sheets: Vec<Sheet>,
    /// 古い順
    pub rows: Vec<Row>,
    pub ways: bool,
    pub sel: Option<usize>,
    pub hover: Option<Spotted>,
    /// 時刻の列の見出し
    pub head: String,
}

impl Paint {
    fn frame(&self, b: Bounds<Pixels>) -> Option<Frame> {
        Frame::of(b, self.sheets.first()?.grid.cols, self.sheets.len(), self.rows.len(), self.ways)
    }

    /// 上の見出しと目盛り（板の中央から mm。左が OS・右が DS）。
    pub fn axis(&self, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(f) = self.frame(b) else { return };
        let base = f32::from(b.size.height) - TOP;
        let at = |x: f32, y: f32| point(b.origin.x + px(x), b.origin.y + px(base + y));
        let (sub, ink): (Hsla, Hsla) = (rgb(pal::SUB).into(), rgb(pal::TXT).into());
        text(window, cx, &self.head, at(4.0, 27.0), sub, false, TextAlign::Left);
        text(window, cx, "ロットNo", at(NAMES - 8.0, 27.0), sub, false, TextAlign::Right);
        if self.ways {
            text(window, cx, "検査との差", at(NAMES + WAY, 12.0), sub, false, TextAlign::Center);
            text(window, cx, "OS/DS", at(NAMES + WAY * 0.5 - 1.0, 27.0), sub, false, TextAlign::Center);
            text(window, cx, "上下", at(NAMES + WAY * 1.5, 27.0), sub, false, TextAlign::Center);
        }
        for (i, s) in self.sheets.iter().enumerate() {
            let (g, left) = (&s.grid, f.sheet(i));
            let mm = f.cw as f64 / g.step;
            let every = [50.0, 100.0, 200.0, 500.0].into_iter().find(|s| s * mm >= 44.0).unwrap_or(1000.0);
            let half = g.cols as f64 * g.step / 2.0;
            let n = (half / every + 1e-6) as i64;
            for k in -n..=n {
                let v = k as f64 * every;
                let x = left + ((v + half) * mm) as f32;
                window.paint_quad(fill(Bounds::new(at(x, 30.0), size(px(1.), px(4.))), rgb(pal::FAINT)));
                // 端に掛かる数は省く（隣の見出し・隣の面とくっつけない）
                if x - 12.0 < left || x + 12.0 > left + f.wide() {
                    continue;
                }
                text(window, cx, &format!("{:.0}", v.abs()), at(x, 27.0), if k == 0 { ink } else { sub }, k == 0, TextAlign::Center);
            }
            // 狭い面では、短い言葉にする（重ねない）
            let (os, mid, ds) = match f.wide() {
                w if w < 140.0 => ("← OS", "中央", "DS →"),
                w if w < 200.0 => ("← OS", "中央から mm", "DS →"),
                _ => ("← OS 側", "中央から mm", "DS 側 →"),
            };
            text(window, cx, os, at(left, 12.0), ink, true, TextAlign::Left);
            text(window, cx, mid, at(left + f.wide() / 2.0, 12.0), ink, true, TextAlign::Center);
            text(window, cx, ds, at(left + f.wide(), 12.0), ink, true, TextAlign::Right);
            let r = Bounds::new(at(left, -base), size(px(f.wide()), px(TITLE - 2.0)));
            window.paint_quad(fill(r, rgb(pal::SURFACE_4)).corner_radii(px(3.)));
            text(window, cx, &s.title, at(left + f.wide() / 2.0, 13.0 - base), ink, true, TextAlign::Center);
        }
    }

    pub fn paint(&self, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Frame {
        let Some(f) = self.frame(b) else { return Frame::default() };
        let (n, rh, cw) = (f.rows, f.rh, f.cw);
        let at = |x: f32, y: f32| point(b.origin.x + px(x), b.origin.y + px(y));
        let seen = window.content_mask().bounds;
        let sub: Hsla = rgb(pal::SUB).into();
        let gap = if cw > 5.0 { 1.0 } else { 0.0 };
        for r in 0..n {
            let y = r as f32 * rh;
            // 見えている行だけを描く（何千ロットでも止めない）
            if b.origin.y + px(y + rh) < seen.top() || b.origin.y + px(y) > seen.bottom() {
                continue;
            }
            let i = n - 1 - r;
            let row = &self.rows[i];
            let on = self.hover.is_some_and(|h| h.0 == r);
            // 日付は変わった行だけ濃く（日の切れ目が分かる）
            let first = r == 0 || self.rows[i + 1].at.get(..5) != row.at.get(..5);
            let ink: Hsla = if first || on { rgb(pal::TXT).into() } else { sub };
            let base = y + rh / 2.0 + 4.0;
            text(window, cx, &row.at, at(4.0, base), ink, first, TextAlign::Left);
            let no: Hsla = if row.pose.is_err() { rgb(pal::WARN_INK).into() } else { ink };
            text(window, cx, &row.no, at(NAMES - 8.0, base), no, false, TextAlign::Right);
            if self.ways {
                self.turns(row, at(NAMES, y), base - y, window, cx);
            }
            for (s, sheet) in self.sheets.iter().enumerate() {
                let left = f.sheet(s);
                let known = sheet.grid.known[i];
                let ground = match (on, known) {
                    (true, _) => pal::ACCBG,
                    (_, true) => pal::SURFACE_2,
                    _ => pal::PANE,
                };
                window.paint_quad(fill(Bounds::new(at(left, y), size(px(f.wide()), px(rh - 1.0))), rgb(ground)));
                if let Some(why) = row.pose.err().filter(|_| !known && !self.ways) {
                    text(window, cx, why, at(left + 4.0, base), rgb(pal::WARN_INK).into(), false, TextAlign::Left);
                }
                for (c, &v) in sheet.grid.rows[i].iter().enumerate() {
                    if let Some(color) = shade(v, sheet.grid.max) {
                        let r = Bounds::new(at(left + c as f32 * cw, y), size(px((cw - gap).max(1.0)), px(rh - 1.0)));
                        window.paint_quad(fill(r, rgb(color)));
                    }
                }
            }
        }
        for (s, sheet) in self.sheets.iter().enumerate() {
            self.marks(&f, s, sheet, b, window, cx);
        }
        // 矢印で選べる物として、行を 1 つずつ届ける（初めは、いちばん上＝新しいロット）
        for r in 0..n {
            let wide = f.sheet(f.sheets - 1) + f.wide();
            let row = Bounds::new(at(0.0, r as f32 * rh), size(px(wide), px(rh - 1.0)));
            crate::keys::place(("pv-row", r), row, Spot::default().first(r == 0), window);
        }
        if let Some((r, Some((s, c)))) = self.hover.filter(|h| h.1.is_some_and(|c| c.0 < f.sheets && c.1 < f.cols)) {
            let q = Bounds::new(at(f.sheet(s) + c as f32 * cw - 1.0, r as f32 * rh - 1.0), size(px(cw + 2.0), px(rh + 1.0)));
            window.paint_quad(quad(q, px(0.), gpui::transparent_black(), px(2.), rgb(pal::TXT), BorderStyle::Solid));
        }
        f
    }

    /// 向きの印: 選んだ設備にかけたときと検査したときで、OS/DS・上下の面が入れ替わったか
    fn turns(&self, row: &Row, o: Point<Pixels>, base: f32, window: &mut Window, cx: &mut App) {
        let p = match row.pose {
            Ok(p) => p,
            Err(why) => {
                return text(window, cx, why, point(o.x + px(WAY), o.y + px(base)), rgb(pal::WARN_INK).into(), false, TextAlign::Center)
            }
        };
        for (k, (on, word)) in [(p.turned, "入替"), (p.flipped, "裏返")].into_iter().enumerate() {
            let (word, ink) = if on { (word, pal::META) } else { ("・", pal::SUB) };
            text(window, cx, word, point(o.x + px(WAY * (k as f32 + 0.5)), o.y + px(base)), rgb(ink).into(), false, TextAlign::Center);
        }
    }

    /// 板の中央の線と、筋の枠
    fn marks(&self, f: &Frame, s: usize, sheet: &Sheet, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let at = |x: f32, y: f32| point(b.origin.x + px(x), b.origin.y + px(y));
        let (left, g, n) = (f.sheet(s), &sheet.grid, f.rows);
        let mid = Bounds::new(at(left + f.wide() / 2.0 - 0.5, 0.0), size(px(1.), b.size.height));
        window.paint_quad(fill(mid, rgb(pal::FAINT)));
        for (k, st) in &sheet.marks {
            let on = k.is_some() && self.sel == *k;
            let quiet = k.is_none() || (self.sel.is_some() && !on);
            let (x0, x1) = (g.col(st.x0) as f32 * f.cw, g.col(st.x1) as f32 * f.cw);
            let (y0, y1) = ((n - 1 - st.to) as f32 * f.rh, (n - st.from) as f32 * f.rh);
            let line: Hsla = rgb(col::PAIR).into();
            let r = Bounds::new(at(left + x0 - 3.0, y0 - 1.0), size(px(x1 - x0 + 5.0), px(y1 - y0 + 1.0)));
            let (w, line) = (px(if on { 3. } else { 2. }), line.opacity(if quiet { 0.35 } else { 1.0 }));
            window.paint_quad(quad(r, px(3.), gpui::transparent_black(), w, line, BorderStyle::Solid));
            // 番号（一覧の札と同じ番号）は、枠のそばの、欠陥の升目に被らない所
            let Some(k) = k else { continue };
            let (x, y) = f.badge(g, st);
            let c = at(left + x, y);
            let ink: Hsla = rgb(BADGE).into();
            let r = Bounds::new(point(c.x - px(8.), c.y - px(8.)), size(px(16.), px(16.)));
            window.paint_quad(fill(r, ink.opacity(if quiet { 0.35 } else { 1.0 })).corner_radii(px(8.)));
            text(window, cx, &(k + 1).to_string(), point(c.x, c.y + px(4.)), rgb(pal::PANE).into(), true, TextAlign::Center);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shades_grow_with_the_count() {
        assert_eq!(shade(0, 9), None);
        assert_eq!((shade(1, 9), shade(9, 9)), (Some(RAMP[0]), Some(RAMP[5])));
        assert!(shade(2, 9) != shade(1, 9), "1 件と 2 件は見分けられる");
        assert_eq!(shade(1, 1), Some(RAMP[0]));
    }

    #[test]
    fn a_pointed_cell_is_found() {
        // 広い図と、面の間を詰める狭い図
        for (wide, gap) in [(400.0, GAP), (200.0, 16.0)] {
            let b = Bounds::new(point(px(10.), px(20.)), size(px(NAMES + 2.0 * wide + gap + RIGHT), px(100.)));
            let f = Frame::of(b, 20, 2, 5, false).unwrap();
            assert_eq!((f.cw, f.rh), (wide / 20.0, 20.0));
            for (s, c) in [(0, 2), (1, 19)] {
                assert_eq!(f.cell(f.middle(2, s, c)), Some((2, Some((s, c)))));
            }
            assert_eq!(f.cell(point(px(12.), px(25.))), Some((0, None)), "名前の上はその行だけ");
            assert_eq!(f.cell(point(px(10. + NAMES + wide + gap / 2.), px(25.))), Some((0, None)), "面の間も");
            assert_eq!(Frame::of(b, 20, 2, 5, true).unwrap().left(), NAMES + WAY * 2.0 + 4.0);
            assert_eq!(Frame::of(b, 0, 2, 5, true), None);
        }
    }

    #[test]
    fn a_badge_stays_off_the_cells() {
        let b = Bounds::new(point(px(0.), px(0.)), size(px(NAMES + 400. + RIGHT), px(100.)));
        let f = Frame::of(b, 20, 1, 5, false).unwrap();
        let mut g = Grid { step: 20.0, cols: 20, rows: vec![vec![0; 20]; 5], known: vec![true; 5], max: 9 };
        let st = Streak { x0: -40.0, x1: -20.0, from: 1, to: 4, lots: 4, n: 9, open: true };
        let at = |g: &Grid| f.badge(g, &st);
        assert_eq!(at(&g), (192.0, 9.0), "何も無ければ、枠の右上");
        g.rows[4][9] = 1;
        assert_eq!(at(&g), (148.0, 9.0), "右に升目があれば、左");
        g.rows[4][7] = 1;
        assert_eq!(at(&g), (192.0, 29.0), "左にもあれば、次の行");
        g.rows.iter_mut().for_each(|r| r.fill(1));
        assert_eq!(at(&g), (192.0, 9.0), "空きが無ければ、枠の右上");
    }
}
