//! 先取り: 画像を見ている間に、開いているロットの工程を裏で LotDsp から取っておく（計算の画面へ切り替えたら、すぐ使えるように）。
//!
//! - いつ: ロットを開いてロット番号が分かり、`DWELL` の間そのロットに留まったら（木を次々にめくっている間は頼まない）。
//!   別のロットを開いたら、前の先取りは止める。
//! - どこへ: 覚え（`Ahead::got`。新しい `KEEP` 件・`FRESH` の間）。計算の画面が空か、先取りで入れたまま手を付けていなければ、
//!   計算の画面にも入れて、結び付け・起点の計算まで済ませておく（`follows`）。利用者が入れた汚れ位置・直した表・自分で引いたロットは替えない。
//! - 利用者の検索と: 覚えにあれば頼まずに使う。同じロットを取っている途中なら、その続きを待つ。別のロットなら先取りを止めて引く。
//! - 読めなかったら: 画像の画面では騒がない。計算の画面へ切り替えたときに、訳と次の操作を出す。サイトへ届かない・ログインが要る
//!   などロットに依らない訳なら、`REST` の間は先取りを休む（ログインの窓は利用者が押したときだけ開く）。

use super::{data, open_lot_no, CalcView, Search};
use crate::api::{api, Res};
use crate::model::{model, Mode};
use dt_core::findlot::norm;
use gpui::{App, Context, Task, Window};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// 同じロットに留まったら取り始めるまで。
const DWELL: Duration = Duration::from_millis(800);
/// 覚えを使う間・覚えておく数。
const FRESH: Duration = Duration::from_secs(30 * 60);
const KEEP: usize = 20;
/// サイトに届かない・ログインが要るとき、先取りを休む間。
const REST: Duration = Duration::from_secs(10 * 60);
/// 前の読み取りが止まるのを待って頼み直す間と回数（約 5 分。API の道は通信が終わるまで止まらない。別のロットに替わる・中止すれば、そこでやめる）。
const TURN_WAIT: Duration = Duration::from_millis(250);
const TURN_TRIES: usize = 1200;

/// 取っておいた答え 1 件（読めた物も、このロットが読めなかった訳も）。
struct Got {
    lot: String,
    v: Value,
    at: Instant,
    clock: String,
}

#[derive(Default)]
pub(super) struct Ahead {
    got: Vec<Got>,
    /// いま取っている（留まるのを待っている）ロット番号
    want: Option<String>,
    /// LotDsp に頼んでいるロット番号と、その頼みの番号（止めた頼みの答えが後から来ても、いまの頼みの答えと取り違えない）
    asking: Option<(String, u64)>,
    asked: u64,
    /// 前の頼みを止めている途中（済んでから次を頼む。遅れて届いた「止める」が次の頼みを止めないように）
    stopping: Option<Task<Res<Value>>>,
    /// ロットに依らない訳で読めなかった（答えと、その時）
    down: Option<(Value, Instant)>,
    /// いま待っている検索は、計算の画面へ切り替えて自動で始めた物（利用者が自分で引いた物ではない）
    auto: bool,
    /// 利用者が中止したロット（同じロットをまた勝手に取り始めない）
    declined: Option<String>,
    /// 検索の欄に自動で入れたロット番号（欄がこのままなら、利用者が打った物ではない）
    filled: String,
}

/// 先取りの様子（「転写・ピッチ計算」のタブに出す）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AheadState {
    /// 取っている
    Asking(String),
    /// 取ってある（ロット番号・取った時刻）
    Ready(String, String),
    /// 読めなかった（訳）
    Failed(String),
}

/// ロットに依らない訳か（別のロットを頼んでも同じ）。
pub fn site_down(kind: &str) -> bool {
    matches!(kind, "unreachable" | "timeout" | "http" | "network" | "login" | "no_browser" | "browser" | "disabled")
}

fn kind_of(v: &Value) -> String {
    data::text(v.get("kind"))
}

impl Ahead {
    /// 覚えにある、まだ使える答え（読めなかった訳も）。
    fn find(&self, lot: &str) -> Option<&Got> {
        self.got.iter().rev().find(|g| g.lot == norm(lot) && g.at.elapsed() < FRESH)
    }

    /// 覚えにある、読めたロット（答え・取った時刻）。
    pub fn hit(&self, lot: &str) -> Option<(Value, String)> {
        self.find(lot).filter(|g| g.v["ok"] == true).map(|g| (g.v.clone(), g.clock.clone()))
    }

    /// 答えを覚える。中止・順番待ちは答えではないので覚えない。
    pub fn keep(&mut self, lot: &str, v: &Value) {
        let kind = kind_of(v);
        if v["ok"] == true {
            self.down = None;
        } else if matches!(kind.as_str(), "cancelled" | "busy") {
            return;
        } else if site_down(&kind) {
            self.down = Some((v.clone(), Instant::now()));
            return;
        }
        let lot = norm(lot);
        self.got.retain(|g| g.lot != lot);
        self.got.push(Got { lot, v: v.clone(), at: Instant::now(), clock: chrono::Local::now().format("%H:%M").to_string() });
        let over = self.got.len().saturating_sub(KEEP);
        self.got.drain(..over);
    }

    fn down(&self) -> Option<&Value> {
        self.down.as_ref().filter(|d| d.1.elapsed() < REST).map(|d| &d.0)
    }

    pub fn asking(&self, lot: &str) -> bool {
        self.asking.as_ref().is_some_and(|a| a.0 == norm(lot))
    }

    /// いまの頼みか（止めた・替わった頼みは違う）。
    fn current(&self, no: u64) -> bool {
        self.asking.as_ref().is_some_and(|a| a.1 == no)
    }

    /// 利用者が自分で引いた（前に中止したロットも、また先に取ってよい）。
    pub fn accept(&mut self) {
        self.declined = None;
        self.want = None;
        self.auto = false;
        self.filled.clear();
    }

    pub fn decline(&mut self, lot: &str) {
        self.declined = Some(norm(lot));
        self.want = None;
    }
}

impl CalcView {
    /// 計算の画面が、開いているロットに付いて替わってよいか: 何も取り込んでいないか、先取りで入れたまま手を付けていない。
    fn follows(&self, cx: &App) -> bool {
        let blank = |e: &gpui::Entity<gpui_component::input::InputState>| e.read(cx).value().trim().is_empty();
        let typed = {
            let q = self.query_text(cx);
            !q.is_empty() && q != self.ahead.filled && open_lot_no(cx).is_none_or(|no| norm(&no) != norm(&q))
        };
        match (&self.lot, &self.untouched) {
            (None, _) => !typed,
            (Some(_), Some(rows)) => *rows == self.rows && !self.found_manual && blank(&self.soil_a) && blank(&self.soil_b),
            _ => false,
        }
    }

    /// 別のロットを開いた: 前のロットの先取りを止める（利用者が自分で始めた検索は止めない）。
    pub(super) fn ahead_left(&mut self, cx: &mut Context<Self>) {
        self.ahead.want = None;
        self.ahead_task = None;
        self.stop_asking(cx);
    }

    /// 先取りの問い合わせを止める。
    pub(super) fn stop_asking(&mut self, cx: &mut Context<Self>) {
        let Some((lot, _)) = &self.ahead.asking else { return };
        if self.busy_lot().is_some_and(|b| norm(&b) == *lot) {
            if !self.ahead.auto {
                return;
            }
            self.search = Search::Idle;
            self.poll_task = None;
        }
        self.ahead.asking = None;
        self.ahead.stopping = Some(api(cx).send(cx, "POST", "/api/lotdsp/cancel", json!({})));
    }

    /// 開いているロットの番号が分かった・計算の画面へ切り替えた: 覚えにあれば入れ、無ければ取りに行く。
    pub(super) fn ahead_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(no) = open_lot_no(cx) else { return };
        let here = model(cx).read(cx).mode == Mode::Calc;
        if self.busy() || self.ahead.declined.as_deref() == Some(norm(&no).as_str()) {
            return;
        }
        let loaded = self.lot_label().is_some_and(|l| norm(&l.0) == norm(&no));
        if loaded {
            return;
        }
        let follows = self.follows(cx);
        if let Some(g) = self.ahead.find(&no) {
            let (v, clock) = (g.v.clone(), g.clock.clone());
            if follows && (v["ok"] == true || here) {
                self.take(&no, v, Some(clock), window, cx);
            }
            return;
        }
        if here {
            // 計算の画面で待っている: 取っている途中ならその続きを、休んでいる間なら訳を、まだなら今すぐ引く
            if !follows {
                return;
            }
            self.set_lot_no(&no, window, cx);
            match self.ahead.down().cloned() {
                Some(v) => self.take(&no, v, None, window, cx),
                None => {
                    self.search(false, cx);
                    self.ahead.auto = true;
                    self.ahead.filled = self.query_text(cx);
                }
            }
            return;
        }
        if self.ahead.down().is_some() || self.ahead.want.as_deref() == Some(norm(&no).as_str()) {
            return;
        }
        self.ahead.want = Some(norm(&no));
        let win = window.window_handle();
        self.ahead_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DWELL).await;
            let _ = win.update(cx, |_, _, cx| {
                let _ = this.update(cx, |me, cx| {
                    if me.ahead.want.as_deref() == Some(norm(&no).as_str()) && !me.busy() {
                        me.ask(&no, false, cx);
                    }
                });
            });
        }));
    }

    /// LotDsp に頼む（先取りも利用者の検索も、この 1 か所を通る）。前の読み取りがまだ止まりきっていなければ、少し待って頼み直す。
    /// 答えは覚え、待っている利用者がいれば渡し、いなければ計算の画面へ先に入れておく。
    pub(super) fn ask(&mut self, lot: &str, login_window: bool, cx: &mut Context<Self>) {
        let lot = lot.to_string();
        let key = norm(&lot);
        self.ahead.want = Some(key.clone());
        self.ahead.asked += 1;
        let no = self.ahead.asked;
        self.ahead.asking = Some((key, no));
        let stopping = self.ahead.stopping.take();
        cx.notify();
        let win = self.win;
        cx.spawn(async move |this, cx| {
            if let Some(t) = stopping {
                let _ = t.await;
            }
            let mut r: Res<Value> = Err("LotDsp に頼めませんでした".into());
            for _ in 0..TURN_TRIES {
                let Ok(Some(t)) = this.update(cx, |me, cx| {
                    if !me.ahead.current(no) {
                        return None; // 別のロットに替わった
                    }
                    if matches!(me.search, Search::Busy { cancelling: true, .. }) {
                        // 順番を待っている間に中止した
                        return Some(Task::ready(Ok(json!({"ok": false, "kind": "cancelled"}))));
                    }
                    let body = json!({"lot_no": lot, "login_window": login_window});
                    Some(api(cx).send_long(cx, "POST", "/api/lotdsp/search", body))
                }) else {
                    return;
                };
                r = t.await;
                if !matches!(&r, Ok(v) if v["ok"] != true && kind_of(v) == "busy") {
                    break;
                }
                cx.background_executor().timer(TURN_WAIT).await;
            }
            let _ = win.update(cx, |_, window, cx| {
                let _ = this.update(cx, |me, cx| me.answered(r, no, &lot, login_window, window, cx));
            });
        })
        .detach();
    }

    fn answered(&mut self, r: Res<Value>, no: u64, lot: &str, login_window: bool, window: &mut Window, cx: &mut Context<Self>) {
        let v = r.unwrap_or_else(|e| json!({"ok": false, "kind": "network", "message": e}));
        self.ahead.keep(lot, &v);
        if !self.ahead.current(no) {
            return; // 止めた頼みの答え（読めていれば覚えただけ）
        }
        self.ahead.asking = None;
        self.ahead.want = None;
        let key = norm(lot);
        if self.busy_lot().is_some_and(|b| norm(&b) == key) {
            // 利用者が待っている
            let via = if login_window { "LotDsp の窓" } else { "LotDsp" };
            let auto = std::mem::take(&mut self.ahead.auto) && v["ok"] == true;
            self.on_found(Ok(v), lot, via, None, cx);
            if auto {
                self.untouched = Some(self.rows.clone());
            }
        } else if v["ok"] == true && !self.busy() && open_lot_no(cx).is_some_and(|o| norm(&o) == key) && self.follows(cx) {
            self.take(lot, v, None, window, cx);
        }
        // 別のロットを引いている間は始められなかった、開いているロットの先取り（計算の画面を見ている間は、いま出した答えを替えない）
        if model(cx).read(cx).mode != Mode::Calc && open_lot_no(cx).is_some_and(|o| norm(&o) != key) {
            self.ahead_look(window, cx);
        }
        cx.notify();
    }

    /// 先に取った答えを計算の画面へ入れる（手を付けるまでは、開いているロットに付いて替わる）。
    fn take(&mut self, lot: &str, v: Value, clock: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_lot_no(lot, window, cx);
        self.ahead.filled = self.query_text(cx);
        let ok = v["ok"] == true;
        self.on_found(Ok(v), lot, "LotDsp", clock, cx);
        if ok {
            self.untouched = Some(self.rows.clone());
        }
    }

    /// 開いているロットの先取りの様子（タブに出す）。
    pub fn ahead_state(&self, cx: &App) -> Option<AheadState> {
        let no = open_lot_no(cx)?;
        if self.ahead.asking(&no) {
            return Some(AheadState::Asking(no));
        }
        if let Some(g) = self.ahead.find(&no) {
            return Some(if g.v["ok"] == true {
                AheadState::Ready(no, g.clock.clone())
            } else {
                AheadState::Failed(super::search::guide(&kind_of(&g.v), false).title.into())
            });
        }
        self.ahead.down().map(|v| AheadState::Failed(super::search::guide(&kind_of(v), false).title.into()))
    }

    /// 引いている状態にする（段と経過秒を 0.5 秒ごとに読む）。
    pub(super) fn begin(&mut self, lot: String, window: bool, cx: &mut Context<Self>) {
        self.search =
            Search::Busy { lot, window, t0: Instant::now(), stage: String::new(), reused: false, route: String::new(), cancelling: false };
        // 引くのと並べて、検査データのロットを逆引きする（汚れ位置の候補を早く出す）
        self.relink(false, cx);
        self.poll_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let Ok(Some(t)) = this.update(cx, |me, cx| me.busy().then(|| api(cx).get(cx, "/api/lotdsp/status", String::new()))) else {
                break;
            };
            let st = t.await;
            let alive = this.update(cx, |me, cx| {
                if let (Search::Busy { stage, reused, route, .. }, Ok(v)) = (&mut me.search, &st) {
                    if v["busy"] == true {
                        *stage = data::text(v.get("stage"));
                        *reused = v["reused"] == true;
                        *route = data::text(v.get("route"));
                    }
                }
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_kept_by_lot_and_failures_rest() {
        let mut a = Ahead::default();
        a.keep("l7150c0", &json!({"ok": true, "lot": {"lot_no": "L7150C0"}}));
        assert!(a.hit("Ｌ7150Ｃ0 ").is_some(), "全角・小文字でも同じロット");
        // 中止・順番待ちは答えではない（前の答えも消さない）
        a.keep("L7150C0", &json!({"ok": false, "kind": "cancelled"}));
        assert!(a.hit("L7150C0").is_some() && a.down().is_none());
        // このロットだけの訳は覚える（同じロットを何度も頼まない）が、読めた物としては渡さない
        a.keep("X1", &json!({"ok": false, "kind": "not_found"}));
        assert!(a.find("X1").is_some() && a.hit("X1").is_none() && a.down().is_none());
        // サイトの訳は休む。読めたら休むのをやめる
        a.keep("X2", &json!({"ok": false, "kind": "login"}));
        assert!(a.down().is_some() && a.find("X2").is_none());
        a.keep("X3", &json!({"ok": true}));
        assert!(a.down().is_none());
        for i in 0..KEEP + 5 {
            a.keep(&format!("N{i}"), &json!({"ok": true}));
        }
        assert_eq!(a.got.len(), KEEP);
        assert!(a.hit("L7150C0").is_none());
    }
}
