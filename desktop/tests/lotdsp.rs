//! ロット検索（dt_core::lotdsp）が LotScope と同じ答えか確かめる。
//!
//! 1. 決まりの事例（fixtures/lotdsp/rules_cases.json。LotScope の program/tests/fixtures の写し。仕様から人が書いた答え）:
//!    場所・数の読み方・丸めの見比べ・ロット番号・届いたかの見分け。本文の読み方（body）の事例は、LotScope が前の Python 版の
//!    JSON の読み方（NaN・BOM・入れ子の深さ）に合わせた仕掛けの事例なので、移していない（serde_json で読む）
//! 2. 画面の表の読み方（fixtures/lotdsp/html_cases.json。前の版〈Python の html.parser〉を焼いた答えと Chromium の DOM の答え）
//! 3. LotScope の焼いた答え（fixtures/lotdsp/answers.json。cargo xtask lotdsp-cases で抜き出した物）: 作り物の LotDsp の API
//!    （ここで TcpListener で起こす。答えの表は fixtures/lotdsp/fake_tables.json）に、同じ設定・同じ設備マスタで同じ歩みを当て、
//!    取り込んだロット・知らせ・誤りの言葉・学びの覚え（lotdsp_api_map.json）・学びの様子が同じか（時刻と秒は伏せる）
//! 4. 本物の Chromium（ある PC だけ）で、見本の LotDsp（fixtures/lotdsp/site_fake.html）を直に読む道で読む
//!
//! 違ってよいと決めたこと（数えて、理由ごとに出す）:
//! - 本文の読み方: LotScope は前の Python 版の JSON の読み方（NaN を読んで「字でない」と言う・入れ子の深さで止める）に合わせて
//!   いる。DefectTrace は serde_json で読むので、NaN は「JSON として読めない」、深い本文は中身で答える（答えの言葉が違う）
//! - 4300 桁を超える文字参照: LotScope は Python の int() の上限で誤りにする。DefectTrace は読めない参照（U+FFFD）として読む
//! - 学びの覚えの probe（項目名の調査の道具が書く欄）: 調査の道具は移していないので比べない

use dt_core::lotdsp::{self, api, edge, html, read, LotDsp};
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("lotdsp")
}

fn fixture(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir().join(name)).unwrap()).unwrap()
}

/// 試験ごとの作業場所（空にしてから）
fn work(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dt-lotdsp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// ------------------------------------------------------------------ 1. 決まりの事例
#[test]
fn rules_cases() {
    let c = fixture("rules_cases.json");
    let (mut bad, mut n) = (vec![], 0);
    for s in c["site"].as_array().unwrap() {
        let url = s["url"].as_str().unwrap();
        for (got, want) in [
            (lotdsp::site_base(url), &s["base"]),
            (lotdsp::with_site(url, api::API_PATH), &s["api"]),
            (lotdsp::with_site(url, lotdsp::SEARCH_PAGE), &s["direct"]),
        ] {
            n += 1;
            if got != want.as_str().unwrap() {
                bad.push(format!("場所 {url:?}: {got} / {want}"));
            }
        }
    }
    for x in c["number"].as_array().unwrap() {
        n += 1;
        let text = match &x[0] {
            Value::String(s) => s.clone(),
            Value::Number(v) => v.to_string(),
            _ => String::new(),
        };
        let (got, how, _) = read::read_number(&text);
        let name = match how {
            read::How::Ok => "ok",
            read::How::Empty => "empty",
            read::How::Unreadable => "unreadable",
            read::How::Extra => "extra",
        };
        if got != x[1].as_f64() || name != x[2].as_str().unwrap() {
            bad.push(format!("数 {}: {got:?} {name} / {} {}", x[0], x[1], x[2]));
        }
    }
    for r in c["round_eq"].as_array().unwrap() {
        n += 1;
        if read::round_eq(r[0].as_f64().unwrap(), r[1].as_u64().unwrap() as usize, r[2].as_f64().unwrap()) != r[3].as_bool().unwrap() {
            bad.push(format!("round_eq {r}"));
        }
    }
    for l in c["lot"].as_array().unwrap() {
        n += 1;
        // 字でないロット番号は、問い合わせの入口（ロット番号は字で送ってください）で断る
        let got = match l[0].as_str() {
            Some(s) => read::checked_lot(s),
            None => Err("字でない".into()),
        };
        let ok = match (&got, l[1].as_str()) {
            (Ok(g), Some(w)) if w != "shape" => g == w,
            (Err(_), None) | (Err(_), Some("shape")) => true,
            _ => false,
        };
        if !ok {
            bad.push(format!("ロット番号 {}: {got:?}", l[0]));
        }
    }
    for r in c["reached"].as_array().unwrap() {
        n += 1;
        if lotdsp::http::reached(r[0].as_u64().unwrap() as u16) != r[1].as_bool().unwrap() {
            bad.push(format!("届く {r}"));
        }
    }
    println!("決まりの事例 {n} 件（本文の読み方の {} 件は移していない）", c["body"].as_array().map_or(0, |a| a.len()));
    assert!(bad.is_empty(), "{} 件:\n{}", bad.len(), bad.join("\n"));
}

// ------------------------------------------------------------------ 2. 画面の表の読み方
#[test]
fn html_cases() {
    let c = fixture("html_cases.json");
    let cases = c["cases"].as_object().unwrap();
    assert!(cases.len() >= 50);
    let (mut bad, mut same, mut dom_same) = (vec![], 0, 0);
    for (name, case) in cases {
        let html = match case["file"].as_str() {
            Some(f) => std::fs::read_to_string(dir().join(f.trim_start_matches("lotdsp_"))).unwrap(),
            None => case["html"].as_str().unwrap().to_string(),
        };
        let got = serde_json::to_value(html::inner_tables(&html)).unwrap();
        if got == case["python"] {
            same += 1;
        } else {
            bad.push(format!("{name}: DefectTrace {got} / LotScope {}", case["python"]));
        }
        if case.get("dom_differs").is_none() {
            if got != case["dom"] {
                bad.push(format!("{name}: DefectTrace {got} / DOM {}", case["dom"]));
            }
            dom_same += 1;
        }
    }
    println!("画面の表 {} 例: LotScope と同じ {same} 例・DOM と同じ {dom_same} 例", cases.len());
    assert!(bad.is_empty(), "{} 件:\n{}", bad.len(), bad.join("\n"));
}

// ------------------------------------------------------------------ 3. LotScope の焼いた答え
/// 作り物の LotDsp の API（LotScope の program/tests/fakes_lotdsp.py と同じ答え）。POST: 道の最初の段（札）と本文の lotNo で
/// 答えの表を引く（無ければ該当なし）。GET: 200 ok → 場所
fn fake_api() -> String {
    let tables = Arc::new(fixture("fake_tables.json")["tables"].clone());
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = srv.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in srv.incoming().flatten() {
            let tables = tables.clone();
            std::thread::spawn(move || serve_api(s, &tables));
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn serve_api(mut s: std::net::TcpStream, tables: &Value) {
    let mut buf = vec![];
    let mut b = [0u8; 8192];
    let head_end = loop {
        match s.read(&mut b) {
            Ok(0) | Err(_) => return,
            Ok(k) => buf.extend_from_slice(&b[..k]),
        }
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let len = head
        .lines()
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
        .unwrap_or(0);
    while buf.len() < head_end + len {
        match s.read(&mut b) {
            Ok(0) | Err(_) => break,
            Ok(k) => buf.extend_from_slice(&b[..k]),
        }
    }
    let mut first = head.split_whitespace();
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let (status, body, wait) = if method == "POST" {
        let lot = serde_json::from_slice::<Value>(&buf[head_end..]).ok().and_then(|v| v["lotNo"].as_str().map(str::to_string));
        let tag = path.trim_matches('/').split('/').next().unwrap_or("");
        match lot.and_then(|l| tables.get(tag).and_then(|t| t.get(&l)).cloned()) {
            Some(a) => {
                (a["status"].as_u64().unwrap_or(200), a["text"].as_str().unwrap_or("").to_string(), a["wait"].as_f64().unwrap_or(0.0))
            }
            None => (200, json!({"status": "OK", "entity": {"searchKeyInfos": []}}).to_string(), 0.0),
        }
    } else {
        (200, "ok".to_string(), 0.0)
    };
    std::thread::sleep(Duration::from_secs_f64(wait));
    let _ =
        s.write_all(format!("HTTP/1.0 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes());
    let _ = s.write_all(body.as_bytes());
}

/// 時刻と秒を伏せる（LotScope の試験と同じ鍵）
fn mask(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), if ["at", "conflict", "seconds"].contains(&k.as_str()) { json!("*") } else { mask(x) }))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(mask).collect()),
        x => x.clone(),
    }
}

/// 学びの覚え（probe は調査の道具の欄なので除く）
fn map_of(v: &Value) -> Value {
    let mut m = mask(v);
    if let Some(o) = m.as_object_mut() {
        o.remove("probe");
    }
    m
}

/// 歩みの本文（画面の HTML は見本との違いから戻す。{"@rep": [字, [字, 回数], …]} は並べる）
fn body_of(st: &Value, base: &str) -> Vec<u8> {
    if let Some(p) = st.get("html_patch") {
        let mut o = st["body_rest"].as_object().cloned().unwrap_or_default();
        o.insert("html".into(), json!(xtask::lotdsp_cases::patch(base, p)));
        return serde_json::to_vec(&o).unwrap();
    }
    match &st["body"] {
        Value::String(s) => s.as_bytes().to_vec(),
        Value::Object(o) if o.contains_key("@rep") => o["@rep"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| match x {
                Value::String(s) => s.clone(),
                Value::Array(r) => r[0].as_str().unwrap().repeat(r[1].as_u64().unwrap() as usize),
                _ => String::new(),
            })
            .collect::<String>()
            .into_bytes(),
        _ => vec![],
    }
}

/// 違ってよいと決めた違い（理由。頭の説明）。LotScope の誤りの言葉と本文から
fn allowed_reason(body: &[u8], want_err: &Value) -> Option<&'static str> {
    let w = want_err.as_str().unwrap_or("");
    if w.starts_with("Exceeds the limit (4300 digits)") {
        return Some("4300 桁を超える文字参照");
    }
    if w == "本文の入れ子が深すぎます。" {
        return Some("本文の読み方: 入れ子の深さ");
    }
    if serde_json::from_slice::<Value>(body).is_err() && String::from_utf8_lossy(body).contains("NaN") {
        return Some("本文の読み方: NaN");
    }
    None
}

/// 答えを LotScope の形の要所にそろえる → (うまくいったか, ロット, 知らせ, 誤りの言葉, 誤りの種類)
fn outcome_of_lotscope(want: &Value) -> (bool, Value, Value, Value, Value) {
    let j = &want["json"];
    if want["status"] == 200 {
        (true, mask(&j["lot"]), mask(&j["report"]), Value::Null, Value::Null)
    } else {
        (false, Value::Null, Value::Null, j["error"].clone(), j["kind"].clone())
    }
}

#[test]
fn same_answers_as_lotscope() {
    let doc = fixture("answers.json");
    let base_html = std::fs::read_to_string(dir().join("progress_L7150C0.html")).unwrap();
    let url = fake_api();
    let (mut bad, mut n, mut same) = (vec![], 0, 0);
    let mut allowed: Vec<String> = vec![];
    for (k, sc) in doc["scenes"].as_array().unwrap().iter().enumerate() {
        let name = sc["name"].as_str().unwrap();
        let home = work(&format!("parity-{k}"));
        if sc["setup"] == "unwritable" {
            std::fs::create_dir_all(home.join(api::MAP_FILE)).unwrap();
        }
        let l = LotDsp::new(&home, vec![]);
        l.sync_learn.store(true, Ordering::SeqCst);
        let at_url = |v: &Value| -> Value { serde_json::from_str(&v.to_string().replace("@URL(lotdsp)", &url)).unwrap() };
        let mut li = at_url(&sc["li"]);
        let equipment: Vec<Map<String, Value>> = serde_json::from_value(sc["equipment"].clone()).unwrap();
        let master = || equipment.clone();
        for st in sc["steps"].as_array().unwrap() {
            n += 1;
            let key = st["key"].as_str().unwrap();
            if let Some(x) = st.get("li") {
                li = at_url(x);
            }
            let body = body_of(st, &base_html);
            let want = &st["want"];
            let (w_ok, w_lot, w_report, w_err, w_kind) = outcome_of_lotscope(want);
            let mut diffs = vec![];
            match st["kind"].as_str().unwrap() {
                "import" => {
                    let got = l.answer("POST", "/api/lotdsp/import", "", &body, &li, &master).unwrap().unwrap();
                    let g_ok = got["ok"] == true;
                    if !w_ok && got["message"] != w_err {
                        if let Some(why) = allowed_reason(&body, &w_err) {
                            allowed.push(format!("{key}（{why}）"));
                            continue;
                        }
                    }
                    if g_ok != w_ok {
                        diffs.push(format!("うまくいったか LotScope {w_ok} / DefectTrace {g_ok}: {} / {}", w_err, got["message"]));
                    } else if g_ok {
                        if mask(&got["lot"]) != w_lot {
                            diffs.push(format!("ロット LotScope {w_lot} / DefectTrace {}", mask(&got["lot"])));
                        }
                        if mask(&got["report"]) != w_report {
                            diffs.push(format!("知らせ LotScope {w_report} / DefectTrace {}", mask(&got["report"])));
                        }
                    } else if got["message"] != w_err {
                        diffs.push(format!("誤り LotScope {w_err} / DefectTrace {}", got["message"]));
                    }
                }
                "api" => {
                    let got: Result<(Value, Value), (String, String)> = match lotdsp::body_object(&body) {
                        Err(m) => Err(("invalid".into(), m)),
                        Ok(b) => match b.get("lot_no") {
                            Some(Value::String(s)) => match read::checked_lot(s) {
                                Ok(lot) => l.by_api(&lot, &li, &master()).map_err(|e| (e.kind.to_string(), e.msg)),
                                Err(m) => Err(("invalid".into(), m)),
                            },
                            _ => Err(("invalid".into(), "ロット番号は字で送ってください。".into())),
                        },
                    };
                    match (&got, w_ok) {
                        (Ok((lot, report)), true) => {
                            if mask(lot) != w_lot {
                                diffs.push(format!("ロット LotScope {w_lot} / DefectTrace {}", mask(lot)));
                            }
                            if mask(report) != w_report {
                                diffs.push(format!("知らせ LotScope {w_report} / DefectTrace {}", mask(report)));
                            }
                        }
                        (Err((kind, msg)), false) => {
                            if json!(msg) != w_err || json!(kind) != w_kind {
                                diffs.push(format!("誤り LotScope {w_kind} {w_err} / DefectTrace {kind} {msg}"));
                            }
                        }
                        _ => diffs.push(format!("うまくいったか LotScope {w_ok} {w_err} / DefectTrace {got:?}")),
                    }
                }
                "status" => {
                    let got = l.config(&li)["api"].clone();
                    for f in ["enabled", "ready", "missing", "learned", "last_error", "login_free"] {
                        if mask(&got[f]) != mask(&want["json"][f]) {
                            diffs.push(format!("学びの様子 {f}: LotScope {} / DefectTrace {}", mask(&want["json"][f]), mask(&got[f])));
                        }
                    }
                }
                k => panic!("知らない歩み {k}"),
            }
            // 学びの覚え（ファイル）
            let map = std::fs::read(home.join(api::MAP_FILE)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
            let (g_map, w_map) = (map.as_ref().map(map_of).unwrap_or(Value::Null), map_of(&want["map"]));
            if g_map != w_map {
                diffs.push(format!("学びの覚え LotScope {w_map} / DefectTrace {g_map}"));
            }
            if diffs.is_empty() {
                same += 1;
            } else {
                bad.push(format!("{key}: {}", diffs.join(" ・ ").chars().take(1500).collect::<String>()));
            }
        }
        let _ = name;
        let _ = std::fs::remove_dir_all(&home);
    }
    println!("LotScope の答え {n} 歩: 同じ {same} 歩・違ってよい {} 歩 {allowed:?}", allowed.len());
    assert!(bad.is_empty(), "{} 件:\n{}", bad.len(), bad.join("\n"));
    assert_eq!(same + allowed.len(), n);
}

// ------------------------------------------------------------------ 4. 本物の Chromium
/// 見本の LotDsp の画面を出す場所（どの GET にも site_fake.html）
fn fake_site() -> String {
    let site = std::fs::read(dir().join("site_fake.html")).unwrap();
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = srv.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in srv.incoming().flatten() {
            let site = site.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let mut b = [0u8; 4096];
                let _ = s.read(&mut b);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    site.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&site);
            });
        }
    });
    format!("http://127.0.0.1:{port}/LotDspWeb/")
}

fn temp_profiles(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("tpa-lotdsp-")).collect())
        .unwrap_or_default()
}

/// 本物の Chromium（ある PC だけ。無ければ飛ばす）で見本の LotDsp を直に読む: 取り込める・使い回す・該当なし・
/// ログインの画面では押さずに引き返す・中止できる・一時プロファイルを消す
#[test]
fn a_real_browser_reads_the_fake_site() {
    let chrome = ["/opt/pw-browsers/chromium", "/usr/bin/chromium", "/usr/bin/google-chrome"]
        .into_iter()
        .map(String::from)
        .chain(std::env::var("DT_TEST_BROWSER").ok())
        .find(|p| Path::new(p).is_file());
    let Some(chrome) = chrome else {
        println!("Chromium が無いので飛ばす");
        return;
    };
    if !cfg!(unix) {
        let _ = chrome;
        return;
    }
    let url = fake_site();
    let base = work("real");
    // 名前が Edge・Chrome・Chromium の形でないと起こさないので、決まった名前の道を作る（記号リンク）
    let exe = base.join("chromium");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&chrome, &exe).unwrap();
    let li = |q: &str| {
        json!({"url": url, "direct": {"browser": exe.to_string_lossy(), "extra_args": ["--no-sandbox"], "timeout_seconds": 40,
               "start_timeout_seconds": 40, "search_url": format!("{url}{q}#/lotdsp")}})
    };
    let cfg = |q: &str| edge::Cfg::from(&li(q), &base);
    let d = edge::Direct::real();
    let tmp = base.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    d.set_temp(&tmp);
    let master: Vec<Map<String, Value>> = serde_json::from_slice(
        &std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../program/config/masters/equipment_master.json")).unwrap(),
    )
    .unwrap();
    let page = d.fetch("L7150C0", &cfg(""), false).expect("読める");
    let t = std::time::Instant::now();
    let again = d.fetch("L7150C0", &cfg(""), false).expect("使い回して読める");
    assert!(t.elapsed() < Duration::from_secs(8));
    assert_eq!(d.status()["reused"], true);
    for h in [&page, &again] {
        let r = read::read_html(h, &master, &Value::Null, "L7150C0").expect("取り込める");
        assert_eq!(r.lot["lot_no"], "L7150C0");
        assert_eq!(r.report["actual_rows"], 10, "実績の行が描き終わるまで待ってから読む");
    }
    let nf = d.fetch("X9999", &cfg(""), false).unwrap_err();
    assert_eq!(nf.kind, "not_found", "{nf:?}");
    d.shutdown();
    let login = d.fetch("L7150C0", &cfg("?vpn=1"), false).unwrap_err();
    assert_eq!(login.kind, "login", "ログインが要る画面では押さずに引き返す: {login:?}");
    d.shutdown();
    // 中止: 読んでいる途中で止める
    let (d2, c) = (d.clone(), cfg(""));
    let job = std::thread::spawn(move || d2.fetch("L7150C0", &c, false));
    let t = std::time::Instant::now();
    while d.status()["busy"] != true && t.elapsed() < Duration::from_secs(10) {
        std::thread::yield_now();
    }
    assert!(d.cancel(), "読んでいる途中なら中止できる");
    let r = job.join().unwrap().unwrap_err();
    assert_eq!(r.kind, "cancelled", "{r:?}");
    d.shutdown();
    let left = temp_profiles(&tmp);
    assert!(left.is_empty(), "閉じたら一時プロファイルは消す: {left:?}");
    // 係（問い合わせ）を通しても同じ: 直に読む道で取り込む（API は学んでいない）
    let home = work("real-route");
    let l = LotDsp::new(&home, vec![]).with_direct(d.clone());
    let mut settings = li("");
    settings["api"] = json!({"enabled": false});
    let v = l.answer("POST", "/api/lotdsp/search", "", br#"{"lot_no": "l7150c0"}"#, &settings, &|| master.clone()).unwrap().unwrap();
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["route"], "direct");
    assert_eq!(v["lot"]["lot_no"], "L7150C0");
    let v = l.answer("POST", "/api/lotdsp/search", "", br#"{"lot_no": "L7150C0"}"#, &li("?vpn=1"), &|| master.clone()).unwrap().unwrap();
    assert_eq!((v["ok"].clone(), v["kind"].clone(), v["login_window"].clone()), (json!(false), json!("login"), json!(true)), "{v}");
    assert!(l.shutdown(Duration::from_secs(20)), "アプリの終わりに閉じ終える");
    let left = temp_profiles(&tmp);
    assert!(left.is_empty(), "アプリが終わったら一時プロファイルは残さない: {left:?}");
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_dir_all(&home);
}

/// 開く URL・設定・道の振り分け（ブラウザも API も要らない所）
#[test]
fn routes_without_lotdsp() {
    let home = work("routes");
    let l = LotDsp::new(&home, vec![]);
    let s = lotdsp::default_settings();
    let none: &dyn Fn() -> Vec<Map<String, Value>> = &Vec::new;
    let v = l.answer("GET", "/api/lotdsp/open-url", "lot=L7150C0&casting=J66G16A&tab=2", b"", &s, none).unwrap().unwrap();
    assert_eq!(v["url"], "http://nlmfangyweb1a/LotDspWeb/#/lotdsp?linkkey=L7150C0%20%20%20J66G16A&tab=2");
    assert_eq!(v["label"], "製造情報");
    let v = l.answer("GET", "/api/lotdsp/config", "", b"", &s, none).unwrap().unwrap();
    assert_eq!(
        (v["url"].clone(), v["api_ready"].clone(), v["direct_enabled"].clone()),
        (json!("http://nlmfangyweb1a/LotDspWeb/"), json!(false), json!(true))
    );
    assert_eq!(v["api"]["missing"], json!(["actual.（並び）", "design.（並び）", "lot.lot_no"]));
    let v = l.answer("POST", "/api/lotdsp/search", "", br#"{"lot_no": "L71;50"}"#, &s, none).unwrap().unwrap();
    assert_eq!((v["kind"].clone(), v["message"].clone()), (json!("invalid"), json!("ロット番号の形が違います（L71;50）")));
    let v = l.answer("POST", "/api/lotdsp/search", "", br#"{"lot_no": 7}"#, &s, none).unwrap().unwrap();
    assert_eq!(v["kind"], "invalid");
    let v = l.answer("POST", "/api/lotdsp/import", "", br#"{"html": "<table></table>", "lot_no": ""}"#, &s, none).unwrap().unwrap();
    assert_eq!(v["kind"], "parse");
    assert_eq!(l.answer("GET", "/api/lotdsp/status", "", b"", &s, none).unwrap().unwrap()["busy"], false);
    assert_eq!(l.answer("POST", "/api/lotdsp/cancel", "", b"", &s, none).unwrap().unwrap()["cancelled"], false);
    assert!(l.answer("GET", "/api/lotdsp/nothing", "", b"", &s, none).is_none());
    // 直に読む道を切ってあれば、API を学ぶまでは読めない
    let mut off = s.clone();
    off["direct"]["enabled"] = json!(false);
    let v = l.answer("POST", "/api/lotdsp/search", "", br#"{"lot_no": "L7150C0"}"#, &off, none).unwrap().unwrap();
    assert_eq!(v["kind"], "disabled");
    let _ = std::fs::remove_dir_all(&home);
}
