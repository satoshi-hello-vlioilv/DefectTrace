//! 画像の一致率（POST /api/likeness）: 見本のロット（転写した 5 組・同じロールの傷の列）を作り、問い合わせの答えを確かめる。
use dt_core::{app::App, config::Config, likeness::bench::sample};
use serde_json::{json, Value};
use xtask::fixture::{make_spots, Spot};

fn ask(app: &App, method: &str, path: &str, q: &str, b: Value) -> Value {
    let body = if b.is_null() { vec![] } else { b.to_string().into_bytes() };
    serde_json::from_slice(&app.handle(method, path, q, &body).unwrap().body).unwrap()
}

#[test]
fn transfers_and_roll_marks_stand_out() {
    let dir = std::env::temp_dir().join(format!("dt-like-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let spots: Vec<Spot> = sample()
        .into_iter()
        .map(|p| Spot { side: p.front as i64, x: p.x, y: p.y, kind: p.kind, size: p.size, px: (p.image.w, p.image.h, p.image.px) })
        .collect();
    let lot = make_spots(&dir, "2026_10_25_22_03_53", &spots).display().to_string();
    let app = App::new(Config::from_value(json!({}), &dir.join("home")), None);
    let q = format!("lot={}&g=img", dt_core::app::quote(&lot));

    let p = ask(&app, "GET", "/api/pairs", &format!("{q}&tol=5"), Value::Null);
    let pairs = p["pairs"].as_array().unwrap();
    let ids: Vec<Value> = pairs.iter().map(|x| json!([x[0], x[1]])).collect();
    let a = ask(&app, "POST", "/api/likeness", "", json!({"lot": lot, "g": "img", "pairs": ids}));
    let got = a["pairs"].as_array().unwrap();
    assert_eq!(got.len(), pairs.len(), "聞いた組と同じ数・同じ並び");
    let total = |i: usize| got[i][0].as_i64().unwrap_or(-1);
    // 後ろの 7 枚は、何枚にも写った大きな汚れ（下で見る）
    let n = spots.len();
    let big = |v: &Value| v["pairs"].as_array().unwrap().iter().filter(|x| x[0].as_u64().unwrap() as usize >= n - 7).count();
    // 転写した 5 組（長さ差 12.9 m）はどれも 80% 以上で、同じ基準のほかの候補より高い
    let (mut seen, mut top) = (0, 0);
    for (i, x) in pairs
        .iter()
        .enumerate()
        .filter(|(i, x)| ids[*i][0].as_u64().unwrap() < n as u64 - 7 && (x[3].as_f64().unwrap() - 12.9).abs() < 0.01)
    {
        let rest = pairs.iter().enumerate().filter(|(j, y)| *j != i && y[0] == x[0]).map(|(j, _)| total(j)).max().unwrap_or(-1);
        assert!(total(i) >= 80, "転写した組 {x}: {}%", total(i));
        seen += 1;
        top += (total(i) > rest) as usize;
    }
    assert_eq!((seen, top), (5, 5));

    // 大きな汚れは、表で 4 枚・裏で 3 枚に写っている。1 つと数えると、4×3 の組が 1 組になり、ほかの組は変わらない
    let g = ask(&app, "GET", "/api/bursts", &q, Value::Null);
    let mut ids: Vec<Vec<i64>> =
        (g["groups"].as_array().unwrap().iter()).map(|v| v.as_array().unwrap().iter().map(|i| i.as_i64().unwrap()).collect()).collect();
    ids.iter_mut().for_each(|v| v.sort());
    ids.sort();
    assert_eq!(ids, [(n as i64 - 7..n as i64 - 3).collect::<Vec<_>>(), (n as i64 - 3..n as i64).collect()], "連写の組");
    let one = ask(&app, "GET", "/api/pairs", &format!("{q}&tol=5&one=1"), Value::Null);
    assert!(big(&p) >= 10 && big(&one) == 1, "まとめる前 {} 組・後 {} 組", big(&p), big(&one));
    assert_eq!(one["pairs"].as_array().unwrap().len(), pairs.len() - big(&p) + 1);
    assert_eq!((one["nf"].as_u64().unwrap() + 3, one["nb"].as_u64().unwrap() + 2), (p["nf"].as_u64().unwrap(), p["nb"].as_u64().unwrap()));
    assert!(one["defects"].as_array().unwrap().iter().any(|d| d["shots"] == 4));

    let p = ask(&app, "GET", "/api/pitch", &format!("{q}&tol=5&ytol=0.06&n=3&pmin=0.1&skip=0"), Value::Null);
    let chains = p["chains"].as_array().unwrap();
    let ids: Vec<Vec<&Value>> = chains.iter().map(|c| c["members"].as_array().unwrap().iter().map(|m| &m["i"]).collect()).collect();
    let a = ask(&app, "POST", "/api/likeness", "", json!({"lot": lot, "g": "img", "chains": ids}));
    let of = |pitch: f64| chains.iter().position(|c| (c["pitch"].as_f64().unwrap() - pitch).abs() < 0.03).expect("列がある");
    let (roll, chance) = (&a["chains"][of(1.571)], &a["chains"][of(2.204)]);
    assert!(roll["total"].as_i64() > chance["total"].as_i64(), "同じロールの傷 {roll}・たまたまの列 {chance}");
    let m: Vec<i64> = roll["members"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap_or(-1)).collect();
    assert_eq!(m.iter().enumerate().min_by_key(|x| x.1).unwrap().0, 4, "混じった別物（5 番目）がいちばん低い: {m:?}");

    // 見比べる絵: 欠陥 2 つを同じ縮尺・向きで切り出す・重ねる
    let (i, w) = (&json!(0), &json!(3));
    for more in ["", "&flip=1", "&flip=3&over=front"] {
        let r = app.handle("GET", "/api/likeness/img", &format!("{q}&i={i}&with={w}{more}"), &[]).unwrap();
        let im = dt_core::thumb::decode(&r.body).expect("絵が読める");
        assert_eq!((r.status, im.w, im.h), (200, 320, 320));
    }
    assert_eq!(app.handle("GET", "/api/likeness/img", &format!("{q}&i=0&with=99999"), &[]).unwrap().status, 404);

    let bad = app.handle("POST", "/api/likeness", "", b"{}").unwrap();
    assert_eq!(bad.status, 400);
    let none = ask(&app, "POST", "/api/likeness", "", json!({"lot": lot, "pairs": [[0, 99999], [0]], "chains": [[], [0]]}));
    assert_eq!(none["pairs"], json!([null, null]), "無い欠陥は比べられない");
    assert_eq!(none["chains"], json!([{"total": null, "members": []}, {"total": null, "members": [null]}]));
    let _ = std::fs::remove_dir_all(&dir);
}
