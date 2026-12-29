//! 問い合わせ（中身 dt_core::app と、窓だけが答えること /__desktop/…）。
//!
//! 画面は版 3.8 から続く問い合わせ（/api/…・/thumb・/img）を、HTTP ではなく関数で直接呼ぶ。答えの形は今までと同じ JSON
//! （中身の試験 tests/golden.rs がそのまま効く）。呼ぶのは裏の糸（background executor）で、画面の糸を止めない。
//!
//! 使い方（どの画面からも）:
//! ```ignore
//! let t = api(cx).get("/api/info", q(&[("lot", &lot)]));
//! cx.spawn(async move |this, cx| { let v = t.await?; this.update(cx, |me, cx| { … }) }).detach();
//! ```

use dt_core::app::Reply;
use dt_core::guard::guard;
use gpui::{App, Context, Global, Image, ImageFormat, Task};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Arc;

/// 答える係。窓（exe）は「窓のこと＋中身」、撮影の道具は「作り物の窓＋中身」を渡す。
pub trait Backend: Send + Sync + 'static {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply;
}

/// 問い合わせの答え（失敗は利用者に見せる言葉）。
pub type Res<T> = Result<T, String>;

/// 問い合わせの口（画面のどこからでも `api(cx)` で取る）。
#[derive(Clone)]
pub struct Api(pub Arc<dyn Backend>);

impl Global for Api {}

/// 画面のどこからでも問い合わせの口を取る。
pub fn api(cx: &App) -> Api {
    cx.global::<Api>().clone()
}

/// 問い合わせの文字（`?a=1&b=2`）を作る。値は URL の決まりで包む（中身の parse_query がほどく）。
pub fn q(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 答えを JSON にする（失敗の答えは {"error": …} の言葉を返す）。
pub fn json_of(r: Reply) -> Res<Value> {
    let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    if r.status >= 400 {
        return Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("{} の答え", r.status)));
    }
    Ok(v)
}

impl Api {
    /// 問い合わせる。答える側が途中で止まっても（panic）、窓は続け、その問い合わせだけを失敗にする。
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        guard(&format!("処理（{path}）"), || self.0.call(method, path, query, body)).unwrap_or_else(|e| Reply::error(500, &e))
    }

    /// 今の糸で答えを待つ（小さな問い合わせ・試験だけ。画面からは get・send を使う）。
    pub fn call_json(&self, method: &str, path: &str, query: &str, body: Option<&Value>) -> Res<Value> {
        let body = body.map(|b| serde_json::to_vec(b).unwrap_or_default()).unwrap_or_default();
        json_of(self.call(method, path, query, &body))
    }

    /// GET（裏の糸で）。
    pub fn get(&self, cx: &App, path: &str, query: String) -> Task<Res<Value>> {
        let (me, path) = (self.clone(), path.to_string());
        cx.background_executor().spawn(async move { me.call_json("GET", &path, &query, None) })
    }

    /// POST・PATCH・DELETE など、本文の JSON を添えて（裏の糸で）。
    pub fn send(&self, cx: &App, method: &str, path: &str, body: Value) -> Task<Res<Value>> {
        let (me, method, path) = (self.clone(), method.to_string(), path.to_string());
        cx.background_executor().spawn(async move { me.call_json(&method, &path, "", Some(&body)) })
    }

    /// `send` と同じ。答えまで何十秒も待つことがある物（LotDsp を読む）に使う: 専用の糸で待ち、裏の糸（数は CPU の数）を塞がない
    /// （塞ぐと、その間の縮小画像や一覧の読み込みが遅れる）。
    pub fn send_long(&self, cx: &App, method: &str, path: &str, body: Value) -> Task<Res<Value>> {
        let (method, path) = (method.to_string(), path.to_string());
        self.long(cx, move |me| me.call_json(&method, &path, "", Some(&body)))
    }

    /// 長く掛かる問い合わせを、専用の糸で待つ。
    pub fn long(&self, cx: &App, call: impl FnOnce(&Self) -> Res<Value> + Send + 'static) -> Task<Res<Value>> {
        let me = self.clone();
        let (tx, rx) = futures_channel::oneshot::channel();
        let made = std::thread::Builder::new().name("dt-long".into()).spawn(move || {
            let _ = tx.send(call(&me));
        });
        cx.background_executor().spawn(async move {
            made.map_err(|e| format!("裏の仕事を始められません: {e}"))?;
            rx.await.unwrap_or_else(|_| Err("裏の仕事が途中で止まりました".into()))
        })
    }

    /// 本文がバイトのまま（ZIP を置く など）。query も渡せる。
    pub fn send_bytes(&self, cx: &App, method: &str, path: &str, query: String, body: Vec<u8>) -> Task<Res<Value>> {
        let (me, method, path) = (self.clone(), method.to_string(), path.to_string());
        cx.background_executor().spawn(async move { json_of(me.call(&method, &path, &query, &body)) })
    }

    /// 本文の JSON を送り、答えのバイトをそのまま受ける（貼り付ける絵 /api/clip）。
    pub fn send_for_bytes(&self, cx: &App, path: &str, body: Value) -> Task<Res<Vec<u8>>> {
        let (me, path) = (self.clone(), path.to_string());
        cx.background_executor().spawn(async move {
            let r = me.call("POST", &path, "", &serde_json::to_vec(&body).unwrap_or_default());
            if r.status >= 400 {
                return Err(json_of(r).err().unwrap_or_default());
            }
            Ok(r.body)
        })
    }

    /// 画像（/thumb・/img）を GPUI の画像にする（裏の糸で。形は答えの Content-Type から）。
    pub fn image(&self, cx: &App, path: &str, query: String) -> Task<Res<Arc<Image>>> {
        let (me, path) = (self.clone(), path.to_string());
        cx.background_executor().spawn(async move {
            let r = me.call("GET", &path, &query, &[]);
            if r.status >= 400 {
                return Err(json_of(r).err().unwrap_or_default());
            }
            let ctype = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.as_str()).unwrap_or("");
            Ok(Arc::new(Image::from_bytes(format_of(ctype, &r.body), r.body)))
        })
    }
}

/// 送る順に 1 つずつ書く列（答えが全部の一覧のとき、並べて送ると、先に書いた答えが後から届いて新しい物を消す）。
#[derive(Default)]
pub struct Outbox {
    queue: VecDeque<(&'static str, Value)>,
    busy: bool,
}

impl Outbox {
    /// 列の後ろに足し、止まっていれば送り始める。of: T の中の列・done: 1 つの答えが届くたび（送った先・答え）。
    pub fn post<T: 'static>(
        me: &mut T,
        of: fn(&mut T) -> &mut Outbox,
        (path, body): (&'static str, Value),
        done: fn(&mut T, &'static str, Res<Value>, &mut Context<T>),
        cx: &mut Context<T>,
    ) {
        let o = of(me);
        o.queue.push_back((path, body));
        if std::mem::replace(&mut o.busy, true) {
            return;
        }
        cx.spawn(async move |this, cx| loop {
            let next = this.update(cx, |me, cx| {
                let o = of(me);
                let next = o.queue.pop_front();
                o.busy = next.is_some();
                next.map(|(path, body)| (path, api(cx).send(cx, "POST", path, body)))
            });
            let Ok(Some((path, t))) = next else { return };
            let r = t.await;
            let _ = this.update(cx, |me, cx| done(me, path, r, cx));
        })
        .detach();
    }

    /// path へまだ送っていない物があるか。
    pub fn waiting(&self, path: &str) -> bool {
        self.queue.iter().any(|q| q.0 == path)
    }

    pub fn idle(&self) -> bool {
        !self.busy
    }
}

fn format_of(ctype: &str, body: &[u8]) -> ImageFormat {
    match ctype {
        t if t.contains("png") => ImageFormat::Png,
        t if t.contains("bmp") => ImageFormat::Bmp,
        t if t.contains("tiff") => ImageFormat::Tiff,
        t if t.contains("jpeg") || t.contains("jpg") => ImageFormat::Jpeg,
        _ if body.starts_with(b"\x89PNG") => ImageFormat::Png,
        _ if body.starts_with(b"BM") => ImageFormat::Bmp,
        _ => ImageFormat::Jpeg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_answer_is_only_an_error() {
        struct Stops;
        impl Backend for Stops {
            fn call(&self, _: &str, path: &str, _: &str, _: &[u8]) -> Reply {
                if path == "/api/bad" {
                    panic!("試験");
                }
                Reply::json(&serde_json::json!({"ok": true}))
            }
        }
        let a = Api(Arc::new(Stops));
        assert!(a.call_json("GET", "/api/bad", "", None).unwrap_err().contains("途中で止まりました"));
        assert_eq!(a.call_json("GET", "/api/good", "", None).unwrap()["ok"], true);
    }

    #[test]
    fn query_round_trips_through_the_core_parser() {
        let s = q(&[("lot", r"C:\検査\LS3\2026 10"), ("g", "img&x=1")]);
        let back = dt_core::app::parse_query(&s);
        assert_eq!(back, vec![("lot".into(), r"C:\検査\LS3\2026 10".into()), ("g".into(), "img&x=1".into())]);
    }
}
