//! 並び・まとめ（LotScope の「表の見せ方 › 並び・まとめ」と同じ。表ごとにこの PC が覚える）。
//!
//! まとめる列を上の段から順に選ぶ（例: 設備 → ロット番号）。段の列が並べ替えの先頭のキーになり（▲／▼）、
//! その下に見出しで決めた並べ替えが続く。値が同じ行が続くので、画面でまとまりを作る:
//! - 見出し行で区切る … まとまりごとに見出し（段の名前・値・件数・共通の値・畳む）。段の深さで字下げする。
//! - 同じ値の繰り返しを省く … まとめた列で、上の行（見出し）と同じ値を見せない（縦につながった面にする）。
//!
//! 段の値は「見えている値」（書式・読み替えの後の字）で見分ける（Excel のピボットと同じ）。ロット番号は大小・前後の空白を同じに、
//! 空のロット番号の行はまとめない。ここは画面に依らない計算（行の並べ直し・まとまりの一覧）と、覚えの形だけを持つ。

use super::columns::Format;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// 覚えの名前（表ごと: 表示列の対象 → 並び・まとめ）
pub const ARRANGE_KEY: &str = "tableArrange";
/// 畳んだまとまり（表ごと: 対象 → まとまりの鍵。開き直しても畳んだまま）
pub const COLLAPSED_KEY: &str = "tableCollapsed";
/// まとめる段の数の上限（並べ替えのキーの上限と同じ）
pub const MAX_LEVELS: usize = 4;
/// 表ごとに覚える畳んだまとまりの数（無くなった値が溜まり続けないように、新しく畳んだ方を残す）
pub const MAX_COLLAPSED: usize = 300;
/// ロット番号の段だけ: 並べ替えの順（そのロットのいちばん上の行の順）で集める
pub const LOT_ORDER: &str = "first";

/// まとめの見せ方: [鍵, 名前, 説明, 見出し行, 繰り返しを省く]（LotScope の LOOKS と同じ）
pub const LOOKS: [(&str, &str, &str, bool, bool); 4] = [
    ("plain", "並べるだけ", "値が同じ行を続けて並べるだけです（まとまりの切れ目に線を引きます）", false, false),
    ("heads", "見出し行", "まとまりごとに見出し（段の名前・値・件数・共通の値）を付け、押すと畳めます", true, false),
    ("merge", "繰り返しを省く", "まとめた列の同じ値を1つにし、縦につながった面で見せます（値の横に件数）", false, true),
    ("both", "見出し＋省く", "見出し行で区切り、中の行のまとめた列は面にして値を見せません", true, true),
];

fn asc() -> String {
    "asc".into()
}
fn yes() -> bool {
    true
}

/// まとめる段の 1 つ（dir: asc・desc・first〈ロット番号の段だけ〉）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub column: String,
    #[serde(default = "asc")]
    pub dir: String,
    #[serde(default)]
    pub lot: bool,
}

impl Level {
    pub fn new(column: &str, lot: bool) -> Level {
        Level { column: column.into(), dir: asc(), lot }
    }
}

/// 1 つの表の並び・まとめ（形は LotScope の tpa.lotlist.arrange.v1 の 1 件と同じ）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrange {
    #[serde(default)]
    pub levels: Vec<Level>,
    #[serde(default = "yes")]
    pub heads: bool,
    #[serde(default)]
    pub suppress: bool,
}

impl Default for Arrange {
    fn default() -> Self {
        Arrange { levels: vec![], heads: true, suppress: false }
    }
}

impl Arrange {
    /// 決まった形だけに直す（列の名前が空・重なりは外す・向きは決まった言葉・段は上限まで）。
    pub fn clean(mut self) -> Arrange {
        let mut seen = HashSet::new();
        self.levels.retain(|l| !l.column.is_empty() && seen.insert(l.column.clone()));
        self.levels.truncate(MAX_LEVELS);
        for l in &mut self.levels {
            if !matches!(l.dir.as_str(), "asc" | "desc" | LOT_ORDER) {
                l.dir = asc();
            }
        }
        self
    }
    /// 効いている段（この表にある列だけ）。
    pub fn active(&self, have: impl Fn(&str) -> bool) -> Vec<Level> {
        self.levels.iter().filter(|l| have(&l.column)).take(MAX_LEVELS).cloned().collect()
    }
    /// いまの見せ方の鍵（LOOKS の 1 つ）。
    pub fn look(&self) -> &'static str {
        LOOKS.iter().find(|x| x.3 == self.heads && x.4 == self.suppress).map_or("heads", |x| x.0)
    }
}

/// 段の向き（「並べ替えの順」で集められるのは、いちばん上の段のロット番号だけ。深い段で選ばれていたら ▲ として扱う）。
pub fn dir_of<'a>(l: &'a Level, depth: usize, lot_col: &str, lot_order_ok: bool) -> &'a str {
    let is_lot = l.lot || (!lot_col.is_empty() && l.column == lot_col);
    if l.dir == LOT_ORDER && !(depth == 0 && is_lot && lot_order_ok) {
        "asc"
    } else {
        &l.dir
    }
}

/// 並べ替えの鍵の見分け（中身の SortKey と同じ: 空欄は ""、数に読める字は数、ほかは前後の空白を除いた字）。
pub fn sort_key(v: &str) -> String {
    let s = v.trim();
    if !s.is_empty() && s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().all(|b| b"0123456789.eE+-".contains(&b)) {
        if let Ok(n) = s.parse::<f64>() {
            if n.is_finite() {
                return fmt_num(n);
            }
        }
    }
    s.to_string()
}

/// 数を JavaScript の String(n) と同じ形に（整数は小数点なし）。
fn fmt_num(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e21 {
        format!("{}", n as i128)
    } else {
        format!("{n}")
    }
}

/// 段の列の書式が値を丸めて見せるとき、中身にも同じ丸め方で並べさせる鍵の形（date・month・year・round:N。ほかは ""）。
pub fn level_key_kind(f: Option<&Format>) -> String {
    let Some(f) = f else { return String::new() };
    match f.kind.as_str() {
        "number" => {
            if f.decimals.trim().is_empty() {
                String::new()
            } else {
                format!("round:{}", f.decimals.trim().parse::<i64>().unwrap_or(0).clamp(0, 10))
            }
        }
        "datetime" => {
            let p = if f.pattern.is_empty() { "yyyy/MM/dd" } else { f.pattern.as_str() };
            // '…' で囲んだ字は書式の記号ではない
            let mut tokens = String::new();
            let mut quoted = false;
            for ch in p.chars() {
                if ch == '\'' {
                    quoted = !quoted;
                } else if !quoted {
                    tokens.push(ch);
                }
            }
            if tokens.contains(['H', 'h', 'm', 's']) || tokens.contains("tt") {
                String::new()
            } else if tokens.contains('d') {
                "date".into()
            } else if tokens.contains('M') {
                "month".into()
            } else if tokens.contains('y') {
                "year".into()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

/// 段の値の鍵（i 行目）。ロット番号は大小・前後の空白を同じに、空のロット番号の行はまとめない（行ごとに違う鍵）。
pub fn path_key(text: &str, is_lot: bool, i: usize) -> String {
    if is_lot {
        let k = sort_key(&text.trim().to_uppercase());
        if k.is_empty() {
            return format!("\u{0}#{i}");
        }
        return k;
    }
    text.trim().to_string()
}

/// 行を、段の値が同じ行どうし隣り合うように並べ直す（それぞれ最初に出た順・中の順は保つ。LotScope の clusterRows）。
/// 返すのは元の行の番号の並び。
pub fn cluster(paths: &[Vec<String>]) -> Vec<usize> {
    fn walk(list: Vec<usize>, d: usize, paths: &[Vec<String>], out: &mut Vec<usize>) {
        if list.len() < 3 || paths.first().is_none_or(|p| d >= p.len()) {
            out.extend(list);
            return;
        }
        let mut order: Vec<&str> = vec![];
        let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
        for i in list {
            let k = paths[i][d].as_str();
            groups
                .entry(k)
                .or_insert_with(|| {
                    order.push(k);
                    vec![]
                })
                .push(i);
        }
        for k in order {
            let g = groups.remove(k).unwrap_or_default();
            walk(g, d + 1, paths, out);
        }
    }
    let mut out = Vec::with_capacity(paths.len());
    walk((0..paths.len()).collect(), 0, paths, &mut out);
    out
}

/// 段で並べる（行は見出しで決めた並べ替えの後の順。段の列を先頭のキーにして、同じ段の値の中はその順を保つ）。
/// keys[i][d]: i 行目の d 段目の比べる値、paths[i][d]: 見分ける鍵（path_key）、dirs[d]: asc・desc・first
/// （並べ替えの順: その値がいちばん上に出た順）。cmp: 2 つの値の比べ方（見出しの並べ替えと同じ物。desc: 大きい順）。
pub fn order_by_levels<K>(keys: &[Vec<K>], paths: &[Vec<String>], dirs: &[&str], cmp: impl Fn(&K, &K, bool) -> Ordering) -> Vec<usize> {
    // 並べ替えの順: その値がいちばん上に出た位置
    let first: Vec<HashMap<&str, usize>> = dirs
        .iter()
        .enumerate()
        .map(|(d, dir)| {
            let mut m = HashMap::new();
            if *dir == LOT_ORDER {
                for (i, k) in paths.iter().enumerate() {
                    m.entry(k[d].as_str()).or_insert(i);
                }
            }
            m
        })
        .collect();
    let mut idx: Vec<usize> = (0..keys.len()).collect();
    idx.sort_by(|&a, &b| {
        for (d, dir) in dirs.iter().enumerate() {
            let o = if *dir == LOT_ORDER {
                first[d][paths[a][d].as_str()].cmp(&first[d][paths[b][d].as_str()])
            } else {
                cmp(&keys[a][d], &keys[b][d], *dir == "desc")
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    });
    idx
}

/// 段の列のセルの飾り（繰り返しを省くとき）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deco {
    /// そのまま見せる
    Plain,
    /// 上の行（または包む見出し）と同じ値: 字を見せず、d 段目の面にする
    Rep(usize),
    /// 面の始まり（見出しが無いとき）: 値を太字で 1 回だけ、横に件数（len）。empty: 空欄のまとまり
    Top { depth: usize, len: usize, empty: bool },
}

/// 描く物の 1 つ（見出し行か、元の行）。
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// d 段目のまとまりの見出し（元の行の start..end）
    Head { depth: usize, start: usize, end: usize },
    /// 元の行（並べ直した後の番号）
    Row(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ent {
    pub kind: Kind,
    /// 包む見出し（ents の番号。外側から）
    pub anc: Vec<usize>,
    /// 見出し: 畳んだかを覚える鍵（段・上の段からの値）
    pub key: String,
    /// いちばん上の段のまとまりごとの交互の帯
    pub alt: bool,
    /// 字下げの深さ（見出し: その段、行: 包む見出しの段 + 1。まとまりの外は 0）
    pub ind: usize,
    /// まとまりの最後の行（下の線を少し濃く）
    pub last: bool,
    /// 見出しが無いとき、まとまりの切れ目（上の段ほど濃い線。切れ目の段）
    pub gb: Option<usize>,
    /// 段の列ごとの飾り（段の順）
    pub deco: Vec<Deco>,
}

/// 並べ直した行の段の値（paths[i][d]）から、描く物の一覧を作る（LotScope の arrangedEntries と同じ決まり）。
/// - 見出し行は 2 行以上のまとまりに付ける（段が深いほど字下げ）。1 行だけのまとまりには付けない（深い段も）。
/// - 繰り返しを省く: 段の列で、上の行・包む見出しと同じ値は面に。見出しが無いときは、面の始まりに値と件数。
/// - 見出しを付けないときは、まとまりの切れ目に線（上の段ほど濃い）。帯はいちばん上の段のまとまりごとに交互。
pub fn entries(paths: &[Vec<String>], heads: bool, suppress: bool) -> Vec<Ent> {
    let rows = paths.len();
    let n = paths.first().map_or(0, Vec::len);
    let same = |i: usize, j: usize, d: usize| (0..=d).all(|k| paths[i][k] == paths[j][k]);
    let run_end = |i: usize, d: usize| {
        let mut j = i + 1;
        while j < rows && same(i, j, d) {
            j += 1;
        }
        j
    };
    let mut out: Vec<Ent> = vec![];
    // 開いている見出し（ents の番号・終わり・段）
    let mut stack: Vec<(usize, usize, usize)> = vec![];
    let mut band: i64 = -1;
    for i in 0..rows {
        while stack.last().is_some_and(|s| s.1 <= i) {
            stack.pop();
        }
        let d0 = if i == 0 { 0 } else { (0..n).find(|&d| paths[i][d] != paths[i - 1][d]).unwrap_or(n) };
        if i == 0 || d0 == 0 {
            band += 1;
        }
        let alt = band % 2 == 1;
        if heads {
            for d in d0..n {
                let end = run_end(i, d);
                if end - i < 2 {
                    break;
                }
                let deco = (0..n).map(|ld| if suppress && ld < d { Deco::Rep(ld) } else { Deco::Plain }).collect();
                let key = format!("{d}:{}", paths[i][..=d].join("\u{1f}"));
                let anc = stack.iter().map(|s| s.0).collect();
                out.push(Ent { kind: Kind::Head { depth: d, start: i, end }, anc, key, alt, ind: d, last: false, gb: None, deco });
                stack.push((out.len() - 1, end, d));
            }
        }
        let covered = stack.last().map(|s| s.2 as i64).unwrap_or(-1);
        let deco = (0..n)
            .map(|d| {
                if !suppress {
                    Deco::Plain
                } else if (d as i64) <= covered || (i > 0 && same(i, i - 1, d)) {
                    Deco::Rep(d)
                } else if !heads {
                    Deco::Top { depth: d, len: run_end(i, d) - i, empty: paths[i][d].is_empty() }
                } else {
                    Deco::Plain
                }
            })
            .collect();
        let in_group = !stack.is_empty();
        let last = stack.last().is_some_and(|s| s.1 == i + 1);
        let gb = (!heads && i > 0 && d0 < n).then_some(d0);
        out.push(Ent {
            kind: Kind::Row(i),
            anc: stack.iter().map(|s| s.0).collect(),
            key: String::new(),
            alt,
            ind: if in_group { (covered + 1) as usize } else { 0 },
            last,
            gb,
            deco,
        });
    }
    out
}

/// 見える物（畳んだまとまりの中は描かない）。ents の番号の並び。
pub fn shown(ents: &[Ent], shut: &HashSet<String>) -> Vec<usize> {
    let closed: Vec<bool> = ents.iter().map(|e| matches!(e.kind, Kind::Head { .. }) && shut.contains(&e.key)).collect();
    (0..ents.len()).filter(|&i| !ents[i].anc.iter().any(|&a| closed[a])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&[&str]]) -> Vec<Vec<String>> {
        v.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect()
    }

    #[test]
    fn keys_like_lotscope() {
        assert_eq!(sort_key(" 54"), "54");
        assert_eq!(sort_key("1e-05"), "0.00001");
        assert_eq!(sort_key("054.0"), "54");
        assert_eq!(sort_key(" CR1 "), "CR1");
        assert_eq!(sort_key(""), "");
        assert_eq!(path_key(" l7420d0 ", true, 3), "L7420D0");
        assert_eq!(path_key("  ", true, 3), "\u{0}#3");
        assert_eq!(path_key(" 反り ", false, 0), "反り");
        let f = |kind: &str, pattern: &str, decimals: &str| Format {
            kind: kind.into(),
            pattern: pattern.into(),
            decimals: decimals.into(),
            ..Default::default()
        };
        assert_eq!(level_key_kind(Some(&f("datetime", "yyyy/MM/dd", ""))), "date");
        assert_eq!(level_key_kind(Some(&f("datetime", "yyyy/MM/dd HH:mm", ""))), "");
        assert_eq!(level_key_kind(Some(&f("datetime", "yyyy'年'M'月'", ""))), "month");
        assert_eq!(level_key_kind(Some(&f("datetime", "", ""))), "date");
        assert_eq!(level_key_kind(Some(&f("number", "", "1"))), "round:1");
        assert_eq!(level_key_kind(Some(&f("number", "", ""))), "");
        assert_eq!(level_key_kind(None), "");
    }

    #[test]
    fn arrange_clean_and_look() {
        let a: Arrange = serde_json::from_str(
            r#"{"levels":[{"column":"設備"},{"column":""},{"column":"設備","dir":"desc"},{"column":"品種","dir":"x"}]}"#,
        )
        .unwrap();
        let a = a.clean();
        assert_eq!(a.levels, vec![Level::new("設備", false), Level::new("品種", false)]);
        assert!(a.heads && !a.suppress);
        assert_eq!(a.look(), "heads");
        assert_eq!(Arrange { suppress: true, heads: false, ..a.clone() }.look(), "merge");
        // 並べ替えの順は、いちばん上の段のロット番号だけ
        let l = Level { column: "ロット番号".into(), dir: LOT_ORDER.into(), lot: true };
        assert_eq!(dir_of(&l, 0, "ロット番号", true), LOT_ORDER);
        assert_eq!(dir_of(&l, 1, "ロット番号", true), "asc");
        assert_eq!(dir_of(&l, 0, "ロット番号", false), "asc");
    }

    #[test]
    fn cluster_keeps_first_order() {
        let paths = p(&[&["B", "1"], &["A", "1"], &["B", "2"], &["A", "1"], &["B", "1"]]);
        assert_eq!(cluster(&paths), vec![0, 4, 2, 1, 3]);
    }

    #[test]
    fn order_by_levels_is_stable() {
        let keys: Vec<Vec<&str>> = vec![vec!["B"], vec!["A"], vec!["B"], vec!["A"]];
        let paths = p(&[&["B"], &["A"], &["B"], &["A"]]);
        let cmp = |a: &&str, b: &&str, desc: bool| if desc { b.cmp(a) } else { a.cmp(b) };
        assert_eq!(order_by_levels(&keys, &paths, &["asc"], cmp), vec![1, 3, 0, 2]);
        assert_eq!(order_by_levels(&keys, &paths, &["desc"], cmp), vec![0, 2, 1, 3]);
        assert_eq!(order_by_levels(&keys, &paths, &[LOT_ORDER], cmp), vec![0, 2, 1, 3]);
    }

    #[test]
    fn entries_heads_and_collapse() {
        // 設備 › 品種。CR1 は 3 行（SPCC 2・A5052 1）、L-1 は 1 行
        let paths = p(&[&["CR1", "SPCC"], &["CR1", "SPCC"], &["CR1", "A5052"], &["L-1", "SPCC"]]);
        let e = entries(&paths, true, false);
        let kinds: Vec<String> = e
            .iter()
            .map(|x| match &x.kind {
                Kind::Head { depth, start, end } => format!("H{depth}:{start}-{end}"),
                Kind::Row(i) => format!("R{i}/{}", x.ind),
            })
            .collect();
        assert_eq!(kinds, ["H0:0-3", "H1:0-2", "R0/2", "R1/2", "R2/1", "R3/0"]);
        assert_eq!(e[1].anc, vec![0]);
        assert_eq!(e[3].anc, vec![0, 1]);
        assert!(e[3].last && !e[2].last);
        assert!(!e[0].alt && e[5].alt);
        assert_eq!(e[0].key, "0:CR1");
        assert_eq!(e[1].key, "1:CR1\u{1f}SPCC");
        // 畳む: 外側を畳むと中の見出しも行も隠れる
        let all = shown(&e, &HashSet::new());
        assert_eq!(all.len(), 6);
        let shut: HashSet<String> = ["0:CR1".to_string()].into();
        assert_eq!(shown(&e, &shut), vec![0, 5]);
        let shut: HashSet<String> = [e[1].key.clone()].into();
        assert_eq!(shown(&e, &shut), vec![0, 1, 4, 5]);
    }

    #[test]
    fn entries_merge_and_lines() {
        let paths = p(&[&["CR1", "SPCC"], &["CR1", "SPCC"], &["CR1", "A5052"], &["L-1", "SPCC"]]);
        // 繰り返しを省く（見出しなし）: 面の始まりに値と件数、続きは面
        let e = entries(&paths, false, true);
        assert_eq!(e.len(), 4);
        assert_eq!(e[0].deco, vec![Deco::Top { depth: 0, len: 3, empty: false }, Deco::Top { depth: 1, len: 2, empty: false }]);
        assert_eq!(e[1].deco, vec![Deco::Rep(0), Deco::Rep(1)]);
        assert_eq!(e[2].deco, vec![Deco::Rep(0), Deco::Top { depth: 1, len: 1, empty: false }]);
        // 切れ目の線: 2 行目は無し・3 行目は 2 段目の切れ目・4 行目は 1 段目の切れ目
        assert_eq!(e.iter().map(|x| x.gb).collect::<Vec<_>>(), [None, None, Some(1), Some(0)]);
        // 見出し＋省く: 中の行の段の列は面、見出しの外側の段も面
        let e = entries(&paths, true, true);
        assert_eq!(e[1].deco, vec![Deco::Rep(0), Deco::Plain]);
        assert_eq!(e[2].deco, vec![Deco::Rep(0), Deco::Rep(1)]);
        assert_eq!(e[4].deco, vec![Deco::Rep(0), Deco::Plain]);
        // まとまりの外の 1 行（L-1）は字を見せる
        assert_eq!(e[5].deco, vec![Deco::Plain, Deco::Plain]);
    }
}
