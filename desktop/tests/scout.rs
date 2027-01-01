//! 新しいロットの下見（src/scout。`POST /api/scout`）を、本物の形のロットのフォルダで通す。
//! 裏に出ていた周期の欠陥（DL2 の形のロット）が、途中から表の同じ幅位置に移る設備を作り、移った後のロットで「続き」を言うことを見る。

use dt_core::app::App;
use dt_core::config::Config;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn scout(app: &App, lot: &Path) -> Value {
    let p = lot.display().to_string();
    let r = app.handle("POST", "/api/scout", "", json!({"paths": [p]}).to_string().as_bytes()).unwrap();
    serde_json::from_slice::<Value>(&r.body).unwrap()[&p].clone()
}

#[test]
fn a_lane_that_started_is_told_with_the_lot_to_compare() {
    let root = std::env::temp_dir().join(format!("dt-scout-{}", std::process::id()));
    let fx = root.join("fx");
    let day = |d: usize| format!("2026_10_{d:02}_08_00_00");
    let lots: Vec<PathBuf> = (1..=10)
        .map(|d| match d {
            1..=6 => xtask::fixture::make_dl2(&fx, &day(d), "LS3", 0),
            _ => xtask::fixture::make_ls3(&fx, &day(d), 1, 1, 16, 16, false),
        })
        .collect();
    let cfg = json!({"equipments": [{"name": "LS3", "path": fx.join("LS3")}]});
    let app = App::new(Config::from_value(cfg, &root.join("home")), None);
    let before: Vec<PathBuf> = app.before(&lots[9], 3, 45);
    assert_eq!(before, [lots[8].clone(), lots[7].clone(), lots[6].clone()], "前のロットだけを、新しい順に");

    let v = scout(&app, &lots[9]);
    assert_eq!(v["base"], 9, "{v}");
    let lane = v["found"].as_array().unwrap().iter().find(|f| f["what"] == "lane").unwrap_or_else(|| panic!("{v}"));
    assert_eq!((lane["lots"].as_i64(), lane["side"].as_i64()), (Some(4), Some(0)), "{v}");
    assert!((lane["x0"].as_f64().unwrap()..=lane["x1"].as_f64().unwrap()).contains(&(812.0 - 1650.0 / 2.0)), "板の中央から: {v}");
    assert_eq!(lane["prev"], lots[8].display().to_string(), "{v}");
    assert_eq!(scout(&app, &lots[9]), v, "2 度目は覚えから、同じ答え");
    // 2 ロット目では、まだ続きと言わない
    let v = scout(&app, &lots[7]);
    assert!(v["found"].as_array().unwrap().iter().all(|f| f["what"] != "lane"), "{v}");
    assert!(scout(&app, &fx.join("LS3").join("2026_10_30_08_00_00"))["error"].is_string(), "無いロットは、わけを返す");
    let _ = std::fs::remove_dir_all(root);
}
