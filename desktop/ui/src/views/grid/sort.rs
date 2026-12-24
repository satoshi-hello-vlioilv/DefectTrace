//! 画像一覧の並び: CAB 順・仕分けのグループ順・欠陥の面積／長さ位置／幅位置の順。
//!
//! 並びの選びは 1 か所（この PC の覚え gridSort）。← → の送り・拡大の窓・印刷も同じ順に従う（model の seq）。
//! 値は /api/imgsort（面積 mm²・長さ m・幅 OS から mm）。値で並べるときだけ読む。

use std::cmp::Ordering;

/// 画像 1 枚の値（面積・長さ位置・幅位置）。分からない物は None
pub type Vals = [Option<f64>; 3];

/// 値の名前・単位・小数の桁
const VALS: [(&str, usize); 3] = [("mm²", 1), ("m", 1), ("mm", 0)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Cab,
    /// 仕分けのグループの順
    Group,
    /// 値の順（VALS の位置・大きい方から）
    By(usize, bool),
}

/// 並びの選び（覚えの名前・字）。面積は大きい順が先（重い欠陥から見る）
pub const SORTS: [(&str, &str, Sort); 8] = [
    ("cab", "CAB 順", Sort::Cab),
    ("group", "仕分けのグループ順", Sort::Group),
    ("area-", "面積の大きい順", Sort::By(0, true)),
    ("area", "面積の小さい順", Sort::By(0, false)),
    ("y", "長さ位置の順（0 m から）", Sort::By(1, false)),
    ("y-", "長さ位置の順（終わりから）", Sort::By(1, true)),
    ("x", "幅位置の順（OS から）", Sort::By(2, false)),
    ("x-", "幅位置の順（DS から）", Sort::By(2, true)),
];

impl Sort {
    pub fn of(key: &str) -> Option<Sort> {
        SORTS.iter().find(|s| s.0 == key).map(|s| s.2)
    }
    fn row(self) -> &'static (&'static str, &'static str, Sort) {
        SORTS.iter().find(|s| s.2 == self).unwrap_or(&SORTS[0])
    }
    pub fn key(self) -> &'static str {
        self.row().0
    }
    pub fn label(self) -> &'static str {
        self.row().1
    }
    /// カードに添える、並べている値の字（値の順でなければ None）
    pub fn value(self, v: Option<&Vals>) -> Option<String> {
        let Sort::By(k, _) = self else { return None };
        let (unit, d) = VALS[k];
        Some(v.and_then(|v| v[k]).map(|x| format!("{x:.d$} {unit}")).unwrap_or_else(|| "—".into()))
    }
}

/// 画像の番号を値の順に並べる（値の分からない画像は、向きに依らず最後。同じ値は元の順）。
pub fn order(vals: &[Option<Vals>], k: usize, desc: bool) -> Vec<usize> {
    let v = |i: usize| vals[i].and_then(|v| v[k]);
    let mut ix: Vec<usize> = (0..vals.len()).collect();
    ix.sort_by(|&a, &b| match (v(a), v(b)) {
        (Some(x), Some(y)) if desc => y.total_cmp(&x),
        (Some(x), Some(y)) => x.total_cmp(&y),
        (x, y) => y.is_some().cmp(&x.is_some()).then(Ordering::Equal),
    });
    ix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_values_come_last_both_ways() {
        let v = [Some([Some(2.0), None, None]), None, Some([Some(9.0), None, None]), Some([Some(2.0), None, None])];
        assert_eq!(order(&v, 0, true), [2, 0, 3, 1]);
        assert_eq!(order(&v, 0, false), [0, 3, 2, 1]);
    }

    #[test]
    fn choices_are_remembered_by_name() {
        for s in SORTS {
            assert_eq!((Sort::of(s.0), s.2.key(), s.2.label()), (Some(s.2), s.0, s.1));
        }
        assert_eq!(Sort::By(0, true).value(Some(&[Some(2.4), None, None])).as_deref(), Some("2.4 mm²"));
        assert_eq!(Sort::Cab.value(None), None);
    }
}
