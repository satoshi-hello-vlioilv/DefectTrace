//! 作業実績（設備ごとの Parquet）から、ロットごとの設備の履歴を作る・引く時間を測る（画面に出ない改良の根拠）。
//!
//!     cargo run --release --example histbench -- [--rows 100000] [--folder <実績のフォルダ> --pattern 実績_*]
//!
//! folder を書かなければ、見本と同じ 38 設備の Parquet を 1 設備 rows 行ずつ作って測る（本物のフォルダなら、そのまま測る）。
//!   list    登録の一覧（フォルダを見て、名前の決まりに当てる）
//!   index   初めて: 全部の設備を手元へ写し、履歴の索引を作り終えるまで
//!   again   次の起動: 変わっていないことを確かめて、引けるまで
//!   lots    1,000 ロットの履歴を引く
//!   open    1 つの設備を一覧で開く（写し済みの 1 頁目。作業の新しい順）
use dt_core::config::Config;
use dt_core::quality::{sample, Quality};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let rows: u64 = opt("--rows").and_then(|s| s.parse().ok()).unwrap_or(100_000);
    let dir = std::env::temp_dir().join(format!("dt-histbench-{}", std::process::id()));
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("作業の場所");
    let own = opt("--folder").is_none();
    let folder = opt("--folder").map(PathBuf::from).unwrap_or_else(|| dir.join("work"));
    if own {
        let t0 = Instant::now();
        make(&folder, rows);
        println!("見本 38 設備 × {rows} 行: {:.1} 秒で作成", t0.elapsed().as_secs_f64());
    }
    let size: u64 = std::fs::read_dir(&folder).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
    println!("元の大きさ {:.1} MB", size as f64 / 1e6);
    let pattern = opt("--pattern").unwrap_or_else(|| "実績_*".into());
    let cfg = Config::from_value(json!({"quality": {"work_folder": folder}}), &home);
    let list = json!({"sources": [{"key": "work", "name": "作業実績", "role": "work", "place": folder, "pattern": pattern}]});
    let ask = |q: &Quality, m: &str, p: &str, b: Value| -> Value {
        let r = q.handle(m, p, &b, &cfg, &|| None, &|| true).expect("道");
        serde_json::from_slice(&r.body).unwrap_or_default()
    };
    let ready = |q: &Quality| {
        while !ask(q, "POST", "/api/history", json!({"lots": []}))["building"].is_null() {
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let lap = |name: &str, f: &mut dyn FnMut() -> Value| {
        let t0 = Instant::now();
        let v = f();
        println!("{name:<8}{:>9.1} ms", t0.elapsed().as_secs_f64() * 1000.);
        v
    };
    let q = Quality::new(&home);
    ask(&q, "POST", "/api/sources", list);
    let l = lap("list", &mut || ask(&q, "GET", "/api/sources", Value::Null));
    println!("        {} ファイル", l["sources"][0]["parts"]);
    lap("index", &mut || {
        ready(&q);
        Value::Null
    });
    let v = ask(&q, "POST", "/api/history", json!({"lots": []}));
    println!("        読めない実績 {}", v["notes"]);
    drop(q);
    let q = Quality::new(&home);
    lap("again", &mut || {
        ready(&q);
        Value::Null
    });
    let lots: Vec<Value> =
        (0..1000).map(|i| json!({"id": i.to_string(), "key": {"no": format!("L{:07}", i * 37 % rows)}, "at": Value::Null})).collect();
    for _ in 0..3 {
        lap("lots", &mut || ask(&q, "POST", "/api/history", json!({"lots": lots})));
    }
    let part = l["sources"][0]["found"][0]["equips"][0]["name"].clone();
    for _ in 0..2 {
        lap("open", &mut || ask(&q, "POST", "/api/quality", json!({"role": "work", "part": part, "page": 1, "page_size": 200})));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 38 設備に n ロットずつ（どのロットも全部の設備を通る。いちばん重い形）
fn make(folder: &std::path::Path, n: u64) {
    std::fs::create_dir_all(folder).expect("見本の場所");
    let from = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).and_then(|d| d.and_hms_opt(0, 0, 0)).unwrap_or_default();
    let eqs: Vec<(usize, &str)> = sample::PLANT.iter().flat_map(|p| p.1.iter().copied()).enumerate().collect();
    std::thread::scope(|s| {
        for part in eqs.chunks(10) {
            s.spawn(move || {
                for (k, eq) in part {
                    let row = |i: u64| {
                        let at = from + chrono::Duration::minutes((i * 1_440_000 / n.max(1)) as i64 + *k as i64 * 600);
                        (format!("L{i:07}"), at, 40 + (i % 90) as i64, i)
                    };
                    let rows: Vec<sample::Work> = (0..n).map(row).collect();
                    sample::write_parquet(&folder.join(format!("実績_{eq}.parquet")), eq, &rows).expect("見本");
                }
            });
        }
    });
}
