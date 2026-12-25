//! 欠陥の傾向: ロットごとの分類別の欠陥数を、日・週・月・ロットなどの区切りにまとめ、分類などで積む（グラフの数）。
//!
//! 読むのはロット表と同じ値（lotlist の列 `@class|*`・検査長）なので、1 度読んだロットは作業場所の覚えから出る。ここは数を作るだけ。
//! 比べ方は 3 つ: 件数・1 ロットあたり・検査長 1,000 m あたり（長さの違うロットを公平に比べる）。

use chrono::{Datelike, NaiveDate};
use serde_json::Value;
use std::collections::BTreeMap;

/// ロット 1 つの値。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lot {
    pub path: String,
    /// フォルダの名前（2026_10_25_22_03_53）
    pub name: String,
    pub eq: String,
    pub key: crate::quality::history::Key,
    pub material: String,
    /// 検査長（m）。無ければ None
    pub len_m: Option<f64>,
    pub kinds: Vec<Part>,
    /// 設備の履歴: 通った設備（工程のまとまりの順・まとまり・まとまりの中の順・設備）
    pub via: Vec<Via>,
    /// 設備の履歴で分ける値（指定した工程の設備・実績の項目の値）
    pub own: String,
}

/// 通った設備 1 つ。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Via {
    pub at: (usize, usize),
    pub group: String,
    pub eq: String,
}

/// 1 つの分類の数。記号は MAP と同じ物（● ▲ ■ ★ など。同じ分類は、どの画面でも同じ色と形）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub color: String,
    pub mark: String,
    pub n: i64,
}

/// 分類別の数の列（lotlist の `@class|*`）の値 → kinds。
pub fn kinds_of(s: &str) -> Vec<Part> {
    let v: Value = serde_json::from_str(s).unwrap_or(Value::Null);
    let t = |x: &Value| x.as_str().unwrap_or("").to_string();
    v.as_array()
        .into_iter()
        .flatten()
        .map(|r| Part { name: t(&r[1]), color: t(&r[2]), mark: t(&r[4]), n: r[3].as_i64().unwrap_or(0) })
        .collect()
}

/// 横の区切り。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Lot,
    Day,
    Week,
    Month,
    /// 通った設備（1 つのロットは、通った設備の全部に数える）
    Machine,
}

/// 積み分け。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Kind,
    Eq,
    Material,
    /// 設備の履歴で分ける値（Lot::own）
    Own,
}

/// 縦の数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Count,
    PerLot,
    PerKm,
}

/// 積む物 1 つ（凡例）。
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub key: String,
    pub name: String,
    /// 分類の色（検査計の設定）。設備・材質では空（画面が決める）
    pub color: String,
    pub mark: String,
    pub total: i64,
}

/// 横の 1 本。
#[derive(Clone, Debug, PartialEq)]
pub struct Bin {
    pub label: String,
    /// 目盛りの下に出す短い名前
    pub short: String,
    /// 目盛りのいちばん下にまとめて出す名前（日付・工程のまとまり。隣り合う同じ名前は 1 つに。無ければ空）
    pub group: String,
    /// ロットの番号（渡した並びの位置。時刻の順）
    pub lots: Vec<usize>,
    pub count: i64,
    pub len_m: f64,
    /// series の順の件数
    pub by: Vec<i64>,
    /// series の順の、その物のロットの数（分類では、どのロットにも全部の分類があるので lots と同じ）
    pub lots_by: Vec<usize>,
    /// 検査長の無いロットの数（1,000 m あたりの数から除いた）
    pub no_len: usize,
    /// series の順の、検査長のあるロットだけの件数と検査長（1,000 m あたりの分子と分母）
    by_len: Vec<i64>,
    len_by: Vec<f64>,
    /// ロットごとに 1 つの物（設備・材質など）で分けている
    whole: bool,
}

impl Bin {
    /// 物 k の高さ（出せないときは None: その物のロットが無い・検査長が無い）。
    pub fn value(&self, k: usize, m: Metric) -> Option<f64> {
        self.total(&[k], m)
    }
    /// shown の物を合わせた高さ。割る数は、ロットごとに 1 つの物で分けているなら shown の物のロットの分だけ、分類なら全部のロットの分。
    pub fn total(&self, shown: &[usize], m: Metric) -> Option<f64> {
        let n = |v: &[i64]| shown.iter().map(|&k| v[k]).sum::<i64>() as f64;
        let per = |up: f64, down: f64| (down > 0.0).then(|| up / down);
        match m {
            Metric::Count => Some(n(&self.by)),
            Metric::PerLot if self.whole => per(n(&self.by), shown.iter().map(|&k| self.lots_by[k]).sum::<usize>() as f64),
            Metric::PerLot => per(n(&self.by), self.lots.len() as f64),
            Metric::PerKm if self.whole => per(n(&self.by_len) * 1000.0, shown.iter().map(|&k| self.len_by[k]).sum()),
            Metric::PerKm => per(n(&self.by_len) * 1000.0, self.len_m),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Trend {
    pub series: Vec<Series>,
    pub bins: Vec<Bin>,
    /// ロットごとに 1 つの物（設備・材質など）で分けている
    pub whole: bool,
}

impl Trend {
    /// 積まずに横に並べる（設備・材質ごとの「1 ロットあたり」は、割る数がそれぞれ違うので、足し合わせても意味が無い。
    /// 並べれば、どれが悪いかをそのまま比べられる）
    pub fn apart(&self, m: Metric) -> bool {
        self.whole && m != Metric::Count && self.series.len() > 1
    }
}

/// 凡例に名前を出す数。それより少ない物は「ほか」にまとめる（色を見分けられる数まで）。
pub const TOP: usize = 7;
pub const REST: &str = "@rest";

fn date_of(name: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(name.get(..10)?, "%Y_%m_%d").ok()
}

/// 区切り 1 つ: 鍵（並びの順にもなる）・名前・短い名前・まとめる名前。
struct Slot {
    key: String,
    label: String,
    short: String,
    group: String,
}

/// ロットの入る区切り（設備では、通った設備の全部。ほかは 1 つ）。
fn slots(l: &Lot, by: By) -> Vec<Slot> {
    if by == By::Machine {
        // 同じ設備を 2 度通っても 1 度だけ数える
        let mut seen: Vec<&Via> = vec![];
        for v in &l.via {
            if !seen.iter().any(|x| x.eq == v.eq) {
                seen.push(v);
            }
        }
        let slot = |v: &Via| Slot {
            key: format!("{:04}|{:04}|{}", v.at.0, v.at.1, v.eq),
            label: format!("{} › {}", v.group, v.eq),
            short: v.eq.clone(),
            group: v.group.clone(),
        };
        return seen.into_iter().map(slot).collect();
    }
    let Some(d) = date_of(&l.name) else { return vec![] };
    let group = if by == By::Lot { d.format("%m/%d").to_string() } else { String::new() };
    let (key, label, short) = day_slot(l, by, d);
    vec![Slot { key, label, short, group }]
}

fn day_slot(l: &Lot, by: By, d: NaiveDate) -> (String, String, String) {
    match by {
        By::Lot | By::Machine => {
            let t = l.name.get(11..16).unwrap_or("").replace('_', ":");
            // 短い名前は時刻（同じロットNo を続けて検査しても見分けられ、狭い棒の下にも入る）
            (format!("{}|{}", l.name, l.path), format!("{} {t} {}", d.format("%Y/%m/%d"), l.key.no).trim_end().to_string(), t)
        }
        By::Day => (d.format("%Y%m%d").to_string(), d.format("%Y/%m/%d").to_string(), format!("{}/{}", d.month(), d.day())),
        By::Week => {
            let a = d - chrono::Days::new(d.weekday().num_days_from_monday() as u64);
            (a.format("%Y%m%d").to_string(), format!("{} の週", a.format("%Y/%m/%d")), format!("{}/{}〜", a.month(), a.day()))
        }
        By::Month => (d.format("%Y%m").to_string(), d.format("%Y/%m").to_string(), format!("{}/{}", d.format("%y"), d.month())),
    }
}

/// まとめる。日・週・月では、ロットの無い区切りも 0 の棒として残す（間が詰まって増減を見誤らない。長すぎる範囲では残さない）。
pub fn build(lots: &[Lot], by: By, split: Split) -> Trend {
    // 積む物: 数の多い順。TOP を超えた分は「ほか」
    let part = |l: &Lot| -> Vec<Part> {
        let n = || l.kinds.iter().map(|k| k.n).sum();
        let one =
            |s: &str| vec![Part { name: if s.is_empty() { "（不明）".into() } else { s.to_string() }, n: n(), ..Default::default() }];
        match split {
            Split::Kind => l.kinds.clone(),
            Split::Eq => one(&l.eq),
            Split::Material => one(&l.material),
            Split::Own => one(&l.own),
        }
    };
    let whole = split != Split::Kind;
    // 分類の番号は設備によって別の名前のことがあるので、名前で合わせる
    let mut sum: BTreeMap<String, Part> = BTreeMap::new();
    for l in lots {
        for p in part(l) {
            let e = sum.entry(p.name.clone()).or_insert(Part { n: 0, ..p.clone() });
            e.n += p.n;
        }
    }
    let mut series: Vec<Series> = sum
        .into_iter()
        // 設備・材質は、欠陥が 0 でも「0 だった」と分かるように残す
        .filter(|(_, p)| p.n > 0 || whole)
        .map(|(key, p)| Series { key, name: p.name, color: p.color, mark: p.mark, total: p.n })
        .collect();
    series.sort_by(|a, b| b.total.cmp(&a.total).then(a.name.cmp(&b.name)));
    if series.len() > TOP + 1 {
        let rest: i64 = series.drain(TOP..).map(|s| s.total).sum();
        series.push(Series { key: REST.into(), name: "ほか".into(), color: String::new(), mark: String::new(), total: rest });
    }
    if whole {
        // 設備・材質は名前の順（数の順では、絞り込みのたびに並びが入れ替わって見比べにくい）。「ほか」は最後
        series.sort_by(|a, b| (a.key == REST).cmp(&(b.key == REST)).then_with(|| crate::pyfmt::natcmp(&a.name, &b.name)));
    }
    let at = |name: &str| series.iter().position(|s| s.key == name).or_else(|| series.iter().position(|s| s.key == REST));
    let mut bins: BTreeMap<String, Bin> = BTreeMap::new();
    let empty = |s: Slot| Bin {
        label: s.label,
        short: s.short,
        group: s.group,
        lots: vec![],
        count: 0,
        len_m: 0.0,
        by: vec![0; series.len()],
        lots_by: vec![0; series.len()],
        no_len: 0,
        by_len: vec![0; series.len()],
        len_by: vec![0.0; series.len()],
        whole,
    };
    for (i, l) in lots.iter().enumerate() {
        let len = l.len_m.filter(|x| *x > 0.0);
        for slot in slots(l, by) {
            let b = bins.entry(slot.key.clone()).or_insert_with(|| empty(slot));
            b.lots.push(i);
            match len {
                Some(x) => b.len_m += x,
                None => b.no_len += 1,
            }
            for Part { name, n, .. } in part(l) {
                b.count += n;
                if let Some(k) = at(&name) {
                    b.by[k] += n;
                    b.lots_by[k] += 1;
                    if let Some(x) = len {
                        b.by_len[k] += n;
                        b.len_by[k] += x;
                    }
                }
            }
        }
    }
    fill_gaps(&mut bins, lots, by, empty);
    let mut bins: Vec<Bin> = bins.into_values().collect();
    for b in &mut bins {
        b.lots.sort_by(|x, y| lots[*x].name.cmp(&lots[*y].name));
    }
    Trend { series, bins, whole }
}

/// ロットの無い日・週・月を足す（合わせて 400 本まで）。
fn fill_gaps(bins: &mut BTreeMap<String, Bin>, lots: &[Lot], by: By, empty: impl Fn(Slot) -> Bin) {
    let days: Vec<NaiveDate> = lots.iter().filter_map(|l| date_of(&l.name)).collect();
    let (Some(a), Some(b)) = (days.iter().min(), days.iter().max()) else { return };
    let span = (*b - *a).num_days();
    let step = match by {
        By::Lot | By::Machine => return,
        By::Day => 1,
        By::Week => 7,
        By::Month => 28,
    };
    if span / step > 400 {
        return;
    }
    for d in a.iter_days().take_while(|d| d <= b) {
        let l = Lot { name: d.format("%Y_%m_%d").to_string(), ..Default::default() };
        for s in slots(&l, by) {
            bins.entry(s.key.clone()).or_insert_with(|| empty(s));
        }
    }
}

/// 分ける値の段（実績の項目）: 種類が多い数は 4 つの範囲に分ける（ロットの数がそろう所で切る）。ほかはそのまま。
pub fn classes(vals: &[String]) -> Vec<String> {
    let nums: Vec<Option<f64>> = vals.iter().map(|v| v.replace(',', "").parse::<f64>().ok()).collect();
    let mut sorted: Vec<f64> = nums.iter().flatten().copied().collect();
    let filled = vals.iter().filter(|v| !v.is_empty()).count();
    sorted.sort_by(f64::total_cmp);
    let mut kinds = sorted.clone();
    kinds.dedup();
    if sorted.len() < filled || kinds.len() <= TOP {
        return vals.to_vec();
    }
    let mut cuts: Vec<f64> = (1..4).map(|i| sorted[sorted.len() * i / 4]).collect();
    cuts.dedup();
    let name = |v: f64| match cuts.iter().position(|c| v < *c) {
        Some(0) => format!("{} 未満", cuts[0]),
        Some(i) => format!("{}〜{}", cuts[i - 1], cuts[i]),
        None => format!("{} 以上", cuts[cuts.len() - 1]),
    };
    nums.iter().map(|n| n.map(name).unwrap_or_default()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lot(name: &str, eq: &str, len: Option<f64>, k: &[(&str, i64)]) -> Lot {
        Lot {
            path: format!("/{eq}/{name}"),
            name: name.into(),
            eq: eq.into(),
            len_m: len,
            kinds: k.iter().map(|(n, c)| Part { name: n.to_string(), n: *c, ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn lots_are_summed_by_day_and_empty_days_stay() {
        let lots = [
            lot("2026_10_25_22_03_53", "LS3", Some(3000.0), &[("穴", 6), ("汚れ", 2)]),
            lot("2026_10_23_01_00_00", "LS3", Some(1000.0), &[("穴", 1)]),
            lot("2026_10_25_08_15_00", "LS4", None, &[("穴", 4)]),
        ];
        let t = build(&lots, By::Day, Split::Kind);
        assert_eq!(t.series.iter().map(|s| (s.name.as_str(), s.total)).collect::<Vec<_>>(), [("穴", 11), ("汚れ", 2)]);
        assert_eq!(t.bins.iter().map(|b| (b.short.as_str(), b.count)).collect::<Vec<_>>(), [("10/23", 1), ("10/24", 0), ("10/25", 12)]);
        let b = &t.bins[2];
        assert_eq!(b.lots, [2, 0], "時刻の順");
        assert_eq!(b.total(&[0, 1], Metric::PerLot), Some(6.0));
        // 検査長の無いロットは、分子からも分母からも除く
        assert_eq!((b.total(&[0, 1], Metric::PerKm), b.no_len), (Some(8.0 / 3.0), 1));
        assert_eq!(t.bins[1].total(&[0], Metric::PerKm), None, "ロットの無い日は 0 ではなく「無い」");
        assert_eq!(build(&lots, By::Lot, Split::Eq).bins.len(), 3);
        assert_eq!(build(&lots, By::Week, Split::Eq).bins.len(), 1);
        assert_eq!(build(&lots, By::Month, Split::Eq).series[0].name, "LS3");
    }

    #[test]
    fn a_lot_counts_for_every_machine_it_passed() {
        let via = |l: &[(usize, usize, &str, &str)]| {
            l.iter().map(|v| Via { at: (v.0, v.1), group: v.2.into(), eq: v.3.into() }).collect::<Vec<_>>()
        };
        let mut a = lot("2026_10_25_22_03_53", "LS3", Some(1000.0), &[("穴", 6)]);
        a.via = via(&[(0, 0, "熱間", "HOT"), (1, 1, "冷間", "CM2"), (1, 1, "冷間", "CM2")]);
        let mut b = lot("2026_10_26_22_03_53", "LS3", Some(1000.0), &[("穴", 1)]);
        b.via = via(&[(0, 0, "熱間", "HOT"), (1, 0, "冷間", "CM1")]);
        let t = build(&[a, b], By::Machine, Split::Kind);
        let got: Vec<_> = t.bins.iter().map(|b| (b.group.as_str(), b.short.as_str(), b.lots.len(), b.count)).collect();
        assert_eq!(got, [("熱間", "HOT", 2, 7), ("冷間", "CM1", 1, 1), ("冷間", "CM2", 1, 6)], "工程の順・2 度通っても 1 度");
        assert_eq!(t.series[0].total, 7, "合計はロットを重ねて数えない");
    }

    #[test]
    fn machines_are_compared_by_their_own_lots() {
        let own = |name: &str, own: &str, n| Lot { own: own.into(), ..lot(name, "LS3", Some(1000.0), &[("穴", n)]) };
        // 同じ日に DC1 が 3 ロット（計 3 件）・DC2 が 1 ロット（3 件）・DC3 が 1 ロット（0 件）
        let lots = [
            own("2026_10_25_01_00_00", "DC1", 1),
            own("2026_10_25_02_00_00", "DC1", 1),
            own("2026_10_25_03_00_00", "DC1", 1),
            own("2026_10_25_04_00_00", "DC2", 3),
            own("2026_10_25_05_00_00", "DC3", 0),
        ];
        let t = build(&lots, By::Day, Split::Own);
        assert_eq!(t.series.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["DC1", "DC2", "DC3"], "0 件の設備も残す");
        let b = &t.bins[0];
        let each: Vec<_> = (0..3).map(|k| b.value(k, Metric::PerLot)).collect();
        assert_eq!(each, [Some(1.0), Some(3.0), Some(0.0)], "その設備を通ったロットの数で割る");
        assert_eq!(b.value(1, Metric::PerKm), Some(3.0));
        assert_eq!((b.total(&[0, 1, 2], Metric::PerLot), b.total(&[0, 1], Metric::PerLot)), (Some(1.2), Some(1.5)));
        assert_eq!((t.apart(Metric::PerLot), t.apart(Metric::Count)), (true, false));
        assert!(!build(&lots, By::Day, Split::Kind).apart(Metric::PerLot));
    }

    #[test]
    fn many_numbers_are_cut_into_even_ranges() {
        let v: Vec<String> = (0..40).map(|i| (100 + i * 10).to_string()).chain([String::new()]).collect();
        let c = classes(&v);
        assert_eq!((c[0].as_str(), c[15].as_str(), c[39].as_str(), c[40].as_str()), ("200 未満", "200〜300", "400 以上", ""));
        let few = ["甲", "乙", ""].map(String::from);
        assert_eq!(classes(&few), few);
        let kinds = ["0.3", "0.5", "0.3"].map(String::from);
        assert_eq!(classes(&kinds), kinds, "種類の少ない数はそのまま");
    }

    #[test]
    fn many_kinds_are_gathered_into_the_rest() {
        let names: Vec<String> = (0..12).map(|i| format!("k{i}")).collect();
        let k: Vec<(&str, i64)> = names.iter().enumerate().map(|(i, n)| (n.as_str(), 100 - i as i64)).collect();
        let t = build(&[lot("2026_10_25_22_03_53", "LS3", None, &k)], By::Day, Split::Kind);
        assert_eq!((t.series.len(), t.series[TOP].name.as_str()), (TOP + 1, "ほか"));
        assert_eq!(t.bins[0].by.iter().sum::<i64>(), t.bins[0].count, "まとめても合計は減らない");
        assert!(build(&[], By::Day, Split::Kind).bins.is_empty());
        assert!(build(&[lot("work", "LS3", None, &[("a", 1)])], By::Day, Split::Kind).bins.is_empty(), "日の分からない物は出さない");
    }

    #[test]
    fn the_class_column_is_read_back() {
        assert_eq!(kinds_of(r##"[["1","穴","#d00",3,"★"]]"##), [Part { name: "穴".into(), color: "#d00".into(), mark: "★".into(), n: 3 }]);
        assert!(kinds_of("").is_empty());
    }
}
