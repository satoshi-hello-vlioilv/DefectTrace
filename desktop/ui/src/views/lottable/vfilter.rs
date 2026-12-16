//! 値で絞る部品と、条件の言葉（LotScope の value-filter.js・shared.js の FILTER_OPS・condLabel・inText・wild）。
//!
//! LotScope の画面の GPUI の箱（satoshi-hello-vlioilv/LotScope の desktop/ui/src/model/vfilter.rs）を写した物。品質異常の絞り込みの
//! 言葉と動きを LotScope とそろえるため、直すときは LotScope と揃える（違うのは数の字〈fmt_n〉だけ）。
//!
//! 列の重複の無い値にチェックを入れて絞る（Excel のフィルタと同じ）＋条件で絞る（含む・以上・空欄…。2 つまで「かつ」）。
//! 答えの形は {picked: None（すべて）| Some([値]), conds: [{op, value}]}。値の "" は空欄。
//! 状態（Vf）は値の候補・選び・検索・条件を持ち、view が描く見せる値（VfView）をここで決める。

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// 条件は 2 つまで（MAX_CONDS）。
pub const MAX_CONDS: usize = 2;

/// 比べ方（鍵・言葉・段）。サーバーの ALLOWED_OPS と同じ鍵。
pub const OPS: [(&str, &str, &str); 18] = [
    ("contains", "を含む", "字"),
    ("not_contains", "を含まない", "字"),
    ("eq", "と同じ", "字"),
    ("neq", "と違う", "字"),
    ("starts", "で始まる", "字"),
    ("not_starts", "で始まらない", "字"),
    ("ends", "で終わる", "字"),
    ("not_ends", "で終わらない", "字"),
    ("gt", "より大きい（>）", "数"),
    ("gte", "以上（≧）", "数"),
    ("lt", "より小さい（<）", "数"),
    ("lte", "以下（≦）", "数"),
    ("empty", "が空欄", "空欄"),
    ("not_empty", "が空欄でない", "空欄"),
    ("within_days", "日以内（今日から）", "日付"),
    ("within_weeks", "週間以内（今日から）", "日付"),
    ("within_months", "か月以内（今日から）", "日付"),
    ("within_years", "年以内（今日から）", "日付"),
];

/// 段の見出し（選ぶ欄の optgroup）。
pub fn op_group(g: &str) -> &'static str {
    match g {
        "字" => "字で比べる（* ? が使えます）",
        "数" => "数で比べる",
        "空欄" => "空かどうか",
        "日付" => "日付（今日から）",
        _ => "",
    }
}

pub fn op_label(op: &str) -> String {
    OPS.iter().find(|x| x.0 == op).map(|x| x.1.to_string()).unwrap_or_else(|| op.to_string())
}

fn op_short(op: &str) -> String {
    match op {
        "gt" => ">".into(),
        "gte" => ">=".into(),
        "lt" => "<".into(),
        "lte" => "<=".into(),
        _ => op_label(op),
    }
}

pub fn is_text_op(op: &str) -> bool {
    OPS.iter().any(|x| x.0 == op && x.2 == "字")
}

/// 今日から数える比べ方の単位（REL_UNIT）。
pub fn rel_unit(op: &str) -> Option<&'static str> {
    match op {
        "within_days" => Some("日"),
        "within_weeks" => Some("週間"),
        "within_months" => Some("か月"),
        "within_years" => Some("年"),
        _ => None,
    }
}

pub fn no_value_op(op: &str) -> bool {
    op == "empty" || op == "not_empty"
}

fn blank(v: &str) -> &str {
    if v.is_empty() {
        "（空欄）"
    } else {
        v
    }
}

fn s(v: &Value) -> String {
    match v {
        Value::String(t) => t.clone(),
        Value::Null => String::new(),
        x => x.to_string(),
    }
}

/// 値の並び（in の value の JSON）→ [値]。
pub fn in_values(f: &Value) -> Vec<String> {
    serde_json::from_str::<Value>(f["value"].as_str().unwrap_or("[]"))
        .ok()
        .and_then(|v| v.as_array().map(|a| a.iter().map(s).collect()))
        .unwrap_or_default()
}

/// 値を選ぶ条件の短い字（「CR1・CR2 ほか 3」。inText）。
pub fn in_text(f: &Value) -> String {
    let v: Vec<String> =
        if f["op"] == "tuple_in" { f["names"].as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default() } else { in_values(f) };
    let v: Vec<&str> = v.iter().map(|x| blank(x)).collect();
    if v.is_empty() {
        return "（どれも選んでいません）".into();
    }
    let more = if v.len() > 2 { format!(" ほか {}", v.len() - 2) } else { String::new() };
    format!("{}{more}", v[..v.len().min(2)].join("・"))
}

/// 値の選びの短い字（pickedText。n 個まで）。
#[cfg(test)]
pub fn picked_text(list: &[String], n: usize) -> String {
    if list.is_empty() {
        return "（どれも選んでいません）".into();
    }
    let more = if list.len() > n { format!(" ほか {}", list.len() - n) } else { String::new() };
    format!("{}{more}", list.iter().take(n).map(|x| blank(x)).collect::<Vec<_>>().join("・"))
}

fn rel_text(f: &Value) -> String {
    let v = s(&f["value"]);
    let today = if v == "0" && f["op"] == "within_days" { "（今日）" } else { "" };
    format!("{v}{}以内{today}", rel_unit(f["op"].as_str().unwrap_or("")).unwrap_or(""))
}

/// 条件の短い字（condLabel: 「列 中身」）。
pub fn cond_label(f: &Value) -> String {
    let (col, op, v) = (s(&f["column"]), f["op"].as_str().unwrap_or(""), s(&f["value"]));
    if op == "in" || op == "tuple_in" {
        format!("{col} = {}", in_text(f))
    } else if rel_unit(op).is_some() {
        format!("{col} {}", rel_text(f))
    } else if no_value_op(op) {
        format!("{col} {}", op_label(op))
    } else if op == "eq" || op == "neq" {
        format!("{col} {} {v}", if op == "eq" { "=" } else { "≠" })
    } else if is_text_op(op) {
        format!("{col} 「{v}」{}", op_label(op))
    } else {
        format!("{col} {} {v}", op_short(op))
    }
}

/// 列の条件の短い字（colText: 値の選び「A1100・A3004 ほか 1」と条件「含む ab」を「・」で）。
pub fn col_text(col: &str, fs: &[Value]) -> String {
    let parts: Vec<String> = fs
        .iter()
        .map(|f| {
            if f["op"] == "in" {
                in_text(f)
            } else {
                let mut g = f.clone();
                g["column"] = json!("");
                cond_label(&g).trim().to_string()
            }
        })
        .collect();
    format!("{col} {}", parts.join("・"))
}

/// 条件を列ごとにまとめる（並びは最初に出た順。byColumn）。
#[cfg(test)]
pub fn by_column(filters: &Value) -> Vec<(String, Vec<Value>)> {
    let mut out: Vec<(String, Vec<Value>)> = Vec::new();
    for f in filters.as_array().into_iter().flatten() {
        let c = s(&f["column"]);
        match out.iter_mut().find(|x| x.0 == c) {
            Some(x) => x.1.push(f.clone()),
            None => out.push((c, vec![f.clone()])),
        }
    }
    out
}

/* ---- 値の * ?（Excel と同じ。サーバーの lot_list.like_pattern と同じ読み方）: * は何文字でも・? は 1 字（全角の ＊ ？ も）・
~ の後ろの * ? ~ はその字そのもの ---- */

#[derive(Clone, Debug, PartialEq)]
pub enum Wild {
    Lit(String),
    Any,
    One,
}

fn wild_kind(c: char) -> Option<Wild> {
    match c {
        '*' | '＊' => Some(Wild::Any),
        '?' | '？' => Some(Wild::One),
        _ => None,
    }
}

pub fn wild_parse(v: &str) -> Vec<Wild> {
    let cs: Vec<char> = v.chars().collect();
    let mut out: Vec<Wild> = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let mut ch = cs[i];
        let mut t = wild_kind(ch);
        if ch == '~' && i + 1 < cs.len() && (wild_kind(cs[i + 1]).is_some() || cs[i + 1] == '~') {
            i += 1;
            ch = cs[i];
            t = None;
        }
        match (t, out.last_mut()) {
            (None, Some(Wild::Lit(s))) => s.push(ch),
            (None, _) => out.push(Wild::Lit(ch.to_string())),
            (Some(w), _) => out.push(w),
        }
        i += 1;
    }
    out
}

pub fn wild_has(v: &str) -> bool {
    wild_parse(v).iter().any(|x| !matches!(x, Wild::Lit(_)))
}

/// 型（* ? と字の並び）が字の全体に当たるか（英字の大小は区別しない）。
fn glob(pat: &[Wild], text: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum T {
        C(char),
        Any,
        One,
    }
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let p: Vec<T> = pat
        .iter()
        .flat_map(|w| match w {
            Wild::Lit(s) => s.chars().map(|c| T::C(low(c))).collect::<Vec<_>>(),
            Wild::Any => vec![T::Any],
            Wild::One => vec![T::One],
        })
        .collect();
    let t: Vec<char> = text.chars().map(low).collect();
    let (mut i, mut j, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while i < t.len() {
        if j < p.len() && (p[j] == T::One || p[j] == T::C(t[i])) {
            i += 1;
            j += 1;
        } else if j < p.len() && p[j] == T::Any {
            star = Some(j);
            mark = i;
            j += 1;
        } else if let Some(st) = star {
            j = st + 1;
            mark += 1;
            i = mark;
        } else {
            return false;
        }
    }
    while j < p.len() && p[j] == T::Any {
        j += 1;
    }
    j == p.len()
}

/// 字 text が、比べ方 op・値 v に当たるか（wild.test。空欄は否定の比べ方だけに当たる）。字の比べ方でなければ当たる。
pub fn wild_test(op: &str, v: &str, text: &str) -> bool {
    let eqish = op == "eq" || op == "neq";
    let (pre, post) = match op {
        "contains" | "not_contains" => (true, true),
        "starts" | "not_starts" => (false, true),
        "ends" | "not_ends" => (true, false),
        "eq" | "neq" => (false, false),
        _ => return true,
    };
    let mut pat = wild_parse(if eqish { v.trim() } else { v });
    if pre {
        pat.insert(0, Wild::Any);
    }
    if post {
        pat.push(Wild::Any);
    }
    let hit = glob(&pat, if eqish { text.trim() } else { text });
    if op.starts_with("not_") || op == "neq" {
        !hit
    } else {
        hit
    }
}

/// 読み方の 1 行のかけら（字・太字〈値の字〉・型の印〈code〉）。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Bit {
    Text(String),
    Bold(String),
    Code(String),
}

/// 字の比べ方の読み方（wild.read: 「C」＋1 字＋「1」で始まらない 値）。値が無ければ None。
pub fn wild_read(op: &str, v: &str) -> Option<Vec<Bit>> {
    if !is_text_op(op) || v.trim().is_empty() {
        return None;
    }
    let parts = wild_parse(if op == "eq" || op == "neq" { v.trim() } else { v });
    let mut out = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push(Bit::Text("＋".into()));
        }
        out.push(match p {
            Wild::Any => Bit::Text("何文字でも".into()),
            Wild::One => Bit::Text("1 字".into()),
            Wild::Lit(s) => Bit::Bold(format!("「{s}」")),
        });
    }
    out.push(Bit::Text(format!(" {}値", op_label(op))));
    Some(out)
}

/// 型の使い方（値が無いとき。wild.LEGEND）。
pub fn wild_legend() -> Vec<Bit> {
    vec![
        Bit::Code("*".into()),
        Bit::Text(" 何文字でも　".into()),
        Bit::Code("?".into()),
        Bit::Text(" 1 字　".into()),
        Bit::Code("~*".into()),
        Bit::Text(" * そのもの".into()),
    ]
}

fn comma(n: i64) -> String {
    crate::model::fmt_n(n.max(0) as u64)
}

/* ---- 値で絞る部品の状態 ---- */

/// 値の候補 1 つ（値・見せる字・件数）。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Val {
    pub value: String,
    pub label: String,
    pub count: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cond {
    pub op: String,
    pub value: String,
}

/// 答え（picked: None＝すべて）。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Answer {
    pub picked: Option<Vec<String>>,
    pub conds: Vec<Cond>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vf {
    /// 値の候補（読んでいる間は None）
    pub values: Option<Vec<Val>>,
    pub err: String,
    pub search: String,
    /// 選び（None＝すべて）
    pub sel: Option<BTreeSet<String>>,
    /// 検索しているあいだの選び（Excel と同じ）と「いまの選びに足す」
    pub ssel: Option<BTreeSet<String>>,
    pub add: bool,
    pub conds: Vec<Cond>,
    pub cond_open: bool,
    /// 日付の列（今日から数える比べ方を出す）・条件を使わない（設備の選び: ops []）
    pub date: bool,
    pub no_ops: bool,
}

impl Vf {
    pub fn new(picked: Option<Vec<String>>, conds: Vec<Cond>, date: bool, no_ops: bool) -> Self {
        let conds: Vec<Cond> = conds.into_iter().take(MAX_CONDS).collect();
        Vf { sel: picked.map(|p| p.into_iter().collect()), cond_open: !conds.is_empty(), conds, date, no_ops, ..Default::default() }
    }

    /// 使える比べ方（今日から数える物は日付の列だけ）。
    pub fn ops(&self) -> Vec<(&'static str, &'static str, &'static str)> {
        if self.no_ops {
            return Vec::new();
        }
        OPS.iter().copied().filter(|x| rel_unit(x.0).is_none() || self.date).collect()
    }

    fn ql(&self) -> String {
        self.search.trim().to_lowercase()
    }

    /// 並べる値（検索: * ? があれば Excel と同じ型で〈無ければ含む〉）。
    pub fn shown(&self) -> Vec<&Val> {
        let q = self.ql();
        self.values
            .iter()
            .flatten()
            .filter(|x| {
                q.is_empty()
                    || if wild_has(&q) { wild_test("contains", &q, blank(&x.label)) } else { blank(&x.label).to_lowercase().contains(&q) }
            })
            .collect()
    }

    pub fn is_on(&self, v: &str) -> bool {
        match (&self.ssel, &self.sel) {
            (Some(ss), _) => ss.contains(v),
            (None, None) => true,
            (None, Some(s)) => s.contains(v),
        }
    }

    pub fn toggle(&mut self, v: &str, on: bool) {
        if let Some(ss) = self.ssel.as_mut() {
            if on {
                ss.insert(v.to_string());
            } else {
                ss.remove(v);
            }
            return;
        }
        let all: BTreeSet<String> = self.values.iter().flatten().map(|x| x.value.clone()).collect();
        let sel = self.sel.get_or_insert(all);
        if on {
            sel.insert(v.to_string());
        } else {
            sel.remove(v);
        }
    }

    pub fn toggle_all(&mut self, on: bool) {
        let list: Vec<String> = self.shown().iter().map(|x| x.value.clone()).collect();
        if let Some(ss) = self.ssel.as_mut() {
            for v in list {
                if on {
                    ss.insert(v);
                } else {
                    ss.remove(&v);
                }
            }
            return;
        }
        if self.ql().is_empty() {
            self.sel = if on { None } else { Some(BTreeSet::new()) };
            return;
        }
        for v in list {
            self.toggle(&v, on);
        }
    }

    /// 検索を始めたら「当たる値をすべて選ぶ」から（Excel と同じ）。消したら検索の選びをやめる。
    pub fn set_search(&mut self, text: &str) {
        self.search = text.to_string();
        if self.ql().is_empty() {
            self.ssel = None;
            self.add = false;
        } else {
            self.ssel = Some(self.shown().iter().map(|x| x.value.clone()).collect());
        }
    }

    /// いまの答え（すべてを選んでいれば picked は None。並びは候補の順）。
    pub fn result(&self) -> Answer {
        let mut picked: Option<Vec<String>> = match &self.ssel {
            Some(ss) => {
                if self.add {
                    self.sel.as_ref().map(|s| s.union(ss).cloned().collect())
                } else {
                    Some(ss.iter().cloned().collect())
                }
            }
            None => self.sel.as_ref().map(|s| s.iter().cloned().collect()),
        };
        if let (Some(p), Some(vals), None) = (&picked, &self.values, &self.ssel) {
            if p.len() >= vals.len() && vals.iter().all(|x| p.contains(&x.value)) {
                picked = None;
            }
        }
        if let (Some(p), Some(vals)) = (picked.as_mut(), &self.values) {
            let at = |v: &str| vals.iter().position(|x| x.value == v).unwrap_or(usize::MAX);
            p.sort_by_key(|v| at(v));
        }
        let conds = self
            .conds
            .iter()
            .filter(|c| no_value_op(&c.op) || !c.value.trim().is_empty())
            .map(|c| Cond { op: c.op.clone(), value: if no_value_op(&c.op) { String::new() } else { c.value.trim().to_string() } })
            .collect();
        Answer { picked, conds }
    }

    pub fn active(&self) -> bool {
        let r = self.result();
        r.picked.is_some() || !r.conds.is_empty()
    }

    /// 「条件で絞る」を開く・閉じる（開いて条件が無ければ 1 つ足す: 日付の列は「日以内」、ほかは「を含む」）。
    pub fn cond_toggle(&mut self) {
        self.cond_open = !self.cond_open;
        if self.cond_open && self.conds.is_empty() {
            self.conds.push(Cond { op: if self.date { "within_days" } else { "contains" }.into(), value: String::new() });
        }
    }

    pub fn cond_add(&mut self) {
        if self.conds.len() < MAX_CONDS {
            self.conds.push(Cond { op: "contains".into(), value: String::new() });
        }
    }

    pub fn cond_del(&mut self, i: usize) {
        if i < self.conds.len() {
            self.conds.remove(i);
        }
        if self.conds.is_empty() {
            self.cond_open = false;
        }
    }

    pub fn cond_op(&mut self, i: usize, op: &str) {
        if let Some(c) = self.conds.get_mut(i) {
            c.op = op.to_string();
            if no_value_op(op) {
                c.value.clear();
            }
        }
    }

    /// 「この列の絞り込みを外す」（選び・検索・条件を外す）。
    pub fn clear(&mut self) {
        self.sel = None;
        self.ssel = None;
        self.search.clear();
        self.conds.clear();
        self.cond_open = false;
    }

    /// 字の比べ方の読み方の 1 行と、並んだ値のうち当たる数（値が無ければ型の使い方）。
    fn read(&self, c: &Cond) -> (Vec<Bit>, Option<String>) {
        match wild_read(&c.op, &c.value) {
            None => (wild_legend(), None),
            Some(mut bits) => {
                bits.insert(0, Bit::Text("→ ".into()));
                let n = self.values.as_ref().map(|list| {
                    let hit = list.iter().filter(|x| wild_test(&c.op, &c.value, &x.label)).count();
                    format!("並んだ値のうち {} / {}", comma(hit as i64), comma(list.len() as i64))
                });
                (bits, n)
            }
        }
    }

    /// 描く物。
    pub fn view(&self) -> VfView {
        let r = self.values.as_ref().map(|_| self.result());
        let pick_n = r.as_ref().and_then(|r| r.picked.as_ref().map(|p| p.len()));
        let state = match (pick_n, &self.values) {
            (Some(n), _) => format!("{} を選んでいます", comma(n as i64)),
            (None, Some(v)) => format!("{} 種類", comma(v.len() as i64)),
            (None, None) => String::new(),
        };
        let list = self.shown();
        let max = list.iter().filter_map(|x| x.count).max().unwrap_or(0).max(1);
        let on_n = list.iter().filter(|x| self.is_on(&x.value)).count();
        let all = if on_n == 0 {
            Check::Off
        } else if on_n == list.len() {
            Check::On
        } else {
            Check::Mixed
        };
        let searching = !self.ql().is_empty();
        let rows = list
            .iter()
            .map(|x| VfRow {
                value: x.value.clone(),
                label: blank(&x.label).to_string(),
                blank: x.value.is_empty(),
                on: self.is_on(&x.value),
                zero: x.count == Some(0),
                count: x.count.map(comma),
                bar: x.count.map(|n| (n as f32 / max as f32 * 100.).round() / 100.),
            })
            .collect();
        let ops = self.ops();
        let conds = (!ops.is_empty()).then(|| CondView {
            open: self.cond_open,
            small: if self.conds.is_empty() { "含む・以上・空欄 など".into() } else { format!("{} つ", self.conds.len()) },
            rows: self
                .conds
                .iter()
                .map(|c| {
                    let (read, hits) = if is_text_op(&c.op) { Some(self.read(c)) } else { None }.unzip();
                    CondRow {
                        op: c.op.clone(),
                        op_label: op_label(&c.op),
                        value: c.value.clone(),
                        off: no_value_op(&c.op),
                        hint: if rel_unit(&c.op).is_some() {
                            "数（例: 7）"
                        } else if is_text_op(&c.op) {
                            "値（* ? が使えます）"
                        } else {
                            "値"
                        }
                        .into(),
                        read,
                        hits: hits.flatten(),
                    }
                })
                .collect(),
            add: (self.conds.len() < MAX_CONDS).then(|| {
                if self.conds.is_empty() {
                    "＋ 条件".into()
                } else {
                    "＋ 条件を足す（かつ）".into()
                }
            }),
            ops: ops.iter().map(|x| (x.0.to_string(), x.1.to_string(), op_group(x.2).to_string())).collect(),
        });
        VfView {
            search: self.search.clone(),
            add: searching.then_some(self.add),
            err: self.err.clone(),
            wait: self.values.is_none() && self.err.is_empty(),
            all_label: if searching { format!("検索に当たる {} をすべて", list.len()) } else { "（すべて選択）".into() },
            all,
            rows,
            conds,
            state,
            clear: self.active(),
        }
    }
}

/// チェックの印（入っている・途中・外れている）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum Check {
    On,
    Mixed,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VfRow {
    pub value: String,
    pub label: String,
    pub blank: bool,
    pub on: bool,
    pub zero: bool,
    pub count: Option<String>,
    /// 件数の帯の長さ（いちばん多い値を 1）
    pub bar: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CondRow {
    pub op: String,
    pub op_label: String,
    pub value: String,
    /// 値の要らない比べ方（空欄）: 欄を押せない
    pub off: bool,
    pub hint: String,
    /// 字の比べ方の読み方の 1 行と、並んだ値のうち当たる数
    pub read: Option<Vec<Bit>>,
    pub hits: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CondView {
    pub open: bool,
    pub small: String,
    pub rows: Vec<CondRow>,
    pub add: Option<String>,
    /// 比べ方の選び（鍵・言葉・段の見出し）
    pub ops: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VfView {
    pub search: String,
    /// 検索しているあいだだけ「いまの選びに足す」
    pub add: Option<bool>,
    pub err: String,
    pub wait: bool,
    pub all_label: String,
    pub all: Check,
    pub rows: Vec<VfRow>,
    pub conds: Option<CondView>,
    pub state: String,
    /// 「この列の絞り込みを外す」を出す
    pub clear: bool,
}

/* ---- 答えと条件の行き来 ---- */

/// その列の条件 → 面に渡す (picked, conds)。
pub fn from_filters(column: &str, filters: &Value) -> (Option<Vec<String>>, Vec<Cond>) {
    let mine: Vec<&Value> = filters.as_array().into_iter().flatten().filter(|f| s(&f["column"]) == column).collect();
    let picked = mine.iter().find(|f| f["op"] == "in").map(|f| in_values(f));
    let conds = mine
        .iter()
        .filter(|f| !matches!(f["op"].as_str(), Some("in" | "tuple_in" | "date_range")))
        .map(|f| Cond { op: s(&f["op"]), value: s(&f["value"]) })
        .collect();
    (picked, conds)
}

/// 面の答え → その列の条件（key … 値の比べ方〈日付の列は日ごと〉）。
pub fn to_filters(column: &str, r: &Answer, key: &str) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(p) = &r.picked {
        let mut f = json!({"column": column, "op": "in", "value": serde_json::to_string(p).unwrap_or_default()});
        if !key.is_empty() {
            f["key"] = json!(key);
        }
        out.push(f);
    }
    out.extend(r.conds.iter().map(|c| json!({"column": column, "op": c.op, "value": c.value})));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vals(xs: &[(&str, i64)]) -> Option<Vec<Val>> {
        Some(xs.iter().map(|(v, n)| Val { value: v.to_string(), label: v.to_string(), count: Some(*n) }).collect())
    }

    #[test]
    fn wild_reads_like_excel() {
        assert!(wild_test("contains", "cr", "ACR1"));
        assert!(wild_test("starts", "C?1", "cx1z"));
        assert!(!wild_test("starts", "C?1", "c1"));
        assert!(wild_test("ends", "*1", "ABC1"));
        assert!(wild_test("eq", " ab ", "AB "));
        assert!(wild_test("neq", "ab", "abc"));
        assert!(wild_test("not_contains", "z", "abc"));
        assert!(wild_test("contains", "a~*b", "xa*by"));
        assert!(!wild_test("contains", "a~*b", "xazzby"));
        assert!(wild_test("contains", "＊", ""));
        assert!(wild_test("gt", "3", "1"));
        assert!(wild_has("a*") && !wild_has("a~*") && !wild_has("ab"));
        assert_eq!(
            wild_read("not_starts", "C?1"),
            Some(vec![
                Bit::Bold("「C」".into()),
                Bit::Text("＋".into()),
                Bit::Text("1 字".into()),
                Bit::Text("＋".into()),
                Bit::Bold("「1」".into()),
                Bit::Text(" で始まらない値".into())
            ])
        );
        assert_eq!(wild_read("gt", "3"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(cond_label(&json!({"column": "a", "op": "in", "value": "[\"x\",\"\",\"z\"]"})), "a = x・（空欄） ほか 1");
        assert_eq!(cond_label(&json!({"column": "a", "op": "within_days", "value": "0"})), "a 0日以内（今日）");
        assert_eq!(cond_label(&json!({"column": "a", "op": "gte", "value": "3"})), "a >= 3");
        assert_eq!(cond_label(&json!({"column": "a", "op": "starts", "value": "C"})), "a 「C」で始まる");
        let fs = json!([{"column": "a", "op": "in", "value": "[\"x\"]"}, {"column": "b", "op": "empty", "value": ""}, {"column": "a", "op": "eq", "value": "q"}]);
        let by = by_column(&fs);
        assert_eq!(by.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(col_text("a", &by[0].1), "a x・= q");
        assert_eq!(col_text("b", &by[1].1), "b が空欄");
        assert_eq!(picked_text(&["A".into(), "B".into(), "C".into(), "D".into()], 3), "A・B・C ほか 1");
    }

    #[test]
    fn picks_search_and_answer() {
        let mut v = Vf::new(None, vec![], false, false);
        v.values = vals(&[("CR1", 5), ("CR2", 0), ("L1", 10)]);
        assert_eq!(v.view().all, Check::On);
        v.toggle("CR2", false);
        assert_eq!(v.result().picked, Some(vec!["CR1".into(), "L1".into()]));
        assert_eq!(v.view().all, Check::Mixed);
        v.toggle("CR2", true);
        assert_eq!(v.result().picked, None, "全部選べばすべて");
        v.toggle_all(false);
        assert_eq!(v.result().picked, Some(vec![]));
        // 検索は当たる値をすべて選ぶから。足すを入れると前の選びに足す
        v.set_search("cr");
        assert_eq!(v.view().all_label, "検索に当たる 2 をすべて");
        assert_eq!(v.result().picked, Some(vec!["CR1".into(), "CR2".into()]));
        v.toggle("CR2", false);
        v.add = true;
        assert_eq!(v.result().picked, Some(vec!["CR1".into()]));
        v.set_search("");
        assert!(v.ssel.is_none() && !v.add);
        // 条件: 値の無い条件は答えに入れない・空欄の比べ方は値を消す
        v.cond_toggle();
        assert_eq!(v.conds, [Cond { op: "contains".into(), value: String::new() }]);
        assert!(v.result().conds.is_empty());
        v.conds[0].value = " ab ".into();
        v.cond_add();
        v.cond_op(1, "empty");
        assert_eq!(
            v.result().conds,
            [Cond { op: "contains".into(), value: "ab".into() }, Cond { op: "empty".into(), value: String::new() }]
        );
        v.cond_add();
        assert_eq!(v.conds.len(), 2, "条件は 2 つまで");
        let view = v.view();
        let c = view.conds.unwrap();
        assert_eq!((c.small.as_str(), c.add), ("2 つ", None));
        assert_eq!(c.rows[0].hits.as_deref(), Some("並んだ値のうち 0 / 3"));
        assert!(c.ops.iter().all(|o| rel_unit(&o.0).is_none()), "日付の列でなければ今日から数える比べ方は出さない");
        v.cond_del(0);
        v.cond_del(0);
        assert!(!v.cond_open);
        // 行き来
        let r = Answer { picked: Some(vec!["x".into()]), conds: vec![Cond { op: "gt".into(), value: "3".into() }] };
        let fs = Value::Array(to_filters("a", &r, "date"));
        assert_eq!(fs[0]["key"], "date");
        assert_eq!(from_filters("a", &fs), (Some(vec!["x".into()]), r.conds.clone()));
        assert!(Vf::new(None, vec![], false, true).view().conds.is_none(), "設備の選びは条件を出さない");
    }
}
