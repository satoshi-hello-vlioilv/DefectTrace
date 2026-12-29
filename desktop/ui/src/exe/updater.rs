//! 窓の更新の係（裏の糸と画面への答え）。取り込み・入れ替えの中身は dt_core::update、置き場の探し方は dt_core::release。
//!
//! - 確かめる: 画面が開いた直後・30 分ごと・画面の「確かめる」
//! - 置き場は設定（作業場所の config.json の update_source）。配る入口から入れた PC は、控えた入口の置き場も後ろの候補にする
//! - 配る版が決まっていればその版（前の版へ戻すときも）、決まっていなければいちばん新しい版を、使っている間に取り込む（決め方は update::pick）
//! - 置き場を控える（update::remember_source）。次の起動の最初に、画面を開く前にも確かめる（起動していない間に配った版を 1 回の起動で入れる）
//! - 画面: GET /__desktop/update（状態）・POST /__desktop/update/check・POST /__desktop/update/apply（開き直す）・
//!   POST /__desktop/update/probe（置き場の「確かめる」: この PC での見え方で置き場を探す）
//! - 配布の画面（GET /__desktop/release）は、置き場をたどった結果を覚える。cached=1 なら覚えた結果をすぐ返し（cachedAt つき）、
//!   画面は裏で cached なしを尋ねて確かめ直す（同期フォルダの置き場をたどるのは遅い）
//! - 置き場を変える操作（置く・配る・推奨・消す）は、答えに変えた後の画面（view）を付ける。画面はたどり直しを待たずに出せる

use dt_core::brand::brand;
use dt_core::distribute::{self, Who};
use dt_core::guard::{guard, rest, Hold};
use dt_core::release;
use dt_core::update::{self, Paths};
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// 確かめる間隔。
const EVERY: Duration = Duration::from_secs(30 * 60);

pub struct Updater {
    pub paths: Paths,
    /// この PC のアプリ（app）で動いているか。開発の作業ツリー・共有から動くときは取り込まない
    pub installed: bool,
    /// いま動いている中身の版
    pub current: String,
    state: Mutex<Map<String, Value>>,
    wake: (Mutex<bool>, Condvar),
    /// 確かめている最中か（取り込みまで）
    checking: AtomicBool,
    /// 置き場を変えている最中（版を置く・配る版を選ぶ・推奨・消す）の進み具合。1 台で同時にできるのは 1 つ
    changing: Mutex<Option<Value>>,
    known: Mutex<Known>,
}

/// 置き場の様子の覚え。
#[derive(Default)]
struct Known {
    /// この窓が置き場を変えた回数。たどっている間に増えたら、そのたどった答えは古い
    changes: u64,
    /// 配布の画面の答え（置き場の設定, 答え（me なし）, たどった時刻）
    view: Option<(String, Value, String)>,
}

/// たどり終えた置き場: 見つけた場所・この PC での見え方に合わせたか・中身。
type Seen = (std::path::PathBuf, bool, release::Scan);

/// 置き場の設定（参照先 update.source）に、配る入口から入れた PC が控えた置き場を後ろの候補として足す。
pub fn source_with_entry(paths: &Paths, source: &str) -> String {
    match distribute::remembered_entry(paths) {
        Some(dir) if !source.contains(&*dir.to_string_lossy()) => {
            if source.trim().is_empty() {
                dir.display().to_string()
            } else {
                format!("{source};{}", dir.display())
            }
        }
        _ => source.to_string(),
    }
}

/// 更新の置き場の設定と、だれか（Windows のログイン名・PC の名前・版を置いてよいか）。
/// 置いてよいのは、設定の release_users が空ならだれでも（置き場へ書ける人）、あればそこに名前がある人だけ。
pub fn settings_of(cfg: &dt_core::config::Config) -> Value {
    let w = dt_core::roles::who(cfg);
    json!({"source": cfg.update_source(), "who": {"login": w.login, "pc": w.pc, "canRelease": w.developer, "users": w.users}})
}

fn who_of(settings: &Value) -> Who {
    Who { login: settings["who"]["login"].as_str().unwrap_or("").into(), pc: settings["who"]["pc"].as_str().unwrap_or("").into() }
}

impl Updater {
    pub fn new(paths: Paths, installed: bool, current: String, notes: Vec<String>) -> Arc<Updater> {
        let mut st = Map::new();
        st.insert("state".into(), json!(if installed { "idle" } else { "off" }));
        st.insert("current".into(), json!(current));
        st.insert("notes".into(), json!(notes));
        if !installed {
            st.insert("detail".into(), json!("この PC のアプリ（作業場所の app）で動いていないので、更新は取り込みません"));
        }
        Arc::new(Updater {
            paths,
            installed,
            current,
            state: Mutex::new(st),
            wake: (Mutex::new(false), Condvar::new()),
            checking: AtomicBool::new(installed),
            changing: Mutex::new(None),
            known: Mutex::default(),
        })
    }

    /// 画面へ（GET /__desktop/update）。
    pub fn status(&self) -> Value {
        let mut s = self.state.hold().clone();
        // 確かめ・取り込みの途中か、これから始める所か（済むまで、画面は短い間隔で尋ね直す）
        let busy = self.installed && (self.checking.load(SeqCst) || *self.wake.0.hold());
        s.insert("busy".into(), json!(busy));
        s.insert("failed".into(), json!(update::failed_versions(&self.paths)));
        Value::Object(s)
    }

    fn set(&self, pairs: Value) {
        let mut s = self.state.hold();
        for k in ["ready", "direction", "detail", "problem"] {
            s.remove(k);
        }
        if let Value::Object(m) = pairs {
            s.extend(m);
        }
    }

    /// すぐ確かめる（画面の「確かめる」・置き場の保存）。
    pub fn wake(&self) {
        *self.wake.0.hold() = true;
        self.wake.1.notify_all();
    }

    /// 裏の糸: 確かめて、間隔を空けて繰り返す。ask は置き場の設定（config.json）を読み直す。
    pub fn run(self: &Arc<Self>, ask: impl Fn() -> Result<Value, String> + Send + 'static, log: fn(&str)) {
        if !self.installed {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || loop {
            if let Err(e) = guard("更新の確かめ", || me.check(&ask, log)) {
                me.set(json!({"state": "error", "problem": e}));
            }
            me.checking.store(false, SeqCst);
            let (m, cv) = (&me.wake.0, &me.wake.1);
            let g = m.hold();
            let (mut g, _) = rest(cv.wait_timeout_while(g, EVERY, |w| !*w));
            me.checking.store(true, SeqCst);
            *g = false;
        });
    }

    /// 1 回確かめる（取り込みまで）。
    pub fn check(&self, ask: &dyn Fn() -> Result<Value, String>, log: fn(&str)) {
        let b = brand();
        // 取り込み済みの版は、違うと分かるまで出したままにする（確かめるたびに「更新」のボタンが消えないように）
        if self.state.hold()["state"] != "ready" {
            self.set(json!({"state": "checking"}));
        }
        let settings = match ask() {
            Ok(v) => v,
            Err(e) => return self.set(json!({"state": "error", "problem": format!("更新の置き場の設定を読めません: {e}")})),
        };
        let source = source_with_entry(&self.paths, settings["source"].as_str().unwrap_or(""));
        let checked = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        {
            let mut s = self.state.hold();
            s.insert("source".into(), json!(source));
            s.insert("checkedAt".into(), json!(checked));
        }
        // 起動の最初（中身を起こす前）にも同じ置き場を確かめられるよう、控える（update::launch_check）
        update::remember_source(&self.paths, &source);
        if source.trim().is_empty() {
            let _ = std::fs::remove_file(self.paths.want());
            return self.set(json!({"state": "off"}));
        }
        let (_, _, scan) = match self.survey(&source) {
            Ok(seen) => seen,
            Err(e) => return self.set(json!({"state": "error", "problem": e})),
        };
        let (target, direction) = match update::pick(&scan, &update::failed_versions(&self.paths), &self.current) {
            update::Pick::Take(t, d) => (t, d),
            update::Pick::Stay(why) => {
                // いまの版が最新なら、取り込みかけの別の版は捨てる（配る版が戻された等）
                if why.is_none() && update::staged(&self.paths).is_some() {
                    let _ = std::fs::remove_dir_all(self.paths.stage());
                    let _ = std::fs::remove_file(self.paths.stage_record());
                }
                return self.set(match why {
                    Some(w) => json!({"state": "latest", "detail": w}),
                    None => json!({"state": "latest"}),
                });
            }
        };
        if update::staged(&self.paths).is_some_and(|s| s["version"] == json!(target.version)) {
            return self.set(json!({"state": "ready", "ready": target.version, "direction": direction}));
        }
        self.set(json!({"state": "staging", "detail": target.version}));
        let progress = |_t: &str| {};
        match update::stage_release(&self.paths, target, &b.app_id, &progress) {
            Ok(_) => {
                log(&format!("UPDATE 版 {} を取り込みました（{}）", target.version, target.zip_path().display()));
                self.set(json!({"state": "ready", "ready": target.version, "direction": direction}));
            }
            Err(e) => {
                log(&format!("UPDATE 版 {} を取り込めません: {e}", target.version));
                self.set(json!({"state": "error", "problem": format!("版 {} を取り込めません: {e}", target.version)}));
            }
        }
    }

    /// 置き場をたどり、様子を覚える。たどっている間にこの窓が置き場を変えたら、その答えは古いので、たどり直す。
    fn survey(&self, source: &str) -> Result<Seen, String> {
        loop {
            let turn = self.known.hold().changes;
            let seen = release::locate_source(source).map(|(found, adjusted)| {
                let scan = release::scan(&found, &brand().app_id);
                (found, adjusted, scan)
            });
            let mut known = self.known.hold();
            if known.changes == turn {
                self.remember(&mut known, source, &seen);
                return seen;
            }
        }
    }

    /// 置き場の様子を覚える（配布の画面の答え・見出しの配る版・使用状況の数え方の、どれも同じ様子から出す）。
    fn remember(&self, known: &mut Known, source: &str, seen: &Result<Seen, String>) {
        let view = match seen {
            Ok((found, adjusted, scan)) => {
                update::remember_distributed(&self.paths, scan);
                let mut s = self.state.hold();
                s.insert("found".into(), json!(found.display().to_string()));
                s.insert("adjusted".into(), json!(adjusted));
                s.insert("distributed".into(), scan.distribute.as_ref().map(|d| d.raw.clone()).unwrap_or(Value::Null));
                distribute::view_of(scan, found, *adjusted, source, &brand().name, Value::Null)
            }
            Err(e) => json!({"reachable": false, "why": e, "folder": source, "found": null, "versions": []}),
        };
        let at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        known.view = Some((source.to_string(), view, at));
    }

    /// 配布の画面（GET /__desktop/release）。settings は置き場と、だれか（settings_of）。
    /// cached: 覚えた答えがあればそれを返す（無ければたどる）。
    pub fn release_view(&self, settings: &Value, cached: bool) -> Value {
        let source = self.source_of(settings);
        let known = |cached: bool| {
            let k = self.known.hold();
            let (_, v, at) = k.view.as_ref().filter(|(src, ..)| *src == source)?;
            Some(self.with_me(v.clone(), settings, at, cached))
        };
        if let Some(v) = cached.then(|| known(true)).flatten() {
            return v;
        }
        let _ = self.survey(&source); // 届かないことも、様子として覚える
        known(false).unwrap_or_default()
    }

    fn source_of(&self, settings: &Value) -> String {
        source_with_entry(&self.paths, settings["source"].as_str().unwrap_or(""))
    }

    /// 配布の画面の答えに、だれか（me）と、いつたどった物かを入れる。
    fn with_me(&self, mut v: Value, settings: &Value, at: &str, cached: bool) -> Value {
        let who = &settings["who"];
        v["me"] = json!({"canRelease": who["canRelease"] == true, "users": who["users"], "login": who["login"], "pc": who["pc"],
                         "current": self.current});
        v["cached"] = json!(cached);
        v["checkedAt"] = json!(at);
        v
    }

    /// 置き場を変えている最中の進み具合（GET /__desktop/release/progress）。
    pub fn change_progress(&self) -> Value {
        self.changing.hold().clone().unwrap_or_else(|| json!({"state": "idle"}))
    }

    /// 置き場を変える（開発者だけ・1 度に 1 つ）。答えの view は、変えた後の配布の画面（もう一度たどらずに出せる）。
    /// can は断るときの言葉（「版を置ける」など）。
    fn change(
        &self,
        settings: &Value,
        can: &str,
        f: impl FnOnce(&std::path::Path, distribute::Progress) -> Result<distribute::Changed, String>,
    ) -> Result<Value, (u16, String)> {
        if settings["who"]["canRelease"] != true {
            return Err((403, format!("{can}のは、開発者（設定の窓の「権限」の頁で決めた人）だけです。")));
        }
        let t0 = std::time::Instant::now();
        let progress = |stage: &str, done: u64, total: u64| json!({"state": "running", "stage": stage, "done": done, "total": total, "elapsed": t0.elapsed().as_secs_f64()});
        {
            let mut g = self.changing.hold();
            if g.as_ref().is_some_and(|v| v["state"] == "running") {
                return Err((409, "置き場への前の操作がまだ終わっていません。終わってからもう一度押してください。".into()));
            }
            *g = Some(progress("check", 0, 0));
        }
        let source = self.source_of(settings);
        let result = guard("置き場の操作", || {
            let (found, adjusted) = release::locate_source(&source)?;
            let done = f(&found, &|stage, done, total| *self.changing.hold() = Some(progress(stage, done, total)))?;
            let mut known = self.known.hold();
            known.changes += 1;
            self.remember(&mut known, &source, &Ok((found, adjusted, done.scan)));
            Ok(done.reply)
        })
        .and_then(|r| r);
        let state = if result.is_ok() { "done" } else { "failed" };
        *self.changing.hold() = Some(json!({"state": state, "elapsed": t0.elapsed().as_secs_f64()}));
        let mut reply = result.map_err(|e| (400, e))?;
        self.wake();
        reply["view"] = self.release_view(settings, true);
        Ok(reply)
    }

    /// 画面から選んだ ZIP（読み終えたバイト列）を置き場に置く（POST /__desktop/release/place）。→ Ok(release.json) か (状態, 理由)
    pub fn place(&self, settings: &Value, file_name: &str, body: &[u8]) -> Result<Value, (u16, String)> {
        self.change(settings, "版を置ける", |found, progress| {
            let dl = self.paths.work().join(format!("place-{}.zip", std::process::id()));
            std::fs::create_dir_all(self.paths.work()).map_err(|e| e.to_string())?;
            std::fs::write(&dl, body).map_err(|e| format!("受け取った ZIP を書けません: {e}"))?;
            let done = distribute::place(&self.paths, found, &dl, file_name, &brand().app_id, &who_of(settings), progress);
            let _ = std::fs::remove_file(&dl);
            done
        })
    }

    /// 配る版を決める（POST /__desktop/release/distribute）。
    pub fn distribute(&self, settings: &Value, version: &str) -> Result<Value, (u16, String)> {
        self.change(settings, "配る版を決められる", |found, progress| {
            distribute::set_distributed(found, version, &brand().app_id, &who_of(settings), progress)
        })
    }

    /// 推奨アップデートの札を付ける・外す（POST /__desktop/release/recommend {version, on, note}）
    pub fn set_recommended(&self, settings: &Value, version: &str, on: bool, note: &str) -> Result<Value, (u16, String)> {
        self.change(settings, "推奨の札を付けられる", |found, _| {
            distribute::set_recommended(found, &brand().app_id, version, on, note, &who_of(settings))
        })
    }

    /// 置いた版を消す（POST /__desktop/release/remove）。配っている版は消さない。
    pub fn remove(&self, settings: &Value, version: &str) -> Result<Value, (u16, String)> {
        self.change(settings, "版を消せる", |found, _| distribute::remove_version(found, version, &brand().app_id))
    }

    /// 参照先の「確かめる」（この PC での見え方で探し、見つけた版を言う）。
    pub fn probe(value: &str) -> Value {
        let b = brand();
        let (found, adjusted) = match release::locate_source(value) {
            Ok(f) => f,
            Err(e) => return json!({"ok": false, "message": e}),
        };
        let scan = release::scan(&found, &b.app_id);
        let vers: Vec<String> = scan.by_version().iter().map(|r| r.version.clone()).collect();
        let adj = if adjusted { "（この PC での見え方に合わせて探しました）" } else { "" };
        let dist = scan.distribute.as_ref().map(|d| format!("・配る版 {}", d.version)).unwrap_or_default();
        let problems = if scan.problems.is_empty() { String::new() } else { format!("。読めない物: {}", scan.problems.join("・")) };
        if vers.is_empty() {
            return json!({"ok": true, "message": format!("置き場 {}{adj} に届きました。このアプリの版はまだ置いてありません{problems}", found.display())});
        }
        json!({"ok": true, "message": format!("置き場 {}{adj} に届きました。版 {} 個（いちばん新しい版 {}）{dist}{problems}",
            found.display(), vers.len(), vers[0])})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 置き場に版を 1 つ置く（release.json だけ。配布の画面は中身の ZIP を開かない）
    fn put(dir: &std::path::Path, version: &str) {
        let d = dir.join("App").join(version);
        std::fs::create_dir_all(&d).unwrap();
        let rel = json!({"schema": 1, "app_id": brand().app_id, "name": "App", "version": version, "zip": format!("App-{version}.zip"),
                         "sha256": "a".repeat(64), "exe": "App.exe", "bytes": 10});
        std::fs::write(d.join(release::MARKER), serde_json::to_vec(&rel).unwrap()).unwrap();
    }

    #[test]
    fn release_view_answers_from_memory_when_asked_and_rescans_otherwise() {
        let d = std::env::temp_dir().join(format!("da-updater-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let rels = d.join("Releases");
        put(&rels, "3.1.0");
        let upd = Updater::new(Paths::new(&d.join("local")), false, "3.1.0".into(), vec![]);
        let settings = json!({"source": rels.display().to_string(), "who": {"canRelease": true, "login": "u", "pc": "PC"}});
        let n = |v: &Value| v["versions"].as_array().map(Vec::len).unwrap_or(0);

        let first = upd.release_view(&settings, true);
        assert_eq!((n(&first), first["cached"].as_bool()), (1, Some(false)), "覚えが無ければたどる: {first}");
        assert_eq!(first["me"]["canRelease"], true, "だれか（me）は毎回入れる");
        put(&rels, "3.2.0");
        let mem = upd.release_view(&settings, true);
        assert_eq!((n(&mem), mem["cached"].as_bool()), (1, Some(true)), "cached=1 は覚えた答え（置き場をたどらない）");
        assert_eq!(mem["checkedAt"], first["checkedAt"], "いつたどった答えかを言う");
        let fresh = upd.release_view(&settings, false);
        assert_eq!((n(&fresh), fresh["cached"].as_bool()), (2, Some(false)), "cached なしはたどり直す");
        assert_eq!(n(&upd.release_view(&settings, true)), 2, "たどり直した答えを覚える");
        let other = json!({"source": d.join("無い").display().to_string(), "who": {}});
        let v = upd.release_view(&other, true);
        assert_eq!((v["reachable"].as_bool(), v["cached"].as_bool()), (Some(false), Some(false)), "置き場が変われば覚えは使わない: {v}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 置き場を変えたら、答えにも・覚えにも・見出しにも、すぐ変えた後の様子が出る。たどっている途中だった古い答えには戻らない。
    #[test]
    fn a_change_shows_at_once_and_an_older_look_never_wins() {
        let d = std::env::temp_dir().join(format!("da-updater-change-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let rels = d.join("Releases");
        put(&rels, "3.1.0");
        put(&rels, "3.2.0");
        let upd = Updater::new(Paths::new(&d.join("local")), true, "3.1.0".into(), vec![]);
        let settings = json!({"source": rels.display().to_string(), "who": {"canRelease": true, "login": "u", "pc": "PC"}});
        let nobody = json!({"source": rels.display().to_string(), "who": {"canRelease": false}});
        assert_eq!(upd.remove(&nobody, "3.1.0").unwrap_err().0, 403, "開発者でなければ断る");
        upd.release_view(&settings, false);
        let source = upd.source_of(&settings);
        let old = upd.known.hold().changes;
        let r = upd.remove(&settings, "3.1.0").unwrap();
        let list = |v: &Value| v["versions"].as_array().unwrap().iter().map(|x| x["version"].clone()).collect::<Vec<_>>();
        assert_eq!(list(&r["view"]), ["3.2.0"], "答えに、変えた後の一覧が付く");
        assert_eq!(r["view"]["me"]["canRelease"], true);
        assert_eq!(list(&upd.release_view(&settings, true)), ["3.2.0"], "覚えた答えも変えた後の物");
        assert_ne!(upd.known.hold().changes, old, "変える前からたどっていた答えは、番号が違うので捨てる");
        assert_eq!(upd.survey(&source).unwrap().2.versions.len(), 1);
        assert_eq!(upd.status()["busy"], true, "この PC の確かめが、これから始まる");
        assert!(upd.remove(&settings, "9.9.9").is_err());
        assert_eq!(upd.change_progress()["state"], "failed", "失敗しても、次の操作を塞がない");
        assert!(upd.remove(&settings, "3.2.0").is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }
}
