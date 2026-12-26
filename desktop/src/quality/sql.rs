//! 品質データ（SQLite）を引く SQL（LotScope の desktop/src/lotlist.rs の query・slicer を写した物。比べ方・空欄の決まり・
//! 日付の読み方・並べ替えの鍵・* ? の書き方は LotScope と同じ）。
//!
//! LotScope と違う所（DefectTrace の画面に合わせた）:
//! - 値は画面に出す字で返す（数は JavaScript と同じ字: 2.0 は「2」）。式（計算列）・検索・比べ方も同じ字を見る（見えている字で絞れる）
//! - 計算列は表示列の設定の式（中身の `formula::Calc`。画面の表と同じ引き方）を SQL の関数にし、並べ替えと条件に使える
//! - 移していない物: まとめ（ロット番号の段）・色付け・計算列のスライサーの組・明細の行の番号・作業でまとめる・検索の索引

use crate::formula::{self, Calc, V};
use crate::guard::Hold;
use crate::lotdsp::digit;
use crate::masters::{is_space, strip};
use chrono::{Datelike, Duration as Days, NaiveDate};
use rusqlite::functions::{Context, FunctionFlags};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{params_from_iter, Connection, OpenFlags};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Instant, SystemTime};

pub const MAX_FILTERS: usize = 20;
pub const MAX_SORTS: usize = 4;
pub const PAGE_SIZE_MAX: i64 = 5000;
pub const PAGE_SIZE_DEFAULT: i64 = 500;
/// 値の一覧（見出しの「値で絞る」）に並べる数の上限・「値を選ぶ」で一度に選べる数（LotScope のスライサーと同じ値）
pub const MAX_VALUES: usize = 1000;
const DATE_SAMPLE: usize = 60;
const DATE_RATIO: f64 = 0.8;
/// 表の候補（設定の表が無いとき。LotScope の品質データ・作業実績と同じ並び）
pub const TABLE_CANDIDATES: &[&str] = &["仕掛", "品質情報", "品質", "保留", "実績", "作業実績"];
const LOT_COLUMN_CANDIDATES: &[&str] = &["ロット番号", "ﾛｯﾄ番号", "ロット№", "LTNO"];
/// 比べ方（LotScope の ALLOWED_OPS のうち、一覧の絞り込みで使う物）
pub const OPS: &[&str] = &[
    "contains",
    "not_contains",
    "eq",
    "neq",
    "starts",
    "not_starts",
    "starts_any",
    "ends",
    "not_ends",
    "gt",
    "gte",
    "lt",
    "lte",
    "empty",
    "not_empty",
    "within_days",
    "within_weeks",
    "within_months",
    "within_years",
    "in",
    "date_range",
];
/// 空欄の決まり（前後の空白〈半角・全角・タブ・改行〉を除いて空なら空欄）
const BLANK_CHARS: &str = "' ' || char(9, 10, 13, 12288)";
const LIKE_ESCAPE: &str = "ESCAPE '\\'";

// ------------------------------------------------------------------ 値の字（画面に出す字・SQL の関数が見る字は同じ）

/// セルの値 → 画面に出す字（NULL は None。数は JavaScript と同じ字・バイナリは大きさだけ）。
pub fn cell_text(v: ValueRef<'_>) -> Option<String> {
    match v {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) => Some(formula::js_num(f)),
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Some(format!("（バイナリ {} バイト）", b.len())),
    }
}

/// Access の Val: 頭の数だけを読む（読めなければ 0）。
pub fn val(s: &str) -> f64 {
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() && is_space(cs[i]) {
        i += 1;
    }
    let mut text = String::new();
    if i < cs.len() && (cs[i] == '+' || cs[i] == '-') {
        text.push(cs[i]);
        i += 1;
    }
    let start = i;
    while let Some(d) = cs.get(i).and_then(|c| digit(*c)) {
        text.push(char::from_digit(d, 10).unwrap_or('0'));
        i += 1;
    }
    if i == start {
        return 0.0;
    }
    if cs.get(i) == Some(&'.') && cs.get(i + 1).and_then(|c| digit(*c)).is_some() {
        text.push('.');
        i += 1;
        while let Some(d) = cs.get(i).and_then(|c| digit(*c)) {
            text.push(char::from_digit(d, 10).unwrap_or('0'));
            i += 1;
        }
    }
    text.parse().unwrap_or(0.0)
}

fn take_digits(cs: &[char], at: usize, n: usize) -> Option<u32> {
    let mut v = 0;
    for k in 0..n {
        v = v * 10 + digit(*cs.get(at + k)?)?;
    }
    Some(v)
}

fn no_newline(cs: &[char]) -> bool {
    !cs.contains(&'\n')
}

/// 年・区切り・月(1〜2桁)・区切り・日(1〜2桁)・(空白か T で始まる続き)
fn sep_date(cs: &[char], year_digits: usize) -> Option<(u32, u32, u32)> {
    let y = take_digits(cs, 0, year_digits)?;
    let sep = |c: Option<&char>| matches!(c, Some('/' | '-' | '.'));
    if !sep(cs.get(year_digits)) {
        return None;
    }
    let m0 = year_digits + 1;
    for ml in [2, 1] {
        let Some(m) = take_digits(cs, m0, ml) else { continue };
        if !sep(cs.get(m0 + ml)) {
            continue;
        }
        let d0 = m0 + ml + 1;
        for dl in [2, 1] {
            let Some(d) = take_digits(cs, d0, dl) else { continue };
            let tail = &cs[d0 + dl..];
            if tail.is_empty() || (matches!(tail[0], ' ' | 'T') && no_newline(&tail[1..])) {
                return Some((y, m, d));
            }
        }
    }
    None
}

/// 2026年9月28日
fn kanji_date(cs: &[char]) -> Option<(u32, u32, u32)> {
    let y = take_digits(cs, 0, 4)?;
    if cs.get(4) != Some(&'年') {
        return None;
    }
    let skip = |mut i: usize| {
        while i < cs.len() && is_space(cs[i]) {
            i += 1;
        }
        i
    };
    let m0 = skip(5);
    for ml in [2, 1] {
        let Some(m) = take_digits(cs, m0, ml) else { continue };
        if cs.get(m0 + ml) != Some(&'月') {
            continue;
        }
        let d0 = skip(m0 + ml + 1);
        for dl in [2, 1] {
            let Some(d) = take_digits(cs, d0, dl) else { continue };
            if cs.get(d0 + dl) == Some(&'日') && no_newline(&cs[d0 + dl + 1..]) {
                return Some((y, m, d));
            }
        }
    }
    None
}

/// 20260928（8 桁・後ろは空白で始まる続きならよい）
fn compact_date(cs: &[char]) -> Option<(u32, u32, u32)> {
    let (y, m, d) = (take_digits(cs, 0, 4)?, take_digits(cs, 4, 2)?, take_digits(cs, 6, 2)?);
    let tail = &cs[8..];
    (tail.is_empty() || (is_space(tail[0]) && no_newline(&tail[1..]))).then_some((y, m, d))
}

fn iso(y: u32, m: u32, d: u32) -> Option<String> {
    let leap = (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400);
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    ((1..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days[(m - 1) as usize]).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

/// 日付と読めれば "YYYY-MM-DD"（LotScope の ToDate と同じ順に試し、最初に形が合った読み方で決める）。
pub fn to_date(s: &str) -> Option<String> {
    let cs: Vec<char> = strip(s).chars().collect();
    if cs.is_empty() {
        return None;
    }
    let (y, m, d) = sep_date(&cs, 4)
        .or_else(|| kanji_date(&cs))
        .or_else(|| compact_date(&cs))
        .or_else(|| sep_date(&cs, 2).map(|(y, m, d)| (y + 2000, m, d)))?;
    iso(y, m, d)
}

/// Python の float(s)（前後の空白・+ の頭・指数を読む）
fn py_float(s: &str) -> Option<f64> {
    let t = strip(s).to_ascii_lowercase().replace('_', "");
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    t.parse::<f64>().ok()
}

/// 並べ替えの鍵: 空欄は NULL、数と数に読める字は数、ほかは前後の空白を除いた字。
pub fn sort_key(v: ValueRef<'_>) -> Sql {
    match v {
        ValueRef::Null => Sql::Null,
        ValueRef::Integer(i) => Sql::Integer(i),
        ValueRef::Real(f) => Sql::Real(f),
        x => {
            let text = cell_text(x).unwrap_or_default();
            let s = strip(&text);
            if s.is_empty() {
                Sql::Null
            } else if let Some(f) = py_float(s).filter(|f| f.is_finite()) {
                Sql::Real(f)
            } else {
                Sql::Text(s.to_string())
            }
        }
    }
}

/// 式の答え → SQLite の値（整数に読める数は整数）
fn sql_of(v: &V) -> Sql {
    match v {
        V::Null => Sql::Null,
        V::Num(f) if !f.is_finite() => Sql::Text(formula::js_num(*f)),
        V::Num(f) if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 => Sql::Integer(*f as i64),
        V::Num(f) => Sql::Real(*f),
        V::Str(s) => Sql::Text(s.clone()),
    }
}

pub fn sql_err(e: rusqlite::Error) -> String {
    match e {
        rusqlite::Error::SqliteFailure(_, Some(m)) => m,
        e => e.to_string(),
    }
}

/// 識別子を " " で括る
pub fn qi(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// 読み取り専用で開き、SQL の中で使う関数を入れる。
pub fn connect_ro(path: &Path) -> Result<Connection, String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c =
        Connection::open_with_flags(path, flags).map_err(|e| format!("データを開けませんでした: {}（{}）", path.display(), sql_err(e)))?;
    let _ = c.busy_timeout(std::time::Duration::from_secs(10));
    add_functions(&c)?;
    Ok(c)
}

/// SQL の中で使う関数（CStr・Val・ToDate・SortKey）を入れる
pub fn add_functions(c: &Connection) -> Result<(), String> {
    let det = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    let add =
        |name: &str, n: i32, f: fn(&mut Context<'_>) -> rusqlite::Result<Sql>| c.create_scalar_function(name, n, det, f).map_err(sql_err);
    add("CStr", 1, |ctx| Ok(Sql::Text(cell_text(ctx.get_raw(0)).unwrap_or_default())))?;
    add("Val", 1, |ctx| Ok(Sql::Real(val(&cell_text(ctx.get_raw(0)).unwrap_or_default()))))?;
    add("ToDate", 1, |ctx| Ok(cell_text(ctx.get_raw(0)).and_then(|s| to_date(&s)).map(Sql::Text).unwrap_or(Sql::Null)))?;
    add("SortKey", 1, |ctx| Ok(sort_key(ctx.get_raw(0))))
}

// ------------------------------------------------------------------ 表と列

pub fn tables(c: &Connection) -> Result<Vec<String>, String> {
    let mut st = c
        .prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .map_err(sql_err)?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

/// 頼まれた表 → 設定の表 → 候補の完全一致 → 候補を含む名前 → 最初の表。
pub fn pick_table(names: &[String], asked: &str, preferred: &str) -> String {
    for want in [asked, preferred] {
        if !want.is_empty() && names.iter().any(|n| n == want) {
            return want.into();
        }
    }
    for c in TABLE_CANDIDATES {
        if names.iter().any(|n| n == c) {
            return c.to_string();
        }
    }
    for c in TABLE_CANDIDATES {
        if let Some(n) = names.iter().find(|n| n.contains(c)) {
            return n.clone();
        }
    }
    names.first().cloned().unwrap_or_default()
}

/// 表の列（同じ名前の列は最初の物だけ）
pub fn columns(c: &Connection, t: &str) -> Result<Vec<String>, String> {
    let mut st = c.prepare(&format!("PRAGMA table_info({})", qi(t))).map_err(sql_err)?;
    let rows = st.query_map([], |r| r.get::<_, String>(1)).map_err(sql_err)?;
    let raw: Vec<String> = rows.collect::<Result<_, _>>().map_err(sql_err)?;
    let mut out: Vec<String> = vec![];
    for x in raw {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    Ok(out)
}

/// ロット番号の列（候補の名前 → 「ロット」を含む名前。無ければ空）
pub fn lot_column(cs: &[String]) -> String {
    for c in LOT_COLUMN_CANDIDATES {
        if cs.iter().any(|x| x == c) {
            return c.to_string();
        }
    }
    cs.iter().find(|c| c.contains("ロット") || c.contains("ﾛｯﾄ")).cloned().unwrap_or_default()
}

/// 日付と読める列の覚え（写し・その更新時刻・表 → 列）。値の少ない列は全部の行をなめるので、頁を送るたびに見ない
type Dated = HashMap<(String, Option<SystemTime>, String), Vec<String>>;
static DATED: LazyLock<Mutex<Dated>> = LazyLock::new(Mutex::default);

/// 日付と読める列（先頭の空でない 60 行のうち 8 割が日付と読める列）。cs は表の全部の列
pub fn date_columns(c: &Connection, t: &str, cs: &[String]) -> Result<Vec<String>, String> {
    let Some(file) = c.path().filter(|p| !p.is_empty()) else { return look_dates(c, t, cs) };
    let at = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let k = (file.to_string(), at, t.to_string());
    if let Some(v) = DATED.hold().get(&k) {
        return Ok(v.clone());
    }
    let v = look_dates(c, t, cs)?;
    let mut m = DATED.hold();
    if m.len() > 200 {
        m.clear();
    }
    m.insert(k, v.clone());
    Ok(v)
}

fn look_dates(c: &Connection, t: &str, cs: &[String]) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for col in cs {
        let q = qi(col);
        let mut st = c
            .prepare(&format!("SELECT {q} FROM {} WHERE {q} IS NOT NULL AND CStr({q})<>'' LIMIT {DATE_SAMPLE}", qi(t)))
            .map_err(sql_err)?;
        let mut rows = st.query([]).map_err(sql_err)?;
        let (mut n, mut dated) = (0usize, 0usize);
        while let Some(r) = rows.next().map_err(sql_err)? {
            n += 1;
            if cell_text(r.get_ref(0).map_err(sql_err)?).and_then(|s| to_date(&s)).is_some() {
                dated += 1;
            }
        }
        if n > 0 && dated as f64 / n as f64 >= DATE_RATIO {
            out.push(col.clone());
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ 計算列（式を SQL の関数に）

/// 計算列の名前 → SQL の式
pub type Exprs = HashMap<String, String>;

/// 表示列の設定の式（{formulas: {列: 式}, names: {列: 表示名}}）→ 引き方。式が無ければ None。
pub fn calc_of(v: &Value) -> Option<Calc> {
    let strs = |k: &str| -> Vec<(String, String)> {
        v[k].as_object()
            .map(|m| {
                m.iter().filter_map(|(a, b)| b.as_str().map(|b| (a.chars().take(200).collect(), b.chars().take(4000).collect()))).collect()
            })
            .unwrap_or_default()
    };
    let (f, n) = (strs("formulas"), strs("names"));
    if f.iter().all(|(_, x)| formula::js_trim(x).is_empty()) {
        return None;
    }
    Some(Calc::new(f.iter().map(|(a, b)| (a, b)), n.iter().map(|(a, b)| (a, b))))
}

/// 式を持つ列を SQL の関数にする（DtCalcN(式が使う元の列…)）。読めない式・元に無い列を使う式の列は外す（並べ替え・条件に使えない）。
pub fn register(c: &Connection, calc: &Calc, names: &[String], cs: &[String]) -> Result<Exprs, String> {
    let mut exprs = Exprs::new();
    for (i, name) in names.iter().enumerate() {
        if !calc.has(name) || formula::compiled(calc.formula(name)).is_none() {
            continue;
        }
        let Some(deps) = calc.sources(name, cs) else { continue };
        let (calc2, name2, deps2) = (calc.clone(), name.clone(), deps.clone());
        let fname = format!("DtCalc{i}");
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        c.create_scalar_function(fname.as_str(), deps.len() as i32, flags, move |ctx| {
            let mut vals: HashMap<&str, Option<String>> = HashMap::with_capacity(deps2.len());
            for (k, d) in deps2.iter().enumerate() {
                vals.insert(d.as_str(), cell_text(ctx.get_raw(k)));
            }
            // 行に無い列は「無い」（表示名として引き直す）。NULL の列は行にある（空の字。画面の表の行と同じ）
            let get = |k: &str| vals.get(k).map(|v| V::Str(v.clone().unwrap_or_default()));
            Ok(sql_of(&calc2.raw(&name2, &get)))
        })
        .map_err(sql_err)?;
        exprs.insert(name.clone(), format!("{fname}({})", deps.iter().map(|d| qi(d)).collect::<Vec<_>>().join(", ")));
    }
    Ok(exprs)
}

// ------------------------------------------------------------------ 条件

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub column: String,
    pub op: String,
    pub value: String,
    /// in のときだけ: 値をまとめる形（date・month・year。ほかは ""）
    pub key: String,
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => strip(s).to_string(),
        Value::Null => String::new(),
        x => x.to_string(),
    }
}

/// 条件の並び（JSON の配列）→ 使える条件だけ（無い列・知らない比べ方は外す。20 まで）。
pub fn filters_of(v: &Value, cols: &[String]) -> Vec<Filter> {
    let mut out = vec![];
    for it in v.as_array().into_iter().flatten().take(MAX_FILTERS) {
        let (column, mut op, value) = (text(&it["column"]), text(&it["op"]), text(&it["value"]));
        if op.is_empty() {
            op = "contains".into();
        }
        if cols.contains(&column) && OPS.contains(&op.as_str()) {
            let k = text(&it["key"]);
            let key = if op == "in" && ["date", "month", "year"].contains(&k.as_str()) { k } else { String::new() };
            out.push(Filter { column, op, value, key });
        }
    }
    out
}

/// 列（か SQL の式）を字にして前後の空白を除いた式
fn trimmed(q: &str) -> String {
    format!("TRIM(CStr({q}), {BLANK_CHARS})")
}

/// 値の一覧・値を選ぶの値の式（前後の空白を除き、空は NULL。日付の列は日・年月・年にまとめられる）
fn value_key(q: &str, key: &str) -> String {
    let plain = format!("NULLIF({}, '')", trimmed(q));
    let head = match key {
        "date" => format!("ToDate({q})"),
        "month" => format!("SUBSTR(ToDate({q}), 1, 7)"),
        "year" => format!("SUBSTR(ToDate({q}), 1, 4)"),
        _ => return plain,
    };
    format!("COALESCE({head}, {plain})")
}

/// in の値（JSON 配列の字）→ 字の並び（"" は空欄）
pub fn in_values(value: &str) -> Vec<String> {
    match serde_json::from_str::<Value>(value) {
        Ok(Value::Array(items)) => items.iter().filter_map(|x| x.as_str().map(str::to_string)).take(MAX_VALUES).collect(),
        _ => vec![],
    }
}

fn date_range(value: &str) -> (Option<String>, Option<String>) {
    let one = |x: &str| -> Option<String> {
        let x = x.trim();
        let b = x.as_bytes();
        let shape = b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
        let d = if shape { NaiveDate::parse_from_str(x, "%Y-%m-%d").ok()? } else { return None };
        (d.year() >= 1).then(|| d.format("%Y-%m-%d").to_string())
    };
    let (head, tail) = value.split_once("..").unwrap_or((value, ""));
    (one(head), one(tail))
}

pub fn relative_unit(op: &str) -> Option<&'static str> {
    match op {
        "within_days" => Some("days"),
        "within_weeks" => Some("weeks"),
        "within_months" => Some("months"),
        "within_years" => Some("years"),
        _ => None,
    }
}

/// 「今日から N 単位前」の日付（N は 0 以上の整数。読めなければ 0。月・年は月末に合わせる）
pub fn cutoff_date(op: &str, value: &str, today: NaiveDate) -> Result<String, String> {
    let n: i64 = match py_float(value) {
        None => 0,
        Some(f) if f.is_nan() => 0,
        Some(f) if f.is_infinite() => return Err("「以内」の数が大きすぎます".into()),
        Some(f) => (f.trunc().clamp(-1e15, 1e15) as i64).max(0),
    };
    let range = || "「以内」の日付が範囲の外です".to_string();
    let d = match relative_unit(op).unwrap_or("days") {
        "days" => today.checked_sub_signed(Days::try_days(n).ok_or_else(range)?).ok_or_else(range)?,
        "weeks" => today.checked_sub_signed(Days::try_weeks(n).ok_or_else(range)?).ok_or_else(range)?,
        unit => {
            let months = n.checked_mul(if unit == "years" { 12 } else { 1 }).ok_or_else(range)?;
            let total = today.year() as i64 * 12 + today.month0() as i64 - months;
            let (y, m) = (total.div_euclid(12), total.rem_euclid(12) + 1);
            if !(1..=9999).contains(&y) {
                return Err(range());
            }
            let first_next =
                if m == 12 { NaiveDate::from_ymd_opt(y as i32 + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y as i32, m as u32 + 1, 1) };
            let last = first_next.and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(28);
            NaiveDate::from_ymd_opt(y as i32, m as u32, today.day().min(last)).ok_or_else(range)?
        }
    };
    Ok(d.format("%Y-%m-%d").to_string())
}

/// 値 → (LIKE の型, * ? を使ったか)。Excel と同じ * ?（全角の ＊ ？ も）。~ の後ろの * ? ~ はその字そのもの。
pub fn like_pattern(value: &str, mode: &str) -> (String, bool) {
    let chars: Vec<char> = value.chars().collect();
    let (mut out, mut wild, mut i) = (String::new(), false, 0);
    let lit = |out: &mut String, ch: char| {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    };
    let is_wild = |c: char| matches!(c, '*' | '＊' | '?' | '？');
    while i < chars.len() {
        let ch = chars[i];
        if ch == '~' && i + 1 < chars.len() && (is_wild(chars[i + 1]) || chars[i + 1] == '~') {
            i += 1;
            lit(&mut out, chars[i]);
        } else if matches!(ch, '*' | '＊') {
            out.push('%');
            wild = true;
        } else if matches!(ch, '?' | '？') {
            out.push('_');
            wild = true;
        } else {
            lit(&mut out, ch);
        }
        i += 1;
    }
    let p = match mode {
        "contains" => format!("%{out}%"),
        "starts" => format!("{out}%"),
        "ends" => format!("%{out}"),
        _ => out,
    };
    (p, wild)
}

/// * ? を使っていない値の、~ を外した字
fn unescape_wild(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        if chars[i] == '~' && i + 1 < chars.len() && matches!(chars[i + 1], '*' | '＊' | '?' | '？' | '~') {
            i += 1;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 条件 → (WHERE の式の並び, 値の並び)。exprs … 計算列の名前 → SQL の式
pub fn filter_where(filters: &[Filter], today: NaiveDate, exprs: &Exprs) -> Result<(Vec<String>, Vec<Sql>), String> {
    let (mut parts, mut params): (Vec<String>, Vec<Sql>) = (vec![], vec![]);
    for f in filters {
        let (col, op, value) = (exprs.get(&f.column).cloned().unwrap_or_else(|| qi(&f.column)), f.op.as_str(), f.value.as_str());
        match op {
            "contains" | "not_contains" | "starts" | "not_starts" | "ends" | "not_ends" => {
                // 字を比べる（* ? を使える）。否定は空欄も当たる
                let mode = if op.ends_with("contains") {
                    "contains"
                } else if op.ends_with("starts") {
                    "starts"
                } else {
                    "ends"
                };
                if op.starts_with("not_") {
                    parts.push(format!("(CStr({col}) NOT LIKE ? {LIKE_ESCAPE} OR {col} IS NULL)"));
                } else {
                    parts.push(format!("CStr({col}) LIKE ? {LIKE_ESCAPE}"));
                }
                params.push(Sql::Text(like_pattern(value, mode).0));
            }
            "eq" | "neq" => {
                // 前後の空白は除いて比べる。* ? があれば全体を型で
                let (pat, wild) = like_pattern(value, "exact");
                let not = if op == "neq" { "NOT " } else { "" };
                if wild {
                    parts.push(format!("COALESCE({}, '') {not}LIKE ? {LIKE_ESCAPE}", trimmed(&col)));
                    params.push(Sql::Text(pat));
                } else {
                    parts.push(format!("COALESCE({}, ''){}", trimmed(&col), if op == "eq" { "=?" } else { "<>?" }));
                    params.push(Sql::Text(unescape_wild(value)));
                }
            }
            "starts_any" => {
                let vals: Vec<&str> = value.split(',').map(str::trim).filter(|x| !x.is_empty()).take(60).collect();
                if vals.is_empty() {
                    parts.push("0=1".into());
                } else {
                    parts.push(format!(
                        "({})",
                        vals.iter().map(|_| format!("CStr({col}) LIKE ? {LIKE_ESCAPE}")).collect::<Vec<_>>().join(" OR ")
                    ));
                    params.extend(vals.iter().map(|v| Sql::Text(like_pattern(v, "starts").0)));
                }
            }
            "empty" => parts.push(format!("COALESCE({}, '')=''", trimmed(&col))),
            "not_empty" => parts.push(format!("COALESCE({}, '')<>''", trimmed(&col))),
            "gt" | "gte" | "lt" | "lte" => {
                let sign = match op {
                    "gt" => ">",
                    "gte" => ">=",
                    "lt" => "<",
                    _ => "<=",
                };
                parts.push(format!("Val(CStr({col})) {sign} ?"));
                params.push(Sql::Real(val(value)));
            }
            "in" => {
                let vals = in_values(value);
                let k = value_key(&col, &f.key);
                let some: Vec<&String> = vals.iter().filter(|v| !v.is_empty()).collect();
                let mut ors = vec![];
                if !some.is_empty() {
                    ors.push(format!("{k} IN ({})", vec!["?"; some.len()].join(",")));
                }
                if vals.iter().any(String::is_empty) {
                    ors.push(format!("{k} IS NULL"));
                }
                parts.push(if ors.is_empty() { "0=1".into() } else { format!("({})", ors.join(" OR ")) });
                params.extend(some.into_iter().map(|v| Sql::Text(v.clone())));
            }
            "date_range" => {
                let (lo, hi) = date_range(value);
                let mut and = vec![format!("ToDate({col}) IS NOT NULL")];
                for (sign, v) in [(">=", lo), ("<=", hi)] {
                    if let Some(v) = v {
                        and.push(format!("ToDate({col}) {sign} ?"));
                        params.push(Sql::Text(v));
                    }
                }
                parts.push(format!("({})", and.join(" AND ")));
            }
            _ if relative_unit(op).is_some() => {
                parts.push(format!("ToDate({col}) >= ?"));
                params.push(Sql::Text(cutoff_date(op, value, today)?));
            }
            _ => {}
        }
    }
    Ok((parts, params))
}

/// 全列の検索（どれかの列の字に語を含む行。* ? を使える）
fn search_where(cs: &[String], q: &str) -> (String, Vec<Sql>) {
    let (pat, _) = like_pattern(q, "contains");
    (
        format!("({})", cs.iter().map(|x| format!("CStr({}) LIKE ? {LIKE_ESCAPE}", qi(x))).collect::<Vec<_>>().join(" OR ")),
        cs.iter().map(|_| Sql::Text(pat.clone())).collect(),
    )
}

// ------------------------------------------------------------------ 並べ替え

/// 並べ替え 1 つ（列・向き・鍵の形）
#[derive(Debug, Clone, PartialEq)]
pub struct Sort {
    pub column: String,
    pub desc: bool,
    /// date・month・year・round:N（N は 0〜10）。ほかは ""（そのままの値）
    pub key: String,
}

fn sort_key_kind(v: &str) -> String {
    let k = v.to_lowercase();
    if ["date", "month", "year"].contains(&k.as_str()) {
        return k;
    }
    match k.strip_prefix("round:") {
        Some(n) if (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) => {
            format!("round:{}", n.parse::<u32>().unwrap_or(0).min(10))
        }
        _ => String::new(),
    }
}

pub fn sorts_of(v: &Value, cols: &[String]) -> Vec<Sort> {
    let mut out: Vec<Sort> = vec![];
    for it in v.as_array().into_iter().flatten() {
        let column = text(&it["column"]);
        if !cols.contains(&column) || out.iter().any(|s| s.column == column) {
            continue;
        }
        out.push(Sort { column, desc: text(&it["dir"]).eq_ignore_ascii_case("desc"), key: sort_key_kind(&text(&it["key"])) });
        if out.len() >= MAX_SORTS {
            break;
        }
    }
    out
}

/// 並べ替えの式（ふだんは SortKey。ロット番号の列は大小を同じに。日付の形で見せる列は日付の頭、小数 N 桁で見せる列は丸めた数）
fn order_key(s: &Sort, lot: &str, exprs: &Exprs) -> Vec<String> {
    let q = exprs.get(&s.column).cloned().unwrap_or_else(|| qi(&s.column));
    let head = match s.key.as_str() {
        "date" => Some(format!("ToDate({q})")),
        "month" => Some(format!("SUBSTR(ToDate({q}), 1, 7)")),
        "year" => Some(format!("SUBSTR(ToDate({q}), 1, 4)")),
        _ => None,
    };
    if let Some(h) = head {
        return vec![h, format!("CASE WHEN ToDate({q}) IS NULL THEN SortKey({q}) END")];
    }
    if let Some(n) = s.key.strip_prefix("round:") {
        return vec![format!("CASE WHEN typeof(SortKey({q})) IN ('integer', 'real') THEN ROUND(SortKey({q}), {n}) ELSE SortKey({q}) END")];
    }
    vec![if s.column == lot { format!("SortKey(UPPER(CStr({q})))") } else { format!("SortKey({q})") }]
}

/// 空欄はどちらの向きでも後ろ（見たい値が先に来る）
fn order_sql(order: &[Sort], lot: &str, exprs: &Exprs) -> String {
    order
        .iter()
        .flat_map(|s| {
            let d = if s.desc { "DESC" } else { "ASC" };
            order_key(s, lot, exprs).into_iter().map(move |x| format!("({x}) IS NULL, {x} {d}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// ------------------------------------------------------------------ 問い合わせ

/// 画面が送る問い合わせ（JSON）。
#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub table: String,
    pub page: i64,
    pub page_size: i64,
    pub search: String,
    pub filters: Value,
    pub sorts: Value,
    pub calc: Value,
}

impl Ask {
    pub fn of(v: &Value, default_size: i64) -> Ask {
        let n = |k: &str, d: i64| v[k].as_i64().or_else(|| v[k].as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(d);
        let size = if default_size > 0 { default_size } else { PAGE_SIZE_DEFAULT };
        Ask {
            table: text(&v["table"]),
            page: n("page", 1).max(1),
            page_size: n("page_size", size).clamp(1, PAGE_SIZE_MAX),
            search: text(&v["search"]),
            filters: v["filters"].clone(),
            sorts: v["sorts"].clone(),
            calc: v["calc"].clone(),
        }
    }
}

/// 開いた表の材料（表・列・計算列の式）
struct Opened {
    c: Connection,
    names: Vec<String>,
    t: String,
    cs: Vec<String>,
    exprs: Exprs,
}

fn open(path: &Path, a: &Ask, preferred: &str) -> Result<Opened, String> {
    let c = connect_ro(path)?;
    let names = tables(&c)?;
    let t = pick_table(&names, &a.table, preferred);
    if t.is_empty() {
        return Err("データにテーブルが1つもありません。".into());
    }
    let cs = columns(&c, &t)?;
    // 変換表が自動で当たる列も、画面と同じ値で並べ替え・絞り込みができるように
    let mine = calc_of(&a.calc);
    let auto = crate::conversions::current().dress(&cs, &|x| mine.as_ref().is_some_and(|m| m.has(x)));
    let exprs = if mine.is_none() && auto.is_empty() {
        Exprs::new()
    } else {
        let mut names: Vec<String> = a.calc["formulas"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
        names.extend(auto.iter().map(|d| d.column.clone()));
        names.sort();
        names.dedup();
        register(&c, &mine.unwrap_or_default().dress(&auto), &names, &cs)?
    };
    Ok(Opened { c, names, t, cs, exprs })
}

/// 検索と条件の WHERE（except: この列の条件は外す〈値の一覧で、その列の今の選びにかかわらず全部の値を見せる〉）
fn where_of(o: &Opened, a: &Ask, today: NaiveDate, except: Option<&str>) -> Result<(String, Vec<Sql>, Vec<Filter>), String> {
    let (mut parts, mut params): (Vec<String>, Vec<Sql>) = (vec![], vec![]);
    let q = strip(&a.search);
    if !q.is_empty() {
        let (w, p) = search_where(&o.cs, q);
        parts.push(w);
        params.extend(p);
    }
    let usable: Vec<String> = o.cs.iter().chain(o.exprs.keys()).cloned().collect();
    let fl: Vec<Filter> = filters_of(&a.filters, &usable).into_iter().filter(|f| Some(f.column.as_str()) != except).collect();
    let (fp, fpp) = filter_where(&fl, today, &o.exprs)?;
    parts.extend(fp);
    params.extend(fpp);
    let wh = if parts.is_empty() { String::new() } else { format!(" WHERE {}", parts.join(" AND ")) };
    Ok((wh, params, fl))
}

fn count(c: &Connection, sql: &str, params: &[Sql]) -> Result<i64, String> {
    c.query_row(sql, params_from_iter(params.iter()), |r| r.get::<_, Option<i64>>(0)).map(|v| v.unwrap_or(0)).map_err(sql_err)
}

/// 0 件のとき、「以内」の条件ごとの手がかり（その列のいちばん新しい日付・条件だけなら何件か）
fn date_hints(c: &Connection, t: &str, filters: &[Filter], today: NaiveDate, exprs: &Exprs) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    let qt = qi(t);
    for f in filters.iter().filter(|f| relative_unit(&f.op).is_some()) {
        let col = exprs.get(&f.column).cloned().unwrap_or_else(|| qi(&f.column));
        let cut = cutoff_date(&f.op, &f.value, today)?;
        let (dated, newest): (i64, Option<String>) = c
            .query_row(&format!("SELECT COUNT(*), MAX(ToDate({col})) FROM {qt} WHERE ToDate({col}) IS NOT NULL"), [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(sql_err)?;
        let alone = count(c, &format!("SELECT COUNT(*) FROM {qt} WHERE ToDate({col}) >= ?"), &[Sql::Text(cut.clone())])?;
        out.push(
            json!({"column": f.column, "op": f.op, "value": f.value, "cutoff": cut, "dated": dated, "newest": newest, "alone": alone}),
        );
    }
    Ok(out)
}

/// 1 頁（行は列の並びの字。NULL は null）。preferred … 設定の表
pub fn query(path: &Path, a: &Ask, preferred: &str, today: NaiveDate) -> Result<Value, String> {
    let t0 = Instant::now();
    let o = open(path, a, preferred)?;
    let (wh, params, fl) = where_of(&o, a, today, None)?;
    let lot = lot_column(&o.cs);
    let sortable: Vec<String> = o.cs.iter().chain(o.exprs.keys()).cloned().collect();
    let sorts = sorts_of(&a.sorts, &sortable);
    let order = if sorts.is_empty() { String::new() } else { format!(" ORDER BY {}", order_sql(&sorts, &lot, &o.exprs)) };
    let qt = qi(&o.t);
    let total = count(&o.c, &format!("SELECT COUNT(*) FROM {qt}{wh}"), &params)?;
    let start = (a.page - 1).saturating_mul(a.page_size);
    let cols = o.cs.iter().map(|x| qi(x)).collect::<Vec<_>>().join(", ");
    let mut st = o.c.prepare(&format!("SELECT {cols} FROM {qt}{wh}{order} LIMIT {} OFFSET {start}", a.page_size)).map_err(sql_err)?;
    let mut rows = st.query(params_from_iter(params.iter())).map_err(sql_err)?;
    let mut out: Vec<Value> = vec![];
    while let Some(r) = rows.next().map_err(sql_err)? {
        let mut v = Vec::with_capacity(o.cs.len());
        for i in 0..o.cs.len() {
            v.push(cell_text(r.get_ref(i).map_err(sql_err)?).map(Value::from).unwrap_or(Value::Null));
        }
        out.push(Value::Array(v));
    }
    drop(rows);
    drop(st);
    let n = out.len() as i64;
    let dcols = date_columns(&o.c, &o.t, &o.cs)?;
    let hints = if total == 0 { date_hints(&o.c, &o.t, &fl, today, &o.exprs)? } else { vec![] };
    let mut calc_ok: Vec<&String> = o.exprs.keys().collect();
    calc_ok.sort();
    Ok(json!({
        "table": o.t, "tables": o.names, "columns": o.cs, "lotColumn": lot, "dateColumns": dcols,
        "today": today.format("%Y-%m-%d").to_string(), "dateHints": hints, "rows": out,
        "count": total, "page": a.page, "page_size": a.page_size, "range": if n == 0 { [0, 0] } else { [start + 1, start + n] },
        "filters_applied": fl.len(), "calcColumns": calc_ok,
        "sorts": sorts.iter().map(|s| {
            let mut x = json!({"column": s.column, "dir": if s.desc { "desc" } else { "asc" }});
            if !s.key.is_empty() { x["key"] = json!(s.key); }
            x
        }).collect::<Vec<_>>(),
        "timing": {"server": t0.elapsed().as_millis() as u64},
    }))
}

/// 列の値（重複なし）と件数（ほかの絞り込みのもとで当たる数 n・全部の数 all）。見出しの「値で絞る」の一覧。
/// key … 日付の列を日・年月・年にまとめる。find … 値の中を探す字（一覧が多いとき）
pub fn values(path: &Path, a: &Ask, column: &str, key: &str, find: &str, preferred: &str, today: NaiveDate) -> Result<Value, String> {
    let t0 = Instant::now();
    let o = open(path, a, preferred)?;
    if !o.cs.iter().any(|x| x == column) && !o.exprs.contains_key(column) {
        return Err(format!("列「{column}」がありません。"));
    }
    let (wh, mut params, _) = where_of(&o, a, today, Some(column))?;
    let kind = if ["date", "month", "year"].contains(&key) { key } else { "" };
    let q = o.exprs.get(column).cloned().unwrap_or_else(|| qi(column));
    let hit = match wh.strip_prefix(" WHERE ") {
        Some(w) => format!("SUM(CASE WHEN {w} THEN 1 ELSE 0 END)"),
        None => "COUNT(*)".into(),
    };
    let (find_sql, find_p) = if strip(find).is_empty() {
        (String::new(), vec![])
    } else {
        (format!(" WHERE CStr(v) LIKE ? {LIKE_ESCAPE}"), vec![Sql::Text(like_pattern(strip(find), "contains").0)])
    };
    params.extend(find_p);
    let sql = format!(
        "SELECT v, n, a FROM (SELECT {} AS v, {hit} AS n, COUNT(*) AS a FROM {} GROUP BY 1){find_sql} ORDER BY v IS NULL, SortKey(v), v LIMIT {}",
        value_key(&q, kind),
        qi(&o.t),
        MAX_VALUES + 1
    );
    let mut st = o.c.prepare(&sql).map_err(sql_err)?;
    let mut rows = st.query(params_from_iter(params.iter())).map_err(sql_err)?;
    let mut vals = vec![];
    while let Some(r) = rows.next().map_err(sql_err)? {
        let v = cell_text(r.get_ref(0).map_err(sql_err)?).unwrap_or_default();
        let n: Option<i64> = r.get(1).map_err(sql_err)?;
        let all: i64 = r.get(2).map_err(sql_err)?;
        vals.push(json!({"value": v, "count": n.unwrap_or(0), "all": all}));
    }
    let truncated = vals.len() > MAX_VALUES;
    vals.truncate(MAX_VALUES);
    Ok(json!({"table": o.t, "column": column, "key": kind, "values": vals, "truncated": truncated,
              "timing": {"server": t0.elapsed().as_millis() as u64}}))
}

#[cfg(test)]
mod tests;
