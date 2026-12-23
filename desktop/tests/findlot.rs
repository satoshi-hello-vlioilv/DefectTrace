//! ロット番号から検査データのロットを引く（src/findlot.rs）の試験。試験のロット（xtask の fixture）で確かめる:
//! LS3 の 2026/10/25 に同じロット番号（L2610-0042）のロットが 2 つ（22:03・08:15）、DL2 の 2026/10/23 に 1 つ。

use chrono::NaiveDate;
use dt_core::app::App;
use dt_core::config::Config;
use dt_core::findlot::{find, Ask};
use regex::Regex;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

fn setup(tag: &str) -> (Arc<App>, Vec<(String, PathBuf)>, PathBuf) {
    let root = std::env::temp_dir().join(format!("dt-findlot-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fx = root.join("fx");
    xtask::fixture::golden_tree(&fx);
    let roots = vec![("LS3".to_string(), fx.join("LS3")), ("DL2".to_string(), fx.join("DL2"))];
    let cfg = json!({"equipments": roots.iter().map(|(n, p)| json!({"name": n, "path": p})).collect::<Vec<_>>()});
    (App::new(Config::from_value(cfg, &root.join("home")), None), roots, root)
}

fn ask(lot_no: &str, from: Option<(i32, u32, u32)>, to: Option<(i32, u32, u32)>, max_lots: usize) -> Ask {
    let d = |x: (i32, u32, u32)| NaiveDate::from_ymd_opt(x.0, x.1, x.2).unwrap();
    Ask { lot_no: lot_no.into(), from: from.map(d), to: to.map(d), max_lots, part: false, all: false, today: d((2026, 12, 16)) }
}

fn names(v: &Value) -> Vec<String> {
    v["lots"].as_array().unwrap().iter().map(|l| format!("{}:{}", l["eq"].as_str().unwrap(), l["name"].as_str().unwrap())).collect()
}

fn re() -> Regex {
    Regex::new(r"^\d{4}_\d{2}_\d{2}_\d{2}_\d{2}_\d{2}$").unwrap()
}

#[test]
fn finds_the_same_lot_number_newest_first() {
    let (app, roots, root) = setup("same");
    // 今日から 120 日前まで（範囲を書かない）: LS3 の 2 件が新しい順に。小文字・空白でも同じ
    let v = find(&app, &roots, &re(), &ask(" l2610-0042 ", None, None, 3000));
    assert_eq!(names(&v), vec!["LS3:2026_10_25_22_03_53", "LS3:2026_10_25_08_15_00"], "{v}");
    assert_eq!(v["complete"], true);
    assert_eq!(v["lots"][0]["date"], "2026/10/25");
    assert_eq!(v["lots"][0]["time"], "22:03:53");
    // 見つかったら SAME_LOT_DAYS（3 日）前までで止める: 2026/10/23 の DL2 のロットは読む（3 日以内）
    assert_eq!(v["scanned"], 3, "{v}");
    let _ = std::fs::remove_dir_all(root);
}

/// 番号の一部でも見つかる（どのロットかを答えに付ける）。全部の回を探すときは、近い日で止めない
#[test]
fn a_part_of_the_number_finds_lots_when_asked() {
    let (app, roots, root) = setup("part");
    let part = |no: &str, part: bool, all: bool| find(&app, &roots, &re(), &Ask { part, all, ..ask(no, None, None, 3000) });
    assert!(names(&part("0042", false, false)).is_empty(), "いつもは全部の字が合う物だけ（計算の結び付け）");
    let v = part("0042", true, false);
    assert_eq!(names(&v).len(), 2, "{v}");
    assert_eq!(v["lots"][0]["lot_no"], "L2610-0042");
    let v = part("L2610-0042", true, true);
    assert_eq!((names(&v).len(), v["complete"].as_bool()), (2, Some(true)), "{v}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn reads_only_inside_the_date_range() {
    let (app, roots, root) = setup("range");
    // 範囲の外の日のフォルダは開かない（読んだ数 0）
    let v = find(&app, &roots, &re(), &ask("L2610-0042", Some((2026, 9, 1)), Some((2026, 9, 30)), 3000));
    assert_eq!(names(&v), Vec::<String>::new());
    assert_eq!(v["scanned"], 0, "{v}");
    assert_eq!(v["complete"], true);
    // 範囲の中なら見つかる
    let v = find(&app, &roots, &re(), &ask("L2610-0042", Some((2026, 10, 24)), Some((2026, 10, 31)), 3000));
    assert_eq!(names(&v).len(), 2, "{v}");
    assert_eq!(v["scanned"], 2, "DL2 の 10/23 は範囲の外: {v}");
    // 120 日より前のロットは、範囲を書かないと見ない
    let mut a = ask("L2610-0042", None, None, 3000);
    a.today = NaiveDate::from_ymd_opt(2027, 6, 1).unwrap();
    assert_eq!(find(&app, &roots, &re(), &a)["scanned"], 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn unknown_lot_reads_the_range_and_stops_at_the_limit() {
    let (app, roots, root) = setup("limit");
    let v = find(&app, &roots, &re(), &ask("NO-SUCH", None, None, 3000));
    assert_eq!(names(&v), Vec::<String>::new());
    assert_eq!((v["scanned"].as_u64(), v["complete"].as_bool()), (Some(3), Some(true)), "{v}");
    // 上限で止めたら complete は false
    let v = find(&app, &roots, &re(), &ask("NO-SUCH", None, None, 2));
    assert_eq!((v["scanned"].as_u64(), v["complete"].as_bool()), (Some(2), Some(false)), "{v}");
    // 空のロット番号は読まない
    let v = find(&app, &roots, &re(), &ask("  ", None, None, 3000));
    assert_eq!(v["scanned"], 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_api_answers_through_the_app() {
    let (app, _, root) = setup("api");
    let r = app.handle("POST", "/api/findlot", "", br#"{"lot_no": "L2610-0042", "from": "2026-10-01", "to": "2026-10-31"}"#).unwrap();
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(v["lots"].as_array().map(Vec::len), Some(2), "{v}");
    let _ = std::fs::remove_dir_all(root);
}
