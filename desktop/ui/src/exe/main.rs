//! DefectTrace（検査計画像ビュワー）の窓（GPUI）。設計は program/docs/DESKTOP.md。
//!
//! 役割の分け方:
//!   - この exe: 窓・起動と終了・1 つだけ起動・更新と配布（この下）、画面（dt_ui。GPUI で描く）、中身（dt_core: 検査データ・画像・解析）
//!   - program フォルダ: 配る設定の既定（config）・名前と版（app/brand.json・version.json）・配る形の目印（app/static/index.html）
//!
//! 版 4.14 までは画面を WebView2（program/app/static の HTML・JS・CSS）で描いていた。版 5 から画面も exe の中（Rust）にある。
//! Python も Flask も WebView も要らない。ポートも開かない。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod lnk;
mod native;
mod proc;
mod selftest;
mod single;
mod updater;

use dt_core::app::App;
use dt_core::brand::brand;
use dt_core::config::Config;
use dt_core::guard::Hold;
use dt_core::locate;
use dt_core::lotdsp::LotDsp;
use dt_core::update::{self, Paths};
use dt_ui::views::splash::{Splash, SplashShared, SplashState};
use gpui::{prelude::*, px, size, App as Gx, AsyncApp, Bounds, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions};
use native::{Native, Ready};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use updater::Updater;

/// 終了を決めてから閉じるまで（答えが画面へ届いてから閉じる）。
const QUIT_DELAY: Duration = Duration::from_millis(150);
/// 終わるとき、ロット検索のブラウザを閉じ終えるまで待つ上限（1 つだけ起動の印は先に手放すので、待つ間も次の窓を開ける）。
const BROWSER_LIMIT: Duration = Duration::from_secs(10);
/// 入れ替えた直後の版で、画面が「開けた」（/__desktop/ready）と言うまで待つ長さ。過ぎたら前の版へ戻して開き直す。
const READY_LIMIT: Duration = Duration::from_secs(30);
/// 前の窓から渡されて開いたとき、前の窓が印を手放すのを待つ長さ。
const HANDED_PATIENCE: Duration = Duration::from_secs(15);
/// 窓の見回り（起動画面の描き直し・中身の係ができたか・2 つ目の窓の頼み）の間。
const TICK: Duration = Duration::from_millis(100);
/// 起動画面のアイコン（作るとき build.rs が xtask/src/icon.rs で描く）。
const ICON_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon.png"));

fn selftest_on() -> bool {
    std::env::var_os("DT_SELFTEST").is_some()
}

/// 窓の記録（作業場所の logs/desktop.log）。
pub(crate) fn log(line: &str) {
    let dir = locate::local_root().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    // 記録が 5MB を超えたら 1 つ前へ回す（溜め続けない）
    dt_core::housekeep::rotate_log(&dir.join("desktop.log"), 5 << 20);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("desktop.log")) {
        let t = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "{t} {line}");
    }
}

/// 中身の係のロット検索（終わるときに、使い回しているブラウザを閉じるため）。
static LOTDSP: OnceLock<Arc<LotDsp>> = OnceLock::new();

/// ロット検索のブラウザを閉じる（ログインの情報が入りうる一時プロファイルを、終わった後に残さない）。どの終わり方でも最後に呼ぶ。
fn close_browser() {
    if LOTDSP.get().is_some_and(|l| !l.shutdown(BROWSER_LIMIT)) {
        log(&format!("EXIT ロット検索のブラウザが {} 秒で閉じ終わらないので、待たずに終わります", BROWSER_LIMIT.as_secs()));
    }
}

/// 少し待ってから窓を閉じて終わる（裏の糸のどこからでも。答えが画面へ届いてから閉じる）。
pub(crate) fn exit_soon(code: i32, why: &str) {
    let why = why.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_DELAY);
        single::release();
        log(&format!("EXIT {why}"));
        close_browser();
        std::process::exit(code);
    });
}

/// 入口（この PC の app の exe）で開き直して、この窓を閉じる。
pub(crate) fn relaunch(paths: &Paths) -> Result<(), String> {
    spawn_entry(paths)?;
    exit_soon(0, "開き直す（入口へ渡した）");
    Ok(())
}

fn spawn_entry(paths: &Paths) -> Result<(), String> {
    let entry = paths.app().join(&brand().exe);
    std::process::Command::new(&entry)
        .args(["--wait-pid", &std::process::id().to_string()])
        .current_dir(paths.app())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("この PC のアプリを開けません（{}）: {e}", entry.display()))
}

/// 起動画面へ伝える口（裏の糸から書き、窓の見回りが描き直す）。止まったら自己診断の結果も書いて終わる。
#[derive(Clone)]
struct Boot(SplashShared);

impl Boot {
    fn step(&self, id: &str, state: &'static str, detail: &str) {
        self.0.hold().step(id, state, detail);
    }
    fn version(&self, v: &str) {
        self.0.hold().set_version(v);
    }
    fn fail(&self, title: &str, detail: &str) {
        log(&format!("FAIL {title}: {}", detail.replace('\n', " / ")));
        self.0.hold().fail(title, detail);
        selftest::finish(&json!({"ok": false, "error": format!("{title}: {detail}")}));
    }
}

/// 起動の最初に置き場を確かめるとき、置き場に届くのを待つ長さ（過ぎたら待たずに開き、裏の確かめに任せる）。
const LAUNCH_CHECK_WAIT: Duration = Duration::from_secs(8);

fn launch_update(boot: &Boot, paths: &Paths, notes: &mut Vec<String>) {
    let source = updater::source_with_entry(paths, &update::remembered_source(paths).unwrap_or_default());
    if source.trim().is_empty() {
        return;
    }
    let current = update::program_version(&paths.app().join("program")).unwrap_or_default();
    boot.step("update", "now", "新しい版が配られていないか確かめています…");
    let progress = |t: &str| boot.step("update", "now", &format!("{t}…"));
    match update::launch_check(paths, &source, &brand().app_id, &current, LAUNCH_CHECK_WAIT, &progress) {
        update::Launch::Staged(v) => log(&format!("UPDATE 起動の最初に版 {v} を取り込みました")),
        update::Launch::Nothing(why) => log(&format!("UPDATE 起動の最初の確かめ: {why}")),
        update::Launch::Slow => log(&format!("UPDATE 置き場に {} 秒で届かないので、裏で確かめます", LAUNCH_CHECK_WAIT.as_secs())),
        update::Launch::Failed(e) => {
            log(&format!("UPDATE 起動の最初の確かめ: {e}"));
            notes.push(format!("{e}（使っている間に、もう一度試します）"));
        }
    }
}

/// 窓の中で（起動画面に段を出しながら）する、この PC へ写す仕事。
#[derive(Debug)]
enum Job {
    /// 共有・BOX・展開したフォルダの配る形をこの PC の app へ写す
    Localize(PathBuf),
    /// 配る入口（置き場のアプリのフォルダ）から、配る版を取り込んで app に据える
    Entry(PathBuf),
}

fn job() -> &'static OnceLock<Job> {
    static J: OnceLock<Job> = OnceLock::new();
    &J
}

/// 写す・取り込む。済めば入口を開いて窓を閉じ true。
fn run_job(boot: &Boot, job: &Job) -> bool {
    let b = brand();
    let paths = Paths::new(&locate::local_root());
    let result = match job {
        Job::Localize(dist) => {
            let version = update::validate_dist(dist, &b.exe, &b.app_id, None).unwrap_or_default();
            if !update::should_localize(&paths, &version) {
                Ok(format!("この PC のアプリ（{}）で開きます", paths.app().display()))
            } else {
                boot.step("program", "now", &format!("この PC へ写しています（{} → {}）…", dist.display(), paths.app().display()));
                update::localize(&paths, dist, &b.exe, &b.app_id).map(|v| {
                    log(&format!("INSTALL {} からこの PC へ写しました（版 {v}）", dist.display()));
                    format!("版 {v} をこの PC へ写しました")
                })
            }
        }
        Job::Entry(folder) => {
            boot.step("program", "now", &format!("配る版を確かめています（{}）…", folder.display()));
            dt_core::distribute::install_from_entry(&paths, folder, &b.app_id, &|t| boot.step("program", "now", t)).map(|v| {
                log(&format!("INSTALL 配る入口（{}）から版 {v} をこの PC へ据えました", folder.display()));
                format!("配る版 {v} をこの PC へ写しました")
            })
        }
    };
    match result {
        Ok(text) => {
            boot.step("program", "ok", &text);
            boot.step("open", "now", "この PC のアプリで開いています…");
            match spawn_entry(&paths) {
                Ok(()) => exit_soon(0, "この PC のアプリへ渡した"),
                Err(e) => boot.fail("この PC のアプリを開けません", &e),
            }
            true
        }
        Err(e) if matches!(job, Job::Localize(_)) => {
            log(&format!("INSTALL この PC へ写せないので、共有のまま開きます: {e}"));
            false
        }
        Err(e) => {
            boot.fail("配る版を取り込めません", &e);
            true
        }
    }
}

/// 画面の覚え（列の幅・配置・ロット表の表示列 など）の置き場。
fn prefs_path() -> PathBuf {
    locate::local_root().join("ui-prefs.json")
}

/// 版 4.x（WebView2）の画面が覚えていた物を、初めての起動で 1 回だけ引き継ぐ（ロット表の自作の列・式・表示ルールを失わない）。
fn adopt_legacy_prefs() {
    let path = prefs_path();
    if path.exists() {
        return;
    }
    let Some(lad) = std::env::var_os("LOCALAPPDATA") else { return };
    for dir in dt_core::webstore::leveldb_dirs(Path::new(&lad)) {
        let n = dt_ui::prefs::Prefs::adopt_legacy(&path, dt_core::webstore::local_storage(&dir, dt_core::webstore::ORIGIN));
        if n > 0 {
            log(&format!("START 版 4.x の画面の覚えを {n} 件引き継ぎました（{}）", dir.display()));
            return;
        }
    }
}

/// 開ける用意: 中身の係と、窓の初めの答え（画面を出す前に尋ねておく）。
type Opened = (Arc<Native>, dt_ui::Answers);

/// 起動の仕事（裏の糸で。窓は先に起動画面を出しておく）。中身の係ができたら slot に置く（窓の見回りが画面に差し替える）。
fn start(boot: Boot, slot: Arc<OnceLock<Opened>>) {
    if let Some(j) = job().get() {
        if run_job(&boot, j) {
            return;
        }
    }
    let program = match locate::program_dir() {
        Ok(p) => p,
        Err(e) => return boot.fail("アプリの中身が見つかりません", &e),
    };
    boot.step("program", "ok", &program.display().to_string());
    let paths = Paths::new(&locate::local_root());
    let installed = update::same_dir(&program, &paths.app().join("program"));
    let mut notes = vec![];
    let mut applied = false;
    if installed {
        launch_update(&boot, &paths, &mut notes);
        match update::apply_staged(&paths, &brand().exe) {
            Ok(Some(a)) => {
                applied = true;
                log(&format!("UPDATE {} → {} に入れ替えました", a.from, a.to));
                boot.step("update", "ok", &format!("版 {} → {} に入れ替えました", a.from, a.to));
                if a.exe_changed {
                    boot.step("open", "now", "窓も新しくなったので、開き直しています…");
                    if relaunch(&paths).is_ok() {
                        return;
                    }
                }
            }
            Ok(None) => applied = paths.applied().is_file(),
            Err(e) => {
                log(&format!("UPDATE 入れ替えられません: {e}"));
                notes.push(format!("新しい版に入れ替えられませんでした（次に開いたときにもう一度試します）: {e}"));
            }
        }
    }
    // 画面が開ける版か（配る形の目印）。入れ替えた直後の版が開けないと分かったら、待たずに前の版へ戻して開き直す
    if let Err(e) = screen_mark(&program) {
        if installed && applied {
            if let Some(back) = update::revert(&paths) {
                log(&format!("UPDATE 版 {} の画面が開けないので {} に戻しました: {e}", back.from, back.to));
                boot.step("open", "warn", &format!("版 {} の画面が開けないので、{} に戻して開き直しています…", back.from, back.to));
                if relaunch(&paths).is_ok() {
                    return;
                }
            }
        }
        return boot.fail("画面を開けません", &e);
    }
    let version = update::program_version(&program).unwrap_or_else(|| "?".into());
    boot.version(&version);
    boot.step("update", "ok", if installed { "この PC のアプリ" } else { "この PC へ写さずに開いています（開発の形）" });
    let t0 = Instant::now();
    let cfg = Config::load(Some(&program.join("config").join("config.json")), &locate::local_root());
    let dt = App::new(cfg, Some(program.clone()));
    // 作業場所の片付け（縮小画像の置き場を量と日数で。起動の 1 分後と 1 時間ごと）
    dt.start_housekeeping();
    let upd = Updater::new(paths.clone(), installed, version.clone(), notes);
    let ready = Arc::new(Ready { done: AtomicBool::new(false), installed, paths: paths.clone() });
    let info = json!({
        "shell": "gpui", "app_id": brand().app_id, "name": brand().name, "shell_version": env!("CARGO_PKG_VERSION"), "commit": env!("DT_BUILD_COMMIT"),
        "version": version, "program": program, "local_root": locate::local_root(), "exe": std::env::current_exe().unwrap_or_default(),
        "installed": installed, "app": paths.app(), "workers": dt.cfg.workers(),
        "testLinks": std::env::var_os("DT_LINK_DIRS").is_some(),
    });
    adopt_legacy_prefs();
    let _ = LOTDSP.set(dt.lotdsp.clone());
    let native = Arc::new(Native { app: dt, upd: upd.clone(), ready: ready.clone(), info });
    let first = dt_ui::Answers::ask(&dt_ui::Api(native.clone()));
    let _ = slot.set((native, first));
    // 入れ替えた直後の版: 画面が開けたと言わなければ、前の版へ戻して開き直す
    if installed && applied {
        let (paths2, ready2) = (paths.clone(), ready.clone());
        std::thread::spawn(move || {
            let end = Instant::now() + READY_LIMIT;
            while Instant::now() < end && !ready2.done.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
            }
            if ready2.done.load(Ordering::SeqCst) {
                return;
            }
            if let Some(back) = update::revert(&paths2) {
                log(&format!("UPDATE 版 {} の画面が {} 秒で開けないので {} に戻しました", back.from, READY_LIMIT.as_secs(), back.to));
                let _ = relaunch(&paths2);
            }
        });
    }
    let cfg_path = locate::local_root();
    upd.run(move || Ok(updater::settings_of(&Config::load(None, &cfg_path))), log);
    log(&format!("READY version={version} program={} elapsed_ms={}", program.display(), t0.elapsed().as_millis()));
    boot.step("open", "now", "画面を開いています…");
}

/// 配る形の目印（program\app\static\index.html）が、この画面の物か。版 4.x の窓はこのファイルで配る形を見分ける（update.rs の MARK）ので、
/// 版 5 からも置き続ける。中身は「画面は exe の中にある」という印（`dt-screen`）。印の無い物は、画面の部品が欠けた版として開かない。
fn screen_mark(program: &Path) -> Result<(), String> {
    let p = program.join("app").join("static").join("index.html");
    let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    if text.contains("dt-screen") {
        Ok(())
    } else {
        Err(format!("配る形の目印が、この窓の物ではありません（{}）", p.display()))
    }
}

fn arg_u32(name: &str) -> Option<u32> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok())
}

/// 開発の作業ツリー（program の隣に .git）・引き継がない指定（--here・DT_NO_HANDOFF）。この PC へ写さず、そのまま動く。
fn dev_mode() -> bool {
    std::env::args().any(|a| a == "--here")
        || std::env::var_os("DT_NO_HANDOFF").is_some()
        || locate::program_dir().is_ok_and(|p| p.parent().is_some_and(|r| r.join(".git").exists()))
}

/// 起動のはじめ（窓を作る前）: 入口なら版ごとの写しへ渡す。共有などの配る形・配る入口は、窓の中で写す仕事を決める。→ 渡したら true
fn hand_off() -> bool {
    if let Some(pid) = arg_u32("--wait-pid") {
        if !proc::wait_gone(pid, Duration::from_secs(30)) {
            log(&format!("START 前の窓（{pid}）が 30 秒で終わらないので、待たずに開きます"));
        }
    }
    let Ok(me) = std::env::current_exe() else { return false };
    let b = brand();
    let paths = Paths::new(&locate::local_root());
    if !dev_mode() {
        if let Some(folder) = dt_core::distribute::entry_folder(&me, &b.app_id) {
            let _ = job().set(Job::Entry(folder));
            return false;
        }
    }
    let pid = std::process::id().to_string();
    match update::plan(&paths, &me, &b.exe, dev_mode()) {
        update::Step::Stay => false,
        update::Step::Handoff => match update::copy_for_run(&paths, &me) {
            Ok(copy) => {
                let program = paths.app().join("program").display().to_string();
                std::process::Command::new(&copy)
                    .args(["--program".to_string(), program, "--wait-pid".into(), pid])
                    .current_dir(copy.parent().unwrap_or(Path::new(".")))
                    .spawn()
                    .is_ok()
            }
            Err(e) => {
                log(&format!("START 版ごとの写しを作れないので、入口のまま開きます: {e}"));
                false
            }
        },
        update::Step::Localize(dist) => {
            let _ = job().set(Job::Localize(dist));
            false
        }
    }
}

/// 窓の見回り: 起動画面を描き直し、中身の係ができたら画面へ差し替え、2 つ目の窓に頼まれたら前に出る。
async fn watch(win: WindowHandle<Splash>, slot: Arc<OnceLock<Opened>>, cx: &mut AsyncApp) {
    let any = win.into();
    let mut shown = false;
    loop {
        cx.background_executor().timer(TICK).await;
        let woken = single::woken();
        let next = (!shown).then(|| slot.get().cloned()).flatten();
        let r = cx.update_window(any, |_, window, cx| {
            if woken {
                window.activate_window();
            }
            if let Some((native, first)) = next.clone() {
                dt_ui::connect(cx, native.clone(), Some(prefs_path()), first);
                dt_ui::show_main(window, cx);
                if selftest_on() {
                    selftest::start(native, window, cx);
                }
            } else if !shown {
                window.refresh();
            }
        });
        if r.is_err() {
            break; // 窓が閉じた
        }
        shown |= next.is_some();
    }
}

fn main() {
    dt_core::guard::install_hook(log);
    if hand_off() {
        return;
    }
    let root = locate::local_root();
    // 前の窓から渡されて開いた（更新・開き直し・この PC へ写した後）なら、前の窓が終わりきるまで少し待って握る
    let handed = arg_u32("--wait-pid").is_some();
    let t0 = Instant::now();
    match single::acquire_within(&root, if handed { HANDED_PATIENCE } else { Duration::ZERO }) {
        Ok(Some(i)) => {
            if t0.elapsed() > Duration::from_millis(100) {
                log(&format!("START 前の窓が 1 つだけ起動の印を手放すのを {} ms 待ちました", t0.elapsed().as_millis()));
            }
            single::hold(i)
        }
        Ok(None) => {
            // もう開いている: その窓を前に出してもらって終わる
            log(&format!(
                "START ほかの窓が開いているので、前に出すよう頼んで閉じます{}",
                if handed { "（渡されて開いたが、印が空かない）" } else { "" }
            ));
            single::wake(&root);
            return;
        }
        Err(e) => log(&format!("START 1 つだけ起動の印を握れません（そのまま開きます）: {e}")),
    }
    if selftest_on() {
        selftest::arm();
    }
    let b = brand();
    let splash: SplashShared = Arc::new(Mutex::new(SplashState::new(&b.name, &b.subtitle)));
    let slot: Arc<OnceLock<Opened>> = Arc::default();
    gpui_platform::application().with_assets(dt_ui::Assets).run(move |cx: &mut Gx| {
        dt_ui::init(cx);
        let bounds = Bounds::centered(None, size(px(1600.), px(1000.)), cx);
        let opts = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some(format!("{} — {}", b.name, b.subtitle).into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Maximized(bounds)),
            window_min_size: Some(size(px(1100.), px(700.))),
            app_id: Some(b.app_id.clone()),
            ..Default::default()
        };
        let state = splash.clone();
        let opening = cx.open_window(opts, move |window, cx| {
            cx.new(|cx| {
                let mut v = Splash::new(state, window, cx);
                v.set_icon(ICON_PNG.to_vec(), cx);
                v
            })
        });
        // 窓を閉じたら終わる（更新の係などの裏の糸は待たない）
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                single::release();
                log("EXIT 窓を閉じた");
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
        let boot = Boot(splash.clone());
        let slot2 = slot.clone();
        std::thread::spawn(move || {
            // 起動の仕事が途中で止まったら、起動画面にそう出す（待たせ続けない）
            let b2 = boot.clone();
            if let Err(e) = dt_core::guard::guard("起動の仕事", || start(boot, slot2)) {
                b2.fail("起動の途中で止まりました", &e);
            }
        });
        cx.spawn(async move |cx| match opening.await {
            Ok(win) => watch(win, slot, cx).await,
            Err(e) => {
                log(&format!("FAIL 窓を開けません: {e}"));
                selftest::finish(&json!({"ok": false, "error": format!("窓を開けません: {e}")}));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    // 窓が消えた後に閉じる（閉じ終えるのを待つ間、動かない窓を見せない）
    close_browser();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_mark_belongs_to_this_window() {
        let dir = std::env::temp_dir().join(format!("dt-mark-{}", std::process::id()));
        let st = dir.join("app").join("static");
        std::fs::create_dir_all(&st).unwrap();
        assert!(screen_mark(&dir).is_err(), "目印が無い");
        std::fs::write(st.join("index.html"), "<!doctype html><script src=app.js></script>").unwrap();
        assert!(screen_mark(&dir).is_err(), "版 4.x の画面（WebView）の目印");
        let real = concat!(env!("CARGO_MANIFEST_DIR"), "/../../program/app/static/index.html");
        std::fs::copy(real, st.join("index.html")).unwrap();
        assert!(screen_mark(&dir).is_ok(), "配る形の目印（program/app/static/index.html）");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
