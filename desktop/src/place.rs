//! 欠陥の位置（ロットの間で比べられる形）: 幅位置は OS からの距離（x_mm − base_x）、長さは m、面は名前（表・裏）で合わせる。
//!
//! 面の番号は設備で逆のことがある（DL2）ので、番号では合わせない。比較（compare）・幅位置の推移（posmap）・1 枚まとめ（report）が同じ物を使う。

use crate::dat::{Dat, V};
use crate::lot::{side_info, LotRes};

/// 位置を取るのに要る欄（これだけを読めばよい）。
pub const COLS: [&str; 6] = ["type", "kindID", "group", "x_mm", "base_x", "y_mm"];

/// 欠陥 1 つの位置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    /// DETECT_INFO の並びの位置
    pub i: usize,
    /// OS からの幅位置（mm）
    pub x: f64,
    /// 長さ位置（m）
    pub y: f64,
    /// 0: 表・1: 裏
    pub side: i64,
    /// 分類の番号（分からなければ −1）
    pub kind: i64,
}

/// 位置の分かる欠陥（type が 1 でない記録〈多量など〉は除く）。
pub fn defects<'a>(res: &'a LotRes, det: &'a Dat) -> impl Iterator<Item = At> + 'a {
    det.records.iter().enumerate().filter_map(move |(i, r)| {
        if det.get(r, "type").is_some_and(|t| t.int() != Some(1)) {
            return None;
        }
        let num = |k: &str| det.get(r, k).and_then(V::num);
        let (x, y) = (num("x_mm")? - num("base_x").unwrap_or(0.0), num("y_mm")? / 1000.0);
        let side = side_info(res.sides(), det.get(r, "group").unwrap_or(&V::Null)).name.contains('裏') as i64;
        Some(At { i, x, y, side, kind: det.get(r, "kindID").and_then(V::int).unwrap_or(-1) })
    })
}
