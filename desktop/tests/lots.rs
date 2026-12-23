//! ロットをまたぐ機能と、この PC の印の試験（版 5.8.0）: 確認の印と所見（ロット表・紙面・貼り付ける絵に出る）・
//! 新しいロットの読み直し・2 つのロットの比較・傾向の列・共有の仕分けグループ。試験のロットは xtask の fixture。

use dt_core::app::App;
use dt_core::config::Config;
use dt_core::marks;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

struct Lab {
    root: PathBuf,
    app: Arc<App>,
    /// LS3 22:03（画像あり）・LS3 08:15（画像なし）・DL2（表裏の番号が逆）
    lots: Vec<String>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn app_at(root: &std::path::Path, home: &str) -> Arc<App> {
    let fx = root.join("fx");
    let eq = |n: &str| json!({"name": n, "path": fx.join(n)});
    // 共有の置き場（update_source の下のアプリのフォルダ）
    std::fs::create_dir_all(root.join("share")).unwrap();
    App::new(Config::from_value(json!({"equipments": [eq("LS3"), eq("DL2")], "update_source": root.join("share")}), &root.join(home)), None)
}

fn lab(tag: &str) -> Lab {
    let root = std::env::temp_dir().join(format!("dt-lots-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let lots = xtask::fixture::golden_tree(&root.join("fx")).iter().map(|p| p.display().to_string()).collect();
    let app = app_at(&root, "home");
    Lab { root, app, lots }
}

fn ask(app: &App, m: &str, p: &str, b: Value) -> Result<Value, String> {
    let r = app.handle(m, p, "", &serde_json::to_vec(&b).unwrap()).unwrap();
    let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    if r.status == 200 {
        Ok(v)
    } else {
        Err(v["error"].as_str().unwrap_or("").to_string())
    }
}

#[test]
fn marks_show_in_the_table_and_on_paper() {
    let l = lab("marks");
    let id = marks::id("LS3", "2026_10_25_22_03_53");
    let cols = json!([{"file": "@mark", "key": "state"}, {"file": "@mark", "key": "notes"}]);
    let row = |cached: bool| {
        ask(&l.app, "POST", "/api/lotrows", json!({"paths": [l.lots[0]], "cols": cols, "cached": cached})).unwrap()[&l.lots[0]].clone()
    };
    assert_eq!(row(true), json!(["未確認", ""]), "読む前でも答える");
    ask(&l.app, "POST", "/api/marks/lot", json!({"ids": [id], "state": "warn"})).unwrap();
    ask(&l.app, "POST", "/api/marks/note", json!({"id": id, "g": "img", "key": "0000/0.bmp", "text": "端の汚れ"})).unwrap();
    assert_eq!(row(false), json!(["要注意", "端の汚れ"]), "付けたらすぐ変わる（値の覚えに残らない）");
    let body = json!({"lot": l.lots[0], "images": ["0000/0.bmp", "0000/1.bmp"]});
    let doc = ask(&l.app, "POST", "/api/report/layout", body).unwrap().to_string();
    assert!(doc.contains("所見: 端の汚れ") && doc.contains("要注意"), "{doc}");
    let cols = ask(&l.app, "POST", "/api/lotcols", json!({"paths": [l.lots[0]]})).unwrap();
    assert!(cols.as_array().unwrap().iter().any(|c| c["id"] == "@mark|state"));
}

#[test]
fn a_picture_to_paste_keeps_the_pixels() {
    let l = lab("clip");
    let png = |b: Value| {
        let r = l.app.handle("POST", "/api/clip", "", &serde_json::to_vec(&b).unwrap()).unwrap();
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        if let Ok(d) = std::env::var("DT_CLIP_SAMPLE") {
            std::fs::write(PathBuf::from(d).join(format!("clip-{}-{}.png", b["images"].as_array().unwrap().len(), b["info"])), &r.body)
                .unwrap();
        }
        dt_core::thumb::decode(&r.body).unwrap()
    };
    let raw = png(json!({"lot": l.lots[0], "images": ["0000/0.bmp"], "info": false}));
    assert_eq!((raw.w, raw.h), (96, 72), "画像だけなら原寸");
    let id = marks::id("LS3", "2026_10_25_22_03_53");
    ask(
        &l.app,
        "POST",
        "/api/marks/note",
        json!({"id": id, "g": "img", "key": "0000/0.bmp", "text": "端の汚れ。前のロットにも同じ位置に出ている"}),
    )
    .unwrap();
    let one = png(json!({"lot": l.lots[0], "images": ["0000/0.bmp"]}));
    // 5 倍（420 px 以上になる整数倍）の 1 画素ずつが、絵のどこかに欠けずにある
    let gray = |r: &dt_core::thumb::Raster, x: usize, y: usize| r.px[(y * r.w + x) * r.ch];
    let found = (0..one.h - 72 * 5).any(|y| {
        (0..one.w - 96 * 5)
            .any(|x| (0..72 * 96).step_by(7).all(|i| gray(&one, x + (i % 96) * 5 + 2, y + (i / 96) * 5 + 2) == gray(&raw, i % 96, i / 96)))
    });
    assert!(found, "{}×{}", one.w, one.h);
    let four = png(json!({"lot": l.lots[0], "images": ["0000/0.bmp", "0000/1.bmp", "0000/2.bmp", "0000/3.bmp"]}));
    assert!(four.w > one.w && four.h > one.h);
    assert!(ask(&l.app, "POST", "/api/clip", json!({"lot": l.lots[0], "images": []})).is_err());
}

#[test]
fn a_lot_still_being_written_is_read_again() {
    let l = lab("fresh");
    let f = |b: Value| ask(&l.app, "POST", "/api/lotsum", b).unwrap()[&l.lots[1]]["flags"]["insp_state"].clone();
    let full = f(json!({"paths": [l.lots[1]]}));
    let p = PathBuf::from(&l.lots[1]).join("INSP_INFO.dat");
    let p = if p.exists() { p } else { p.with_extension("DAT") };
    std::fs::remove_file(&p).unwrap();
    assert_eq!(f(json!({"paths": [l.lots[1]]})), full, "ふだんは覚えから答える");
    assert_ne!(f(json!({"paths": [l.lots[1]], "fresh": true})), full);
}

#[test]
fn two_lots_are_compared_by_the_name_of_the_side() {
    let l = lab("compare");
    let same = ask(&l.app, "POST", "/api/compare", json!({"a": l.lots[0], "b": l.lots[0], "tol": 5})).unwrap();
    let n = same["a"]["points"].as_array().unwrap().len();
    assert!(n > 0 && same["a"]["len_m"].as_f64().unwrap() > 0.0 && same["a"]["width"].as_f64().unwrap() > 0.0, "{}", same["a"]["width"]);
    let hit: usize = same["lanes"].as_array().unwrap().iter().map(|x| x["na"].as_u64().unwrap() as usize).sum();
    assert_eq!(hit, n, "同じロットどうしなら、全部の欠陥が続いている");
    // 画像の無いロット・表裏の番号が逆の設備とも比べられる
    let v = ask(&l.app, "POST", "/api/compare", json!({"a": l.lots[0], "b": l.lots[2]})).unwrap();
    for (k, lot) in [("a", &l.lots[0]), ("b", &l.lots[2])] {
        let info = l.app.lot_info(lot).unwrap();
        assert!(info.is_object());
        for p in v[k]["points"].as_array().unwrap() {
            assert!(p[2] == 0 || p[2] == 1);
        }
    }
    assert!(ask(&l.app, "POST", "/api/compare", json!({"a": l.lots[0]})).unwrap_err().contains("比べるロット"));
}

#[test]
fn the_trend_column_adds_up_to_the_number_of_defects() {
    let l = lab("trend");
    let cols = json!([{"file": "@class", "key": "*"}, {"file": "@check", "key": "defects"}]);
    let v = ask(&l.app, "POST", "/api/lotrows", json!({"paths": l.lots, "cols": cols})).unwrap();
    for p in &l.lots {
        let kinds = dt_core::trend::kinds_of(v[p][0].as_str().unwrap());
        assert_eq!(kinds.iter().map(|k| k.n).sum::<i64>().to_string(), v[p][1].as_str().unwrap());
        assert!(kinds.iter().all(|k| ![&k.name, &k.color, &k.mark].iter().any(|x| x.is_empty())), "{kinds:?}");
    }
}

#[test]
fn shared_groups_keep_what_others_added() {
    let l = lab("share");
    let other = app_at(&l.root, "home2");
    let ex = |k: &str| json!({"lot": "/x", "g": "img", "key": k, "feat": {"img:mean": 1.0}});
    let share = |a: &App, b: Value| ask(a, "POST", "/api/classes/share", b);
    let g = json!({"id": "g1", "name": "汚れ", "look": 0, "examples": [ex("0000/0.bmp")], "future": 1});
    share(&l.app, json!({"group": g})).unwrap();
    let seen = ask(&other, "GET", "/api/classes/share", Value::Null).unwrap();
    assert_eq!((&seen["groups"][0]["name"], &seen["groups"][0]["future"]), (&json!("汚れ"), &json!(1)), "{seen}");
    // 2 台が同じ時に足しても、どちらの見本も残る
    share(&other, json!({"id": "g1", "add": [ex("0000/1.bmp")]})).unwrap();
    let v = share(&l.app, json!({"id": "g1", "add": [ex("0000/2.bmp")], "remove": [ex("0000/0.bmp")], "name": "油汚れ"})).unwrap();
    let keys: Vec<&str> = v["groups"][0]["examples"].as_array().unwrap().iter().map(|e| e["key"].as_str().unwrap()).collect();
    assert_eq!((keys, v["groups"][0]["name"].as_str()), (vec!["0000/1.bmp", "0000/2.bmp"], Some("油汚れ")));
    // 続けて送った直しは、どれも残る（読んで書く間に割り込まない）
    std::thread::scope(|s| {
        for i in 3..11 {
            let (share, app, ex) = (&share, &l.app, &ex);
            s.spawn(move || share(app, json!({"id": "g1", "add": [ex(&format!("0000/{i}.bmp"))]})).unwrap());
        }
    });
    // 自分だけに戻すと、ほかの人が足した見本ごと返る
    let v = share(&other, json!({"id": "g1", "delete": true})).unwrap();
    assert_eq!((v["was"]["examples"].as_array().unwrap().len(), v["groups"].as_array().unwrap().len()), (10, 0));
    assert!(share(&l.app, json!({"id": "g1", "add": []})).unwrap_err().contains("ほかの人"));
}
