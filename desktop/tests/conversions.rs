//! 変換表の受け口（/api/conversions）を通しで確かめる。
//! - 足す・直す・並べ替える・消すと、同じ PC の表の値にすぐ当たり、履歴から前の形に戻せる
//! - 見ている間にほかの人が直した表・輪になる表・名前の重なる表は、理由を添えて断る（元の形は変わらない）
//! - 取り込みは同じ名前の表を置き換え、無い表を足す。LotScope の「書き出す」のファイルの形もそのまま読める

use dt_core::app::App;
use dt_core::config::Config;
use dt_core::conversions::{conv, parse_file};
use dt_core::formula::{text_of, V};
use serde_json::{json, Value};

fn ask(app: &App, method: &str, path: &str, query: &str, body: Value) -> (u16, Value) {
    let r = app.handle(method, path, query, &serde_json::to_vec(&body).unwrap()).unwrap_or_else(|| panic!("答えが無い: {path}"));
    (r.status, serde_json::from_slice(&r.body).unwrap())
}

fn code(name: &str, pairs: &[(&str, &str)]) -> Value {
    let rows: Vec<Value> = pairs.iter().map(|(a, b)| json!({"when": {"処置": [{"op": "eq", "v": [a]}]}, "out": b})).collect();
    json!({"name": name, "inputs": [{"name": "処置", "type": "text", "columns": ["処置"]}], "rows": rows,
           "other": "=[処置]", "apply": {"mode": "replace"}})
}

fn names(v: &Value) -> Vec<&str> {
    v["tables"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect()
}

#[test]
fn tables_are_saved_refused_and_brought_back() {
    let root = std::env::temp_dir().join(format!("dt-conv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("share")).unwrap();
    let app = App::new(Config::from_value(json!({"equipments": [], "update_source": root.join("share")}), &root.join("_home")), None);
    let ok = |m: &str, p: &str, q: &str, b: Value| {
        let (s, v) = ask(&app, m, p, q, b);
        assert_eq!(s, 200, "{m} {p}: {v}");
        v
    };

    // 足すと、すぐ効く
    let v = ok("POST", "/api/conversions", "", json!({"table": code("処置", &[("保留", "保")])}));
    let id = v["id"].as_str().unwrap().to_string();
    let hit = |x: &str| conv(&[V::s("処置"), V::s(x)]);
    assert_eq!(text_of(&hit("保留")), "保");
    assert_eq!(text_of(&hit("廃却")), "廃却", "どれにも当たらなければ元の値");

    // 直す。古い形を見て直した人は断る（後から書いた方で消さない）
    let mut t = v["tables"][0].clone();
    let base = t["at"].as_str().unwrap().to_string();
    t["rows"][0]["out"] = json!("留");
    let v = ok("POST", "/api/conversions", "", json!({"table": t, "base": base}));
    assert_eq!(text_of(&hit("保留")), "留");
    t["rows"][0]["out"] = json!("別の人");
    let (s, e) = ask(&app, "POST", "/api/conversions", "", json!({"table": t, "base": base}));
    assert_eq!(s, 400, "{e}");
    assert_eq!(ok("GET", "/api/conversions", "", Value::Null)["tables"], v["tables"], "断ったときは変わらない");

    // 同じ名前・輪になる読み方は断る
    let (s, e) = ask(&app, "POST", "/api/conversions", "", json!({"table": code("処置", &[("a", "b")])}));
    assert_eq!(s, 400, "{e}");

    // 並べ替え・消す・履歴から戻す
    let v = ok("POST", "/api/conversions", "", json!({"table": code("二つ目", &[("手入れ", "手")])}));
    let id2 = v["id"].as_str().unwrap().to_string();
    assert_eq!(names(&ok("POST", "/api/conversions/order", "", json!({"ids": [id2, id]}))), ["二つ目", "処置"]);
    assert_eq!(names(&ok("DELETE", "/api/conversions", &format!("id={id}"), Value::Null)), ["二つ目"]);
    assert!(text_of(&hit("保留")).is_empty(), "消した表はすぐ効かなくなる");
    let h = ok("GET", "/api/conversions/history", &format!("id={id}"), Value::Null);
    let p = &h["points"][0];
    assert_eq!((p["name"].as_str(), &p["after"]), (Some("処置"), &Value::Null), "いちばん新しい履歴は消したこと: {p}");
    let v = ok("POST", "/api/conversions/back", "", json!({"no": p["no"]}));
    assert!(names(&v).contains(&"処置"));
    assert_eq!(text_of(&hit("保留")), "留", "消す前の形に戻る");

    // 取り込み: 同じ名前は置き換え・無い物は足す（書き出したファイルをそのまま読む）
    let file = json!({"tables": [code("処置", &[("保留", "取")]), code("三つ目", &[("格下げ", "格")])]});
    let got = parse_file(&file.to_string()).unwrap();
    let v = ok("POST", "/api/conversions/import", "", json!({"tables": got}));
    assert_eq!(v["tables"].as_array().unwrap().len(), 3);
    assert_eq!(text_of(&hit("保留")), "取");
    // 別の PC（同じ共有）でも同じ表
    let other = App::new(Config::from_value(json!({"equipments": [], "update_source": root.join("share")}), &root.join("_home2")), None);
    assert_eq!(ask(&other, "GET", "/api/conversions", "", Value::Null).1["tables"], v["tables"]);
    let _ = std::fs::remove_dir_all(&root);
}
