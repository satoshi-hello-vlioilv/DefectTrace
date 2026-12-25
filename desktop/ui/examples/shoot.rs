//! 画面の撮影（窓を出さずに描いて PNG にする。採点・見比べに使う）。
//!
//!     cd desktop && cargo run -p defecttrace-ui --example shoot -- <出力フォルダ> [--scenes start,lot,viewer-open] [--sizes 1728x1152,1536x864,1280x720]
//!
//! 試験のロット（xtask の fixture。版 4.8.0 までの Python と同じ物）を作業の場所に作り、本物と同じ中身（dt_core::app）で答える。
//! 窓だけが答えること（更新・配布・ショートカット）は作り物の答え（FAKE。examples/fake.json）で返す。
//! 大きさは利用者の PC と同じ（2160×1440・表示倍率 125% → 1728×1152 の論理 px を 1.25 倍で描く）。
//! 場面（scene）は views の各ファイルの `scenes()`。基本の場面は start（起動直後）・lot（試験のロットを開いた）。
//! 撮った画像は `<場面>-<幅>.png`。場面ごとに新しい窓で撮る（前の場面の状態を持ち越さない）。
//!
//! `--probe drag`: 品質異常の表で、列の幅の取っ手を本物の出来事（押す・引く・離す・離した後に動かす）で操作し、
//! 離した後に幅が手に付いてこないかを確かめる（付いてくれば終了コード 1）。`--scenes quality` と一緒に使う。
//! `--probe scroll`: 画像の多いロットを少しずつ読ませ、送りの棒で最後の画像まで一気に行けるかを測る（probes/scroll.rs）。
//! `--probe ahead`: 画像を見ている間に LotDsp から先に取り、計算の画面でどれだけ待つかを測る（probes/ahead.rs）。

#[path = "probes/ahead.rs"]
mod ahead;
#[path = "probes/scroll.rs"]
mod scroll;

use dt_core::app::{App as Core, Reply};
use dt_core::config::Config;
use dt_ui::model::{model, Lot};
use gpui::{point, px, size, AnyWindowHandle, HeadlessAppContext, Modifiers, MouseButton, Pixels, PlatformInput, Point};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 撮るときの窓の答え（ui-harness.mjs の FAKE と同じ）。
const FAKE: &str = include_str!("fake.json");
/// 撮るときに開くロット（試験のロットの中の場所）。
const LOT: &str = "LS3/2026/2026_10/2026_10_25/2026_10_25_22_03_53";

struct ShootBackend {
    core: Arc<Core>,
    fake: Value,
    version: String,
}

impl dt_ui::Backend for ShootBackend {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        let f = &self.fake;
        match (method, path) {
            ("GET", "/__desktop/info") => {
                let mut o = json!({"version": self.version, "shell_version": self.version, "installed": false});
                if let (Some(a), Some(b)) = (o.as_object_mut(), f["info"].as_object()) {
                    a.extend(b.clone());
                }
                Reply::json(&o)
            }
            ("GET", "/__desktop/update") => Reply::json(&f["update"]),
            ("GET", "/__desktop/install") => Reply::json(&f["install"]),
            ("GET", "/__desktop/release") => Reply::json(&f["release"]),
            (_, p) if p.starts_with("/__desktop/") => Reply::json(&json!({"ok": true})),
            _ => self.core.handle(method, path, query, body).unwrap_or_else(|| Reply::error(404, "知らない問い合わせです")),
        }
    }
}

fn parse_size(s: &str) -> Option<(f32, f32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// 試験のロットと設定・使用状況の見本を作る。→ (設定, 作業場所, ロット)
fn prepare(work: &Path) -> (Config, PathBuf, PathBuf) {
    let fx = work.join("fx");
    if !fx.join("LS3").exists() {
        xtask::fixture::golden_tree(&fx);
    }
    let home = work.join("home");
    let shared = work.join("shared");
    seed_presence(&shared.join("presence"));
    // 品質異常の見本（共有の品質データに当たる .sqlite3。手元へ写して引く流れも本物と同じ）
    let quality = shared.join("quality.sqlite3");
    if !quality.exists() {
        let _ = std::fs::create_dir_all(&shared);
        dt_core::quality::sample::write(&quality, 320, chrono::Local::now().date_naive()).expect("品質データの見本");
    }
    // 作業実績の見本（設備ごとの Parquet 38 ファイル）と、工程のまとまり（全 PC の初期値として共有に置く）
    let works = shared.join("実績");
    if !works.exists() {
        dt_core::quality::sample::write_work(&works).expect("作業実績の見本");
        let groups: Vec<Value> =
            dt_core::quality::sample::PLANT.iter().map(|(n, es)| json!({"name": n, "equips": es.join("、")})).collect();
        let list = json!({"sources": [
            {"key": "quality", "name": "品質データ", "role": "quality", "place": quality},
            {"key": "work", "name": "作業実績", "role": "work", "place": works, "pattern": "実績_*", "groups": groups},
        ]});
        std::fs::write(shared.join("sources.json"), list.to_string()).expect("データ元の見本");
    }
    let cfg = json!({
        "quality": {"source": quality, "work_folder": works},
        "equipments": [{"name": "LS3", "path": fx.join("LS3")}, {"name": "DL2", "path": fx.join("DL2")}],
        "filters_shared_dir": shared,
    });
    (Config::from_value(cfg, &home), home, fx.join(LOT))
}

/// 使用状況の見本: 6 台の PC（要更新 2・開発者 1・使っていない PC を含む）の記録（形は dt_core::presence。ui-harness.mjs の seedPresence と同じ）。
fn seed_presence(dir: &Path) {
    let now = chrono::Local::now();
    let at = |min_ago: i64| (now - chrono::Duration::minutes(min_ago)).format("%Y-%m-%dT%H:%M:%S").to_string();
    let w = |f: PathBuf, v: Value| {
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, v.to_string()).unwrap();
    };
    let pcs = [
        ("検査PC-03", "tanaka", "4.5.0", 2880, false),
        ("仕上PC-11", "suzuki", "4.5.0", 0, false),
        ("開発PC", "maint", "4.7.0", 0, true),
        ("検査PC-01", "ito", "4.6.0", 0, false),
        ("事務PC-02", "kato", "4.6.0", 180, false),
        ("検査PC-05", "yamada", "4.6.0", 7200, false),
    ];
    for (i, (pc, login, version, min_ago, developer)) in pcs.into_iter().enumerate() {
        let key = format!("{pc}@{login}");
        let last = at(min_ago);
        if min_ago == 0 {
            w(
                dir.join("now").join(format!("{key}.json")),
                json!({"key": key, "login": login, "pc": pc, "version": version, "developer": developer, "since": at(40), "at": last, "left": false}),
            );
        }
        w(
            dir.join("history").join(format!("{key}.json")),
            json!({"key": key, "login": login, "pc": pc, "firstAt": at(60 * 24 * 20), "lastAt": last, "sessions": 5 + i * 4, "totalSec": 3600 * (2 + i * 5),
                   "version": version, "versions": {version: last}, "developer": developer}),
        );
        let ss: Vec<Value> = (0..6)
            .map(|d| {
                let st = now - chrono::Duration::minutes(min_ago + d * 1440 + 50);
                let v = if d > 2 && !developer { "4.4.1" } else { version };
                json!({"start": st.format("%Y-%m-%dT%H:%M:%S").to_string(), "end": (st + chrono::Duration::seconds(2400)).format("%Y-%m-%dT%H:%M:%S").to_string(),
                       "sec": 2400 + d * 300, "version": v})
            })
            .collect();
        let m = ss[0]["start"].as_str().unwrap()[..7].to_string();
        let mine: Vec<Value> = ss.into_iter().filter(|s| s["start"].as_str().unwrap().starts_with(&m)).collect();
        w(dir.join("sessions").join(&key).join(format!("{m}.json")), json!({"key": key, "login": login, "pc": pc, "sessions": mine}));
    }
    w(dir.join("nudge").join("検査PC-03@tanaka.json"), json!({"key": "検査PC-03@tanaka", "version": "4.6.0", "by": "maint", "at": at(30)}));
}

/// 撮る場面（名前・動かす物・待つ ms・ロットを開くか）。
type Shot = (&'static str, Option<fn(&mut gpui::Window, &mut gpui::App)>, u64, bool);

/// 描き直しと裏の仕事を、cond が満たされるか limit まで回す。
fn pump(cx: &mut HeadlessAppContext, limit: Duration, cond: &dyn Fn(&mut HeadlessAppContext) -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        cx.run_until_parked();
        if cond(cx) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        cx.advance_clock(Duration::from_millis(50));
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// 描き直しと裏の仕事を、時計を実際の時間どおりに進めて回す（待ち時間を測る試しに使う）。
fn pump_real(cx: &mut HeadlessAppContext, limit: Duration, cond: &dyn Fn(&mut HeadlessAppContext) -> bool) -> bool {
    let end = Instant::now() + limit;
    let mut last = Instant::now();
    loop {
        cx.run_until_parked();
        if cond(cx) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
        cx.advance_clock(last.elapsed());
        last = Instant::now();
    }
}

/// 試しの窓を開く（撮影と同じ描き手・大きさ 1728×1152・1.25 倍）。
fn probe_window(backend: Arc<dyn dt_ui::Backend>, prefs: PathBuf, font: &str) -> (HeadlessAppContext, AnyWindowHandle) {
    let ts = Arc::new(gpui_wgpu::CosmicTextSystem::new(font));
    let mut cx = HeadlessAppContext::with_platform(ts, Arc::new(dt_ui::Assets), gpui_platform::current_headless_renderer);
    let _ = std::fs::remove_file(&prefs);
    let win = cx
        .open_window(size(px(1728.), px(1152.)), move |window, cx| {
            dt_ui::install(cx, backend, Some(prefs));
            dt_ui::main_view(window, cx)
        })
        .expect("窓を作れません");
    cx.simulate_window_scale_factor_change(win.into(), 1.25);
    (cx, win.into())
}

/// 左ボタンを押す・離す
fn press(at: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseDown(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    })
}
fn release(at: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseUp(gpui::MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 })
}

/// 本物の出来事を窓へ流し、描き直すまで回す。
fn send(cx: &mut HeadlessAppContext, win: AnyWindowHandle, e: PlatformInput) {
    cx.update_window(win, |_, window, cx| {
        window.dispatch_event(e, cx);
    })
    .expect("出来事を流せません");
    pump(cx, Duration::from_millis(150), &|_| false);
}

fn mv(at: Point<Pixels>, held: bool) -> PlatformInput {
    PlatformInput::MouseMove(gpui::MouseMoveEvent {
        position: at,
        pressed_button: held.then_some(MouseButton::Left),
        modifiers: Modifiers::default(),
    })
}

/// 列の幅の取っ手を引いて離し、離した後に幅が付いてこないかを確かめる（--probe drag）。
fn probe_drag(cx: &mut HeadlessAppContext, win: AnyWindowHandle) -> bool {
    let col = 2;
    let Some((at, w0)) = cx.update(|cx| dt_ui::views::lottable::grip_probe(cx, col)) else {
        eprintln!("drag: 表の取っ手が見つかりません");
        return false;
    };
    let dx = 60.;
    let to = point(at.x + px(dx), at.y);
    send(cx, win, mv(at, false));
    send(
        cx,
        win,
        PlatformInput::MouseDown(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
    for k in 1..=6 {
        send(cx, win, mv(point(at.x + px(dx * k as f32 / 6.), at.y), true));
    }
    let w_drag = cx.update(|cx| dt_ui::views::lottable::grip_probe(cx, col)).map_or(0., |x| x.1);
    // 離す所は、手に付いてきた取っ手の上（ふつうに引いて離すと、ここで離す）
    let at2 = cx.update(|cx| dt_ui::views::lottable::grip_probe(cx, col)).map_or(to, |x| x.0);
    send(
        cx,
        win,
        PlatformInput::MouseUp(gpui::MouseUpEvent {
            button: MouseButton::Left,
            position: at2,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
    pump(cx, Duration::from_millis(600), &|_| false);
    // 離した後、ボタンを押さずに右へ動かす
    for k in 1..=4 {
        send(cx, win, mv(point(at2.x + px(40. * k as f32), at2.y), false));
    }
    pump(cx, Duration::from_millis(600), &|_| false);
    let w_after = cx.update(|cx| dt_ui::views::lottable::grip_probe(cx, col)).map_or(0., |x| x.1);
    let grew = (w_drag - (w0 + dx)).abs() <= 1.;
    let kept = (w_after - w_drag).abs() <= 1.;
    println!("drag: 引く前 {w0} → 引いて {w_drag}（+{dx} のはず）→ 離して動かした後 {w_after}");
    println!("drag: 引いた分だけ広がる {}・離した後は付いてこない {}", if grew { "OK" } else { "NG" }, if kept { "OK" } else { "NG" });
    grew && kept
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "shots".into()));
    let arg = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let sizes: Vec<(f32, f32)> =
        arg("--sizes").unwrap_or_else(|| "1728x1152,1536x864,1280x720".into()).split(',').filter_map(parse_size).collect();
    let want: Option<Vec<String>> = arg("--scenes").map(|s| s.split(',').map(str::to_string).collect());
    let probe = arg("--probe");
    std::fs::create_dir_all(&out).expect("出力フォルダを作れません");
    let work = std::env::temp_dir().join(format!("dt-shoot-{}", std::process::id()));
    let (cfg, home, lot) = prepare(&work);
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("program");
    let core = Core::new(cfg, Some(program.clone()));
    let version = dt_core::update::program_version(&program).unwrap_or_else(|| "dev".into());
    let backend: Arc<dyn dt_ui::Backend> =
        Arc::new(ShootBackend { core: core.clone(), fake: serde_json::from_str(FAKE).unwrap(), version });

    let font = std::env::var("DT_UI_FONT").unwrap_or_else(|_| "IPAPGothic".into());
    let bench = match probe.as_deref() {
        Some("scroll") => Some(scroll::run(&core, &home, &work, &out, &font)),
        Some("ahead") => Some(ahead::run(&core, &home, &work, &out, &font)),
        _ => None,
    };
    if let Some(ok) = bench {
        let _ = std::fs::remove_dir_all(&work);
        std::process::exit(if ok { 0 } else { 1 });
    }
    let mut scenes: Vec<Shot> = vec![("start", None, 300, false), ("lot", None, 300, true)];
    scenes.extend(dt_ui::views::all_scenes().into_iter().map(|s| (s.name, Some(s.run), s.settle_ms, true)));
    let mut failed = 0;
    for (name, run, settle, open) in scenes {
        if want.as_ref().is_some_and(|w| !w.iter().any(|x| x == name)) {
            continue;
        }
        for &(w, h) in &sizes {
            let ts = Arc::new(gpui_wgpu::CosmicTextSystem::new(&font));
            let mut cx = HeadlessAppContext::with_platform(ts, Arc::new(dt_ui::Assets), gpui_platform::current_headless_renderer);
            let prefs = home.join(format!("ui-prefs-{name}-{w}.json"));
            let _ = std::fs::remove_file(&prefs);
            let b = backend.clone();
            let win = cx
                .open_window(size(px(w), px(h)), move |window, cx| {
                    dt_ui::install(cx, b, Some(prefs));
                    dt_ui::main_view(window, cx)
                })
                .expect("窓を作れません");
            cx.simulate_window_scale_factor_change(win.into(), 1.25);
            if open {
                let l = Lot::from_path(&lot.to_string_lossy(), "LS3");
                cx.update(|cx| model(cx).update(cx, |m, cx| m.open_lot(l, cx)));
                // 全部済むまで。MAP・転写・ピッチの係が答えないときも、対応付けと縮小画像が済んでから 3 秒で撮る
                let since = std::cell::Cell::new(None::<Instant>);
                let ok = pump(&mut cx, Duration::from_secs(60), &|cx| {
                    let (all, base) = cx.update(|cx| {
                        let m = model(cx).read(cx);
                        (m.load().all, m.phase.link.fin() && m.st["finished"] == true)
                    });
                    if base && since.get().is_none() {
                        since.set(Some(Instant::now()));
                    }
                    all || since.get().is_some_and(|t| t.elapsed() > Duration::from_secs(3))
                });
                if !ok {
                    eprintln!("{name}-{w}: 60 秒で読み終わりませんでした（そのまま撮ります）");
                }
            } else {
                pump(&mut cx, Duration::from_millis(800), &|_| false);
            }
            if let Some(run) = run {
                cx.update_window(win.into(), |_, window, cx| run(window, cx)).expect("場面を動かせません");
            }
            pump(&mut cx, Duration::from_millis(settle), &|_| false);
            if probe.as_deref() == Some("drag") && name == "quality" && !probe_drag(&mut cx, win.into()) {
                failed += 1;
            }
            match cx.capture_screenshot(win.into()) {
                Ok(img) => {
                    let f = out.join(format!("{name}-{}.png", w as u32));
                    img.save(&f).expect("画像を書けません");
                    println!("{}", f.display());
                }
                Err(e) => {
                    eprintln!("{name}-{w}: 撮れません: {e}");
                    failed += 1;
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    if failed > 0 {
        std::process::exit(1);
    }
}
