//! 2 つのロットの比較: 同じ面・同じ幅位置に続いて出ている欠陥（設備に原因があるときの手がかり）を探す。
//!
//! 長さ方向の位置はロットごとに違ってよいので見ない。幅位置を band mm の帯に区切るのではなく、両方の欠陥を幅の順に並べ、隣との間が
//! tol mm 以内で続くまとまりを作り、両方のロットの欠陥が入ったまとまりを「続いている位置」とする（帯の境目で 1 つの位置が 2 つに割れない）。
//! 欠陥の多いロットでは隣どうしがつながって全幅が 1 つになるので、まとまりの幅は width（既定は tol の 4 倍）で切る。

use crate::pyfmt::round_to;
use serde_json::{json, Value};

/// 欠陥 1 つ（面・分類・幅位置・長さ位置・元の並びの番号）。
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub side: i64,
    /// 分類（両方のロットで同じ物に同じ番号。設備ごとの番号ではない）
    pub kind: i64,
    pub x: f64,
    pub y: f64,
    pub i: usize,
}

/// 続いている位置 1 つ。
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub side: i64,
    pub x0: f64,
    pub x1: f64,
    /// 両方で同じ分類がある（Spot::kind。いちばん多い物）
    pub kind: Option<i64>,
    /// a・b の欠陥の番号（Spot::i）
    pub a: Vec<usize>,
    pub b: Vec<usize>,
}

impl Lane {
    /// 確からしさ: 両方に多く出ているほど上（少ない方の数が先、次に合計）。同じ分類があれば先に。
    fn rank(&self) -> (bool, usize, usize) {
        (self.kind.is_some(), self.a.len().min(self.b.len()), self.a.len() + self.b.len())
    }
    /// names: Spot::kind の番号 → 分類の名前
    pub fn json(&self, names: &[String]) -> Value {
        json!({"side": self.side, "x0": round_to(self.x0, 1), "x1": round_to(self.x1, 1), "x": round_to((self.x0 + self.x1) / 2.0, 1),
               "kind": self.kind.and_then(|k| names.get(usize::try_from(k).ok()?)), "na": self.a.len(), "nb": self.b.len(), "a": self.a, "b": self.b})
    }
}

/// 両方のロットに、同じ面・同じ幅位置（tol mm 以内）で出ている所。確からしい順。
pub fn lanes(a: &[Spot], b: &[Spot], tol: f64) -> Vec<Lane> {
    let tol = tol.max(0.0);
    let width = tol * 4.0;
    let mut all: Vec<(bool, &Spot)> =
        a.iter().map(|s| (false, s)).chain(b.iter().map(|s| (true, s))).filter(|(_, s)| s.x.is_finite()).collect();
    all.sort_by(|p, q| p.1.side.cmp(&q.1.side).then(p.1.x.total_cmp(&q.1.x)));
    let mut out = vec![];
    let mut run: Vec<(bool, &Spot)> = vec![];
    let mut close = |run: &mut Vec<(bool, &Spot)>| {
        out.extend(lane_of(run));
        run.clear();
    };
    for s in all {
        if let (Some(first), Some(last)) = (run.first(), run.last()) {
            if last.1.side != s.1.side || s.1.x - last.1.x > tol || s.1.x - first.1.x > width {
                close(&mut run);
            }
        }
        run.push(s);
    }
    close(&mut run);
    out.sort_by(|p, q| q.rank().cmp(&p.rank()).then(p.side.cmp(&q.side)).then(p.x0.total_cmp(&q.x0)));
    out
}

fn lane_of(run: &[(bool, &Spot)]) -> Option<Lane> {
    let pick = |want: bool| -> Vec<&Spot> { run.iter().filter(|(b, _)| *b == want).map(|(_, s)| *s).collect() };
    let (a, b) = (pick(false), pick(true));
    if a.is_empty() || b.is_empty() {
        return None;
    }
    // 両方にある分類のうち、少ない方の数がいちばん多い物
    let count = |v: &[&Spot], k: i64| v.iter().filter(|s| s.kind == k).count();
    let mut kinds: Vec<i64> = a.iter().map(|s| s.kind).filter(|k| count(&b, *k) > 0).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let kind = kinds.into_iter().max_by_key(|k| (count(&a, *k).min(count(&b, *k)), std::cmp::Reverse(*k)));
    Some(Lane {
        side: run[0].1.side,
        x0: run[0].1.x,
        x1: run[run.len() - 1].1.x,
        kind,
        a: a.iter().map(|s| s.i).collect(),
        b: b.iter().map(|s| s.i).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(side: i64, kind: i64, x: f64, i: usize) -> Spot {
        Spot { side, kind, x, y: i as f64, i }
    }

    #[test]
    fn the_same_width_position_on_the_same_side_is_found() {
        let a = [s(0, 1, 100.0, 0), s(0, 1, 102.0, 1), s(1, 1, 500.0, 2), s(0, 2, 900.0, 3)];
        let b = [s(0, 1, 101.0, 0), s(0, 1, 500.0, 1), s(0, 3, 903.0, 2)];
        let l = lanes(&a, &b, 5.0);
        assert_eq!(l.len(), 2, "面が違う 500mm は続いていない: {l:?}");
        assert_eq!((l[0].x0, l[0].x1, l[0].kind), (100.0, 102.0, Some(1)));
        assert_eq!((l[0].a.as_slice(), l[0].b.as_slice()), (&[0, 1][..], &[0][..]));
        assert_eq!((l[1].x0, l[1].kind), (900.0, None), "位置は同じでも分類が違う物は後ろ");
    }

    #[test]
    fn a_boundary_does_not_split_one_position_and_dense_lots_do_not_become_one() {
        // 帯で区切ると割れる 9.9 と 10.1 も 1 つ
        assert_eq!(lanes(&[s(0, 1, 9.9, 0)], &[s(0, 1, 10.1, 0)], 5.0).len(), 1);
        // 1 mm おきに 1000 個並んでも、1 つの幅は 4 × tol まで
        let a: Vec<Spot> = (0..1000).map(|i| s(0, 1, i as f64, i)).collect();
        let l = lanes(&a, &a, 5.0);
        assert!(l.len() > 40 && l.iter().all(|l| l.x1 - l.x0 <= 20.0), "{}", l.len());
        assert!(lanes(&a, &[], 5.0).is_empty());
    }
}
