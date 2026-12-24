//! 確認の印と所見メモ（この PC だけ）。
//!
//! - ロットの印: 確認済（ok）・要注意（warn）。付けていないロットは未確認
//! - 所見: 画像 1 枚ごとのひとこと
//!
//! 作業場所の lot-marks.json に置き、共有の置き場には出さない。だれが付けたかも書かない（利用者が決めたこと。自分の控えとして使う）。
//! ロットは「設備の名前|フォルダの名前」で覚える（共有の場所の書き方〈ドライブの字・\\サーバー〉が変わっても同じロットに付く）。
//! 読むのは起動して最初の 1 度だけで、後はメモリの物を答える（ロット表が何千行でも尋ねるため）。書くたびに控えも書く（keep.rs）。

use crate::guard::Hold;
use crate::keep;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 利用者に見せる呼び名（知らせの帯にも出す）。
const WHAT: &str = "確認の印と所見";
/// 所見の長さの上限（字）。
pub const NOTE_MAX: usize = 400;

/// 印の名前（鍵, 言葉）。未確認は印が無いこと。
pub const STATES: [(&str, &str); 2] = [("ok", "確認済"), ("warn", "要注意")];
pub const UNSEEN: &str = "未確認";

/// ロットの覚えの鍵。
pub fn id(eq: &str, name: &str) -> String {
    format!("{eq}|{name}")
}

/// 印の言葉。
pub fn label(state: &str) -> &'static str {
    STATES.iter().find(|(k, _)| *k == state).map_or(UNSEEN, |(_, l)| l)
}

fn shape(v: &Value) -> Result<(), String> {
    keep::object(&v["lots"]).and_then(|()| keep::object(&v["notes"]))
}

pub struct Marks {
    path: PathBuf,
    /// 読んだ物と、書いてよいか（壊れた物をよけられなかったら書かない）
    m: Mutex<Option<(Value, bool)>>,
}

impl Marks {
    pub fn new(home: &Path) -> Marks {
        Marks { path: home.join("lot-marks.json"), m: Mutex::new(None) }
    }

    fn with<T>(&self, f: impl FnOnce(&mut (Value, bool)) -> T) -> T {
        let mut m = self.m.hold();
        f(m.get_or_insert_with(|| {
            let got = keep::load(&self.path, WHAT, keep::By::App, shape);
            (got.value.unwrap_or_else(|| json!({"schema": 1, "lots": {}, "notes": {}})), got.writable)
        }))
    }

    /// 全部（{lots: {id: {state, at}}, notes: {id: {"g|cab/name": {text, at}}}}）。
    pub fn all(&self) -> Value {
        self.with(|(v, _)| json!({"lots": v["lots"], "notes": v["notes"]}))
    }

    /// ロットの印（ok・warn。無ければ空）。
    pub fn state(&self, id: &str) -> String {
        self.with(|(v, _)| v["lots"][id]["state"].as_str().unwrap_or("").to_string())
    }

    /// ロットの所見（画像の鍵, 書いたこと）。鍵の順。
    pub fn notes(&self, id: &str) -> Vec<(String, String)> {
        self.with(|(v, _)| {
            v["notes"][id]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, n)| Some((k.clone(), n["text"].as_str()?.to_string())))
                .collect()
        })
    }

    /// 画像の所見（無ければ空）。
    pub fn note(&self, id: &str, g: &str, key: &str) -> String {
        self.with(|(v, _)| v["notes"][id][format!("{g}|{key}")]["text"].as_str().unwrap_or("").to_string())
    }

    /// 書き換えて残す。残せなければ、メモリも前に戻す（画面と中身を食い違わせない）。
    fn change(&self, f: impl FnOnce(&mut Value)) -> Result<Value, String> {
        self.with(|(v, writable)| {
            if !*writable {
                return Err(format!("{} を開けないので、上書きしないように書くのをやめました", self.path.display()));
            }
            let before = v.clone();
            f(v);
            if *v != before {
                if let Err(e) = keep::save(&self.path, v) {
                    *v = before;
                    return Err(e);
                }
            }
            Ok(json!({"lots": v["lots"], "notes": v["notes"]}))
        })
    }

    /// ロットの印を付ける（state: ok・warn。ほかは外す＝未確認）。
    pub fn set_state(&self, ids: &[String], state: &str) -> Result<Value, String> {
        if ids.is_empty() || ids.iter().any(|i| i.is_empty()) {
            return Err("ロットがありません".into());
        }
        let on = STATES.iter().any(|(k, _)| *k == state);
        self.change(|v| {
            for i in ids {
                if !on {
                    v["lots"].as_object_mut().unwrap().remove(i);
                } else if v["lots"][i]["state"] != state {
                    v["lots"][i] = json!({"state": state, "at": now()});
                }
            }
        })
    }

    /// 画像の所見を書く（空なら消す）。
    pub fn set_note(&self, id: &str, g: &str, key: &str, text: &str) -> Result<Value, String> {
        if id.is_empty() || g.is_empty() || !key.contains('/') {
            return Err("画像がありません".into());
        }
        let text: String = text.trim().chars().take(NOTE_MAX).collect();
        let k = format!("{g}|{key}");
        self.change(|v| {
            let all = v["notes"].as_object_mut().unwrap();
            let lot = all.entry(id.to_string()).or_insert_with(|| Value::Object(Map::new()));
            if let Some(lot) = lot.as_object_mut() {
                if text.is_empty() {
                    lot.remove(&k);
                } else if lot.get(&k).is_none_or(|n| n["text"] != text) {
                    lot.insert(k, json!({"text": text, "at": now()}));
                }
            }
            if all[id].as_object().is_some_and(Map::is_empty) {
                all.remove(id);
            }
        })
    }
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dt-marks-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn marks_and_notes_stay_after_a_restart() {
        let h = home("keep");
        let a = id("LS3", "2026_10_25_22_03_53");
        let m = Marks::new(&h);
        assert_eq!((m.state(&a).as_str(), label(&m.state(&a))), ("", UNSEEN));
        m.set_state(std::slice::from_ref(&a), "warn").unwrap();
        m.set_note(&a, "img", "0000/1.bmp", "  端のすりキズ ").unwrap();
        let m = Marks::new(&h);
        assert_eq!(label(&m.state(&a)), "要注意");
        assert_eq!(m.note(&a, "img", "0000/1.bmp"), "端のすりキズ");
        assert_eq!(m.note(&a, "fm_img", "0000/1.bmp"), "", "別の種類の画像には付かない");
        assert_eq!(m.notes(&a), [("img|0000/1.bmp".to_string(), "端のすりキズ".to_string())]);
        // 外す・消すと跡を残さない
        m.set_state(std::slice::from_ref(&a), "").unwrap();
        let v = m.set_note(&a, "img", "0000/1.bmp", " ").unwrap();
        assert_eq!(v, json!({"lots": {}, "notes": {}}));
        // 名前は書かない
        m.set_state(std::slice::from_ref(&a), "ok").unwrap();
        let on_disk = keep::read_json(&h.join("lot-marks.json")).unwrap();
        let mut keys: Vec<&String> = on_disk["lots"][&a].as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["at", "state"]);
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn a_failed_save_does_not_change_what_is_shown() {
        let h = home("fail");
        let m = Marks::new(&h);
        let a = id("LS3", "x");
        m.set_state(std::slice::from_ref(&a), "ok").unwrap();
        let p = h.join("lot-marks.json");
        std::fs::remove_file(&p).unwrap();
        std::fs::create_dir_all(p.join("in-the-way")).unwrap(); // 同じ名前のフォルダがあって置けない
        assert!(m.set_state(std::slice::from_ref(&a), "warn").is_err());
        assert_eq!(m.state(&a), "ok");
        assert!(m.set_note(&a, "img", "no-slash", "x").is_err());
        assert!(m.set_state(&[], "ok").is_err());
        let _ = std::fs::remove_dir_all(h);
    }
}
