//! 転写距離・ピッチ計算（src/calc.rs）が LotScope と同じ答えか（評価関数）。
//!
//! 出どころ: LotScope（github の satoshi-hello-vlioilv/lotscope。版 3.224.0・コミット a85ead7）の
//! - 焼いた答え `desktop/tests/baked/calc.json`（LotScope の窓が POST /api/calculate に答えた物。版 3.115.0 の bless。4.7 MB）から、
//!   答えが 200 の本文と答えの指紋・誤りの本文を抜いた物 → `tests/fixtures/lotscope_calc.json`
//!   （抜き出しは下の `extract`。LotScope を手元に置き `DT_LOTSCOPE=<lotscope> cargo test --test lotscope_calc -- --ignored extract`。
//!   抜くときに、自分の答えと LotScope の答えを数ごとに比べた結果〈同じビットの数・最大の差〉も出す）
//! - 人が手で確かめた値の事例の表 `program/tests/fixtures/calc_cases.json` の写し → `tests/fixtures/lotscope_calc_cases.json`
//!
//! 突き合わせ: 場面（マスタのファイルと設定 calculation）ごとに本文 {lot, inputs} を calc::calculate に当て、答えを鍵の順にそろえた字の
//! 指紋（SHA-256 の頭 16 桁。数は 0 と 0.0 を分け、小数は同じビットなら同じ字）が LotScope の答えと同じか。
//! 比べない 200 の答え（抜くときに外す。数は about に書く）: LotScope だけが持つ形（工程が組の並び・空の字〈Python の dict() の読み方〉、
//! i64 に入らない整数〈答えに桁のまま出る〉、NaN の字のある本文〈JSON でない〉）。
//! 誤りの本文（LotScope が 400 で答えた物）は、落ちずに Err か答えを返すことだけを見る（言葉は LotScope と違う日本語）。

use dt_core::calc::{calculate, Settings};
use dt_core::config::Config;
use dt_core::masters::Masters;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const FIXTURE: &str = "tests/fixtures/lotscope_calc.json";

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// 鍵の順にそろえた字（serde の表の順に頼らない）
fn canon(v: &Value, out: &mut String) {
    match v {
        Value::Object(o) => {
            let mut ks: Vec<&String> = o.keys().collect();
            ks.sort();
            out.push('{');
            for (i, k) in ks.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap());
                out.push(':');
                canon(&o[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canon(x, out);
            }
            out.push(']');
        }
        x => out.push_str(&serde_json::to_string(x).unwrap()),
    }
}

fn print(v: &Value) -> String {
    use sha2::Digest;
    let mut s = String::new();
    canon(v, &mut s);
    format!("{:x}", sha2::Sha256::digest(s.as_bytes()))[..16].to_string()
}

/// 場面のマスタ: マスタのファイル（無ければ無いまま）を作業フォルダに置き、DefectTrace の読み方（masters::Masters）で読む
fn masters_of(fx: &Value, sc: &Value, dir: &Path) -> Masters {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    for name in ["equipment_master", "roll_master"] {
        if let Some(h) = sc[name].as_str() {
            std::fs::write(dir.join(format!("{name}.json")), fx["files"][h].as_str().unwrap()).unwrap();
        } else if name == "equipment_master" {
            // LotScope は無いマスタを空として読む（DefectTrace は設備マスタの無い置き場を飛ばす: masters::Masters::load_from）
            std::fs::write(dir.join("equipment_master.json"), "[]").unwrap();
        }
    }
    Masters::load_from(dir.to_str().unwrap(), &[], None)
}

fn work(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("dt-lotscope-calc-{}-{name}", std::process::id()))
}

/// 抜いた表の事例を場面ごとに当てる: (場面, 事例, 答え)
fn run_all(fx: &Value, mut each: impl FnMut(&Value, &Value, Result<Value, String>)) {
    let base = work("run");
    for (si, sc) in fx["scenarios"].as_array().unwrap().iter().enumerate() {
        let m = masters_of(fx, sc, &base.join(si.to_string()));
        let s = Settings::from_value(&sc["calculation"]);
        for c in fx["cases"].as_array().unwrap().iter().filter(|c| c["s"] == json!(si)) {
            let body = &fx["bodies"][c["body"].as_str().unwrap()];
            let r = match (body.get("lot"), body.get("inputs")) {
                (Some(lot), Some(inputs)) => calculate(&s, &m, lot, inputs),
                _ => Err("lot・inputs がありません".into()),
            };
            each(sc, c, r);
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn answers_match_lotscope() {
    let fx: Value = serde_json::from_slice(&std::fs::read(manifest().join(FIXTURE)).unwrap()).unwrap();
    let (mut n, mut same, mut errs, mut bad) = (0, 0, 0, vec![]);
    // Windows の pow は最後の桁が glibc と違う歩がある（2 乗は C の pow のまま: LotScope と同じ決め）。その歩は Windows の答え want_nt と比べる
    let want_of = |c: &Value| c.get("want_nt").filter(|_| cfg!(windows)).unwrap_or(&c["want"]).as_str().map(str::to_string);
    let nt = fx["cases"].as_array().unwrap().iter().filter(|c| c.get("want_nt").is_some()).count();
    assert!(nt > 0, "Windows の上書き（want_nt）が無い。extract を流し直す");
    run_all(&fx, |sc, c, r| match want_of(c) {
        Some(want) => {
            n += 1;
            match r {
                Ok(v) if print(&v) == want => same += 1,
                Ok(_) => bad.push(format!("{} / {}: 答えが違う", sc["name"], c["name"])),
                Err(e) => bad.push(format!("{} / {}: 計算できない {e}", sc["name"], c["name"])),
            }
        }
        // 誤りの本文: 落ちなければよい（Err の数を数える）
        None => errs += r.is_err() as usize,
    });
    println!("LotScope の 200 の答え {n} 件を突き合わせ、{same} 件が同じ。誤りの本文のうち Err を返した物 {errs} 件");
    assert!(n >= 300, "突き合わせが少ない: {n}");
    assert!(bad.is_empty(), "{} 件の食い違い（LotScope を手元に置いて extract を流すと数ごとの差が出る）:\n{}", bad.len(), bad.join("\n"));
}

// ---------------------------------------------------------------- 人の事例の表（LotScope の tests/calc_cases.rs と同じ読み方）

/// 見本 L6183D0
fn lot_l6183d0(unwind: &str) -> Value {
    let rows: [(&str, f64, f64, f64, i64, i64, i64); 10] = [
        ("HOT", 7.0, 1200.0, 6214.0, 1, 0, 0),
        ("L-1", 3.6, 1200.0, 6214.0, 1, 0, 0),
        ("L-1", 2.2, 1200.0, 6214.0, 1, 0, 0),
        ("L-1", 1.3, 1200.0, 6214.0, 1, 0, 0),
        ("L-2", 0.8, 1200.0, 6149.7, 1, 0, 0),
        ("L-2", 0.508, 1200.0, 6031.9, 1, 0, 0),
        ("CAL", 0.505, 1200.0, 5854.9, 1, 0, 0),
        ("TLV", 0.505, 1179.8, 5511.5, 1, 85, 121),
        ("LS4", 0.505, 49.87, 5121.3, 69, 60, 68),
        ("KEN", 0.505, 49.9, 4935.0, 69, 0, 0),
    ];
    let ps: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(i, (eq, t, w, kg, sp, f, b))| {
            json!({"no": i + 1, "equipment": eq, "unwind": unwind, "thickness": t, "width": w, "weight": kg, "design_split": sp,
                   "horizontal_split": 1, "vertical_split": 1, "off_front_m": f, "off_back_m": b})
        })
        .collect();
    json!({"lot_no": "L6183D0", "density": 2.73, "processes": ps})
}

fn lot_of(spec: &Value) -> Value {
    if let Some(rows) = spec["rows"].as_array() {
        let ps: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                json!({"no": i + 1, "equipment": r[0], "unwind": "上", "thickness": r[1], "width": r[2], "weight": r[3], "design_split": 1,
                       "horizontal_split": 1, "vertical_split": 1, "off_front_m": 0, "off_back_m": r[4]})
            })
            .collect();
        return json!({"lot_no": "T", "density": 2.73, "processes": ps});
    }
    let mut lot = lot_l6183d0(spec["unwind"].as_str().unwrap_or("上"));
    for s in spec["set"].as_array().into_iter().flatten() {
        let p = lot["processes"][s[0].as_u64().unwrap() as usize].as_object_mut().unwrap();
        p.extend(s[1].as_object().unwrap().clone());
    }
    let o = lot.as_object_mut().unwrap();
    o.extend(spec["top"].as_object().cloned().unwrap_or_default());
    for k in spec["del"].as_array().into_iter().flatten() {
        o.remove(k.as_str().unwrap());
    }
    lot
}

fn inputs_of(case: &Value) -> Value {
    let mut i: Map<String, Value> =
        json!({"found_equipment": "8:TLV", "found_pitch_mm": 610, "soil_a_m": 1610.70, "soil_b_m": 1613.70, "tolerance_percent": 2})
            .as_object()
            .unwrap()
            .clone();
    i.extend(case["inputs"].as_object().cloned().unwrap_or_default());
    for k in case["inputsDel"].as_array().into_iter().flatten() {
        i.remove(k.as_str().unwrap());
    }
    Value::Object(i)
}

/// 道 → 値の並び（欄が無ければ None）と、並びを答える道か（[*]・[has=欄]）
fn walk<'a>(v: &'a Value, path: &str) -> (Vec<Option<&'a Value>>, bool) {
    let (mut cur, mut many) = (vec![Some(v)], false);
    for seg in path.split('.') {
        let (name, sel) = match seg.split_once('[') {
            Some((n, s)) => (n, Some(s.trim_end_matches(']'))),
            None => (seg, None),
        };
        let mut nxt = vec![];
        for c in cur {
            let x = c.and_then(|c| c.as_object()).and_then(|o| o.get(name));
            match (sel, x) {
                (None, _) | (_, None) => nxt.push(x),
                (Some("*"), Some(x)) => nxt.extend(x.as_array().unwrap().iter().map(Some)),
                (Some(s), Some(x)) if s.starts_with("has=") => {
                    nxt.extend(x.as_array().unwrap().iter().filter(|e| e.get(&s[4..]).is_some()).map(Some))
                }
                (Some(s), Some(x)) if s.starts_with("no=") => {
                    let n: i64 = s[3..].parse().unwrap();
                    nxt.extend(x.as_array().unwrap().iter().filter(|e| e["no"].as_i64() == Some(n)).map(Some))
                }
                (Some(s), Some(x)) => nxt.push(x.get(s.parse::<usize>().unwrap())),
            }
        }
        many = many || sel.is_some_and(|s| s == "*" || s.starts_with("has="));
        cur = nxt;
    }
    (cur, many)
}

/// Python の round(a - b, places) == 0
fn close(a: Option<&Value>, b: Option<&Value>, places: i32) -> bool {
    match (a.and_then(Value::as_f64), b.and_then(Value::as_f64)) {
        (Some(a), Some(b)) => a.is_finite() && ((a - b) * 10f64.powi(places)).round() == 0.0,
        _ => false,
    }
}

/// Python の ==（数は値で比べる: 610.0 == 610）
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        _ => a == b,
    }
}

#[test]
fn the_human_table_holds() {
    let table: Value = serde_json::from_slice(&std::fs::read(manifest().join("tests/fixtures/lotscope_calc_cases.json")).unwrap()).unwrap();
    // マスタは配る物の初期のマスタ（LotScope の program/data と同じ中身）
    let masters = Masters::load_from(manifest().join("../program/config/masters").to_str().unwrap(), &[], None);
    assert!(!masters.equipment.is_empty() && !masters.rolls.is_empty(), "初期のマスタ: {:?}", masters.problems);
    // os のある事例はその OS だけ（C の数学の部品の答えを最後の桁まで決める事例）
    let all = table["cases"].as_array().unwrap();
    let cases: Vec<&Value> = all.iter().filter(|c| c["os"].is_null() || c["os"] == std::env::consts::OS).collect();
    let results: Vec<(String, Value)> = cases
        .iter()
        .map(|c| {
            let name = c["name"].as_str().unwrap().to_string();
            let s = Settings::from_value(&c.get("cfg").cloned().unwrap_or(json!({})));
            let r = calculate(&s, &masters, &lot_of(&c["lot"]), &inputs_of(c)).unwrap_or_else(|e| panic!("{name}: 計算できない {e}"));
            (name, r)
        })
        .collect();
    let of = |name: &str| &results.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("事例 {name} が無い")).1;
    let (mut bad, mut n) = (vec![], 0);
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        let res = of(name);
        for ch in c["checks"].as_array().unwrap() {
            n += 1;
            let (path, op) = (ch[0].as_str().unwrap(), ch[1].as_str().unwrap());
            let (got, many) = walk(res, path);
            let one = got.first().copied().flatten();
            let listed = Value::Array(got.iter().map(|x| x.cloned().unwrap_or(Value::Null)).collect());
            let ok = match op {
                "~" => close(one, Some(&ch[2]), 6),
                "!~" => !close(one, Some(&ch[2]), 3),
                "=" => same(if many { &listed } else { one.unwrap_or(&Value::Null) }, &ch[2]) && (many || one.is_some()),
                "!=" => one.is_some_and(|v| !same(v, &ch[2])),
                ">" => got.iter().all(|x| x.and_then(Value::as_f64).is_some_and(|v| v > ch[2].as_f64().unwrap())),
                "null" => one == Some(&Value::Null),
                "absent" => got.iter().all(Option::is_none),
                "~path" => close(one, walk(res, ch[2].as_str().unwrap()).0.first().copied().flatten(), 6),
                "~case" | "!=case" => {
                    let other = walk(of(ch[2].as_str().unwrap()), ch[3].as_str().unwrap()).0.first().copied().flatten();
                    if op == "~case" {
                        close(one, other, 6)
                    } else {
                        one != other
                    }
                }
                x => panic!("知らない比べ方 {x}"),
            };
            if !ok {
                bad.push(format!("{name}: {path} {op} {}: 答え {listed}", Value::Array(ch.as_array().unwrap()[2..].to_vec())));
            }
        }
    }
    println!("人の事例 {} 件・確かめ {n}", cases.len());
    assert!(cases.len() >= 30 && n >= 90, "事例が少ない: {} 件・確かめ {n}", cases.len());
    assert!(bad.is_empty(), "{} 件の食い違い:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_route_answers_with_the_masters_and_settings() {
    let home = work("route");
    let _ = std::fs::remove_dir_all(&home);
    let cfg = Config::from_value(json!({}), &home);
    let app = dt_core::app::App::new(cfg, Some(manifest().join("../program")));
    let call = |m: &str, p: &str, q: &str, b: &Value| {
        let r = app.handle(m, p, q, &serde_json::to_vec(b).unwrap()).unwrap();
        (r.status, serde_json::from_slice::<Value>(&r.body).unwrap())
    };
    let (st, v) = call("GET", "/api/calc/masters", "reload=1", &Value::Null);
    assert_eq!((st, v["source"].as_str()), (200, Some("アプリの初期のマスタ")), "{v}");
    assert!(v["inspection"].as_array().unwrap().iter().any(|n| n == "TLV") && v["rolls"].as_u64() > Some(0));
    assert_eq!(v["settings"]["trace_ratio"], "adjacent");
    let lot = lot_l6183d0("上");
    let (st, v) = call("POST", "/api/calc/found", "", &json!({"processes": lot["processes"]}));
    assert_eq!(
        (st, &v["found_equipment"], &v["meter"]),
        (200, &json!("9:LS4"), &json!(true)),
        "検査計のある最後の設備（KEN は初期のマスタで検査計なし）"
    );
    let (st, v) =
        call("POST", "/api/calc", "", &json!({"lot": lot, "inputs": {"found_equipment": "8:TLV", "soil_a_m": 1610.7, "soil_b_m": 1613.7}}));
    assert_eq!(st, 200, "{v}");
    assert!(v["origins"].as_object().is_some_and(|o| !o.is_empty()) && v["likely_origin_no"].is_number());
    let (st, v) = call("POST", "/api/calc", "", &json!({"inputs": {}}));
    assert_eq!((st, v["error"].as_str()), (400, Some("計算するロット（lot）がありません。")));
    let (st, v) = call("POST", "/api/calc", "", &json!({"lot": lot, "inputs": {"found_equipment": "x"}}));
    assert!(st == 400 && v["error"].as_str().is_some_and(|e| e.contains("整数")), "{v}");
    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------- 巻姿と焼鈍（LotScope の tests/calc_cases.rs と同じ確かめ）

fn masters_with(extra: &[Value]) -> Masters {
    let mut m = Masters::load_from(manifest().join("../program/config/masters").to_str().unwrap(), &[], None);
    m.equipment.extend(extra.iter().map(|r| r.as_object().unwrap().clone()));
    m
}

/// コイルを立体で追う独立の答え（pose.rs の表を使わない）。x: 操作側から見て右・y: 奥（DS）・z: 上。
/// コイルの外端が、上か下のどちらの側から・左右のどちらへ伸びているかと、元の OS の縁がどちらにあるかを持つ
#[derive(Clone, Copy)]
struct Coil {
    top: bool,
    dir: i32,
    os: i32,
}

/// 巻く: 板はラインの向きに入ってくるので、外端は来た側（ラインの逆）へ伸びる
fn wound(top: bool, line: i32, os: i32) -> Coil {
    Coil { top, dir: -line, os }
}

/// かける: 外端が（top の高さから）ラインの向きへ出る姿勢を、コイルの軸まわりの半回転（上下と左右が一緒に替わる）と、
/// 水平の 180° 回し（左右と OS/DS が一緒に替わる）の 4 通りから探す → 元の OS の縁の場所
fn mounted(c: Coil, top: bool, line: i32) -> i32 {
    let mut hit = vec![];
    for turn in [false, true] {
        for roll in [false, true] {
            let sign = |on: bool| if on { -1 } else { 1 };
            if (c.top != roll) == top && c.dir * sign(roll) * sign(turn) == line {
                hit.push(c.os * sign(turn));
            }
        }
    }
    assert_eq!(hit.len(), 1, "かけ方は 1 通りに決まる");
    hit[0]
}

/// 幅位置の換算（pose::between）が、計算の面・側と同じ答えか。計算の面は巻いた後に外側になる面なので、上巻きなら上の面・下巻きなら下の面
fn same_as_between(ps: &[Value], m: &Masters, unwind: &str) {
    let names: Vec<&str> = ps.iter().map(|p| p["equipment"].as_str().unwrap()).collect();
    let set: Map<String, Value> = names.iter().map(|n| (n.to_string(), json!(unwind))).collect();
    let lines = dt_core::pose::lines(names.iter().copied(), m, &Value::Object(set));
    let ops: Vec<_> = names.iter().map(|n| (*n, lines.get(*n))).collect();
    let on = |p: &Value, k: &str| p[k] == json!(1);
    let top = |p: &Value| on(p, "face_state") != (p["rewind_master"] == "下");
    for (a, pa) in ps.iter().enumerate().filter(|x| names[x.0] != "ANF") {
        for (b, pb) in ps.iter().enumerate().filter(|x| names[x.0] != "ANF") {
            let p = dt_core::pose::between(&ops, a, b).unwrap();
            assert_eq!((p.turned, p.flipped), (on(pa, "side_state") != on(pb, "side_state"), top(pa) != top(pb)), "{names:?} {a} → {b}");
        }
    }
}

#[test]
fn sides_follow_the_coil_in_space() {
    let ways: Vec<(&str, &str)> = ["上", "下"].iter().flat_map(|r| ["←", "→"].map(|l| (*r, l))).collect();
    let master: Vec<Value> = ways
        .iter()
        .enumerate()
        .map(|(i, (r, l))| json!({"id": 900 + i, "設備名": format!("W{i}"), "巻取方向": r, "ライン方向": l}))
        .collect();
    let m = masters_with(&master);
    let (mut n, mut turned) = (0, 0);
    // 4 通りの設備を 4 つ通る全部の順 × 巻出し上・下 × 途中の焼鈍の有無
    for code in 0..256usize {
        for unwind in ["上", "下"] {
            for an in [None, Some(1), Some(3)] {
                let route: Vec<usize> = (0..4).map(|k| code >> (2 * k) & 3).collect();
                let mut ps: Vec<Value> = vec![];
                let mut want = vec![];
                let mut coil: Option<Coil> = None;
                for (k, &w) in route.iter().enumerate() {
                    let p = |no: usize, eq: String| json!({"no": no, "equipment": eq, "unwind": unwind, "thickness": 0.5, "width": 1200, "weight": 6000});
                    if an == Some(k) {
                        ps.push(p(ps.len() + 1, "ANF".into()));
                        want.push(want.last().cloned().unwrap());
                    }
                    let (r, l) = (ways[w].0 == "上", if ways[w].1 == "→" { 1 } else { -1 });
                    let os = coil.map_or(-1, |c| mounted(c, unwind == "上", l));
                    ps.push(p(ps.len() + 1, format!("W{w}")));
                    want.push(json!((os > 0) as i64));
                    turned += coil.is_some_and(|c| c.os != os) as usize;
                    coil = Some(wound(r, l, os));
                }
                let lot = json!({"lot_no": "T", "density": 2.73, "processes": ps});
                let v = calculate(&Settings::from_value(&json!({})), &m, &lot, &json!({"found_equipment": "1:W0", "found_pitch_mm": 610}))
                    .unwrap();
                let out = v["processes"].as_array().unwrap();
                let got: Vec<Value> = out.iter().map(|p| p["side_state"].clone()).collect();
                assert_eq!(got, want, "{route:?} 巻出し {unwind} 焼鈍 {an:?}");
                same_as_between(out, &m, unwind);
                n += 1;
            }
        }
    }
    assert_eq!(n, 1536);
    assert!(turned > 1000, "入れ替わる形も通る: {turned}");
}

#[test]
fn annealing_counts_as_no_machine() {
    // 見本のどこに焼鈍の行（前の工程と同じ寸法・同じ重さ）を 1 つか 2 つ入れても、ほかの工程の答えは同じビットの数のまま
    let m = masters_with(&[]);
    let inputs = json!({"found_equipment": "8:TLV", "found_pitch_mm": 610, "soil_a_m": 1610.7, "soil_b_m": 1613.7, "tolerance_percent": 2});
    for mode in ["adjacent", "found"] {
        let cfg = Settings::from_value(&json!({"end_back_equipment": ["L-"], "trace_ratio": mode}));
        let mut lot = lot_l6183d0("上");
        for p in lot["processes"].as_array_mut().unwrap() {
            // 冷延のオフ（自動のエンドバックも）が、焼鈍をまたいでも足されるか
            if p["equipment"].as_str().unwrap().starts_with("L-") {
                p["off_front_m"] = json!(12.5);
                p["off_back_m"] = Value::Null;
            }
        }
        let base = calculate(&cfg, &m, &lot, &inputs).unwrap();
        for at in 1..8usize {
            for many in [1, 2] {
                let mut l = lot.clone();
                let ps = l["processes"].as_array_mut().unwrap();
                let mut an = ps[at - 1].clone();
                // 番号は元の工程のまま（焼鈍は間に入るので、前の工程と同じ番号に見せず、小数は使えないので 0）
                an["no"] = json!(0);
                an["equipment"] = json!("ANF");
                an["off_front_m"] = json!(0);
                an["off_back_m"] = json!(0);
                for _ in 0..many {
                    ps.insert(at, an.clone());
                }
                let v = calculate(&cfg, &m, &l, &inputs).unwrap();
                let rest: Vec<&Value> = v["processes"].as_array().unwrap().iter().filter(|p| p["equipment"] != "ANF").collect();
                for (a, b) in base["processes"].as_array().unwrap().iter().zip(rest) {
                    for (k, x) in a.as_object().unwrap() {
                        // ピッチは下流の隣の行の径を使う別の列・trace は焼鈍をまたいだ印（an_skip）が違う
                        if k == "trace" {
                            for t in ["prev_pos_m", "ratio", "off_m", "off_side"] {
                                assert_eq!(x[t], b[k][t], "{mode} 焼鈍 {many} 行を {at} 番目の後: {} の trace.{t}", a["equipment"]);
                            }
                        } else {
                            assert_eq!(x, &b[k], "{mode} 焼鈍 {many} 行を {at} 番目の後: {} の {k}", a["equipment"]);
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- 抜き出し（LotScope が手元にあるときだけ）

/// 詰めた表を開く（LotScope の tests/common/bake.rs の unpack: {"@same": 指紋}・{"@rep": [字, [単位, 数], …]}・{"@lit": 表}）
fn unpack(v: &Value, parts: &Map<String, Value>) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| unpack(x, parts)).collect()),
        Value::Object(o) if o.len() == 1 && o.contains_key("@same") => unpack(&parts[o["@same"].as_str().unwrap()], parts),
        Value::Object(o) if o.len() == 1 && o.contains_key("@rep") => Value::String(
            o["@rep"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| match s {
                    Value::String(t) => t.clone(),
                    s => s[0].as_str().unwrap().repeat(s[1].as_u64().unwrap() as usize),
                })
                .collect(),
        ),
        Value::Object(o) if o.len() == 1 && o.contains_key("@lit") => {
            Value::Object(o["@lit"].as_object().unwrap().iter().map(|(k, x)| (k.clone(), unpack(x, parts))).collect())
        }
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), unpack(x, parts))).collect()),
        x => x.clone(),
    }
}

fn has_text(v: &Value, needle: &str) -> bool {
    match v {
        Value::String(s) => s.contains(needle),
        Value::Array(a) => a.iter().any(|x| has_text(x, needle)),
        Value::Object(o) => o.iter().any(|(k, x)| k.contains(needle) || has_text(x, needle)),
        _ => false,
    }
}

/// 数ごとに比べる: (比べた数, 同じビットの数, 最大の差, 最初の違い)
fn numbers(a: &Value, b: &Value, path: &str, acc: &mut (usize, usize, f64, Option<String>)) {
    fn differ(acc: &mut (usize, usize, f64, Option<String>), why: String) {
        if acc.3.is_none() {
            acc.3 = Some(why);
        }
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            acc.0 += 1;
            let (fx, fy) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if x.is_f64() == y.is_f64() && fx.to_bits() == fy.to_bits() {
                acc.1 += 1;
            } else {
                acc.2 = acc.2.max((fx - fy).abs());
                differ(acc, format!("{path}: {x} / LotScope {y}"));
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => numbers(p, q, &format!("{path}.{k}"), acc),
                    _ => differ(acc, format!("{path}.{k}: 鍵が片方だけ")),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().for_each(|(i, (p, q))| numbers(p, q, &format!("{path}[{i}]"), acc))
        }
        _ if a != b => differ(acc, format!("{path}: {a} / LotScope {b}")),
        _ => {}
    }
}

/// LotScope の焼いた答えから、この試験の表を作る（LotScope の置き場は DT_LOTSCOPE）
#[test]
#[ignore]
fn extract() {
    let root = PathBuf::from(std::env::var("DT_LOTSCOPE").expect("DT_LOTSCOPE に LotScope のリポジトリの置き場を書いてください"));
    let rel = "desktop/tests/baked/calc.json";
    let t: Value = serde_json::from_slice(&std::fs::read(root.join(rel)).unwrap()).unwrap();
    let parts = t["parts"].as_object().cloned().unwrap_or_default();
    let (oracle, answers) = (unpack(&t["oracle"], &parts), unpack(&t["answers"], &parts));
    let scene = &t["scene"];
    // Windows の上書き（LotScope の tests/baked/nt/calc.json）: Windows の pow が最後の桁で違う歩の、Windows の答え
    let nt: Value = serde_json::from_slice(&std::fs::read(root.join("desktop/tests/baked/nt/calc.json")).unwrap()).unwrap();
    let version = std::fs::read_to_string(root.join("desktop/Cargo.toml"))
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("version = ").map(|v| v.trim_matches('"').to_string()))
        .unwrap();
    let head = std::fs::read_to_string(root.join(".git/HEAD")).unwrap_or_default();
    let commit = match head.trim().strip_prefix("ref: ") {
        Some(r) => std::fs::read_to_string(root.join(".git").join(r))
            .ok()
            .or_else(|| {
                let packed = std::fs::read_to_string(root.join(".git/packed-refs")).ok()?;
                packed.lines().find(|l| l.ends_with(r)).map(|l| l[..40].to_string())
            })
            .unwrap_or_default(),
        None => head,
    };
    let (mut files, mut bodies, mut scenarios, mut cases) = (Map::new(), Map::new(), vec![], vec![]);
    let mut skipped: Map<String, Value> = Map::new();
    let mut skip = |why: &str| {
        let n = skipped.get(why).and_then(Value::as_u64).unwrap_or(0) + 1;
        skipped.insert(why.into(), json!(n));
    };
    for sc in oracle["scenarios"].as_array().unwrap() {
        let si = scenarios.len();
        let data = sc["conf"]["place"]["data"].as_str().unwrap().trim_start_matches("@WORK/").to_string();
        let mut s = json!({"name": sc["name"], "calculation": sc["calculation"]});
        for name in ["equipment_master", "roll_master"] {
            let Some(f) = scene["files"].get(format!("{data}/{name}.json")) else { continue };
            let text = scene["blobs"][f["blob"].as_str().unwrap()]["text"].as_str().expect("字のマスタ");
            let h = print(&json!(text));
            files.insert(h.clone(), json!(text));
            s[name] = json!(h);
        }
        scenarios.push(s);
        for c in sc["cases"].as_array().unwrap().iter().filter(|c| c["path"] == "/api/calculate") {
            let key = format!("{} / {}", sc["name"].as_str().unwrap(), c["name"].as_str().unwrap());
            let a = &answers[&key];
            let Ok(body) = serde_json::from_str::<Value>(c["body"].as_str().unwrap()) else {
                skip("本文が JSON でない（NaN など）");
                continue;
            };
            let ok = a["status"] == 200;
            if ok && has_text(&a["json"], "@HELD") {
                skip("i64 に入らない整数（答えに桁のまま出る）");
                continue;
            }
            let ps = &body["lot"]["processes"];
            if ok && !(ps.is_array() && ps.as_array().unwrap().iter().all(Value::is_object)) {
                skip("工程が組の並び・空の字（Python の dict() の読み方）");
                continue;
            }
            let h = print(&body);
            bodies.insert(h.clone(), body);
            let mut case = json!({"s": si, "name": c["name"], "body": h, "want": if ok { json!(print(&a["json"])) } else { Value::Null }});
            if let Some(w) = nt["answers"].get(&key) {
                assert_eq!(w["status"], a["status"], "{key}: Windows の上書きの状態が違う");
                case["want_nt"] = json!(print(&w["json"]));
            }
            cases.push(case);
        }
    }
    let fx = json!({
        "about": format!("LotScope（版 {version}・コミット {}）の {rel}（{}）から抜いた転写距離・ピッチ計算の本文と答えの指紋。\
                          作るのは tests/lotscope_calc.rs の extract", &commit.trim()[..7.min(commit.trim().len())], t["about"].as_str().unwrap_or("")),
        "skipped": skipped, "files": files, "scenarios": scenarios, "bodies": bodies, "cases": cases,
    });
    // 自分の答えと LotScope の答えを数ごとに比べる（違いの調べ）
    let mut acc = (0usize, 0usize, 0f64, None::<String>);
    let (mut n, mut differ) = (0, vec![]);
    run_all(&fx, |sc, c, r| {
        if c["want"].is_null() {
            return;
        }
        n += 1;
        let key = format!("{} / {}", sc["name"].as_str().unwrap(), c["name"].as_str().unwrap());
        let mut one = (0usize, 0usize, 0f64, None::<String>);
        match r {
            Ok(v) => numbers(&v, &answers[&key]["json"], "", &mut one),
            Err(e) => one.3 = Some(format!("計算できない {e}")),
        }
        if let Some(why) = &one.3 {
            differ.push(format!("{key}: {why}"));
        }
        acc = (acc.0 + one.0, acc.1 + one.1, acc.2.max(one.2), acc.3.clone().or(one.3));
    });
    let out = manifest().join(FIXTURE);
    std::fs::write(&out, serde_json::to_vec(&fx).unwrap()).unwrap();
    println!(
        "{} に {} バイト。200 の答え {n} 件（違う {}）・数 {} のうち同じビット {}・最大の差 {:e}。外した本文: {}",
        out.display(),
        std::fs::metadata(&out).unwrap().len(),
        differ.len(),
        acc.0,
        acc.1,
        acc.2,
        fx["skipped"]
    );
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}
