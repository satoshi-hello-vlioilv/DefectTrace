//! 欠陥の傾向: ロットごとの分類別の欠陥数を、日・週・月・ロットなどの区切りにまとめ、分類などで積む（グラフの数）。
//!
//! 読むのはロット表と同じ値（lotlist の列 `@class|*`・検査長）なので、1 度読んだロットは作業場所の覚えから出る。ここは数を作るだけ。
//! 比べ方は 3 つ: 件数・1 ロットあたり・検査長 1,000 m あたり（長さの違うロットを公平に比べる）。

use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// ロット 1 つの値。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lot {
    pub path: String,
    /// フォルダの名前（2026_10_25_22_03_53）
    pub name: String,
    pub eq: String,
    pub lot_no: String,
    pub material: String,
    /// 検査長（m）。無ければ None
    pub len_m: Option<f64>,
    pub kinds: Vec<Part>,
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
}

/// 積み分け。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Kind,
    Eq,
    Material,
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
    /// ロットの番号（渡した並びの位置。時刻の順）
    pub lots: Vec<usize>,
    pub count: i64,
    pub len_m: f64,
    /// series の順の件数
    pub by: Vec<i64>,
    /// 検査長の無いロットの数（1,000 m あたりの数から除いた）
    pub no_len: usize,
    /// series の順の、検査長のあるロットだけの件数（1,000 m あたりの分子）
    by_len: Vec<i64>,
}

impl Bin {
    /// 積む物 k の高さ（出せないときは None: 検査長が無い）。
    pub fn value(&self, k: usize, m: Metric) -> Option<f64> {
        match m {
            Metric::Count => Some(self.by[k] as f64),
            Metric::PerLot => (!self.lots.is_empty()).then(|| self.by[k] as f64 / self.lots.len() as f64),
            Metric::PerKm => (self.len_m > 0.0).then(|| self.by_len[k] as f64 / self.len_m * 1000.0),
        }
    }
    /// 棒の高さ（shown の物だけ）。
    pub fn total(&self, shown: &[usize], m: Metric) -> Option<f64> {
        shown.iter().map(|&k| self.value(k, m)).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Trend {
    pub series: Vec<Series>,
    pub bins: Vec<Bin>,
}

/// 凡例に名前を出す数。それより少ない物は「ほか」にまとめる（色を見分けられる数まで）。
pub const TOP: usize = 7;
pub const REST: &str = "@rest";

fn date_of(name: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(name.get(..10)?, "%Y_%m_%d").ok()
}

/// 区切りの鍵（並びの順にもなる）・名前・短い名前。
fn bin_of(l: &Lot, by: By) -> Option<(String, String, String)> {
    let d = date_of(&l.name)?;
    Some(match by {
        By::Lot => {
            let t = l.name.get(11..16).unwrap_or("").replace('_', ":");
            // 短い名前は時刻（同じロットNo を続けて検査しても見分けられ、狭い棒の下にも入る）
            (format!("{}|{}", l.name, l.path), format!("{} {t} {}", d.format("%Y/%m/%d"), l.lot_no).trim_end().to_string(), t)
        }
        By::Day => (d.format("%Y%m%d").to_string(), d.format("%Y/%m/%d").to_string(), format!("{}/{}", d.month(), d.day())),
        By::Week => {
            let a = d - chrono::Days::new(d.weekday().num_days_from_monday() as u64);
            (a.format("%Y%m%d").to_string(), format!("{} の週", a.format("%Y/%m/%d")), format!("{}/{}〜", a.month(), a.day()))
        }
        By::Month => (d.format("%Y%m").to_string(), d.format("%Y/%m").to_string(), format!("{}/{}", d.format("%y"), d.month())),
    })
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
        }
    };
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
        .filter(|(_, p)| p.n > 0)
        .map(|(key, p)| Series { key, name: p.name, color: p.color, mark: p.mark, total: p.n })
        .collect();
    series.sort_by(|a, b| b.total.cmp(&a.total).then(a.name.cmp(&b.name)));
    if series.len() > TOP + 1 {
        let rest: i64 = series.drain(TOP..).map(|s| s.total).sum();
        series.push(Series { key: REST.into(), name: "ほか".into(), color: String::new(), mark: String::new(), total: rest });
    }
    let at = |name: &str| series.iter().position(|s| s.key == name).or_else(|| series.iter().position(|s| s.key == REST));
    let mut bins: BTreeMap<String, Bin> = BTreeMap::new();
    let empty = |label: String, short: String| Bin {
        label,
        short,
        lots: vec![],
        count: 0,
        len_m: 0.0,
        by: vec![0; series.len()],
        no_len: 0,
        by_len: vec![0; series.len()],
    };
    for (i, l) in lots.iter().enumerate() {
        let Some((key, label, short)) = bin_of(l, by) else { continue };
        let b = bins.entry(key).or_insert_with(|| empty(label, short));
        b.lots.push(i);
        let len = l.len_m.filter(|x| *x > 0.0);
        match len {
            Some(x) => b.len_m += x,
            None => b.no_len += 1,
        }
        for Part { name, n, .. } in part(l) {
            b.count += n;
            if let Some(k) = at(&name) {
                b.by[k] += n;
                if len.is_some() {
                    b.by_len[k] += n;
                }
            }
        }
    }
    fill_gaps(&mut bins, lots, by, empty);
    let mut bins: Vec<Bin> = bins.into_values().collect();
    for b in &mut bins {
        b.lots.sort_by(|x, y| lots[*x].name.cmp(&lots[*y].name));
    }
    Trend { series, bins }
}

/// ロットの無い日・週・月を足す（合わせて 400 本まで）。
fn fill_gaps(bins: &mut BTreeMap<String, Bin>, lots: &[Lot], by: By, empty: impl Fn(String, String) -> Bin) {
    let days: Vec<NaiveDate> = lots.iter().filter_map(|l| date_of(&l.name)).collect();
    let (Some(a), Some(b)) = (days.iter().min(), days.iter().max()) else { return };
    let span = (*b - *a).num_days();
    let step = match by {
        By::Lot => return,
        By::Day => 1,
        By::Week => 7,
        By::Month => 28,
    };
    if span / step > 400 {
        return;
    }
    for d in a.iter_days().take_while(|d| d <= b) {
        let l = Lot { name: d.format("%Y_%m_%d").to_string(), ..Default::default() };
        if let Some((k, label, short)) = bin_of(&l, by) {
            bins.entry(k).or_insert_with(|| empty(label, short));
        }
    }
}

/// 画面・試験で見る形。
impl Trend {
    pub fn json(&self) -> Value {
        json!({"series": self.series.iter().map(|s| json!({"name": s.name, "total": s.total})).collect::<Vec<_>>(),
               "bins": self.bins.iter().map(|b| json!({"label": b.label, "lots": b.lots.len(), "count": b.count, "by": b.by})).collect::<Vec<_>>()})
    }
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
