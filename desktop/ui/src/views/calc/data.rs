//! 転写・ピッチ計算の画面の決まり（窓に依らない所。試験はここに書く）: 列の定義（LotScope の app.js の COLS・VIEWS）・
//! 工程の行の読み書き・計算に渡す工程・数の書式・判定の言葉・CSV・ロット番号の取り出し。

use serde_json::{json, Map, Value};

/// 工程の 1 行（取り込んだ値と手で直した値。空欄は null）。
pub type Row = Map<String, Value>;

/// 2 つの見方（タブ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CalcMode {
    /// 入力＋転写計算
    Transfer,
    /// 入力＋ピッチ計算
    Pitch,
}

impl CalcMode {
    pub const ALL: [CalcMode; 2] = [CalcMode::Transfer, CalcMode::Pitch];
    pub fn label(self) -> &'static str {
        match self {
            CalcMode::Transfer => "入力＋転写計算",
            CalcMode::Pitch => "入力＋ピッチ計算",
        }
    }
    /// 覚える名前・CSV の名前（LotScope の state.view）
    pub fn key(self) -> &'static str {
        match self {
            CalcMode::Transfer => "transfer",
            CalcMode::Pitch => "pitch",
        }
    }
    pub fn from_key(k: &str) -> CalcMode {
        if k == "pitch" {
            CalcMode::Pitch
        } else {
            CalcMode::Transfer
        }
    }
}

/// 見出しの色の組（LotScope の hc）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hc {
    Input,
    Xfer,
    Pitch,
    Meta,
}

/// 列の種類（LotScope の kind）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 行の番号
    No,
    /// 字を直せる（設備名）
    Text,
    /// 選ぶ（選べる値・空欄の名前）
    Select(&'static [&'static str], &'static str),
    /// 取り込んだ値（直さない）
    ReadOnly,
    /// 数を直せる
    Num,
    /// 計算の答え（小数の桁。None は字のまま）
    Calc(Option<u8>),
    /// 頭尾
    HeadTail,
    /// 判定
    Match,
    /// 候補ロール
    Cands,
}

impl Kind {
    /// 利用者が直せる列か
    pub fn editable(self) -> bool {
        matches!(self, Kind::Text | Kind::Select(..) | Kind::Num)
    }
    /// 計算の答えの列か（自動計算の面）
    pub fn computed(self) -> bool {
        matches!(self, Kind::Calc(_) | Kind::HeadTail | Kind::Match | Kind::Cands)
    }
}

/// 列 1 つ。
#[derive(Clone, Copy, Debug)]
pub struct Col {
    pub key: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    pub hc: Hc,
    pub kind: Kind,
    /// 最小の幅（論理 px）
    pub w: f32,
}

const fn c(key: &'static str, name: &'static str, unit: &'static str, hc: Hc, kind: Kind, w: f32) -> Col {
    Col { key, name, unit, hc, kind, w }
}

/// 列の定義（LotScope の COLS と同じ並び・名前・単位）。
pub const COLS: &[Col] = &[
    c("no", "No.", "", Hc::Meta, Kind::No, 40.),
    c("equipment", "設備", "名称", Hc::Meta, Kind::Text, 78.),
    c("unwind", "巻出", "方向", Hc::Meta, Kind::Select(&["", "上", "下"], "―"), 56.),
    c("rewind_master", "巻取", "方向", Hc::Input, Kind::Select(&["", "上", "下", "-"], "自動"), 68.),
    c("line_direction", "ライン", "方向", Hc::Meta, Kind::Calc(None), 50.),
    c("face_state", "面", "", Hc::Meta, Kind::Calc(None), 40.),
    c("side_state", "側", "", Hc::Meta, Kind::Calc(None), 40.),
    c("thickness", "板厚", "mm", Hc::Input, Kind::Num, 70.),
    c("width", "板幅", "mm", Hc::Input, Kind::Num, 72.),
    c("weight", "作業後重量", "kg", Hc::Input, Kind::Num, 82.),
    c("work_date", "作業日", "", Hc::Meta, Kind::ReadOnly, 136.),
    c("design_split", "分割数", "設計", Hc::Input, Kind::Num, 54.),
    c("horizontal_split", "横割", "数", Hc::Input, Kind::Num, 48.),
    c("vertical_split", "縦割", "数", Hc::Input, Kind::Num, 48.),
    c("off_front_m", "総オフ前", "m", Hc::Input, Kind::Num, 66.),
    c("off_back_m", "総オフ後", "m", Hc::Input, Kind::Num, 66.),
    c("after_length_m", "作業後全長", "m", Hc::Xfer, Kind::Calc(Some(0)), 82.),
    c("inner_diameter_mm", "内径", "mm", Hc::Input, Kind::Num, 64.),
    c("inner_length_m", "内巻長さ", "m", Hc::Xfer, Kind::Calc(Some(1)), 72.),
    c("inner_thickness_mm", "内巻肉厚", "mm", Hc::Xfer, Kind::Calc(Some(1)), 72.),
    c("width_loss_kg", "幅落ち", "kg", Hc::Xfer, Kind::Calc(Some(0)), 62.),
    c("length_loss_kg", "丈落ち", "kg", Hc::Xfer, Kind::Calc(Some(0)), 62.),
    c("length_loss_m", "丈落ち", "m", Hc::Xfer, Kind::Calc(Some(0)), 62.),
    c("position_from_a_m", "汚れ位置A", "m", Hc::Xfer, Kind::Calc(Some(1)), 78.),
    c("transfer_distance_m", "転写距離", "計算 m", Hc::Xfer, Kind::Calc(Some(3)), 80.),
    c("agreement_percent", "一致率", "%", Hc::Xfer, Kind::Calc(Some(2)), 62.),
    c("head_tail", "頭尾", "", Hc::Xfer, Kind::HeadTail, 46.),
    c("transfer_match", "判定", "", Hc::Xfer, Kind::Match, 66.),
    c("pitch_in_mm", "入側ピッチ", "mm", Hc::Pitch, Kind::Calc(Some(0)), 80.),
    c("diameter_in_mm", "入側径", "mm", Hc::Pitch, Kind::Calc(Some(0)), 70.),
    c("pitch_out_mm", "出側ピッチ", "mm", Hc::Pitch, Kind::Calc(Some(0)), 80.),
    c("diameter_out_mm", "出側径", "mm", Hc::Pitch, Kind::Calc(Some(0)), 70.),
    c("roll_candidates", "候補ロール", "マスタ検索", Hc::Pitch, Kind::Cands, 260.),
];

pub fn col(key: &str) -> Option<&'static Col> {
    COLS.iter().find(|c| c.key == key)
}

/// 左に固定する列（並べ替え・隠すことはしない）。
pub const FIXED: [&str; 2] = ["no", "equipment"];

const BASE: &[&str] = &["no", "equipment"];
const INPUT_COLS: &[&str] = &[
    "unwind",
    "thickness",
    "width",
    "weight",
    "work_date",
    "design_split",
    "horizontal_split",
    "vertical_split",
    "off_front_m",
    "off_back_m",
];
const XFER_INPUT: &[&str] = &["inner_diameter_mm"];
const XFER_META: &[&str] = &["rewind_master", "line_direction", "face_state", "side_state"];
const XFER_CALC: &[&str] = &[
    "after_length_m",
    "inner_length_m",
    "inner_thickness_mm",
    "width_loss_kg",
    "length_loss_kg",
    "length_loss_m",
    "position_from_a_m",
    "transfer_distance_m",
    "agreement_percent",
    "head_tail",
    "transfer_match",
];
const PITCH_CALC: &[&str] = &["pitch_in_mm", "diameter_in_mm", "pitch_out_mm", "diameter_out_mm", "roll_candidates"];

/// 列のまとまり（名前と列）。
pub struct Group {
    pub label: &'static str,
    pub keys: Vec<&'static str>,
}

/// 見方ごとの列のまとまり（LotScope の VIEWS の groups）。
pub fn groups(m: CalcMode) -> Vec<Group> {
    let g = |label, parts: &[&[&'static str]]| Group { label, keys: parts.iter().flat_map(|p| p.iter().copied()).collect() };
    match m {
        CalcMode::Transfer => vec![
            g("基礎情報", &[BASE]),
            g("作業実績入力", &[INPUT_COLS, XFER_INPUT]),
            g("巻方向・面/側", &[XFER_META]),
            g("転写計算結果", &[XFER_CALC]),
        ],
        CalcMode::Pitch => vec![g("基礎情報", &[BASE]), g("作業実績入力", &[INPUT_COLS]), g("ピッチ計算結果", &[PITCH_CALC])],
    }
}

/// 既定で隠す列（参考の値。列表示から出せる）。
pub fn default_hidden(m: CalcMode) -> &'static [&'static str] {
    match m {
        CalcMode::Transfer => {
            &["line_direction", "face_state", "side_state", "width_loss_kg", "length_loss_kg", "length_loss_m", "position_from_a_m"]
        }
        CalcMode::Pitch => &[],
    }
}

/// 右に止める列（答え。横に送っても見えたままにする）。
pub fn pinned_right(m: CalcMode) -> &'static [&'static str] {
    match m {
        CalcMode::Transfer => &["transfer_distance_m", "agreement_percent", "transfer_match"],
        CalcMode::Pitch => &["roll_candidates"],
    }
}

/// 列を見せるか（利用者の切り替え〈key → 見せる〉が先、無ければ既定）。
pub fn visible(m: CalcMode, key: &str, overrides: &Map<String, Value>) -> bool {
    if FIXED.contains(&key) {
        return true;
    }
    match overrides.get(key).and_then(Value::as_bool) {
        Some(b) => b,
        None => !default_hidden(m).contains(&key),
    }
}

/// 見せる列（まとまりの順）。
pub fn visible_cols(m: CalcMode, overrides: &Map<String, Value>) -> Vec<&'static Col> {
    groups(m).iter().flat_map(|g| g.keys.clone()).filter(|k| visible(m, k, overrides)).filter_map(col).collect()
}

/// 列 key のまとまりの番号（境の線を引くため）。
pub fn group_of(m: CalcMode, key: &str) -> usize {
    groups(m).iter().position(|g| g.keys.contains(&key)).unwrap_or(0)
}

/// 空欄なら計算の自動値を出す列（LotScope の AUTO_COLS）: (列, 出どころの鍵, 自動値の鍵, 桁〈None は字〉, 単位, 説明)。
pub struct AutoCol {
    pub key: &'static str,
    pub source: &'static str,
    pub auto: &'static str,
    pub digits: Option<u8>,
    pub unit: &'static str,
    pub why: &'static str,
}

pub const AUTO_COLS: &[AutoCol] = &[
    AutoCol {
        key: "off_back_m",
        source: "off_back_source",
        auto: "auto_off_back_m",
        digits: Some(1),
        unit: "m",
        why: "エンドバック（自動）: 前工程との重量差から",
    },
    AutoCol {
        key: "inner_diameter_mm",
        source: "inner_diameter_source",
        auto: "auto_inner_diameter_mm",
        digits: Some(0),
        unit: "mm",
        why: "内径（自動）: 設備ごとの既定",
    },
    AutoCol {
        key: "rewind_master",
        source: "rewind_source",
        auto: "auto_rewind_master",
        digits: None,
        unit: "",
        why: "巻取方向（自動）: 設備マスタの値",
    },
];

pub fn auto_col(key: &str) -> Option<&'static AutoCol> {
    AUTO_COLS.iter().find(|a| a.key == key)
}

/// 空欄か（null・空の字）。
pub fn blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        _ => false,
    }
}

/// 数として読む（数・数の字）。読めなければ None。
pub fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// 字として読む（null は空）。
pub fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.as_f64().map(num_text).unwrap_or_else(|| n.to_string()),
        Some(Value::Bool(b)) => b.to_string(),
        Some(x) => x.to_string(),
    }
}

/// 数を字に（整数は小数点なし。JavaScript の String(数) と同じ）。
pub fn num_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 数の書式（LotScope の fmt: 3 桁ごとの「,」・小数は d 桁まで、末尾の 0 は書かない）。値が無ければ空。
pub fn fmt_num(v: Option<f64>, d: u8) -> String {
    let Some(v) = v.filter(|v| v.is_finite()) else { return String::new() };
    let s = format!("{:.*}", d as usize, v);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, s),
    };
    let (ip, fp) = s.split_once('.').map(|(a, b)| (a.to_string(), Some(b.to_string()))).unwrap_or((s.clone(), None));
    let mut g = String::new();
    for (i, ch) in ip.chars().enumerate() {
        if i > 0 && (ip.len() - i) % 3 == 0 {
            g.push(',');
        }
        g.push(ch);
    }
    let neg = neg && (g.chars().any(|c| c != '0' && c != ',') || fp.is_some());
    format!("{}{g}{}", if neg { "-" } else { "" }, fp.map(|f| format!(".{f}")).unwrap_or_default())
}

/// 入力欄の字を読む（数の列: 空は null・全角の数字と「，」「．」も読む。字の列: そのまま）。読めなければ Err。
pub fn parse_input(kind: Kind, s: &str) -> Result<Value, String> {
    let t: String = s
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '．' => '.',
            '－' | '−' => '-',
            '，' | ',' => '\u{0}',
            c => c,
        })
        .filter(|c| *c != '\u{0}')
        .collect();
    match kind {
        Kind::Num => {
            if t.is_empty() {
                return Ok(Value::Null);
            }
            match t.parse::<f64>() {
                Ok(v) if v.is_finite() => Ok(json!(v)),
                _ => Err(format!("「{}」を数として読めません", s.trim())),
            }
        }
        _ => Ok(if t.is_empty() { Value::Null } else { Value::String(s.trim().to_string()) }),
    }
}

/// 空の行（LotScope の emptyRow）。
pub fn empty_row(no: usize) -> Row {
    let v = json!({"no": no, "equipment": "", "unwind": "", "thickness": null, "width": null, "weight": null, "off_front_m": null,
        "off_back_m": null, "off_front_thickness_mm": 0, "off_back_thickness_mm": 0, "work_date": "", "design_split": 1,
        "horizontal_split": 1, "vertical_split": 1, "inner_diameter_mm": null, "rewind_master": ""});
    v.as_object().cloned().unwrap_or_default()
}

/// 取り込んだ工程 → 表の行（LotScope の applyLot と同じ: 取込の「後ｵﾌ」0 は空欄〈自動〉・実績の無い工程は設備名のほか空欄）。
pub fn rows_of(processes: &[Value]) -> Vec<Row> {
    processes
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut row = empty_row(i + 1);
            let keys: Vec<String> = row.keys().cloned().collect();
            for k in keys {
                if let Some(v) = p.get(&k).filter(|v| !blank(Some(v))) {
                    row.insert(k, v.clone());
                }
            }
            if num(row.get("off_back_m")).unwrap_or(0.0) == 0.0 {
                row.insert("off_back_m".into(), Value::Null);
            }
            if !blank(p.get("equipment")) && p.get("thickness").is_none_or(Value::is_null) {
                for k in ["unwind", "design_split", "horizontal_split", "vertical_split", "off_front_m", "off_back_m"] {
                    row.insert(k.into(), Value::Null);
                }
            }
            row.insert("no".into(), json!(i + 1));
            row
        })
        .collect()
}

/// 実績のある工程か（設備名と板厚がある。設備名だけの行は表に出すだけで計算しない）。
pub fn has_result(r: &Row) -> bool {
    !text(r.get("equipment")).trim().is_empty() && num(r.get("thickness")).is_some_and(|t| t > 0.0)
}

/// 計算に渡す工程（LotScope の activeProcesses）。
pub fn active_processes(rows: &[Row]) -> Vec<Value> {
    let n = |r: &Row, k: &str| num(r.get(k)).unwrap_or(0.0);
    let n1 = |r: &Row, k: &str| num(r.get(k)).filter(|v| *v != 0.0).unwrap_or(1.0);
    let opt = |r: &Row, k: &str| num(r.get(k)).map(|v| json!(v)).unwrap_or(Value::Null);
    rows.iter()
        .filter(|r| has_result(r))
        .map(|r| {
            json!({"no": r.get("no").cloned().unwrap_or(Value::Null), "equipment": text(r.get("equipment")), "unwind": text(r.get("unwind")),
                "thickness": n(r, "thickness"), "width": n(r, "width"), "weight": n(r, "weight"),
                "off_front_m": n(r, "off_front_m"), "off_back_m": opt(r, "off_back_m"),
                "inner_diameter_mm": opt(r, "inner_diameter_mm"), "rewind_master": text(r.get("rewind_master")),
                "off_front_thickness_mm": n(r, "off_front_thickness_mm"), "off_back_thickness_mm": n(r, "off_back_thickness_mm"),
                "work_date": text(r.get("work_date")), "design_split": n1(r, "design_split"),
                "horizontal_split": n1(r, "horizontal_split"), "vertical_split": n1(r, "vertical_split")})
        })
        .collect()
}

/// 発見設備の値（"9:LS4"）。
pub fn found_value(r: &Row) -> String {
    format!("{}:{}", text(r.get("no")), text(r.get("equipment")).trim())
}

/// 発見設備の値の行の番号（"9:LS4" → 9）。
pub fn found_no(v: &str) -> Option<i64> {
    v.split(':').next()?.trim().parse().ok()
}

/// 設備名を比べる形（全角半角・大小・空白を区別しない。中身の masters::norm の写し）。
pub fn norm(s: &str) -> String {
    dt_core::masters::norm(s)
}

/// 判定の言葉と種類（LotScope の matchOf: 発見・AN・一致・対象外）。
pub fn match_of(p: &Value) -> Option<(&'static str, MatchTone)> {
    match p.get("equipment_flag").and_then(Value::as_i64) {
        Some(2) => return Some(("発見", MatchTone::Found)),
        Some(1) => return Some(("AN", MatchTone::Na)),
        _ => {}
    }
    match p.get("transfer_match") {
        Some(Value::Bool(true)) => Some(("一致", MatchTone::Ok)),
        Some(Value::Bool(false)) => Some(("対象外", MatchTone::No)),
        _ => None,
    }
}

/// 判定の札の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchTone {
    Ok,
    No,
    Na,
    Found,
}

/// 頭尾（1 頭・0 尾）。
pub fn head_tail(v: Option<&Value>) -> &'static str {
    match v.and_then(Value::as_i64) {
        Some(1) => "頭",
        Some(0) => "尾",
        _ => "",
    }
}

/// 候補ロール（名前（場所））。
pub fn cand_texts(p: &Value) -> Vec<String> {
    p.get("roll_candidates")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|x| format!("{}（{}）", text(x.get("name")), text(x.get("location")))).collect())
        .unwrap_or_default()
}

/// 計算の答えの欄の字（表に出す形）。
pub fn calc_text(c: &Col, p: &Value) -> String {
    match c.kind {
        Kind::Calc(Some(d)) => fmt_num(num(p.get(c.key)), d),
        Kind::Calc(None) => text(p.get(c.key)),
        Kind::HeadTail => head_tail(p.get(c.key)).into(),
        Kind::Match => match_of(p).map(|m| m.0.to_string()).unwrap_or_default(),
        Kind::Cands => cand_texts(p).join(" "),
        _ => text(p.get(c.key)),
    }
}

/// 自動の列が、いま自動の値を使っているか（空欄で、答えの出どころが auto）。使っていれば自動の値。
pub fn auto_value(a: &AutoCol, row: &Row, p: Option<&Value>) -> Option<Value> {
    let p = p?;
    (blank(row.get(a.key)) && p.get(a.source).and_then(Value::as_str) == Some("auto"))
        .then(|| p.get(a.auto).cloned().unwrap_or(Value::Null))
}

/// 自動の値の字（数は桁をそろえる）。
pub fn auto_text(a: &AutoCol, v: &Value) -> String {
    match a.digits {
        Some(d) => fmt_num(num(Some(v)), d),
        None => text(Some(v)),
    }
}

/// 答えの工程を番号で引く。
pub fn result_by_no(res: &Value, no: &Value) -> Option<Value> {
    let key = text(Some(no));
    res.get("processes")?.as_array()?.iter().find(|p| text(p.get("no")) == key).cloned()
}

/// CSV の行（見出しと、設備のある行。LotScope の exportCsv と同じ値）。
pub fn csv_rows(cols: &[&Col], rows: &[Row], res: Option<&Value>) -> Vec<Vec<String>> {
    let mut out = vec![cols
        .iter()
        .map(|c| format!("{}{}", c.name, if c.unit.is_empty() { String::new() } else { format!(" {}", c.unit) }))
        .collect()];
    let round3 = |v: f64| num_text((v * 1000.0).round() / 1000.0);
    for row in rows.iter().filter(|r| !text(r.get("equipment")).trim().is_empty()) {
        let p = res.and_then(|r| result_by_no(r, row.get("no").unwrap_or(&Value::Null))).unwrap_or(Value::Null);
        out.push(
            cols.iter()
                .map(|c| match c.kind {
                    Kind::No => text(row.get("no")),
                    Kind::Text | Kind::Select(..) | Kind::Num | Kind::ReadOnly => {
                        let v = row.get(c.key).cloned().unwrap_or(Value::Null);
                        match auto_col(c.key) {
                            Some(a) if blank(Some(&v)) && p.get(a.source).and_then(Value::as_str) == Some("auto") => match &p[c.key] {
                                Value::Number(n) => n.as_f64().map(round3).unwrap_or_default(),
                                x => text(Some(x)),
                            },
                            _ => text(Some(&v)),
                        }
                    }
                    Kind::Cands => p
                        .get("roll_candidates")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().map(|x| text(x.get("name"))).collect::<Vec<_>>().join(" / "))
                        .unwrap_or_default(),
                    Kind::HeadTail => head_tail(p.get(c.key)).into(),
                    Kind::Match => match_of(&p).map(|m| m.0.to_string()).unwrap_or_default(),
                    Kind::Calc(_) => match p.get(c.key) {
                        Some(Value::Number(n)) => n.as_f64().map(round3).unwrap_or_default(),
                        x => text(x),
                    },
                })
                .collect(),
        );
    }
    out
}

/// CSV の字（どの値も "" で包む・BOM 付き・行は CRLF。ほかの部の CSV と同じ）。
pub fn csv_bytes(rows: &[Vec<String>]) -> Vec<u8> {
    let body = rows
        .iter()
        .map(|r| r.iter().map(|v| format!("\"{}\"", v.replace('"', "\"\""))).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\r\n");
    format!("\u{feff}{body}").into_bytes()
}

/// 開いているロットの情報（/api/info）からロット番号を取る: 条件の XML（cond/COND*.xml）の roll_info の最初のコメント
/// （既定の表示項目「ロットNo」と同じ所）。無ければ表示項目の「ロットNo」。
pub fn lot_no_of_info(info: &Value) -> Option<String> {
    let from_xml = info.get("xml").and_then(Value::as_array).and_then(|xs| {
        xs.iter().filter(|x| text(x.get("name")).to_lowercase().starts_with("cond/cond")).find_map(|x| {
            x.get("items")?.as_array()?.iter().find_map(|it| {
                let k = text(it.get(0));
                (k.ends_with("roll_info/comments/comment[0]@value") || k.ends_with("roll_info/comments/comment@value"))
                    .then(|| text(it.get(1)).trim().to_string())
                    .filter(|v| !v.is_empty())
            })
        })
    });
    from_xml.or_else(|| {
        info.get("pinned")?.as_array()?.iter().find_map(|p| {
            (text(p.get("label")).replace(['.', '．', ' '], "") == "ロットNo")
                .then(|| text(p.get("value")).trim().to_string())
                .filter(|v| !v.is_empty())
        })
    })
}

/// 取り込みの知らせの要点: (工程の数, 注意の数〈取り込まなかった行・注意〉, 未実績の数, 読み替えの数)。
pub fn report_counts(rep: &Value) -> (usize, usize, usize, usize) {
    let n = |k: &str| rep.get(k).and_then(Value::as_array).map_or(0, Vec::len);
    (n("imported"), n("skipped") + n("warnings"), n("planned"), n("renamed"))
}

/// 取り込みの知らせの中身（1 行ずつ）。
pub fn report_lines(rep: &Value) -> Vec<(bool, String)> {
    let mut out = vec![];
    for s in rep.get("skipped").and_then(Value::as_array).into_iter().flatten() {
        out.push((true, format!("取り込まなかった行 №{} {}: {}", text(s.get("no")), text(s.get("equipment")), text(s.get("reason")))));
    }
    for w in rep.get("warnings").and_then(Value::as_array).into_iter().flatten() {
        out.push((true, text(Some(w))));
    }
    for p in rep.get("planned").and_then(Value::as_array).into_iter().flatten() {
        out.push((false, format!("未実績 №{} {}（設計の設備名だけ入れました）", text(p.get("no")), text(p.get("equipment")))));
    }
    for r in rep.get("renamed").and_then(Value::as_array).into_iter().flatten() {
        out.push((false, format!("読み替え №{} {} → {}（同一工程）", text(r.get("no")), text(r.get("from")), text(r.get("to")))));
    }
    out
}

/// 貼り付けた字を取り込む HTML にする（表のコピーは HTML のまま。タブ区切りの字は表にする。LotScope の tsvToTable）。
pub fn paste_to_html(s: &str) -> String {
    if s.contains('<') {
        return s.to_string();
    }
    let esc = |c: &str| c.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let rows: String = s
        .lines()
        .filter(|l| l.contains('\t'))
        .map(|l| format!("<tr>{}</tr>", l.split('\t').map(|c| format!("<td>{}</td>", esc(c))).collect::<String>()))
        .collect();
    format!("<table>{rows}</table>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_follow_lotscope() {
        let none = Map::new();
        let t: Vec<&str> = visible_cols(CalcMode::Transfer, &none).iter().map(|c| c.key).collect();
        assert_eq!(t.first(), Some(&"no"));
        assert!(t.contains(&"transfer_distance_m") && !t.contains(&"position_from_a_m") && !t.contains(&"pitch_in_mm"));
        assert_eq!(t.last(), Some(&"transfer_match"));
        let p: Vec<&str> = visible_cols(CalcMode::Pitch, &none).iter().map(|c| c.key).collect();
        assert!(p.contains(&"roll_candidates") && !p.contains(&"inner_diameter_mm") && !p.contains(&"rewind_master"));
        // 利用者の切り替えが既定より先。固定の列は隠せない
        let mut ov = Map::new();
        ov.insert("position_from_a_m".into(), json!(true));
        ov.insert("thickness".into(), json!(false));
        ov.insert("no".into(), json!(false));
        let t: Vec<&str> = visible_cols(CalcMode::Transfer, &ov).iter().map(|c| c.key).collect();
        assert!(t.contains(&"position_from_a_m") && !t.contains(&"thickness") && t.contains(&"no"));
        // どの見方の列も定義にある
        for m in CalcMode::ALL {
            for g in groups(m) {
                for k in g.keys {
                    assert!(col(k).is_some(), "{k}");
                }
            }
        }
        assert_eq!(group_of(CalcMode::Transfer, "transfer_match"), 3);
    }

    #[test]
    fn numbers_format_like_lotscope() {
        assert_eq!(fmt_num(Some(1460.5053), 0), "1,461");
        assert_eq!(fmt_num(Some(12.937255), 3), "12.937");
        assert_eq!(fmt_num(Some(5.0), 2), "5");
        assert_eq!(fmt_num(Some(-1234.5), 1), "-1,234.5");
        assert_eq!(fmt_num(Some(-0.0001), 2), "0");
        assert_eq!(fmt_num(Some(999999.0), 0), "999,999");
        assert_eq!(fmt_num(None, 2), "");
        assert_eq!(fmt_num(Some(f64::NAN), 2), "");
        assert_eq!(num_text(7.0), "7");
        assert_eq!(num_text(0.505), "0.505");
    }

    #[test]
    fn inputs_read_numbers_and_blanks() {
        assert_eq!(parse_input(Kind::Num, " 1.5 "), Ok(json!(1.5)));
        assert_eq!(parse_input(Kind::Num, "１，２００．５"), Ok(json!(1200.5)));
        assert_eq!(parse_input(Kind::Num, ""), Ok(Value::Null));
        assert!(parse_input(Kind::Num, "abc").is_err());
        assert_eq!(parse_input(Kind::Text, " TLV "), Ok(json!("TLV")));
        assert_eq!(parse_input(Kind::Text, "  "), Ok(Value::Null));
    }

    #[test]
    fn imported_rows_and_processes_for_the_calculation() {
        let ps = vec![
            json!({"no": 1, "equipment": "HOT", "unwind": "上", "thickness": 7.0, "width": 1200.0, "weight": 6220.0, "off_front_m": 0, "off_back_m": 0, "work_date": "26/09/17", "design_split": 1}),
            json!({"no": 2, "equipment": "L-1", "unwind": "上", "thickness": 3.6, "width": 1200.0, "weight": 6100.0, "off_back_m": 12.5, "design_split": 2}),
            json!({"no": 3, "equipment": "KEN", "unwind": null, "thickness": null, "width": null, "weight": null, "design_split": null}),
        ];
        let rows = rows_of(&ps);
        assert_eq!(rows.len(), 3);
        assert!(rows[0]["off_back_m"].is_null(), "取込の後ｵﾌ 0 は空欄（自動）");
        assert_eq!(rows[1]["off_back_m"], json!(12.5));
        assert!(rows[2]["unwind"].is_null() && rows[2]["design_split"].is_null(), "未実績の行は設備名のほか空欄");
        let procs = active_processes(&rows);
        assert_eq!(procs.len(), 2, "実績のある工程だけを計算に渡す");
        assert_eq!(procs[0]["off_back_m"], Value::Null);
        assert_eq!(procs[0]["inner_diameter_mm"], Value::Null);
        assert_eq!(procs[1]["design_split"], json!(2.0));
        assert_eq!(procs[1]["horizontal_split"], json!(1.0));
        assert_eq!(found_value(&rows[1]), "2:L-1");
        assert_eq!(found_no("9:LS4"), Some(9));
        assert_eq!(norm(" ｌｓ３ "), "LS3");
    }

    #[test]
    fn verdicts_and_csv() {
        assert_eq!(match_of(&json!({"equipment_flag": 2})), Some(("発見", MatchTone::Found)));
        assert_eq!(match_of(&json!({"equipment_flag": 0, "transfer_match": true})), Some(("一致", MatchTone::Ok)));
        assert_eq!(match_of(&json!({"equipment_flag": 0, "transfer_match": null})), None);
        assert_eq!(head_tail(Some(&json!(1))), "頭");
        let rows = rows_of(&[json!({"no": 1, "equipment": "HOT", "thickness": 7.0, "width": 1200.0, "weight": 6220.0})]);
        let res = json!({"processes": [{"no": 1, "transfer_distance_m": 1.23456, "transfer_match": true, "equipment_flag": 0,
            "off_back_source": "auto", "off_back_m": 2.34567, "roll_candidates": [{"name": "R1", "location": "A"}]}]});
        let cols: Vec<&Col> = ["no", "equipment", "off_back_m", "transfer_distance_m", "transfer_match", "roll_candidates"]
            .iter()
            .filter_map(|k| col(k))
            .collect();
        let out = csv_rows(&cols, &rows, Some(&res));
        assert_eq!(out[0], ["No.", "設備 名称", "総オフ後 m", "転写距離 計算 m", "判定", "候補ロール マスタ検索"]);
        assert_eq!(out[1], ["1", "HOT", "2.346", "1.235", "一致", "R1"]);
        let b = String::from_utf8(csv_bytes(&out)).unwrap();
        assert!(b.starts_with('\u{feff}') && b.contains("\"No.\",\"設備 名称\""));
        assert_eq!(cand_texts(&res["processes"][0]), ["R1（A）"]);
    }

    #[test]
    fn lot_number_comes_from_the_condition_xml() {
        let info = json!({"xml": [
            {"name": "data/x.xml", "items": [["a/roll_info/comments/comment[0]@value", "NO", ""]]},
            {"name": "cond/COND01.xml", "items": [["condition/header/x", "1", ""],
                ["condition/target_conditions/target/roll_info/comments/comment[0]@value", " L2610-0042 ", "ロットNo"]]}
        ]});
        assert_eq!(lot_no_of_info(&info).as_deref(), Some("L2610-0042"));
        let pinned = json!({"xml": [], "pinned": [{"label": "ロットNo", "value": "L7150C0"}]});
        assert_eq!(lot_no_of_info(&pinned).as_deref(), Some("L7150C0"));
        assert_eq!(lot_no_of_info(&json!({})), None);
    }

    #[test]
    fn reports_and_pastes() {
        let rep = json!({"imported": [1, 2, 3], "skipped": [{"no": 4, "equipment": "X", "reason": "マスタに無い"}], "warnings": ["w"],
            "planned": [{"no": 5, "equipment": "KEN"}], "renamed": []});
        assert_eq!(report_counts(&rep), (3, 2, 1, 0));
        let lines = report_lines(&rep);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].0 && lines[0].1.contains("№4 X"));
        assert_eq!(paste_to_html("a\tb\n&x\tc\nno tab"), "<table><tr><td>a</td><td>b</td></tr><tr><td>&amp;x</td><td>c</td></tr></table>");
        assert_eq!(paste_to_html("<table></table>"), "<table></table>");
    }
}
