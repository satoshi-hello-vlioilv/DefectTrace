//! 変換表（コードの読み替え・いくつかの項目から区分を決める判定表）。LotScope の変換表（master-conv.js・conversions.js・list-formula.js の conv）と
//! 同じ形・同じ答えで、LotScope で書き出したファイルをそのまま取り込める。
//!
//! 1 つの表 = 入力（読む項目の名前の候補の並び）＋ 行（上から見て最初に当たった行の「出す値」）＋ どれにも当たらないときの値 ＋ 当て方。
//! LotScope と違う所（汎用に・使いやすく）:
//! - **当てる作業が要らない**: `apply.auto` の表は、入力の項目がある所の全部（ロット表・品質異常・作業実績・サマリ・画像情報・ロット情報・印刷）に効く。
//!   列ごとに利用者が決めた式があれば、そちらが勝つ
//! - 元の列を作り替えても、ほかの式や判定はその列の**元の値**を読む（読み替えを足しても、前からある式の答えは変わらない: formula::Calc の veiled）
//! - 表が表を読める（入力の名前が別の変換表なら、その答えを使う。何段でも。輪は断る）
//! - 書いた履歴は表ごとの前と後（history）。戻すのも 1 件の直しとして残るので、戻し過ぎても戻せる
//!
//! 置き場: 共有の置き場の `conversions.json`（全員で 1 つ）。共有を決めていない PC は作業場所の同じ名前のファイル。
//! いま効いている表は、この処理に 1 つ（`current`・`publish`）。式の conv・画面・SQL の関数が同じ物を見る。

use crate::formula::{self, js_trim, loose_num, text_of, V};
use crate::guard::Hold;
use crate::shelf::Shelf;
use crate::text::de_text;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

pub mod cell;

const NAME_MAX: usize = 40;
pub const INPUTS_MAX: usize = 8;
pub const ROWS_MAX: usize = 300;
const TESTS_MAX: usize = 12;
const VALUES_MAX: usize = 60;
const VALUE_LEN: usize = 100;
const OUT_LEN: usize = 500;
const TABLES_MAX: usize = 200;
/// 表が表を読む段の上限（輪は保存で断る。式の中の conv で作った輪もここで止まる）
const DEPTH_MAX: usize = 6;
/// 履歴の長さ（直し 1 件ごと）
const HISTORY_MAX: usize = 200;
/// 値の答えの覚え（表ごと）
const MEMO_MAX: usize = 4096;

/// 比べ方（鍵・言葉）。並びは画面の並び。
pub const OPS: [(&str, &str); 11] = [
    ("eq", "と同じ"),
    ("ne", "と違う"),
    ("starts", "で始まる"),
    ("nstarts", "で始まらない"),
    ("ends", "で終わる"),
    ("nends", "で終わらない"),
    ("contains", "を含む"),
    ("ncontains", "を含まない"),
    ("range", "の範囲"),
    ("empty", "空欄"),
    ("filled", "空欄でない"),
];

/// 条件 1 つ。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Test {
    pub op: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub v: Vec<Value>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub min: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub max: Value,
    /// 端を含むか（書いていなければ含む）
    #[serde(rename = "minInc", skip_serializing_if = "Option::is_none")]
    pub min_inc: Option<bool>,
    #[serde(rename = "maxInc", skip_serializing_if = "Option::is_none")]
    pub max_inc: Option<bool>,
}

impl Test {
    pub fn eq(v: &str) -> Test {
        Test { op: "eq".into(), v: vec![json!(v)], ..Default::default() }
    }
    pub fn values(&self) -> Vec<String> {
        self.v.iter().map(crate::text::text_of).collect()
    }
    fn end(v: &Value) -> Option<f64> {
        match v {
            Value::Null => None,
            v => loose_num(&V::Str(crate::text::text_of(v))),
        }
    }
    /// 条件の字（＝ A・B／T で始まる／≦ 30／8 〜 10）。
    pub fn label(&self) -> String {
        let v = self.values().iter().map(|x| if x.is_empty() { "（空）" } else { x }).collect::<Vec<_>>().join("・");
        let t = crate::text::text_of;
        match self.op.as_str() {
            "eq" => format!("＝ {v}"),
            "ne" => format!("≠ {v}"),
            "empty" => "空欄".into(),
            "filled" => "空欄でない".into(),
            "range" => {
                let (lo, hi) = (!t(&self.min).is_empty(), !t(&self.max).is_empty());
                let (li, hi_inc) = (self.min_inc != Some(false), self.max_inc != Some(false));
                match (lo, hi) {
                    (true, true) => {
                        format!("{}{} 〜 {}{}", t(&self.min), if li { "" } else { " ＜" }, if hi_inc { "" } else { "＜ " }, t(&self.max))
                    }
                    (true, false) => format!("{} {}", if li { "≧" } else { "＞" }, t(&self.min)),
                    _ => format!("{} {}", if hi_inc { "≦" } else { "＜" }, t(&self.max)),
                }
            }
            op => match OPS.iter().find(|x| x.0 == op) {
                Some((_, w)) => format!("{v} {w}"),
                None => "?".into(),
            },
        }
    }
}

/// 入力 1 つ（名前・字か数か・読む項目の名前の候補〈先が勝つ〉）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    #[serde(deserialize_with = "de_text")]
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub columns: Vec<String>,
}

impl Input {
    pub fn num(&self) -> bool {
        self.kind == "num"
    }
}

/// 行 1 つ（入力ごとの条件〈並べた条件は「または」・書いていない入力は見ない〉と、出す値）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub when: BTreeMap<String, Vec<Test>>,
    /// = で始まれば式（[入力の名前] で入力の値を読む）
    #[serde(deserialize_with = "de_text")]
    pub out: String,
}

/// 当て方。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Apply {
    /// replace: 元の項目の値を読み替える・add: 項目を足す
    pub mode: String,
    /// 足す項目の名前（{列} は 1 つ目の入力に当たった項目の名前。空なら表の名前）
    #[serde(skip_serializing_if = "String::is_empty")]
    pub column: String,
    /// left・after・end
    #[serde(skip_serializing_if = "String::is_empty")]
    pub place: String,
    /// 自動で当てるか（書いていなければ当てる）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto: Option<bool>,
}

impl Apply {
    pub fn replaces(&self) -> bool {
        self.mode == "replace"
    }
    pub fn on(&self) -> bool {
        self.auto != Some(false)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "de_text")]
    pub id: String,
    #[serde(deserialize_with = "de_text")]
    pub name: String,
    pub inputs: Vec<Input>,
    pub rows: Vec<Row>,
    #[serde(deserialize_with = "de_text")]
    pub other: String,
    pub apply: Apply,
    /// 字をゆるく比べる（全角と半角・大文字と小文字を同じと見る）
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub loose: bool,
    /// 最後に直した人と時刻（保存のときに付ける。at は同時に直した物を見分ける版でもある）
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub at: String,
}

fn short(s: &str, n: usize) -> String {
    js_trim(s).chars().take(n).collect()
}

/// 項目の名前・ゆるく比べる字の、比べる形（全角と半角・空白・大文字と小文字の違いを見ない）。
pub fn norm(s: &str) -> String {
    formula::hankaku(s).chars().filter(|c| !c.is_whitespace()).flat_map(char::to_uppercase).collect()
}

impl Table {
    /// 1 つの項目を読み替える、空の表（column の値をそのまま出す）。
    pub fn for_column(column: &str) -> Table {
        Table {
            name: column.into(),
            inputs: vec![Input { name: column.into(), kind: "text".into(), columns: vec![column.into()] }],
            other: format!("=[{column}]"),
            apply: Apply { mode: "replace".into(), ..Default::default() },
            loose: true,
            ..Default::default()
        }
    }
    /// 1 つの項目のコードの読み替え（1 入力・どの行も「＝」）か。画面は 2 列の表で見せる。
    pub fn is_code(&self) -> bool {
        self.inputs.len() == 1
            && self.rows.iter().all(|r| r.when.values().all(|ts| ts.len() <= 1 && ts.iter().all(|t| t.op == "eq" && t.v.len() <= 1)))
    }
    /// どれにも当たらないとき、元の値のままか。
    pub fn keeps_other(&self) -> bool {
        self.inputs.first().is_some_and(|i| self.other == format!("=[{}]", i.name))
    }
    /// 中身が同じか（だれが・いつ は見ない）。
    pub fn same(&self, o: &Table) -> bool {
        let bare = |t: &Table| Table { id: String::new(), by: String::new(), at: String::new(), ..t.clone() };
        bare(self) == bare(o)
    }

    /// 保存できる形に整える（空の条件・空白を外し、誤りは直し方の分かる言葉で返す）。
    pub fn clean(&self) -> Result<Table, String> {
        let mut t = self.clone();
        t.name = short(&t.name, NAME_MAX);
        if t.name.is_empty() {
            return Err("変換表の名前を入れてください。".into());
        }
        if t.name.contains(['\'', '"', '[', ']']) {
            return Err("変換表の名前に ' \" [ ] は使えません（式で名前を書くため）。".into());
        }
        if t.inputs.is_empty() || t.inputs.len() > INPUTS_MAX {
            return Err(format!("読む項目は 1〜{INPUTS_MAX} 個にしてください。"));
        }
        let mut seen: Vec<String> = vec![];
        for (i, inp) in t.inputs.iter_mut().enumerate() {
            let was = inp.name.clone();
            inp.name = short(&inp.name, NAME_MAX);
            if inp.name.is_empty() {
                return Err(format!("{} つ目の読む項目に名前を入れてください。", i + 1));
            }
            if seen.contains(&inp.name) {
                return Err(format!("読む項目「{}」が 2 つあります。", inp.name));
            }
            if was != inp.name {
                for r in &mut t.rows {
                    if let Some(x) = r.when.remove(&was) {
                        r.when.insert(inp.name.clone(), x);
                    }
                }
            }
            seen.push(inp.name.clone());
            inp.kind = if inp.num() { "num" } else { "text" }.into();
            let mut cols: Vec<String> = vec![];
            for c in inp.columns.iter().map(|c| short(c, 200)).filter(|c| !c.is_empty()) {
                if !cols.contains(&c) {
                    cols.push(c)
                }
            }
            cols.truncate(12);
            if cols.is_empty() {
                cols.push(inp.name.clone());
            }
            inp.columns = cols;
        }
        if t.rows.len() > ROWS_MAX {
            return Err(format!("行は {ROWS_MAX} 行までです（いま {} 行）。", t.rows.len()));
        }
        for (i, r) in t.rows.iter_mut().enumerate() {
            r.out = clean_out(&r.out).map_err(|e| format!("{} 行目の出す値: {e}", i + 1))?;
            r.when.retain(|k, ts| {
                ts.retain(|t| !t.blank());
                seen.contains(k) && !ts.is_empty()
            });
            for (k, ts) in r.when.iter_mut() {
                ts.truncate(TESTS_MAX);
                for x in ts.iter_mut() {
                    x.tidy().map_err(|e| format!("{} 行目の「{k}」: {e}", i + 1))?;
                }
            }
        }
        // 条件も出す値も無い行は、書きかけの空の行
        t.rows.retain(|r| !(r.when.is_empty() && r.out.is_empty()));
        t.other = clean_out(&t.other).map_err(|e| format!("どれにも当たらないときの値: {e}"))?;
        t.apply.mode = if t.apply.replaces() { "replace" } else { "add" }.into();
        t.apply.column = short(&t.apply.column, 60);
        if !["left", "after", "end"].contains(&t.apply.place.as_str()) {
            t.apply.place = "end".into();
        }
        if t.apply.replaces() {
            t.apply.column = String::new();
            t.apply.place = String::new();
        }
        if t.apply.auto == Some(true) {
            t.apply.auto = None;
        }
        Ok(t)
    }

    /// どれにも当たらないときの出し方（言葉）。
    fn other_words(&self) -> String {
        if self.keeps_other() {
            "元の値のまま".into()
        } else {
            out_words(&self.other)
        }
    }

    /// o（前の形）から変わった所の短い説明（履歴）。
    pub fn changes_from(&self, o: &Table) -> String {
        let words = |t: &Table| t.rows.iter().map(Row::words).collect::<Vec<_>>();
        let (was, now) = (words(o), words(self));
        let only = |a: &Table, b: &Table| a.rows.iter().filter(|x| !b.rows.contains(x)).cloned().collect::<Vec<_>>();
        let (mut gone, new) = (only(o, self), only(self, o));
        // 条件が同じで、出す値だけ替えた行は 1 つにまとめる
        let (mut edit, mut plus) = (vec![], vec![]);
        for r in &new {
            match gone.iter().position(|g| g.when == r.when) {
                Some(i) => edit.push(format!("{}: {} ⇒ {}", r.cond(), out_words(&gone.remove(i).out), out_words(&r.out))),
                None => plus.push(r.words()),
            }
        }
        let gone: Vec<String> = gone.iter().map(Row::words).collect();
        let list = |k: &str, l: &[String]| {
            let more = if l.len() > 2 { format!(" ほか {} 行", l.len() - 2) } else { String::new() };
            (!l.is_empty()).then(|| format!("{k}{}{more}", l[..l.len().min(2)].join("、")))
        };
        let moved = |k: &str, a: String, b: String| (a != b).then(|| format!("{k} {a} ⇒ {b}"));
        let mut v: Vec<String> = [
            moved("名前", o.name.clone(), self.name.clone()),
            list("", &edit),
            list("消した行: ", &gone),
            list("足した行: ", &plus),
            moved("当たらないとき", o.other_words(), self.other_words()),
            (o.apply.on() != self.apply.on()).then(|| format!("自動で当てる: {}", if self.apply.on() { "入" } else { "切" })),
        ]
        .into_iter()
        .flatten()
        .collect();
        if v.is_empty() && was != now {
            v.push("行の順".into());
        }
        if v.is_empty() {
            v.push("読む項目・出し方".into());
        }
        v.join("／")
    }

    /// 中身の短い説明（一覧の 2 行目）。
    pub fn summary(&self) -> String {
        if self.is_code() {
            return self.rows.iter().take(3).map(Row::words).collect::<Vec<_>>().join("、");
        }
        let mut outs: Vec<String> = vec![];
        for r in &self.rows {
            let s = out_words(&r.out);
            if !outs.contains(&s) {
                outs.push(s)
            }
        }
        outs.iter().take(4).cloned().collect::<Vec<_>>().join("・")
    }
}

/// 出す値の見せ方。
fn out_words(o: &str) -> String {
    match o {
        "" => "空欄".into(),
        o if o.starts_with('=') => "（式）".into(),
        o => o.into(),
    }
}

impl Row {
    /// 条件（いくつかの項目を見る行は「＋」でつなぐ）。
    fn cond(&self) -> String {
        let from: Vec<String> = self
            .when
            .values()
            .map(|ts| ts.iter().map(|t| t.label().trim_start_matches("＝ ").to_string()).collect::<Vec<_>>().join("・"))
            .collect();
        Some(from.join(" ＋ ")).filter(|x| !x.is_empty()).unwrap_or_else(|| "（空）".into())
    }
    /// 「条件 → 出す値」。
    fn words(&self) -> String {
        format!("{} → {}", self.cond(), out_words(&self.out))
    }
}

fn clean_out(o: &str) -> Result<String, String> {
    let o: String = js_trim(o).chars().take(OUT_LEN).collect();
    match o.strip_prefix('=') {
        Some(f) => formula::check(f).map(|_| o.clone()),
        None => Ok(o),
    }
}

impl Test {
    /// 値を入れていない条件（押しただけ）か。
    pub fn blank(&self) -> bool {
        match self.op.as_str() {
            "empty" | "filled" => false,
            "range" => [&self.min, &self.max].iter().all(|v| crate::text::text_of(v).trim().is_empty()),
            _ => self.v.is_empty(),
        }
    }
    fn tidy(&mut self) -> Result<(), String> {
        let word = OPS.iter().find(|x| x.0 == self.op).ok_or("比べ方が分かりません。")?.1;
        let t = std::mem::take(self);
        self.op = t.op.clone();
        match t.op.as_str() {
            "empty" | "filled" => {}
            "range" => {
                for (v, to) in [(&t.min, &mut self.min), (&t.max, &mut self.max)] {
                    let s = crate::text::text_of(v);
                    if s.trim().is_empty() {
                        continue;
                    }
                    let n: f64 =
                        s.trim().replace(',', "").parse().map_err(|_| format!("範囲の端は数で入れてください（{}）。", s.trim()))?;
                    *to = if n.fract() == 0.0 && n.abs() < 1e15 { json!(n as i64) } else { json!(n) };
                }
                self.min_inc = t.min_inc.filter(|x| !x && !self.min.is_null());
                self.max_inc = t.max_inc.filter(|x| !x && !self.max.is_null());
            }
            op => {
                let mut vs: Vec<String> = vec![];
                for x in t.values().iter().map(|x| short(x, VALUE_LEN)) {
                    // 空の字と比べるのは「同じ・違う」だけ（空で始まる・空を含むは、いつでも当たってしまう）
                    if (!x.is_empty() || op == "eq" || op == "ne") && !vs.contains(&x) {
                        vs.push(x)
                    }
                }
                vs.truncate(VALUES_MAX);
                if vs.is_empty() {
                    return Err(format!("「{word}」の値を入れてください。"));
                }
                self.v = vs.into_iter().map(Value::String).collect();
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ 答え

enum Out {
    Text(String),
    Expr(Arc<formula::Compiled>),
    /// 読めない式（当たったら空）
    Bad,
}

impl Out {
    fn of(o: &str) -> Out {
        match o.strip_prefix('=') {
            None => Out::Text(o.into()),
            Some(f) => formula::compile(f).map(|c| Out::Expr(Arc::new(c))).unwrap_or(Out::Bad),
        }
    }
}

struct Check {
    op: String,
    /// 比べる字と、その数
    v: Vec<(String, Option<f64>)>,
    lo: Option<(f64, bool)>,
    hi: Option<(f64, bool)>,
}

/// 行の条件（入力の番号と、並べた条件〈または〉）
type Conds = Vec<(usize, Vec<Check>)>;

/// 引ける形にした表。
pub struct Ready {
    inputs: Vec<Input>,
    loose: bool,
    rows: Vec<(Conds, Out)>,
    other: Out,
    /// 値の並び → (当たった行, 答え)。同じコードが何万行も続くので、覚えて返す
    memo: Mutex<HashMap<String, (Option<usize>, V)>>,
}

impl Ready {
    pub fn new(t: &Table) -> Ready {
        let key = |s: &str| if t.loose { norm(s) } else { js_trim(s).to_string() };
        let check = |x: &Test| Check {
            op: x.op.clone(),
            v: x.values().iter().map(|s| (key(s), loose_num(&V::Str(s.clone())))).collect(),
            lo: Test::end(&x.min).map(|n| (n, x.min_inc != Some(false))),
            hi: Test::end(&x.max).map(|n| (n, x.max_inc != Some(false))),
        };
        let conds = |r: &Row| {
            let on = |(i, inp): (usize, &Input)| {
                r.when.get(&inp.name).filter(|ts| !ts.is_empty()).map(|ts| (i, ts.iter().map(check).collect::<Vec<_>>()))
            };
            t.inputs.iter().enumerate().filter_map(on).collect::<Vec<_>>()
        };
        Ready {
            inputs: t.inputs.clone(),
            loose: t.loose,
            rows: t.rows.iter().map(|r| (conds(r), Out::of(&r.out))).collect(),
            other: Out::of(&t.other),
            memo: Default::default(),
        }
    }

    fn meets(&self, c: &Check, s: &str, num: bool) -> bool {
        let same = |x: &(String, Option<f64>)| match (num, loose_num(&V::Str(s.into())), x.1) {
            (true, Some(a), Some(b)) => a == b,
            _ => s == x.0,
        };
        let any = |f: &dyn Fn(&str) -> bool| c.v.iter().any(|x| !x.0.is_empty() && f(&x.0));
        match c.op.as_str() {
            "eq" => c.v.iter().any(same),
            "ne" => !c.v.iter().any(same),
            "starts" => any(&|x| s.starts_with(x)),
            "nstarts" => !any(&|x| s.starts_with(x)),
            "ends" => any(&|x| s.ends_with(x)),
            "nends" => !any(&|x| s.ends_with(x)),
            "contains" => any(&|x| s.contains(x)),
            "ncontains" => !any(&|x| s.contains(x)),
            "empty" => s.is_empty(),
            "filled" => !s.is_empty(),
            "range" => loose_num(&V::Str(s.into())).is_some_and(|n| {
                c.lo.is_none_or(|(x, inc)| if inc { n >= x } else { n > x }) && c.hi.is_none_or(|(x, inc)| if inc { n <= x } else { n < x })
            }),
            _ => false,
        }
    }

    /// 値の並び → (当たった行〈0 から。どれにも当たらなければ None〉, 答え)。
    pub fn find(&self, vals: &[V]) -> (Option<usize>, V) {
        let texts: Vec<String> =
            (0..self.inputs.len()).map(|i| js_trim(&vals.get(i).map(text_of).unwrap_or_default()).to_string()).collect();
        let key = texts.join("\u{1f}");
        if let Some(x) = self.memo.hold().get(&key) {
            return x.clone();
        }
        let seen: Vec<String> = if self.loose { texts.iter().map(|s| norm(s)).collect() } else { texts };
        let hit = self
            .rows
            .iter()
            .position(|(cs, _)| cs.iter().all(|(i, ts)| ts.iter().any(|c| self.meets(c, &seen[*i], self.inputs[*i].num()))));
        let out = hit.map(|i| &self.rows[i].1).unwrap_or(&self.other);
        let v = match out {
            Out::Text(s) => V::Str(s.clone()),
            Out::Bad => V::Null,
            Out::Expr(c) => {
                // 入力の値は渡された物のまま（字の前後の空白も、数の型も）
                let get = |k: &str| {
                    let i = if k == formula::SELF_KEY { Some(0) } else { self.inputs.iter().position(|x| x.name == k) };
                    i.and_then(|i| vals.get(i)).cloned().unwrap_or(V::Null)
                };
                c.run(&get)
            }
        };
        // 式の答えは、渡された値の空白や型でも変わりうるので覚えない
        if !matches!(out, Out::Expr(_)) {
            let mut m = self.memo.hold();
            if m.len() >= MEMO_MAX {
                m.clear();
            }
            m.insert(key, (hit, v.clone()));
        }
        (hit, v)
    }
}

// ------------------------------------------------------------------ 全部の表と、当て方

/// 自動で当てる列 1 つ。
#[derive(Clone, Debug, PartialEq)]
pub struct Dress {
    pub table: String,
    pub column: String,
    pub formula: String,
    /// 足す列（None: 元の列の読み替え。Some: 置き場〈left・after・end〉と、その右に置く元の列）
    pub add: Option<(String, String)>,
}

#[derive(Default)]
pub struct Book {
    pub tables: Vec<Table>,
    ready: HashMap<String, Arc<Ready>>,
    /// 1 つの項目を読み替える自動の表（項目の名前の比べる形 → 表の番号）。サマリなどの 1 つの値に当てる
    one: HashMap<String, usize>,
    /// 中身が変わるたびに増える番号
    pub ver: u64,
}

fn quote(v: &str) -> String {
    format!("'{v}'")
}

/// 候補の名前 → 並びの中の列（候補の順が先。同じ名前 → 全角と半角などの違いを見ない）。
pub fn match_column<'a>(cands: &[String], cols: &'a [String]) -> Option<&'a String> {
    cands.iter().find_map(|c| cols.iter().find(|x| *x == c)).or_else(|| {
        let ns: Vec<String> = cols.iter().map(|c| norm(c)).collect();
        cands.iter().map(|c| norm(c)).find_map(|c| ns.iter().position(|n| *n == c).map(|i| &cols[i]))
    })
}

impl Book {
    pub fn new(tables: Vec<Table>, ver: u64) -> Book {
        let ready = tables.iter().map(|t| (t.name.clone(), Arc::new(Ready::new(t)))).collect();
        let mut one = HashMap::new();
        for (i, t) in tables.iter().enumerate() {
            if t.inputs.len() == 1 && t.apply.replaces() && t.apply.on() {
                for c in &t.inputs[0].columns {
                    one.entry(norm(c)).or_insert(i);
                }
            }
        }
        Book { tables, ready, one, ver }
    }
    pub fn get(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.name == name)
    }

    /// 表 t の入力に列を当てた式（足りなければ、足りない入力の名前）。first: 1 つ目の入力に決めた列。
    pub fn formula_for(&self, t: &Table, cols: &[String], first: Option<&str>) -> Result<String, String> {
        self.wire(t, cols, first, &mut vec![])
    }
    fn wire(&self, t: &Table, cols: &[String], first: Option<&str>, above: &mut Vec<String>) -> Result<String, String> {
        above.push(t.name.clone());
        let mut args = vec![];
        for (i, inp) in t.inputs.iter().enumerate() {
            let col = if i == 0 { first } else { None }.map(String::from).or_else(|| match_column(&inp.columns, cols).cloned());
            args.push(match col {
                Some(c) => format!("[{c}]"),
                // 無い項目は、同じ名前の変換表の答えを使う
                None => match self.get(&inp.name).filter(|s| !above.contains(&s.name) && above.len() < DEPTH_MAX) {
                    Some(sub) => self.wire(sub, cols, None, above).map_err(|_| inp.name.clone())?,
                    None => return Err(inp.name.clone()),
                },
            });
        }
        above.pop();
        Ok(format!("conv({}, {})", quote(&t.name), args.join(", ")))
    }

    /// 列の並び cols に自動で当てる物（taken: 利用者が式を決めた列。そこには当てない）。
    pub fn dress(&self, cols: &[String], taken: &dyn Fn(&str) -> bool) -> Vec<Dress> {
        let mut out: Vec<Dress> = vec![];
        for t in self.tables.iter().filter(|t| t.apply.on()) {
            let per = t.apply.replaces() || t.apply.column.contains("{列}");
            let firsts: Vec<Option<&String>> = if per {
                let want: Vec<String> = t.inputs[0].columns.iter().map(|c| norm(c)).collect();
                cols.iter().filter(|c| want.contains(&norm(c))).map(Some).collect()
            } else {
                vec![None]
            };
            for f in firsts {
                let column = match f {
                    Some(c) if t.apply.replaces() => c.clone(),
                    f => {
                        let name = if t.apply.column.is_empty() { &t.name } else { &t.apply.column };
                        name.replace("{列}", f.map(String::as_str).unwrap_or("")).chars().take(60).collect()
                    }
                };
                let add = !t.apply.replaces();
                if taken(&column) || out.iter().any(|d| d.column == column) || (add && cols.contains(&column)) {
                    continue;
                }
                let Ok(formula) = self.formula_for(t, cols, f.map(String::as_str)) else { continue };
                let right_of = f.or_else(|| match_column(&t.inputs[0].columns, cols)).cloned().unwrap_or_default();
                out.push(Dress { table: t.name.clone(), column, formula, add: add.then(|| (t.apply.place.clone(), right_of)) });
            }
        }
        out
    }

    /// 項目 1 つの値を読み替える（サマリ・画像情報・ロット情報・印刷。names: 元の名前・表示名）。当たる表が無ければ None。
    pub fn show(&self, names: &[&str], value: &str) -> Option<String> {
        if self.one.is_empty() || value.is_empty() {
            return None;
        }
        let t = &self.tables[*names.iter().find_map(|n| self.one.get(&norm(n)))?];
        Some(text_of(&self.ready.get(&t.name)?.find(&[V::Str(value.into())]).1))
    }
}

static NOW: RwLock<Option<Arc<Book>>> = RwLock::new(None);

/// いま効いている変換表。
pub fn current() -> Arc<Book> {
    if let Some(b) = NOW.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return b.clone();
    }
    Arc::default()
}

/// 効かせる表を替える（同じ中身なら何もしない）。→ 替えたか。
pub fn publish(tables: Vec<Table>) -> bool {
    let mut g = NOW.write().unwrap_or_else(|e| e.into_inner());
    let ver = match g.as_ref() {
        Some(b) if b.tables == tables => return false,
        b => b.map_or(0, |b| b.ver) + 1,
    };
    *g = Some(Arc::new(Book::new(tables, ver)));
    true
}

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// 式の conv('表の名前', 値…)。表が無ければ空。
pub fn conv(args: &[V]) -> V {
    let Some(r) = args.first().and_then(|n| current().ready.get(js_trim(&text_of(n))).cloned()) else { return V::Null };
    if DEPTH.get() >= DEPTH_MAX {
        return V::Null;
    }
    DEPTH.set(DEPTH.get() + 1);
    let v = r.find(&args[1..]).1;
    DEPTH.set(DEPTH.get() - 1);
    v
}

// ------------------------------------------------------------------ 保存

/// 変換表の置き場（shared が無ければ作業場所）。
pub struct Store<'a> {
    pub home: &'a Path,
    pub shared: Option<PathBuf>,
}

/// 読んで直して書く間、同じ PC のほかの直しを割り込ませない
static TURN: Mutex<()> = Mutex::new(());

fn tables_of(v: &[Value]) -> Vec<Table> {
    v.iter().filter_map(|x| serde_json::from_value::<Table>(x.clone()).ok()?.clean().ok()).collect()
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f").to_string()
}

impl Store<'_> {
    fn shelf(&self, history: bool) -> Shelf<'static> {
        let (file, key, what, copy) = match history {
            false => ("conversions.json", "tables", "変換表", "shared-conversions.json"),
            true => ("conversions-history.json", "points", "変換表の履歴", "shared-conversions-history.json"),
        };
        Shelf {
            file: self.shared.as_deref().unwrap_or(self.home).join(file),
            key,
            what,
            fix: "だれかが変換表を保存すると、共有へ戻ります",
            copy: self.home.join(crate::keep::BACKUP).join(copy),
        }
    }

    /// この PC の写し（共有を見に行かずに、起動してすぐ効かせる）。
    pub fn copy(&self) -> Vec<Table> {
        let v = crate::keep::read_json(&self.shelf(false).copy).unwrap_or(Value::Null);
        tables_of(v["tables"].as_array().map(Vec::as_slice).unwrap_or_default())
    }
    pub fn read(&self) -> Result<Vec<Table>, String> {
        self.shelf(false).read().map(|v| tables_of(&v))
    }

    /// 読む → 直す → 書く。f は直した後の並び（変わった表ごとに履歴へ 1 件）。
    fn edit(&self, by: &str, why: &str, f: impl FnOnce(&mut Vec<Table>) -> Result<(), String>) -> Result<Vec<Table>, String> {
        let _turn = TURN.hold();
        let sh = self.shelf(false);
        if let Some(d) = sh.file.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("変換表の置き場に書けません（{e}）"))?;
        }
        let _lock = sh.lock();
        let before = self.read()?;
        // 読めない表（新しい版が書いた形など）を、知らずに消さない
        if before.len() != sh.read()?.len() {
            return Err("この版では読めない変換表があるので、直せません。アプリを新しい版に更新してください。".into());
        }
        let mut after = before.clone();
        f(&mut after)?;
        if after.len() > TABLES_MAX {
            return Err(format!("変換表は {TABLES_MAX} 個までです。"));
        }
        for (i, t) in after.iter().enumerate() {
            if after[..i].iter().any(|x| x.name == t.name) {
                return Err(format!("変換表「{}」はもうあります。別の名前にしてください。", t.name));
            }
        }
        let at = now();
        let mut points = vec![];
        for t in &mut after {
            let old = before.iter().find(|x| x.id == t.id);
            if old.is_none_or(|o| !o.same(t)) {
                (t.by, t.at) = (by.into(), at.clone());
                points.push(json!({"at": at, "by": by, "why": why, "id": t.id, "name": t.name, "before": old, "after": t}));
            }
        }
        for o in before.iter().filter(|o| !after.iter().any(|x| x.id == o.id)) {
            points.push(json!({"at": at, "by": by, "why": why, "id": o.id, "name": o.name, "before": o, "after": null}));
        }
        if points.is_empty() && before.iter().map(|t| &t.id).eq(after.iter().map(|t| &t.id)) {
            return Ok(after);
        }
        if !points.is_empty() {
            // 前の形を残してから書く。履歴を読めないときは、消してしまわないように書かない
            let hist = self.shelf(true);
            let mut all = hist.read()?;
            for (i, p) in points.iter_mut().enumerate() {
                p["no"] = json!(format!("{at}#{i}"));
            }
            all.extend(points);
            let from = all.len().saturating_sub(HISTORY_MAX);
            hist.write(&all[from..])?;
        }
        sh.write(&after.iter().map(|t| json!(t)).collect::<Vec<_>>())?;
        self.read()
    }

    /// 1 つ保存する（id が空なら足す）。base: 開いたときの at（ほかの人が先に直していたら断る）。
    pub fn save(&self, t: &Table, base: &str, by: &str) -> Result<(Vec<Table>, String), String> {
        let mut t = t.clean()?;
        let new = t.id.is_empty();
        if new {
            t.id = format!("c{}", chrono::Local::now().format("%Y%m%d%H%M%S%3f"));
        }
        let id = t.id.clone();
        let all = self.edit(by, if new { "足した" } else { "直した" }, |all| {
            let at = all.iter().position(|x| x.id == t.id);
            if let Some(o) = at.map(|i| &all[i]).filter(|o| !new && o.at != base) {
                let when: String = o.at.chars().skip(5).take(11).map(|c| if c == 'T' { ' ' } else { c }).collect();
                return Err(format!("{} が {when} に先に直しています。開き直してから、もう一度直してください。", o.by));
            }
            if let Some(ring) = ring(&t, all) {
                return Err(format!("変換表どうしが輪になっています（{ring}）。読む項目の名前を変えてください。"));
            }
            match at {
                Some(i) => all[i] = t.clone(),
                None => all.push(t.clone()),
            }
            Ok(())
        })?;
        Ok((all, id))
    }
    pub fn delete(&self, id: &str, by: &str) -> Result<Vec<Table>, String> {
        self.edit(by, "消した", |all| {
            let n = all.len();
            all.retain(|t| t.id != id);
            if all.len() == n {
                return Err("その変換表はありません（もう消したかもしれません）".into());
            }
            Ok(())
        })
    }
    /// 並びを替える（上の表ほど先に当たる）。
    pub fn order(&self, ids: &[String], by: &str) -> Result<Vec<Table>, String> {
        self.edit(by, "並べ替えた", |all| {
            all.sort_by_key(|t| ids.iter().position(|i| *i == t.id).unwrap_or(usize::MAX));
            Ok(())
        })
    }
    /// 取り込む（同じ名前は中身を置き換え、無い名前は足す）。
    pub fn import(&self, list: &[Table], by: &str) -> Result<Vec<Table>, String> {
        self.edit(by, "取り込んだ", |all| {
            for (i, t) in list.iter().enumerate() {
                let mut t = t.clean().map_err(|e| format!("「{}」: {e}", t.name))?;
                match all.iter_mut().find(|x| x.name == t.name) {
                    Some(o) => {
                        t.id = o.id.clone();
                        (t.by, t.at) = (o.by.clone(), o.at.clone());
                        *o = t;
                    }
                    None => {
                        t.id = format!("c{}{i:03}", chrono::Local::now().format("%Y%m%d%H%M%S%3f"));
                        all.push(t);
                    }
                }
            }
            Ok(())
        })
    }
    /// 履歴（新しい順。id が空なら全部の表）。
    pub fn history(&self, id: &str) -> Result<Vec<Value>, String> {
        let mut v = self.shelf(true).read()?;
        v.retain(|p| id.is_empty() || p["id"] == id);
        v.reverse();
        for p in &mut v {
            let form = |k: &str| serde_json::from_value::<Option<Table>>(p[k].clone()).ok().flatten();
            p["what"] = json!(match (form("before"), form("after")) {
                (Some(o), Some(t)) => t.changes_from(&o),
                (None, Some(t)) => format!("新しい表（{} 行）", t.rows.len()),
                (Some(o), None) => format!("{} 行の表を消しました", o.rows.len()),
                (None, None) => String::new(),
            });
        }
        Ok(v)
    }
    /// 履歴の 1 件の、直す前の形に戻す（戻したことも履歴に残る）。
    pub fn back(&self, no: &str, by: &str) -> Result<Vec<Table>, String> {
        let p = self.history("")?.into_iter().find(|p| p["no"] == no).ok_or("その履歴はもうありません。")?;
        let id = p["id"].as_str().unwrap_or("").to_string();
        let was: Option<Table> = serde_json::from_value(p["before"].clone()).ok().flatten();
        self.edit(by, "戻した", |all| {
            let at = all.iter().position(|t| t.id == id);
            match (at, was) {
                (Some(i), Some(t)) => all[i] = t,
                (None, Some(t)) => all.push(t),
                (Some(i), None) => drop(all.remove(i)),
                (None, None) => {}
            }
            Ok(())
        })
    }
}

/// t を足す・直すと輪になるか（なるなら「A → B → A」）。
fn ring(t: &Table, all: &[Table]) -> Option<String> {
    fn go<'a>(at: &'a Table, t: &'a Table, all: &'a [Table], path: &mut Vec<&'a str>) -> bool {
        path.push(&at.name);
        for i in &at.inputs {
            // 自分と同じ名前の項目は、元の項目を読む（コードの読み替えのふつうの形）
            if i.name == at.name {
                continue;
            }
            if i.name == t.name {
                path.push(&t.name);
                return true;
            }
            if let Some(n) = all.iter().find(|x| x.name == i.name && x.id != t.id && !path.contains(&x.name.as_str())) {
                if go(n, t, all, path) {
                    return true;
                }
            }
        }
        path.pop();
        false
    }
    let mut path = vec![];
    go(t, t, all, &mut path).then(|| path.join(" → "))
}

/// 書き出したファイルの中身 → 表（この exe の書き出し・LotScope の書き出し〈{items: [...]}〉・表の並びだけ のどれでも）。
pub fn parse_file(text: &str) -> Result<Vec<Table>, String> {
    let bad = |e: String| format!("変換表のファイルではありません（{e}）");
    let v = crate::keep::parse(text.as_bytes()).map_err(|e| bad(e.to_string()))?;
    let list = [&v["items"], &v["tables"], &v].into_iter().find_map(Value::as_array).ok_or_else(|| bad("表の並びがありません".into()))?;
    if list.is_empty() {
        return Err(bad("表が 1 つもありません".into()));
    }
    list.iter()
        .take(TABLES_MAX)
        .map(|x| {
            let name = crate::text::text_of(&x["name"]);
            let mut t: Table = serde_json::from_value(x.clone()).map_err(|e| bad(format!("「{name}」: {e}")))?;
            (t.id, t.by, t.at) = Default::default();
            t.clean().map_err(|e| format!("「{name}」: {e}"))
        })
        .collect()
}

/// 表計算から貼り付けた字（タブ区切り。2 列なら「元の値・出す値」）→ 行。inputs より列が多ければ、最後の列が出す値。
pub fn parse_paste(text: &str, inputs: &[Input]) -> Vec<Row> {
    let mut out = vec![];
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let cs: Vec<&str> = line.trim_end_matches('\r').split('\t').map(str::trim).collect();
        let (last, conds) = cs.split_last().expect("split は 1 つ以上");
        let (conds, last): (&[&str], &str) = if cs.len() == 1 { (&cs, "") } else { (conds, last) };
        let when = inputs.iter().zip(conds).filter(|(_, v)| !v.is_empty()).map(|(i, v)| (i.name.clone(), vec![Test::eq(v)])).collect();
        out.push(Row { when, out: last.to_string() });
    }
    out
}

/// 実データの値の組（入力の順の値・件数）を表に当てた結果: 行ごとの当たった件数・どれにも当たらない値。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tried {
    /// 値の組・件数・当たった行・答え（件数の多い順）
    pub samples: Vec<(Vec<String>, u64, Option<usize>, String)>,
    pub hits: Vec<u64>,
    pub missed: u64,
    pub total: u64,
}

pub fn try_on(t: &Table, samples: &[(Vec<String>, u64)]) -> Tried {
    let r = Ready::new(t);
    let mut out = Tried { hits: vec![0; t.rows.len()], ..Default::default() };
    for (vs, n) in samples {
        let vals: Vec<V> = vs.iter().map(|v| V::Str(v.clone())).collect();
        let (hit, v) = r.find(&vals);
        out.total += n;
        match hit {
            Some(i) => out.hits[i] += n,
            None => out.missed += n,
        }
        out.samples.push((vs.clone(), *n, hit, text_of(&v)));
    }
    out.samples.sort_by_key(|x| std::cmp::Reverse(x.1));
    out
}

#[cfg(test)]
mod tests;
