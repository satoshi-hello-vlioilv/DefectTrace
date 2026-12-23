//! 権限（開発者の名簿）。開発者は、版を置く・配る・使用状況の記録を消す・表示の初期値と既定のフィルタを決める・権限を決める人。
//!
//! 名簿は 2 つを合わせる:
//! - 共有の名簿: 共有の置き場（更新の置き場の DefectTrace\shared）の roles.json `{developers: [ログイン名], setBy, setAt}`。
//!   設定の窓の「権限」の頁で開発者が決める。どの PC も同じ名簿で決まる（設定〈config.json〉は PC ごとなので、PC ごとには持たない）。
//!   届かないとき・名簿のファイルが消えたときのため、この PC の作業場所に写しを置く（全員が開発者に戻らないように）
//! - 設定の release_users（前からの決め方。配る config.json に書く）
//!
//! 両方とも空なら、だれでも開発者（前と同じ。初めて使う所で、だれも決められなくならないように）。
//! 名簿を決めるとき、決める人自身は必ず残す（自分を外して、だれも直せなくならないように）。

use crate::config::{Config, Who};
use crate::guard::Hold;
use crate::keep::write_json;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const FILE: &str = "roles.json";
/// 共有の名簿を読み直す間（心拍・フィルタのたびに共有フォルダを読まない）。
const TTL: Duration = Duration::from_secs(30);

/// 名簿の置き場: home＝この PC の作業場所（写し）、shared＝共有の置き場（届かなければ None）。
pub struct Roles<'a> {
    pub home: &'a Path,
    pub shared: Option<&'a Path>,
}

fn read(f: &Path) -> Result<Option<Value>, String> {
    match std::fs::read(f) {
        Ok(b) => serde_json::from_slice::<Value>(&b).map(Some).map_err(|e| format!("{}: 読めません（{e}）", f.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: 読めません（{e}）", f.display())),
    }
}

/// 名簿の名前をそろえる（前後の空白を除き、空と重なりを除く。大文字小文字は区別しない）。
pub fn clean(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for n in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(n)) {
            out.push(n.to_string());
        }
    }
    out
}

fn names_of(v: &Value) -> Vec<String> {
    let names: Vec<String> =
        v["developers"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    clean(&names)
}

impl Roles<'_> {
    /// いまの共有の名簿: {developers, setBy, setAt, shared（届くか）, copy（写しを使った）,
    /// lost（届くのに名簿のファイルが無い。決め直せば〈set〉共有にも置き直る）, problem}。
    /// 共有の置き場に届けば、写しをそろえる。
    pub fn get(&self) -> Value {
        let copy = self.home.join(FILE);
        let from_copy = |problem: Option<String>, lost: bool| {
            let mut v = match read(&copy) {
                Ok(Some(mut v)) => {
                    v["copy"] = json!(true);
                    v["lost"] = json!(lost);
                    v
                }
                _ => json!({}),
            };
            if let Some(e) = problem {
                v["problem"] = json!(e);
            }
            v
        };
        let mut out = match self.shared.map(|d| read(&d.join(FILE))) {
            Some(Ok(Some(v))) => {
                if read(&copy).ok().flatten().as_ref() != Some(&v) {
                    let _ = write_json(&copy, &v);
                }
                let mut v = v;
                v["copy"] = json!(false);
                v
            }
            // 1 度決めた名簿が共有から消えた（移動・消し間違い・同期の途中）: 写しで決め続ける。「だれも決めていない」と取り違えると、
            // 全員が開発者になる。名簿をやめるときは、空の名簿を書く（set）ので、ファイルが無いことは「やめた」の印にならない
            Some(Ok(None)) => from_copy(None, true),
            Some(Err(e)) => from_copy(Some(e), false),
            None => from_copy(None, false),
        };
        out["developers"] = json!(names_of(&out));
        out["shared"] = json!(self.shared.is_some());
        out
    }

    /// 共有の名簿の開発者。
    pub fn developers(&self) -> Vec<String> {
        names_of(&self.get())
    }

    /// 共有の名簿を決める（開発者だけ。決める人 who.login は必ず残す。空にすると、設定の release_users だけで決まる）。→ いまの名簿
    pub fn set(&self, names: &[String], who: &Who) -> Result<Value, String> {
        if !who.developer {
            return Err("権限を決められるのは開発者だけです".into());
        }
        let dir = self.shared.ok_or("共有の置き場に届きません（権限の名簿は、更新の置き場〈BOX〉に置きます）")?;
        let mut list = clean(names);
        if !list.is_empty() && !who.login.is_empty() && !list.iter().any(|n| n.eq_ignore_ascii_case(&who.login)) {
            list.insert(0, who.login.clone());
        }
        let v = json!({"schema": 1, "developers": list, "setBy": who.login,
                       "setAt": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()});
        write_json(&dir.join(FILE), &v)?;
        let _ = write_json(&self.home.join(FILE), &v);
        forget();
        Ok(self.get())
    }
}

/// 読んだ共有の名簿の覚え（作業場所ごと: 読んだ時刻・名簿）。
static CACHE: Mutex<Option<(PathBuf, Instant, Vec<String>)>> = Mutex::new(None);

/// 覚えを捨てる（名簿を決めた後）。
pub fn forget() {
    *CACHE.hold() = None;
}

/// 共有の置き場（設定の filters_shared_dir、無ければ更新の置き場のアプリのフォルダ\shared）。
pub fn shared_dir(cfg: &Config) -> Option<PathBuf> {
    match cfg.str("filters_shared_dir") {
        s if !s.trim().is_empty() => Some(PathBuf::from(s.trim())),
        _ => crate::release::locate_source(&cfg.update_source()).ok().map(|(found, _)| {
            let name = &crate::brand::brand().name;
            let app =
                if found.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)) { found } else { found.join(name) };
            app.join("shared")
        }),
    }
}

/// 共有の名簿の開発者（`TTL` の間は覚えから）。
pub fn shared_developers(cfg: &Config) -> Vec<String> {
    {
        let c = CACHE.hold();
        if let Some((home, at, list)) = c.as_ref() {
            if *home == cfg.home && at.elapsed() < TTL {
                return list.clone();
            }
        }
    }
    let shared = shared_dir(cfg);
    let list = Roles { home: &cfg.home, shared: shared.as_deref() }.developers();
    *CACHE.hold() = Some((cfg.home.clone(), Instant::now(), list.clone()));
    list
}

/// だれか・開発者か（共有の名簿と設定の release_users を合わせて決める）。
pub fn who(cfg: &Config) -> Who {
    cfg.who_with(&shared_developers(cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(login: &str, developer: bool) -> Who {
        Who { login: login.into(), developer, ..Default::default() }
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dt-roles-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn only_developers_set_the_list_and_keep_themselves() {
        let d = tmp("set");
        let (home, shared) = (d.join("home"), d.join("shared"));
        let r = Roles { home: &home, shared: Some(&shared) };
        assert_eq!(r.developers(), Vec::<String>::new());
        assert!(r.set(&["b".into()], &who("x", false)).is_err(), "利用者は決められない");
        // 自分を外しても残す（先頭に足す）。空白・重なりは除く
        let v = r.set(&[" Sato ".into(), "sato".into(), "".into()], &who("dev", true)).unwrap();
        assert_eq!(names_of(&v), vec!["dev", "Sato"]);
        assert_eq!(v["setBy"], "dev");
        // 写しも置く: 共有に届かなくても同じ名簿
        let off = Roles { home: &home, shared: None };
        assert_eq!(off.developers(), vec!["dev", "Sato"]);
        assert_eq!(off.get()["copy"], true);
        assert!(off.set(&[], &who("dev", true)).is_err(), "届かなければ決められない");
        // 空にすると、設定の release_users だけで決まる
        assert_eq!(names_of(&r.set(&[], &who("dev", true)).unwrap()), Vec::<String>::new());
        // 共有の名簿のファイルが消えても、写しで決め続ける（全員が開発者に戻らない）
        r.set(&["Sato".into()], &who("dev", true)).unwrap();
        std::fs::remove_file(shared.join(FILE)).unwrap();
        for _ in 0..2 {
            let v = r.get();
            assert_eq!(names_of(&v), vec!["dev", "Sato"]);
            assert_eq!((&v["copy"], &v["lost"]), (&json!(true), &json!(true)));
        }
        // 決め直せば、共有にも置き直る
        r.set(&names_of(&r.get()), &who("dev", true)).unwrap();
        assert!(shared.join(FILE).exists());
        assert_eq!(r.get()["copy"], false);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn who_joins_the_shared_list_and_release_users() {
        let home = tmp("who");
        let cfg = |users: Value| Config::from_value(json!({"release_users": users}), &home);
        let login = cfg(json!([])).who().login;
        // 両方空: だれでも開発者
        assert!(cfg(json!([])).who_with(&[]).developer);
        // 共有の名簿にいれば開発者・いなければ利用者
        assert!(cfg(json!([])).who_with(&[login.to_uppercase()]).developer || login.is_empty());
        assert!(!cfg(json!([])).who_with(&["someone-else".into()]).developer);
        // 設定の release_users にいても開発者（合わせる）
        assert!(cfg(json!([login.clone()])).who_with(&["someone-else".into()]).developer || login.is_empty());
        assert_eq!(cfg(json!(["a"])).who_with(&["b".into(), "A".into()]).users, vec!["a", "b"]);
        let _ = std::fs::remove_dir_all(home);
    }
}
