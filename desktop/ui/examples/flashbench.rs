//! 画面が一瞬くずれる所を、本物の窓をコマ送りで録って数える（字の大きさ・置き場が、出し直す途中で行き来しないか）。
//!
//!     xvfb-run -a -s "-screen 0 1728x1152x24 -noreset" cargo run -p defecttrace-ui --example flashbench -- <出力フォルダ> [settings|screens]
//!
//! settings（既定）: 起動画面から画面へ替え、設定・配布の頁を開き、ZIP を置き、読み直す。screens: ロットを開き、画面の見方・仕事を順に替える。窓の答え（配布の置き場・使用状況）は共有フォルダの遅さで返す（下の DELAY）。
//! 窓は ffmpeg が 30 コマ／秒で録り、手順ごとに 16 px 角の升を見る:
//!   戻り      いったん別の絵になって、また同じ絵に戻った升の割合（くずれて直った面。0 が良い）
//!   描き直し  2 回以上描き替わった升の割合（読み込み中 → 中身 の 1 回は数えない分を含むので、少ないほど良い）
//!   落ち着く  手順を始めてから、最後に描き替わるまで（ms）
//! 描き替わったコマは <出力>/<手順>-<ms>.png に残す（目で見るため）。戻りが LIMIT を超えた手順があれば終了コード 1。

#[path = "probes/stage.rs"]
mod stage;

use dt_core::app::{App as Core, Reply};
use dt_ui::model::{model, Lot, Mode, View};
use dt_ui::views::settings::drive;
use dt_ui::views::splash::{Splash, SplashState};
use gpui::{px, size, App, AppContext, Bounds, WindowBounds, WindowOptions};
use serde_json::{json, Value};
use stage::{prepare, ShootBackend, FAKE};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const W: usize = 1728;
const H: usize = 1152;
/// 升の大きさと、升が替わったとみなす明るさの差の平均
const CELL: usize = 16;
const DIFF: f32 = 2.5;
/// 戻りの上限（升の割合。%）。同じ場所で替わって戻る物（ボタン → 進み具合 → ボタン・いつ確かめたかの札・値が届くまでの空き）は数 % までに収まる。
/// 直す前のくずれは、設定をもう一度開く 29.5%・ZIP を置く 19.0%・ロットを開く 12.2%（版 5.11.0）
const LIMIT: f64 = 6.0;
/// 手順（名前・動かす物・次の手順までの ms）
type Step = (&'static str, &'static str, u64);
const SETTINGS: &[Step] = &[
    ("起動画面", "", 1200),
    ("画面に替わる", "main", 2500),
    ("設定を開く", "open", 1500),
    ("配布の頁を開く", "release", 2600),
    ("ZIP を置く", "place", 3600),
    ("配る版を選ぶ", "dist", 3000),
    ("読み直す", "reload", 1800),
    ("配布をもう一度開く", "again", 2600),
];
const SCREENS: &[Step] = &[
    ("起動画面", "", 600),
    ("画面に替わる", "main", 1500),
    ("ロットを開く", "lot", 5000),
    ("別のロットを開く", "lot2", 4000),
    ("元のロットへ戻る", "lot3", 4000),
    ("MAP", "map", 1200),
    ("転写候補", "pairs", 1200),
    ("ピッチ候補", "pitch", 1200),
    ("比較", "compare", 1200),
    ("一覧へ戻る", "grid", 1200),
    ("ロット表", "table", 2500),
    ("転写・ピッチ計算", "calc", 1500),
    ("画像へ戻る", "images", 1500),
];

/// 共有フォルダの遅さで答える窓。ZIP を置くと、一覧の先頭に新しい版が増える。
struct Slow {
    inner: ShootBackend,
    placed: Mutex<bool>,
    switched: Mutex<bool>,
    bytes: AtomicU64,
}

impl Slow {
    fn release(&self, cached: bool) -> Value {
        let mut r = self.inner.fake["release"].clone();
        if *self.placed.lock().unwrap() {
            if let Some(a) = r["versions"].as_array_mut() {
                a.insert(0, json!({"version": "4.8.0", "placedAt": "2026-10-27T09:00:00", "placedBy": "maint", "bytes": 6200000}));
            }
        }
        if *self.switched.lock().unwrap() {
            r["distributed"] = json!({"version": "4.8.0", "setAt": "2026-10-27T09:05:00", "setBy": "maint", "previous": "4.6.0"});
        }
        r["cached"] = json!(cached);
        r
    }
}

impl dt_ui::Backend for Slow {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        match (method, path) {
            ("GET", "/__desktop/release") => {
                let cached = query.contains("cached=1");
                wait(if cached { 30 } else { 700 });
                Reply::json(&self.release(cached))
            }
            ("POST", "/__desktop/release/place") => {
                for k in 0..=10 {
                    self.bytes.store(k * 620_000, Ordering::SeqCst);
                    wait(120);
                }
                *self.placed.lock().unwrap() = true;
                Reply::json(&json!({"version": "4.8.0", "view": self.release(true)}))
            }
            ("POST", "/__desktop/release/distribute") => {
                wait(1500);
                *self.switched.lock().unwrap() = true;
                Reply::json(&json!({"version": "4.8.0", "notes": [], "view": self.release(true)}))
            }
            ("GET", "/__desktop/release/progress") => Reply::json(&json!({"done": self.bytes.load(Ordering::SeqCst), "total": 6_200_000})),
            ("GET", p) if p.starts_with("/api/presence") => {
                wait(300);
                self.inner.call(method, path, query, body)
            }
            ("GET", p) if p.starts_with("/__desktop/") => {
                wait(60);
                self.inner.call(method, path, query, body)
            }
            _ => self.inner.call(method, path, query, body),
        }
    }
}

/// 録った 1 コマ（始めてからの ms・RGB）
struct Shot {
    at: u64,
    rgb: Vec<u8>,
}

/// 描き替わったコマだけを残して録る。
fn record(t0: Instant, out: Arc<Mutex<Vec<Shot>>>) -> std::process::Child {
    let display = std::env::var("DISPLAY").expect("X の上で動かしてください（xvfb-run）");
    let mut c = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-probesize",
            "32",
            "-analyzeduration",
            "0",
            "-f",
            "x11grab",
            "-framerate",
            "30",
            "-draw_mouse",
            "0",
            "-video_size",
            &format!("{W}x{H}"),
            "-i",
            &display,
        ])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("ffmpeg を始められません");
    let mut pipe = c.stdout.take().unwrap();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; W * H * 3];
        while pipe.read_exact(&mut buf).is_ok() {
            let at = t0.elapsed().as_millis() as u64;
            let mut v = out.lock().unwrap();
            if v.last().is_none_or(|p| p.rgb != buf) {
                v.push(Shot { at, rgb: buf.clone() });
            }
        }
    });
    c
}

/// 升 k の、2 コマの明るさの差の平均が DIFF を超えるか
fn differs(a: &Shot, b: &Shot, k: usize) -> bool {
    let (x, y) = (k % (W / CELL) * CELL * 3, k / (W / CELL) * CELL);
    let row = |r: usize| r * W * 3 + x..r * W * 3 + x + CELL * 3;
    let sum: u32 = (y..y + CELL)
        .filter(|r| a.rgb[row(*r)] != b.rgb[row(*r)])
        .map(|r| a.rgb[row(r)].iter().zip(&b.rgb[row(r)]).map(|(p, q)| p.abs_diff(*q) as u32).sum::<u32>())
        .sum();
    sum as f32 / (CELL * CELL * 3) as f32 > DIFF
}

/// 手順の間のコマ（初めは直前の絵）→ (戻った升の割合 %, 2 回以上描き替わった升の割合 %, 描き替わった刻)
fn judge(shots: &[&Shot]) -> (f64, f64, Vec<u64>) {
    let n = W / CELL * (H / CELL);
    let (mut back, mut twice) = (0, 0);
    let mut hit = vec![false; shots.len()];
    for k in 0..n {
        // この升の、違う絵だったコマの並び（初めは 0）
        let mut seen = vec![0];
        for i in 1..shots.len() {
            if differs(shots[*seen.last().unwrap()], shots[i], k) {
                seen.push(i);
                hit[i] = true;
            }
        }
        twice += (seen.len() > 2) as usize;
        back += (2..seen.len()).any(|i| (0..i - 1).any(|j| !differs(shots[seen[j]], shots[seen[i]], k))) as usize;
    }
    let pct = |c: usize| c as f64 * 100. / n as f64;
    (pct(back), pct(twice), shots.iter().zip(&hit).filter(|(_, h)| **h).map(|(s, _)| s.at).collect())
}

fn see(v: View, cx: &mut App) {
    model(cx).update(cx, |m, cx| m.set_view(v, cx));
}
fn work_on(v: Mode, cx: &mut App) {
    model(cx).update(cx, |m, cx| m.set_mode(v, cx));
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "flash".into()));
    std::fs::create_dir_all(&out).unwrap();
    let work = std::env::temp_dir().join(format!("dt-flash-{}", std::process::id()));
    let steps = if std::env::args().nth(2).as_deref() == Some("screens") { SCREENS } else { SETTINGS };
    let (cfg, home, lot) = prepare(&work);
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../program");
    let version = dt_core::update::program_version(&program).unwrap_or_else(|| "dev".into());
    let core = Core::new(cfg, Some(program));
    let inner = ShootBackend { core, fake: serde_json::from_str(FAKE).unwrap(), version };
    let backend: Arc<dyn dt_ui::Backend> =
        Arc::new(Slow { inner, placed: Mutex::default(), switched: Mutex::default(), bytes: AtomicU64::new(0) });
    let other = lot.ancestors().nth(5).unwrap().join("DL2/2026/2026_10/2026_10_23/2026_10_23_21_27_46");
    let zip = work.join("DefectTrace-4.8.0-windows.zip");
    std::fs::write(&zip, b"zip").unwrap();

    let t0 = Instant::now();
    let shots: Arc<Mutex<Vec<Shot>>> = Arc::default();
    let marks: Arc<Mutex<Vec<u64>>> = Arc::default();
    let (shots2, marks2) = (shots.clone(), marks.clone());
    let prefs = home.join("ui-prefs-flash.json");
    gpui_platform::application().with_assets(dt_ui::Assets).run(move |cx| {
        dt_ui::init(cx);
        let bounds = Bounds::new(gpui::point(px(0.), px(0.)), size(px(W as f32), px(H as f32)));
        let opts = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), titlebar: None, ..Default::default() };
        let opening = cx.open_window(opts, |window, cx| {
            cx.new(|cx| Splash::new(Arc::new(Mutex::new(SplashState::new("DefectTrace", "検査計画像ビュワー"))), window, cx))
        });
        cx.spawn(async move |cx| {
            let win = opening.await.expect("窓を開けません");
            let mut ff = None;
            // 窓の初めの答えは、本物と同じく起動画面の間に尋ねておく
            let a = dt_ui::Api(backend.clone());
            let first = cx.background_spawn(async move { dt_ui::Answers::ask(&a) }).await;
            for &(_, step, ms) in steps {
                if ff.is_none() {
                    cx.background_executor().timer(Duration::from_millis(900)).await;
                    ff = Some(record(t0, shots2.clone()));
                    // 録り始めが届いてから手順を始める（ffmpeg の立ち上がりの間を取りこぼさない）
                    while shots2.lock().unwrap().is_empty() {
                        cx.background_executor().timer(Duration::from_millis(50)).await;
                    }
                }
                marks2.lock().unwrap().push(t0.elapsed().as_millis() as u64);
                let (b, p, z) = (backend.clone(), prefs.clone(), zip.clone());
                assert!(other.is_dir(), "別のロットが無い: {}", other.display());
                cx.update_window(win.into(), |_, window, cx| match step {
                    "" => {}
                    "main" => {
                        dt_ui::connect(cx, b, Some(p), first.clone());
                        dt_ui::show_main(window, cx);
                    }
                    "again" => {
                        drive("fleet", &z, cx);
                        drive("release", &z, cx);
                    }
                    "lot" | "lot2" | "lot3" => {
                        let (at, eq) = if step == "lot2" { (&other, "DL2") } else { (&lot, "LS3") };
                        let l = Lot::from_path(&at.to_string_lossy(), eq);
                        model(cx).update(cx, |m, cx| m.open_lot(l, cx))
                    }
                    "map" => see(View::Map, cx),
                    "pairs" => see(View::Pairs, cx),
                    "pitch" => see(View::Pitch, cx),
                    "compare" => see(View::Compare, cx),
                    "grid" => see(View::Grid, cx),
                    "table" => work_on(Mode::Table, cx),
                    "calc" => work_on(Mode::Calc, cx),
                    "images" => work_on(Mode::Images, cx),
                    s => drive(s, &z, cx),
                })
                .expect("窓が閉じました");
                cx.background_executor().timer(Duration::from_millis(ms)).await;
            }
            marks2.lock().unwrap().push(t0.elapsed().as_millis() as u64);
            if let Some(mut f) = ff {
                let _ = f.kill();
                let _ = f.wait();
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let (shots, marks) = (shots.lock().unwrap(), marks.lock().unwrap());
    println!("| 手順 | 戻り | 描き直し | 落ち着く | 描き替わった刻（ms） |\n|---|---|---|---|---|");
    let mut bad = 0;
    for (i, (name, step, _)) in steps.iter().enumerate().skip(1) {
        let (a, b) = (marks[i], marks[i + 1]);
        let from = shots.iter().rposition(|s| s.at <= a).unwrap_or(0);
        let part: Vec<&Shot> = shots[from..].iter().take_while(|s| s.at <= b).collect();
        let (back, twice, times) = judge(&part);
        for s in part.iter().skip(1) {
            let img = image::RgbImage::from_raw(W as u32, H as u32, s.rgb.clone()).unwrap();
            img.save(out.join(format!("{i}-{step}-{:04}.png", s.at.saturating_sub(a)))).unwrap();
        }
        let list: Vec<String> = times.iter().map(|t| t.saturating_sub(a).to_string()).collect();
        println!("| {name} | {back:.1}% | {twice:.1}% | {} | {} |", list.last().cloned().unwrap_or("—".into()), list.join("・"));
        bad += (back > LIMIT) as i32;
    }
    let _ = std::fs::remove_dir_all(&work);
    std::process::exit((bad > 0) as i32);
}
