//! 画面の問い合わせを答える係: 窓そのものが答えること（/__desktop/…: 終了・窓の情報・更新・配布・ショートカット）→ 中身（dt_core::app）。
//! 画面（dt_ui）は `Backend` を通して関数で直接呼ぶ（HTTP もポートも無い）。答えの形は版 4.14 までの WebView の画面と同じ。

use crate::updater::{self, Updater};
use crate::{exit_soon, lnk, log, relaunch};
use dt_core::app::{parse_query, App, Reply};
use dt_core::brand::brand;
use dt_core::config::Config;
use dt_core::install;
use dt_core::locate;
use dt_core::update::{self, Paths};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// ショートカットの名前とアイコン。
pub fn names() -> install::Names<'static> {
    let b = brand();
    install::Names { name: &b.name, exe: &b.exe, description: &b.subtitle, legacy: &b.legacy_names, icon: shortcut_icon().clone() }
}

const ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon.ico"));

/// ショートカットが指すアイコン: 作業場所の icon\<絵の指紋>.ico（絵が変わると場所も変わり、Windows が古い絵を出し続けない）。
fn shortcut_icon() -> &'static PathBuf {
    static I: OnceLock<PathBuf> = OnceLock::new();
    I.get_or_init(|| {
        let p = Paths::new(&locate::local_root());
        install::icon_file(&p, ICON).unwrap_or_else(|e| {
            log(&format!("SHORTCUT アイコンを書き出せません（exe の絵を使います）: {e}"));
            p.app().join(&brand().exe)
        })
    })
}

/// 画面が開けた（/__desktop/ready）ときにすること: 入れ替えた直後の印を消し、ショートカットを直し、古い写しを片付ける。
pub struct Ready {
    pub done: AtomicBool,
    pub installed: bool,
    pub paths: Paths,
}

impl Ready {
    fn mark(&self) {
        if self.done.swap(true, Ordering::SeqCst) || !self.installed {
            return;
        }
        update::confirm(&self.paths);
        let p = self.paths.clone();
        std::thread::spawn(move || {
            for f in install::maintain(&p, &lnk::places(), &lnk::pinned(), &lnk::OsLinks, &names()) {
                log(&format!("SHORTCUT {f}"));
            }
            if let Ok(me) = std::env::current_exe() {
                update::cleanup_copies(&p, &me);
            }
        });
    }
}

/// 窓の係（中身・更新の係・開けた印・窓の情報）。
pub struct Native {
    pub app: Arc<App>,
    pub upd: Arc<Updater>,
    pub ready: Arc<Ready>,
    pub info: Value,
}

/// ファイルをメモ帳で開く（hand）・置いてあるフォルダを開く。
fn open_for_user(p: &std::path::Path, hand: bool) -> Result<(), String> {
    let folder = p.parent().unwrap_or(p);
    let (exe, arg) = match (cfg!(windows), hand) {
        (true, true) => ("notepad.exe", p),
        (true, false) => ("explorer.exe", folder),
        (false, true) => ("xdg-open", p),
        (false, false) => ("xdg-open", folder),
    };
    std::process::Command::new(exe).arg(arg).spawn().map(|_| ()).map_err(|e| format!("{} を開けません: {e}", p.display()))
}

fn reply_of(r: Result<Value, (u16, String)>) -> Reply {
    match r {
        Ok(v) => Reply::json(&v),
        Err((status, e)) => Reply::error(status, &e),
    }
}

impl Native {
    /// 窓そのものが答える問い合わせ。窓の係でなければ None。
    fn desktop(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Option<Reply> {
        let upd = &self.upd;
        let settings = || updater::settings_of(&Config::load(None, &locate::local_root()));
        let arg = |k: &str| parse_query(query).into_iter().find(|(a, _)| a == k).map(|(_, v)| v).unwrap_or_default();
        let v: Value = serde_json::from_slice(body).unwrap_or_default();
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Some(match (method, path) {
            ("POST", "/__desktop/shutdown") => {
                exit_soon(0, "画面の終了");
                Reply::json(&json!({"ok": true}))
            }
            ("POST", "/__desktop/ready") => {
                self.ready.mark();
                Reply::json(&json!({"ok": true}))
            }
            ("GET", "/__desktop/info") => Reply::json(&self.info),
            ("GET", "/__desktop/update") => Reply::json(&upd.status()),
            // 読めなかった設定・残した壊れた物を開く（帯の「メモ帳で直す」「フォルダを開く」）
            ("POST", "/__desktop/look") => {
                let p = std::path::PathBuf::from(s("look"));
                let r = match dt_core::keep::look_ok(&p) {
                    None => Err("その場所は開けません".to_string()),
                    Some(hand) => open_for_user(&p, hand),
                };
                reply_of(r.map(|_| json!({"ok": true})).map_err(|e| (400, e)))
            }
            ("POST", "/__desktop/update/check") => {
                upd.wake();
                Reply::json(&json!({"ok": true}))
            }
            ("POST", "/__desktop/update/probe") => Reply::json(&Updater::probe(&s("value"))),
            ("POST", "/__desktop/update/apply") => {
                if upd.status()["state"] != "ready" || !upd.installed {
                    return Some(Reply::error(409, "開き直して入れ替える版がありません。"));
                }
                log(&format!("UPDATE 開き直して {} にします", upd.status()["ready"]));
                reply_of(relaunch(&upd.paths).map(|_| json!({"ok": true})).map_err(|e| (500, e)))
            }
            ("GET", "/__desktop/install") => {
                Reply::json(&install::status(&upd.paths, &lnk::places(), &lnk::OsLinks, &names(), upd.installed))
            }
            ("POST", "/__desktop/shortcut") => {
                let r = install::make(&upd.paths, &lnk::places(), &lnk::OsLinks, &names());
                match &r {
                    Ok(v) => log(&format!("SHORTCUT 作る: 作った {} / 作れない {}", v["made"], v["problems"])),
                    Err(e) => log(&format!("SHORTCUT 作れない: {e}")),
                }
                reply_of(r.map_err(|e| (400, e)))
            }
            ("POST", "/__desktop/shortcut/decline") => reply_of(install::decline(&upd.paths).map_err(|e| (500, e))),
            ("GET", "/__desktop/release") => Reply::json(&upd.release_view(&settings(), arg("cached") == "1")),
            ("GET", "/__desktop/release/progress") => Reply::json(&upd.place_progress()),
            ("POST", "/__desktop/release/place") => reply_of(upd.place(&settings(), &arg("name"), body).map(|r| {
                upd.wake();
                json!({"version": r["version"], "bytes": r["bytes"]})
            })),
            ("POST", "/__desktop/release/distribute") => reply_of(upd.distribute(&settings(), &s("version"))),
            ("POST", "/__desktop/release/recommend") => {
                reply_of(upd.set_recommended(&settings(), &s("version"), v["on"] == true, &s("note")))
            }
            ("POST", "/__desktop/release/remove") => reply_of(upd.remove(&settings(), &s("version"))),
            _ => return None,
        })
    }
}

impl dt_ui::Backend for Native {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        self.desktop(method, path, query, body)
            .or_else(|| self.app.handle(method, path, query, body))
            .unwrap_or_else(|| Reply::error(404, "ありません。"))
    }
}
