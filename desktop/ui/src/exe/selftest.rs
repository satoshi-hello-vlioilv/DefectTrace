//! 自己診断（環境変数 DT_SELFTEST=結果のファイル で起動したときだけ）。本物の窓の中から、窓と画面と中身が正しく動くかを確かめ、
//! 結果を書いて終わる（CI の Linux・Windows と、更新の通し cargo xtask verify-update が読む。読み方は xtask/src/selftest.rs）。
//!
//! 調べること: 画面が起動し終える（設備の木・表示項目・開けた合図）・日本語の問い合わせ・同時の問い合わせ・覚え（prefs）が使える・
//! 試験のロットをたどって開き、画像の一覧・縮小画像・原寸・欠陥の対応・MAP・転写・ピッチ・仕分け・物差し・
//! 方向キーで画像の選びが動く・（試しの置き場 DT_LINK_DIRS のとき）ショートカットの帯の「作る」・画面の落ち（panic）が無い。
//! 版 4.14 までは WebView の中で流す selftest.js だった（静的ファイルの決まり・localStorage は、画面が exe に入って無くなった）。

use crate::native::Native;
use dt_core::app::Reply;
use dt_ui::api::q;
use dt_ui::model::{model, Lot};
use dt_ui::Backend;
use gpui::{App, AsyncWindowContext, Window};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 全体の長さの上限（過ぎたら失敗として終わる）。
const LIMIT: Duration = Duration::from_secs(180);

fn errors() -> &'static Mutex<Vec<String>> {
    static E: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    E.get_or_init(Mutex::default)
}

/// 起動のはじめに: 画面の落ち（panic）を記録し、長すぎたら終わる見張りを置く。
pub fn arm() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        errors().lock().map(|mut e| e.push(info.to_string())).ok();
        prev(info);
    }));
    std::thread::spawn(|| {
        std::thread::sleep(LIMIT);
        finish(&json!({"ok": false, "error": format!("{} 秒で終わりませんでした", LIMIT.as_secs())}));
    });
}

/// 結果を書いて終わる（DT_SELFTEST が無ければ何もしない。2 度目は無視）。
pub fn finish(result: &Value) {
    static DONE: AtomicBool = AtomicBool::new(false);
    let Some(path) = std::env::var_os("DT_SELFTEST") else { return };
    if DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::fs::write(&path, serde_json::to_vec_pretty(result).unwrap_or_default());
    crate::exit_soon(if result["ok"] == true { 0 } else { 1 }, "自己診断が済んだ");
}

/// 結果の 1 行。
struct Checks(Vec<Value>);

impl Checks {
    fn ok(&mut self, name: &str, cond: bool, info: impl std::fmt::Display) {
        let info: String = info.to_string().chars().take(300).collect();
        self.0.push(json!({"name": name, "ok": cond, "info": info}));
    }
}

/// 中身の係へ直接問う（画面と同じ口）。
struct Ask(Arc<Native>);

impl Ask {
    fn raw(&self, method: &str, path: &str, query: &str, body: &Value) -> Reply {
        let body = if body.is_null() { vec![] } else { serde_json::to_vec(body).unwrap_or_default() };
        self.0.call(method, path, query, &body)
    }
    fn get(&self, path: &str, query: &str) -> (u16, Value) {
        let r = self.raw("GET", path, query, &Value::Null);
        let status = r.status;
        (status, serde_json::from_slice(&r.body).unwrap_or(Value::Null))
    }
    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.raw("POST", path, "", &body);
        let status = r.status;
        (status, serde_json::from_slice(&r.body).unwrap_or(Value::Null))
    }
}

/// 画面ができたら呼ぶ（窓の糸）。画面の側の確かめは窓の糸で、問い合わせの確かめは裏の糸で流す。
pub fn start(native: Arc<Native>, window: &mut Window, cx: &mut App) {
    let t0 = Instant::now();
    let prefs_ok = {
        dt_ui::prefs::set_pref(cx, "dtSelftest", json!(1));
        let back = dt_ui::prefs::pref::<i64>(cx, "dtSelftest") == Some(1);
        dt_ui::prefs::set_pref(cx, "dtSelftest", Value::Null);
        back
    };
    let ready = native.ready.clone();
    let task = cx.background_executor().spawn(async move { run(Ask(native), prefs_ok, ready, t0) });
    window
        .spawn(cx, async move |cx| {
            let mut result = task.await;
            if let Some((ok, info)) = arrows(&result["lot"], cx).await {
                if let Some(r) = result["results"].as_array_mut() {
                    r.push(json!({"name": "方向キーで画像の選びが動く（起動してから、どこも押さずに）", "ok": ok, "info": info}));
                }
                result["ok"] = json!(result["ok"] == true && ok);
            }
            finish(&result);
        })
        .detach();
}

/// 本物の窓でロットを開き、方向キーを流して、画像の選びが動くか（画面がキーを受ける所にいるか）。画像のあるロットが無ければ None。
async fn arrows(lot: &Value, cx: &mut AsyncWindowContext) -> Option<(bool, String)> {
    let l = Lot::from_path(lot["path"].as_str()?, lot["eq"].as_str().unwrap_or(""));
    let ex = cx.background_executor().clone();
    cx.update(|_, cx| model(cx).update(cx, |m, cx| m.open_lot(l, cx))).ok()?;
    let end = Instant::now() + Duration::from_secs(30);
    let ready = |cx: &mut AsyncWindowContext| cx.update(|_, cx| model(cx).read(cx).load().all && model(cx).read(cx).items.len() > 1);
    while !ready(cx).unwrap_or(true) && Instant::now() < end {
        ex.timer(Duration::from_millis(100)).await;
    }
    let mut seen = vec![];
    for k in ["home", "right", "left", "down", "up", "end"] {
        let _ = cx.update(|w, cx| gpui::Keystroke::parse(k).map(|k| w.dispatch_keystroke(k, cx)));
        ex.timer(Duration::from_millis(150)).await;
        seen.push(cx.update(|_, cx| model(cx).read(cx).cur).ok()?.map_or(-1, |c| c as i64));
    }
    let n = cx.update(|_, cx| model(cx).read(cx).items.len()).ok()? as i64;
    let ok = seen[..3] == [0, 1, 0] && seen[3] > 0 && seen[4..] == [0, n - 1];
    Some((ok, format!("先頭・→・←・↓・↑・末尾 = {seen:?}（{n} 枚）")))
}

fn run(a: Ask, prefs_ok: bool, ready: Arc<crate::native::Ready>, t0: Instant) -> Value {
    let mut c = Checks(vec![]);
    let (mut info, mut update, mut install) = (Value::Null, Value::Null, Value::Null);
    let mut opened = Value::Null;
    let body = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // 1) 画面が起動し終える（枠組みが描かれ、開けた合図 /__desktop/ready が届く）
        let end = Instant::now() + Duration::from_secs(60);
        while !ready.done.load(Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(200));
        }
        let booted = ready.done.load(Ordering::SeqCst);
        c.ok("画面が起動し終える（開けた合図）", booted, format!("{:.1} 秒", t0.elapsed().as_secs_f64()));
        info = a.get("/__desktop/info", "").1;
        c.ok("窓の情報", info["version"].is_string() && !info["program"].is_null(), info.to_string());
        c.ok(
            "窓の版と中身の版が同じ",
            info["version"] == info["shell_version"],
            format!("{} / {}", info["shell_version"], info["version"]),
        );
        update = a.get("/__desktop/update", "").1;
        install = a.get("/__desktop/install", "").1;
        c.ok("覚え（この PC の ui-prefs.json）が使える", prefs_ok, "");

        // 2) 問い合わせ
        let (s, eq) = a.get("/api/equipments", "");
        c.ok("設備の一覧", s == 200 && eq.is_array(), eq.to_string());
        let (s, pins) = a.get("/api/pins", "");
        let npins = pins.as_array().map_or(0, Vec::len);
        c.ok("表示項目", s == 200 && npins > 10, npins);
        let (s, nf) = a.get("/api/no-such-route", "");
        c.ok("無いところは 404（日本語の理由）", s == 404 && nf["error"].is_string(), s);
        let (s, bad) = a.get("/api/children", &q(&[("path", "Z:\\無い\\場所・日本語")]));
        let why = bad["error"].as_str().unwrap_or("").to_string();
        c.ok("開けない場所は 400 と日本語の理由", s == 400 && why.contains("開けません"), why);
        let all: Vec<bool> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..40)
                .map(|i| {
                    let a = &a;
                    sc.spawn(move || {
                        let (s, v) = a.get(if i % 2 == 1 { "/api/pins" } else { "/api/equipments" }, "");
                        s == 200 && if i % 2 == 1 { v.as_array().is_some_and(|x| x.len() > 10) } else { v.is_array() }
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or(false)).collect()
        });
        c.ok("40 本同時でも、それぞれの答えが届く", all.iter().all(|x| *x), "");

        // 3) ロット（設備 → 年 → 年月 → 日 → ロット をたどる）
        if let Some(top) = eq.as_array().and_then(|e| e.first()).and_then(|e| e["path"].as_str()).map(str::to_string) {
            opened = lots(&a, &mut c, &top);
        }

        // 4) ショートカットの帯の「作る」（試しの置き場 DT_LINK_DIRS のときだけ。本物のデスクトップには作らない）
        if info["testLinks"] == true && install["shortcut"]["ask"] == true {
            let (s, made) = a.post("/__desktop/shortcut", json!({}));
            let after = a.get("/__desktop/install", "").1;
            let sc = &after["shortcut"];
            let n = |k: &str| sc[k].as_array().map_or(0, Vec::len);
            c.ok(
                "「作る」を押すと、デスクトップとスタートにショートカットができる",
                s == 200 && n("links") > 0 && n("links") == n("places") && sc["ask"] != true,
                format!("{made} / {sc}"),
            );
        }
    }));
    if let Err(e) = body {
        let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        c.ok("自己診断が最後まで流れる", false, why);
    }
    let errs = errors().lock().map(|e| e.clone()).unwrap_or_default();
    c.ok("画面の落ちが無い", errs.is_empty(), errs.join(" / "));
    // 更新の係が置き場を確かめ終える（取り込み中なら済むまで）のを待ってから、その状態を添える（更新の通し cargo xtask verify-update が読む）
    for _ in 0..300 {
        update = a.get("/__desktop/update", "").1;
        if !["idle", "checking", "staging"].contains(&update["state"].as_str().unwrap_or("")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let ok = !c.0.is_empty() && c.0.iter().all(|x| x["ok"] == true);
    json!({"ok": ok, "results": c.0, "info": info, "update": update, "install": install, "lot": opened, "elapsed": t0.elapsed().as_secs_f64()})
}

/// ロットをたどって開き、中身を確かめる。画像のあるロット（{path, eq}）を返す。
fn lots(a: &Ask, c: &mut Checks, top: &str) -> Value {
    let mut path = top.to_string();
    let mut found = vec![];
    for _ in 0..6 {
        let ch = a.get("/api/children", &q(&[("path", &path)])).1;
        let ch = ch.as_array().cloned().unwrap_or_default();
        found = ch.iter().filter(|x| x["kind"] == "lot").cloned().collect::<Vec<_>>();
        match ch.iter().find(|x| x["kind"] == "dir") {
            Some(d) if found.is_empty() => path = d["path"].as_str().unwrap_or("").to_string(),
            _ => break,
        }
    }
    c.ok("木をたどってロットに届く", !found.is_empty(), &path);
    let mut with_img = None;
    for l in &found {
        let (lp, name) = (l["path"].as_str().unwrap_or(""), l["name"].as_str().unwrap_or(""));
        let t1 = Instant::now();
        let (so, _) = a.post("/api/open", json!({"lot": lp}));
        let mut st = Value::Null;
        for _ in 0..300 {
            st = a.get("/api/status", &q(&[("lot", lp)])).1;
            if st["finished"] == true {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        c.ok(
            &format!("ロットを開く（{name}）"),
            so == 200 && st["finished"] == true,
            format!("{:.2} 秒・{} 単位", t1.elapsed().as_secs_f64(), st["total"]),
        );
        let has = st["cabs"].as_array().is_some_and(|cs| cs.iter().any(|x| x["images"].as_array().is_some_and(|i| !i.is_empty())));
        if has && with_img.is_none() {
            with_img = Some((l.clone(), st.clone()));
        }
        let (si, inf) = a.get("/api/info", &q(&[("lot", lp)]));
        let ndat = inf["dat"].as_array().map_or(0, Vec::len);
        c.ok(&format!("ロット情報（{name}）"), si == 200 && ndat > 0 && !inf["timecheck"].is_null(), ndat);
    }
    let Some((l, st)) = with_img else { return Value::Null };
    let lp = l["path"].as_str().unwrap_or("").to_string();
    let cab = st["cabs"]
        .as_array()
        .and_then(|cs| cs.iter().find(|x| x["images"].as_array().is_some_and(|i| !i.is_empty())))
        .cloned()
        .unwrap_or_default();
    let (g, cb, nm) = (cab["group"].as_str().unwrap_or(""), cab["cab"].as_str().unwrap_or(""), cab["images"][0].as_str().unwrap_or(""));
    let one = q(&[("lot", &lp), ("g", g), ("cab", cb), ("name", nm)]);
    let th = a.raw("GET", "/thumb", &one, &Value::Null);
    let ctype =
        |r: &Reply| r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.clone()).unwrap_or_default();
    c.ok("縮小画像（JPEG）", th.status == 200 && ctype(&th).contains("jpeg"), th.status);
    let im = a.raw("GET", "/img", &one, &Value::Null);
    c.ok("原寸の画像（BMP）", im.status == 200 && im.body.starts_with(b"BM"), im.status);
    let lg = q(&[("lot", &lp), ("g", g)]);
    let (sm, m) = a.get("/api/imgmap", &lg);
    let nmap = m["map"].as_object().map_or(0, |o| o.len());
    c.ok("画像と欠陥の対応", sm == 200 && nmap > 0 && !m["final"].is_null(), m["info"].to_string());
    let (sii, ii) = a.get("/api/imginfo", &one);
    let ndet = ii["detect"].as_array().map_or(0, Vec::len);
    c.ok("画像情報", sii == 200 && ii["width"].as_f64().unwrap_or(0.0) > 0.0 && ndet > 5, format!("{}×{}", ii["width"], ii["height"]));
    let n = |v: &Value, k: &str| v[k].as_array().map_or(0, Vec::len);
    let (s1, mp) = a.get("/api/map", &lg);
    c.ok("MAP", s1 == 200 && mp["ok"] == true && n(&mp, "points") > 0, n(&mp, "points"));
    let (s2, pr) = a.get("/api/pairs", &q(&[("lot", &lp), ("g", g), ("tol", "5")]));
    c.ok("転写候補", s2 == 200 && pr["ok"] == true && n(&pr, "pairs") > 0, n(&pr, "pairs"));
    let (s3, pt) = a.get("/api/pitch", &q(&[("lot", &lp), ("g", g), ("skip", "1")]));
    c.ok("ピッチ候補", s3 == 200 && pt["ok"] == true && n(&pt, "chains") > 0, n(&pt, "chains"));
    // 仕分け: 同じ分類の画像 3 枚を見本にすると条件を割り出し、振り分ける（desktop/src/classify.rs）
    let mut by_kind: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (k, v) in m["map"].as_object().into_iter().flatten() {
        by_kind.entry(v["kname"].as_str().unwrap_or("").to_string()).or_default().push(k.clone());
    }
    if let Some((kind, keys)) = by_kind.iter().find(|(_, v)| v.len() >= 3) {
        let feats: Vec<Value> = keys[..3]
            .iter()
            .map(|k| {
                let (cab, name) = k.split_once('/').unwrap_or((k, ""));
                json!({"feat": a.get("/api/classify/feat", &q(&[("lot", &lp), ("g", g), ("cab", cab), ("name", name)])).1["feat"]})
            })
            .collect();
        let (sc, cj) = a.post("/api/classify", json!({"lot": lp, "g": g, "groups": [{"id": "t", "examples": feats}]}));
        let rules: Vec<String> =
            cj["groups"][0]["rules"].as_array().into_iter().flatten().map(|x| x["text"].as_str().unwrap_or("").to_string()).collect();
        let hit = cj["groups"][0]["hit"].as_i64().unwrap_or(0);
        c.ok(
            "仕分け（見本 3 枚から条件）",
            sc == 200 && !rules.is_empty() && hit >= 3,
            format!("{kind}: {}・{hit} 枚", rules.join(" かつ ")),
        );
    }
    // 計測の物差し（欠陥データの幅・長さと画像の上の欠陥から推定）
    let (ss, sc) = a.get("/api/scale", &q(&[("lot", &lp), ("g", g), ("eq", l["eq"].as_str().unwrap_or(""))]));
    let good = sc.is_null() || (sc["x"].as_f64().unwrap_or(0.0) > 0.0 && sc["y"].as_f64().unwrap_or(0.0) > 0.0);
    c.ok(
        "計測の物差し",
        ss == 200 && good,
        if sc.is_null() {
            "なし（px だけ）".to_string()
        } else {
            format!("幅 {}・長さ {} mm/px（{}）", sc["x"], sc["y"], sc["from"])
        },
    );
    l
}
