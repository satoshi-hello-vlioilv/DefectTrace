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

    /// 読む。版 4.x から引き継いだ値は localStorage の字から読み直した物なので、形が合わなければ字のままで読み直す
    /// （"1" を数 1 として引き継いだ物を、字の "1" として読む など）。
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let v = self.map.get(key)?;
        serde_json::from_value(v.clone()).ok().or_else(|| match v {
            Value::String(_) => None,
            _ => serde_json::from_value(Value::String(v.to_string())).ok(),
        })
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

    /// 覚えがまだ無い（初めての起動）ときだけ、版 4.x の画面の localStorage（名前 → 字）を引き継いで書く。引き継いだ数を返す。
    pub fn adopt_legacy(path: &std::path::Path, ls: impl IntoIterator<Item = (String, String)>) -> usize {
        if path.exists() {
            return 0;
        }
        let map = legacy_map(ls);
        let n = map.len();
        if n > 0 {
            Prefs { path: Some(path.to_path_buf()), map }.save();
        }
        n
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

/// 版 4.x の localStorage の名前を、この版の名前へ（同じ名前の物は書かない）。
const RENAMED: [(&str, &str); 6] = [
    ("w_treePane", "w_left"),
    ("w_infoPane", "w_right"),
    ("tpa.lotlist.layout.v1", "lotlist.layout"),
    ("tpa.lotlist.rules.v1", "lotlist.rules"),
    ("tpa.lotlist.colPresets.v1", "lotlist.colPresets"),
    ("dt.lotlist.known.v1", "lotlist.known"),
];

/// localStorage（名前 → 字）を覚えの形へ。字が JSON なら読んだ値（数・表・配列）、そうでなければ字のまま。
fn legacy_map(ls: impl IntoIterator<Item = (String, String)>) -> Map<String, Value> {
    ls.into_iter()
        .map(|(k, v)| {
            let k = RENAMED.iter().find(|(old, _)| *old == k).map_or(k, |(_, new)| new.to_string());
            let v = serde_json::from_str::<Value>(&v).unwrap_or(Value::String(v));
            (k, v)
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize, Debug, PartialEq)]
    struct Size {
        w: f32,
        h: f32,
    }

    #[test]
    fn legacy_values_read_in_the_shapes_this_version_uses() {
        let ls = [
            ("thumbCols", "6"),
            ("listCfg", "1"),
            ("pBase", "back"),
            ("lastLot", "D:\\lots\\A"),
            ("w_treePane", "412"),
            ("dtFilterWin", "{\"w\":800,\"h\":600}"),
            ("dtActiveFilters", "[\"a\",\"b\"]"),
            ("tpa.lotlist.rules.v1", "{\"x\":[]}"),
        ];
        let p = Prefs { path: None, map: legacy_map(ls.iter().map(|(k, v)| (k.to_string(), v.to_string()))) };
        assert_eq!(p.get::<usize>("thumbCols"), Some(6));
        assert_eq!(p.get::<String>("listCfg").as_deref(), Some("1"), "数に見える字も字として読める");
        assert_eq!(p.get::<String>("pBase").as_deref(), Some("back"));
        assert_eq!(p.get::<String>("lastLot").as_deref(), Some("D:\\lots\\A"));
        assert_eq!(p.get::<f32>("w_left"), Some(412.), "名前を替えた物");
        assert!(p.get::<f32>("w_treePane").is_none());
        assert_eq!(p.get::<Size>("dtFilterWin"), Some(Size { w: 800., h: 600. }));
        assert_eq!(p.get::<Vec<String>>("dtActiveFilters"), Some(vec!["a".into(), "b".into()]));
        assert!(p.get::<Value>("lotlist.rules").is_some_and(|v| v.is_object()));
    }

    #[test]
    fn adopts_only_once() {
        let dir = std::env::temp_dir().join(format!("dt-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ui-prefs.json");
        assert_eq!(Prefs::adopt_legacy(&path, []), 0, "無ければ書かない");
        assert!(!path.exists());
        assert_eq!(Prefs::adopt_legacy(&path, [("thumbCols".into(), "3".into())]), 1);
        assert_eq!(Prefs::load(Some(path.clone())).get::<usize>("thumbCols"), Some(3));
        assert_eq!(Prefs::adopt_legacy(&path, [("thumbCols".into(), "9".into())]), 0, "2 回目は上書きしない");
        assert_eq!(Prefs::load(Some(path.clone())).get::<usize>("thumbCols"), Some(3));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
