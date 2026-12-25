//! 転写・ピッチ計算とロット検索が使うマスタ（設備マスタ・ロールマスタ）を読む。LotScope と同じマスタを、書かずに読むだけ。
//!
//! 読む順（最初に読めた所。どこから読んだかは `Masters::source` で画面に出す）:
//! 1. 設定の `masters_dir`（利用者が決めた置き場。LotScope の共有のマスタの置き場を書く）
//! 2. この PC の LotScope が覚えた共有の置き場（LotScope の作業場所の `master_share.json` の dir）
//! 3. この PC の LotScope の写し（作業場所の `master_cache`。共有に届かないときも、最後に取り直した中身）
//! 4. 配る物の `program/config/masters`（LotScope の初期のマスタの写し。LotScope の無い PC でも計算できる）
//!
//! ファイルの形は LotScope と同じ: 共有と写しは `{"rows": [...], "revision": n, ...}`、初期の物は行の並び。
//! 古い列名（巻出し方向）は巻取方向に読み替える（LotScope の master_repository と同じ）。
//!
//! 設備名の引き当て（`Resolver`）は LotScope の calc.rs の EquipmentResolver を写した物: 設備名・同一工程の名前（別名）・
//! 書き方（* と ?）の順に当て、全角半角と空白と大小を区別しない。

use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

pub type Row = Map<String, Value>;

/// マスタの名前（ファイルは <名前>.json）
pub const EQUIPMENT: &str = "equipment_master";
pub const ROLLS: &str = "roll_master";

/// LotScope の作業場所のフォルダ名（いまの名前・前の名前。LotScope の brand.json の data_dir・legacy_data_dir）
const LOTSCOPE_DIRS: [&str; 2] = ["LotScope", "TransferPitchAnalyzer"];

/// 同一工程の名前の欄
const ALIAS: &str = "同一工程";

/// Python の str.isspace（Rust の is_whitespace に、区切りの 4 字 U+001C〜U+001F を足した物）
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python の str.strip()
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// 値を字に（字はそのまま・数は数の字・null と空は空）
pub fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => String::new(),
        Some(Value::Number(n)) => n.to_string(),
        Some(v) => v.to_string(),
    }
}

/// 比べる形: NFKC で全角半角をそろえ、空白を除き、大文字に
pub fn norm(s: &str) -> String {
    s.nfkc().filter(|c| !is_space(*c)).collect::<String>().to_uppercase()
}

/// 「ANF, ANI*」→ ["ANF", "ANI*"]（区切りは カンマ・読点・空白。同じ物は 1 つ）
pub(crate) fn patterns(v: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in text(v).split(|c: char| c == ',' || c == '、' || c == '，' || is_space(c)) {
        let p = norm(p);
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

fn is_wild(p: &str) -> bool {
    p.contains('*') || p.contains('?')
}

/// * は何文字でも・? は 1 文字（改行には当たらない）
pub(crate) fn wild_match(p: &[char], s: &[char]) -> bool {
    let (mut pi, mut si, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' && s[si] != '\n' || p[pi] == s[si] && p[pi] != '*' && p[pi] != '?') {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            if s[mark] == '\n' {
                return false;
            }
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// どう当たったか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// 設備名
    Name,
    /// 同一工程の名前
    Alias,
    /// 同一工程の書き方（* ?）
    Pattern,
}

/// 出てきた設備名 → 設備マスタの行
pub struct Resolver<'a> {
    rows: &'a [Row],
    by_name: HashMap<String, usize>,
    by_alias: HashMap<String, usize>,
    /// (具体さ〈* ? 以外の字の数〉, 書き方, 行)。具体な物から試す（同じ具体さなら登録の順）
    wild: Vec<(usize, Vec<char>, usize)>,
}

impl<'a> Resolver<'a> {
    pub fn new(rows: &'a [Row]) -> Resolver<'a> {
        let mut r = Resolver { rows, by_name: HashMap::new(), by_alias: HashMap::new(), wild: vec![] };
        let live: Vec<usize> = (0..rows.len()).filter(|&i| !norm(&text(rows[i].get("設備名"))).is_empty()).collect();
        for &i in &live {
            r.by_name.insert(norm(&text(rows[i].get("設備名"))), i);
        }
        for &i in &live {
            for p in patterns(rows[i].get(ALIAS)) {
                if is_wild(&p) {
                    let spec = p.chars().filter(|c| *c != '*' && *c != '?').count();
                    r.wild.push((spec, p.chars().collect(), i));
                } else {
                    r.by_alias.entry(p).or_insert(i);
                }
            }
        }
        r.wild.sort_by_key(|w| std::cmp::Reverse(w.0));
        r
    }

    fn find(&self, key: &str) -> Option<(usize, How, String)> {
        if key.is_empty() {
            return None;
        }
        if let Some(i) = self.by_name.get(key) {
            return Some((*i, How::Name, key.to_string()));
        }
        if let Some(i) = self.by_alias.get(key) {
            return Some((*i, How::Alias, key.to_string()));
        }
        let s: Vec<char> = key.chars().collect();
        self.wild.iter().find(|(_, p, _)| wild_match(p, &s)).map(|w| (w.2, How::Pattern, w.1.iter().collect()))
    }

    /// 出てきた名前 → (行, どう当たったか, 当たった書き方)
    pub fn resolve_how(&self, name: &str) -> Option<(&'a Row, How, String)> {
        self.find(&norm(name)).map(|(i, how, p)| (&self.rows[i], how, p))
    }

    pub fn resolve(&self, name: &str) -> Option<&'a Row> {
        self.resolve_how(name).map(|x| x.0)
    }

    /// 代表の設備名（当たらなければ元の名前の前後の空白を除いた物）
    pub fn canonical(&self, name: &str) -> String {
        match self.resolve(name) {
            Some(r) => strip(&text(r.get("設備名"))).to_string(),
            None => strip(name).to_string(),
        }
    }

    /// 同じ設備か（どちらも当たれば同じ行か・当たらなければ比べる形が同じか）
    pub fn same(&self, a: &str, b: &str) -> bool {
        match (self.find(&norm(a)), self.find(&norm(b))) {
            (Some(x), Some(y)) => x.0 == y.0,
            _ => norm(a) == norm(b),
        }
    }
}

/// 読んだマスタ
#[derive(Debug, Clone, Default)]
pub struct Masters {
    pub equipment: Vec<Row>,
    pub rolls: Vec<Row>,
    /// どこから読んだか（画面に出す言葉）と、その置き場
    pub source: String,
    pub dir: Option<PathBuf>,
    /// 読めなかった置き場と理由（画面の説明に出す）
    pub problems: Vec<String>,
}

/// 数でない値（NaN・Infinity・-Infinity。Python の json が書き、JSON では読めない）の印
const NONFINITE: &str = "\u{1}数でない値";

/// 字の外の NaN・Infinity・-Infinity を印の字に替える（その行は LotScope も使わない: 隔てる行）
fn mark_nonfinite(text: &str) -> String {
    let (mut out, mut in_str, mut esc) = (String::with_capacity(text.len()), false, false);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if in_str {
            in_str = esc || c != '"';
            esc = !esc && c == '\\';
        } else if c == '"' {
            in_str = true;
        } else if let Some(t) = ["-Infinity", "Infinity", "NaN"].iter().find(|t| rest.starts_with(**t)) {
            out.push_str(&serde_json::to_string(NONFINITE).unwrap_or_default());
            rest = &rest[t.len()..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn has_nonfinite(v: &Value) -> bool {
    match v {
        Value::String(s) => s == NONFINITE,
        Value::Array(a) => a.iter().any(has_nonfinite),
        Value::Object(o) => o.values().any(has_nonfinite),
        _ => false,
    }
}

/// LotScope が隔てる（使わない）行か: id が整数でない・版（rev）が整数に読めない・数でない値がある（LotScope の row_check と同じ決まり）
fn isolated(r: &Row) -> bool {
    let int = |v: &Value| v.is_boolean() || v.is_i64() || v.is_u64();
    let rev_ok =
        |v: &Value| int(v) || v.as_f64().is_some_and(f64::is_finite) || v.as_str().is_some_and(|s| strip(s).parse::<i64>().is_ok());
    r.get("id").is_some_and(|v| !int(v)) || r.get("rev").is_some_and(|v| !rev_ok(v)) || r.values().any(has_nonfinite)
}

/// マスタのファイル → 行（`{"rows": [...]}` と行の並びの両方。表でない行と、LotScope が隔てる行は外す）
fn rows_of(path: &Path) -> Result<Vec<Row>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let v: Value = serde_json::from_slice(bytes)
        .or_else(|e| serde_json::from_str(&mark_nonfinite(&String::from_utf8_lossy(bytes))).map_err(|_| e))
        .map_err(|e| format!("{}: JSON として読めません（{e}）", path.display()))?;
    let rows = match v {
        Value::Array(a) => a,
        Value::Object(mut o) => match o.remove("rows") {
            Some(Value::Array(a)) => a,
            _ => return Err(format!("{}: rows がありません", path.display())),
        },
        _ => return Err(format!("{}: 表でも並びでもありません", path.display())),
    };
    Ok(rows
        .into_iter()
        .filter_map(|r| match r {
            Value::Object(o) if !isolated(&o) => Some(o),
            _ => None,
        })
        .collect())
}

/// 古い列名（巻出し方向）を巻取方向に
fn normalize(mut rows: Vec<Row>) -> Vec<Row> {
    for r in rows.iter_mut() {
        if let Some(v) = r.remove("巻出し方向") {
            r.entry("巻取方向").or_insert(v);
        }
    }
    rows
}

/// 置き場 1 つから 2 つのマスタを読む（設備マスタが読めなければ Err。ロールマスタは無くてもよい〈ピッチの候補ロールが出ないだけ〉）
fn read_dir(dir: &Path) -> Result<(Vec<Row>, Vec<Row>), String> {
    let equipment = rows_of(&dir.join(format!("{EQUIPMENT}.json")))?;
    let rolls = rows_of(&dir.join(format!("{ROLLS}.json"))).unwrap_or_default();
    Ok((normalize(equipment), rolls))
}

/// LotScope の作業場所の候補（LOCALAPPDATA → TEMP の下の LotScope・前の名前）
pub fn lotscope_homes() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(p) = env("DT_LOTSCOPE_HOME") {
        return vec![p];
    }
    let Some(base) = env("LOCALAPPDATA").or_else(|| env("TEMP")) else { return vec![] };
    LOTSCOPE_DIRS.iter().map(|d| base.join(d)).collect()
}

/// LotScope の作業場所が覚えた共有の置き場（master_share.json の dir）
fn remembered_share(home: &Path) -> Option<PathBuf> {
    let b = std::fs::read(home.join("master_share.json")).ok()?;
    let v: Value = serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok()?;
    let d = strip(v["dir"].as_str()?).to_string();
    (!d.is_empty()).then(|| PathBuf::from(d))
}

impl Masters {
    /// 読む順に試して、最初に読めた置き場のマスタ（どこも読めなければ空のマスタと理由）。
    /// configured: 設定の masters_dir（空なら飛ばす）・homes: LotScope の作業場所の候補・shipped: 配る物の program/config/masters
    pub fn load_from(configured: &str, homes: &[PathBuf], shipped: Option<&Path>) -> Masters {
        let mut places: Vec<(String, PathBuf)> = vec![];
        if !strip(configured).is_empty() {
            places.push(("設定の置き場".into(), PathBuf::from(strip(configured))));
        }
        for h in homes.iter().filter(|h| h.is_dir()) {
            if let Some(d) = remembered_share(h) {
                places.push(("LotScope の共有の置き場".into(), d));
            }
            places.push(("LotScope の写し（この PC）".into(), h.join("master_cache")));
        }
        if let Some(s) = shipped {
            places.push(("アプリの初期のマスタ".into(), s.to_path_buf()));
        }
        let mut problems = vec![];
        for (label, dir) in places {
            match read_dir(&dir) {
                Ok((equipment, rolls)) => return Masters { equipment, rolls, source: label, dir: Some(dir), problems },
                Err(e) => problems.push(format!("{label}: {e}")),
            }
        }
        Masters { source: "なし".into(), problems, ..Default::default() }
    }

    /// 設定（masters_dir）と配る物（program）から読む
    pub fn load(cfg: &crate::config::Config, program: Option<&Path>) -> Masters {
        let shipped = program.map(|p| p.join("config").join("masters"));
        Masters::load_from(&cfg.str("masters_dir"), &lotscope_homes(), shipped.as_deref())
    }

    pub fn resolver(&self) -> Resolver<'_> {
        Resolver::new(&self.equipment)
    }

    /// 設備名 → (巻取方向, ライン方向)（「上」「下」以外の巻取方向もそのまま。空の名前は外す）
    pub fn equipment_map(&self) -> HashMap<String, (String, String)> {
        let mut out = HashMap::new();
        for r in &self.equipment {
            let key = strip(&text(r.get("設備名"))).to_string();
            if !key.is_empty() {
                out.insert(key, (strip(&text(r.get("巻取方向"))).to_string(), strip(&text(r.get("ライン方向"))).to_string()));
            }
        }
        out
    }

    /// 検査計のある設備か（設備マスタの「検査計」が「有」）
    pub fn has_inspection(&self, name: &str) -> bool {
        self.resolver().resolve(name).is_some_and(|r| strip(&text(r.get("検査計"))) == "有")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows(v: Value) -> Vec<Row> {
        v.as_array().unwrap().iter().map(|r| r.as_object().unwrap().clone()).collect()
    }

    #[test]
    fn names_aliases_and_patterns_resolve_in_that_order() {
        let r = rows(json!([
            {"設備名": "L-1", "同一工程": "Ｌ１、L1"},
            {"設備名": "ANF", "同一工程": "AN*"},
            {"設備名": "ANI", "同一工程": "ANI*"},
        ]));
        let res = Resolver::new(&r);
        assert_eq!(res.canonical(" l-1 "), "L-1", "大小・空白は区別しない");
        assert_eq!(res.resolve_how("L1").map(|x| x.1), Some(How::Alias));
        assert_eq!(res.canonical("L１"), "L-1", "全角も同じ");
        assert_eq!(res.canonical("ANI3"), "ANI", "具体な書き方が先に当たる");
        assert_eq!(res.canonical("AN7"), "ANF");
        assert_eq!(res.canonical(" XX "), "XX", "当たらなければ元の名前");
        assert!(res.same("L1", "Ｌ－1".replace('－', "-").as_str()));
        assert!(!res.same("L-1", "ANF"));
    }

    #[test]
    fn reads_the_first_place_that_has_the_equipment_master() {
        let d = std::env::temp_dir().join(format!("dt-masters-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (home, shipped) = (d.join("LotScope"), d.join("shipped"));
        std::fs::create_dir_all(home.join("master_cache")).unwrap();
        std::fs::create_dir_all(&shipped).unwrap();
        std::fs::write(shipped.join("equipment_master.json"), r#"[{"設備名":"LS3","巻出し方向":"上","検査計":"有"}]"#).unwrap();
        // 写しが無い → 初期のマスタ。古い列名は読み替える
        let m = Masters::load_from("", std::slice::from_ref(&home), Some(&shipped));
        assert_eq!(m.source, "アプリの初期のマスタ");
        assert_eq!(m.equipment_map()["LS3"].0, "上");
        assert!(m.has_inspection("ls3"));
        assert_eq!(m.problems.len(), 1, "読めなかった写しの理由を残す: {:?}", m.problems);
        // 写しがあれば写し（rows の形）
        std::fs::write(home.join("master_cache/equipment_master.json"), r#"{"revision":3,"rows":[{"設備名":"DL2"},5]}"#).unwrap();
        std::fs::write(home.join("master_cache/roll_master.json"), r#"{"rows":[{"ロール名":"R1"}]}"#).unwrap();
        let m = Masters::load_from("", std::slice::from_ref(&home), Some(&shipped));
        assert_eq!((m.source.as_str(), m.equipment.len(), m.rolls.len()), ("LotScope の写し（この PC）", 1, 1), "表でない行は外す");
        // 覚えた共有の置き場が先
        let share = d.join("share");
        std::fs::create_dir_all(&share).unwrap();
        std::fs::write(share.join("equipment_master.json"), r#"{"rows":[{"設備名":"NS1"}]}"#).unwrap();
        std::fs::write(home.join("master_share.json"), json!({"dir": share}).to_string()).unwrap();
        let m = Masters::load_from("", std::slice::from_ref(&home), Some(&shipped));
        assert_eq!(m.source, "LotScope の共有の置き場");
        // 設定の置き場が最初
        let m = Masters::load_from(shipped.to_str().unwrap(), std::slice::from_ref(&home), None);
        assert_eq!(m.source, "設定の置き場");
        // LotScope が隔てる行（id が数でない・数でない値）は外す。NaN のあるファイルも読める
        std::fs::write(
            shipped.join("equipment_master.json"),
            r#"[{"id":"x","設備名":"A"},{"id":2,"設備名":"B","x":NaN},{"id":3,"設備名":"C","y":"NaN"}]"#,
        )
        .unwrap();
        let m = Masters::load_from(shipped.to_str().unwrap(), &[], None);
        assert_eq!(m.equipment_map().into_keys().collect::<Vec<_>>(), vec!["C"]);
        // どこも無い
        let m = Masters::load_from("", &[], None);
        assert!(m.equipment.is_empty() && m.source == "なし");
        let _ = std::fs::remove_dir_all(&d);
    }
}
