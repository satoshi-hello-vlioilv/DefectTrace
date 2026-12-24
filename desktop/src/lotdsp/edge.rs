//! 直に読む道: 見えない Edge（無ければ Chrome）を DevTools（CDP）で動かし、LotDsp の画面でロット番号を検索して、
//! 進度情報を描き終わった画面の HTML を取る（LotScope の lotdsp_direct.rs と同じ手順・同じ決まり）。
//!
//! 決まり:
//! - ログインはしない。ログインの欄が見えたら何も押さずに kind login（パスワードは扱わない）。
//!   LotDsp の窓（login_window）では見える窓を前に出し、利用者がログインし終えるのを待ってから続きを読む
//! - 見えない Edge は一時プロファイル（tpa-lotdsp-*）で動かし、閉じたら消す。窓はプロファイル（作業場所の lotdsp-window）を残す
//!   （ログインを覚えておくため）。起動のときに、前に落ちた窓が残した一時プロファイルを消す
//! - 同時に 1 つ（錠。読んでいる間の 2 つ目は kind busy）・途中の段（status）・中止（cancel。どの待ちの間も 0.1 秒ごとに見る）
//! - 使い回す: 読み終えたブラウザは keep_seconds（窓は window_keep_seconds）使わなければ見張りが閉じる。0 なら毎回閉じる
//! - 届くかはプロキシを通さない 1 回だけ。プロキシの答え（407・502・503・504）は届いていない
//! - Windows: 起こした Edge はこのプロセスのジョブ（閉じると中のプロセスを止める）に入れる（アプリが落ちても見えない Edge を残さない）・
//!   黒い窓を出さない（CREATE_NO_WINDOW）
//!
//! ページの中で動かす手順（PAGE_SCRIPT）は LotScope の lotdsp_direct.js と同じ物を、Rust の字として持つ（リポジトリは Rust だけ）。

use super::http;
use crate::guard::Hold;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// 途中の段（画面の段階表示の名前。LotScope と同じ）
pub const STAGES: [&str; 6] = ["reach", "open", "load", "login", "search", "read"];

/// LotDsp のページの中で動かす手順（__LOT__ はロット番号、__TOTAL_MS__ は待つ全体のミリ秒に置き換える）。
/// 入れるとすぐ戻り、手順は裏で進む。途中経過と結果は window.__tpaDirect = { stage, result } に置き、0.25 秒ごとに尋ねる。
///   stage … search（検索している）／ read（進度情報を読んでいる）
///   result … { ok: true, html } ／ { ok: false, kind, error }（kind: login・not_found・screen）
/// 人と同じにロット番号の欄へ入れて「検索」を 1 回押し、「進度情報」タブの実績の表の行数が落ち着いたら画面の HTML をそのまま返す。
/// ログインの欄が見えたら何も押さずに login を返す。使い回すと 2 回目からは検索のあとの画面（上の検索欄）から始まる
const PAGE_SCRIPT: &str = r##"window.__tpaDirect = { stage: 'search', result: null };
(async () => {
  const LOT = __LOT__;
  const TOTAL_MS = __TOTAL_MS__;
  const STEP_MS = 250;
  const NOT_FOUND_MS = 8000;
  const STABLE_TICKS = 3;
  const SEL = {
    login: '#input_userId',
    lot: ['#input_searchLtno', '#common_searchLtno'],
    search: 'button[ng-click="action.search()"]',
    message: '#messageArea',
  };
  const $ = (s) => document.querySelector(s);
  const norm = (s) => String(s || '').normalize('NFKC').replace(/\s+/g, '');
  const shown = (el) => !!el && el.isConnected && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden';
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const t0 = Date.now();
  const left = () => Math.max(0, TOTAL_MS - (Date.now() - t0));
  class Stop extends Error { constructor(kind, msg) { super(msg); this.kind = kind; } }
  async function until(fn, ms, kind, what) {
    const s = Date.now();
    for (;;) {
      const v = fn();
      if (v) return v;
      if (Date.now() - s >= ms) throw new Stop(kind, what);
      await sleep(STEP_MS);
    }
  }
  function pageLot() {
    for (const t of document.querySelectorAll('table')) {
      const r = t.rows;
      if (r.length === 2 && r[0].cells.length === 1 && norm(r[0].textContent) === 'ロット番号') return norm(r[1].textContent).toUpperCase();
    }
    return '';
  }
  function hitCount() {
    for (const el of [...document.querySelectorAll('.header-label')].filter(shown)) {
      const m = norm(el.textContent).match(/検索結果:(\d+)件/);
      if (m) return Number(m[1]);
    }
    return null;
  }
  const lotInput = () => SEL.lot.map((s) => $(s)).find(shown) || null;
  const pairedInspection = (input) => document.getElementById(input.id.replace(/Ltno$/, 'Knno'));
  function searchButtonFor(input) {
    for (let el = input.parentElement; el; el = el.parentElement) {
      const b = [...el.querySelectorAll(SEL.search)].find(shown);
      if (b) return b;
    }
    return null;
  }
  const loginShown = () => shown($(SEL.login)) || [...document.querySelectorAll('button')]
    .some((b) => shown(b) && /ログイン/.test(b.textContent || ''));
  const currentTab = () => norm(($('.MniTabTblSelTd') || {}).textContent);
  const tabLink = (name) => [...document.querySelectorAll('a.MniTabLnk')].find((a) => norm(a.textContent) === name);
  function actualTable() {
    const t = [...document.querySelectorAll('table')].find((x) => {
      const h = x.rows[0] ? [...x.rows[0].cells].map((c) => norm(c.textContent)) : [];
      return h.includes('設備') && h.includes('前オフ');
    });
    if (!t || !shown(t)) return null;
    return [...t.rows].slice(1).filter((r) => /^\d+$/.test(norm(r.cells[0] && r.cells[0].textContent))).length;
  }
  function put(el, v) {
    el.focus();
    el.value = v;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  }
  try {
    const input = await until(() => {
      if (loginShown()) throw new Stop('login', 'ロット問い合わせにログインが要ります（VPN）');
      return lotInput();
    }, Math.min(left(), 30000), 'screen', 'ロット問い合わせの検索画面が出ませんでした');
    const btn = await until(() => {
      if (loginShown()) throw new Stop('login', 'ロット問い合わせにログインが要ります（VPN）');
      return searchButtonFor(input);
    }, Math.min(left(), 15000), 'screen', '「検索」ボタンが見つかりません');
    const already = pageLot() === LOT && (hitCount() || 0) > 0;
    if (!already) {
      put(input, LOT);
      const kn = pairedInspection(input);
      if (kn && kn.value) put(kn, '');
      btn.click();
    }
    const clickedAt = Date.now();
    await until(() => {
      if (pageLot() === LOT && hitCount() !== 0) return true;
      if (hitCount() === 0 && Date.now() - clickedAt > NOT_FOUND_MS) {
        const why = norm(($(SEL.message) || {}).textContent);
        throw new Stop('not_found', `ロット問い合わせに ${LOT} が見つかりません（検索結果 0件${why ? '・' + why : ''}）`);
      }
      return false;
    }, left(), 'screen', `検索の結果が出ませんでした（${LOT}）`);
    window.__tpaDirect.stage = 'read';
    if (currentTab() !== '進度情報') {
      const a = tabLink('進度情報');
      if (!a) throw new Stop('screen', '「進度情報」タブが見つかりません');
      a.click();
    }
    let last = -1, same = 0;
    await until(() => {
      const n = currentTab() === '進度情報' && pageLot() === LOT ? actualTable() : null;
      if (n === null) { same = 0; last = -1; return false; }
      same = n === last ? same + 1 : 0;
      last = n;
      return same >= STABLE_TICKS;
    }, left(), 'screen', '進度情報の実績の表が出ませんでした');
    return { ok: true, html: document.documentElement.outerHTML };
  } catch (e) {
    return { ok: false, kind: e.kind || 'screen', error: String(e.message || e) };
  }
})().then((r) => { window.__tpaDirect.result = r; });
true"##;

/// 使い回すページの様子（場所・読み込みの様子・出ているロット番号）
const PAGE_STATE: &str = r#"(() => {
  const norm = (s) => String(s || '').normalize('NFKC').replace(/\s+/g, '');
  let lot = '';
  for (const t of document.querySelectorAll('table')) {
    const r = t.rows;
    if (r.length === 2 && r[0].cells.length === 1 && norm(r[0].textContent) === 'ロット番号') { lot = norm(r[1].textContent).toUpperCase(); break; }
  }
  return [location.href, document.readyState, lot];
})()"#;
const LOGIN_SHOWN: &str = r#"(() => {
  const shown = (el) => !!el && el.isConnected && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden';
  return shown(document.querySelector('#input_userId')) || [...document.querySelectorAll('button')].some((b) => shown(b) && /ログイン/.test(b.textContent || ''));
})()"#;
/// LotDsp の窓でログインを待つとき、ロット番号だけ欄に入れておく（ID・パスワードの欄には触れない）
const PREFILL: &str = r#"((lot) => {
  for (const id of ['input_searchLtno', 'common_searchLtno']) {
    const el = document.getElementById(id);
    if (el && !el.value) { el.value = lot; el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); }
  }
  return true;
})(__LOT__)"#;
const STATE_Q: &str = "window.__tpaDirect ? [window.__tpaDirect.stage, window.__tpaDirect.result] : null";

/// 読めない理由（kind: disabled・busy・cancelled・unreachable・no_browser・browser・login・not_found・screen）
#[derive(Debug, Clone, PartialEq)]
pub struct DirectError {
    pub kind: String,
    pub msg: String,
}

fn err<T>(kind: &str, msg: impl Into<String>) -> Result<T, DirectError> {
    Err(DirectError { kind: kind.into(), msg: msg.into() })
}

fn browser_err(msg: &str) -> DirectError {
    DirectError { kind: "browser".into(), msg: msg.into() }
}

type R<T> = Result<T, DirectError>;

/// 値の字（表の答えを読むとき）
fn text(v: Option<&Value>) -> String {
    v.map(super::py_str).unwrap_or_default()
}

/// ちょっとした乱数（WebSocket の覆い・一時プロファイルの名前。予測されても困らない所だけ）
fn rand_bytes<const N: usize>() -> [u8; N] {
    use std::hash::{BuildHasher, Hasher};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let mut out = [0u8; N];
    for (i, chunk) in out.chunks_mut(8).enumerate() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(SEQ.fetch_add(1, Ordering::Relaxed));
        h.write_usize(i);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        chunk.copy_from_slice(&h.finish().to_le_bytes()[..chunk.len()]);
    }
    out
}

// ------------------------------------------------------------------ 設定
#[derive(Debug, Clone)]
pub struct Cfg {
    pub enabled: bool,
    pub url: String,
    pub search_url: String,
    /// 使うブラウザ（空なら Edge → Chrome を探す）
    pub browser: String,
    pub timeout: f64,
    pub reach_timeout: f64,
    pub start_timeout: f64,
    pub extra_args: Vec<String>,
    pub keep: f64,
    pub login_window: bool,
    pub login_wait: f64,
    pub window_keep: f64,
    pub window_profile: PathBuf,
}

/// 道の字（前後の空白と「"」を除く）
fn unquote_path(v: Option<&Value>) -> String {
    crate::masters::strip(&super::text_of(v)).trim_matches('"').to_string()
}

impl Cfg {
    /// 設定の lotdsp（url と direct）から。home は作業場所（窓のプロファイルの既定の置き場）
    pub fn from(li: &Value, home: &Path) -> Cfg {
        let d = li.get("direct").cloned().unwrap_or(Value::Null);
        let url = crate::masters::strip(&super::text_of(li.get("url"))).to_string();
        let num = |k: &str, def: f64| super::seconds(d.get(k), def);
        let flag = |k: &str| d.get(k).is_none_or(super::truthy);
        let search = super::text_of(d.get("search_url"));
        let extra = match d.get("extra_args") {
            Some(Value::Array(a)) => a.iter().map(super::py_str).collect(),
            Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
            _ => vec![],
        };
        let profile = unquote_path(d.get("window_profile"));
        Cfg {
            enabled: flag("enabled") && !url.is_empty(),
            search_url: if search.is_empty() { super::with_site(&url, super::SEARCH_PAGE) } else { search },
            url,
            browser: unquote_path(d.get("browser")),
            timeout: num("timeout_seconds", 60.0),
            reach_timeout: num("reach_timeout_seconds", 4.0),
            start_timeout: num("start_timeout_seconds", 15.0),
            extra_args: extra,
            keep: num("keep_seconds", 300.0),
            login_window: flag("login_window"),
            login_wait: num("login_wait_seconds", 300.0),
            window_keep: num("window_keep_seconds", 1800.0),
            window_profile: if profile.is_empty() { home.join("lotdsp-window") } else { PathBuf::from(profile) },
        }
    }

    /// 閉じるまでの秒（見えない Edge は keep_seconds・LotDsp の窓は window_keep_seconds）
    pub fn keep_of(&self, visible: bool) -> f64 {
        if visible {
            self.window_keep
        } else {
            self.keep
        }
    }
}

// ------------------------------------------------------------------ ブラウザの場所
pub fn browser_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["msedge.exe", "chrome.exe"]
    } else {
        &["msedge", "microsoft-edge", "microsoft-edge-stable", "google-chrome", "chrome", "chromium", "chromium-browser"]
    }
}

#[cfg(windows)]
fn browser_roots() -> Vec<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from))
        .collect()
}

/// file_name（Windows は / と \ の両方で切る）
fn name_of(p: &str) -> String {
    let cut = if cfg!(windows) { p.rsplit(['\\', '/']).next() } else { p.rsplit('/').next() };
    cut.unwrap_or("").to_string()
}

/// Windows の道を比べる形（\\?\ を除き、区切りを \ に、大小を見ない）
#[cfg(any(windows, test))]
fn win_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.strip_prefix("\\\\?\\UNC\\").map(|x| format!("\\\\{x}")).unwrap_or(s);
    let s = s.strip_prefix("\\\\?\\").map(str::to_string).unwrap_or(s);
    s.trim_end_matches('\\').to_lowercase()
}

/// real が root の下か（区切りの段ごと・大小を見ない）
#[cfg(any(windows, test))]
fn win_under(real: &Path, root: &Path) -> bool {
    let (a, b) = (win_key(real), win_key(root));
    a == b || a.starts_with(&format!("{b}\\"))
}

/// 設定のブラウザを起こしてよいか → 理由（よければ ""）。安全のため Edge・Chrome の名前の実行ファイルだけを起こす
pub fn trusted_browser(path: &str) -> String {
    let names = browser_names();
    if !names.contains(&name_of(path).to_lowercase().as_str()) {
        return format!("ブラウザは {} だけを指せます（安全のため、ほかの実行ファイルは起こしません）。", names.join("・"));
    }
    #[cfg(windows)]
    {
        if path.starts_with("\\\\") || path.starts_with("//") {
            return "ネットワークの場所のブラウザは起こしません（この PC の Program Files にある物を指してください）。".into();
        }
        let resolve = |p: &Path| std::fs::canonicalize(p).or_else(|_| std::path::absolute(p));
        let Ok(real) = resolve(Path::new(path)) else { return "そのファイルがありません。".into() };
        if !browser_roots().iter().any(|r| resolve(r).map(|r| win_under(&real, &r)).unwrap_or(false)) {
            return "Program Files か、この人の AppData の下にあるブラウザだけを指せます。".into();
        }
    }
    String::new()
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| [dir.join(name), dir.join(format!("{name}.exe"))])
        .find(|c| c.is_file())
}

/// 使うブラウザ（設定があればそれ〈Edge・Chrome の決まった形だけ〉、無ければ Edge → Chrome の既知の場所）
pub fn find_browser(configured: &str) -> Option<String> {
    if !configured.is_empty() {
        return (trusted_browser(configured).is_empty() && Path::new(configured).is_file()).then(|| configured.to_string());
    }
    let mut cands: Vec<PathBuf> = vec![];
    #[cfg(windows)]
    for base in browser_roots() {
        cands.push(base.join("Microsoft").join("Edge").join("Application").join("msedge.exe"));
        cands.push(base.join("Google").join("Chrome").join("Application").join("chrome.exe"));
    }
    cands.extend(
        ["msedge", "microsoft-edge", "microsoft-edge-stable", "google-chrome", "chromium", "chromium-browser"]
            .iter()
            .filter_map(|n| which(n)),
    );
    cands.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
}

/// LotDsp のサイトへ届くか（プロキシを通さない 1 回だけ。HTTP の答えでもプロキシの答えは届いていない）
pub fn reachable(url: &str, timeout: f64) -> bool {
    timeout.is_finite()
        && timeout > 0.0
        && http::request(url, None, &[], Duration::from_secs_f64(timeout.min(3600.0))).is_ok_and(|r| http::reached(r.status))
}

// ------------------------------------------------------------------ WebSocket（DevTools 用の最小限）
fn b64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk.iter().fold(0u32, |acc, x| (acc << 8) | *x as u32) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            out.push(if i <= chunk.len() { A[((n >> (18 - 6 * i)) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// 枠を作る（送る側は必ず覆う）
pub fn frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut f = vec![0x80 | opcode];
    let n = payload.len();
    if n < 126 {
        f.push(0x80 | n as u8);
    } else if n < 65536 {
        f.push(0x80 | 126);
        f.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        f.push(0x80 | 127);
        f.extend_from_slice(&(n as u64).to_be_bytes());
    }
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

/// 揃った枠を 1 つ取り出す → (fin, opcode, payload)。揃っていなければ None（読んだ途中の字は捨てない）
pub fn take_frame(buf: &mut Vec<u8>) -> Option<(bool, u8, Vec<u8>)> {
    if buf.len() < 2 {
        return None;
    }
    let (b1, b2) = (buf[0], buf[1]);
    let (mut n, mut at) = ((b2 & 0x7F) as u64, 2usize);
    if n == 126 {
        n = u16::from_be_bytes([*buf.get(2)?, *buf.get(3)?]) as u64;
        at = 4;
    } else if n == 127 {
        n = u64::from_be_bytes(buf.get(2..10)?.try_into().ok()?);
        at = 10;
    }
    let mask = if b2 & 0x80 != 0 {
        let m: [u8; 4] = buf.get(at..at + 4)?.try_into().ok()?;
        at += 4;
        Some(m)
    } else {
        None
    };
    let n = usize::try_from(n).ok()?;
    let mut payload: Vec<u8> = buf.get(at..at + n)?.to_vec();
    if let Some(m) = mask {
        payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= m[i % 4]);
    }
    buf.drain(..at + n);
    Some((b1 & 0x80 != 0, b1 & 0x0F, payload))
}

pub struct Ws {
    sock: TcpStream,
    buf: Vec<u8>,
    parts: Vec<u8>,
    pub url: String,
}

impl Ws {
    pub fn connect(url: &str, timeout: f64) -> R<Ws> {
        let no = || browser_err("ブラウザのページに接続できませんでした");
        let rest = url.strip_prefix("ws://").ok_or_else(no)?;
        let (hostport, path) = rest.split_once('/').map(|(a, b)| (a, format!("/{b}"))).unwrap_or((rest, "/".into()));
        let addr = std::net::ToSocketAddrs::to_socket_addrs(hostport).ok().and_then(|mut a| a.next()).ok_or_else(no)?;
        let t = Duration::from_secs_f64(timeout.max(0.1));
        let mut sock = TcpStream::connect_timeout(&addr, t).map_err(|_| no())?;
        let _ = sock.set_nodelay(true);
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {hostport}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            b64(&rand_bytes::<16>())
        );
        let _ = sock.set_write_timeout(Some(t));
        let cut = || browser_err("ブラウザとの接続が切れました（DevTools の握手）");
        sock.write_all(req.as_bytes()).map_err(|_| cut())?;
        let _ = sock.set_read_timeout(Some(t));
        let mut head: Vec<u8> = vec![];
        let mut chunk = [0u8; 4096];
        let end = loop {
            if let Some(e) = head.windows(4).position(|w| w == b"\r\n\r\n") {
                break e;
            }
            match sock.read(&mut chunk) {
                Ok(0) | Err(_) => return Err(cut()),
                Ok(n) => head.extend_from_slice(&chunk[..n]),
            }
        };
        let first = head[..end].split(|b| *b == b'\n').next().unwrap_or(&[]);
        if !first.windows(5).any(|w| w == b" 101 ") {
            return err("browser", "ブラウザが DevTools の接続を断りました（管理者の設定で止められている可能性があります）");
        }
        Ok(Ws { sock, buf: head[end + 4..].to_vec(), parts: vec![], url: url.to_string() })
    }

    pub fn send(&mut self, text: &str) -> R<()> {
        self.sock.write_all(&frame(0x1, text.as_bytes(), rand_bytes::<4>())).map_err(|_| browser_err("ブラウザとの接続が切れました"))
    }

    /// 1 つの文を受ける。deadline（時計の秒）を過ぎたら Ok(None)。待つ間は 0.1 秒ごとに check（中止）を見る
    pub fn recv(&mut self, deadline: f64, now: &dyn Fn() -> f64, check: &dyn Fn() -> R<()>) -> R<Option<String>> {
        loop {
            let Some((fin, opcode, payload)) = take_frame(&mut self.buf) else {
                check()?;
                if now() > deadline {
                    return Ok(None);
                }
                let _ = self.sock.set_read_timeout(Some(Duration::from_millis(100)));
                let mut chunk = vec![0u8; 65536];
                match self.sock.read(&mut chunk) {
                    Ok(0) => return err("browser", "ブラウザとの接続が切れました"),
                    Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Err(_) => return err("browser", "ブラウザとの接続が切れました"),
                }
                continue;
            };
            match opcode {
                0x9 => {
                    let _ = self.sock.write_all(&frame(0xA, &payload[..payload.len().min(125)], rand_bytes::<4>()));
                }
                0x8 => return err("browser", "ブラウザが接続を閉じました"),
                0x0..=0x2 => {
                    self.parts.extend_from_slice(&payload);
                    if fin {
                        return Ok(Some(String::from_utf8_lossy(&std::mem::take(&mut self.parts)).into_owned()));
                    }
                }
                _ => {}
            }
        }
    }

    pub fn close(&mut self) {
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
    }
}

// ------------------------------------------------------------------ ページ（DevTools Protocol）
/// 時計と中止（呼ぶ側の文脈）
pub struct Cx<'a> {
    pub now: &'a (dyn Fn() -> f64 + Send + Sync),
    pub cancel: &'a dyn Fn() -> R<()>,
}

/// 1 つのページへの呼び出し（試験は作り物に差し替える）
pub trait Page: Send {
    /// 呼んで答え（result）を待つ。timeout 秒で screen「時間切れ」。cancellable なら待つ間に中止を見る
    fn call(&mut self, method: &str, params: Value, timeout: f64, cancellable: bool, cx: &Cx) -> R<Value>;
    fn close(&mut self);
    fn url(&self) -> String;
}

pub struct Cdp {
    ws: Ws,
    next_id: u64,
}

impl Cdp {
    pub fn connect(ws_url: &str, timeout: f64) -> R<Cdp> {
        Ok(Cdp { ws: Ws::connect(ws_url, timeout)?, next_id: 0 })
    }
}

impl Page for Cdp {
    fn call(&mut self, method: &str, params: Value, timeout: f64, cancellable: bool, cx: &Cx) -> R<Value> {
        self.next_id += 1;
        let mid = self.next_id;
        let params = if params.is_null() { json!({}) } else { params };
        self.ws.send(&json!({"id": mid, "method": method, "params": params}).to_string())?;
        let deadline = (cx.now)() + timeout;
        let none = || Ok(());
        let check: &dyn Fn() -> R<()> = if cancellable { cx.cancel } else { &none };
        loop {
            let Some(got) = self.ws.recv(deadline, cx.now, check)? else {
                return err("screen", "ロット問い合わせの画面の応答がありません（時間切れ）");
            };
            let Ok(msg) = serde_json::from_str::<Value>(&got) else { return err("browser", "ブラウザの答えを読めません") };
            if msg.get("id").and_then(Value::as_u64) != Some(mid) {
                continue; // 知らせ（event）は読まない
            }
            if let Some(e) = msg.get("error") {
                return err("browser", format!("ブラウザの操作に失敗しました（{}）", text(e.get("message"))));
            }
            return Ok(msg.get("result").filter(|r| super::truthy(r)).cloned().unwrap_or(json!({})));
        }
    }

    fn close(&mut self) {
        self.ws.close();
    }

    fn url(&self) -> String {
        self.ws.url.clone()
    }
}

/// Runtime.evaluate（returnByValue）→ 値。ページの中の誤りは screen
pub fn eval(p: &mut dyn Page, expr: &str, timeout: f64, cx: &Cx) -> R<Value> {
    let r = p.call("Runtime.evaluate", json!({"expression": expr, "returnByValue": true, "awaitPromise": false}), timeout, true, cx)?;
    if let Some(d) = r.get("exceptionDetails").filter(|d| super::truthy(d)) {
        let desc = d.get("exception").and_then(|e| e.get("description")).filter(|x| super::truthy(x)).or(d.get("text"));
        return err("screen", format!("ページの中の手順が止まりました（{}）", desc.map(super::py_str).unwrap_or_else(|| "None".into())));
    }
    Ok(r.get("result").and_then(|x| x.get("value")).cloned().unwrap_or(Value::Null))
}

// ------------------------------------------------------------------ 起こしたブラウザ
/// 起こしたプロセス（試験は作り物）
pub trait Proc: Send {
    fn alive(&mut self) -> bool;
    /// secs 秒まで終わるのを待つ（終われば true）
    fn wait(&mut self, secs: f64) -> bool;
    fn kill(&mut self);
}

pub struct Child(pub std::process::Child);

impl Proc for Child {
    fn alive(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
    fn wait(&mut self, secs: f64) -> bool {
        let end = std::time::Instant::now() + Duration::from_secs_f64(secs.max(0.0));
        while self.alive() {
            if std::time::Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }
    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Browser {
    pub exe: String,
    pub extra: Vec<String>,
    pub visible: bool,
    keep_profile: bool,
    pub profile: PathBuf,
    proc: Option<Box<dyn Proc>>,
    pub page: Option<Box<dyn Page>>,
    pub used: f64,
}

impl Browser {
    pub fn alive(&mut self) -> bool {
        self.proc.as_mut().is_some_and(|p| p.alive())
    }

    pub fn close(&mut self, cx: &Cx) {
        let polite = self.page.is_some();
        if let Some(mut p) = self.page.take() {
            let _ = p.call("Browser.close", json!({}), 3.0, false, cx);
            p.close();
        }
        if let Some(mut proc) = self.proc.take() {
            // DevTools につながる前（起動を待つ間の中止など）は、閉じてと頼めないのですぐ止める
            if !proc.wait(if polite { 5.0 } else { 0.1 }) {
                proc.kill();
            }
        }
        if !self.keep_profile {
            remove_profile(&self.profile);
        }
    }

    fn page(&mut self) -> &mut dyn Page {
        self.page.as_mut().expect("ページ").as_mut()
    }
}

fn remove_profile(p: &Path) {
    for _ in 0..10 {
        let _ = std::fs::remove_dir_all(p);
        if !p.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300)); // Windows ではブラウザが消えるまでファイルが掴まれている
    }
}

/// 前に落ちたアプリが残した一時プロファイル（tpa-lotdsp-*。1 分より前に書いた物）を消す
pub fn sweep_profiles(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(60));
        if e.file_name().to_string_lossy().starts_with("tpa-lotdsp-") && old && e.path().is_dir() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn temp_profile(base: &Path) -> PathBuf {
    let name: String = rand_bytes::<6>().iter().map(|b| format!("{b:02x}")).collect();
    let p = base.join(format!("tpa-lotdsp-{name}"));
    let _ = std::fs::create_dir_all(&p);
    p
}

/// ブラウザを起こす係（試験は作り物の DevTools・作り物のプロセス）
pub trait Launch: Send + Sync {
    fn launch(
        &self,
        exe: &str,
        extra: &[String],
        visible: bool,
        profile: &Path,
        start_timeout: f64,
        cx: &Cx,
    ) -> R<(Box<dyn Proc>, Box<dyn Page>)>;
    fn find_browser(&self, configured: &str) -> Option<String> {
        find_browser(configured)
    }
    fn reachable(&self, url: &str, timeout: f64) -> bool {
        reachable(url, timeout)
    }
}

/// 本物のブラウザ（Edge・Chrome）を起こす
pub struct RealLaunch;

/// このプロセスのジョブに入れる。ジョブはプロセスが終わる（落ちる）と閉じ、中のプロセス（起こした Edge とその子）を止める
#[cfg(windows)]
fn job_assign(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    static JOB: OnceLock<usize> = OnceLock::new();
    let h = *JOB.get_or_init(|| unsafe {
        let Ok(h) = CreateJobObjectW(None, windows::core::PCWSTR::null()) else { return 0 };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let _ = SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        h.0 as usize
    });
    if h != 0 {
        unsafe {
            let _ = AssignProcessToJobObject(HANDLE(h as *mut std::ffi::c_void), HANDLE(child.as_raw_handle()));
        }
    }
}

/// 起こしたブラウザが書く DevToolsActivePort の口を待つ
fn devtools_port(profile: &Path, proc: &mut dyn Proc, timeout: f64, cx: &Cx) -> R<u16> {
    let f = profile.join("DevToolsActivePort");
    let end = (cx.now)() + timeout;
    while (cx.now)() < end {
        (cx.cancel)()?;
        if !proc.alive() {
            return err(
                "browser",
                "ブラウザがすぐに終わりました（管理者の設定でヘッドレス起動・DevTools が止められている可能性があります）",
            );
        }
        if let Some(p) =
            std::fs::read_to_string(&f).ok().and_then(|t| t.lines().next().and_then(|l| l.trim().parse::<u16>().ok())).filter(|p| *p != 0)
        {
            return Ok(p);
        }
        nap(0.1, cx)?;
    }
    err(
        "browser",
        format!("ブラウザの DevTools が開きませんでした（{timeout} 秒待ちました。管理者の設定で止められているか、起動に時間がかかっている可能性があります）"),
    )
}

/// /json/list のページの口（skip の口は飛ばす）
fn page_ws(port: u16, timeout: f64, skip: &[String], cx: &Cx) -> R<String> {
    let end = (cx.now)() + timeout;
    while (cx.now)() < end {
        if let Ok(r) = http::request(&format!("http://127.0.0.1:{port}/json/list"), None, &[], Duration::from_secs(3)) {
            if let Ok(Value::Array(list)) = serde_json::from_slice::<Value>(&r.body) {
                let page = list
                    .iter()
                    .filter(|t| t.get("type").and_then(Value::as_str) == Some("page"))
                    .filter_map(|t| t.get("webSocketDebuggerUrl").and_then(Value::as_str).filter(|u| !u.is_empty()))
                    .find(|u| !skip.iter().any(|s| s == u));
                if let Some(p) = page {
                    return Ok(p.to_string());
                }
            }
        }
        nap(0.1, cx)?;
    }
    err("browser", "ブラウザのページに接続できませんでした")
}

impl Launch for RealLaunch {
    fn launch(
        &self,
        exe: &str,
        extra: &[String],
        visible: bool,
        profile: &Path,
        start_timeout: f64,
        cx: &Cx,
    ) -> R<(Box<dyn Proc>, Box<dyn Page>)> {
        let mut args: Vec<String> = if visible {
            vec!["--app=about:blank".into(), "--window-size=1280,900".into()]
        } else {
            vec!["--headless=new".into(), "--disable-gpu".into(), "--window-size=1600,1000".into()]
        };
        args.extend([
            "--remote-debugging-port=0".to_string(),
            format!("--user-data-dir={}", profile.display()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-extensions".into(),
            "--disable-sync".into(),
            "--disable-background-networking".into(),
            "--disable-component-update".into(),
        ]);
        args.extend(extra.iter().cloned());
        if !visible {
            args.push("about:blank".into());
        }
        let mut cmd = std::process::Command::new(exe);
        cmd.args(&args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: 黒い窓を出さない
        }
        let child = cmd.spawn().map_err(|_| browser_err("ブラウザを起こせません（実行できるファイルか確かめてください）"))?;
        #[cfg(windows)]
        job_assign(&child);
        let mut proc: Box<dyn Proc> = Box::new(Child(child));
        let started = (|| {
            let port = devtools_port(profile, proc.as_mut(), start_timeout, cx)?;
            let page_timeout = start_timeout.max(10.0);
            let mut skip: Vec<String> = vec![];
            loop {
                let mut cdp = Cdp::connect(&page_ws(port, page_timeout, &skip, cx)?, 10.0)?;
                if !visible || skip.len() >= 5 {
                    return Ok(cdp);
                }
                // LotDsp の窓は、窓に属するページを選ぶ（部品のページは窓を持たない）
                match cdp.call("Browser.getWindowForTarget", json!({}), 5.0, true, cx) {
                    Ok(_) => return Ok(cdp),
                    Err(e) if e.kind == "cancelled" => return Err(e),
                    Err(_) => {
                        skip.push(cdp.url());
                        Page::close(&mut cdp);
                    }
                }
            }
        })();
        match started {
            Ok(cdp) => Ok((proc, Box::new(cdp))),
            Err(e) => {
                if !proc.wait(0.1) {
                    proc.kill();
                }
                Err(e)
            }
        }
    }
}

/// secs 秒待つ（0.1 秒ごとに中止を見る）
pub fn nap(secs: f64, cx: &Cx) -> R<()> {
    let end = (cx.now)() + secs;
    loop {
        (cx.cancel)()?;
        let left = end - (cx.now)();
        if left <= 0.0 {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs_f64(left.min(0.1)));
    }
}

// ------------------------------------------------------------------ 本体（このプロセスに 1 つ）
#[derive(Default)]
struct Status {
    lot: String,
    stage: String,
    since: f64,
    reused: bool,
}

/// 時計（秒）。試験は差し替える
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
/// 見張りの眠り（秒）。試験は差し替えた時計に合わせる
pub type Sleep = Arc<dyn Fn(f64) + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0))
}

struct WatchState {
    alive: bool,
    cfg: Option<Cfg>,
}

pub struct Direct {
    busy: AtomicBool,
    turn: Mutex<()>,
    status: Mutex<Status>,
    cancel: AtomicBool,
    session: Mutex<Option<Browser>>,
    watch: Mutex<WatchState>,
    wake: (Mutex<bool>, Condvar),
    clock: Clock,
    sleep: Sleep,
    launch: Box<dyn Launch>,
    /// 見えない Edge の一時プロファイルを作る所（既定は OS の一時フォルダ）
    temp: Mutex<PathBuf>,
}

/// 秒（小数 1 桁）
fn seconds_of(t0: f64, t1: f64) -> f64 {
    ((t1 - t0).max(0.0) * 10.0).round() / 10.0
}

impl Direct {
    pub fn new(launch: Box<dyn Launch>, clock: Clock, sleep: Sleep) -> Arc<Direct> {
        Arc::new(Direct {
            busy: AtomicBool::new(false),
            turn: Mutex::new(()),
            status: Mutex::default(),
            cancel: AtomicBool::new(false),
            session: Mutex::new(None),
            watch: Mutex::new(WatchState { alive: false, cfg: None }),
            wake: (Mutex::new(false), Condvar::new()),
            clock,
            sleep,
            launch,
            temp: Mutex::new(std::env::temp_dir()),
        })
    }

    /// 本物のブラウザを起こす係（前に落ちたアプリの一時プロファイルを消してから）
    pub fn real() -> Arc<Direct> {
        sweep_profiles(&std::env::temp_dir());
        Direct::new(Box::new(RealLaunch), system_clock(), Arc::new(|s| std::thread::sleep(Duration::from_secs_f64(s.max(0.0)))))
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    /// 一時プロファイルを作る所を替える（試験: ほかの試験の一時プロファイルと混ざらないように）
    pub fn set_temp(&self, dir: &Path) {
        *self.temp.hold() = dir.to_path_buf();
    }

    fn check_cancel(&self) -> R<()> {
        if self.cancel.load(Ordering::SeqCst) && self.busy.load(Ordering::SeqCst) {
            return err("cancelled", "中止しました");
        }
        Ok(())
    }

    fn stage(&self, name: &str) -> R<()> {
        self.status.hold().stage = name.into();
        self.check_cancel()
    }

    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// いまの途中経過 {busy, lot, stage, seconds, reused}
    pub fn status(&self) -> Value {
        let busy = self.busy();
        let s = self.status.hold();
        if !busy {
            return json!({"busy": false, "lot": "", "stage": "", "seconds": 0, "reused": s.reused});
        }
        json!({"busy": true, "lot": s.lot, "stage": s.stage, "seconds": seconds_of(s.since, self.now()), "reused": s.reused})
    }

    /// 中止: 読んでいる途中なら止める（止めたら true）
    pub fn cancel(&self) -> bool {
        let busy = self.busy();
        if busy {
            self.cancel.store(true, Ordering::SeqCst);
        }
        busy
    }

    fn close_browser(&self, mut b: Browser) {
        self.bump();
        let none = || Ok(());
        b.close(&Cx { now: &*self.clock, cancel: &none });
    }

    /// 使い回しているブラウザを閉じる（アプリの終わり）。読んでいる途中なら中止を頼み、3 秒まで待つ
    pub fn shutdown(&self) {
        if self.busy() {
            self.cancel.store(true, Ordering::SeqCst);
        }
        let end = std::time::Instant::now() + Duration::from_secs(3);
        let mut guard = loop {
            match self.session.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) if std::time::Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Err(std::sync::TryLockError::WouldBlock) => return,
            }
        };
        let b = guard.take();
        drop(guard);
        match b {
            Some(b) => self.close_browser(b),
            None => self.bump(),
        }
    }

    /// 見張りに「ブラウザが替わった」と知らせる
    fn bump(&self) {
        let (m, cv) = &self.wake;
        *m.hold() = true;
        cv.notify_all();
    }

    /// 見張り（1 つ）を起こす
    fn idle_watch(self: &Arc<Self>, cfg: &Cfg) {
        {
            let mut w = self.watch.hold();
            w.cfg = Some(cfg.clone());
            if w.alive {
                return;
            }
            w.alive = true;
        }
        let me = self.clone();
        let _ = std::thread::Builder::new().name("lotdsp-idle".into()).spawn(move || me.watch_loop());
    }

    fn watch_loop(&self) {
        loop {
            // 起きるたびに、いまのブラウザをその種類の秒数で測る。読んでいる最中（錠）は閉じない
            let (keep, gone) = {
                let Ok(mut s) = self.session.try_lock() else {
                    (self.sleep)(1.0);
                    continue;
                };
                let cfg = self.watch.hold().cfg.clone();
                let keep = match (s.as_ref(), cfg) {
                    (Some(b), Some(c)) => c.keep_of(b.visible),
                    _ => 0.0,
                };
                if s.is_none() || keep <= 0.0 {
                    self.watch.hold().alive = false;
                    return;
                }
                let idle = !self.busy() && self.now() - s.as_ref().unwrap().used > keep;
                (keep, if idle { s.take() } else { None })
            };
            if let Some(b) = gone {
                self.close_browser(b);
                continue;
            }
            // 1 秒ずつ待ち、ブラウザが替わったら（wake）すぐ測り直す
            let end = self.now() + (keep / 4.0).clamp(5.0, 30.0);
            loop {
                {
                    let mut w = self.wake.0.hold();
                    if *w {
                        *w = false;
                        break;
                    }
                }
                let left = end - self.now();
                if left <= 0.0 {
                    break;
                }
                (self.sleep)(left.min(1.0));
            }
        }
    }

    /// ロット番号で LotDsp を検索し、進度情報を描き終わった画面の HTML を返す。window: LotDsp の窓で読む（ログインを待つ）
    pub fn fetch(self: &Arc<Self>, lot_no: &str, cfg: &Cfg, window: bool) -> R<String> {
        if !cfg.enabled {
            return err("disabled", "LotDsp を直に読む設定が切ってあります（設定の lotdsp.direct.enabled）");
        }
        let Ok(_turn) = self.turn.try_lock() else {
            return err("busy", "いまほかのロットを LotDsp から読んでいます。終わってからもう一度押してください");
        };
        self.busy.store(true, Ordering::SeqCst);
        self.cancel.store(false, Ordering::SeqCst);
        *self.status.hold() = Status { lot: lot_no.into(), stage: String::new(), since: self.now(), reused: false };
        let out = (|| {
            let visible = window && cfg.login_window;
            let mut slot = self.session.hold();
            let html = self.drive(&mut slot, cfg, lot_no, visible)?;
            // 閉じるかは、使ったブラウザの種類の秒数で決める（見張りと同じ keep_of）
            if slot.as_ref().is_some_and(|b| cfg.keep_of(b.visible) <= 0.0) {
                let b = slot.take().unwrap();
                drop(slot);
                self.close_browser(b);
            }
            Ok(html)
        })();
        self.status.hold().stage = String::new();
        self.busy.store(false, Ordering::SeqCst);
        out
    }

    fn close_slot(&self, slot: &mut Option<Browser>) {
        if let Some(b) = slot.take() {
            self.close_browser(b);
        }
    }

    fn drive(self: &Arc<Self>, slot: &mut Option<Browser>, cfg: &Cfg, lot: &str, visible: bool) -> R<String> {
        let cancel = || self.check_cancel();
        let cx = Cx { now: &*self.clock, cancel: &cancel };
        for attempt in 0..2 {
            if !slot.as_mut().is_some_and(|b| b.alive()) {
                self.stage("reach")?;
                if !self.reach_or_cancel(&super::site_base(&cfg.url), cfg.reach_timeout)? {
                    return err("unreachable", format!("LotDsp（{}）に届きません（社外・VPN 未接続・サイトの停止）", cfg.url));
                }
            }
            let Some(exe) = self.launch.find_browser(&cfg.browser) else {
                return err(
                    "no_browser",
                    "LotDsp を裏で開くブラウザ（Edge）が見つかりません（設定の lotdsp.direct.browser で場所を入れられます）",
                );
            };
            let reused = self.session_for(slot, cfg, &exe, visible, &cx)?;
            self.status.hold().reused = reused;
            let r = (|| {
                let b = slot.as_mut().unwrap();
                self.open_search_page(b, cfg, lot, reused, &cx)?;
                self.run(b, cfg, lot, visible, &cx)
            })();
            match r {
                Ok(html) => {
                    if let Some(b) = slot.as_mut() {
                        b.used = self.now();
                    }
                    return Ok(html);
                }
                Err(e) if e.kind == "not_found" => {
                    if let Some(b) = slot.as_mut() {
                        b.used = self.now(); // 該当なしは正しい答え。ページはそのまま次に使える
                    }
                    return Err(e);
                }
                Err(e) => {
                    self.close_slot(slot); // ログインが要る・中止・壊れた ときは残さない
                    if matches!(e.kind.as_str(), "login" | "cancelled" | "browser" | "unreachable") || !reused || attempt == 1 {
                        return Err(e);
                    }
                    // 使い回しのページが想定外の画面だった → 1 度だけ起こし直してやり直す
                }
            }
        }
        unreachable!("2 回目は必ず返す")
    }

    /// 届くかを裏の糸で確かめ、待つ間も 0.1 秒ごとに中止を見る（中止なら糸を置いて返す）
    fn reach_or_cancel(self: &Arc<Self>, url: &str, timeout: f64) -> R<bool> {
        let (tx, rx) = std::sync::mpsc::channel();
        let (me, u) = (self.clone(), url.to_string());
        let _ = std::thread::Builder::new().name("lotdsp-reach".into()).spawn(move || {
            let _ = tx.send(me.launch.reachable(&u, timeout));
        });
        loop {
            self.check_cancel()?;
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => {
                    self.check_cancel()?;
                    return Ok(v);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Ok(false),
            }
        }
    }

    /// 使えるブラウザ（使い回せれば true）。使い回せなければ起こす
    fn session_for(self: &Arc<Self>, slot: &mut Option<Browser>, cfg: &Cfg, exe: &str, visible: bool, cx: &Cx) -> R<bool> {
        if let Some(b) = slot.as_mut() {
            if b.alive() && b.exe == exe && b.extra == cfg.extra_args && (b.visible || !visible) {
                return Ok(true);
            }
        }
        self.close_slot(slot);
        self.stage("open")?;
        let (profile, keep_profile) = if visible {
            let p = cfg.window_profile.clone();
            let _ = std::fs::create_dir_all(&p);
            let _ = std::fs::remove_file(p.join("DevToolsActivePort")); // 前に開いたときの口を読まない
            (p, true)
        } else {
            (temp_profile(&self.temp.hold()), false)
        };
        let (proc, page) = match self.launch.launch(exe, &cfg.extra_args, visible, &profile, cfg.start_timeout, cx) {
            Ok(x) => x,
            Err(e) => {
                if !keep_profile {
                    remove_profile(&profile);
                }
                return Err(e);
            }
        };
        *slot = Some(Browser {
            exe: exe.into(),
            extra: cfg.extra_args.clone(),
            visible,
            keep_profile,
            profile,
            proc: Some(proc),
            page: Some(page),
            used: self.now(),
        });
        self.bump();
        self.window(slot.as_mut().unwrap(), "minimized", cx); // 窓はログインが要るときだけ前に出す
        if cfg.keep_of(visible) > 0.0 {
            self.idle_watch(cfg);
        }
        Ok(false)
    }

    /// LotDsp の窓を出し入れする（normal: 前に出す・minimized: しまう）。できなくても読むのは続ける
    fn window(&self, b: &mut Browser, state: &str, cx: &Cx) {
        if !b.visible {
            return;
        }
        let p = b.page();
        let Ok(r) = p.call("Browser.getWindowForTarget", json!({}), 5.0, true, cx) else { return };
        let wid = r.get("windowId").cloned().unwrap_or(Value::Null);
        if p.call("Browser.setWindowBounds", json!({"windowId": wid, "bounds": {"windowState": state}}), 5.0, true, cx).is_ok()
            && state == "normal"
        {
            let _ = p.call("Page.bringToFront", json!({}), 5.0, true, cx);
        }
    }

    fn open_search_page(&self, b: &mut Browser, cfg: &Cfg, lot: &str, reused: bool, cx: &Cx) -> R<()> {
        let site = super::site_base(&cfg.url);
        let mut here = false;
        if reused {
            let st = eval(b.page(), PAGE_STATE, 5.0, cx).ok();
            let a = st.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
            let (href, ready, shown) = (text(a.first()), text(a.get(1)), text(a.get(2)));
            // 設定の最初の画面と同じ場所（# より前）にいるときだけ続けて使う
            here = href.split('#').next() == cfg.search_url.split('#').next() && ready != "loading";
            if here && shown != lot {
                return Ok(());
            }
        }
        self.stage("load")?;
        b.page().call("Page.navigate", json!({"url": cfg.search_url}), 20.0, true, cx)?;
        if here {
            // 同じロットを出している: 読み込み直す（同じ URL へ移るだけだと古い結果を検索の結果と取り違える）
            b.page().call("Page.reload", json!({"ignoreCache": false}), 20.0, true, cx)?;
        }
        let end = self.now() + 20.0;
        loop {
            match eval(b.page(), "[location.href, document.readyState]", 5.0, cx) {
                Ok(Value::Array(a)) if text(a.first()).starts_with(&site) && text(a.get(1)) != "loading" => return Ok(()),
                Err(e) if e.kind == "cancelled" => return Err(e),
                _ => {} // 移る途中は評価できないことがある
            }
            if self.now() > end {
                return err("unreachable", "LotDsp のページを開けませんでした（時間切れ）");
            }
            self.stage("load")?;
            nap(0.2, cx)?;
        }
    }

    fn eval_quiet(&self, b: &mut Browser, expr: &str, cx: &Cx) -> R<Option<Value>> {
        match eval(b.page(), expr, 5.0, cx) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.kind == "cancelled" => Err(e),
            Err(_) => Ok(None),
        }
    }

    fn login_deadline(&self, cfg: &Cfg, end: f64) -> R<()> {
        if self.now() > end {
            return err("login", format!("LotDsp の窓でのログインを {} 秒待ちましたが、終わりませんでした", cfg.login_wait.trunc() as i64));
        }
        Ok(())
    }

    /// 検索して読む。wait_login（LotDsp の窓）なら、ログインの欄が出たら窓を前に出し、利用者のログインを待ってから読み直す
    fn run(&self, b: &mut Browser, cfg: &Cfg, lot: &str, wait_login: bool, cx: &Cx) -> R<String> {
        if !wait_login {
            return self.run_once(b, cfg, lot, cx);
        }
        let end = self.now() + cfg.login_wait;
        let mut asked = false;
        loop {
            if asked {
                // 利用者がログインし終えるのを待つ（欄が消えるまで）。消えたら、利用者が押した検索が落ち着くのを少し待つ
                while self.eval_quiet(b, LOGIN_SHOWN, cx)? != Some(Value::Bool(false)) {
                    self.login_deadline(cfg, end)?;
                    self.stage("login")?;
                    nap(1.0, cx)?;
                }
                nap(1.5, cx)?;
            }
            match self.run_once(b, cfg, lot, cx) {
                Ok(html) => {
                    if asked {
                        self.window(b, "minimized", cx);
                    }
                    return Ok(html);
                }
                Err(e) if e.kind != "login" && e.kind != "swapped" => return Err(e),
                Err(e) => {
                    if e.kind == "login" && !asked {
                        asked = true;
                        self.window(b, "normal", cx);
                        self.eval_quiet(b, &PREFILL.replace("__LOT__", &json!(lot).to_string()), cx)?;
                    }
                    self.login_deadline(cfg, end)?;
                }
            }
            self.stage("login")?;
            nap(1.0, cx)?;
        }
    }

    fn run_once(&self, b: &mut Browser, cfg: &Cfg, lot: &str, cx: &Cx) -> R<String> {
        self.stage("search")?;
        let total_ms = ((cfg.timeout - 5.0).max(10.0) * 1000.0).trunc() as i64;
        let js = PAGE_SCRIPT.replace("__LOT__", &json!(lot).to_string()).replace("__TOTAL_MS__", &total_ms.to_string());
        eval(b.page(), &js, 10.0, cx)?;
        let end = self.now() + cfg.timeout;
        loop {
            let st = match eval(b.page(), STATE_Q, 10.0, cx) {
                Ok(v) => v,
                Err(e) if e.kind != "screen" || e.msg.contains("時間切れ") => return Err(e),
                Err(_) => Value::Null, // 移る途中で評価できなかった
            };
            if !super::truthy(&st) {
                return err("swapped", "ロット問い合わせの画面が途中で入れ替わりました");
            }
            let (stage, res) = (st.get(0).cloned().unwrap_or(Value::Null), st.get(1).cloned().unwrap_or(Value::Null));
            if super::truthy(&res) {
                if !res.get("ok").is_some_and(super::truthy) {
                    let kind = res.get("kind").and_then(Value::as_str).filter(|k| !k.is_empty()).unwrap_or("screen");
                    let msg = res
                        .get("error")
                        .filter(|x| super::truthy(x))
                        .map(super::py_str)
                        .unwrap_or_else(|| "進度情報を読めませんでした".into());
                    return err(kind, msg);
                }
                return Ok(text(res.get("html")));
            }
            if let Some(s) = stage.as_str().filter(|s| STAGES.contains(s)) {
                self.stage(s)?;
            }
            self.check_cancel()?;
            if self.now() > end {
                return err("screen", "ロット問い合わせの画面の応答がありません（時間切れ）");
            }
            nap(0.25, cx)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        for n in [0usize, 5, 125, 126, 65535, 65536, 70000] {
            let data = vec![7u8; n];
            let mut f = frame(0x1, &data, [1, 2, 3, 4]);
            f.extend_from_slice(b"rest");
            let (fin, op, p) = take_frame(&mut f).unwrap();
            assert!(fin && op == 1 && p == data, "{n}");
            assert_eq!(f, b"rest");
        }
        let mut short = frame(0x1, b"abc", [0; 4]);
        short.pop();
        assert!(take_frame(&mut short).is_none(), "揃わない枠は待つ");
        assert_eq!(b64(b"abcd"), "YWJjZA==");
    }

    #[test]
    fn windows_paths_and_browser_names() {
        assert!(win_under(Path::new(r"\\?\C:\Program Files\Microsoft\Edge\msedge.exe"), Path::new(r"C:\Program Files")));
        assert!(win_under(Path::new(r"c:/program files/x/msedge.exe"), Path::new(r"\\?\C:\Program Files\")));
        assert!(!win_under(Path::new(r"C:\Program FilesX\msedge.exe"), Path::new(r"C:\Program Files")));
        assert!(trusted_browser("/tmp/not_edge.sh").contains("だけを指せます"));
        if !cfg!(windows) {
            assert_eq!(trusted_browser(&format!("/usr/bin/{}", browser_names()[0])), "");
        }
    }

    // ---------------------------------------------------------------- 作り物のブラウザと差し替えた時計
    struct FakeProc(Arc<AtomicBool>);

    impl Proc for FakeProc {
        fn alive(&mut self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
        fn wait(&mut self, _secs: f64) -> bool {
            self.0.store(false, Ordering::SeqCst);
            true
        }
        fn kill(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }

    /// ページ: 見えない Edge はログインが要る（login が真のとき）、窓は読める
    struct FakePage {
        visible: bool,
        login: Arc<AtomicBool>,
    }

    impl Page for FakePage {
        fn call(&mut self, method: &str, params: Value, _t: f64, _c: bool, _cx: &Cx) -> R<Value> {
            if method != "Runtime.evaluate" {
                return Ok(json!({"windowId": 1}));
            }
            let e = params["expression"].as_str().unwrap_or("");
            let v = if e.starts_with("[location.href") {
                json!(["http://x/LotDspWeb/#/lotdsp", "complete"])
            } else if e.starts_with("window.__tpaDirect ?") {
                if !self.visible && self.login.load(Ordering::SeqCst) {
                    json!(["search", {"ok": false, "kind": "login", "error": "ログインが要ります"}])
                } else {
                    json!(["read", {"ok": true, "html": "<html/>"}])
                }
            } else {
                json!(false)
            };
            Ok(json!({"result": {"value": v}}))
        }
        fn close(&mut self) {}
        fn url(&self) -> String {
            String::new()
        }
    }

    type Made = Arc<Mutex<Vec<(bool, Arc<AtomicBool>)>>>;

    struct FakeLaunch {
        login: Arc<AtomicBool>,
        made: Made,
    }

    impl Launch for FakeLaunch {
        fn launch(&self, _exe: &str, _extra: &[String], visible: bool, _p: &Path, _t: f64, _cx: &Cx) -> R<(Box<dyn Proc>, Box<dyn Page>)> {
            let alive = Arc::new(AtomicBool::new(true));
            self.made.hold().push((visible, alive.clone()));
            Ok((Box::new(FakeProc(alive)), Box::new(FakePage { visible, login: self.login.clone() })))
        }
        fn find_browser(&self, _c: &str) -> Option<String> {
            Some("/fake/msedge".into())
        }
        fn reachable(&self, _u: &str, _t: f64) -> bool {
            true
        }
    }

    /// 差し替えた時計: 進めるまで止まっている。眠る糸は時計が目当てまで進むまで待つ（進めた後に読み直させる）
    struct FakeTime {
        now: Mutex<f64>,
        cv: Condvar,
    }

    impl FakeTime {
        fn sleep(&self, s: f64) {
            let g = self.now.hold();
            let target = *g + s;
            let _ = crate::guard::rest(self.cv.wait_timeout_while(g, Duration::from_millis(200), |n| *n < target));
        }

        /// 時計を進め、見張りが進んだ時刻で測り直すのを待つ
        fn advance(&self, s: f64) {
            *self.now.hold() += s;
            self.cv.notify_all();
            std::thread::sleep(Duration::from_millis(600));
        }
    }

    struct Fake {
        d: Arc<Direct>,
        t: Arc<FakeTime>,
        login: Arc<AtomicBool>,
        made: Made,
        cfg: Cfg,
        dir: PathBuf,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn fake(keep: f64, window_keep: f64) -> Fake {
        let t = Arc::new(FakeTime { now: Mutex::new(1_000_000.0), cv: Condvar::new() });
        let (tc, ts) = (t.clone(), t.clone());
        let login = Arc::new(AtomicBool::new(true));
        let made: Made = Arc::default();
        let d = Direct::new(
            Box::new(FakeLaunch { login: login.clone(), made: made.clone() }),
            Arc::new(move || *tc.now.hold()),
            Arc::new(move |s| ts.sleep(s)),
        );
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("dt-lotdsp-edge-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst)));
        d.set_temp(&dir);
        let li = json!({"url": "http://x/LotDspWeb/", "direct": {"keep_seconds": keep, "window_keep_seconds": window_keep}});
        let cfg = Cfg::from(&li, &dir);
        Fake { d, t, login, made, cfg, dir }
    }

    #[test]
    fn the_window_after_the_headless_stays_for_window_keep_seconds() {
        // 見えない → ログインが要る → 窓: 600 秒たっても窓は残り、1800 秒で閉じる
        let f = fake(300.0, 1800.0);
        assert_eq!(f.d.fetch("L7150C0", &f.cfg, false).unwrap_err().kind, "login");
        assert_eq!(f.d.fetch("L7150C0", &f.cfg, true).unwrap(), "<html/>");
        let win = f.made.hold().last().unwrap().1.clone();
        f.t.advance(600.0);
        assert!(win.load(Ordering::SeqCst), "600 秒では窓を閉じない");
        f.t.advance(1250.0);
        assert!(!win.load(Ordering::SeqCst), "1800 秒使わなければ閉じる");
        assert!(f.d.session.hold().is_none());
    }

    #[test]
    fn keep_zero_closes_the_headless_but_not_the_window() {
        let f = fake(0.0, 1800.0);
        f.login.store(false, Ordering::SeqCst);
        f.d.fetch("L7150C0", &f.cfg, false).unwrap();
        assert!(f.d.session.hold().is_none(), "見えない Edge は毎回閉じる");
        f.d.fetch("L7150C0", &f.cfg, true).unwrap();
        assert!(f.d.session.hold().as_ref().is_some_and(|b| b.visible), "窓は残す");
        f.d.shutdown();
        assert!(!f.made.hold().last().unwrap().1.load(Ordering::SeqCst), "アプリの終わりには閉じる");
    }

    #[test]
    fn the_end_of_the_app_closes_the_browser_but_does_not_wait_forever() {
        let f = fake(300.0, 1800.0);
        f.login.store(false, Ordering::SeqCst);
        let limit = Duration::from_millis(100);
        assert!(super::super::LotDsp::new(&f.dir, vec![]).shutdown(limit), "直に読む道を使っていなければ、することは無い");
        let l = super::super::LotDsp::new(&f.dir, vec![]).with_direct(f.d.clone());
        f.d.fetch("L7150C0", &f.cfg, false).unwrap();
        let busy = f.d.session.hold();
        assert!(!l.shutdown(limit), "読んでいる途中で閉じられなければ、上限で戻る");
        drop(busy);
        assert!(l.shutdown(Duration::from_secs(5)));
        assert!(!f.made.hold().last().unwrap().1.load(Ordering::SeqCst), "ブラウザを閉じた");
    }

    #[test]
    fn the_headless_is_reused_and_closes_after_keep_seconds() {
        let f = fake(300.0, 1800.0);
        f.login.store(false, Ordering::SeqCst);
        f.d.fetch("L7150C0", &f.cfg, false).unwrap();
        f.d.fetch("L7150C0", &f.cfg, false).unwrap();
        assert_eq!(f.made.hold().len(), 1, "使い回す");
        assert_eq!(f.d.status()["reused"], true);
        f.t.advance(301.0);
        assert!(f.d.session.hold().is_none(), "keep_seconds 使わなければ閉じる");
    }

    #[test]
    fn cancel_is_seen_while_checking_reach() {
        // 中止は届くかの確かめを待つ間も 0.1 秒ごとに見る
        struct Slow;
        impl Launch for Slow {
            fn launch(&self, _: &str, _: &[String], _: bool, _: &Path, _: f64, _: &Cx) -> R<(Box<dyn Proc>, Box<dyn Page>)> {
                err("browser", "起こさない")
            }
            fn reachable(&self, _: &str, _: f64) -> bool {
                std::thread::sleep(Duration::from_secs(4));
                true
            }
        }
        let d = Direct::new(Box::new(Slow), system_clock(), Arc::new(|s| std::thread::sleep(Duration::from_secs_f64(s))));
        let cfg = Cfg::from(&json!({"url": "http://x/LotDspWeb/"}), Path::new("/tmp"));
        let d2 = d.clone();
        let th = std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            (d2.fetch("L7150C0", &cfg, false), t0.elapsed())
        });
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(d.status()["stage"], "reach");
        assert!(d.cancel());
        let (r, took) = th.join().unwrap();
        assert_eq!(r.unwrap_err().kind, "cancelled");
        assert!(took < Duration::from_millis(1500), "{took:?}");
        assert!(!d.cancel(), "読んでいないときは何もしない");
    }
}
