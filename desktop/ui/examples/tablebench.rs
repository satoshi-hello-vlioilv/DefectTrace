//! ロット表が出るまでの時間を、本物の窓で測る（作業実績のデータ元が、表を待たせていないか）。
//!
//!     xvfb-run -a cargo run --release -p defecttrace-ui --example tablebench -- [--lots 1500] [--rows 50000] [--only 名前（「日・」など）]
//!         [--mbps 線の速さ（MB/秒。既定 100）] [--heavy 実績の大きさの倍率（既定 10）] [--hop 日を選ぶまでの秒（既定 2）]
//!
//! 見本のロット lots 個と、設備 38 台 × rows 行の作業実績（Parquet）を作り、とおりを 1 つずつ別のプロセスで開く。どれも実績なし・ありを比べる。
//!   日・初めて      ロット表に替え（木が先頭の設備の全部を範囲にする）、HOP 秒後に 1 日（20 ロット）を選ぶ。測るのは日を選んでから
//!                   （前の範囲の読みと、そこで始まった裏の仕事が、選んだ日の表を待たせないか）
//!   日・続けて      1 日の値がそろい、裏で実績を写している間（HOP 秒後）に、次の日を選ぶ
//!   全部・初めて    ロット表に替えたまま、全部のロットの値がそろうまで。ロットの値も履歴の索引もまだ無い
//!   全部・次の起動    値は覚えてある。実績は全部の設備のファイルが新しくなっている（毎日の起動の様子）
//! 共有フォルダの遅さは下の Share が作る: 往復 LAT ms・同時に SLOTS 本まで・線は 1 本で mbps MB/秒。
//! ロットを読む往復（1 回 TRIP バイト）と、実績を手元へ写す塊（mirror::DRAG）が、同じ線を取り合う。
//!   行が並ぶ      範囲を開いてから、表に行が並ぶまで（秒）
//!   1 画面目      初めの 40 行の、出している列の値がそろうまで（秒）
//!   値がそろう    出している列の値が全部の行でそろうまで（秒）
//!   履歴がそろう  全部のロットの設備の履歴が届くまで（秒）
//!   止まり        値がそろうまでの、画面の糸が 50 ms より長く止まった時間の合計と最大（ms。固まって感じる）
//!   共有の往復    ロットを読むための往復の数
//!   割り込み      値がそろうまでに、実績の写しが同じ線を使った大きさ（MB。0 なら、表を待たせていない）

use dt_core::app::{App as Core, Reply};
use dt_core::config::Config;
use dt_core::quality::{mirror, sample};
use dt_ui::views::lottable::{open_scope, open_table, progressed};
use gpui::{px, size, Bounds, WindowBounds, WindowOptions};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 共有の 1 往復（ms）と、同時に走る往復の数
const LAT: u64 = 8;
const SLOTS: usize = 16;
/// ロットを読む往復 1 回の大きさ
const TRIP: usize = 128 << 10;
/// 1 日のロットの数（ロットの間は 72 分）
const DAY: usize = 20;
const STEP: i64 = 1440 / DAY as i64;
/// ロット 1 つの往復: 覚えの印を見るだけ・初めて読む・前に読んだロットのほかの項目を読む
const SIG: usize = 2;
const READ: usize = 10;
const MORE: usize = 3;
/// 1 とおりの上限
const LIMIT: Duration = Duration::from_secs(60);

type Known = (HashSet<(String, String)>, HashSet<String>);

/// 測る条件（子のプロセスへも同じ物を渡す）
#[derive(Clone, Copy)]
struct Set {
    /// 線の速さ（MB/秒。有線 LAN 1 Gbps で 100 ほど）
    mbps: f64,
    /// ロット表に替えてから日を選ぶまでの秒
    hop: f64,
}

/// 遅い共有フォルダ
struct Share {
    set: Set,
    /// 実績の写しが線を使った大きさ（バイト）
    dragged: AtomicUsize,
    busy: Mutex<usize>,
    free: Condvar,
    trips: AtomicUsize,
    /// 線が空く時刻（先に頼んだ物から順に流れる）
    line: Mutex<Option<Instant>>,
    /// 値を渡したことのある（ロット, 列）と、読んだことのあるロット
    known: Mutex<Known>,
}

/// 実績の写しも、同じ共有の線を通る
static SHARE: OnceLock<Arc<Share>> = OnceLock::new();

impl Share {
    /// n バイトが線を流れ終わるまで待つ
    fn carry(&self, n: usize) {
        let now = Instant::now();
        let mut free = self.line.lock().unwrap();
        let end = free.map_or(now, |t| t.max(now)) + Duration::from_secs_f64(n as f64 / self.set.mbps / 1e6);
        *free = Some(end);
        drop(free);
        std::thread::sleep(end - now);
    }

    fn trip(&self) {
        let mut b = self.busy.lock().unwrap();
        while *b >= SLOTS {
            b = self.free.wait(b).unwrap();
        }
        *b += 1;
        drop(b);
        std::thread::sleep(Duration::from_millis(LAT));
        self.carry(TRIP);
        *self.busy.lock().unwrap() -= 1;
        self.free.notify_one();
        self.trips.fetch_add(1, Ordering::Relaxed);
    }

    /// ロットの値の問い合わせの分だけ待つ（中身と同じく、1 つの問い合わせで 8 ロットずつ）
    fn rows(&self, b: &Value, stop: &(dyn Fn() -> bool + Sync)) {
        let paths: Vec<&str> = b["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let cols: Vec<String> = b["cols"].as_array().into_iter().flatten().map(|c| format!("{}|{}", c["file"], c["key"])).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..8.min(paths.len()) {
                s.spawn(|| {
                    while let Some(p) = paths.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| !stop()) {
                        let n = {
                            let mut k = self.known.lock().unwrap();
                            let have = cols.iter().all(|c| k.0.contains(&(p.to_string(), c.clone())));
                            if have || b["cached"] == true {
                                SIG
                            } else {
                                k.0.extend(cols.iter().map(|c| (p.to_string(), c.clone())));
                                SIG + if k.1.insert(p.to_string()) { READ } else { MORE }
                            }
                        };
                        (0..n).for_each(|_| self.trip());
                    }
                });
            }
        });
    }
}

struct Slow {
    core: Arc<Core>,
    share: Arc<Share>,
}

impl dt_ui::Backend for Slow {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        if path.starts_with("/__desktop/") {
            return Reply::json(&json!({}));
        }
        // 共有を待っている間も、中身と同じく「画面が待っている読み」に数える
        let _front = matches!(path, "/api/lots" | "/api/lotrows").then(|| self.core.quality.front());
        let r = self.core.handle(method, path, query, body).unwrap_or_else(|| Reply::error(404, "知らない問い合わせです"));
        // 前の範囲の読みは、本物と同じく途中でやめる
        if path == "/api/lots" {
            let turn = query.split('&').find_map(|q| q.strip_prefix("turn=")).and_then(|n| n.parse().ok()).unwrap_or(0);
            let stop = self.core.turn.enter(turn);
            let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
            let dir = |l: &Value| Some(Path::new(l["path"].as_str()?).parent()?.to_path_buf());
            let days: HashSet<PathBuf> = v["lots"].as_array().into_iter().flatten().filter_map(dir).collect();
            (0..days.len()).take_while(|_| !stop()).for_each(|_| self.share.trip());
        }
        if path != "/api/lotrows" {
            return r;
        }
        let b: Value = serde_json::from_slice(body).unwrap_or_default();
        self.share.rows(&b, &self.core.turn.enter(b["turn"].as_u64().unwrap_or(0)));
        // 見本のロットは 1 つの写しなので、ロットNo だけは道から作る（作業実績の番号に合わせる）
        let key = lot_key();
        let at = b["cols"].as_array().into_iter().flatten().position(|c| c["key"] == key);
        let (Some(at), Ok(mut v)) = (at, serde_json::from_slice::<Value>(&r.body)) else { return r };
        for (p, vals) in v.as_object_mut().into_iter().flatten() {
            if vals[at].is_string() {
                vals[at] = json!(number(p));
            }
        }
        Reply::json(&v)
    }
}

/// ロットNo の項目の鍵（表示項目の既定）
fn lot_key() -> Value {
    dt_core::pins::defaults().iter().find(|p| p["id"] == "d_s_lot").map(|p| p["key"].clone()).unwrap_or_default()
}

/// 検査の i 番目のロットの時刻
fn when(i: usize) -> chrono::NaiveDateTime {
    let d = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
    d + chrono::Duration::minutes(i as i64 * STEP)
}

fn number(path: &str) -> String {
    let n = path.rsplit(['/', '\\']).next().unwrap_or("");
    let t = chrono::NaiveDateTime::parse_from_str(n, "%Y_%m_%d_%H_%M_%S").unwrap_or_default();
    format!("L{:07}", (t - when(0)).num_minutes() / STEP)
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (f, t) = (e.path(), to.join(e.file_name()));
        if f.is_dir() {
            copy_tree(&f, &t);
        } else if !f.extension().is_some_and(|x| x.eq_ignore_ascii_case("cab")) {
            std::fs::hard_link(&f, &t).or_else(|_| std::fs::copy(&f, &t).map(|_| ())).unwrap();
        }
    }
}

/// 見本の実績は同じ値が並んでよく縮む（1 設備 1 MB ほど）ので、本物に近い大きさに太らせる
/// （Parquet の末尾の目次の前に詰め物を入れる。中の位置は頭から数えるので、読める物は変わらない）
fn fatten(p: &Path, times: usize) {
    let b = std::fs::read(p).unwrap();
    let n = b.len();
    let index = n - 8 - u32::from_le_bytes(b[n - 8..n - 4].try_into().unwrap()) as usize;
    std::fs::write(p, [&b[..index], &vec![0; n * times.saturating_sub(1)], &b[index..]].concat()).unwrap();
}

/// 見本のロット（1 つを写して増やす）と、作業実績
fn make(dir: &Path, lots: usize, rows: usize, heavy: usize) {
    let seed = xtask::fixture::make_dl2(&dir.join("seed"), "2026_10_25_08_00_00", "DL2", 0);
    for i in 0..lots {
        let t = when(i);
        copy_tree(
            &seed,
            &dir.join("DL2")
                .join(t.format("%Y").to_string())
                .join(t.format("%Y_%m").to_string())
                .join(t.format("%Y_%m_%d").to_string())
                .join(t.format("%Y_%m_%d_%H_%M_%S").to_string()),
        );
    }
    let eqs: Vec<(usize, &str)> = sample::PLANT.iter().flat_map(|p| p.1.iter().copied()).enumerate().collect();
    std::fs::create_dir_all(dir.join("work")).unwrap();
    std::thread::scope(|s| {
        for part in eqs.chunks(10) {
            s.spawn(move || {
                for (k, eq) in part {
                    // 範囲のロットは検査の前に全部の設備を通る。残りは、ほかの製品の実績
                    let row = |i: usize| {
                        let at = when(i % lots.max(1)) - chrono::Duration::hours(24 * 8 - *k as i64 * 4);
                        let no = if i < lots { format!("L{i:07}") } else { format!("X{i:07}") };
                        (no, at, 40 + (i % 90) as i64, i as u64)
                    };
                    let all: Vec<sample::Work> = (0..rows).map(row).collect();
                    let to = dir.join("work").join(format!("実績_{eq}.parquet"));
                    sample::write_parquet(&to, eq, &all).expect("見本");
                    fatten(&to, heavy);
                }
            });
        }
    });
}

/// 1 とおりを測って 1 行の JSON で出す
fn one(dir: &Path, home: &Path, work: bool, how: &str, all: usize, set: Set) {
    let place = if work { dir.join("work") } else { PathBuf::new() };
    let cfg = json!({"equipments": [{"name": "DL2", "path": dir.join("DL2")}], "quality": {"source": "", "work_folder": place}});
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../program");
    let core = Core::new(Config::from_value(cfg, home), Some(program));
    let new = || Share {
        set,
        dragged: Default::default(),
        busy: Default::default(),
        free: Default::default(),
        trips: Default::default(),
        line: Default::default(),
        known: Default::default(),
    };
    let share = SHARE.get_or_init(|| Arc::new(new())).clone();
    let _ = mirror::DRAG.set(|n| {
        let s = SHARE.get().unwrap();
        s.dragged.fetch_add(n, Ordering::Relaxed);
        s.carry(n);
    });
    let back = Arc::new(Slow { core, share: share.clone() });
    // 覚えてある値は、共有の側でも「渡したことがある」にする
    if let Ok(b) = std::fs::read(home.join("known.json")) {
        let k: Known = serde_json::from_slice(&b).unwrap();
        *share.known.lock().unwrap() = k;
    }
    let how = how.to_string();
    let (home, year) = (home.to_path_buf(), dir.join("DL2").join("2026"));
    // 真ん中の日（全部のロットの初めの 1 画面には入らない）
    let day = when(all / DAY / 2 * DAY).format("%Y_%m_%d").to_string();
    let day = year.join(&day[..7]).join(&day);
    let day = (how != "all").then(|| day.to_string_lossy().into_owned());
    // 先に見ておく日（前の日のさらに前。同じロットは読まない）
    let before = when((all / DAY / 2 - 2) * DAY).format("%Y_%m_%d").to_string();
    let before = (how == "next").then(|| year.join(&before[..7]).join(&before).to_string_lossy().into_owned());
    let lots = if day.is_some() { DAY } else { all };
    gpui_platform::application().with_assets(dt_ui::Assets).run(move |cx| {
        dt_ui::install(cx, back, Some(home.join("ui-prefs.json")));
        let b = Bounds::centered(None, size(px(1536.), px(864.)), cx);
        let opts = WindowOptions { window_bounds: Some(WindowBounds::Windowed(b)), ..Default::default() };
        let opening = cx.open_window(opts, dt_ui::main_view);
        cx.spawn(async move |cx| {
            let _win = opening.await.expect("窓");
            let nap = |cx: &gpui::AsyncApp, ms| cx.background_executor().timer(Duration::from_millis(ms));
            nap(cx, 1500).await;
            cx.update(open_table);
            let mut t0 = Instant::now();
            if let Some(day) = day {
                if let Some(b) = before {
                    cx.update(|cx| open_scope(cx, &b, "DL2"));
                    let t = Instant::now();
                    while t.elapsed() < LIMIT && cx.update(progressed).full != DAY {
                        nap(cx, 10).await;
                    }
                }
                nap(cx, (set.hop * 1000.) as u64).await;
                t0 = Instant::now();
                cx.update(|cx| open_scope(cx, &day, "DL2"));
            }
            let (trips0, drag0) = (share.trips.load(Ordering::Relaxed), share.dragged.load(Ordering::Relaxed));
            let (mut rows, mut top, mut full, mut hist) = (None, None, None, None);
            let (mut stall, mut worst, mut trips, mut drag) = (0., 0f64, 0, 0);
            while t0.elapsed() < LIMIT && (full.is_none() || hist.is_none()) {
                let t = Instant::now();
                nap(cx, 10).await;
                let late = (t.elapsed().as_secs_f64() - 0.010) * 1000.;
                if full.is_none() && late > 50. {
                    stall += late;
                    worst = worst.max(late);
                }
                let p = cx.update(progressed);
                let at = t0.elapsed().as_secs_f64();
                if p.rows == lots {
                    rows.get_or_insert(at);
                }
                if p.top {
                    top.get_or_insert(at);
                }
                if p.full == lots && full.is_none() {
                    full = Some(at);
                    trips = share.trips.load(Ordering::Relaxed) - trips0;
                    drag = (share.dragged.load(Ordering::Relaxed) - drag0) / 1_000_000;
                }
                if p.work_done && p.full == lots && (!work || p.known > 0) {
                    hist.get_or_insert(at);
                }
            }
            if full.is_none() || hist.is_none() {
                let p = cx.update(progressed);
                eprintln!("{how}: {lots} ロットのはずが、行 {}・そろった {}・履歴 {}", p.rows, p.full, p.known);
            }
            // 値の覚えは 3 秒ごとに書かれる
            nap(cx, 3500).await;
            let known = serde_json::to_vec(&*share.known.lock().unwrap()).unwrap();
            std::fs::write(home.join("known.json"), known).unwrap();
            println!(
                "{}",
                json!({"rows": rows, "top": top, "full": full, "hist": hist, "stall": stall, "worst": worst, "trips": trips, "drag": drag})
            );
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let num = |k: &str, d: usize| opt(k).and_then(|s| s.parse().ok()).unwrap_or(d);
    let set = Set { mbps: num("--mbps", 100) as f64, hop: opt("--hop").and_then(|s| s.parse().ok()).unwrap_or(2.) };
    let (lots, rows) = (num("--lots", 1500), num("--rows", 50_000));
    if let (Some(dir), Some(home), Some(how)) = (opt("--dir"), opt("--home"), opt("--how")) {
        return one(Path::new(&dir), Path::new(&home), args.iter().any(|a| a == "--work"), &how, lots, set);
    }
    let dir = std::env::temp_dir().join(format!("dt-tablebench-{}", std::process::id()));
    make(&dir, lots, rows, num("--heavy", 10));
    let mb = std::fs::read_dir(dir.join("work")).unwrap().flatten().map(|e| e.metadata().unwrap().len()).sum::<u64>() / 1_000_000;
    // 見本のロットの検査番号・材質・調質は、sample::marks が試験のロットと同じにしてある
    println!(
        "見本: {lots} ロット・38 設備 × {rows} 行（{mb} MB。共有は往復 {LAT} ms・同時に {SLOTS} 本・{} MB/秒。日は {} 秒後に選ぶ）",
        set.mbps, set.hop
    );
    println!(
        "| とおり | 行が並ぶ | 1 画面目 | 値がそろう | 履歴がそろう | 止まり 計／最大 ms | 共有の往復 | 割り込み |\n|---|---|---|---|---|---|---|---|"
    );
    for (how, again, when) in
        [("day", false, "日・初めて"), ("next", false, "日・続けて"), ("all", false, "全部・初めて"), ("all", true, "全部・次の起動")]
    {
        for (work, name) in [(false, "実績なし"), (true, "実績あり")] {
            let label = format!("{when}・{name}");
            if opt("--only").is_some_and(|o| !label.contains(&o)) {
                continue;
            }
            let home = dir.join(format!("{how}-{name}"));
            std::fs::create_dir_all(&home).unwrap();
            if again && work {
                // 夜のうちに全部の実績が書き直された
                for e in std::fs::read_dir(dir.join("work")).unwrap().flatten() {
                    let b = std::fs::read(e.path()).unwrap();
                    std::fs::write(e.path(), b).unwrap();
                }
            }
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            c.args(["--how", how, "--lots", &lots.to_string(), "--dir"]).arg(&dir).arg("--home").arg(&home);
            for k in ["--mbps", "--hop"] {
                c.args(opt(k).iter().flat_map(|v| [k, v]));
            }
            if work {
                c.arg("--work");
            }
            let o = c.output().unwrap();
            let out = String::from_utf8_lossy(&o.stdout).into_owned();
            let v: Value = out.lines().last().and_then(|l| serde_json::from_str(l).ok()).unwrap_or_default();
            if v.is_null() {
                eprintln!("{label}: 測れません\n{}", String::from_utf8_lossy(&o.stderr));
            }
            let s = |k: &str| v[k].as_f64().map_or("—".into(), |x| format!("{x:.1} 秒"));
            let ms = |k: &str| v[k].as_f64().unwrap_or(0.);
            let hist = if work { s("hist") } else { "—".into() };
            println!(
                "| {label} | {} | {} | {} | {hist} | {:.0}／{:.0} | {} | {} MB |",
                s("rows"),
                s("top"),
                s("full"),
                ms("stall"),
                ms("worst"),
                v["trips"],
                v["drag"]
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
