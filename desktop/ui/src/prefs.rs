//! この PC の覚え（前に開いたロット・欄の幅・配置・記号の見た目 など）。版 4.14 までの画面の localStorage の代わり。
//!
//! 作業場所の `ui-prefs.json` に名前つきで置く（1 つの JSON）。読めない・無いときは既定に戻すだけで、画面は止めない。
//! 共有する物・確かに残す物（表示項目・フィルタ・仕分け）は中身（/api/…）が持つ。ここは PC ごとの使い勝手だけ。

use gpui::{App, Global};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

pub struct Prefs {
    path: Option<PathBuf>,
    map: Map<String, Value>,
}

impl Global for Prefs {}

impl Prefs {
    /// 作業場所の ui-prefs.json を読む（path が None なら覚えない〈撮影・試験〉）。
    pub fn load(path: Option<PathBuf>) -> Prefs {
        let map = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        Prefs { path, map }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.map.get(key).and_then(|v| serde_json::from_value(v.clone()).ok())
    }

    pub fn set<T: Serialize>(&mut self, key: &str, v: T) {
        let v = serde_json::to_value(v).unwrap_or(Value::Null);
        if self.map.get(key) == Some(&v) {
            return;
        }
        if v.is_null() {
            self.map.remove(key);
        } else {
            self.map.insert(key.to_string(), v);
        }
        self.save();
    }

    fn save(&self) {
        let Some(p) = &self.path else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // 途中で切れた書きかけを残さない（写しに書いてから名前を変える）
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&self.map).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, p);
        }
    }
}

/// 覚えを読む（無ければ None）。
pub fn pref<T: DeserializeOwned>(cx: &App, key: &str) -> Option<T> {
    cx.try_global::<Prefs>().and_then(|p| p.get(key))
}

/// 覚える。
pub fn set_pref<T: Serialize>(cx: &mut App, key: &str, v: T) {
    if cx.has_global::<Prefs>() {
        cx.global_mut::<Prefs>().set(key, v);
    }
}
