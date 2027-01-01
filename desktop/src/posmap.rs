//! 幅位置の推移: 横に幅位置・縦にロット（時刻の順）を取り、升目ごとの欠陥の数を出す。
//!
//! 幅位置は、必ず板の中央（センター）から OS か DS のどちらへ何 mm かで持つ（OS の側が負・DS の側が正。画面は左が OS）。両端を切り落とす
//! 設備では、端からの距離がずれるため。中央からの位置なら、切り落としても、板を回してかけても（符号が替わるだけ）比べられる。
//! ロールの所の位置は板幅が違っても同じ。検査幅の無いロットは中央が分からないので、位置を持たない（`Lot::width` が None）。
//! 設備にかけたときの向きへの換算は `Lot::at`（向きは pose.rs が出す）。
//!
//! 同じ幅位置に何ロットも続く欠陥（ロールの傷など、設備の側に原因があるときの出方）は縦の筋になる。筋は数でも拾い、
//! いつ始まり、いつ消えたか（見ている範囲の終わりまで続いているか）を言葉にできる形で返す（`streaks`）。
//! 読むのはロット表と同じ値（lotlist の列 `@pos`）なので、1 度読んだロットは作業場所の覚えから出る。ここは数を作るだけ。

use crate::pose::Pose;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// 列 `@pos` の升目の幅（mm）。画面の升目はこの整数倍。
pub const FINE: f64 = 10.0;
/// 列 `@pos` の鍵。升目の数え方を変えたら替える（作業場所の覚えの、前の数え方の値を読まない）
pub const KEY: &str = "center";

/// 幅位置（OS の端から mm）→ 中央からの升目（−1 は中央のすぐ OS の側・0 はすぐ DS の側）
pub fn bin(x: f64, width: f64) -> i64 {
    ((x - width / 2.0) / FINE).floor() as i64
}

/// 中央からの位置（mm。負は OS の側）の範囲の言葉: 「OS側 320〜340mm」「中央（OS 10〜DS 10mm）」
pub fn across(x0: f64, x1: f64) -> String {
    if x1 <= 0.0 {
        format!("OS側 {:.0}〜{:.0}mm", x1.abs(), x0.abs())
    } else if x0 >= 0.0 {
        format!("DS側 {x0:.0}〜{x1:.0}mm")
    } else {
        format!("中央（OS {:.0}〜DS {x1:.0}mm）", -x0)
    }
}

/// 分類 1 つ（記号と色は MAP と同じ）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kind {
    pub name: String,
    pub color: String,
    pub mark: String,
}

/// ロット 1 つの升目の数。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lot {
    /// 検査幅（mm）。分からなければ None（升目は無い）
    pub width: Option<f64>,
    pub kinds: Vec<Kind>,
    /// (面 0 表・1 裏, kinds の位置, 中央からの升目〈`bin`〉, 数)
    pub cells: Vec<(i64, usize, i64, i64)>,
}

impl Lot {
    /// 別の設備にかけたときの位置（pose: 検査したときとの違い）。面は 0 がその設備での上の面
    pub fn at(&self, pose: Pose) -> Lot {
        let mut l = self.clone();
        for c in &mut l.cells {
            if pose.flipped {
                c.0 = 1 - c.0;
            }
            if pose.turned {
                c.2 = -c.2 - 1;
            }
        }
        l
    }
}

/// 列の値 → ロット。読めなかったロット（空の値）は None。
pub fn parse(s: &str) -> Option<Lot> {
    let v: Value = serde_json::from_str(s).ok()?;
    let t = |x: &Value| x.as_str().unwrap_or("").to_string();
    let kinds = v["k"].as_array()?.iter().map(|k| Kind { name: t(&k[0]), color: t(&k[1]), mark: t(&k[2]) }).collect();
    let n = |x: &Value| x.as_i64().unwrap_or(0);
    let cells = v["c"].as_array()?.iter().map(|c| (n(&c[0]), n(&c[1]) as usize, n(&c[2]), n(&c[3]))).collect();
    Some(Lot { width: v["w"].as_f64(), kinds, cells })
}

/// 数える物の選び。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    /// 面（0 表・1 裏）。None なら両面
    pub side: Option<i64>,
    /// 分類の名前。None なら全部
    pub kind: Option<String>,
    /// 図の幅（mm）。None なら、渡したロットのいちばん広い検査幅（並べ方を替えても図の幅を変えないときに決めておく）
    pub wide: Option<f64>,
}

impl Pick {
    fn takes(&self, l: &Lot, side: i64, kind: usize) -> bool {
        self.side.is_none_or(|s| s == side) && self.kind.as_ref().is_none_or(|k| l.kinds.get(kind).is_some_and(|x| &x.name == k))
    }
}

/// 図の数。行は渡したロットの順（None のロットは空の行）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    /// 升目 1 つの幅（mm）
    pub step: f64,
    /// 升目の数（中央の両側に同じ数）
    pub cols: usize,
    /// ロットごとの升目の数
    pub rows: Vec<Vec<i64>>,
    /// 位置の分かるロットか（読めない・向きの分からないロットは、0 件だったのとは違う）
    pub known: Vec<bool>,
    /// いちばん多い升目の数
    pub max: i64,
}

impl Grid {
    /// 升目 c の左の端（中央から mm。負は OS の側）
    pub fn left(&self, c: usize) -> f64 {
        (c as f64 - self.cols as f64 / 2.0) * self.step
    }
    /// 幅位置（中央から mm）の、左の端からの升目の数
    pub fn col(&self, x: f64) -> f64 {
        x / self.step + self.cols as f64 / 2.0
    }
}

/// 筋 1 つ: 同じ幅位置で続いた所。
#[derive(Clone, Debug, PartialEq)]
pub struct Streak {
    /// 幅位置（中央から mm。負は OS の側。x0 以上 x1 未満）
    pub x0: f64,
    pub x1: f64,
    /// 始まり・終わりのロット（行の位置）
    pub from: usize,
    pub to: usize,
    /// 出たロットの数・欠陥の数
    pub lots: usize,
    pub n: i64,
    /// 見ている範囲の最後のロットまで続いている
    pub open: bool,
}

/// いちばん広い検査幅（mm）
pub fn widest(lots: &[Option<Lot>]) -> f64 {
    lots.iter().flatten().filter_map(|l| l.width).fold(0.0, f64::max)
}

/// 升目に数える（図の幅は、いちばん広いロットの検査幅）。step は FINE の倍数にそろえる。
pub fn grid(lots: &[Option<Lot>], pick: &Pick, step: f64) -> Grid {
    let by = (step / FINE).round().max(1.0) as i64;
    let step = by as f64 * FINE;
    let wide = pick.wide.unwrap_or_else(|| widest(lots));
    let half = ((wide / 2.0 / step).ceil() as i64).max(1);
    let cols = half as usize * 2;
    let rows: Vec<Vec<i64>> = lots
        .iter()
        .map(|l| {
            let mut r = vec![0; cols];
            for c in l.iter().flat_map(|l| l.cells.iter().filter(|c| pick.takes(l, c.0, c.1))) {
                // 検査範囲の外は端の升目に入れる
                r[(c.2.div_euclid(by) + half).clamp(0, half * 2 - 1) as usize] += c.3;
            }
            r
        })
        .collect();
    let max = rows.iter().flatten().copied().max().unwrap_or(0);
    Grid { step, cols, rows, known: lots.iter().map(Option::is_some).collect(), max }
}

/// 筋とみなすロットの数・途中に空いてよいロットの数・升目の数の下限。
const RUN: usize = 3;
const HOLE: usize = 1;
const LEAST: i64 = 2;

/// 続いている筋（続いたロットの多い順、同じなら欠陥の多い順）。
///
/// 升目が「濃い」とは、2 件以上で、そのロットの 1 升あたりの平均の 3 倍以上のこと（全体に多いロットを筋と見誤らない）。
/// 濃い升目が 3 ロット以上続けば筋（間の 1 ロットの空きは続きとみなす。位置の分からないロットは、無い物として飛ばす）。隣り合う升目に続く同じ時期の筋は 1 つにまとめる。
pub fn streaks(g: &Grid) -> Vec<Streak> {
    let dense: Vec<Vec<bool>> = g
        .rows
        .iter()
        .map(|r| {
            let mean = r.iter().sum::<i64>() as f64 / g.cols.max(1) as f64;
            r.iter().map(|&n| n >= LEAST && n as f64 >= mean * 3.0).collect()
        })
        .collect();
    let mut out: Vec<Streak> = vec![];
    // 位置の分かるロットだけで数えた、行の順
    let rank: Vec<usize> = g.known.iter().scan(0, |n, k| Some(std::mem::replace(n, *n + *k as usize))).collect();
    for c in 0..g.cols {
        let hits: Vec<usize> = (0..g.rows.len()).filter(|&r| dense[r][c]).collect();
        for run in hits.chunk_by(|a, b| rank[*b] - rank[*a] <= HOLE + 1).filter(|run| run.len() >= RUN) {
            let (from, to) = (run[0], run[run.len() - 1]);
            let n = run.iter().map(|&r| g.rows[r][c]).sum::<i64>();
            let (x0, x1) = (g.left(c), g.left(c + 1));
            // 左隣の升目の筋と時期が重なれば、升目の境をまたいだ 1 つの筋
            match out.iter_mut().find(|s| (s.x1 - x0).abs() < 1e-6 && s.from <= to && from <= s.to) {
                Some(s) => {
                    s.x1 = x1;
                    s.from = s.from.min(from);
                    s.to = s.to.max(to);
                    s.lots = s.lots.max(run.len());
                    s.n += n;
                }
                None => out.push(Streak { x0, x1, from, to, lots: run.len(), n, open: false }),
            }
        }
    }
    let last = g.known.iter().rposition(|k| *k);
    for s in &mut out {
        s.open = Some(s.to) == last;
    }
    out.sort_by(|a, b| b.lots.cmp(&a.lots).then(b.n.cmp(&a.n)).then(a.x0.total_cmp(&b.x0)));
    out
}

/// 位置を別の向きで見た筋 others の中で、筋 s と同じ時期に、中央から同じだけ離れた所（OS・DS は問わない）で続いたロットの数。無ければ 0。
/// 設備にかけたときの向きへ直すと長くそろうようになったか（なら、その設備で付いた疑い）を比べる
pub fn rival(s: &Streak, others: &[Streak]) -> usize {
    let off = |t: &Streak| t.x0.abs().min(t.x1.abs());
    let same = |t: &&Streak| t.from <= s.to && s.from <= t.to && (off(t) - off(s)).abs() < (s.x1 - s.x0).max(t.x1 - t.x0);
    others.iter().filter(same).map(|t| t.lots).max().unwrap_or(0)
}

/// 分類の一覧（名前で合わせ、多い順）。→ (分類, 数)
pub fn kinds(lots: &[Option<Lot>]) -> Vec<(Kind, i64)> {
    let mut at: HashMap<&str, (&Kind, i64)> = HashMap::new();
    for l in lots.iter().flatten() {
        for c in &l.cells {
            if let Some(k) = l.kinds.get(c.1) {
                at.entry(&k.name).or_insert((k, 0)).1 += c.3;
            }
        }
    }
    let mut v: Vec<(Kind, i64)> = at.into_values().map(|(k, n)| (k.clone(), n)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.name.cmp(&b.0.name)));
    v
}

/// 列 `@pos` の値を作る: `{"w": 検査幅, "k": [[名前, 色, 記号]], "c": [[面, 分類の位置, 升目, 数]]}`。
pub fn value(width: Option<f64>, kinds: &[Kind], cells: &BTreeMap<(i64, usize, i64), i64>) -> String {
    serde_json::json!({
        "w": width,
        "k": kinds.iter().map(|k| (&k.name, &k.color, &k.mark)).collect::<Vec<_>>(),
        "c": cells.iter().map(|(k, n)| (k.0, k.1, k.2, n)).collect::<Vec<_>>(),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lot(cells: &[(i64, usize, i64, i64)]) -> Option<Lot> {
        let k = |n: &str| Kind { name: n.into(), ..Default::default() };
        Some(Lot { width: Some(1000.0), kinds: vec![k("傷"), k("穴")], cells: cells.to_vec() })
    }

    #[test]
    fn the_value_comes_back_as_it_was() {
        let k = [Kind { name: "傷".into(), color: "#f00".into(), mark: "▲".into() }];
        let s = value(Some(1650.0), &k, &BTreeMap::from([((1, 0, 32), 5)]));
        let l = parse(&s).unwrap();
        assert_eq!((l.width, l.cells.as_slice(), l.kinds.as_slice()), (Some(1650.0), &[(1, 0, 32, 5)][..], &k[..]));
        assert!(parse("").is_none(), "読めなかったロットは 0 件ではない");
    }

    #[test]
    fn cells_are_counted_by_side_and_kind() {
        let lots = [lot(&[(0, 0, -50, 2), (0, 1, -49, 3), (1, 0, 49, 7)]), None];
        let g = grid(&lots, &Pick::default(), 20.0);
        assert_eq!((g.step, g.cols, g.max), (20.0, 50, 7));
        assert_eq!((g.rows[0][0], g.rows[0][49], g.rows[1].iter().sum::<i64>()), (5, 7, 0));
        assert_eq!((g.left(0), g.left(25), g.col(-500.0), g.col(0.0)), (-500.0, 0.0, 0.0, 25.0));
        let front = grid(&lots, &Pick { side: Some(0), kind: Some("傷".into()), ..Default::default() }, 20.0);
        assert_eq!((front.rows[0][0], front.rows[0][49]), (2, 0));
        assert_eq!(kinds(&lots)[0], (Kind { name: "傷".into(), ..Default::default() }, 9));
        assert_eq!(grid(&[lot(&[(0, 0, -53, 1)])], &Pick::default(), 20.0).rows[0][0], 1, "検査範囲の外は端に");
    }

    #[test]
    fn positions_are_held_from_the_center() {
        // 両端を 20 mm ずつ切り落としても（1000 → 960）、中央からの位置は変わらない
        assert_eq!((bin(325.0, 1000.0), bin(305.0, 960.0)), (-18, -18));
        assert_eq!((bin(499.9, 1000.0), bin(500.0, 1000.0)), (-1, 0));
        assert_eq!(across(-180.0, -160.0), "OS側 160〜180mm");
        assert_eq!(across(-20.0, 0.0), "OS側 0〜20mm", "中央ちょうどを -0 と書かない");
        assert_eq!((across(0.0, 20.0), across(-20.0, 20.0)), ("DS側 0〜20mm".into(), "中央（OS 20〜DS 20mm）".into()));
        // 回してかければ OS と DS が、裏返れば面が入れ替わる。2 度で元どおり
        let l = lot(&[(0, 1, bin(325.0, 1000.0), 4)]).unwrap();
        let p = Pose { turned: true, flipped: true };
        assert_eq!(l.at(p).cells, [(1, 1, bin(1000.0 - 325.0 - 0.01, 1000.0), 4)]);
        assert_eq!((l.at(p).at(p), l.at(Pose::default())), (l.clone(), l));
    }

    #[test]
    fn a_position_that_goes_on_is_a_streak() {
        // OS 側 160〜180 mm（端から 320〜340）に 2 行目から 6 行目まで（4 行目は空き）。境をまたぐ隣の升目も 1 つに。ほかの升目は 1 件ずつ
        let lots: Vec<_> = (0..8)
            .map(|r| {
                let mut c = vec![(0, 0, -45, 1), (0, 0, 30, 1)];
                if (1..=5).contains(&r) && r != 3 {
                    c.push((0, 0, -18, 4));
                    c.push((0, 0, -16, 3));
                }
                lot(&c)
            })
            .collect();
        let s = streaks(&grid(&lots, &Pick::default(), 20.0));
        assert_eq!(s.len(), 1, "{s:?}");
        assert_eq!((s[0].x0, s[0].x1, s[0].from, s[0].to, s[0].lots, s[0].n, s[0].open), (-180.0, -140.0, 1, 5, 4, 28, false));
        assert!(streaks(&grid(&lots[..6], &Pick::default(), 20.0))[0].open, "最後のロットまで続いている");
        // 位置の分からないロットが 3 つ挟まっても、筋は切れない（分かる 2 ロットが 0 件なら切れる）
        let mut gap = lots.clone();
        gap.splice(4..4, [None, None, None]);
        gap.truncate(9);
        let s = streaks(&grid(&gap, &Pick::default(), 20.0));
        assert_eq!((s.len(), s[0].from, s[0].to, s[0].lots, s[0].open), (1, 1, 8, 4, true));
        // 位置を別の向きで見た並びとの比べ: 同じ時期に、中央から同じだけ離れた所（反対側でも）で続いた長さ
        let at = |x0: f64, from, to, lots| Streak { x0, x1: x0 + 20.0, from, to, lots, n: 9, open: false };
        let others = [at(160.0, 2, 4, 3), at(-180.0, 6, 9, 4), at(300.0, 0, 9, 9)];
        assert_eq!(rival(&at(-180.0, 1, 5, 5), &others), 3, "反対側で 3 ロット");
        assert_eq!(rival(&at(-180.0, 1, 7, 7), &others), 4);
        assert_eq!(rival(&at(40.0, 0, 9, 9), &others), 0);
        // どこも同じように多いロットの並びは筋ではない
        let busy: Vec<_> = (0..5).map(|_| lot(&(-50..50).map(|b| (0, 0, b, 5)).collect::<Vec<_>>())).collect();
        assert!(streaks(&grid(&busy, &Pick::default(), 20.0)).is_empty());
    }
}
