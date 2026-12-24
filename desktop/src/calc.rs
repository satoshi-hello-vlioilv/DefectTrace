//! 転写距離・ピッチ計算（LotScope の calc.rs の calculate を写した物）。画面は ui が持ち、ここは答えだけ（問い合わせの道は `route`）。
//!
//! 答えは LotScope と同じ（同じ鍵・同じビットの数。試験 tests/lotscope_calc.rs が LotScope の焼いた答えと突き合わせる）。そのための決まり:
//! - 浮動小数の式は LotScope と同じ順に書く（足し算・掛け算は順で答えが変わる）。2 乗は C の pow（`pow2`。定数の 2 を畳むと x*x になり、
//!   1 ulp 違うことがある。LotScope の利用者の決め 2026-11-18）
//! - LotScope が整数の 0 を返す所（厚さ 0 の工程の長さ・転写距離・ピッチなど）は整数の 0（`N::Zero`）、値の無い所は null（`N::Null`）
//! - 答えに NaN・inf が出る所は null にする。計算の途中は NaN のまま持つ（後の式が同じ値を読む）
//! - 字の数は Python の float()・int() と同じに読む（前後の空白・全角の数字・数字の間の _・nan・inf）
//!
//! 移さなかった物: LotScope は前の Python 版と例外の型と言葉まで合わせる仕掛け（例外の型の欄 type・Python の dict() の読み方・
//! i64 に入らない整数を桁のまま持つ形 など）を持つが、ここは読めない入力を分かる日本語の Err にするだけ（数の答えは同じ）。
//! 工程は表の並びだけを読む（LotScope は組の並び〈[["no", 1], …]〉や空の字も工程として読む）。設定 calculation の値の型が違うとき
//! （内径の表が並び・字など）は既定の値にする（LotScope は例外）。

use crate::app::Reply;
use crate::config::Config;
use crate::guard::Hold;
use crate::masters::{strip, text, Masters, Resolver, Row};
use serde_json::{json, Map, Value};
use std::f64::consts::PI;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type R<T> = Result<T, String>;

// ---------------------------------------------------------------- 数の読み方（Python の float()・int() と同じ）

/// 10 進の数字の値（ASCII・全角・数学用の数字。Python の int()・float() が数字と読む字のうち、ありうる物）
fn digit(c: char) -> Option<char> {
    let n = c as u32;
    let d = match n {
        0x30..=0x39 => n - 0x30,
        0xFF10..=0xFF19 => n - 0xFF10,
        0x1D7CE..=0x1D7FF => (n - 0x1D7CE) % 10,
        _ => return None,
    };
    char::from_digit(d, 10)
}

/// 数字の並び（数字の間の _ は 1 つまで許す）→ ASCII の数字。空・ほかの字は None
fn digits(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut under = false;
    for c in s.chars() {
        if c == '_' {
            if out.is_empty() || under {
                return None;
            }
            under = true;
        } else {
            out.push(digit(c)?);
            under = false;
        }
    }
    (!out.is_empty() && !under).then_some(out)
}

/// 前後の空白を除き、符号を分ける
fn signed(s: &str) -> (bool, &str) {
    let t = strip(s);
    match t.chars().next() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    }
}

/// Python の float(字)。読めなければ None
pub fn py_float(s: &str) -> Option<f64> {
    let (neg, rest) = signed(s);
    let lower = rest.to_ascii_lowercase();
    let v = if lower == "inf" || lower == "infinity" {
        f64::INFINITY
    } else if lower == "nan" {
        f64::NAN
    } else {
        let (mant, exp) = match rest.find(['e', 'E']) {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        let (ip, fp) = mant.split_once('.').unwrap_or((mant, ""));
        let part = |p: &str| if p.is_empty() { Some(String::new()) } else { digits(p) };
        let (ip, fp) = (part(ip)?, part(fp)?);
        if ip.is_empty() && fp.is_empty() {
            return None;
        }
        let mut t = format!("{}.{}", if ip.is_empty() { "0" } else { &ip }, if fp.is_empty() { "0" } else { &fp });
        if let Some(e) = exp {
            let (eneg, er) = match e.chars().next() {
                Some(c @ ('-' | '+')) => (c == '-', &e[1..]),
                _ => (false, e),
            };
            t = format!("{t}e{}{}", if eneg { "-" } else { "" }, digits(er)?);
        }
        t.parse::<f64>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// Python の int(字)（i128 に入らない数は読めない扱い）
fn py_int(s: &str) -> Option<i128> {
    let (neg, rest) = signed(s);
    let n: i128 = digits(rest)?.parse().ok()?;
    Some(if neg { -n } else { n })
}

/// float(v) と同じ読み方（真偽は 1・0・字は float(字)）。読めなければ None（既定の値は呼ぶ側が決める）
pub fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => py_float(s),
        _ => None,
    }
}

fn n0(v: Option<&Value>) -> f64 {
    num(v).unwrap_or(0.0)
}

/// max(x, 1)（読めなければ 1。NaN は NaN のまま）
fn at_least_1(v: Option<&Value>) -> f64 {
    let x = num(v).unwrap_or(1.0);
    if 1.0 > x {
        1.0
    } else {
        x
    }
}

/// int(v)（数は 0 の向きへ切る・字は int(字)・真偽は 1・0）
fn int_of(v: &Value) -> R<i128> {
    let bad = || format!("「{}」を整数として読めません", text(Some(v)));
    match v {
        Value::Bool(b) => Ok(*b as i128),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => Ok(i as i128),
            (_, Some(u), _) => Ok(u as i128),
            (_, _, Some(f)) if f.is_finite() && f.abs() < 1e38 => Ok(f.trunc() as i128),
            _ => Err(bad()),
        },
        Value::String(s) => py_int(s).ok_or_else(bad),
        _ => Err(bad()),
    }
}

/// `(v or "").strip()`（字でない値は読めない）
fn sstrip(v: Option<&Value>, what: &str) -> R<String> {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Ok(String::new()),
        Some(Value::String(s)) => Ok(strip(s).to_string()),
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => Ok(String::new()),
        Some(x) => Err(format!("{what}が字ではありません（{x}）。字で送ってください。")),
    }
}

/// 2 乗（C の pow。x*x に替えない）。有限の数の 2 乗があふれたら読めない
fn pow2(x: f64) -> R<f64> {
    let y = x.powf(std::hint::black_box(2.0));
    if y.is_infinite() && x.is_finite() {
        return Err("計算の入力に大きすぎる数があります（2 乗があふれます）。".into());
    }
    Ok(y)
}

/// 答えの数: 値なし（null）・整数の 0・小数（NaN・inf は答えでは null）
#[derive(Debug, Clone, Copy, PartialEq)]
enum N {
    Null,
    Zero,
    F(f64),
}

impl N {
    fn f(self) -> f64 {
        match self {
            N::F(x) => x,
            _ => 0.0,
        }
    }
    /// Python の真偽（NaN は真）
    fn truthy(self) -> bool {
        matches!(self, N::F(x) if x != 0.0)
    }
    fn v(self) -> Value {
        match self {
            N::F(x) if x.is_finite() => json!(x),
            N::Zero => json!(0),
            _ => Value::Null,
        }
    }
}

/// Python の真偽（空の字・並び・表・0・null・false は偽）
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python の str(値)（origins の鍵。小数は repr）
fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_f64() => crate::pyfmt::py_repr(n.as_f64().unwrap_or(0.0)),
        x => x.to_string(),
    }
}

// ---------------------------------------------------------------- 設定（calculation）

/// 設定 calculation（config.rs の defaults の値。鍵が無い・型が違う値は既定）
#[derive(Debug, Clone)]
pub struct Settings {
    pub default_inner_diameter_mm: f64,
    pub hot_inner_diameter_mm: f64,
    pub default_density: f64,
    /// 設備名 → 内径（読めない値は 0）
    pub equipment_inner_diameter_mm: Map<String, Value>,
    /// 後オフ（エンドバック）を重量差から出す設備の名前の頭
    pub end_back_equipment: Vec<String>,
    /// 遡りの板厚比: "adjacent"（隣の工程）・"found"（発見の工程）。答えにそのまま返す
    pub trace_ratio: Value,
    /// 入力に無いときの誤差（%）と発見ピッチ（mm）
    pub tolerance_percent: f64,
    pub found_pitch_mm: f64,
}

impl Settings {
    pub fn from_value(v: &Value) -> Settings {
        let g = |k: &str| v.get(k);
        let end_back = match g("end_back_equipment") {
            None | Some(Value::Null) => vec!["L-".to_string()],
            Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            // 字は 1 字ずつ・表は鍵（LotScope と同じ）
            Some(Value::String(s)) => s.chars().map(String::from).collect(),
            Some(Value::Object(o)) => o.keys().cloned().collect(),
            Some(_) => vec![],
        };
        Settings {
            default_inner_diameter_mm: num(g("default_inner_diameter_mm")).unwrap_or(558.0),
            hot_inner_diameter_mm: num(g("hot_inner_diameter_mm")).unwrap_or(610.0),
            default_density: num(g("default_density")).unwrap_or(2.7),
            equipment_inner_diameter_mm: g("equipment_inner_diameter_mm").and_then(Value::as_object).cloned().unwrap_or_default(),
            end_back_equipment: end_back,
            trace_ratio: g("trace_ratio").cloned().unwrap_or(json!("adjacent")),
            tolerance_percent: num(g("tolerance_percent")).unwrap_or(5.0),
            found_pitch_mm: num(g("found_pitch_mm")).unwrap_or(610.0),
        }
    }

    pub fn of(cfg: &Config) -> Settings {
        Settings::from_value(&cfg.v["calculation"])
    }

    pub fn to_value(&self) -> Value {
        json!({
            "default_inner_diameter_mm": self.default_inner_diameter_mm, "hot_inner_diameter_mm": self.hot_inner_diameter_mm,
            "default_density": self.default_density, "equipment_inner_diameter_mm": self.equipment_inner_diameter_mm,
            "end_back_equipment": self.end_back_equipment, "trace_ratio": self.trace_ratio,
            "tolerance_percent": self.tolerance_percent, "found_pitch_mm": self.found_pitch_mm,
        })
    }

    /// 内径の自動の値（設備ごとの表 → HOT → 既定）
    fn auto_inner_diameter(&self, eq: &str) -> f64 {
        match self.equipment_inner_diameter_mm.get(eq) {
            Some(v) => n0(Some(v)),
            None if eq == "HOT" => self.hot_inner_diameter_mm,
            None => self.default_inner_diameter_mm,
        }
    }

    fn end_back_eligible(&self, eq: &str) -> bool {
        self.end_back_equipment.iter().any(|x| eq.starts_with(x.as_str()))
    }
}

// ---------------------------------------------------------------- 計算

/// 工程の欄（無ければ読めない）
fn req<'a>(p: &'a Row, i: usize, k: &str) -> R<&'a Value> {
    p.get(k).ok_or_else(|| format!("{} 番目の工程に「{k}」がありません。", i + 1))
}

fn direction(v: Option<&Value>) -> R<String> {
    let v = sstrip(v, "巻出し・巻取方向")?;
    Ok(if v == "上" || v == "下" { v } else { String::new() })
}

/// 前工程との重量差から、この工程で取った後オフの長さ（m）。減っていなければ None（鍵を読む順も LotScope と同じ）
fn end_back_m(p: &Row, i: usize, prev: Option<&Row>, density: f64) -> R<Option<f64>> {
    let Some(prev) = prev else { return Ok(None) };
    let t = n0(Some(req(p, i, "thickness")?));
    let w = n0(Some(req(p, i, "width")?));
    if !(t != 0.0 && w != 0.0 && density != 0.0) {
        return Ok(None);
    }
    if n0(Some(req(prev, i - 1, "weight")?)) <= 0.0 || n0(Some(req(p, i, "weight")?)) <= 0.0 {
        return Ok(None);
    }
    let dk = n0(prev.get("weight")) - n0(p.get("weight"));
    if dk <= 0.0 {
        return Ok(None);
    }
    let split = at_least_1(p.get("design_split"));
    let vs = at_least_1(p.get("vertical_split"));
    // 各々 0 でなくても、掛けた数が 0 に潰れることがある（5e-324 × 1e-05 など）
    if w * t * density == 0.0 {
        return Err("計算の入力に小さすぎる数があります（板幅・板厚・比重を掛けた数が 0 になり、割れません）。".into());
    }
    let length = n0(p.get("weight")) * 1000.0 / (w * t * density) / split * vs;
    let dw = n0(Some(req(prev, i - 1, "width")?)) - w;
    let edge_kg = if dw > 0.0 { dw * t * density * length * split / vs / 1000.0 } else { 0.0 };
    let kg = dk - edge_kg;
    if kg <= 0.0 {
        return Ok(None);
    }
    Ok(Some(kg * 1000.0 / (w * t * density) / split * vs))
}

/// オフの合計（前オフ・後オフ ＋ オフの厚さの分の巻き）。厚さ 0 の工程は整数の 0
fn off_hint(off: f64, th: f64, t: f64, r: f64) -> R<N> {
    if t == 0.0 {
        return Ok(N::Zero);
    }
    let a = pow2(th + r)?;
    Ok(N::F(off + PI * (a - pow2(r)?) / t / 1000.0))
}

/// 内径 inner_d・厚さ t の巻きの、内側の長さ inner_len の所の巻き厚（mm）
fn wall(inner_d: f64, inner_len: f64, t: f64) -> f64 {
    let r = inner_d / 2.0;
    let x = r * r + inner_len * t * 1000.0 / PI;
    (if x > 0.0 { x } else { 0.0 }).sqrt() - r
}

/// 工程ごとに、後の段が読む値
#[derive(Clone, Copy)]
struct D {
    front: N,
    back: N,
    after: N,
    inner_d: f64,
    flag: i64,
    head_tail: i64,
    pos: f64,
    inner_len: f64,
    inner_th: f64,
    agreement: N,
    prev_pos: N,
    circ: f64,
}

/// ロットと入力 → 工程ごとの値・仮の発生設備ごとのたどり直し（origins）・最も確からしい発生設備（likely_origin_no）。
/// lot: {processes: [{no, equipment, thickness, width, weight, …}], density}・inputs: {found_equipment: "番号:設備", found_pitch_mm,
/// soil_a_m, soil_b_m, tolerance_percent}。答えの形は LotScope の POST /api/calculate と同じ
pub fn calculate(s: &Settings, m: &Masters, lot: &Value, inputs: &Value) -> R<Value> {
    let lot_o = lot.as_object().ok_or("計算するロット（lot）が表ではありません。")?;
    let inp = inputs.as_object().ok_or("計算の入力（inputs）が表ではありません。")?;
    let mut ps: Vec<Row> = match lot_o.get("processes") {
        Some(Value::Array(a)) => a
            .iter()
            .enumerate()
            .map(|(i, p)| p.as_object().cloned().ok_or_else(|| format!("{} 番目の工程が表ではありません。", i + 1)))
            .collect::<R<_>>()?,
        Some(_) => return Err("ロットの工程（processes）が並びではありません。".into()),
        None => return Err("ロットに工程（processes）がありません。".into()),
    };
    // 発見設備「番号:設備名」の番号
    let fe = match inp.get("found_equipment") {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) if !n.is_f64() => n.to_string(),
        Some(x) => return Err(format!("発見設備（found_equipment）を「番号:設備名」として読めません（{x}）。")),
        None => return Err("計算の入力に発見設備（found_equipment）がありません。".into()),
    };
    let found_no = py_int(fe.split(':').next().unwrap_or(""))
        .ok_or_else(|| format!("発見設備「{fe}」の番号を整数として読めません（「番号:設備名」で送ってください）。"))?;
    let pitch = match inp.get("found_pitch_mm") {
        Some(v) => n0(Some(v)),
        None => s.found_pitch_mm,
    };
    let a = num(inp.get("soil_a_m"));
    let b = num(inp.get("soil_b_m"));
    let tol = num(inp.get("tolerance_percent")).unwrap_or(s.tolerance_percent);
    let (density, density_source) = match num(lot_o.get("density")) {
        Some(d) if d > 0.0 => (d, "lot"),
        _ => (s.default_density, "default"),
    };
    let no_of = |p: &Row, i: usize| int_of(req(p, i, "no")?).map_err(|e| format!("{} 番目の工程の番号（no）: {e}。", i + 1));
    // 発見の厚さ: 番号が発見の番号と同じ最初の工程の厚さ（そこで止まる。後ろの工程の番号はここでは読まない）
    let mut found_t = (0.0, N::Zero);
    for (i, p) in ps.iter().enumerate() {
        if no_of(p, i)? == found_no {
            let t = n0(Some(req(p, i, "thickness")?));
            found_t = (t, N::F(t));
            break;
        }
    }
    let (found_t, found_t_v) = found_t;
    let actual = match (a, b) {
        (Some(a), Some(b)) => Some((b - a).abs()),
        _ => None,
    };
    let actual_v = actual.map(N::F).unwrap_or(N::Null);
    let resolver: Resolver = m.resolver();
    let found_mode = s.trace_ratio == json!("found");
    let zero = D {
        front: N::Zero,
        back: N::Zero,
        after: N::Zero,
        inner_d: 0.0,
        flag: 0,
        head_tail: 0,
        pos: 0.0,
        inner_len: 0.0,
        inner_th: 0.0,
        agreement: N::Null,
        prev_pos: N::Null,
        circ: 0.0,
    };
    let mut d = vec![zero; ps.len()];

    // ① 工程ごとの値
    let eqmap = m.equipment_map();
    let mut eqs: Vec<String> = Vec::with_capacity(ps.len());
    for i in 0..ps.len() {
        let eq = sstrip(Some(req(&ps[i], i, "equipment")?), &format!("{} 番目の工程の設備名", i + 1))?;
        let entered = num(ps[i].get("off_back_m"));
        let ce = resolver.canonical(&eq);
        let auto = if !eq.is_empty() && s.end_back_eligible(&ce) {
            end_back_m(&ps[i], i, if i > 0 { Some(&ps[i - 1]) } else { None }, density)?
        } else {
            None
        };
        let (auto_rw, line_dir) = eqmap.get(&ce).cloned().unwrap_or_default();
        let entered_rw = strip(&text(ps[i].get("rewind_master"))).to_string();
        let rw_input = ["上", "下", "-"].contains(&entered_rw.as_str());
        let t = n0(Some(req(&ps[i], i, "thickness")?));
        let w = n0(Some(req(&ps[i], i, "width")?));
        let kg = n0(Some(req(&ps[i], i, "weight")?));
        let split = at_least_1(ps[i].get("design_split"));
        let vs = at_least_1(ps[i].get("vertical_split"));
        let after = if t * w * density != 0.0 { N::F(kg * 1000.0 / (w * t * density) / split * vs) } else { N::Zero };
        let entered_d = num(ps[i].get("inner_diameter_mm"));
        let auto_d = s.auto_inner_diameter(&eq);
        let input_d = matches!(entered_d, Some(x) if x > 0.0);
        let inner_d = if input_d { entered_d.unwrap_or(0.0) } else { auto_d };
        let r = inner_d / 2.0;
        let off_back_m = entered.unwrap_or(auto.unwrap_or(0.0));
        let front = off_hint(n0(ps[i].get("off_front_m")), n0(ps[i].get("off_front_thickness_mm")), t, r)?;
        // 後オフの合計は直した後の off_back_m で数える
        let back = off_hint(off_back_m, n0(ps[i].get("off_back_thickness_mm")), t, r)?;
        // 焼鈍（AN）の工程は番号を読まない（AN は 1・ほかは番号が発見の番号なら 2、違えば 0）
        let flag = if eq.starts_with("AN") {
            1
        } else if no_of(&ps[i], i)? == found_no {
            2
        } else {
            0
        };
        let source = |input: bool, auto: bool| {
            json!(if input {
                "input"
            } else if auto {
                "auto"
            } else {
                ""
            })
        };
        let p = &mut ps[i];
        p.insert("auto_off_back_m".into(), auto.map(N::F).unwrap_or(N::Null).v());
        p.insert("off_back_source".into(), source(entered.is_some(), auto.is_some()));
        p.insert("off_back_m".into(), N::F(off_back_m).v());
        p.insert("rewind_source".into(), source(rw_input, !auto_rw.is_empty()));
        p.insert("rewind_master".into(), json!(if rw_input { &entered_rw } else { &auto_rw }));
        p.insert("auto_rewind_master".into(), json!(auto_rw));
        p.insert("line_direction".into(), json!(line_dir));
        p.insert("after_length_m".into(), after.v());
        p.insert("auto_inner_diameter_mm".into(), N::F(auto_d).v());
        p.insert("inner_diameter_source".into(), source(input_d, true));
        p.insert("inner_diameter_mm".into(), N::F(inner_d).v());
        p.insert("total_off_front_m".into(), front.v());
        p.insert("total_off_back_m".into(), back.v());
        p.insert("equipment_flag".into(), json!(flag));
        d[i] = D { front, back, after, inner_d, flag, ..zero };
        eqs.push(eq);
    }

    // ② 面・側の反転（巻出しと巻取方向が違えば面が、ライン方向が前と違えば側が裏返る。焼鈍は見ない）
    let (mut face, mut side) = (0, 0);
    for i in 0..ps.len() {
        if i > 0 && !eqs[i].starts_with("AN") {
            let unwind = direction(ps[i].get("unwind"))?;
            let rewind = direction(ps[i].get("rewind_master"))?;
            if !unwind.is_empty() && !rewind.is_empty() && unwind != rewind {
                face = 1 - face;
            }
            let (pl, cl) = (text(ps[i - 1].get("line_direction")), text(ps[i].get("line_direction")));
            if !pl.is_empty() && !cl.is_empty() && pl != cl {
                side = 1 - side;
            }
        }
        ps[i].insert("face_state".into(), json!(face));
        ps[i].insert("side_state".into(), json!(side));
    }

    // ③ 転写距離（発見の工程から前へ遡る）。番号はここで初めて全部の工程を読む（A があるときだけ）
    let mut included: Vec<usize> = vec![];
    let mut nos: Vec<Option<i128>> = vec![None; ps.len()];
    if a.is_some() {
        for (i, p) in ps.iter().enumerate() {
            let n = no_of(p, i)?;
            if n <= found_no {
                included.push(i);
            }
            nos[i] = Some(n);
        }
    }
    let is_found = |i: usize| nos[i] == Some(found_no);
    let mut pos: Option<f64> = None;
    let mut head_tail: i64 = 1;
    for idx in (0..included.len()).rev() {
        let i = included[idx];
        let mut prev_pos = pos.map(N::F).unwrap_or(N::Null);
        let (mut ratio, mut off, mut an_skip) = (1.0_f64, N::F(0.0), false);
        if is_found(i) {
            let av = a.unwrap_or(0.0);
            prev_pos = N::F(av);
            off = d[i].front;
            pos = Some(av + off.f());
            head_tail = 1;
        } else {
            let next = *included.get(idx + 1).ok_or("発見設備の番号の工程がありません（番号の順も確かめてください）。")?;
            if eqs[next].starts_with("AN") {
                an_skip = true;
            } else {
                head_tail = 1 - head_tail;
                let t_row = n0(ps[i].get("thickness"));
                let t_ref = if found_mode { found_t } else { n0(ps[next].get("thickness")) };
                ratio = if t_row != 0.0 { t_ref / t_row } else { 1.0 };
                off = if head_tail == 1 { d[i].front } else { d[i].back };
                pos = Some(pos.unwrap_or(0.0) * ratio + off.f());
            }
        }
        let pos_f = pos.unwrap_or(0.0);
        let other = d[i].after.f() - pos_f;
        let inner_len = if head_tail == 1 { pos_f } else { other };
        let inner_d = d[i].inner_d;
        let t = n0(ps[i].get("thickness"));
        let inner_th = wall(inner_d, inner_len, t);
        let circumference = (2.0 * inner_th + inner_d) * PI / 1000.0;
        let transfer = if is_found(i) {
            actual_v
        } else if found_t != 0.0 {
            N::F(circumference * t / found_t)
        } else {
            N::Zero
        };
        let agreement = match actual {
            Some(act) if act != 0.0 && transfer.truthy() => {
                let tr = transfer.f();
                let (lo, hi) = (if tr < act { tr } else { act }, if tr > act { tr } else { act });
                N::F(lo / hi * 100.0)
            }
            Some(_) => N::Zero,
            None => N::Null,
        };
        let matched = match actual {
            Some(act) => json!(d[i].flag == 0 && (transfer.f() - act).abs() < act * tol / 100.0),
            None => Value::Null,
        };
        d[i] = D { head_tail, pos: pos_f, inner_len, inner_th, agreement, prev_pos, circ: circumference, ..d[i] };
        let p = &mut ps[i];
        p.insert(
            "trace".into(),
            json!({"prev_pos_m": prev_pos.v(), "ratio": N::F(ratio).v(), "off_m": off.v(),
                   "off_side": if an_skip { "" } else if head_tail == 1 { "頭" } else { "尾" },
                   "an_skip": an_skip, "circumference_m": N::F(circumference).v()}),
        );
        p.insert("head_tail".into(), json!(head_tail));
        p.insert("position_from_a_m".into(), N::F(pos_f).v());
        p.insert("position_from_b_m".into(), N::F(other).v());
        p.insert("inner_length_m".into(), N::F(inner_len).v());
        p.insert("inner_thickness_mm".into(), N::F(inner_th).v());
        p.insert("transfer_distance_m".into(), transfer.v());
        p.insert("agreement_percent".into(), agreement.v());
        p.insert("transfer_match".into(), matched);
    }

    // 仮の発生設備ごとのたどり直し（鍵は str(no)。同じ鍵は後の値・最初の位置）
    let mut origins: Vec<(String, Value, N)> = vec![];
    for (k, &xi) in included.iter().enumerate() {
        let x = d[xi];
        if x.flag != 0 {
            continue;
        }
        let circ = x.circ;
        let tx = n0(ps[xi].get("thickness"));
        let outward = if x.head_tail == 1 { 1.0 } else { -1.0 };
        let mut steps: Vec<Value> = vec![];
        let mut prev_p: Option<usize> = None;
        for &pi in &included[k..] {
            let (p, dp) = (&ps[pi], d[pi]);
            let length = dp.after.f();
            let t = n0(p.get("thickness"));
            let spacing = if t != 0.0 { circ * tx / t } else { circ };
            let pos1 = dp.pos;
            let pos2 = pos1 + outward * spacing;
            let a_is_head = dp.head_tail == 1;
            let from_head = |v: f64| if a_is_head { v } else { length - v };
            let mark = |v: f64| {
                let h = from_head(v);
                json!({"from_head_m": N::F(h).v(), "inner_length_m": N::F(h).v(),
                       "wall_mm": N::F(wall(dp.inner_d, if h > 0.0 { h } else { 0.0 }, t)).v()})
            };
            let hs = at_least_1(p.get("horizontal_split"));
            let edge = match prev_p {
                Some(j) => (n0(ps[j].get("width")) - n0(p.get("width")) * hs) / 2.0,
                None => 0.0,
            };
            steps.push(json!({
                "no": p["no"], "equipment": p["equipment"], "thickness": N::F(t).v(), "width": N::F(n0(p.get("width"))).v(),
                "after_length_m": dp.after.v(), "inner_diameter_mm": N::F(dp.inner_d).v(),
                "a_end": if a_is_head { "頭" } else { "尾" }, "inner_end": "頭",
                "spacing_m": N::F(spacing).v(), "ratio_to_origin": N::F(if circ != 0.0 { spacing / circ } else { 1.0 }).v(),
                "marks": [mark(pos1), mark(pos2)],
                "off_front_m": dp.front.v(), "off_back_m": dp.back.v(),
                "off_back_source": p.get("off_back_source").cloned().unwrap_or(json!("")),
                "edge_trim_mm": N::F(if edge > 0.0 { edge } else { 0.0 }).v(),
                "annealing": eqs[pi].starts_with("AN"),
                "is_origin": pi == xi, "is_found": is_found(pi),
            }));
            prev_p = Some(pi);
        }
        let predicted = steps.last().map(|s| s["spacing_m"].clone()).unwrap_or(Value::Null);
        let last = *included.last().unwrap_or(&xi);
        let o = json!({
            "no": ps[xi]["no"], "equipment": ps[xi]["equipment"],
            "soil_a_m": d[last].prev_pos.v(),
            "inner_length_m": N::F(x.inner_len).v(), "inner_thickness_mm": N::F(x.inner_th).v(),
            "inner_diameter_mm": N::F(x.inner_d).v(), "circumference_m": N::F(circ).v(), "thickness": N::F(tx).v(),
            "found_thickness_mm": found_t_v.v(), "predicted_m": predicted, "actual_m": actual_v.v(),
            "agreement_percent": x.agreement.v(), "match": ps[xi]["transfer_match"], "steps": steps,
        });
        let key = py_str(&ps[xi]["no"]);
        match origins.iter_mut().find(|(k2, ..)| *k2 == key) {
            Some(slot) => (slot.1, slot.2) = (o, x.agreement),
            None => origins.push((key, o, x.agreement)),
        }
    }

    // ④ 幅落ち・丈落ち
    for i in 0..ps.len() {
        let (t, w, kg) = (n0(ps[i].get("thickness")), n0(ps[i].get("width")), n0(ps[i].get("weight")));
        let al = d[i].after.f();
        let (mut wl, mut lk, mut lm) = (json!(""), json!(""), json!(""));
        if i > 0 && !eqs[i].is_empty() {
            let dw = n0(ps[i - 1].get("width")) - w;
            if dw != 0.0 {
                wl = N::F(dw * t * density * al * 1000.0 / 1e6).v();
                let dk = n0(ps[i - 1].get("weight")) - kg;
                if dk != 0.0 {
                    lk = N::F(dk).v();
                    lm = if t != 0.0 && w != 0.0 && density != 0.0 { N::F(dk / t / w * 1e6 / 1e3 / density).v() } else { json!("") };
                }
            }
        }
        ps[i].insert("width_loss_kg".into(), wl);
        ps[i].insert("length_loss_kg".into(), lk);
        ps[i].insert("length_loss_m".into(), lm);
    }

    // ⑤ ピッチと候補ロール
    let mut previous_out: Option<N> = None;
    for i in 0..ps.len() {
        let eq = &eqs[i];
        let t = n0(ps[i].get("thickness"));
        let out_pitch = if t != 0.0 { N::F(pitch * found_t / t) } else { N::Zero };
        let in_pitch = previous_out.unwrap_or(N::Zero);
        previous_out = Some(out_pitch);
        let an = eq.starts_with("AN");
        let pin = if eq != "HOT" && !an { in_pitch } else { N::Zero };
        let din = if pin.truthy() { N::F(pin.f() / PI) } else { N::Zero };
        let pout = if !an { out_pitch } else { N::Zero };
        let dout = if pout.truthy() { N::F(pout.f() / PI) } else { N::Zero };
        let cands = candidates(eq, din.f(), dout.f(), &m.rolls, tol, &resolver);
        let p = &mut ps[i];
        p.insert("pitch_in_mm".into(), pin.v());
        p.insert("diameter_in_mm".into(), din.v());
        p.insert("pitch_out_mm".into(), pout.v());
        p.insert("diameter_out_mm".into(), dout.v());
        p.insert("roll_candidates".into(), Value::Array(cands));
    }

    // 合う率の高い順（同じ率は origins の順。率の無い物は外す）
    let mut ranked: Vec<(f64, &Value)> = origins.iter().filter(|o| o.2 != N::Null).map(|o| (o.2.f(), &o.1["no"])).collect();
    ranked.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap_or(std::cmp::Ordering::Equal));
    let likely = ranked.first().map(|r| r.1.clone()).unwrap_or(Value::Null);
    Ok(json!({
        "lot": lot, "inputs": inputs,
        "actual_transfer_distance_m": actual_v.v(),
        "soil_positions_ready": actual.is_some(), "soil_a_ready": a.is_some(),
        "found_thickness_mm": found_t_v.v(), "density": N::F(density).v(), "density_source": density_source,
        "trace_ratio": s.trace_ratio,
        "likely_origin_no": likely,
        "origins": origins.into_iter().map(|(k, o, _)| (k, o)).collect::<Map<_, _>>(),
        "processes": ps.into_iter().map(Value::Object).collect::<Vec<_>>(),
    }))
}

/// 候補ロール（ロールマスタから、対象径が ±誤差% に入り、設備〈同一工程の名前も〉と入出位置が合う物）
fn candidates(eq: &str, dia_in: f64, dia_out: f64, rolls: &[Row], tol: f64, res: &Resolver) -> Vec<Value> {
    if eq.is_empty() {
        return vec![];
    }
    let (lo, hi) = (1.0 - tol / 100.0, 1.0 + tol / 100.0);
    let mut out = vec![];
    for r in rolls {
        let req = strip(&text(r.get("設備"))).to_string();
        if !(req == eq || res.same(&req, eq)) {
            continue;
        }
        let loc = strip(&text(r.get("入出位置"))).to_string();
        let target = if loc == "入側" { dia_in } else { dia_out };
        let rd = num(r.get("ロール径MAX")).unwrap_or(-1.0);
        if target != 0.0 && rd >= 0.0 && target * lo <= rd && rd <= target * hi {
            out.push(json!({
                "name": r.get("ロール名").cloned().unwrap_or(json!("")),
                "location": if loc.is_empty() { "ー".to_string() } else { loc },
                "diameter_max_mm": N::F(rd).v(),
                "diameter_min_mm": num(r.get("ロール径MIN")).map(N::F).unwrap_or(N::Zero).v(),
                "reference": r.get("基準番号").cloned().unwrap_or(json!("")),
                "condition": r.get("ロール使用条件").cloned().unwrap_or(json!("")),
            }));
        }
    }
    out
}

/// 径の近いロール（ピッチ候補の推定径から、設備を決めずに引く）。
///
/// 径は新しいとき（MAX）から削って使い、MIN まで細くなる。だから MIN〜MAX の間（両端に ±tol% の余裕）に入れば「合う」。
/// MIN の無いロールは MAX の ±tol% だけ。並び: 検査した設備のロールが先、次に径の近い順（MIN〜MAX に入る物は差 0）。
/// ここから先の圧延・伸びでピッチが変わることは見ていない（見るのはピッチ計算）。
pub fn rolls_of(dia: f64, eq: &str, m: &Masters, tol: f64) -> Vec<Value> {
    let res = m.resolver();
    let (lo, hi) = (1.0 - tol / 100.0, 1.0 + tol / 100.0);
    let mut out: Vec<(bool, f64, Value)> = m
        .rolls
        .iter()
        .filter_map(|r| {
            let max = num(r.get("ロール径MAX")).filter(|d| *d > 0.0)?;
            let min = num(r.get("ロール径MIN")).filter(|d| *d > 0.0 && *d <= max);
            let from = min.unwrap_or(max);
            if !(dia.is_finite() && from * lo <= dia && dia <= max * hi) {
                return None;
            }
            let off = if dia > max { dia - max } else { (from - dia).max(0.0) };
            let at = strip(&text(r.get("設備"))).to_string();
            let here = !eq.is_empty() && (at == eq || res.same(&at, eq));
            let loc = strip(&text(r.get("入出位置"))).to_string();
            let v = json!({"equipment": at, "here": here, "name": strip(&text(r.get("ロール名"))),
                           "location": if loc == "ー" { "" } else { loc.as_str() }, "max": max, "min": min, "off": crate::pyfmt::round_to(off, 1)});
            Some((here, off, v))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
    out.into_iter().map(|x| x.2).collect()
}

/// 発見設備の既定（LotScope の画面 refreshFoundSelect と同じ決め）: 設備名があり実績のある（厚さが 0 より大きい）工程のうち、
/// 検査計のある最後の工程。検査計のある工程が無ければ最後の実績の工程。答えは (工程の位置, 「番号:設備名」, 検査計があるか)。
/// 番号が無い工程は並びの位置（1 から）
pub fn default_found(processes: &[Value], m: &Masters) -> Option<(usize, String, bool)> {
    let active: Vec<(usize, &Value)> = processes
        .iter()
        .enumerate()
        .filter(|(_, p)| !strip(&text(p.get("equipment"))).is_empty() && num(p.get("thickness")).is_some_and(|t| t > 0.0))
        .collect();
    let meter = |p: &Value| m.has_inspection(&text(p.get("equipment")));
    let (i, p) = active.iter().rev().find(|(_, p)| meter(p)).or(active.last()).copied()?;
    let no = match p.get("no") {
        None | Some(Value::Null) => (i + 1).to_string(),
        Some(v) => py_str(v),
    };
    Some((i, format!("{no}:{}", text(p.get("equipment"))), meter(p)))
}

// ---------------------------------------------------------------- 問い合わせの道

/// 読んだマスタの覚え（10 秒で読み直す。共有の置き場は BOX のこともあり、毎回は読まない）
#[derive(Default)]
pub struct MasterCache(Mutex<Option<(Instant, Arc<Masters>)>>);

const MASTER_TTL: Duration = Duration::from_secs(10);

impl MasterCache {
    pub fn get(&self, cfg: &Config, program: Option<&Path>, reload: bool) -> Arc<Masters> {
        let mut g = self.0.hold();
        match g.as_ref() {
            Some((at, m)) if !reload && at.elapsed() < MASTER_TTL => m.clone(),
            _ => {
                let m = Arc::new(Masters::load(cfg, program));
                *g = Some((Instant::now(), m.clone()));
                m
            }
        }
    }
}

/// マスタの様子（GET /api/calc/masters）
pub fn masters_status(m: &Masters, s: &Settings) -> Value {
    let names: Vec<String> = m.equipment.iter().map(|r| strip(&text(r.get("設備名"))).to_string()).filter(|n| !n.is_empty()).collect();
    let inspection: Vec<&String> = names.iter().filter(|n| m.has_inspection(n)).collect();
    json!({
        "source": m.source, "dir": m.dir.as_ref().map(|d| d.to_string_lossy().into_owned()), "problems": m.problems,
        "equipment": names, "inspection": inspection, "rolls": m.rolls.len(), "settings": s.to_value(),
    })
}

/// 計算の道: GET /api/calc/masters（?reload=1 で読み直す）・POST /api/calc {lot, inputs}・POST /api/calc/found {processes}・
/// POST /api/calc/rolls {dias: [径 mm], eq: 検査した設備} → {tol, rolls: [径ごとの rolls_of]}。
/// ほかの道は None
pub fn route(
    cache: &MasterCache,
    cfg: &Config,
    program: Option<&Path>,
    method: &str,
    path: &str,
    reload: bool,
    body: &Value,
) -> Option<Reply> {
    let s = Settings::of(cfg);
    let m = || cache.get(cfg, program, reload);
    Some(match (method, path) {
        ("GET", "/api/calc/masters") => Reply::json(&masters_status(&m(), &s)),
        ("POST", "/api/calc") => {
            if !body.get("lot").is_some_and(truthy) {
                return Some(Reply::error(400, "計算するロット（lot）がありません。"));
            }
            let Some(inputs) = body.get("inputs") else {
                return Some(Reply::error(400, "計算の入力（inputs）がありません。"));
            };
            match calculate(&s, &m(), &body["lot"], inputs) {
                Ok(v) => Reply::json(&v),
                Err(e) => Reply::error(400, &e),
            }
        }
        ("POST", "/api/calc/found") => {
            let ps = body["processes"].as_array().map(Vec::as_slice).unwrap_or_default();
            match default_found(ps, &m()) {
                Some((i, fe, meter)) => Reply::json(&json!({"index": i, "found_equipment": fe, "meter": meter})),
                None => Reply::json(&json!({"index": null, "found_equipment": null, "meter": false})),
            }
        }
        ("POST", "/api/calc/rolls") => {
            let (m, eq) = (m(), body["eq"].as_str().unwrap_or(""));
            let dias = body["dias"].as_array().map(Vec::as_slice).unwrap_or_default();
            let rolls: Vec<Vec<Value>> =
                dias.iter().map(|d| d.as_f64().map(|d| rolls_of(d, eq, &m, s.tolerance_percent)).unwrap_or_default()).collect();
            Reply::json(&json!({"tol": s.tolerance_percent, "rolls": rolls}))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_like_python() {
        assert_eq!(py_float(" １６１０.７ "), Some(1610.7));
        assert_eq!(py_float("1_613.7"), Some(1613.7));
        assert_eq!(py_float("-1e-3"), Some(-0.001));
        assert!(py_float("nan").unwrap().is_nan() && py_float("-Infinity") == Some(f64::NEG_INFINITY));
        for bad in ["", ".", "1__0", "_1", "1_", "abc", "1e", "１．５"] {
            assert_eq!(py_float(bad), None, "{bad}");
        }
        assert_eq!((py_int(" 8 "), py_int("8.0"), py_int("-1_0")), (Some(8), None, Some(-10)));
        assert_eq!(int_of(&json!(8.9)), Ok(8));
        assert!(int_of(&json!([1])).is_err());
    }

    #[test]
    fn pow_is_not_folded() {
        // 2 乗は C の pow のまま（掛け算 x * x に替えない。glibc では 279.834 の 2 乗が掛け算と最後の桁で違う）
        let x = 279.834_f64;
        assert_eq!(pow2(x).unwrap().to_bits(), x.powf(std::hint::black_box(2.0)).to_bits());
        assert!(pow2(1e200).is_err(), "有限の数の 2 乗があふれたら読めない");
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        assert_ne!(pow2(x).unwrap().to_bits(), (x * x).to_bits(), "pow2 が掛け算に替わっている");
    }

    #[test]
    fn settings_fill_defaults_and_keep_odd_forms() {
        let s = Settings::from_value(&Value::Null);
        assert_eq!((s.default_inner_diameter_mm, s.hot_inner_diameter_mm, s.default_density), (558.0, 610.0, 2.7));
        assert_eq!(s.end_back_equipment, vec!["L-"]);
        assert_eq!(s.auto_inner_diameter("HOT"), 610.0);
        let s = Settings::from_value(&json!({"end_back_equipment": "LT", "equipment_inner_diameter_mm": {"L-2": 508, "X": "x"}}));
        assert!(s.end_back_eligible("TLV") && !s.end_back_eligible("CAL"), "字は 1 字ずつ");
        assert_eq!((s.auto_inner_diameter("L-2"), s.auto_inner_diameter("X")), (508.0, 0.0));
    }

    #[test]
    fn found_defaults_to_the_last_metered_equipment() {
        let m =
            Masters { equipment: vec![json!({"設備名": "TLV", "検査計": "有"}).as_object().unwrap().clone()], ..Default::default() };
        let ps = vec![
            json!({"no": 1, "equipment": "HOT", "thickness": 3}),
            json!({"no": 2, "equipment": "TLV", "thickness": 0.5}),
            json!({"no": 3, "equipment": "KEN", "thickness": 0.5}),
            json!({"no": 4, "equipment": "TLV"}),
        ];
        assert_eq!(default_found(&ps, &m), Some((1, "2:TLV".into(), true)), "実績のない工程は選ばない");
        assert_eq!(default_found(&ps[2..], &m), Some((0, "3:KEN".into(), false)), "検査計が無ければ最後の実績");
        assert_eq!(default_found(&[], &m), None);
    }

    #[test]
    fn unreadable_inputs_are_errors_in_japanese() {
        let s = Settings::from_value(&json!({}));
        let m = Masters::default();
        let lot = json!({"processes": [{"no": 1, "equipment": "TLV", "thickness": 1, "width": 1, "weight": 1}]});
        let e = calculate(&s, &m, &lot, &json!({})).unwrap_err();
        assert!(e.contains("found_equipment"), "{e}");
        let e = calculate(&s, &m, &lot, &json!({"found_equipment": "x:TLV"})).unwrap_err();
        assert!(e.contains("整数"), "{e}");
        let e = calculate(&s, &m, &json!({"processes": [{"no": 1, "thickness": 1}]}), &json!({"found_equipment": "1:TLV"})).unwrap_err();
        assert!(e.contains("「equipment」がありません"), "{e}");
        let v = calculate(&s, &m, &lot, &json!({"found_equipment": "1:TLV", "soil_a_m": 1, "soil_b_m": 4})).unwrap();
        assert_eq!(v["processes"][0]["transfer_distance_m"], json!(3.0));
    }
}
