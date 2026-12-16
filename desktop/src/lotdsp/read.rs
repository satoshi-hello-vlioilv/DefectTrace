//! 進度情報の表 → ロットの項目と工程（LotScope の lotdsp.rs の progress_tables・lot_fields・check_lot・build_lot・to_models と同じ答え）。
//!
//! - 実績の表（見出しに 設備・日付・板厚・板幅・重量 と 前オフか後オフ）と設計の表（横・縦）を見出しで見分け、BOX の№で突き合わせる
//! - 設備名は設備マスタで引き当てる（masters::Resolver。同一工程の名前・書き方で読み替えたら renamed に残す）。設定の
//!   only_master_equipment（既定 true）なら、マスタに無い設備の行は取り込まず skipped に残す
//! - 実績が無く設計だけの BOX は「未実績」の工程（値は null）として残し、planned に残す
//! - 数の欄は先頭の数を読む（全角・桁区切り・単位つきも読む）。読めない字は null にし、後ろの数字を捨てたときも warnings で知らせる
//!
//! 列の見出し・見出し項目の名前は設定（lotdsp の actual_columns・design_columns・lot_labels・product_columns）で替えられる。

use super::html::inner_tables;
pub use super::html::Tables;
use super::{compact, digit, py_str, truthy};
use crate::masters::{norm as name_key, strip, How as Hit, Resolver};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

pub const MAX_HTML_CHARS: usize = 5_000_000;
pub const LOT_MAX: usize = 12;
pub const DEFAULT_UNWIND: &str = "上";

const DEFAULT_ACTUAL: [(&str, &str); 10] = [
    ("no", "№"),
    ("equipment", "設備"),
    ("work_date", "日付"),
    ("thickness", "板厚"),
    ("width", "板幅"),
    ("weight", "重量"),
    ("pieces", "枚本"),
    ("length_m", "長さ"),
    ("off_front_m", "前オフ"),
    ("off_back_m", "後オフ"),
];
const DEFAULT_DESIGN: [(&str, &str); 5] =
    [("no", "№"), ("equipment", "設備"), ("horizontal_split", "横"), ("vertical_split", "縦"), ("pieces", "枚本")];
const DEFAULT_LOT_LABELS: [(&str, &str); 7] = [
    ("lot_no", "ロット番号"),
    ("casting_no", "鋳造番号"),
    ("inspection_no", "検査番号"),
    ("order_no", "オーダー番号"),
    ("use_code", "用途"),
    ("use_name", "用途名"),
    ("density", "比重"),
];
const DEFAULT_PRODUCT: [(&str, &str); 5] =
    [("material", "材質"), ("temper", "調質"), ("product_thickness", "板厚"), ("product_width", "板幅"), ("product_length", "板丈")];
const PROCESS_HEADER_KEYS: [&str; 5] = ["設備", "日付", "板厚", "板幅", "重量"];

/// API の並びから読む列（№ を除く。api.rs が使う）
pub fn actual_cols() -> Vec<&'static str> {
    DEFAULT_ACTUAL[1..].iter().map(|(k, _)| *k).collect()
}

pub fn design_cols() -> Vec<&'static str> {
    DEFAULT_DESIGN[1..].iter().map(|(k, _)| *k).collect()
}

// ------------------------------------------------------------------ 数・ロット番号の読み方
/// 桁区切り（「,」と空白）を除く: 先頭の数の小数点・指数より前で、前が数字・後ろがちょうど 3 桁の数字のまとまりのときだけ
fn ungroup(s: &[char]) -> Vec<char> {
    let dig = |c: char| c.is_ascii_digit();
    let (mut out, n) = (Vec::with_capacity(s.len()), s.len());
    let mut i = 0;
    while i < n {
        let c = s[i];
        if matches!(c, '.' | 'e' | 'E') {
            out.extend_from_slice(&s[i..]);
            return out;
        }
        if (c == ',' || crate::masters::is_space(c))
            && out.last().is_some_and(|x: &char| dig(*x))
            && i + 4 <= n
            && s[i + 1..i + 4].iter().all(|x| dig(*x))
            && (i + 4 == n || !dig(s[i + 4]))
        {
            i += 1;
            continue;
        }
        if !(dig(c) || matches!(c, '+' | '-' | ',')) {
            out.extend_from_slice(&s[i..]);
            return out;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 数の欄をどう読めたか
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    Ok,
    Empty,
    Unreadable,
    /// 先頭の数だけを読み、後ろの数字を捨てた
    Extra,
}

/// NFKC で全角をそろえ、桁区切りを除き、先頭の数の全体（符号・小数点・先頭の点・指数）を読み、後ろの単位などの字は捨てる
/// → (値, 様子, 読んだ先頭の字)
pub fn read_number(text: &str) -> (Option<f64>, How, String) {
    let s: String = text.nfkc().collect::<String>().replace('\u{2212}', "-");
    let s = strip(&s);
    if s.is_empty() {
        return (None, How::Empty, String::new());
    }
    let c = ungroup(&s.chars().collect::<Vec<char>>());
    let dig = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let mut i = usize::from(matches!(c.first(), Some('+' | '-')));
    let st = i;
    while dig(i) {
        i += 1;
    }
    let int_d = i - st;
    let mut frac_d = 0;
    if c.get(i) == Some(&'.') && (int_d > 0 || dig(i + 1)) {
        i += 1;
        while dig(i) {
            i += 1;
            frac_d += 1;
        }
    }
    if int_d == 0 && frac_d == 0 {
        return (None, How::Unreadable, String::new());
    }
    if matches!(c.get(i), Some('e' | 'E')) {
        let mut j = i + 1;
        if matches!(c.get(j), Some('+' | '-')) {
            j += 1;
        }
        let e0 = j;
        while dig(j) {
            j += 1;
        }
        if j > e0 {
            i = j;
        }
    }
    let lead: String = c[..i].iter().collect();
    let v: f64 = lead.parse().unwrap_or(f64::NAN);
    if !v.is_finite() {
        return (None, How::Unreadable, String::new());
    }
    let extra = c[i..].iter().any(|x| digit(*x).is_some());
    (Some(v), if extra { How::Extra } else { How::Ok }, lead)
}

pub fn to_number(text: &str) -> Option<f64> {
    read_number(text).0
}

/// 画面の数（小数 dec 桁）が応答の数 raw を丸めた物か（整数の欄は応答も整数のときだけ）
pub fn round_eq(shown: f64, dec: usize, raw: f64) -> bool {
    if (shown - raw).abs() > 0.5 * 10f64.powf(-(dec as f64)) + 1e-9 || (shown - raw).is_nan() {
        return false;
    }
    dec > 0 || (raw - raw.round_ties_even()).abs() < 1e-9
}

/// BOX の№（|値| が 1e9 以上・有限でない数は読まない）
pub fn box_of(f: f64) -> Option<i64> {
    (f.is_finite() && f.abs() < 1e9).then(|| f.trunc() as i64)
}

/// ロット番号の字をそろえる（NFKC・前後の空白・大文字）
pub fn norm_lot(s: &str) -> String {
    strip(&s.nfkc().collect::<String>()).to_uppercase()
}

/// ロット番号（英数字 1〜12 字）
pub fn checked_lot(raw: &str) -> Result<String, String> {
    let lot = norm_lot(raw);
    let ok = !lot.is_empty() && lot.chars().count() <= LOT_MAX && lot.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if ok {
        Ok(lot)
    } else {
        Err(format!("ロット番号の形が違います（{}）", if lot.is_empty() { "空" } else { &lot }))
    }
}

// ------------------------------------------------------------------ 表 → 実績・設計の行
/// 既定の列の名前に、設定（cfg[key]）の名前を重ねる
fn columns(cfg: &Value, key: &str, defaults: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = defaults.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if let Some(o) = cfg.get(key).and_then(Value::as_object) {
        for (k, v) in o {
            let v = py_str(v);
            match out.iter_mut().find(|(n, _)| n == k) {
                Some(slot) => slot.1 = v,
                None => out.push((k.clone(), v)),
            }
        }
    }
    out
}

/// 工程の行（{項目: 画面の字}・BOX の№）
#[derive(Debug, Clone)]
pub struct Row {
    pub no: i64,
    pub cells: Vec<(String, String)>,
}

impl Row {
    pub fn get(&self, k: &str) -> &str {
        self.cells.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("")
    }

    pub fn set(&mut self, k: &str, v: String) {
        match self.cells.iter_mut().find(|(n, _)| n == k) {
            Some(s) => s.1 = v,
            None => self.cells.push((k.to_string(), v)),
        }
    }

    /// 設備名が空で、板厚・板幅・重量のどれも 0 でない数でない行（読まない）
    pub fn blank(&self) -> bool {
        self.get("equipment").is_empty()
            && !["thickness", "width", "weight"].iter().any(|k| to_number(self.get(k)).is_some_and(|f| f != 0.0))
    }
}

fn header_index(header: &[String], cols: &[(String, String)]) -> Vec<(String, usize)> {
    let labels: Vec<String> = header.iter().map(|h| compact(h)).collect();
    cols.iter().filter_map(|(k, label)| labels.iter().position(|l| *l == compact(label)).map(|i| (k.clone(), i))).collect()
}

fn process_rows(rows: &[Vec<String>], cols: &[(String, String)]) -> (Vec<Row>, Vec<(String, usize)>) {
    let idx = header_index(&rows[0], cols);
    let mut out = vec![];
    for r in &rows[1..] {
        let cell = |k: &str| -> String { idx.iter().find(|(n, _)| n == k).and_then(|(_, i)| r.get(*i)).cloned().unwrap_or_default() };
        let Some(no) = to_number(&cell("no")) else { continue };
        let mut row = Row { no: 0, cells: idx.iter().map(|(k, _)| (k.clone(), cell(k))).collect() };
        row.set("equipment", strip(&cell("equipment")).to_string());
        if row.blank() {
            continue;
        }
        let Some(no) = box_of(no) else { continue };
        row.no = no;
        out.push(row);
    }
    (out, idx)
}

#[derive(PartialEq)]
enum Kind {
    Actual,
    Design,
}

fn classify(rows: &[Vec<String>]) -> Option<Kind> {
    let labels: BTreeSet<String> = rows[0].iter().map(|h| compact(h)).collect();
    if !PROCESS_HEADER_KEYS.iter().all(|k| labels.contains(*k)) {
        return None;
    }
    if labels.contains("前オフ") || labels.contains("後オフ") {
        return Some(Kind::Actual);
    }
    (labels.contains("横") && labels.contains("縦")).then_some(Kind::Design)
}

/// 表 → (実績の行, 設計の行)。実績の表・要る列が無ければ Err（理由の字）
fn process_tables(tables: &Tables, cfg: &Value) -> Result<(Vec<Row>, Vec<Row>), String> {
    let actual = tables.iter().find(|t| classify(t) == Some(Kind::Actual));
    let design = tables.iter().find(|t| classify(t) == Some(Kind::Design));
    let Some(actual) = actual else {
        return Err("進度情報の「実績」の表が見つかりません。ロット問い合わせで進度情報タブを開いた画面か確かめてください。".into());
    };
    let acols = columns(cfg, "actual_columns", &DEFAULT_ACTUAL);
    let (actual_rows, actual_idx) = process_rows(actual, &acols);
    let design_rows = design.map(|d| process_rows(d, &columns(cfg, "design_columns", &DEFAULT_DESIGN)).0).unwrap_or_default();
    let missing: Vec<String> = ["equipment", "thickness", "width", "weight"]
        .iter()
        .filter(|k| !actual_idx.iter().any(|(n, _)| n == *k))
        .map(|k| acols.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default())
        .collect();
    if !missing.is_empty() {
        return Err(format!("実績の表に次の列が見つかりません: {}", missing.join("、")));
    }
    Ok((actual_rows, design_rows))
}

/// 見出し項目の小さな表 → [(正規化した見出し, 値)]（先に出たほうを採る）
fn lot_pairs(tables: &Tables) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = vec![];
    let mut put = |k: &str, v: &str| {
        let key = compact(k);
        if !k.is_empty() && !pairs.iter().any(|(n, _)| *n == key) {
            pairs.push((key, v.to_string()));
        }
    };
    for rows in tables {
        if rows.iter().all(|r| r.len() == 2) {
            rows.iter().for_each(|r| put(&r[0], &r[1]));
        } else if rows.len() == 2 && rows[0].len() == rows[1].len() {
            rows[0].iter().zip(&rows[1]).for_each(|(k, v)| put(k, v));
        }
    }
    pairs
}

/// 製品の材質・調質・寸法（見出しに 材質・調質 がある表の最後の行）
fn product(tables: &Tables, cols: &[(String, String)]) -> Vec<(String, String)> {
    for rows in tables {
        let labels: Vec<String> = rows[0].iter().map(|h| compact(h)).collect();
        if labels.iter().any(|l| l == "材質") && labels.iter().any(|l| l == "調質") && rows.len() >= 2 {
            let last = rows.last().unwrap();
            return header_index(&rows[0], cols).into_iter().filter_map(|(k, i)| last.get(i).map(|v| (k, v.clone()))).collect();
        }
    }
    vec![]
}

/// 画面のロットの見出し項目と製品の材質・寸法（字のまま）
pub fn lot_fields(tables: &Tables, cfg: &Value) -> Map<String, Value> {
    let pairs = lot_pairs(tables);
    let mut lot = Map::new();
    for (k, label) in columns(cfg, "lot_labels", &DEFAULT_LOT_LABELS) {
        let key = compact(&label);
        lot.insert(k, json!(pairs.iter().find(|(n, _)| *n == key).map(|(_, v)| v.clone()).unwrap_or_default()));
    }
    for (k, v) in product(tables, &columns(cfg, "product_columns", &DEFAULT_PRODUCT)) {
        lot.insert(k, json!(v));
    }
    lot
}

/// ロットの項目をそろえる（比重・寸法は数に）。読んだロット番号が頼んだ物と違えば Err
pub fn check_lot(mut lot: Map<String, Value>, expect: &str) -> Result<Map<String, Value>, String> {
    for k in ["density", "product_thickness", "product_width", "product_length"] {
        if let Some(v) = lot.get(k) {
            let n = match v {
                Value::Null | Value::Bool(_) => None,
                Value::String(s) => to_number(s),
                x => to_number(&py_str(x)),
            };
            lot.insert(k.into(), n.map(|f| json!(f)).unwrap_or(json!(0)));
        }
    }
    let page_lot = strip(&lot.get("lot_no").filter(|v| truthy(v)).map(py_str).unwrap_or_default()).to_string();
    let want = strip(expect).to_string();
    if !want.is_empty() && !page_lot.is_empty() && name_key(&page_lot) != name_key(&want) {
        return Err(format!("画面のロット番号（{page_lot}）が、取込を頼んだロット番号（{want}）と違います。"));
    }
    if page_lot.is_empty() {
        lot.insert("lot_no".into(), json!(want));
    }
    Ok(lot)
}

// ------------------------------------------------------------------ 行 → 工程
fn int_or(v: &str, def: i64) -> i64 {
    match to_number(v) {
        Some(n) if n != 0.0 && n.abs() < 1e9 => n.round_ties_even() as i64,
        _ => def,
    }
}

/// 実績の数の欄 → 値（空は 0、読めない字は null にして知らせる。先頭の数だけを読んだときも知らせる）
fn num_cell(v: &str, no: i64, label: &str, warnings: &mut Vec<Value>) -> Value {
    let (n, how, lead) = read_number(v);
    match how {
        How::Unreadable => {
            warnings.push(json!(format!("№{no}: {label}「{v}」を数として読めませんでした（空として取り込みました）")));
            return Value::Null;
        }
        How::Extra => warnings.push(json!(format!("№{no}: {label}「{v}」は先頭の「{lead}」だけを数として読みました"))),
        _ => {}
    }
    match n {
        Some(n) if n != 0.0 => json!(n),
        _ => json!(0),
    }
}

/// 取り込みの知らせ
#[derive(Default)]
struct Notes {
    skipped: Vec<Value>,
    renamed: Vec<Value>,
    planned: Vec<Value>,
    warnings: Vec<Value>,
}

/// 実績・設計の行 → 工程の並びと知らせ
fn processes(
    actual: &[Row],
    design: &[Row],
    master: &[crate::masters::Row],
    only_master: bool,
    labels: &[(String, String)],
) -> (Vec<Value>, Notes) {
    let label = |k: &str| labels.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_else(|| k.to_string());
    let resolver = Resolver::new(master);
    let mut notes = Notes::default();
    let mut procs: Vec<Value> = vec![];
    let design_by: BTreeMap<i64, &Row> = design.iter().map(|r| (r.no, r)).collect();
    let actual_by: BTreeMap<i64, &Row> = actual.iter().map(|r| (r.no, r)).collect();
    // 設備名を引き当てる（マスタで絞るのにマスタに無ければ None）
    let resolve = |no: i64, raw: &str, why: &str, notes: &mut Notes| -> Option<String> {
        let hit = resolver.resolve_how(raw);
        if hit.is_none() && only_master {
            notes.skipped.push(json!({"no": no, "equipment": raw, "reason": why}));
            return None;
        }
        let eq = match &hit {
            Some((m, _, _)) => strip(&crate::masters::text(m.get("設備名"))).to_string(),
            None => raw.to_string(),
        };
        if let Some((_, how, pattern)) = &hit {
            if matches!(how, Hit::Alias | Hit::Pattern) && name_key(raw) != name_key(&eq) {
                notes.renamed.push(json!({"no": no, "from": raw, "to": eq, "by": pattern}));
            }
        }
        Some(eq)
    };
    let nos: BTreeSet<i64> = actual_by.keys().chain(design_by.keys()).copied().collect();
    for no in nos {
        let n = procs.len() as i64 + 1;
        let Some(r) = actual_by.get(&no) else {
            let Some(eq) = resolve(no, design_by[&no].get("equipment"), "設備マスタに無い設備（実績なし）", &mut notes)
            else {
                continue;
            };
            notes.planned.push(json!({"no": no, "equipment": eq}));
            procs.push(json!({"no": n, "equipment": eq, "unwind": null, "thickness": null, "width": null, "weight": null,
                              "off_front_m": null, "off_back_m": null, "work_date": "", "design_split": null,
                              "horizontal_split": null, "vertical_split": null, "lotdsp_no": no}));
            continue;
        };
        // 実績の値はあるが名前が空欄 → 設計の名前
        let raw = match (r.get("equipment"), design_by.get(&no)) {
            ("", Some(d)) => d.get("equipment").to_string(),
            (e, _) => e.to_string(),
        };
        if raw.is_empty() {
            notes.skipped.push(json!({"no": no, "equipment": "", "reason": "設備名が実績にも設計にもありません"}));
            continue;
        }
        let Some(eq) = resolve(no, &raw, "設備マスタに無い設備", &mut notes) else { continue };
        let mut d = design_by.get(&no).copied();
        if let Some(dd) = d.filter(|dd| !resolver.same(dd.get("equipment"), &raw)) {
            notes.warnings.push(json!(format!(
                "№{no}: 設計は{}、実績は{raw}でした。実績の設備で取り込み、分割数は実績の枚本を使いました。",
                dd.get("equipment")
            )));
            d = None;
        }
        let nums: Vec<Value> = ["thickness", "width", "weight", "off_front_m", "off_back_m"]
            .iter()
            .map(|k| num_cell(r.get(k), no, &label(k), &mut notes.warnings))
            .collect();
        let dget = |k: &str| d.map(|x| x.get(k)).unwrap_or("");
        let pieces = if dget("pieces").is_empty() { r.get("pieces") } else { dget("pieces") };
        procs.push(json!({"no": n, "equipment": eq, "unwind": DEFAULT_UNWIND, "thickness": nums[0], "width": nums[1],
                          "weight": nums[2], "off_front_m": nums[3], "off_back_m": nums[4], "work_date": r.get("work_date"),
                          "design_split": int_or(pieces, 1), "horizontal_split": int_or(dget("horizontal_split"), 1),
                          "vertical_split": int_or(dget("vertical_split"), 1), "lotdsp_no": no}));
    }
    (procs, notes)
}

/// 進度情報の HTML → (表, 実績の行, 設計の行)
pub fn progress_tables(html: &str, cfg: &Value) -> Result<(Tables, Vec<Row>, Vec<Row>), String> {
    if strip(html).is_empty() {
        return Err("取り込む HTML が空です。".into());
    }
    if html.chars().count() > MAX_HTML_CHARS {
        return Err("HTML が大きすぎます（進度情報の画面だけを渡してください）。".into());
    }
    let tables = inner_tables(html);
    let (a, d) = process_tables(&tables, cfg)?;
    Ok((tables, a, d))
}

/// ロットの項目と実績・設計の行 → (ロット〈processes つき〉, 知らせ)。どの工程も値が無ければ Err
pub fn build_lot(
    mut lot: Map<String, Value>,
    actual: &[Row],
    design: &[Row],
    master: &[crate::masters::Row],
    cfg: &Value,
    source: &str,
) -> Result<(Map<String, Value>, Value), String> {
    let only = cfg.get("only_master_equipment").is_none_or(truthy);
    let (procs, notes) = processes(actual, design, master, only, &columns(cfg, "actual_columns", &DEFAULT_ACTUAL));
    if !procs.iter().any(|p| !p["thickness"].is_null()) {
        return Err("取り込める工程がありません（実績の行が無いか、すべて設備マスタに無い設備です）。".into());
    }
    let imported: Vec<Value> =
        procs.iter().map(|p| json!({"no": p["no"], "lotdsp_no": p["lotdsp_no"], "equipment": p["equipment"]})).collect();
    let report = json!({"source": source, "lot_no": lot.get("lot_no").cloned().unwrap_or(json!("")), "actual_rows": actual.len(),
                        "imported": imported, "skipped": notes.skipped, "renamed": notes.renamed, "planned": notes.planned,
                        "warnings": notes.warnings, "default_unwind": DEFAULT_UNWIND});
    lot.insert("processes".into(), Value::Array(procs));
    Ok((lot, report))
}

/// 工程の項目と既定（計算の入力の形。無い項目は既定で埋める）
const PROC_FIELDS: [(&str, &str); 14] = [
    ("no", ""),
    ("equipment", ""),
    ("unwind", "上"),
    ("thickness", "0"),
    ("width", "0"),
    ("weight", "0"),
    ("off_front_m", "0"),
    ("off_back_m", "0"),
    ("off_front_thickness_mm", "0"),
    ("off_back_thickness_mm", "0"),
    ("work_date", "s"),
    ("design_split", "1"),
    ("horizontal_split", "1"),
    ("vertical_split", "1"),
];
const LOT_FIELDS: [(&str, &str); 11] = [
    ("inspection_no", "s"),
    ("casting_no", "s"),
    ("order_no", "s"),
    ("use_code", "s"),
    ("use_name", "s"),
    ("material", "s"),
    ("temper", "s"),
    ("product_thickness", "0"),
    ("product_width", "0"),
    ("product_length", "0"),
    ("density", "0"),
];

fn default_of(d: &str) -> Value {
    match d {
        "s" => json!(""),
        "上" => json!("上"),
        "0" => json!(0),
        "1" => json!(1),
        _ => Value::Null,
    }
}

/// ロット → 計算の入力の形（LotScope の Lot.to_dict()。知らない項目は落とし、無い項目は既定で埋める）
pub fn to_models(data: &Map<String, Value>, expect: &str) -> Value {
    let mut out = Map::new();
    out.insert("lot_no".into(), json!(data.get("lot_no").filter(|v| truthy(v)).map(py_str).unwrap_or_else(|| expect.to_string())));
    for (k, d) in LOT_FIELDS {
        out.insert(k.into(), data.get(k).cloned().unwrap_or_else(|| default_of(d)));
    }
    let procs: Vec<Value> = data
        .get("processes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let m: Map<String, Value> = PROC_FIELDS
                .iter()
                .map(|(k, d)| {
                    let v = match (*k, p.get(k)) {
                        (_, Some(v)) => v.clone(),
                        ("no", None) => json!(i + 1),
                        _ => default_of(d),
                    };
                    (k.to_string(), v)
                })
                .collect();
            Value::Object(m)
        })
        .collect();
    out.insert("processes".into(), Value::Array(procs));
    Value::Object(out)
}

/// 読んだ物（計算の入力の形のロット・知らせ・表・実績の行・設計の行）
pub struct Read {
    pub lot: Value,
    pub report: Value,
    pub tables: Tables,
    pub actual: Vec<Row>,
    pub design: Vec<Row>,
}

/// 進度情報の HTML → ロットと知らせ。expect は頼んだロット番号（空なら確かめない）
pub fn read_html(html: &str, master: &[crate::masters::Row], cfg: &Value, expect: &str) -> Result<Read, String> {
    let (tables, actual, design) = progress_tables(html, cfg)?;
    let lot = check_lot(lot_fields(&tables, cfg), expect)?;
    let (data, report) = build_lot(lot, &actual, &design, master, cfg, "LotDsp 進度情報")?;
    Ok(Read { lot: to_models(&data, expect), report, tables, actual, design })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_lot_numbers() {
        assert_eq!(to_number(".5"), Some(0.5));
        assert_eq!(to_number("12mm"), Some(12.0), "単位は捨てる");
        assert_eq!(to_number("１，２００"), Some(1200.0), "全角・桁区切り");
        assert_eq!(read_number("7.0/8.0").1, How::Extra);
        assert_eq!(read_number("*").1, How::Unreadable);
        assert_eq!(checked_lot(" ｌ7150c0 ").unwrap(), "L7150C0");
        assert!(checked_lot("L71;50").unwrap_err().contains("L71;50"));
        assert!(checked_lot("").unwrap_err().contains("空"));
        assert!(round_eq(7.0, 3, 7.0004) && !round_eq(7.0, 0, 7.4));
    }
}
