//! サムネイルの大きさ（列の数で決め、一覧の幅に合わせる）。版 4.14 の app.js の fitThumbs・cardNeed。
//!
//! 1 枚の幅＝(一覧の幅 − すき間) ÷ 列の数。ただし、カードの中身（項目名と値・面と転写候補の札・ファイル名）が切れずに入る幅より狭くしない。
//! その幅から、入る列の数の最大が決まる（選べるボタンは 1〜最大だけ）。決め方は 2 回の案出しと採点で I に決めた
//! （program/tools/proposals/2026-10-27-thumb-cols*）。中身の幅はロットのデータから測る（描いたカードによらず、送っても変わらない）。

/// カードの間のすき間・一覧の内側の余白（左右の和）。
pub const GAP: f32 = 8.0;
pub const PAD: f32 = 16.0;
/// カードの幅＝画像の幅＋これ（枠・余白）。
pub const CARD_EXTRA: f32 = 40.0;
pub const MAX_COLS: usize = 12;
/// 画像をこれより小さくしない。
pub const MIN_IMG: f32 = 90.0;
/// 列の数の既定（この PC の覚え thumbCols が無いとき）。
pub const DEFAULT_COLS: usize = 5;

/// 一覧の幅 width・カードの中身が要る幅 need・選んだ列の数 cols → (並べる列の数, 入る列の数の最大, 画像の幅)。
pub fn fit(width: f32, need: f32, cols: usize) -> (usize, usize, f32) {
    let w = (width - PAD).max(1.0);
    let max = (((w + GAP) / (need + GAP)).floor() as usize).clamp(1, MAX_COLS);
    let k = cols.clamp(1, max);
    let ts = ((w - GAP * (k as f32 - 1.0)) / k as f32).floor() - CARD_EXTRA;
    (k, max, ts.max(16.0))
}

/// いちばん長い字（字の数で。版 4.14 と同じ）。
pub fn longest<'a>(xs: impl Iterator<Item = &'a str>) -> &'a str {
    xs.fold("", |a, x| if x.chars().count() > a.chars().count() { x } else { a })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_never_squeeze_the_card_contents() {
        // 幅 1000・中身 180: 入るのは (984+8)/(188)=5 列まで
        let (k, max, ts) = fit(1000.0, 180.0, 8);
        assert_eq!((k, max), (5, 5));
        assert_eq!(ts, ((984.0 - 32.0) / 5.0f32).floor() - 40.0);
        let (k, _, _) = fit(1000.0, 180.0, 2);
        assert_eq!(k, 2);
        // 狭くても 1 列は出す
        assert_eq!(fit(100.0, 500.0, 5).0, 1);
        assert_eq!(fit(100_000.0, 10.0, 99).1, MAX_COLS);
    }

    #[test]
    fn the_longest_text_counts_characters() {
        assert_eq!(longest(["ab", "表面", "abc"].into_iter()), "abc");
        assert_eq!(longest(std::iter::empty()), "");
    }
}
