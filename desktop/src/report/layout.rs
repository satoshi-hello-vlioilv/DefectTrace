//! 紙面を組む（Input → Doc）。字のファイル・画像の画素を見ない（同じ入力からは、どこでも同じ紙面）。
//!
//! ページの形（上から）:
//!   題（左）・ロットの名前（右）／太い線／ロットの基本情報（名前と値の組を列に並べる）／書き込み（あれば枠の中）／細い線
//!   画像の升目（1 枚に per_page 枚。升目の縦横の数は、画像がいちばん大きく見える組を選ぶ）
//!   細い線／アプリ・作った日時・ロット（左）・ページ番号（右）
//! 升目の 1 つ（カードと同じ並び）: 枠（面の色）・題（欠陥No・分類と記号・面）・画像（縦横比を保って真ん中に）・ファイル名・情報の行。
//! どのページにも同じ頭を出す（1 枚だけ抜き出して渡しても、どのロットの物か分かるように）。

use super::{Align, Cell, Doc, ImgRef, Input, Item, Page, Paper};

/// 字の枠の上から下の線（ベースライン）までの割合（日本語の字の多くは 0.86〜0.88）。
pub const ASCENT: f32 = 0.88;

/// 余白・間（mm）
const MARGIN: f32 = 10.0;
const GAP: f32 = 4.0;
/// 升目の内側の余白
const PAD: f32 = 1.6;

/// 字の大きさ（mm。1 pt = 0.3528 mm）と行の高さ
const TITLE: f32 = 5.0;
const LOTNAME: f32 = 3.6;
const LABEL: f32 = 2.5;
const VALUE: f32 = 2.8;
const HEAD_ROW: f32 = 4.4;
const NOTE: f32 = 3.0;
const NOTE_ROW: f32 = 4.0;
const NOTE_LINES: usize = 4;
const CELL_TITLE: f32 = 3.2;
const CELL_TITLE_H: f32 = 4.6;
const SMALL: f32 = 2.5;
const FOOT_H: f32 = 3.6;
const ROW: f32 = 2.5;
const ROW_H: f32 = 3.5;
const FOOTER: f32 = 2.5;

/// 色（画面の theme と同じ調子。字は濃い灰、従の字は中の灰、線は淡い灰）
const INK: &str = "#1f2933";
const SUB: &str = "#5f6b7a";
const LINE: &str = "#c9d2dc";
const LINE2: &str = "#e3e8ee";
const NO_SIDE: &str = "#9aa3ad";

/// ロットの基本情報の 1 列の幅の目安・情報の行を 2 列にする升目の幅
const HEAD_COL: f32 = 62.0;
const TWO_COLS: f32 = 80.0;

/// 字の幅の見積もり（mm）。全角 1 字 = size、半角（ASCII）は 0.6 字・半角カナは 0.5 字。
pub fn text_w(s: &str, size: f32) -> f32 {
    s.chars().map(em).sum::<f32>() * size
}

fn em(c: char) -> f32 {
    match c {
        c if c.is_ascii() => 0.6,
        '\u{FF61}'..='\u{FF9F}' => 0.5,
        _ => 1.0,
    }
}

/// 幅 w に入るよう、入らない字を … にして切る。
fn clip(s: &str, size: f32, w: f32) -> String {
    if text_w(s, size) <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = em('…') * size;
    for c in s.chars() {
        used += em(c) * size;
        if used > w {
            break;
        }
        out.push(c);
    }
    if out.is_empty() && em('…') * size > w {
        return String::new();
    }
    out.push('…');
    out
}

/// 幅 w で折り返した行（改行でも分ける）。
fn wrap(s: &str, size: f32, w: f32) -> Vec<String> {
    let mut out = vec![];
    for para in s.lines() {
        let mut cur = String::new();
        for c in para.chars() {
            if !cur.is_empty() && text_w(&cur, size) + em(c) * size > w {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(c);
        }
        out.push(cur);
    }
    out
}

/// 字を置く（幅に入らなければ切る）。
#[allow(clippy::too_many_arguments)] // 置き場・大きさ・字・強さ・揃え・色を並べて書く（呼ぶ所で読みやすいよう、組にしない）
fn text(items: &mut Vec<Item>, x: f32, y: f32, w: f32, size: f32, s: &str, bold: bool, align: Align, color: &str) -> f32 {
    let t = clip(s, size, w);
    let tw = text_w(&t, size);
    if !t.is_empty() {
        items.push(Item::Text { x, y, w, size, text: t, bold, align, color: color.into() });
    }
    tw
}

fn line(items: &mut Vec<Item>, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: &str) {
    items.push(Item::Line { x1, y1, x2, y2, width, color: color.into() });
}

/// 用紙の大きさ（向きを当てる）。
fn paper(inp: &Input) -> Paper {
    let (w, h) = inp.opts.paper.mm();
    let (w, h) = if inp.opts.landscape { (h, w) } else { (w, h) };
    Paper { size: inp.opts.paper, landscape: inp.opts.landscape, w, h }
}

/// 題（空なら既定の名前）。
fn title_of(inp: &Input) -> String {
    if inp.opts.title.is_empty() {
        "欠陥画像".into()
    } else {
        inp.opts.title.clone()
    }
}

/// ページの頭（どのページも同じ）。返す: 置く物と、頭の下の端（mm）。
fn head(inp: &Input, p: &Paper) -> (Vec<Item>, f32) {
    let mut it = vec![];
    let (x0, cw) = (MARGIN, p.w - 2.0 * MARGIN);
    let mut y = MARGIN;
    let right = clip(&format!("ロット {}", inp.lot), LOTNAME, cw * 0.45);
    let rw = text_w(&right, LOTNAME);
    text(&mut it, x0, y, cw - rw - 4.0, TITLE, &title_of(inp), true, Align::Left, INK);
    text(&mut it, x0 + cw - rw, y + (TITLE - LOTNAME) * ASCENT, rw, LOTNAME, &right, false, Align::Right, INK);
    y += TITLE + 1.6;
    line(&mut it, x0, y, x0 + cw, y, 0.4, INK);
    y += 1.6;
    // 基本情報: 名前（淡い字・列の 4 割）と値を、列の順（左から右、上から下）に
    let ncol = ((cw / HEAD_COL).floor() as usize).max(1);
    let colw = cw / ncol as f32;
    let labw = colw * 0.4;
    for (i, (k, v)) in inp.head.iter().enumerate() {
        let (cx, cy) = (x0 + (i % ncol) as f32 * colw, y + (i / ncol) as f32 * HEAD_ROW);
        let mid = cy + (HEAD_ROW - VALUE) / 2.0;
        text(&mut it, cx, mid + (VALUE - LABEL) * ASCENT, labw - 1.0, LABEL, k, false, Align::Left, SUB);
        let v = if v.is_empty() { "—" } else { v.as_str() };
        text(&mut it, cx + labw, mid, colw - labw - 2.0, VALUE, v, false, Align::Left, INK);
    }
    y += inp.head.len().div_ceil(ncol) as f32 * HEAD_ROW + 0.6;
    // 書き込み（4 行まで。入らない分は最後の行を … で切る）
    if !inp.opts.note.trim().is_empty() {
        let mut lines = wrap(&inp.opts.note, NOTE, cw - 4.0);
        if lines.len() > NOTE_LINES {
            lines.truncate(NOTE_LINES);
            let last = lines.last_mut().unwrap();
            *last = clip(&format!("{last}……"), NOTE, cw - 4.0);
        }
        let h = lines.len() as f32 * NOTE_ROW + 1.6;
        it.push(Item::Rect { x: x0, y: y + 0.4, w: cw, h, width: 0.25, color: LINE.into(), fill: None });
        for (i, l) in lines.iter().enumerate() {
            text(&mut it, x0 + 2.0, y + 1.2 + i as f32 * NOTE_ROW + (NOTE_ROW - NOTE) / 2.0, cw - 4.0, NOTE, l, false, Align::Left, INK);
        }
        y += h + 1.4;
    }
    line(&mut it, x0, y, x0 + cw, y, 0.25, LINE);
    (it, y + 3.0)
}

/// 下の帯（アプリ・作った日時・ロット／ページ番号）。
fn foot(inp: &Input, p: &Paper, page: usize, pages: usize) -> Vec<Item> {
    let mut it = vec![];
    let (x0, cw) = (MARGIN, p.w - 2.0 * MARGIN);
    let y = p.h - MARGIN - FOOTER;
    line(&mut it, x0, y - 1.6, x0 + cw, y - 1.6, 0.25, LINE);
    let num = format!("{page} / {pages}");
    let nw = text_w(&num, FOOTER);
    let left = format!("{}　作成 {}　ロット {}", crate::brand::brand().name, inp.made, inp.lot);
    text(&mut it, x0, y, cw - nw - 4.0, FOOTER, &left, false, Align::Left, SUB);
    text(&mut it, x0 + cw - nw, y, nw, FOOTER, &num, false, Align::Right, INK);
    it
}

/// 升目の形（列・升目の大きさ・情報の行を 2 列にするか）。
#[derive(Clone, Copy, Debug)]
struct Grid {
    cols: usize,
    cw: f32,
    ch: f32,
    /// 情報の行の数（どの升目も同じ。画像の枠をそろえる）
    info_rows: usize,
    two: bool,
}

impl Grid {
    /// 情報の行の段の数。
    fn info_lines(&self) -> usize {
        if self.two {
            self.info_rows.div_ceil(2)
        } else {
            self.info_rows
        }
    }
    /// 画像の枠（升目の左上から）: (x, y, w, h)。
    fn img_box(&self) -> (f32, f32, f32, f32) {
        let info = if self.info_rows > 0 { self.info_lines() as f32 * ROW_H + 1.0 } else { 0.0 };
        let h = self.ch - PAD - CELL_TITLE_H - FOOT_H - info - PAD;
        (PAD, PAD + CELL_TITLE_H, self.cw - 2.0 * PAD, h.max(0.0))
    }
}

/// 升目を選ぶ: 画像（縦横比 aspect = 幅 / 高さ）がいちばん大きく描ける列の数。同じなら空きの升目が少ない方。
fn grid(n: usize, w: f32, h: f32, n_rows: usize, aspect: f32) -> Grid {
    let mut best: Option<(f32, usize, Grid)> = None;
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let cw = (w - GAP * (cols - 1) as f32) / cols as f32;
        let ch = (h - GAP * (rows - 1) as f32) / rows as f32;
        let g = Grid { cols, cw, ch, info_rows: n_rows, two: cw >= TWO_COLS && n_rows > 3 };
        let (_, _, bw, bh) = g.img_box();
        let scale = (bw / aspect).min(bh).max(0.0);
        let empty = cols * rows - n;
        let better = match best {
            None => true,
            Some((s, e, _)) => scale > s + 0.01 || ((scale - s).abs() <= 0.01 && empty < e),
        };
        if better {
            best = Some((scale, empty, g));
        }
    }
    best.map(|b| b.2).unwrap_or(Grid { cols: 1, cw: w, ch: h, info_rows: n_rows, two: false })
}

/// 升目 1 つ。
fn cell(it: &mut Vec<Item>, g: &Grid, x: f32, y: f32, c: &Cell, img: &ImgRef, src: usize) {
    let rows: &[(String, String)] = if g.info_rows > 0 { &c.rows[..c.rows.len().min(g.info_rows)] } else { &[] };
    let side_color = c.side.as_ref().map(|s| s.1.as_str()).filter(|s| !s.is_empty()).unwrap_or(NO_SIDE);
    it.push(Item::Rect { x, y, w: g.cw, h: g.ch, width: 0.35, color: side_color.into(), fill: None });
    // 題: 欠陥No・分類と記号（左）、■ 面（右。面の色と名前: 色だけで区別しない）
    let inner = g.cw - 2.0 * PAD;
    let ty = y + PAD + (CELL_TITLE_H - CELL_TITLE) / 2.0 - 0.4;
    let side = c.side.as_ref().filter(|s| !s.0.is_empty()).map(|s| format!("■ {}", s.0)).unwrap_or_default();
    let sw = text_w(&side, CELL_TITLE).min(inner * 0.4);
    if !side.is_empty() {
        text(it, x + PAD + inner - sw, ty, sw, CELL_TITLE, &side, true, Align::Right, side_color);
    }
    let mut left = inner - if side.is_empty() { 0.0 } else { sw + 2.0 };
    let mut tx = x + PAD;
    let used = text(it, tx, ty, left, CELL_TITLE, &c.title, true, Align::Left, INK);
    tx += used + 2.0;
    left -= used + 2.0;
    match &c.kind {
        Some((name, mark, color)) => {
            let mw = text_w(mark, CELL_TITLE);
            if left > mw + CELL_TITLE {
                let used = text(it, tx, ty, left - mw - 1.0, CELL_TITLE, name, true, Align::Left, INK);
                text(it, tx + used + 1.0, ty, mw, CELL_TITLE, mark, false, Align::Left, if color.is_empty() { INK } else { color });
            }
        }
        None if left > 0.0 => {
            text(it, tx, ty + (CELL_TITLE - SMALL) * ASCENT, left, SMALL, "欠陥データなし", false, Align::Left, SUB);
        }
        None => {}
    }
    // 画像（縦横比を保って枠の真ん中に）。画素の数が分からない画像は枠に「画像を読めません」
    let (bx, by, bw, bh) = g.img_box();
    let (bx, by) = (x + bx, y + by);
    if img.px_w > 0 && img.px_h > 0 && bw > 0.0 && bh > 0.0 {
        let s = (bw / img.px_w as f32).min(bh / img.px_h as f32);
        let (w, h) = (img.px_w as f32 * s, img.px_h as f32 * s);
        let (ix, iy) = (bx + (bw - w) / 2.0, by + (bh - h) / 2.0);
        it.push(Item::Image { x: ix, y: iy, w, h, src });
        it.push(Item::Rect { x: ix, y: iy, w, h, width: 0.15, color: NO_SIDE.into(), fill: None });
    } else if bh > 0.0 {
        it.push(Item::Rect { x: bx, y: by, w: bw, h: bh, width: 0.2, color: LINE.into(), fill: None });
        text(it, bx, by + (bh - SMALL) / 2.0, bw, SMALL, "画像を読めません", false, Align::Center, SUB);
    }
    // ファイル名（画像の下・右寄せ。カードの下の札と同じ）
    let fy = by + bh + (FOOT_H - SMALL) / 2.0;
    text(it, x + PAD, fy, inner, SMALL, &format!("{}/{}", img.cab, img.name), false, Align::Right, SUB);
    // 情報の行（名前は左・値は右。行の下に淡い線）
    if rows.is_empty() {
        return;
    }
    let ncol = if g.two { 2 } else { 1 };
    let colw = (inner - (ncol - 1) as f32 * 3.0) / ncol as f32;
    let top = by + bh + FOOT_H + 0.6;
    let lines = g.info_lines();
    for (i, (k, v)) in rows.iter().enumerate() {
        let (col, r) = (i / lines, i % lines);
        let (cx, cy) = (x + PAD + col as f32 * (colw + 3.0), top + r as f32 * ROW_H);
        let ry = cy + (ROW_H - ROW) / 2.0 - 0.2;
        let vw = text_w(v, ROW).min(colw * 0.6);
        let used = text(it, cx + colw - vw, ry, vw, ROW, v, false, Align::Right, INK);
        text(it, cx, ry, colw - used - 1.5, ROW, k, false, Align::Left, SUB);
        line(it, cx, cy + ROW_H, cx + colw, cy + ROW_H, 0.1, LINE2);
    }
}

/// 紙面を組む。
pub fn layout(inp: &Input) -> Doc {
    let p = paper(inp);
    let (hitems, top) = head(inp, &p);
    let bottom = p.h - MARGIN - FOOTER - 3.4;
    let (x0, cw, area_h) = (MARGIN, p.w - 2.0 * MARGIN, bottom - top);
    let per = inp.opts.per_page.clamp(1, super::MAX_PER_PAGE);
    let n_rows = if inp.opts.info { inp.cells.iter().map(|c| c.rows.len()).max().unwrap_or(0) } else { 0 };
    // 縦横比はいちばん多い形（真ん中の値）に合わせる
    let mut asp: Vec<f32> = inp.images.iter().filter(|i| i.px_w > 0 && i.px_h > 0).map(|i| i.px_w as f32 / i.px_h as f32).collect();
    asp.sort_by(f32::total_cmp);
    let aspect = asp.get(asp.len() / 2).copied().unwrap_or(1.0);
    let g = grid(per.min(inp.images.len().max(1)), cw, area_h, n_rows, aspect);
    let chunks: Vec<&[ImgRef]> = if inp.images.is_empty() { vec![&[]] } else { inp.images.chunks(per).collect() };
    let n = chunks.len();
    let pages = chunks
        .iter()
        .enumerate()
        .map(|(pi, imgs)| {
            let mut items = hitems.clone();
            if imgs.is_empty() {
                text(&mut items, x0, top + 4.0, cw, NOTE, "画像を選んでいません", false, Align::Left, SUB);
            }
            for (k, img) in imgs.iter().enumerate() {
                let i = pi * per + k;
                let (x, y) = (x0 + (k % g.cols) as f32 * (g.cw + GAP), top + (k / g.cols) as f32 * (g.ch + GAP));
                cell(&mut items, &g, x, y, &inp.cells[i], img, i);
            }
            items.extend(foot(inp, &p, pi + 1, n));
            Page { items }
        })
        .collect();
    Doc { paper: p, pages, images: inp.images.clone(), title: title_of(inp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_clipped_and_wrapped() {
        assert_eq!(text_w("あa", 10.0), 16.0);
        assert_eq!(clip("あいうえお", 2.0, 100.0), "あいうえお");
        let c = clip("あいうえお", 2.0, 6.5);
        assert!(c.ends_with('…') && text_w(&c, 2.0) <= 6.5, "{c}");
        assert_eq!(wrap("あいうえ\nか", 1.0, 2.5), ["あい", "うえ", "か"]);
    }

    #[test]
    fn the_grid_makes_images_large() {
        // 縦の A4 の 4 枚は 2×2、横長の画像 2 枚は縦に 2 段
        assert_eq!(grid(4, 190.0, 230.0, 0, 1.0).cols, 2);
        assert_eq!(grid(2, 190.0, 230.0, 0, 2.0).cols, 1);
        assert_eq!(grid(6, 277.0, 150.0, 0, 1.0).cols, 3);
    }
}
