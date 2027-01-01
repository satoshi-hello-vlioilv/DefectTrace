//! 新しいロットの下見（src/scout。画面の「気づき」）の、空振りと見落とし・かかる時間を測る。
//!
//!     cargo run --release --example scoutbench [種の数=5] [ロットの数=300]
//!     cargo run --release --example scoutbench -- --sweep          基準を変えながら比べる
//!     cargo run --release --example scoutbench -- --real <設定の作業場所> <設備のフォルダ> [ロットの数=200]
//!         実データで: 札の付く割合・理由ごとの数・この PC の「要注意」の印との重なりを数える（読むだけ。答えは作業場所の覚えに残る）
//!
//! 空振り: 何も植えていないロットのうち、札の付いた割合。見落とし: 植えた異常のうち、言えなかった割合。
use dt_core::scout::bench::{evaluate, Score, PLANTS};
use dt_core::scout::{Bars, BARS};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

fn line(name: &str, s: &Score) {
    let pc = |x: (usize, usize)| format!("{:>5.1}%（{}/{}）", Score::rate(x) * 100.0, x.0, x.1);
    println!(
        "  {name:<6} 空振り {:>4.1}%（{}/{}。続き {}・ピッチ {}・多い {}）  言えた: 続き {} ピッチ {} 多い {}",
        s.false_alarm() * 100.0,
        s.noisy,
        s.quiet,
        s.noise[0],
        s.noise[1],
        s.noise[2],
        pc(s.lane),
        pc(s.pitch),
        pc(s.many)
    );
}

/// 設備 × 種を、芯の数だけ並べて数える。→ 設備ごと
fn run(bars: &Bars, seeds: u64, lots: usize) -> Vec<Score> {
    let jobs: Vec<(usize, u64)> = (0..PLANTS.len()).flat_map(|p| (1..=seeds).map(move |s| (p, s))).collect();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![Score::default(); PLANTS.len()]);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| {
                while let Some(&(p, seed)) = jobs.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let got = evaluate(&PLANTS[p], lots, seed, bars);
                    out.lock().unwrap()[p].add(&got);
                }
            });
        }
    });
    out.into_inner().unwrap()
}

fn sum(v: &[Score]) -> Score {
    v.iter().fold(Score::default(), |mut a, s| {
        a.add(s);
        a
    })
}

fn real(home: &str, root: &str, n: usize) {
    use dt_core::{app::App, config::Config, lotlist, marks};
    let cfg = Config::from_value(serde_json::json!({"equipments": [{"name": "REAL", "path": root}]}), std::path::Path::new(home));
    let app = App::new(cfg, None);
    let re = regex::Regex::new(r"^\d{4}_\d{2}_\d{2}_\d{2}_\d{2}_\d{2}$").unwrap();
    let lots = lotlist::lots_under(std::path::Path::new(root), &re, 6, &|| false);
    let states = app.marks.all();
    let warned = |name: &str| {
        states["lots"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(id, v)| id.ends_with(&format!("|{name}")) && v["state"] == marks::STATES[1].0)
    };
    let (mut tagged, mut warn, mut both, mut bad, mut seen) = (0, 0, 0, 0, 0);
    let mut by = std::collections::BTreeMap::<String, usize>::new();
    let t = Instant::now();
    for l in lots.iter().take(n) {
        let (p, name) = (l.display().to_string(), dt_core::lot::name_of(l));
        let v = dt_core::scout::api(&app, std::slice::from_ref(&p))[&p].clone();
        let Some(found) = v["found"].as_array() else {
            bad += 1;
            continue;
        };
        seen += 1;
        let w = warned(&name);
        (tagged, warn, both) = (tagged + !found.is_empty() as usize, warn + w as usize, both + (w && !found.is_empty()) as usize);
        for f in found {
            *by.entry(f["what"].as_str().unwrap_or("").into()).or_default() += 1;
            println!("{name}{} {}", if w { " 要注意" } else { "" }, f["text"].as_str().unwrap_or(""));
        }
    }
    app.lotstore.save();
    println!("\n{seen} ロット（読めない {bad}）・札の付いた {tagged}（{:.1}%）・理由 {by:?}", tagged as f64 * 100.0 / seen.max(1) as f64);
    println!(
        "要注意の印 {warn} ロットのうち、札の付いた {both}・1 ロット {:.0} ms",
        t.elapsed().as_millis() as f64 / (seen + bad).max(1) as f64
    );
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().map(String::as_str) == Some("--real") {
        let (Some(home), Some(root)) = (a.get(1), a.get(2)) else {
            eprintln!("--real <設定の作業場所> <設備のフォルダ> [ロットの数]");
            std::process::exit(2);
        };
        return real(home, root, a.get(3).and_then(|s| s.parse().ok()).unwrap_or(200));
    }
    if a.first().map(String::as_str) == Some("--sweep") {
        for lane in [4.0, 5.0, 6.0, 8.0, 10.0] {
            line(&format!("続き{lane}"), &sum(&run(&Bars { lane, ..BARS }, 2, 200)));
        }
        for pitch in [-1.0, -2.0, -3.0, -4.0] {
            line(&format!("周期{pitch}"), &sum(&run(&Bars { pitch, ..BARS }, 2, 200)));
        }
        for (ratio, kind_ratio, rank) in
            [(2.0, 3.0, 0.1), (3.0, 4.0, 0.05), (3.0, 5.0, 0.05), (3.0, 4.0, 0.0), (4.0, 5.0, 0.05), (4.0, 6.0, 0.05)]
        {
            line(&format!("多{ratio}/{kind_ratio}/{rank}"), &sum(&run(&Bars { ratio, kind_ratio, rank, ..BARS }, 2, 200)));
        }
        return;
    }
    let (seeds, lots) = (a.first().and_then(|s| s.parse().ok()).unwrap_or(5), a.get(1).and_then(|s| s.parse().ok()).unwrap_or(300));
    println!("{seeds} 種 × {lots} ロット（基準 {BARS:?}）");
    let t = Instant::now();
    let each = run(&BARS, seeds, lots);
    for (p, s) in PLANTS.iter().zip(&each) {
        line(p.name, s);
    }
    line("全部", &sum(&each));
    println!(
        "  1 ロットの計算 {:.2} ms（並べて走らせた合計）",
        t.elapsed().as_secs_f64() * 1000.0 / (seeds as usize * lots * PLANTS.len()) as f64
    );
}
