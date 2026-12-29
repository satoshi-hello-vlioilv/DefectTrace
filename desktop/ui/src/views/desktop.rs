//! 版・更新・ショートカット・使用状況の心拍（版 4.14 の desktop.js と settings-view.js の心拍・お願いの帯）。窓だけが答える /__desktop/… に尋ねる。
//!
//! 形は 2 回の案出しと別のエージェントの採点で決めた（F2: program/tools/proposals/2026-10-26-update-ui*）:
//!   見出しの右に「版 4.0.0 → ↻ 4.0.1 に更新（主の橙）・推奨の理由（字だけ）」の 1 つの塊・
//!   ショートカットが無ければ見出しの下に細い帯（1 回だけ。作る は従の形）。
//! 管理者からの「更新のお願い」も、同じ形の帯（琥珀）で見出しの下に出す（決まりは program/docs/APP-MANAGEMENT.md）。

use crate::api::{api, Api};
use crate::model::model;
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::{views, Scene};
use crate::widgets::{btn, btn_link, tip};
use gpui::prelude::*;
use gpui::{div, rgb, App, Context, Entity, FontWeight, Global, SharedString, Task, Window};
use serde_json::{json, Value};
use std::time::Duration;

/// 窓の答えを尋ね直す間隔（裏の取り込み〈30 分ごと〉が済んだら見出しに出す）。
const DESK_EVERY: Duration = Duration::from_secs(60);
/// 確かめ・取り込みの途中を追う間隔。
const FOLLOW_EVERY: Duration = Duration::from_millis(500);
/// 使用状況の心拍の間隔。
const BEAT_EVERY: Duration = Duration::from_secs(20);
/// 「あとで」でお願いの帯を畳む時間。
const LATER_MS: i64 = 4 * 3600 * 1000;
/// 帯 1 本の高さ。
const BAR_H: f32 = 30.0;

/// 窓の答えを 1 つ読む（読めなければ空の物。版の箱・帯は、読めなければ出さないだけ）。
fn get_or_empty(a: &Api, path: &str) -> Value {
    a.call_json("GET", path, "", None).unwrap_or_else(|_| json!({}))
}

/// いまの時刻（ms）。
fn now_ms() -> i64 {
    chrono::Local::now().timestamp_millis()
}

/// 「2026-10-26T09:00:00」→「10/26 09:00」。
pub fn when(s: &str) -> String {
    let b = s.as_bytes();
    if s.len() >= 16 && b[4] == b'-' && b[7] == b'-' && (b[10] == b'T' || b[10] == b' ') {
        format!("{}/{} {}", &s[5..7], &s[8..10], &s[11..16])
    } else {
        s.to_string()
    }
}

/// ショートカットを作る（帯の「作る」と、いつでも作り直せる所〈設定の「この PC」〉の両方が使う）。→ (作れたか, 言葉)
/// 窓の答えが 15 秒で返らなくても、作れたかを置き場に尋ね直して決める（答えが返らないと、押しても何も起きないように見える）。
pub fn make_shortcut(cx: &App) -> Task<(bool, String)> {
    let a = api(cx);
    let exec = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        let (tx, rx) = std::sync::mpsc::channel();
        let a2 = a.clone();
        std::thread::spawn(move || {
            let _ = tx.send(a2.call_json("POST", "/__desktop/shortcut", "", Some(&json!({}))));
        });
        let mut got = None;
        for _ in 0..150 {
            if let Ok(r) = rx.try_recv() {
                got = Some(r);
                break;
            }
            exec.timer(Duration::from_millis(100)).await;
        }
        let r = match got {
            Some(Ok(v)) => v,
            other => {
                let links = get_or_empty(&a, "/__desktop/install")["shortcut"]["links"].as_array().map(Vec::len).unwrap_or(0);
                if links > 0 {
                    return (true, format!("ショートカットを作りました（{links} か所: デスクトップ・スタート）"));
                }
                return match other {
                    Some(Err(e)) => (false, format!("作れませんでした。{e}")),
                    _ => (
                        false,
                        "作れたか確かめられません（窓から 15 秒答えがありません）。デスクトップを見て、無ければもう一度押してください"
                            .into(),
                    ),
                };
            }
        };
        let strs = |k: &str| -> Vec<String> {
            r[k].as_array()
                .map(|a| a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect())
                .unwrap_or_default()
        };
        let (made, probs) = (strs("made"), strs("problems"));
        if !made.is_empty() && probs.is_empty() {
            return (true, format!("ショートカットを作りました（{} か所: デスクトップ・スタート）", made.len()));
        }
        let head = if made.is_empty() {
            "作れませんでした。".to_string()
        } else {
            format!("{} か所だけ作れました。", made.len())
        };
        let why = if probs.is_empty() { "作る場所がありません".to_string() } else { probs.join(" / ") };
        (false, format!("{head}{why}"))
    })
}

/// 取り込み済みの版へ入れ替える（開き直す）。失敗は下の状態に出す。
pub fn apply_update(msg: String, window: &mut Window, cx: &mut App) {
    let m = model(cx);
    m.update(cx, |m, cx| m.set_status(msg, false, cx));
    let t = api(cx).send(cx, "POST", "/__desktop/update/apply", json!({}));
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = t.await {
                let _ = cx.update(|_, cx| m.update(cx, |m, cx| m.set_status(e, true, cx)));
            }
        })
        .detach();
}

// ================================================================ 窓の答え（1 つを、見出しの版・帯・設定が見る）
/// 窓だけが答えること: 版（info）・更新の様子（upd）・この PC へ写したかとショートカット（inst）と、読めなかった設定などの知らせ。
#[derive(Clone, Default)]
pub struct Answers {
    pub info: Value,
    pub upd: Value,
    pub inst: Value,
    problems: Vec<Value>,
    /// 前に届いた「使用の禁止」（写し。起動した瞬間から断りの面を出す）
    blocked: Value,
}

impl Answers {
    /// 窓に尋ねる（裏の糸で）。窓は画面を出す前に 1 度尋ねて渡す（後から届くと、帯が割り込んで画面がずれる）。
    pub fn ask(a: &Api) -> Self {
        Answers {
            info: get_or_empty(a, "/__desktop/info"),
            upd: get_or_empty(a, "/__desktop/update"),
            inst: get_or_empty(a, "/__desktop/install"),
            problems: get_or_empty(a, "/api/problems")["problems"].as_array().cloned().unwrap_or_default(),
            blocked: get_or_empty(a, "/api/blocked")["blocked"].clone(),
        }
    }

    /// 取り込み済みの更新があるか（版・前へ戻す向きか）。
    pub fn ready(&self) -> Option<(String, bool)> {
        (self.upd["state"] == "ready")
            .then(|| self.upd["ready"].as_str().map(|r| (r.to_string(), self.upd["direction"] == "down")))
            .flatten()
    }
}

/// 窓の答えの置き場（1 分ごとに尋ね直す）。
pub struct Desk {
    pub now: Answers,
    _poll: Task<()>,
    /// 確かめ・取り込みが済むまで、短い間隔で尋ねている（follow）
    _follow: Option<Task<()>>,
}

struct DeskHandle(Entity<Desk>);
impl Global for DeskHandle {}

/// 窓の答え（どの画面からも）。
pub fn desk(cx: &App) -> Entity<Desk> {
    cx.global::<DeskHandle>().0.clone()
}

impl Desk {
    pub fn install(first: Answers, cx: &mut App) {
        let e = cx.new(|cx| {
            let poll = cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(DESK_EVERY).await;
                if this.update(cx, |me: &mut Desk, cx| me.refresh(cx)).is_err() {
                    return;
                }
            });
            Desk { now: first, _poll: poll, _follow: None }
        });
        cx.set_global(DeskHandle(e));
    }

    /// 更新の様子だけを、確かめ・取り込みが済むまで短い間隔で尋ね直す（配る版を変えた後・読み直したとき）。
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        self._follow = Some(cx.spawn(async move |this, cx| loop {
            let t = cx.update(|cx| api(cx).get(cx, "/__desktop/update", String::new()));
            let Ok(upd) = t.await else { return };
            let busy = upd["busy"] == true;
            let shown = this.update(cx, |me, cx| {
                if me.now.upd != upd {
                    me.now.upd = upd;
                    cx.notify();
                }
            });
            if shown.is_err() || !busy {
                return;
            }
            cx.background_executor().timer(FOLLOW_EVERY).await;
        }));
    }

    /// 尋ね直す（届くまでは前の答えのまま）。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let a = api(cx);
        let t = cx.background_spawn(async move { Answers::ask(&a) });
        cx.spawn(async move |this, cx| {
            let now = t.await;
            let _ = this.update(cx, |me, cx| {
                me.now = now;
                cx.notify();
            });
        })
        .detach();
    }
}

// ================================================================ 見出しの版
/// 版・更新（見出し帯の右）: 「版 4.0.0 → ↻ 4.0.1 に更新・推奨: …」。
pub struct VersionBox {
    busy: bool,
}

impl VersionBox {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&desk(cx), |_, _, cx| cx.notify()).detach();
        VersionBox { busy: false }
    }
}

impl Render for VersionBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slim = f32::from(window.viewport_size().width) < crate::shell::WIDE;
        let a = desk(cx).read(cx).now.clone();
        let cur = a.upd["current"].as_str().or(a.info["version"].as_str()).unwrap_or("").to_string();
        if cur.is_empty() {
            return div();
        }
        let dist = &a.upd["distributed"];
        let rec = (dist["recommended"].is_object() && dist["version"].as_str() != Some(&cur))
            .then(|| dist["recommended"]["note"].as_str().filter(|s| !s.is_empty()).unwrap_or("早めに更新してください").to_string());
        let vnow = || div().font_family(mono_font()).text_size(u(fs::SM)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal::HEAD_TXT));
        let mut row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .whitespace_nowrap()
            .child(vnow().id("vnow").tooltip(tip("この PC の版")).child(format!("版 {cur}")));
        if let Some((ready, down)) = a.ready() {
            let busy = self.busy;
            let r2 = ready.clone();
            let why = rec.clone().map(|w| format!("\n推奨: {w}")).unwrap_or_default();
            // 狭い窓では、更新の札だけにする（今の版・勧める訳は、指を乗せると出る）
            if slim {
                row = div().flex().flex_none();
            }
            row = row.when(!slim, |d| d.child(vnow().child("→"))).child(
                div()
                    .id("verApply")
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .px(u(12.))
                    .py(u(2.))
                    .rounded(u(14.))
                    .bg(rgb(pal::AMBER))
                    .border_1()
                    .border_color(rgb(pal::AMBER))
                    .text_color(rgb(pal::TXT))
                    .text_size(u(fs::SM))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .when(busy, |d| d.opacity(0.6))
                    .hover(|s| s.bg(rgb(0xf0b43f)))
                    .tooltip(tip(format!("今は 版 {cur}。開き直すと {ready} に入れ替わります{why}")))
                    .on_click(cx.listener(move |me, _, w, cx| {
                        if me.busy {
                            return;
                        }
                        me.busy = true;
                        cx.notify();
                        apply_update(format!("{r2} に入れ替えるため、開き直しています…"), w, cx);
                    }))
                    .child(format!("↻ {ready} {}", if down { "に戻す" } else { "に更新" })),
            );
            if let Some(why) = rec.filter(|_| !slim) {
                row = row.child(div().text_size(u(fs::SM)).text_color(rgb(pal::AMBER)).child(format!("推奨: {why}")));
            }
        } else if a.upd["state"] == "error" {
            if let Some(p) = a.upd["problem"].as_str() {
                row = row.child(
                    div()
                        .id("vwarn")
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::DANGER_LINE))
                        .tooltip(tip(p.to_string()))
                        .child("更新を確かめられません"),
                );
            }
        }
        row
    }
}

// ================================================================ 帯（お願い・ショートカット）と心拍
/// 管理者からの「更新のお願い」と、ショートカットの帯（見出しの下）。使用状況の心拍もここが打つ。
pub struct DesktopBars {
    /// 心拍の答えの me（ログイン名・PC 名・版・開発者か）。設定の窓が使う
    pub me: Value,
    nudge: Option<Value>,
    nudge_busy: bool,
    /// 開発者がこの PC の使用を止めている（dt_core::access の印）。あれば shell が画面の代わりに断りの面を出す
    pub blocked: Option<Value>,
    /// 断りの面で「もう一度確かめる」を押した
    asking: bool,
    /// ショートカットの帯を畳んだ（作った・たずねない）
    sc_done: bool,
    sc_busy: bool,
    /// 作った結果（作れたか・言葉）
    sc_result: Option<(bool, String)>,
    /// 読めなかった設定などの知らせ（dt_core::keep::problems）と、閉じた物（直す所のファイル）
    problems: Vec<Value>,
    hidden: Vec<String>,
    _beat: Task<()>,
}

impl DesktopBars {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&desk(cx), |_, _, cx| cx.notify()).detach();
        // 心拍（20 秒ごと）。閉じるときは left（心拍が途切れても、使っていない扱いになる）
        let beat = cx.spawn(async move |this, cx| loop {
            let t = cx.update(|cx| api(cx).get(cx, "/api/problems", String::new()));
            if let Ok(r) = t.await {
                let _ = this.update(cx, |me, cx| me.set_problems(r["problems"].as_array().cloned().unwrap_or_default(), cx));
            }
            let t = cx.update(|cx| api(cx).send(cx, "POST", "/api/heartbeat", json!({})));
            if let Ok(r) = t.await {
                if this.update(cx, |me, cx| me.on_beat(r, cx)).is_err() {
                    return;
                }
            }
            cx.background_executor().timer(BEAT_EVERY).await;
        });
        cx.on_app_quit(|_, cx| {
            let a = api(cx);
            let _ = a.call_json("POST", "/api/heartbeat", "", Some(&json!({"left": true})));
            async {}
        })
        .detach();
        DesktopBars {
            me: Value::Null,
            nudge: None,
            nudge_busy: false,
            blocked: Some(desk(cx).read(cx).now.blocked.clone()).filter(Value::is_object),
            asking: false,
            sc_done: false,
            sc_busy: false,
            sc_result: None,
            problems: desk(cx).read(cx).now.problems.clone(),
            hidden: vec![],
            _beat: beat,
        }
    }

    fn on_beat(&mut self, r: Value, cx: &mut Context<Self>) {
        self.me = r["me"].clone();
        self.blocked = Some(r["blocked"].clone()).filter(Value::is_object);
        let n = r["nudge"].clone();
        let later = n["at"].as_str().and_then(|at| pref::<i64>(cx, &format!("dt.nudge.later.{at}"))).unwrap_or(0);
        self.nudge = (n.is_object() && now_ms() >= later).then_some(n);
        cx.notify();
    }

    /// 心拍を待たずに、許可されたかを確かめる。
    fn ask_again(&mut self, cx: &mut Context<Self>) {
        self.asking = true;
        cx.notify();
        let t = api(cx).send(cx, "POST", "/api/heartbeat", json!({}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.asking = false;
                if let Ok(r) = r {
                    me.on_beat(r, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 断りの面（使用を止められている間、画面の代わりに出す）: 何が起きたか → だれが・いつまで・理由 → 次にできること。
    pub fn cover(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let b = self.blocked.as_ref()?;
        let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
        let or = |v: String, none: &str| if v.is_empty() { none.to_string() } else { v };
        let row = |k: &'static str, v: String| {
            div()
                .flex()
                .gap(u(14.))
                .child(div().flex_none().w(u(72.)).text_color(rgb(pal::SUB)).child(k))
                .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(v))
        };
        let of = match b["scope"].as_str() {
            Some("person") => format!("{} さんのすべての PC", s("login")),
            Some("pc") => format!("この PC（{}）を使う全員", s("pc")),
            _ => format!("この PC（{}）の {} さん", s("pc"), s("login")),
        };
        let now = dt_core::presence::now();
        let ready = desk(cx).read(cx).now.ready();
        Some(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(crate::keys::modal("blocked"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(14.))
                        .w(u(600.))
                        .px(u(32.))
                        .py(u(28.))
                        .bg(rgb(pal::PANE))
                        .border_1()
                        .border_color(rgb(pal::LINE))
                        .rounded(u(10.))
                        .shadow_md()
                        .text_size(u(14.))
                        .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child("DefectTrace の使用が禁止されています"))
                        .child(div().text_color(rgb(pal::SUB)).child("開発者が許可すると、開いていた所にそのまま戻ります。"))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(u(8.))
                                .px(u(16.))
                                .py(u(14.))
                                .rounded(u(8.))
                                .bg(rgb(pal::SURFACE_2))
                                .child(row("理由", or(s("reason"), "（書かれていません）")))
                                .child(row("禁止した人", format!("{}（{}）", or(s("by"), "開発者"), when(&s("at")))))
                                .child(row(
                                    "いつまで",
                                    if b["until"].is_string() {
                                        crate::views::settings::access::left(b, now)
                                    } else {
                                        "開発者が許可するまで".into()
                                    },
                                ))
                                .child(row("対象", of)),
                        )
                        .when(b["copy"] == true, |d| {
                            d.child(div().text_color(rgb(pal::WARN_INK)).child(
                                "⚠ 共有の置き場に届かないので、前に届いた指示で禁止しています。許可されていても、届くまでは戻りません。",
                            ))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(10.))
                                // 新しい版があれば、更新が先（禁止の訳の多くは版の古さ）。無ければ、確かめ直すのが先
                                .children(ready.clone().map(|(v, down)| {
                                    crate::widgets::btn_primary("blockUpdate", format!("↻ {v} {}", if down { "に戻す" } else { "に更新" }))
                                        .on_click(move |_, w, cx| apply_update(format!("{v} に入れ替えるため、開き直しています…"), w, cx))
                                }))
                                .child({
                                    let t = if self.asking { "確かめています…" } else { "もう一度確かめる" };
                                    if ready.is_some() { btn("blockAsk", t) } else { crate::widgets::btn_primary("blockAsk", t) }
                                        .on_click(cx.listener(|me, _, _, cx| me.ask_again(cx)))
                                })
                                .child(
                                    btn("blockQuit", "アプリを閉じる")
                                        .on_click(|_, _, cx| api(cx).send(cx, "POST", "/__desktop/shutdown", json!({})).detach()),
                                )
                                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("20 秒ごとに自動でも確かめます")),
                        ),
                )
                .into_any_element(),
        )
    }

    fn set_problems(&mut self, p: Vec<Value>, cx: &mut Context<Self>) {
        if self.problems != p {
            // 閉じた知らせは、直ってからまた起きたら出し直す
            self.hidden.retain(|h| p.iter().any(|x| x["look"] == json!(h)));
            self.problems = p;
            cx.notify();
        }
    }

    /// いま見せる知らせ（閉じていない最初の 1 つ）と、残りの数。
    fn problem(&self) -> Option<(&Value, usize)> {
        let mut open = self.problems.iter().filter(|p| !self.hidden.iter().any(|h| p["look"] == json!(h)));
        open.next().map(|p| (p, open.count()))
    }

    /// 直すファイル・残した壊れた物を開く（窓の答え）。
    fn look(look: String, cx: &mut App) {
        let t = api(cx).send(cx, "POST", "/__desktop/look", json!({"look": look}));
        cx.spawn(async move |cx| {
            if let Err(e) = t.await {
                cx.update(|cx| model(cx).update(cx, |m, cx| m.set_status(e, true, cx)));
            }
        })
        .detach();
    }

    /// ショートカットを作れた（設定の窓で作ったときも帯を畳む）。
    pub fn shortcut_made(&mut self, cx: &mut Context<Self>) {
        self.sc_done = true;
        cx.notify();
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        if self.sc_busy {
            return;
        }
        self.sc_busy = true;
        self.sc_result = None;
        cx.notify();
        let t = make_shortcut(cx);
        cx.spawn(async move |this, cx| {
            let (ok, msg) = t.await;
            let _ = this.update(cx, |me, cx| {
                me.sc_busy = false;
                me.sc_result = Some((ok, msg.clone()));
                cx.notify();
                let m = model(cx);
                m.update(cx, |m, cx| m.set_status(if ok { msg } else { format!("ショートカット: {msg}") }, !ok, cx));
            });
            // 作れたら、帯の中に「✓ 作りました」を数秒出してから畳む。作れなかったら帯を残す（もう一度押せる）
            if ok {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let _ = this.update(cx, |me, cx| me.shortcut_made(cx));
            }
        })
        .detach();
    }

    fn decline(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).send(cx, "POST", "/__desktop/shortcut/decline", json!({}));
        cx.spawn(async move |this, cx| match t.await {
            Ok(_) => {
                let _ = this.update(cx, |me, cx| me.shortcut_made(cx));
            }
            Err(e) => {
                cx.update(|cx| model(cx).update(cx, |m, cx| m.set_status(e, true, cx)));
            }
        })
        .detach();
    }

    fn nudge_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nudge_busy {
            return;
        }
        self.nudge_busy = true;
        let m = model(cx);
        m.update(cx, |m, cx| m.set_status("新しい版を取り込んで、開き直しています…", false, cx));
        let a = api(cx);
        let t = cx.background_spawn(async move {
            a.call_json("POST", "/__desktop/update/check", "", Some(&json!({})))?;
            a.call_json("POST", "/__desktop/update/apply", "", Some(&json!({})))
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.nudge_busy = false;
                if let Err(e) = r {
                    m.update(cx, |m, cx| m.set_status(format!("更新できません: {e}（設定の「この PC」で確かめてください）"), true, cx));
                }
            });
        })
        .detach();
    }
}

/// 帯 1 本（⌂・⚠ の印・字・ボタン）。
fn bar(id: &'static str, warn: bool) -> gpui::Stateful<gpui::Div> {
    let (bg, line, ink) = if warn { (pal::AMBER_SOFT, pal::AMBER, pal::AMBER_INK) } else { (pal::ACCBG, pal::LINE, pal::ACC) };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(u(10.))
        .h(u(BAR_H))
        .px(u(14.))
        .bg(rgb(bg))
        .border_b_1()
        .border_color(rgb(line))
        .text_color(rgb(ink))
        .text_size(u(fs::MD))
        .whitespace_nowrap()
        .overflow_hidden()
}

impl Render for DesktopBars {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut col = div().flex().flex_col().flex_none();
        if let Some((p, more)) = self.problem() {
            let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
            let (look, look2, page) = (s("look"), s("look"), p["page"].is_string());
            let text = format!("{}（{}）{}。{}", s("what"), s("file"), s("why"), s("now"));
            col = col.child(
                bar("probBar", true)
                    .child(div().font_weight(FontWeight::BOLD).child("⚠"))
                    .child(
                        div()
                            .id("probWhy")
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .tooltip(tip(if page { text.clone() } else { format!("{text}\n{look}") }))
                            .child(text),
                    )
                    .children((p["shared"] != true).then(|| {
                        btn(
                            "probLook",
                            match (p["byHand"] == true, page) {
                                (true, _) => "メモ帳で直す",
                                (_, true) => "名簿を置き直す…",
                                _ => "フォルダを開く",
                            },
                        )
                        .py(u(1.))
                        .on_click(move |_, _, cx| {
                            if page {
                                views(cx).settings.update(cx, |s, cx| s.open_roles(cx))
                            } else {
                                Self::look(look.clone(), cx)
                            }
                        })
                    }))
                    .child(btn_link("probHide", if more > 0 { format!("次へ（あと {more} 件）") } else { "閉じる".into() }).on_click(
                        cx.listener(move |me, _, _, cx| {
                            me.hidden.push(look2.clone());
                            cx.notify();
                        }),
                    )),
            );
        }
        if let Some(n) = &self.nudge {
            let by = n["by"].as_str().filter(|s| !s.is_empty()).map(|b| format!("（{b}）")).unwrap_or_default();
            let at = n["at"].as_str().unwrap_or("").to_string();
            col = col.child(
                bar("nudgeBar", true)
                    .child(div().font_weight(FontWeight::BOLD).child("⚠"))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .overflow_hidden()
                            .child(format!("管理者{by}から更新のお願い: この PC を版 "))
                            .child(div().font_weight(FontWeight::BOLD).child(n["version"].as_str().unwrap_or("").to_string()))
                            .child(format!(" にしてください（{}）", when(&at))),
                    )
                    .child(btn("nudgeGo", "↻ 開き直して更新").on_click(cx.listener(|me, _, w, cx| me.nudge_go(w, cx))))
                    .child(btn_link("nudgeLater", "あとで（4 時間）").on_click(cx.listener(move |me, _, _, cx| {
                        set_pref(cx, &format!("dt.nudge.later.{at}"), now_ms() + LATER_MS);
                        me.nudge = None;
                        cx.notify();
                    }))),
            );
        }
        if !self.sc_done && desk(cx).read(cx).now.inst["shortcut"]["ask"] == true {
            let done = self.sc_result.as_ref().is_some_and(|r| r.0);
            let mut b = bar("scBar", false).child(div().font_weight(FontWeight::BOLD).child("⌂"));
            match &self.sc_result {
                // 問いの字を畳み、結果を全部見せる
                Some((ok, msg)) => {
                    let msg: SharedString = if *ok { format!("✓ {msg}") } else { msg.clone() }.into();
                    b = b.child(
                        div()
                            .id("scWhy")
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if *ok { pal::OK_INK } else { pal::NG }))
                            .tooltip(tip(msg.clone()))
                            .child(msg),
                    )
                }
                None => {
                    b = b.child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child("デスクトップとスタートにショートカットを作りますか（次から共有の exe を探さずに開けます）"),
                    )
                }
            }
            if !done {
                let label = if self.sc_busy {
                    "作っています…"
                } else if self.sc_result.is_some() {
                    "もう一度作る"
                } else {
                    "作る"
                };
                b = b
                    .child(btn("scMake", label).py(u(1.)).on_click(cx.listener(|me, _, _, cx| me.make(cx))))
                    .child(btn_link("scDecline", "今後たずねない").on_click(cx.listener(|me, _, _, cx| me.decline(cx))));
            }
            col = col.child(b);
        }
        col
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        // 更新ありの札（見出しの右）とショートカットの帯。作り物の答え（fake.json）は 4.5.0 → 4.6.0 を取り込み済み
        Scene { name: "update-badge", run: |_, _| {}, settle_ms: 600 },
        // 設定の書き間違いで読めなかった知らせの帯
        Scene {
            name: "problem-bar",
            run: |_, cx| {
                views(cx).desktop_bars.update(cx, |b, cx| {
                    b.problems = vec![json!({"what": "この PC の設定", "file": "config.json", "why": "を読めません: 12 行目の 3 文字目あたりに書き間違いがあります",
                        "now": "前に読めた物で動いています（直して開き直すと反映されます）", "look": "C:\\Users\\sato\\AppData\\Local\\DefectTrace\\config.json", "byHand": true})];
                    cx.notify();
                });
            },
            settle_ms: 300,
        },
        // 項目の名前の書き間違い（長い知らせ）
        Scene {
            name: "problem-name",
            run: |_, cx| {
                views(cx).desktop_bars.update(cx, |b, cx| {
                    b.problems = vec![json!({"what": "この PC の設定", "file": "config.json",
                        "why": "を読めません: release_user という項目はありません（release_users の書き間違いではありませんか）",
                        "now": "前に読めた物で動いています（直して開き直すと反映されます）", "look": "C:\\Users\\sato\\AppData\\Local\\DefectTrace\\config.json", "byHand": true})];
                    cx.notify();
                });
            },
            settle_ms: 300,
        },
        // 共有のフィルタが無くなった
        Scene {
            name: "problem-shared",
            run: |_, cx| {
                views(cx).desktop_bars.update(cx, |b, cx| {
                    b.problems = vec![json!({"what": "共有のフィルタ", "file": "filters-shared.json", "why": "が共有の置き場から無くなっています",
                        "shared": true, "now": "この PC の写しで続けています（だれかが共有のフィルタを保存すると、共有へ戻ります）", "look": "C:\\Users\\sato\\AppData\\Local\\DefectTrace\\backup\\shared-filters.json"})];
                    cx.notify();
                });
            },
            settle_ms: 300,
        },
        // 開発者の名簿が共有から無くなった知らせ・決めたことを残せなかった知らせ
        Scene {
            name: "problem-roles",
            run: |_, cx| {
                views(cx).desktop_bars.update(cx, |b, cx| {
                    b.problems = vec![json!({"what": "開発者の名簿", "file": "roles.json", "why": "が共有から無くなったか、壊れています", "page": "roles",
                        "now": "この PC の写しで決めています（写しの無い PC では、だれでも開発者になることがあります）", "look": "page:roles"})];
                    cx.notify();
                });
            },
            settle_ms: 400,
        },
        Scene {
            name: "problem-save",
            run: |_, cx| {
                views(cx).desktop_bars.update(cx, |b, cx| {
                    b.problems = vec![json!({"what": "いま決めたこと", "file": "pins.json", "why": "を残せません",
                        "now": "閉じると元に戻ります（空き容量と、書けるかを確かめてください）", "look": "C:\\Users\\sato\\AppData\\Local\\DefectTrace\\pins.json"})];
                    cx.notify();
                });
            },
            settle_ms: 400,
        },
        // 開発者が、この PC の使用を止めた（心拍の答えに blocked がある形）・共有に届かず写しで止めている
        Scene { name: "blocked", run: |_, cx| demo_blocked(false, cx), settle_ms: 300 },
        Scene { name: "blocked-copy", run: |_, cx| demo_blocked(true, cx), settle_ms: 300 },
        // 管理者からの更新のお願いの帯（心拍の答えに nudge がある形）
        Scene {
            name: "update-nudge",
            run: |_, cx| {
                let b = views(cx).desktop_bars;
                b.update(cx, |b, cx| {
                    b.nudge = Some(json!({"version": "4.6.0", "by": "maint", "at": "2026-10-26T08:45:00"}));
                    cx.notify();
                });
            },
            settle_ms: 300,
        },
    ]
}

fn demo_blocked(copy: bool, cx: &mut App) {
    views(cx).desktop_bars.update(cx, |b, cx| {
        b.blocked =
            Some(json!({"scope": "here", "login": "ito", "pc": "検査PC-01", "by": "maint", "at": "2026-10-26T08:45:00", "until": null,
            "reason": "MAP の位置がずれる版のため。4.6.0 に更新してから使ってください", "copy": copy}));
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_short() {
        assert_eq!(when("2026-10-26T09:00:00"), "10/26 09:00");
        assert_eq!(when("—"), "—");
    }
}
