//! ロット検索: ロット番号で社内の LotDsp（ロット問い合わせの Web）を引き、ロットの項目と工程（作業実績）を取り込む
//! （LotScope の「ロット検索」を移した物。取り込んだ工程は転写・ピッチ計算の入力になる）。
//!
//! 読む道は 3 つ。答え（ロットと工程の値・取り込みの知らせ）はどの道でも同じ形で、LotScope と同じ値:
//! 1. API の道（api.rs）: ログインなしで LotDsp の API を引き、学んだ項目名で工程を組む。学び終えるまでは使わない
//! 2. 直に読む道（edge.rs）: 見えない Edge で LotDsp の画面を開いて検索し、進度情報の画面の HTML を読む（html.rs・read.rs）。
//!    ログインの欄が出たら押さずに kind login を返す（画面は「LotDsp の窓で読む」〈login_window〉で、利用者のログインを待って読み直せる）
//! 3. 保存した画面の道: 利用者が保存した進度情報の画面（HTML）から読む
//!
//! 画面で読めたら（2・3）、同じロットを API で引いて項目名を学ぶ（裏の糸。次から 1 の道が使える）。
//!
//! 問い合わせ（app.rs の振り分けから。答えは JSON。時間のかかる道は読み終えてから答える。画面は裏の糸から呼ぶ）:
//! - `POST /api/lotdsp/search {lot_no, login_window?}` → API の道が使えればそれで、だめなら直に読む道で
//!   → `{ok: true, route: "api"|"direct", window, lot, report, seconds}` か `{ok: false, kind, message, route, login_window}`
//!   （kind は LotScope と同じ言葉: invalid・busy・cancelled・disabled・unreachable・no_browser・browser・login・not_found・screen・parse）
//! - `GET /api/lotdsp/status`（いまの段）・`POST /api/lotdsp/cancel`
//! - `POST /api/lotdsp/import {html, lot_no}` → 保存した進度情報の画面から
//! - `GET /api/lotdsp/config` → `{url, api: {enabled, ready, missing, …}, direct: {enabled, login_window, browser}}`
//! - `GET /api/lotdsp/open-url?lot=&casting=&tab=` → LotDsp の画面を既定のブラウザで開く URL（open_url）
//!
//! 移さなかった物: LotScope が前の Python 版と例外の言葉まで合わせるための仕掛け（PyErr・J・held・本文の読み方の端）と、
//! 項目名の調査の道具（調べる・紐づけ・probe）。

pub mod api;
pub mod edge;
mod entities;
pub mod html;
pub mod http;
pub mod read;

use crate::app::Reply;
use crate::config::Config;
use crate::masters::{is_space, strip};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use unicode_normalization::UnicodeNormalization;

/// 設定の既定（config.rs の defaults の lotdsp。LotScope の lotdsp_import と同じ項目）
pub fn default_settings() -> Value {
    json!({
        "url": "http://nlmfangyweb1a/LotDspWeb/",
        "api": {"enabled": true, "timeout_seconds": 15},
        // browser が空なら Edge → Chrome を探す。login_window: ログインが要るとき LotDsp の窓（見える窓）で読めるようにする
        "direct": {"enabled": true, "browser": "", "timeout_seconds": 60, "login_window": true},
        "only_master_equipment": true,
        "actual_columns": {},
        "design_columns": {},
        "lot_labels": {}
    })
}

// ------------------------------------------------------------------ 値と字（LotScope と同じ読み方）
/// Python の str(値)（字はそのまま・小数は repr・null は None）
pub(crate) fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).into(),
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        Value::Number(n) => crate::pyfmt::py_repr(n.as_f64().unwrap_or(f64::NAN)),
        x => x.to_string(),
    }
}

/// Python の真偽
pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// str(v or "")
pub(crate) fn text_of(v: Option<&Value>) -> String {
    v.filter(|x| truthy(x)).map(py_str).unwrap_or_default()
}

/// 設定の秒（数か数の字。無い・読めなければ既定）
pub(crate) fn seconds(v: Option<&Value>, def: f64) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(def),
        Some(Value::String(s)) => py_float(s).unwrap_or(def),
        _ => def,
    }
}

/// 10 進の数字（ASCII と全角）
pub(crate) fn digit(c: char) -> Option<u32> {
    match c {
        '0'..='9' => Some(c as u32 - '0' as u32),
        '０'..='９' => Some(c as u32 - '０' as u32),
        _ => None,
    }
}

/// NFKC・前後の空白を除く
pub(crate) fn nfkc_strip(s: &str) -> String {
    strip(&s.nfkc().collect::<String>()).to_string()
}

/// NFKC・空白を除く（見出しを比べる形）
pub(crate) fn compact(s: &str) -> String {
    s.nfkc().filter(|c| !is_space(*c)).collect()
}

/// Python の float(字)（前後の空白・符号・小数点・指数・inf・nan・数字の間の _。数字は全角も）。読めなければ None
pub(crate) fn py_float(s: &str) -> Option<f64> {
    let t = s.trim_matches(|c: char| is_space(c) && !('\u{1c}'..='\u{1f}').contains(&c));
    let (neg, rest) = match t.chars().next() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    let lower = rest.to_ascii_lowercase();
    let v = if lower == "inf" || lower == "infinity" {
        f64::INFINITY
    } else if lower == "nan" {
        f64::NAN
    } else {
        // 数字は ASCII に、数字の間の _ は除く。ほかの字（空白・二つ目の符号など）は読めない
        let cs: Vec<char> = rest.chars().collect();
        let mut out = String::with_capacity(cs.len());
        for (i, c) in cs.iter().enumerate() {
            match (digit(*c), c) {
                (Some(d), _) => out.push(char::from_digit(d, 10)?),
                (None, '_') if i > 0 && digit(cs[i - 1]).is_some() && cs.get(i + 1).and_then(|n| digit(*n)).is_some() => {}
                (None, '.' | 'e' | 'E' | '+' | '-') => out.push(*c),
                _ => return None,
            }
        }
        let (mant, _) = out.split_once(['e', 'E']).unwrap_or((&out, ""));
        if !mant.chars().any(|c| c.is_ascii_digit()) || mant.contains(['+', '-']) {
            return None;
        }
        out.parse::<f64>().ok()?
    };
    Some(if neg { -v } else { v })
}

// ------------------------------------------------------------------ LotDsp の場所
/// 前後から除く空白（Python の str.strip と JS の trim のどちらでも空白の字。LotScope と同じ）
const SITE_SPACES: &[char] = &[
    '\t', '\n', '\x0b', '\x0c', '\r', ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
    '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}',
];
/// 検索の画面（場所に付ける）
pub const SEARCH_PAGE: &str = "/#/lotdsp";

/// LotDsp の場所（前後の空白を除き、# から後ろを捨て、末尾の / を除く）
pub fn site_base(url: &str) -> String {
    url.trim_matches(SITE_SPACES).split('#').next().unwrap_or("").trim_end_matches('/').to_string()
}

/// 場所に道を付ける（場所が空なら空）
pub fn with_site(url: &str, path: &str) -> String {
    let b = site_base(url);
    if b.is_empty() {
        b
    } else {
        b + path
    }
}

/// LotDsp の画面のタブ（番号は URL へ渡す値。名前は画面に並んでいる物）。既定は 1（進度情報）
pub const TABS: [(u32, &str); 8] = [
    (0, "ICAS情報"),
    (1, "進度情報"),
    (2, "製造情報"),
    (3, "試験情報"),
    (4, "品質情報"),
    (5, "クラッド情報"),
    (6, "焼鈍情報"),
    (7, "引当情報"),
];

/// encodeURIComponent
fn encode_component(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// LotDsp の画面を、ロットを指定して開く URL（LotScope・WaveLog の openLotDsp と同じ形）。linkkey ＝ 7 字のロット番号＋空白 3 つ＋
/// 7 字の鋳造番号（足りない所は空白）。この URL を開くと LotDsp の側が linkkey を読んで検索まで行う。tab が TABS に無ければ進度情報
pub fn open_url(url: &str, lot_no: &str, casting_no: &str, tab: &str) -> String {
    let field = |v: &str| format!("{:<7}", v.chars().take(7).collect::<String>());
    let tab = TABS.iter().find(|(n, _)| n.to_string() == tab).map(|(n, _)| *n).unwrap_or(1);
    let key = format!("{}   {}", field(lot_no), field(casting_no));
    format!("{}?linkkey={}&tab={tab}", with_site(url, SEARCH_PAGE), encode_component(&key))
}

/// 問いの本文（JSON の表）。空なら空の表。LotScope と同じ言葉で断る
pub fn body_object(body: &[u8]) -> Result<Map<String, Value>, String> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(o)) => Ok(o),
        Ok(_) => Err("本文の形が違います（表で送ってください）。".into()),
        Err(_) => Err("本文を JSON として読めません。".into()),
    }
}

// ------------------------------------------------------------------ ロット検索の係（アプリに 1 つ）
/// 道の答え（JSON）
fn failed(route: &str, kind: &str, message: &str) -> Value {
    json!({"ok": false, "route": route, "kind": kind, "message": message})
}

pub struct LotDsp {
    /// 作業場所（学びの覚え・LotDsp の窓のプロファイル）
    home: PathBuf,
    /// 最初の学びの覚えを探す LotScope の作業場所
    seeds: Vec<PathBuf>,
    keymap: Mutex<Option<api::KeyMap>>,
    direct: OnceLock<Arc<edge::Direct>>,
    /// 検索は同時に 1 つ
    turn: Mutex<()>,
    /// API の道で読んでいる間（ロット番号・始めた時刻）
    api_busy: Mutex<Option<(String, Instant)>>,
    cancel: AtomicBool,
    /// 学ぶのを待ってから答える（試験）
    pub sync_learn: AtomicBool,
}

impl LotDsp {
    pub fn new(home: &Path, seeds: Vec<PathBuf>) -> Arc<LotDsp> {
        Arc::new(LotDsp {
            home: home.to_path_buf(),
            seeds,
            keymap: Mutex::default(),
            direct: OnceLock::new(),
            turn: Mutex::default(),
            api_busy: Mutex::default(),
            cancel: AtomicBool::new(false),
            sync_learn: AtomicBool::new(false),
        })
    }

    /// 直に読む係を差し替える（試験。既定は最初に使うときに本物を作る）
    pub fn with_direct(self: Arc<Self>, d: Arc<edge::Direct>) -> Arc<Self> {
        let _ = self.direct.set(d);
        self
    }

    fn direct(&self) -> &Arc<edge::Direct> {
        self.direct.get_or_init(edge::Direct::real)
    }

    /// 学びの覚えを使う（無ければ読む。ほかの窓が書き替えていたら読み直す）
    fn with_map<T>(&self, f: impl FnOnce(&mut api::KeyMap) -> T) -> T {
        let mut g = self.keymap.lock().unwrap();
        let km = g.get_or_insert_with(|| api::KeyMap::load(&self.home.join(api::MAP_FILE), &self.seeds));
        km.refresh(&self.seeds);
        f(km)
    }

    /// 覚えを変えて保存する。保存に失敗したらメモリも前に戻す
    fn change(&self, f: impl FnOnce(&mut api::KeyMap)) -> std::io::Result<()> {
        self.with_map(|km| {
            let before = km.data.clone();
            f(km);
            km.save().inspect_err(|_| km.data = before)
        })
    }

    /// 画面で読めた後: 同じロットを API で引いて項目名を学ぶ（失敗は覚えの last_error に残すだけ）
    pub fn learn_from_html(&self, cfg: &api::ApiCfg, html: &str, lot_no: &str, settings: &Value) {
        let now = api::now_iso();
        let res: Result<(), (String, String)> = (|| {
            let screen = read::progress_tables(html, settings).map_err(|m| ("learn".to_string(), m))?;
            let result = api::call(lot_no, cfg).map_err(|e| (e.kind.to_string(), e.msg))?;
            let entity = api::entity_of(&result, cfg, lot_no).map_err(|e| (e.kind.to_string(), e.msg))?.clone();
            self.change(|km| api::learn(km, &entity, cfg, &screen, lot_no, &now)).map_err(|e| ("learn".to_string(), e.to_string()))
        })();
        if let Err((kind, message)) = res {
            let _ = self.change(|km| km.data["last_error"] = json!({"at": now, "lot": lot_no, "kind": kind, "message": message}));
        }
    }

    fn learn_later(self: &Arc<Self>, settings: &Value, html: String, lot_no: &str) {
        let cfg = api::ApiCfg::from(settings);
        if !cfg.enabled || lot_no.is_empty() {
            return;
        }
        if self.sync_learn.load(Ordering::SeqCst) {
            return self.learn_from_html(&cfg, &html, lot_no, settings);
        }
        let (me, lot, settings) = (self.clone(), lot_no.to_string(), settings.clone());
        let _ = std::thread::Builder::new().name("lotdsp-learn".into()).spawn(move || me.learn_from_html(&cfg, &html, &lot, &settings));
    }

    /// 保存した進度情報の画面（HTML）から取り込む
    pub fn import(self: &Arc<Self>, html: &str, lot_no: &str, settings: &Value, master: &[crate::masters::Row]) -> Value {
        let expect = read::norm_lot(lot_no);
        match read::read_html(html, master, settings, &expect) {
            Ok(r) => {
                let lot = r.lot["lot_no"].as_str().unwrap_or("").to_string();
                self.learn_later(settings, html.to_string(), &lot);
                json!({"ok": true, "route": "import", "lot": r.lot, "report": r.report})
            }
            Err(m) => failed("import", "parse", &m),
        }
    }

    /// API の道だけで読む（学んだ項目名で。学び終えていなければ kind not_ready）→ (ロット, 知らせ)
    pub fn by_api(&self, lot_no: &str, settings: &Value, master: &[crate::masters::Row]) -> Result<(Value, Value), api::ApiError> {
        let km = self.with_map(|km| km.clone());
        let t0 = Instant::now();
        let (lot, mut report) = api::read_lot(&km, &api::ApiCfg::from(settings), lot_no, master, settings)?;
        report["seconds"] = json!((t0.elapsed().as_secs_f64() * 10.0).round() / 10.0);
        Ok((lot, report))
    }

    /// ロット番号で読む（API の道 → 直に読む道）。window: LotDsp の窓で読む（ログインが要れば利用者のログインを待つ）
    pub fn search(self: &Arc<Self>, lot_no: &str, window: bool, settings: &Value, master: &[crate::masters::Row]) -> Value {
        let lot = match read::checked_lot(lot_no) {
            Ok(l) => l,
            Err(m) => return failed("", "invalid", &m),
        };
        let Ok(_turn) = self.turn.try_lock() else {
            return failed("", "busy", "いまほかのロットを LotDsp から読んでいます。終わってからもう一度押してください");
        };
        self.cancel.store(false, Ordering::SeqCst);
        let t0 = Instant::now();
        let done = |route: &str, lot: Value, mut report: Value, window: bool| {
            let s = (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0;
            report["seconds"] = json!(s);
            json!({"ok": true, "route": route, "window": window, "lot": lot, "report": report, "seconds": s})
        };
        // 1. API の道（学び終えていれば）。該当なしはほかの道でも同じ答えなのでそのまま返し、ほかの理由は直に読む道へ回す
        let api_cfg = api::ApiCfg::from(settings);
        let mut api_why = None;
        if api_cfg.enabled && self.with_map(|km| km.ready()) {
            *self.api_busy.lock().unwrap() = Some((lot.clone(), Instant::now()));
            let r = self.by_api(&lot, settings, master);
            *self.api_busy.lock().unwrap() = None;
            if self.cancel.swap(false, Ordering::SeqCst) {
                return failed("api", "cancelled", "中止しました");
            }
            match r {
                Ok((l, report)) => return done("api", l, report, false),
                Err(e) if e.kind == "not_found" => return failed("api", e.kind, &e.msg),
                Err(e) => api_why = Some(e.msg),
            }
        }
        // 2. 直に読む道
        let dcfg = edge::Cfg::from(settings, &self.home);
        if !dcfg.enabled {
            let m = api_why.unwrap_or_else(|| "LotDsp の API の項目名をまだ学んでいません".into());
            return failed(
                "direct",
                "disabled",
                &format!("{m}。LotDsp を直に読む設定も切ってあります（保存した進度情報の画面から取り込めます）"),
            );
        }
        match self.direct().fetch(&lot, &dcfg, window) {
            Ok(html) => match read::read_html(&html, master, settings, &lot) {
                Ok(r) => {
                    let got = r.lot["lot_no"].as_str().unwrap_or("").to_string();
                    self.learn_later(settings, html, &got);
                    done("direct", r.lot, r.report, window && dcfg.login_window)
                }
                Err(m) => failed("direct", "parse", &m),
            },
            Err(e) => {
                let mut v = failed("direct", &e.kind, &e.msg);
                // ログインが要る: LotDsp の窓（利用者がログインする見える窓）で読み直せるか
                v["login_window"] = json!(e.kind == "login" && !window && dcfg.login_window);
                v
            }
        }
    }

    /// いまの段 {busy, lot, route, stage, seconds, reused}
    pub fn status(&self) -> Value {
        if let Some((lot, t0)) = self.api_busy.lock().unwrap().as_ref() {
            return json!({"busy": true, "lot": lot, "route": "api", "stage": "call", "seconds": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0, "reused": false});
        }
        let mut s = self
            .direct
            .get()
            .map(|d| d.status())
            .unwrap_or_else(|| json!({"busy": false, "lot": "", "stage": "", "seconds": 0, "reused": false}));
        s["route"] = json!(if s["busy"] == true { "direct" } else { "" });
        s
    }

    /// 中止（読んでいる途中なら true）
    pub fn cancel(&self) -> bool {
        if self.api_busy.lock().unwrap().is_some() {
            self.cancel.store(true, Ordering::SeqCst);
            return true;
        }
        self.direct.get().is_some_and(|d| d.cancel())
    }

    /// 設定と学びの様子（画面が道を選び、説明を出すため）
    pub fn config(&self, settings: &Value) -> Value {
        let a = api::ApiCfg::from(settings);
        let d = edge::Cfg::from(settings, &self.home);
        let api = self.with_map(|km| {
            json!({"enabled": a.enabled, "ready": a.enabled && km.ready(), "missing": km.missing(), "learned": km.learned(),
                   "seeded_from": km.seeded_from, "last_error": km.data.get("last_error"), "login_free": km.data.get("login_free")})
        });
        let browser = edge::find_browser(&d.browser);
        let problem = if d.browser.is_empty() { String::new() } else { edge::trusted_browser(&d.browser) };
        json!({"url": strip(&text_of(settings.get("url"))), "search_url": d.search_url, "api_ready": a.enabled && api["ready"] == true,
               "direct_enabled": d.enabled, "api": api,
               "direct": {"enabled": d.enabled, "login_window": d.login_window, "browser": browser, "browser_problem": problem}})
    }

    /// アプリの終わり: 使い回しているブラウザを閉じる
    pub fn shutdown(&self) {
        if let Some(d) = self.direct.get() {
            d.shutdown();
        }
    }

    /// 問い合わせ（/api/lotdsp/…）。知らない道は None
    pub fn handle(
        self: &Arc<Self>,
        method: &str,
        path: &str,
        query: &str,
        body: &[u8],
        cfg: &Config,
        program: Option<&Path>,
    ) -> Option<Reply> {
        let settings = cfg.v.get("lotdsp").filter(|v| v.is_object()).cloned().unwrap_or_else(default_settings);
        let master = || crate::masters::Masters::load(cfg, program).equipment;
        Some(match self.answer(method, path, query, body, &settings, &master)? {
            Ok(v) => Reply::json(&v),
            Err(m) => Reply::error(400, &m),
        })
    }

    /// 問い合わせの答え（設定の lotdsp と設備マスタを渡す。試験はここを呼ぶ）。知らない道は None・問いの形の誤りは Err
    pub fn answer(
        self: &Arc<Self>,
        method: &str,
        path: &str,
        query: &str,
        body: &[u8],
        settings: &Value,
        master: &dyn Fn() -> Vec<crate::masters::Row>,
    ) -> Option<Result<Value, String>> {
        let settings = settings.clone();
        let v = match (method, path) {
            ("POST", "/api/lotdsp/search") => match body_object(body) {
                Err(m) => failed("", "invalid", &m),
                Ok(b) => match b.get("lot_no") {
                    Some(Value::String(s)) => self.search(s, b.get("login_window").is_some_and(truthy), &settings, &master()),
                    _ => failed("", "invalid", "ロット番号は字で送ってください。"),
                },
            },
            ("POST", "/api/lotdsp/import") => match body_object(body) {
                Err(m) => failed("import", "invalid", &m),
                // html・lot_no は無い・null なら空（LotScope と同じ）
                Ok(b) => match (b.get("html").unwrap_or(&Value::Null), b.get("lot_no").unwrap_or(&Value::Null)) {
                    (Value::String(_) | Value::Null, Value::String(_) | Value::Null) => self.import(
                        b.get("html").and_then(Value::as_str).unwrap_or(""),
                        b.get("lot_no").and_then(Value::as_str).unwrap_or(""),
                        &settings,
                        &master(),
                    ),
                    (Value::String(_) | Value::Null, _) => failed("import", "invalid", "ロット番号は字で送ってください。"),
                    _ => failed("import", "invalid", "HTML は字で送ってください。"),
                },
            },
            ("GET", "/api/lotdsp/status") => self.status(),
            ("POST", "/api/lotdsp/cancel") => json!({"cancelled": self.cancel()}),
            ("GET", "/api/lotdsp/config") => self.config(&settings),
            ("GET", "/api/lotdsp/open-url") => {
                let q = crate::app::parse_query(query);
                let arg = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
                let url = strip(&text_of(settings.get("url"))).to_string();
                if url.is_empty() || arg("lot").is_empty() {
                    return Some(Err("LotDsp の場所かロット番号がありません".into()));
                }
                let tab = TABS.iter().find(|(n, _)| n.to_string() == arg("tab")).unwrap_or(&TABS[1]);
                json!({"url": open_url(&url, arg("lot"), arg("casting"), arg("tab")), "tab": tab.0, "label": tab.1})
            }
            _ => return None,
        };
        Some(Ok(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_open_urls() {
        assert_eq!(site_base(" http://srv/LotDspWeb/#/lotdsp "), "http://srv/LotDspWeb");
        assert_eq!(with_site("http://srv/LotDspWeb/", api::API_PATH), "http://srv/LotDspWeb/service/lotdsp/search//searchAction");
        assert_eq!(with_site("  ", SEARCH_PAGE), "");
        assert_eq!(
            open_url("http://srv/LotDspWeb/", "L7150C0", "J66G16A", "x"),
            "http://srv/LotDspWeb/#/lotdsp?linkkey=L7150C0%20%20%20J66G16A&tab=1"
        );
        assert_eq!(
            open_url("http://srv/LotDspWeb", "L71", "", "3"),
            "http://srv/LotDspWeb/#/lotdsp?linkkey=L71%20%20%20%20%20%20%20%20%20%20%20%20%20%20&tab=3"
        );
    }

    #[test]
    fn python_floats() {
        assert_eq!(py_float(" 1_000.5 "), Some(1000.5));
        assert_eq!(py_float("１２"), Some(12.0));
        assert_eq!(py_float("-.5e1"), Some(-5.0));
        assert!(py_float("1,000").is_none() && py_float("").is_none() && py_float("1e").is_none() && py_float("--1").is_none());
        assert_eq!(py_str(&json!(7.0)), "7.0");
        assert_eq!(py_str(&json!(1e16)), "1e+16");
    }
}
