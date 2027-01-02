//! 設定（設備の置き場・ロットの名前の形・多量の判定・更新の置き場など）。
//!
//! 重ね方: 組み込みの既定 ← 配る物の `program/config/config.json` ← この PC の作業場所の `config.json`（利用者が直す物）。
//! 作業場所の config.json が無ければ、配る物の config.json を写して作る（直す場所を探させない）。
//! 表示項目（pins.json）も作業場所に置く（版を入れ替えても消えない）。

use crate::keep::{self, By};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 更新の置き場の既定（LotScope と同じ置き場。この下の DefectTrace\versions\<版> に版を置く）。設定の update_source が空ならここ。
/// BOX の見え方が PC で違っても（上の階層が見えないなど）、release::resolve_source が見える場所を探し直す。
pub const DEFAULT_UPDATE_SOURCE: &str = r"C:\boxdrive\Box\(D)_仕上課\90_アプリ開発\90_Releases";

/// 組み込みの既定（版 3.8 の DEFAULT_CFG と同じ）。
pub fn defaults() -> Value {
    json!({
        "equipments": [],
        "lot_regex": r"^\d{4}_\d{2}_\d{2}_\d{2}_\d{2}_\d{2}$",
        "link_map": {"img": "IMAGE_LINK", "fm_img": "FM_IMAGE_LINK"},
        "xml_defs": {"cond/COND*.xml": "InspCondDef.xml", "cond/Common.xml": "InspCondDef.xml", "cond/SystemCond.xml": "SystemCondDef.xml"},
        "kind_names": {},
        "defs_dir": "",
        "image_xml_patterns": [],
        "cache_dir": "",
        "cache_keep_lots": 30,
        // 作業場所の片付け（src/housekeep.rs）: 縮小画像の置き場の量の上限（MB）と、使っていないロットを残す日数
        "cache_max_mb": 2048,
        "cache_max_days": 30,
        "workers": 0,
        "thumb_size": 256,
        "work_info_csv": "",
        "utc_offset_hours": 9,
        "overload_names": ["多量"],
        "overload_types": [2],
        "overload_kind_ids": [1100],
        "time_warn_minutes": 10,
        "update_source": "",
        "release_users": [],
        "memory_mb": 160,
        // BMP の行を、ファイルに並んだ順（上から）として描く（検査計と元のアプリの向き。false で BMP の決まりどおり: thumb::rows_as_stored）
        "bmp_rows_as_stored": true,
        // 1 つの欠陥が何枚にも写った物（重複検出）とみなす、位置の許し方（mm。src/likeness/burst.rs の Rule。
        // reach: 検出した位置どうしの離れ・slip: 画像の中のずれとの食い違い〈カメラとラインの検出精度〉）
        "duplicate_shots": {"reach_width_mm": 2, "reach_length_mm": 20, "slip_width_mm": 1, "slip_length_mm": 2},
        // 転写距離・ピッチ計算（src/calc.rs。LotScope の設定 calculation と同じ鍵。鍵が無い・型が違う値は calc::Settings が既定にする）
        "calculation": {
            "default_inner_diameter_mm": 558, "hot_inner_diameter_mm": 610, "default_density": 2.7, "equipment_inner_diameter_mm": {},
            "end_back_equipment": ["L-"], "trace_ratio": "adjacent", "tolerance_percent": 5, "found_pitch_mm": 610,
        },
        // ロット検索（LotDsp からロットの工程を取り込む。src/lotdsp）
        "lotdsp": crate::lotdsp::default_settings(),
        // 品質異常（品質データの共有の .sqlite3 を手元へ写して一覧にする。src/quality。LotScope の lot_list と同じ元・同じ鍵の意味）
        "quality": crate::quality::default_settings(),
    })
}

/// だれか（Config::who）。
#[derive(Debug, Clone, Default)]
pub struct Who {
    /// ログイン名（権限の見分けに使う。設定では変えられない）
    pub login: String,
    /// PC の名前（設定の pc_name で上書きできる）と、どこから取ったか
    pub pc: String,
    pub pc_source: &'static str,
    /// 開発者か（release_users に名前がある・release_users が空）
    pub developer: bool,
    pub users: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub v: Value,
    /// 利用者の設定・表示項目・記録を置く場所（作業場所）
    pub home: PathBuf,
}

/// 知っている項目の書き方が既定と同じ種類か（"sato" と ["sato"] の取り違えなど。知らない項目・null は問わない）。
fn type_ok(k: &str, x: &Value) -> bool {
    let same = |d: &Value| match d {
        Value::Array(_) => x.is_array(),
        Value::Object(_) => x.is_object(),
        Value::String(_) => x.is_string(),
        Value::Number(_) => x.is_number(),
        Value::Bool(_) => x.is_boolean(),
        Value::Null => true,
    };
    let names = k != "release_users" || x.as_array().is_none_or(|a| a.iter().all(Value::is_string));
    x.is_null() || (defaults().get(k).is_none_or(same) && names)
}

/// 既定を持たない項目（書いたときだけ効く）。
const OPTIONAL: [&str; 5] = ["pc_name", "filters_shared_dir", "masters_dir", "product_width_comment", "report_font"];

/// 知らない名前が、知っている名前の書き間違いらしければ、その名前（大文字・区切りの違いか、2 字までの違い）。
/// 似ていない名前は、前の版の項目かもしれないので問わない。
fn meant(k: &str, d: &Value) -> Option<String> {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<Vec<_>>();
    let known: Vec<&str> = d.as_object()?.keys().map(String::as_str).chain(OPTIONAL).collect();
    if known.contains(&k) {
        return None;
    }
    known.into_iter().find(|n| distance(&plain(k), &plain(n)) <= 2).map(str::to_string)
}

/// 字の並びの違い（足す・消す・替えるの数）。
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let put = (diag + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = std::mem::replace(&mut row[j + 1], put);
        }
    }
    row[b.len()]
}

fn known_types(v: &Value) -> Result<(), String> {
    keep::object(v)?;
    let d = defaults();
    if let Some((k, near)) = v.as_object().into_iter().flatten().find_map(|(k, _)| Some((k, meant(k, &d)?))) {
        return Err(format!("{k} という項目はありません（{near} の書き間違いではありませんか）"));
    }
    match v.as_object().into_iter().flatten().find(|(k, x)| !type_ok(k, x)) {
        None => Ok(()),
        Some((k, _)) => Err(format!(
            "{k} の書き方が違います（{}）",
            match &d[k] {
                Value::Array(_) => "[ ] で囲んで並べます",
                Value::Object(_) => "{ } で囲みます",
                Value::String(_) => "\" \" で囲んだ字を書きます",
                Value::Number(_) => "\" \" を付けずに数を書きます",
                _ => "true か false を書きます",
            }
        )),
    }
}

fn merge(base: &mut Value, over: &Value) {
    if let (Some(b), Some(o)) = (base.as_object_mut(), over.as_object()) {
        for (k, v) in o {
            b.insert(k.clone(), v.clone());
        }
    }
}

impl Config {
    /// shipped: 配る物の config.json（無くてよい）。home: 作業場所。
    pub fn load(shipped: Option<&Path>, home: &Path) -> Config {
        let mut v = defaults();
        let shipped_v = shipped.and_then(keep::read_json).filter(Value::is_object);
        if let Some(s) = &shipped_v {
            merge(&mut v, s);
        }
        let mine = home.join("config.json");
        // 書き間違いで読めないときは、控え（前に読めた設定）で動き、書きかけのファイルには触らない（keep.rs）
        let got = keep::load(&mine, "この PC の設定", By::Hand, known_types);
        match (&got.value, &shipped_v) {
            (Some(m), _) => {
                // 書き方の違う項目は使わない（組み込みの既定か、配る設定のまま）
                let mut m = m.clone();
                if let Some(o) = m.as_object_mut() {
                    o.retain(|k, x| type_ok(k, x));
                }
                merge(&mut v, &m)
            }
            (None, Some(s)) if got.missing => {
                let _ = keep::write_json(&mine, s);
            }
            _ => {}
        }
        Config { v, home: home.to_path_buf() }
    }

    pub fn from_value(v: Value, home: &Path) -> Config {
        let mut base = defaults();
        merge(&mut base, &v);
        Config { v: base, home: home.to_path_buf() }
    }

    pub fn str(&self, k: &str) -> String {
        self.v[k].as_str().unwrap_or("").to_string()
    }
    pub fn f64(&self, k: &str, d: f64) -> f64 {
        self.v[k].as_f64().unwrap_or(d)
    }
    pub fn ints(&self, k: &str) -> Vec<i64> {
        self.v[k].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default()
    }
    pub fn strs(&self, k: &str) -> Vec<String> {
        self.v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
    }

    /// 縮小画像・展開した画像の置き場（設定が空なら作業場所の cache）。
    /// ロットの場所がどの設備の下か（設備の名前。どれでもなければ空）。
    pub fn eq_of(&self, lot: &Path) -> String {
        let all = self.v["equipments"].as_array().into_iter().flatten();
        all.filter(|e| e["path"].as_str().is_some_and(|p| !p.is_empty() && lot.starts_with(p)))
            .find_map(|e| e["name"].as_str())
            .unwrap_or("")
            .to_string()
    }
    pub fn cache_dir(&self) -> PathBuf {
        match self.str("cache_dir") {
            s if s.trim().is_empty() => self.home.join("cache"),
            s => PathBuf::from(s),
        }
    }

    /// 裏の仕事の数（0 = この PC の芯の数に合わせる）。
    pub fn workers(&self) -> usize {
        match self.v["workers"].as_u64().unwrap_or(0) as usize {
            0 => std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 16),
            n => n.clamp(1, 64),
        }
    }

    /// だれか（Windows のログイン名・PC の名前）と、開発者か（版を置く・配る・既定のフィルタを決める）。
    /// 開発者は設定の release_users に名前がある人。release_users が空なら、だれでも（置き場へ書ける人）。
    /// だれが・どの PC で使っているか。ログイン名は USERNAME → USER → LOGNAME の順、PC の名前は 設定の pc_name →
    /// COMPUTERNAME → HOSTNAME → /etc/hostname の順に、使える最初の物（localhost・unknown などは飛ばす。80 字まで）。
    /// 共有の開発者の名簿 shared（src/roles.rs）も合わせて決める（どちらかに名前があれば開発者。両方空ならだれでも）。
    pub fn who_with(&self, shared: &[String]) -> Who {
        let env = |k: &str| std::env::var(k).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let login = ["USERNAME", "USER", "LOGNAME"].iter().find_map(|k| env(k)).unwrap_or_default();
        let usable = |s: &str| {
            !s.is_empty() && !["localhost", "127.0.0.1", "unknown", "localhost.localdomain"].contains(&s.to_ascii_lowercase().as_str())
        };
        let hostfile = || std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string());
        let (pc, pc_source) = [
            (Some(self.str("pc_name").trim().to_string()), "設定"),
            (env("COMPUTERNAME"), "COMPUTERNAME"),
            (env("HOSTNAME"), "HOSTNAME"),
            (hostfile(), "/etc/hostname"),
        ]
        .into_iter()
        .find_map(|(v, src)| v.filter(|v| usable(v)).map(|v| (v.chars().take(80).collect::<String>(), src)))
        .unwrap_or_default();
        let mut all = self.strs("release_users");
        all.extend(shared.iter().cloned());
        let users = crate::roles::clean(&all);
        let developer = users.is_empty() || users.iter().any(|u| u.eq_ignore_ascii_case(&login));
        Who { login, pc, pc_source, developer, users }
    }

    /// 更新の置き場（設定が空なら既定の置き場）。
    pub fn update_source(&self) -> String {
        match self.str("update_source") {
            s if s.trim().is_empty() => DEFAULT_UPDATE_SOURCE.to_string(),
            s => s,
        }
    }

    pub fn utc_offset(&self) -> chrono::Duration {
        chrono::Duration::milliseconds((self.f64("utc_offset_hours", 9.0) * 3_600_000.0) as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_update_source_means_the_default_place() {
        let home = std::env::temp_dir();
        assert_eq!(Config::from_value(json!({"update_source": ""}), &home).update_source(), DEFAULT_UPDATE_SOURCE, "空なら既定の置き場");
        assert_eq!(Config::from_value(json!({"update_source": " "}), &home).update_source(), DEFAULT_UPDATE_SOURCE);
        assert_eq!(Config::from_value(json!({"update_source": r"\\srv\rel"}), &home).update_source(), r"\\srv\rel", "書けばそこ");
    }

    /// 書き間違い（末尾のカンマ）: 前に読めた設定で動き、知らせを出し、書きかけのファイルには触らない
    #[test]
    fn a_typo_does_not_silently_drop_the_settings() {
        let d = std::env::temp_dir().join(format!("dt-config-typo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("config.json");
        std::fs::write(&f, r#"{"release_users": ["sato"]}"#).unwrap();
        assert_eq!(Config::load(None, &d).strs("release_users"), ["sato"]);
        let typo = "{\n  \"release_users\": [\"sato\"],\n}";
        std::fs::write(&f, typo).unwrap();
        assert_eq!(Config::load(None, &d).strs("release_users"), ["sato"]);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), typo);
        let told = keep::problems();
        let p = told.as_array().unwrap().iter().find(|p| p["look"] == json!(f)).unwrap();
        assert!(p["why"].as_str().unwrap().starts_with("を読めません: 3 行目"), "{p}");
        let _ = std::fs::remove_dir_all(d);
    }

    /// 書き方の違い（"sato" と ["sato"]）: 控えがあれば控えで、無ければほかの所はそのまま使い、どちらも画面で知らせる
    #[test]
    fn a_value_of_the_wrong_kind_is_told_and_not_used() {
        let home = std::env::temp_dir().join(format!("dt-config-kind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let p = home.join("config.json");
        let why = || {
            let all = keep::problems();
            let x = all.as_array().unwrap().iter().find(|x| x["look"] == json!(p)).map(|x| x["why"].as_str().unwrap().to_string());
            x.unwrap_or_default()
        };
        std::fs::write(&p, r#"{"release_users": "sato", "thumb_size": 300}"#).unwrap();
        let c = Config::load(None, &home);
        assert_eq!((&c.v["release_users"], &c.v["thumb_size"]), (&json!([]), &json!(300)));
        assert!(why().contains("release_users"), "{}", why());
        std::fs::write(&p, r#"{"release_users": ["sato"], "unknown": 1, "work_info_csv": null}"#).unwrap();
        assert_eq!(Config::load(None, &home).v["release_users"], json!(["sato"]));
        assert_eq!(why(), "");
        std::fs::write(&p, r#"{"release_users": "ito"}"#).unwrap();
        assert_eq!(Config::load(None, &home).v["release_users"], json!(["sato"]), "控えの名簿で続ける");
        for (typo, near) in [("release_user", "release_users"), ("Release-Users", "release_users"), ("pcname", "pc_name")] {
            std::fs::write(&p, json!({typo: ["ito"]}).to_string()).unwrap();
            assert_eq!(Config::load(None, &home).v["release_users"], json!(["sato"]));
            assert!(why().contains(near), "{typo}: {}", why());
        }
        assert!(["port", "work", "pc_name"].iter().all(|k| meant(k, &defaults()).is_none()));
        let _ = std::fs::remove_dir_all(home);
    }
}
