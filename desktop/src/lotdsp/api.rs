//! LotDsp の API（ログインなし）でロットを読む道と、その項目名を学ぶ係（LotScope の lotdsp.rs の API・KeyMap・learn と同じ答え）。
//!
//! LotDsp の API（searchAction）はログインなしで引けるが、応答の項目名（jbsm・jbx など）は画面の見出しと違い、決まった表も無い。
//! そこで、画面（HTML）で読めたロットと同じロットの API の応答を照らし合わせ、画面の欄の値と同じ値を持つ項目名を候補として絞り込む。
//! 候補が 1 つに絞れ、2 回以上同じ答えになった項目（ロットの欄は既知の名前を信じる）が揃ったら「学び終えた」とし、次から API で読む。
//!
//! 学びの覚えは作業場所の lotdsp_api_map.json（中身の形は LotScope と同じ）。まだ無ければ、この PC の LotScope の作業場所の
//! 同じファイルを最初の覚えとして読む（LotScope のファイルは書き換えない。書くのはいつも DefectTrace の作業場所）。
//! LotScope にある「調べる」「紐づけ」（項目名の調査の道具）と probe（足りない項目の手がかり）は移していない。

use super::read::{self, Row, Tables};
use super::{digit, http, nfkc_strip, py_float, py_str, truthy};
use crate::masters::strip;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const API_PATH: &str = "/service/lotdsp/search//searchAction";
/// 決め: API の日時は日本時間（時）
const TZ_HOURS: i64 = 9;

// ------------------------------------------------------------------ 設定
#[derive(Debug, Clone)]
pub struct ApiCfg {
    pub enabled: bool,
    pub search_url: String,
    pub timeout: f64,
    /// 問い合わせの項目名（lotNo・inspectionNo・page → 送る名前）
    pub fields: Vec<(String, String)>,
    pub entity: String,
    pub candidates: String,
    pub detail: String,
}

impl ApiCfg {
    /// 設定の lotdsp（url と api）から
    pub fn from(li: &Value) -> ApiCfg {
        let a = li.get("api").and_then(Value::as_object).cloned().unwrap_or_default();
        let url = strip(&super::text_of(li.get("url"))).to_string();
        let search = super::text_of(a.get("search_url"));
        let mut fields: Vec<(String, String)> = [("lotNo", "lotNo"), ("inspectionNo", "kensaNo"), ("page", "nowPage")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        if let Some(o) = a.get("request_fields").and_then(Value::as_object) {
            for (k, v) in o {
                match fields.iter_mut().find(|(n, _)| n == k) {
                    Some(s) => s.1 = py_str(v),
                    None => fields.push((k.clone(), py_str(v))),
                }
            }
        }
        let s = |k: &str, d: &str| a.get(k).map(py_str).unwrap_or_else(|| d.to_string());
        ApiCfg {
            enabled: a.get("enabled").is_none_or(truthy) && (!url.is_empty() || !search.is_empty()),
            search_url: if search.is_empty() { super::with_site(&url, API_PATH) } else { search },
            timeout: super::seconds(a.get("timeout_seconds"), 15.0),
            fields,
            entity: s("entity_path", "entity"),
            candidates: s("candidates_path", "searchKeyInfos"),
            detail: s("detail_path", "staffCommonBean"),
        }
    }

    fn field(&self, k: &str) -> &str {
        self.fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("")
    }
}

/// 読めない理由（kind は LotScope と同じ言葉: disabled・unreachable・timeout・http・invalid・business・not_found・not_ready・mismatch・parse）
#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub kind: &'static str,
    pub msg: String,
}

fn fail<T>(kind: &'static str, msg: impl Into<String>) -> Result<T, ApiError> {
    Err(ApiError { kind, msg: msg.into() })
}

pub fn get_path<'a>(data: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').filter(|p| !p.is_empty()).try_fold(data, |cur, part| cur.get(part))
}

fn entries(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}

fn items(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

/// json.dumps(字)（ensure_ascii。LotScope と同じ問い合わせの本文にする）
fn json_ascii(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut b = [0u16; 2];
                c.encode_utf16(&mut b).iter().for_each(|u| out.push_str(&format!("\\u{u:04x}")));
            }
            c => out.push(c),
        }
    }
    out + "\""
}

/// searchAction を 1 回呼ぶ → 応答（Cookie・パスワードは送らない・プロキシを通さない）
pub fn call(lot_no: &str, cfg: &ApiCfg) -> Result<Value, ApiError> {
    if !cfg.enabled {
        return fail("disabled", "LotDsp の API を使わない設定です。");
    }
    let body = format!(
        "{{{}: {}, {}: \"\", {}: 0}}",
        json_ascii(cfg.field("lotNo")),
        json_ascii(lot_no),
        json_ascii(cfg.field("inspectionNo")),
        json_ascii(cfg.field("page"))
    );
    let unreachable = || format!("LotDsp の API（{}）に届きません（社外・VPN 未接続・サイトの停止）。", cfg.search_url);
    if !(cfg.timeout.is_finite() && cfg.timeout > 0.0) {
        return fail("unreachable", unreachable());
    }
    let headers = [("Accept", "application/json, text/plain, */*"), ("Content-Type", "application/json;charset=UTF-8")];
    let r =
        match http::request(&cfg.search_url, Some(body.as_bytes()), &headers, std::time::Duration::from_secs_f64(cfg.timeout.min(86400.0)))
        {
            Ok(r) => r,
            Err(http::Fail::Timeout) => return fail("timeout", format!("LotDsp の API から {} 秒たっても応答がありません。", cfg.timeout)),
            Err(_) if cfg.search_url.to_ascii_lowercase().starts_with("https:") => {
                return fail(
                    "unreachable",
                    format!(
                        "LotDsp の API（{}）に届きません（https の場所は読めません。参照先に http の URL を入れてください）。",
                        cfg.search_url
                    ),
                )
            }
            Err(_) => return fail("unreachable", unreachable()),
        };
    if !(200..300).contains(&r.status) {
        return fail("http", format!("LotDsp の API が HTTP {} を返しました。", r.status));
    }
    let raw = r.body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&r.body);
    let Ok(result) = serde_json::from_slice::<Value>(raw) else {
        return fail("invalid", "LotDsp の API の応答を JSON として読めませんでした（ログインの画面が返った可能性があります）。");
    };
    if !result.is_object() {
        return fail("invalid", "LotDsp の API の応答の形が想定と違います。");
    }
    if result.get("status") == Some(&json!("ERROR")) {
        let m = result.get("errorMessage").filter(|v| truthy(v)).map(py_str).unwrap_or_else(|| "（理由なし）".into());
        return fail("business", format!("LotDsp の API がエラーを返しました: {m}"));
    }
    Ok(result)
}

/// 応答 → 検索結果の本体（entity）。該当なしは not_found
pub fn entity_of<'a>(result: &'a Value, cfg: &ApiCfg, lot_no: &str) -> Result<&'a Value, ApiError> {
    let entity = get_path(result, &cfg.entity).unwrap_or(result);
    if !entity.is_object() {
        return fail("invalid", "LotDsp の API の応答に検索結果（entity）がありません。");
    }
    match get_path(entity, &cfg.candidates) {
        Some(Value::Array(a)) if !a.is_empty() => Ok(entity),
        _ => fail("not_found", format!("ロット問い合わせに {lot_no} が見つかりません（検索結果 0件）。")),
    }
}

// ------------------------------------------------------------------ 画面の字と API の値を比べる
fn digits_of(s: &str) -> String {
    s.chars().filter(|c| digit(*c).is_some()).collect()
}

/// ^[+-]?[\d,]*\.?\d+$
fn num_text(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    let body = c.strip_prefix(&['+']).or_else(|| c.strip_prefix(&['-'])).unwrap_or(&c);
    let is_d = |x: &char| digit(*x).is_some();
    if !body.last().is_some_and(is_d) {
        return false;
    }
    match body.iter().position(|x| *x == '.') {
        Some(p) => body[..p].iter().all(|x| is_d(x) || *x == ',') && body[p + 1..].iter().all(is_d) && p + 1 < body.len(),
        None => body.iter().all(|x| is_d(x) || *x == ','),
    }
}

/// 画面の値が、項目名を見分ける手がかりになるか（空・0 は手がかりにならない）
pub fn informative(display: &str) -> bool {
    let d = nfkc_strip(display);
    !d.is_empty() && !(num_text(&d) && py_float(&d.replace(',', "")) == Some(0.0))
}

type Moment = (i32, u32, u32, u32, u32, u32);

/// API の日時の値（エポック秒・ミリ秒・ISO の字）→ 日本時間の (年, 月, 日, 時, 分, 秒)
pub fn moment(raw: &Value) -> Option<Moment> {
    use chrono::{Datelike, Timelike};
    let pick = |n: chrono::NaiveDateTime| (n.year(), n.month(), n.day(), n.hour(), n.minute(), n.second());
    let from_secs = |t: f64| -> Option<Moment> {
        if !t.is_finite() {
            return None;
        }
        // datetime.fromtimestamp: マイクロ秒を偶数へ丸め、繰り上がれば秒に足す
        let (mut sec, frac) = (t.trunc(), t - t.trunc());
        let us = (frac * 1e6).round_ties_even();
        if us >= 1e6 {
            sec += 1.0;
        } else if us < 0.0 {
            sec -= 1.0;
        }
        if !(-62135596800.0..253402300800.0).contains(&sec) {
            return None;
        }
        let dt = chrono::DateTime::from_timestamp(sec as i64, 0)? + chrono::Duration::hours(TZ_HOURS);
        Some(pick(dt.naive_utc()))
    };
    match raw {
        Value::Bool(_) => return None,
        Value::Number(n) => {
            let f = n.as_f64()?;
            if f >= 1e11 {
                return from_secs(n.as_i64().map(|i| i as f64 / 1000.0).unwrap_or(f / 1000.0));
            }
            return if f >= 1e9 { from_secs(f) } else { None };
        }
        _ => {}
    }
    let t = if truthy(raw) { py_str(raw) } else { String::new() };
    let mut t = strip(&t).replace('Z', "+00:00").replace('/', "-");
    // ([+-]\d{2})(\d{2})$ → \1:\2
    let tc: Vec<char> = t.chars().collect();
    let n = tc.len();
    if n >= 5 && matches!(tc[n - 5], '+' | '-') && tc[n - 4..].iter().all(|c| digit(*c).is_some()) {
        t = format!("{}:{}", tc[..n - 2].iter().collect::<String>(), tc[n - 2..].iter().collect::<String>());
    }
    let tc: Vec<char> = t.chars().collect();
    let d = |r: std::ops::Range<usize>| tc[r].iter().all(|c| digit(*c).is_some());
    if tc.len() < 10 || !d(0..4) || tc[4] != '-' || !d(5..7) || tc[7] != '-' || !d(8..10) {
        return None;
    }
    let (naive, off) = fromisoformat(&t.replacen(' ', "T", 1))?;
    let naive = match off {
        None => naive,
        Some(o) => naive - chrono::Duration::microseconds(o) + chrono::Duration::hours(TZ_HOURS),
    };
    Some(pick(naive))
}

/// datetime.fromisoformat の写し（日付・区切りの 1 字・時刻〈時・分・秒は「:」つきか詰めた形・小数は 6 桁まで〉・
/// ずれ〈±HH[:MM[:SS[.f]]]〉）。読めなければ None。ずれはマイクロ秒
fn fromisoformat(t: &str) -> Option<(chrono::NaiveDateTime, Option<i64>)> {
    let c: Vec<char> = t.chars().collect();
    if !c.iter().all(char::is_ascii) {
        return None;
    }
    let num =
        |s: &[char]| -> Option<u32> { s.iter().all(char::is_ascii_digit).then(|| s.iter().collect::<String>().parse().ok()).flatten() };
    let date = chrono::NaiveDate::from_ymd_opt(num(&c[0..4])? as i32, num(&c[5..7])?, num(&c[8..10])?)?;
    if c.len() == 10 {
        return Some((date.and_hms_opt(0, 0, 0)?, None));
    }
    let rest = &c[11..]; // 区切りは 1 字（どの字でもよい）
    let (time, tz) = match rest.iter().position(|ch| *ch == '+' || *ch == '-') {
        Some(i) => (&rest[..i], Some(&rest[i..])),
        None => (rest, None),
    };
    // (時, 分, 秒, マイクロ秒)
    let parse_time = |s: &[char]| -> Option<(u32, u32, u32, u32)> {
        if s.is_empty() {
            return None;
        }
        let (main, frac) = match s.iter().position(|ch| *ch == '.' || *ch == ',') {
            Some(i) => (&s[..i], Some(&s[i + 1..])),
            None => (s, None),
        };
        let parts: Vec<&[char]> = if main.contains(&':') {
            main.split(|ch| *ch == ':').collect()
        } else if main.len() % 2 == 0 && main.len() <= 6 {
            main.chunks(2).collect()
        } else {
            return None;
        };
        if parts.is_empty() || parts.len() > 3 || parts.iter().any(|p| p.len() != 2) {
            return None;
        }
        let h = num(parts[0])?;
        let mi = if parts.len() > 1 { num(parts[1])? } else { 0 };
        let se = if parts.len() > 2 { num(parts[2])? } else { 0 };
        let us = match frac {
            None => 0,
            Some(f) => {
                if parts.len() != 3 || f.is_empty() || !f.iter().all(char::is_ascii_digit) {
                    return None;
                }
                format!("{:0<6}", f.iter().take(6).collect::<String>()).parse().ok()?
            }
        };
        (h < 24 && mi < 60 && se < 60).then_some((h, mi, se, us))
    };
    let (h, mi, se, us) = parse_time(time)?;
    let naive = date.and_hms_micro_opt(h, mi, se, us)?;
    let off = match tz {
        None => None,
        Some(z) => {
            let sign = if z[0] == '-' { -1 } else { 1 };
            let (oh, om, os, ous) = parse_time(&z[1..])?;
            let o = (oh as i64 * 3600 + om as i64 * 60 + os as i64) * 1_000_000 + ous as i64;
            if o >= 86_400_000_000 {
                return None;
            }
            Some(sign * o)
        }
    };
    Some((naive, off))
}

fn stamp_full(m: Moment) -> String {
    format!("{:04}{:02}{:02}{:02}{:02}{:02}", m.0, m.1, m.2, m.3, m.4, m.5)
}

/// 画面に出た字と API の値が同じ物か（画面が空なら None）
pub fn same(display: &str, raw: Option<&Value>) -> Option<bool> {
    let d = nfkc_strip(display);
    if d.is_empty() {
        return None;
    }
    let raw = match raw {
        None | Some(Value::Null) => return Some(false),
        Some(r) => r,
    };
    let r = nfkc_strip(&py_str(raw));
    if d == r || d.replace(' ', "") == r.replace(' ', "") {
        return Some(true);
    }
    if num_text(&d) {
        if raw.is_boolean() {
            return Some(false);
        }
        let Some(rv) = py_float(&py_str(raw).replace(',', "")) else { return Some(false) };
        let dv = py_float(&d.replace(',', ""))?;
        let dec = d.split_once('.').map(|(_, b)| b.chars().count()).unwrap_or(0);
        return Some(read::round_eq(dv, dec, rv));
    }
    let (dd, rd) = (digits_of(&d), digits_of(&r));
    if dd.chars().count() >= 6 && d.chars().any(|c| matches!(c, '/' | ':' | '-' | '年')) {
        return Some(rd.contains(&dd) || moment(raw).is_some_and(|m| stamp_full(m).contains(&dd)));
    }
    Some(false)
}

/// 日付・時刻を画面と同じ書き方（YY/MM/DD hh:mm:ss）に。読めない形はそのまま
pub fn date_text(raw: &Value) -> String {
    if let Some(m) = moment(raw) {
        return format!("{:02}/{:02}/{:02} {:02}:{:02}:{:02}", m.0.rem_euclid(100), m.1, m.2, m.3, m.4, m.5);
    }
    let s = if truthy(raw) { py_str(raw) } else { String::new() };
    let d: Vec<char> = s.chars().filter(|c| digit(*c).is_some()).collect();
    let g = |a: usize, b: usize| d[a..b].iter().collect::<String>();
    match d.len() {
        14 => format!("{}/{}/{} {}:{}:{}", g(2, 4), g(4, 6), g(6, 8), g(8, 10), g(10, 12), g(12, 14)),
        8 => format!("{}/{}/{}", g(2, 4), g(4, 6), g(6, 8)),
        _ => strip(&s).to_string(),
    }
}

// ------------------------------------------------------------------ 応答の中を歩く
fn put<T>(out: &mut Vec<(String, T)>, k: String, v: T) {
    match out.iter_mut().find(|(n, _)| *n == k) {
        Some(s) => s.1 = v,
        None => out.push((k, v)),
    }
}

/// entity の中の値（並びの中は見ない）→ [(道すじ, 値)]
fn leaves(entity: &Value, depth: i32, prefix: &str, out: &mut Vec<(String, Value)>) {
    if !entity.is_object() || depth < 0 {
        return;
    }
    for (k, v) in entries(entity) {
        let path = format!("{prefix}{k}");
        match v {
            Value::Object(_) => leaves(v, depth - 1, &format!("{path}."), out),
            Value::Array(_) => {}
            _ => put(out, path, v.clone()),
        }
    }
}

/// entity の中の「表の並び」→ [(場所, 並び)]（2 段まで）
fn lists_in<'a>(entity: &'a Value, depth: i32, prefix: &str, out: &mut Vec<(String, &'a [Value])>) {
    if !entity.is_object() || depth < 0 {
        return;
    }
    for (k, v) in entries(entity) {
        let path = format!("{prefix}{k}");
        match v {
            Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_object) => put(out, path, a.as_slice()),
            Value::Object(_) => lists_in(v, depth - 1, &format!("{path}."), out),
            _ => {}
        }
    }
}

/// int(float(str(v)))（読めなければ None。値は f64 の整数で持つ）
fn int_float_str(v: Option<&Value>) -> Option<f64> {
    let f = py_float(&v.map(py_str).unwrap_or_else(|| "None".into()))?;
    f.is_finite().then(|| f.trunc())
}

/// 並びの要素と画面の行（BOX の№）の対応 → ([(№, 要素の番号)], №の項目名)
fn align(items: &[Value], rows: &[Row]) -> (Vec<(f64, usize)>, Option<String>) {
    let nos: BTreeSet<i64> = rows.iter().map(|r| r.no).collect();
    let keys: BTreeSet<&String> = items.iter().flat_map(|x| entries(x).map(|(k, _)| k)).collect();
    for k in keys {
        let Some(ints) = items.iter().map(|x| int_float_str(Some(x.get(k).unwrap_or(&Value::Null)))).collect::<Option<Vec<f64>>>() else {
            continue;
        };
        let uniq: BTreeSet<u64> = ints.iter().map(|f| f.to_bits()).collect();
        let all_in = nos.iter().all(|n| ints.contains(&(*n as f64)));
        let sequential = ints.iter().enumerate().all(|(j, i)| *i == (j + 1) as f64);
        if uniq.len() == ints.len() && all_in && !sequential {
            return (ints.into_iter().enumerate().map(|(i, f)| (f, i)).collect(), Some(k.clone()));
        }
    }
    ((0..items.len()).map(|i| ((i + 1) as f64, i)).collect(), None)
}

fn by_no<'a>(map: &[(f64, usize)], items: &'a [Value], no: i64) -> Option<&'a Value> {
    map.iter().find(|(f, _)| *f == no as f64).map(|(_, i)| &items[*i])
}

// ------------------------------------------------------------------ 学びの覚え
/// ロットの欄の既知の項目名（初めから信じる）
const KNOWN_LOT_KEYS: [(&str, &str); 9] = [
    ("lot_no", "ltno"),
    ("casting_no", "cyno"),
    ("inspection_no", "knno"),
    ("order_no", "juno"),
    ("material", "lta"),
    ("temper", "ltb"),
    ("product_thickness", "ltx"),
    ("product_width", "lty"),
    ("product_length", "ltz"),
];

/// 候補が割れたときに選ぶ名前（要る項目には使わない）
fn hint(name: &str, col: &str) -> Option<&'static str> {
    let t: &[(&str, &str)] = match name {
        "actual" => &[
            ("list", "staffProgressJBoxInfos"),
            ("equipment", "jbsm"),
            ("work_date", "jbedate"),
            ("thickness", "jbx"),
            ("width", "jby"),
            ("weight", "jbrw"),
            ("pieces", "jbrmh"),
        ],
        "design" => &[
            ("list", "staffProgressBoxInfos"),
            ("equipment", "sbsm"),
            ("horizontal_split", "sbyky"),
            ("vertical_split", "sbtty"),
            ("pieces", "sbmh"),
        ],
        _ => &[],
    };
    t.iter().find(|(k, _)| *k == col).map(|(_, v)| *v)
}

/// 学び終えるのに要る項目
const REQUIRED: [(&str, &[&str]); 3] = [
    ("actual", &["equipment", "work_date", "thickness", "width", "weight", "off_front_m", "off_back_m"]),
    ("design", &["equipment", "horizontal_split", "vertical_split"]),
    ("lot", &["lot_no"]),
];

fn required(name: &str) -> &'static [&'static str] {
    REQUIRED.iter().find(|(n, _)| *n == name).map(|(_, c)| *c).unwrap_or(&[])
}

const LOT_COLUMNS: [&str; 12] = [
    "lot_no",
    "casting_no",
    "inspection_no",
    "order_no",
    "use_code",
    "use_name",
    "density",
    "material",
    "temper",
    "product_thickness",
    "product_width",
    "product_length",
];
/// 候補が 1 つになってから、何回同じ答えになったら信じるか
const MIN_SEEN: i64 = 2;
/// ロットの欄で候補が割れたままでも、この回数なら最初の候補を使う
const TIE_SEEN: i64 = 3;

pub const MAP_FILE: &str = "lotdsp_api_map.json";

/// 記録の時刻（この PC の時刻）
pub fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn seen_of(c: &Value) -> i64 {
    match c.get("seen") {
        Some(Value::Number(n)) => n.as_i64().unwrap_or_else(|| n.as_f64().map(|f| f as i64).unwrap_or(0)),
        Some(Value::Bool(b)) => *b as i64,
        _ => 0,
    }
}

fn file_sig(p: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn read_map(p: &Path) -> Option<Value> {
    let b = std::fs::read(p).ok()?;
    serde_json::from_slice::<Value>(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok().filter(Value::is_object)
}

/// 学んだ対応（作業場所の lotdsp_api_map.json）
#[derive(Clone)]
pub struct KeyMap {
    pub path: PathBuf,
    pub data: Value,
    /// 最初の覚えを LotScope の作業場所から読んだときの、その場所（まだ自分のファイルが無い間だけ）
    pub seeded_from: Option<PathBuf>,
    sig: Option<(u64, std::time::SystemTime)>,
}

impl KeyMap {
    /// 読む（自分のファイルが無ければ、LotScope の作業場所の同じファイルを最初の覚えにする）
    pub fn load(path: &Path, seeds: &[PathBuf]) -> KeyMap {
        if let Some(data) = read_map(path) {
            return KeyMap { path: path.to_path_buf(), data, seeded_from: None, sig: file_sig(path) };
        }
        let seed = seeds.iter().map(|h| h.join(MAP_FILE)).find_map(|p| read_map(&p).map(|d| (p, d)));
        let (seeded_from, data) = match seed {
            Some((p, d)) => (Some(p), d),
            None => (None, json!({})),
        };
        KeyMap { path: path.to_path_buf(), data, seeded_from, sig: None }
    }

    /// ほかの書き手（同じ作業場所の別の窓）がファイルを替えていたら読み直す
    pub fn refresh(&mut self, seeds: &[PathBuf]) {
        if file_sig(&self.path) != self.sig {
            *self = KeyMap::load(&self.path, seeds);
        }
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self.path.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.data).unwrap_or_default())?;
        let r = std::fs::rename(&tmp, &self.path);
        if r.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        r?;
        self.sig = file_sig(&self.path);
        self.seeded_from = None;
        Ok(())
    }

    fn col(&self, name: &str, col: &str) -> Option<&Value> {
        self.data.get(name).filter(|s| s.is_object())?.get("cols").filter(|c| c.is_object())?.get(col).filter(|c| c.is_object())
    }

    /// 学んだ項目名（まだ決まらなければ None）
    pub fn key(&self, name: &str, col: &str) -> Option<String> {
        let c = self.col(name, col)?;
        let cands = items(c.get("cands"));
        let first = cands.first()?.as_str()?.to_string();
        if cands.len() > 1 {
            return (name == "lot" && seen_of(c) >= TIE_SEEN).then_some(first);
        }
        (c.get("trusted").is_some_and(truthy) || seen_of(c) >= MIN_SEEN).then_some(first)
    }

    /// まだ学んでいない項目（"actual.（並び）" の形の字）
    pub fn missing(&self) -> Vec<String> {
        let mut out = vec![];
        for (name, cols) in REQUIRED {
            if name != "lot" && !self.data.get(name).and_then(|s| s.get("list")).is_some_and(truthy) {
                out.push(format!("{name}.（並び）"));
                continue;
            }
            out.extend(cols.iter().filter(|c| self.key(name, c).is_none()).map(|c| format!("{name}.{c}")));
        }
        if self.col("lot", "density").is_some_and(|d| d.get("seen").is_some_and(truthy)) && self.key("lot", "density").is_none() {
            out.push("lot.density".into());
        }
        out
    }

    pub fn ready(&self) -> bool {
        self.data.as_object().is_some_and(|o| !o.is_empty()) && self.missing().is_empty()
    }

    /// 学んだ項目の数
    pub fn learned(&self) -> usize {
        ["actual", "design", "lot"]
            .iter()
            .map(|s| {
                self.data
                    .get(s)
                    .and_then(|x| x.get("cols"))
                    .map(|c| entries(c).filter(|(c, _)| self.key(s, c).is_some()).count())
                    .unwrap_or(0)
            })
            .sum()
    }

    fn section(&mut self, name: &str) -> &mut Map<String, Value> {
        if !self.data.is_object() {
            self.data = json!({});
        }
        let o = self.data.as_object_mut().unwrap();
        if !o.get(name).is_some_and(Value::is_object) {
            o.insert(name.into(), json!({"list": null, "box": null, "cols": {}}));
        }
        let s = o.get_mut(name).and_then(Value::as_object_mut).unwrap();
        if !s.get("cols").is_some_and(Value::is_object) {
            s.insert("cols".into(), json!({}));
        }
        s
    }
}

fn cols_of(sec: &mut Map<String, Value>) -> &mut Map<String, Value> {
    sec.get_mut("cols").and_then(Value::as_object_mut).unwrap()
}

/// 候補を絞る（前の候補と、今回の値に合う項目名の共通。空になったら食い違いを記録して数え直す）
fn narrow(st: &mut Value, consistent: &BTreeSet<String>, seen: i64, now: &str) {
    if seen == 0 {
        return;
    }
    let prev: Option<BTreeSet<String>> = match st.get("cands") {
        None | Some(Value::Null) => None,
        Some(x) => Some(items(Some(x)).iter().map(py_str).collect()),
    };
    let now_c: Vec<String> = match &prev {
        None => consistent.iter().cloned().collect(),
        Some(p) => p.intersection(consistent).cloned().collect(),
    };
    let base = if prev.is_some() { seen_of(st) } else { 0 };
    st["seen"] = json!(if now_c.is_empty() { 0 } else { base + seen });
    st["cands"] = if now_c.is_empty() { Value::Null } else { json!(now_c) };
    if now_c.is_empty() {
        st["conflict"] = json!(now);
    }
}

fn learn_rows(km: &mut KeyMap, name: &str, entity: &Value, rows: &[Row], cols: &[&str], now: &str) {
    if rows.is_empty() {
        return;
    }
    type PerCol = Vec<(String, (BTreeSet<String>, i64))>;
    /// いちばん当たった並び: (点, 並びの道, BOX の鍵, 列ごとの候補)
    type Best = ((i64, i64), String, Option<String>, PerCol);
    let mut best: Option<Best> = None;
    let mut lists = vec![];
    lists_in(entity, 2, "", &mut lists);
    for (path, items) in &lists {
        let (map, boxk) = align(items, rows);
        let keys: BTreeSet<String> = items.iter().flat_map(|x| entries(x).map(|(k, _)| k.clone())).collect();
        let (mut score, mut per_col): (i64, PerCol) = (0, vec![]);
        for col in cols {
            let (mut ok, mut seen) = (keys.clone(), 0i64);
            for r in rows.iter().filter(|r| informative(r.get(col))) {
                let Some(item) = by_no(&map, items, r.no) else {
                    ok.clear();
                    break;
                };
                seen += 1;
                ok.retain(|k| same(r.get(col), item.get(k)) == Some(true));
            }
            score += i64::from(seen > 0 && !ok.is_empty());
            per_col.push((col.to_string(), (ok, seen)));
        }
        let h = i64::from(path.rsplit('.').next() == hint(name, "list"));
        let eq_ok = per_col.iter().find(|(c, _)| c == "equipment").is_some_and(|(_, (s, _))| !s.is_empty());
        if eq_ok && best.as_ref().is_none_or(|b| (score, h) > b.0) {
            best = Some(((score, h), path.clone(), boxk, per_col));
        }
    }
    let Some((_, path, boxk, per_col)) = best else { return };
    let req = required(name);
    let sec = km.section(name);
    if sec.get("list") != Some(&json!(path)) {
        sec.insert("list".into(), json!(path));
        sec.insert("cols".into(), json!({}));
    }
    sec.insert("box".into(), json!(boxk));
    for (col, (ok, seen)) in per_col {
        let st = cols_of(sec).entry(col.clone()).or_insert_with(|| json!({"cands": null, "seen": 0}));
        narrow(st, &ok, seen, now);
        if let Some(hn) = hint(name, &col) {
            let cands: Vec<String> = items(st.get("cands")).iter().map(py_str).collect();
            if cands.len() > 1 && cands.iter().any(|c| c == hn) && !req.contains(&col.as_str()) {
                st["cands"] = json!([hn]);
                st["seen"] = json!(seen_of(st).max(MIN_SEEN));
            }
        }
    }
}

fn lot_path(cfg: &ApiCfg, key: &str) -> String {
    if key.contains('.') {
        key.to_string()
    } else {
        format!("{}.{key}", cfg.detail)
    }
}

fn learn_lot(km: &mut KeyMap, entity: &Value, cfg: &ApiCfg, fields: &Map<String, Value>, now: &str) {
    let mut found = vec![];
    leaves(entity, 3, "", &mut found);
    let sec = km.section("lot");
    sec.insert("list".into(), json!("entity"));
    for col in LOT_COLUMNS {
        let init = match KNOWN_LOT_KEYS.iter().find(|(k, _)| *k == col) {
            Some((_, key)) => json!({"cands": [lot_path(cfg, key)], "seen": 0, "trusted": true}),
            None => json!({"cands": null, "seen": 0}),
        };
        let st = cols_of(sec).entry(col).or_insert(init);
        if st.get("cands").is_some_and(truthy) {
            st["cands"] = json!(items(st.get("cands")).iter().map(|x| lot_path(cfg, &py_str(x))).collect::<Vec<_>>());
        }
        let v = fields.get(col).map(py_str).unwrap_or_default();
        if !informative(&v) {
            continue;
        }
        let consistent: BTreeSet<String> = found.iter().filter(|(_, x)| same(&v, Some(x)) == Some(true)).map(|(k, _)| k.clone()).collect();
        narrow(st, &consistent, 1, now);
    }
}

/// 画面で読めたロット（read::progress_tables の答え: 表・実績・設計）と、同じロットの API の応答を照らし合わせて、対応を学ぶ
pub fn learn(km: &mut KeyMap, entity: &Value, cfg: &ApiCfg, screen: &(Tables, Vec<Row>, Vec<Row>), lot_no: &str, now: &str) {
    let (tables, actual, design) = screen;
    learn_rows(km, "actual", entity, actual, &read::actual_cols(), now);
    learn_rows(km, "design", entity, design, &read::design_cols(), now);
    learn_lot(km, entity, cfg, &read::lot_fields(tables, &Value::Null), now);
    let entry = json!({"at": now, "lot": lot_no, "ready": km.ready(), "missing": km.missing()});
    let o = km.data.as_object_mut().unwrap();
    let log = o.entry("log").or_insert_with(|| json!([]));
    if !log.is_array() {
        *log = json!([]);
    }
    let log = log.as_array_mut().unwrap();
    log.push(entry);
    let n = log.len();
    if n > 20 {
        log.drain(..n - 20);
    }
    o.insert("login_free".into(), json!({"at": now, "lot": lot_no}));
}

// ------------------------------------------------------------------ 学んだ項目名で読む
fn api_rows(km: &KeyMap, name: &str, entity: &Value, cols: &[&str]) -> Vec<Row> {
    let sec = km.data.get(name);
    let list = sec.and_then(|s| s.get("list")).filter(|l| truthy(l)).map(py_str);
    let Some(Value::Array(items)) = list.and_then(|l| get_path(entity, &l)) else { return vec![] };
    let boxk = sec.and_then(|s| s.get("box")).filter(|b| truthy(b)).map(py_str);
    let mut out = vec![];
    for (i, x) in items.iter().enumerate().filter(|(_, x)| x.is_object()) {
        let no = match &boxk {
            Some(k) => match int_float_str(Some(x.get(k).unwrap_or(&Value::Null))).and_then(read::box_of) {
                Some(n) => n,
                None => continue,
            },
            None => i as i64 + 1,
        };
        let mut row = Row { no, cells: vec![] };
        for col in cols {
            let Some(k) = km.key(name, col) else { continue };
            let v = match x.get(&k) {
                None | Some(Value::Null) => String::new(),
                Some(v) if *col == "work_date" => date_text(v),
                Some(v) => strip(&py_str(v)).to_string(),
            };
            row.set(col, v);
        }
        let eq = row.get("equipment").to_string();
        row.set("equipment", eq);
        if !row.blank() {
            out.push(row);
        }
    }
    out
}

/// API でロットを読む → (計算の入力の形のロット, 知らせ)
pub fn read_lot(
    km: &KeyMap,
    cfg: &ApiCfg,
    lot_no: &str,
    master: &[crate::masters::Row],
    read_cfg: &Value,
) -> Result<(Value, Value), ApiError> {
    if !km.ready() {
        let miss: Vec<String> = km.missing().into_iter().take(6).collect();
        return fail("not_ready", format!("LotDsp の API の項目名をまだ学び終えていません（{}）。", miss.join("、")));
    }
    let result = call(lot_no, cfg)?;
    let entity = entity_of(&result, cfg, lot_no)?;
    let actual = api_rows(km, "actual", entity, &read::actual_cols());
    let design = api_rows(km, "design", entity, &read::design_cols());
    if actual.is_empty() {
        return fail("invalid", "LotDsp の API の応答に、学んだ場所の実績の並びがありません（応答の形が変わった可能性）。");
    }
    let mut fields = Map::new();
    for col in LOT_COLUMNS {
        let Some(k) = km.key("lot", col) else { continue };
        if let Some(v) = get_path(entity, &lot_path(cfg, &k)).filter(|v| !v.is_null()) {
            fields.insert(col.into(), json!(strip(&py_str(v))));
        }
    }
    let lot = read::check_lot(fields, lot_no).map_err(|m| ApiError { kind: "mismatch", msg: m })?;
    let (data, report) = read::build_lot(lot, &actual, &design, master, read_cfg, "LotDsp API（ログインなし）")
        .map_err(|m| ApiError { kind: "parse", msg: m })?;
    Ok((read::to_models(&data, lot_no), report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_values() {
        assert_eq!(date_text(&json!(1758097000000i64)), "25/09/17 17:16:40");
        assert_eq!(date_text(&json!("2025-09-17T08:16:40Z")), "25/09/17 17:16:40");
        assert_eq!(date_text(&json!("2025-09-17T17:16:40")), "25/09/17 17:16:40");
        assert_eq!(same("7", Some(&json!(7.4))), Some(false));
        assert_eq!(same("7.000", Some(&json!(7.0004))), Some(true));
        assert_eq!(same("25/09/17 17:16", Some(&json!("2025-09-17T17:16:31"))), Some(true));
        assert!(num_text("1,200.00") && num_text(".5") && !num_text("1.") && !num_text("a1"));
        assert!(!informative("0.00") && informative("HOT"));
        assert_eq!(json_ascii("ａ\"x"), "\"\\uff41\\\"x\"");
    }
}
