//! 設定の窓（版 4.14 の settings-view.js と、desktop.js の配布の頁・この PC の版とショートカット）。
//!
//! 形は 3 回の案出しと別のエージェントの採点で決めた（N: program/tools/proposals/2026-10-28-settings*）:
//!   大きさは決め打ち（頁を替えても窓の大きさは変わらず、中だけが送られる）・上の横の見出し「この PC ｜ 管理（開発者）: 使用状況・配布・使用の履歴」・
//!   使用状況は 数の札 → 絞り込み → PC の表（要更新が上・行に「更新を促す」「履歴」「記録を消す」を同じ位置に）・
//!   配布の頁の下に 版の行き渡り と 更新を促す相手・使用の履歴は 日ごとの使った PC の数 → PC で絞る → 表 → 記録を残す日数。
//! 決まり（置き場・心拍・要更新・お願い）は program/docs/APP-MANAGEMENT.md。
//!
//! 頁ごとの中身は下位のファイル: fleet（使用状況・使用の履歴）・release（配布の頁と、この PC の版・更新・ショートカット）。

pub(crate) mod access;
mod convs;
mod fleet;
mod housekeep;
mod order;
mod release;
mod roles;
mod sources;

use crate::api::{api, Res};
use crate::keys::{KeySpot, Spot};
use crate::model::model;
use crate::theme::{fs, mono_font, pal, u};
use crate::views::desktop::desk;
use crate::views::{views, Overlay, Scene};
use crate::widgets::{btn, btn_primary, tip};
pub use convs::{bind_keys, demo as demo_convs, open_convs};
use dt_core::text::text_of as s;
use gpui::prelude::*;
use gpui::{
    div, linear_color_stop, linear_gradient, px, rgb, rgba, AnyElement, App, AppContext, Context, Div, Entity, FontWeight, Global,
    PromptLevel, ScrollHandle, SharedString, Stateful, Task, Window,
};
use gpui_component::input::{Input, InputState};
use serde_json::{json, Value};
use std::time::Duration;

/// 管理者は、開いたときと 5 分ごとに要更新の数を見出しのボタンに出す。
const FLEET_EVERY: Duration = Duration::from_secs(300);

/// 開発者の札の色（紫。版 4.14 の .set-tag.dev。theme の pal に無い色なので、ここだけで使う）。
mod dev {
    pub const BG: u32 = 0xf1f0fb;
    pub const LINE: u32 = 0xcdc8ef;
    pub const INK: u32 = 0x4b3f9e;
    /// 版の行き渡りの帯の「開発者が試している版」
    pub const BAR: u32 = 0x6b5fc7;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Pc,
    /// 読み込むデータの登録（だれでも）
    Sources,
    /// 変換表（だれでも。全員で共有）
    Convs,
    Fleet,
    Release,
    History,
    Roles,
}

/// 設定の窓。
pub struct SettingsWindow {
    pub open: bool,
    /// 前に描いたときに開いていたか（開いた瞬間に読み込む。見出し帯は open を立てるだけなので）
    shown: bool,
    page: Page,
    /// 心拍・/api/me の me（ログイン名・PC 名・版・開発者か・共有に届くか）
    me: Value,
    /// /api/presence（使用状況）
    fleet: Option<Value>,
    /// 使用状況の絞り込み（all・active・behind）
    filter: &'static str,
    /// 使用を止める欄（相手・いつまで）と、理由
    stop: Option<access::Stop>,
    /// 字の幅の物差し（長い名前を 2 段に分ける所を決める）
    ruler: crate::widgets::Ruler,

    stop_why: Entity<InputState>,
    /// 使用の履歴（/api/presence/sessions）と、PC での絞り込み
    hist: Option<Res<Value>>,
    pc_filter: String,
    /// この PC の使用の記録
    mine: Option<Value>,
    /// 配布の置き場（/__desktop/release）と、その答えがいつの物か。読み直している間も前の答えを出しておく
    rel: Option<Value>,
    rel_age: release::Age,
    /// 置き場に尋ねた番号（後から尋ねた答えが先に届いたら、古い答えは捨てる）
    rel_turn: usize,
    /// ショートカットを作った結果（None: 作っている）
    sc_msg: Option<(Option<bool>, String)>,
    /// ZIP を置いている進み具合と、置いた結果（できたか・言葉）
    prog: Option<release::Prog>,
    put: Option<(bool, String)>,
    /// 推奨の札の理由を書いている版と入力欄
    rec: Option<(String, Entity<InputState>)>,
    /// 記録を残す日数
    days: Entity<InputState>,
    /// 入力欄に入れる日数（答えが来たら、次に描くときに入れる。入れるには窓が要る）
    days_pending: Option<String>,
    /// 権限（/api/roles）と、ログイン名で足す欄
    roles: Option<Res<Value>>,
    role_input: Entity<InputState>,
    /// データ元の頁
    src: sources::Srcs,
    /// 変換表の頁
    conv: convs::Page,
    scroll: ScrollHandle,
    _fleet_poll: Task<()>,
    /// 作業場所の片付けの様子（/api/housekeep）と、片付けている間
    hk: Option<Value>,
    hk_busy: bool,
    /// 撮影の場面: 作り物の様子のまま（読み直さない）
    hk_demo: bool,
}

/// 見出しの「⚙ 設定」の横の数（要更新の PC の台数。開発者だけ）。
pub struct SettingsBadge {
    n: usize,
}

#[derive(Clone)]
struct BadgeHandle(Entity<SettingsBadge>);
impl Global for BadgeHandle {}

impl Render for SettingsBadge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if self.n == 0 {
            return div().into_any_element();
        }
        count_pill(self.n.to_string()).id("setBadge").tooltip(tip(format!("要更新の PC {} 台", self.n))).into_any_element()
    }
}

/// 要更新の台数の丸い札（見出しのボタン・使用状況の頁の見出し）。
fn count_pill(t: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .ml(u(6.))
        .px(u(7.))
        .rounded(u(9.))
        .bg(rgb(pal::DANGER_BG))
        .text_color(rgb(pal::DANGER))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .line_height(u(18.))
        .child(t.into())
}

/// 見出し帯の「⚙ 設定」ボタンの字（要更新の数の札を添える）。shell の見出し帯が使う。
pub fn button_label(cx: &App) -> AnyElement {
    let badge = cx.try_global::<BadgeHandle>().map(|b| b.0.clone());
    div().flex().items_center().child("⚙ 設定").children(badge).into_any_element()
}

// ---------------------------------------------------------------- 字の形
/// 「2026-10-26T09:00:00」→「10/26 09:00」。
fn md(t: &str) -> String {
    crate::views::desktop::when(t)
}
/// 何秒前 → 「いま・5 分前・3 時間前・2 日前」。
fn ago(sec: Option<i64>) -> String {
    match sec {
        None => "—".into(),
        Some(s) if s < 90 => "いま".into(),
        Some(s) if s < 3600 => format!("{} 分前", (s as f64 / 60.0).round()),
        Some(s) if s < 86400 => format!("{} 時間前", (s as f64 / 3600.0).round()),
        Some(s) => format!("{} 日前", (s as f64 / 86400.0).round()),
    }
}
/// 使った時間の合計（1 時間未満は分）。
fn hours(sec: i64) -> String {
    if sec < 3600 {
        format!("{} 分", (sec as f64 / 60.0).round().max(1.0))
    } else {
        format!("{} 時間", (sec as f64 / 3600.0).round())
    }
}
/// 時:分。
fn hm(sec: i64) -> String {
    format!("{}:{:02}", sec / 3600, (sec % 3600) / 60)
}

// ---------------------------------------------------------------- 共通の部品（この窓の中で同じ物は同じ形）
/// 札の種類（版 4.14 の .set-tag）。
#[derive(Clone, Copy)]
enum Tag {
    Behind,
    Ok,
    Dev,
    On,
    Me,
    /// 使用を止めている
    Stop,
}

fn tag(kind: Tag, text: impl Into<SharedString>) -> Div {
    let (bg, line, ink) = match kind {
        Tag::Behind => (pal::DANGER_BG, pal::DANGER_LINE, pal::DANGER),
        Tag::Ok => (pal::OK_SOFT, 0xa8d5b5, pal::OK_INK),
        Tag::Dev => (dev::BG, dev::LINE, dev::INK),
        Tag::On => (pal::ACCBG, 0xb7cdee, pal::ACC),
        Tag::Me => (pal::PINBG, pal::PIN_LINE, pal::PIN),
        Tag::Stop => (pal::DANGER, pal::DANGER, pal::PANE),
    };
    div()
        .flex_none()
        .px(u(8.))
        .rounded(u(10.))
        .border_1()
        .border_color(rgb(line))
        .bg(rgb(bg))
        .text_color(rgb(ink))
        .text_size(u(fs::XS))
        .line_height(u(19.))
        .whitespace_nowrap()
        .child(text.into())
}

/// 枠の札（.set-card）。
fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(6.))
        .min_w_0()
        .px(u(16.))
        .py(u(14.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(10.))
        .bg(rgb(pal::PANE))
}
/// 札の見出し（太字・右に控えの字）。
fn sec(title: impl Into<SharedString>) -> Div {
    div().flex().items_center().gap(u(8.)).mb(u(2.)).font_weight(FontWeight::BOLD).text_size(u(14.)).child(title.into())
}
/// 控えの字。
fn sub(t: impl Into<SharedString>) -> Div {
    div().max_w_full().text_color(rgb(pal::SUB)).font_weight(FontWeight::NORMAL).text_size(u(13.)).child(t.into())
}
/// 版の番号（等幅・太字）。
fn ver(t: impl Into<SharedString>) -> Div {
    div().flex_none().font_family(mono_font()).font_weight(FontWeight::BOLD).child(t.into())
}
/// 窓が狭いか（左の頁の一覧の分だけ中身が狭くなるので、表の列を詰め、横の並びを縦にする）
fn narrow(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < 1500.
}
/// 名前と値の行（.set-dl）。
fn dl_row(k: &str, v: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(18.))
        .child(div().flex_none().w(u(96.)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(k.to_string()))
        .child(div().flex().flex_1().flex_wrap().items_center().gap(u(4.)).min_w_0().child(v))
}
/// 2 つ並べる（.set-two）。
fn two(a: impl IntoElement, b: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(u(16.))
        .child(div().flex().flex_col().gap(u(14.)).flex_1().min_w_0().child(a))
        .child(div().flex().flex_col().gap(u(14.)).flex_1().min_w_0().child(b))
}
/// 表の見出し・行。cells は (幅〈None は残り〉, 右寄せか, 中身)。
fn trow(cells: Vec<(Option<f32>, bool, AnyElement)>, head: bool) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .border_b_1()
        .border_color(rgb(if head { pal::LINE } else { pal::LINE2 }))
        .when(head, |d| d.text_color(rgb(pal::META)).text_size(u(12.5)))
        .children(cells.into_iter().map(|(w, right, c)| {
            let d = div().flex().items_center().gap(u(4.)).px(u(10.)).py(u(if head { 6. } else { 8. })).min_w_0().whitespace_nowrap();
            // 伸びる欄は、入りきらない字を隣の欄へはみ出させない（末尾を … で切る）
            let d = match w {
                Some(w) => d.flex_none().w(u(w)),
                None => d.flex_1().overflow_hidden(),
            };
            d.when(right, |d| d.justify_end()).child(c)
        }))
}
fn th(t: &str) -> AnyElement {
    div().child(t.to_string()).into_any_element()
}
/// 頁の中の切り替え（.set-filter）。
fn filter_seg() -> Div {
    div().flex().flex_none().flex_wrap().border_1().border_color(rgb(pal::LINE)).rounded(u(6.)).overflow_hidden()
}
fn filter_btn(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let id = id.into();
    let d = div()
        .id(id.clone())
        .key_spot(id, Spot::default().on(on))
        .px(u(12.))
        .py(u(4.))
        .border_r_1()
        .border_color(rgb(pal::LINE))
        .cursor_pointer()
        .whitespace_nowrap()
        .child(label.into());
    if on {
        d.bg(rgb(pal::ACC)).text_color(rgb(pal::PANE))
    } else {
        d.hover(|s| s.bg(rgb(pal::ACCBG)))
    }
}
/// 小さい操作のボタン（表の行の右。.set-ops）。primary は主の青。
fn op_btn(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, primary: bool, w: f32) -> Stateful<Div> {
    let l: SharedString = label.into();
    let b = if primary { btn_primary(id, l) } else { btn(id, l) };
    b.w(u(w)).justify_center().text_size(u(12.5))
}
/// 使っているか（緑の点・灰の点と字）。
fn state(active: bool) -> Div {
    let (ink, t) = if active { (pal::OK, "使用中") } else { (0xb9c1ca, "使っていない") };
    dot(ink, t)
}
fn dot(ink: u32, t: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(5.))
        .whitespace_nowrap()
        .child(div().flex_none().size(u(8.)).rounded(u(4.)).bg(rgb(ink)))
        .child(t.into())
}
/// 誤り（赤字）。
fn err_text(t: impl Into<SharedString>) -> Div {
    div().text_color(rgb(pal::NG)).child(t.into())
}

impl SettingsWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&desk(cx), |_, _, cx| cx.notify()).detach();
        let badge = cx.new(|_| SettingsBadge { n: 0 });
        cx.set_global(BadgeHandle(badge));
        let days = cx.new(|cx| InputState::new(window, cx).default_value("365"));
        let role_input = cx.new(|cx| InputState::new(window, cx).placeholder("ログイン名"));
        let stop_why =
            cx.new(|cx| InputState::new(window, cx).placeholder("任意。相手の画面に出ます（例: 版が古いため、更新してください）"));
        cx.observe(&role_input, |_, _, cx| cx.notify()).detach();
        // 管理者は、開いて 1.5 秒後と 5 分ごとに使用状況を読み、要更新の数を見出しのボタンに出す
        let poll = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            loop {
                let ok = this.update(cx, |me, cx| {
                    me.load_me(cx);
                    if me.developer() {
                        me.load_fleet(cx, |_, _| {});
                    }
                });
                if ok.is_err() {
                    return;
                }
                cx.background_executor().timer(FLEET_EVERY).await;
            }
        });
        SettingsWindow {
            open: false,
            shown: false,
            page: Page::Pc,
            me: Value::Null,
            fleet: None,
            filter: "all",
            stop: None,
            ruler: Default::default(),

            stop_why,
            hist: None,
            pc_filter: String::new(),
            mine: None,
            rel: None,
            rel_age: release::Age::Checking,
            rel_turn: 0,
            sc_msg: None,
            prog: None,
            put: None,
            rec: None,
            days,
            days_pending: None,
            roles: None,
            role_input,
            src: Default::default(),
            conv: Default::default(),
            scroll: ScrollHandle::new(),
            _fleet_poll: poll,
            hk: None,
            hk_busy: false,
            hk_demo: false,
        }
    }

    fn developer(&self) -> bool {
        self.me["developer"] == true
    }

    /// 心拍の me（無ければ /api/me）。
    fn load_me(&mut self, cx: &mut Context<Self>) {
        let me = views(cx).desktop_bars.read(cx).me.clone();
        if me.is_object() {
            self.me = me;
            return;
        }
        if let Ok(v) = api(cx).call_json("GET", "/api/me", "", None) {
            self.me = v["me"].clone();
        }
    }

    /// 下の状態に出す。
    fn say(msg: impl Into<String>, err: bool, cx: &mut App) {
        let m = model(cx);
        let msg = msg.into();
        m.update(cx, |m, cx| m.set_status(msg, err, cx));
    }

    /// 使用状況を読み、見出しのボタンの数を替え、then を呼ぶ。
    fn load_fleet(&mut self, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) {
        let t = api(cx).get(cx, "/api/presence", String::new());
        cx.spawn(async move |this, cx| {
            let f = t.await.unwrap_or_else(|e| json!({"error": e, "rows": [], "counts": {}}));
            let _ = this.update(cx, |me, cx| {
                let n = f["counts"]["behind"].as_u64().unwrap_or(0) as usize;
                let n = if me.developer() { n } else { 0 };
                if let Some(b) = cx.try_global::<BadgeHandle>().map(|b| b.0.clone()) {
                    b.update(cx, |b, cx| {
                        if b.n != n {
                            b.n = n;
                            cx.notify();
                        }
                    });
                }
                me.fleet = Some(f);
                then(me, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 頁を出す（開発者でなければ「この PC」「データ元」だけ）。中身を読み直す。
    pub fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        let page = if self.developer() || matches!(page, Page::Sources | Page::Convs) { page } else { Page::Pc };
        if page != self.page {
            self.stop = None;
        }
        self.page = page;
        self.rec = None;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        if self.developer() {
            self.load_fleet(cx, |_, _| {});
            // 配布の頁は、開く前に置き場をたどっておく（開いた瞬間に中身が出る）
            if self.rel.is_none() && page != Page::Release {
                self.load_release(cx);
            }
        }
        match page {
            Page::Pc => {
                desk(cx).update(cx, |d, cx| d.refresh(cx));
                self.load_hk(cx);
                model(cx).update(cx, |m, cx| m.load_pins_first(cx));
                let key = s(&self.me["key"]);
                if self.me["shared"] == true {
                    let t = api(cx).get(cx, "/api/presence/sessions", crate::api::q(&[("limit", "8"), ("key", &key)]));
                    cx.spawn(async move |this, cx| {
                        let v = t.await.ok();
                        let _ = this.update(cx, |me, cx| {
                            me.mine = v;
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            Page::History => self.load_hist(cx),
            Page::Release => {
                self.load_release(cx);
            }
            Page::Fleet => {}
            // 書きかけは、ほかの頁から戻っても残す（消すのは「変更をやめる」か、窓を開き直したとき）
            Page::Sources if self.shown && self.src_unsaved() > 0 => {}
            Page::Sources => self.load_sources(cx),
            Page::Convs => self.conv_load(cx),
            Page::Roles => self.load_roles(cx),
        }
        cx.notify();
    }

    fn load_hist(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/presence/sessions", "limit=2000".into());
        cx.spawn(async move |this, cx| {
            let v = t.await;
            let _ = this.update(cx, |me, cx| {
                if let Ok(h) = &v {
                    me.days_pending = Some(h["historyDays"].as_i64().unwrap_or(365).to_string());
                }
                me.hist = Some(v);
                cx.notify();
            });
        })
        .detach();
    }

    /// 窓を開いたとき（「この PC」から）。
    fn on_open(&mut self, cx: &mut Context<Self>) {
        self.load_me(cx);
        self.show(self.page, cx);
    }

    /// 頁の中身を作り直さずに、頁を読み直す（操作のあと）。
    fn reload(&mut self, cx: &mut Context<Self>) {
        let p = self.page;
        self.show(p, cx);
    }

    /// 確かめてから f を呼ぶ（はい・やめる）。
    fn confirm(
        &self,
        msg: String,
        yes: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let rx = window.prompt(PromptLevel::Warning, &msg, None, &[yes, "やめる"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if rx.await == Ok(0) {
                let _ = this.update(cx, f);
            }
        })
        .detach();
    }

    /// POST して、言葉を出し、頁を読み直す。
    fn post(&mut self, path: &str, body: Value, cx: &mut Context<Self>, done: impl FnOnce(&Value) -> String + 'static) {
        let t = api(cx).send(cx, "POST", path, body);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                match r {
                    Ok(v) => Self::say(done(&v), false, cx),
                    Err(e) => Self::say(e, true, cx),
                }
                me.reload(cx);
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ 見出しと頁の切り替え
    /// 見出し帯（紺 → 青緑）: 窓の名前・だれのどの PC か・閉じる。
    fn head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let me = &self.me;
        let who = me["version"].is_string().then(|| {
            let or = |k: &str, none: &str| me[k].as_str().filter(|x| !x.is_empty()).unwrap_or(none).to_string();
            format!("{} ＠ {}・版 {}", or("login", "（ログイン名なし）"), or("pc", "（PC 名なし）"), s(&me["version"]))
        });
        let on = |a: u32| rgba(0xffffff00 | a);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .h(u(48.))
            .pl(u(20.))
            .pr(u(12.))
            .rounded_t(u(12.))
            .bg(linear_gradient(100., linear_color_stop(rgb(0x1d3350), 0.), linear_color_stop(rgb(0x2a6076), 1.)))
            .text_color(rgb(pal::PANE))
            .child(div().text_size(u(17.)).font_weight(FontWeight::BOLD).child("設定"))
            .child(div().flex_1())
            .children(who.map(|t| div().text_size(u(12.5)).text_color(rgb(0xdfe9f2)).child(t)))
            .when(self.developer(), |d| {
                d.child(
                    div()
                        .px(u(8.))
                        .rounded(u(10.))
                        .border_1()
                        .border_color(on(0x59))
                        .bg(on(0x1a))
                        .text_size(u(fs::XS))
                        .line_height(u(19.))
                        .child("開発者"),
                )
            })
            .child(
                div()
                    .id("setClose")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .ml(u(6.))
                    .size(u(28.))
                    .rounded(u(14.))
                    .border_1()
                    .border_color(on(0x80))
                    .bg(on(0x14))
                    .text_size(u(16.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(0xffffff38)))
                    .tooltip(tip("閉じる（Esc）"))
                    .on_click(cx.listener(|me, _, w, cx| me.close(w, cx)))
                    .child("×"),
            )
    }

    /// 頁の並び（区分ごと）。区分は「だれのための物か」で分ける。
    fn pages(&self) -> Vec<(&'static str, Vec<(Page, &'static str)>)> {
        let mut out =
            vec![("自分の PC", vec![(Page::Pc, "この PC")]), ("データ", vec![(Page::Sources, "データ元"), (Page::Convs, "変換表")])];
        if self.developer() {
            out.push((
                "管理（開発者）",
                vec![(Page::Release, "アプリの配布"), (Page::Fleet, "使用状況"), (Page::History, "使用の履歴"), (Page::Roles, "権限")],
            ));
        }
        out
    }

    fn tabs(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let behind = self.fleet.as_ref().and_then(|f| f["counts"]["behind"].as_u64()).unwrap_or(0);
        let tab = |p: Page, label: &'static str| {
            let on = self.page == p;
            // 書きかけの数・要更新の数
            let pill = match p {
                Page::Fleet if behind > 0 => Some(count_pill(behind.to_string())),
                Page::Convs | Page::Sources => {
                    let n = if p == Page::Convs { self.conv.unsaved() } else { self.src_unsaved() };
                    (n > 0).then(|| count_pill(n.to_string()).bg(rgb(pal::PINBG)).text_color(rgb(pal::PIN)))
                }
                _ => None,
            };
            let d = div()
                .id(SharedString::from(format!("tab-{p:?}").to_lowercase()))
                .key_spot(SharedString::from(format!("tab-{p:?}")), Spot::default().on(on).follow())
                .relative()
                .flex()
                .items_center()
                .text_size(u(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if on { pal::ACC } else { pal::TXT }))
                .cursor_pointer()
                .on_click(cx.listener(move |me, _, _, cx| me.show(p, cx)))
                .child(label)
                .children(pill);
            d.h(u(36.))
                .pl(u(14.))
                .pr(u(8.))
                .rounded_r(u(7.))
                .when(on, |d| d.bg(rgb(pal::ACCBG)).child(div().absolute().left_0().top_0().bottom_0().w(u(3.)).bg(rgb(pal::ACC))))
                .when(!on, |d| d.hover(|s| s.bg(rgb(pal::SURFACE_4))))
        };
        let head = |t: &'static str| div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).font_weight(FontWeight::BOLD).child(t);
        let groups = self.pages();
        div()
            .relative()
            .child(crate::keys::pane("setTabs"))
            .flex()
            .flex_col()
            .flex_none()
            .w(u(if narrow(window) { 156. } else { 176. }))
            .py(u(14.))
            .px(u(8.))
            .gap(u(2.))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .children(groups.into_iter().enumerate().flat_map(|(i, (g, ps))| {
                let h = head(g).pl(u(10.)).pb(u(4.)).when(i > 0, |d| d.pt(u(14.))).into_any_element();
                std::iter::once(h).chain(ps.into_iter().map(|(p, l)| tab(p, l).into_any_element())).collect::<Vec<_>>()
            }))
    }

    // ------------------------------------------------------------ この PC
    fn pc_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let me = self.me.clone();
        let latest = self.fleet.as_ref().map(|f| s(&f["latest"])).filter(|x| !x.is_empty());
        let mv = s(&me["version"]);
        let ver_ok = match &latest {
            Some(l) if *l == mv => Some(tag(Tag::Ok, "最新")),
            Some(l) if !self.developer() => Some(tag(Tag::Behind, format!("要更新 → {l}"))),
            _ => None,
        };
        let or_dash = |v: &Value| Some(s(v)).filter(|x| !x.is_empty()).unwrap_or_else(|| "—".into());
        let pc_card = card()
            .child(sec("この PC"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .mt(u(2.))
                    .mb(u(8.))
                    .child(dl_row("ログイン名", or_dash(&me["login"])))
                    .child(dl_row(
                        "PC 名",
                        div().flex().gap(u(4.)).child(or_dash(&me["pc"])).child(sub(format!("（{} から）", or_dash(&me["pcSource"])))),
                    ))
                    .child(dl_row(
                        "権限",
                        if self.developer() {
                            div()
                                .flex()
                                .flex_wrap()
                                .max_w_full()
                                .items_center()
                                .gap(u(4.))
                                .child(tag(Tag::Dev, "開発者"))
                                .child(sub("版を配る・使用の記録を消す・初期値を決める"))
                        } else {
                            div().child("利用者")
                        },
                    ))
                    .child(dl_row("この PC の版", div().flex().gap(u(6.)).child(ver(mv.clone())).children(ver_ok))),
            )
            .child(self.this_pc(cx));
        let ini = self.ini_card(window, cx);
        // 1 分に満たない使い始め（開いてすぐ閉じた）は、表を埋めないように除く。合計は使用状況の要約から
        let sessions: Vec<Value> = self
            .mine
            .as_ref()
            .and_then(|m| m["sessions"].as_array())
            .map(|a| a.iter().filter(|x| x["sec"].as_i64().unwrap_or(0) >= 60).cloned().collect())
            .unwrap_or_default();
        let sum = self.fleet.as_ref().and_then(|f| f["rows"].as_array()).and_then(|r| r.iter().find(|r| r["key"] == me["key"]).cloned());
        let mut rec = card().child(sec("この PC の使用の記録").children(
            sum.map(|r| sub(format!("{} 回・{}", r["sessions"].as_i64().unwrap_or(0), hours(r["totalSec"].as_i64().unwrap_or(0))))),
        ));
        if me["shared"] != true {
            rec = rec.child(sub("配布の置き場に届かないので、記録していません"));
        } else if sessions.is_empty() {
            rec = rec.child(sub("まだ記録がありません"));
        } else {
            rec = rec
                .child(trow(
                    vec![(Some(160.), false, th("日付・時刻")), (Some(110.), true, th("使った時間")), (None, false, th("版"))],
                    true,
                ))
                .children(sessions.iter().map(|x| {
                    trow(
                        vec![
                            (Some(160.), false, div().child(md(&s(&x["start"]))).into_any_element()),
                            (Some(110.), true, div().child(hm(x["sec"].as_i64().unwrap_or(0))).into_any_element()),
                            (None, false, ver_changed(x)),
                        ],
                        false,
                    )
                }));
        }
        let hk = self.hk_card(cx);
        two(div().flex().flex_col().gap(u(14.)).child(pc_card).child(ini), div().flex().flex_col().gap(u(14.)).child(hk).child(rec))
            .into_any_element()
    }

    /// 表示の初期値の札: いまの初期値・この PC の表示の数・（開発者だけ）いまの表示を初期値にする／アプリの初期値に戻す。
    fn ini_card(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let m = model(cx).read(cx);
        let d = m.ini.clone();
        let ids: Vec<String> = d["pins"].as_array().map(|a| a.iter().map(|p| s(&p["id"])).collect()).unwrap_or_default();
        let n_ini = m.pins.iter().filter(|p| ids.contains(&s(&p["id"]))).count();
        let n_add = m.pins.len() - n_ini;
        let developer = d["me"]["developer"] == true || self.developer();
        let shared = d["shared"] == true;
        let from_dev = d["source"] == "developer";
        let name = if from_dev {
            format!("開発者{}が決めた初期値", d["setBy"].as_str().map(|b| format!(" {b}")).unwrap_or_default())
        } else {
            "アプリの初期値".to_string()
        };
        let who = if from_dev {
            let at = s(&d["setAt"]).replace('T', " ");
            let at: String = at.chars().take(16).collect();
            format!("{}{}", d["setBy"].as_str().unwrap_or("開発者"), if at.is_empty() { String::new() } else { format!("・{at}") })
        } else {
            String::new()
        };
        let mut acts = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(u(8.))
            .my(u(6.))
            .child(btn("ini-reset", "表示設定を初期化").on_click(ini_act("reset")));
        if developer {
            let can_clear = from_dev && shared;
            acts = acts
                .child(
                    btn("ini-clear", "アプリの初期値に戻す")
                        .when(!can_clear, |b| b.opacity(0.5).cursor_default())
                        .when(can_clear, |b| b.on_click(ini_act("clear"))),
                )
                .child(
                    btn_primary("ini-set", "いまの表示を初期値にする")
                        .when(!shared, |b| b.opacity(0.5).cursor_default().tooltip(tip("配布の置き場に届きません")))
                        .when(shared, |b| b.on_click(ini_act("set"))),
                );
        }
        card()
            .id("setIni")
            .child(sec("表示の初期値").when(developer, |d| d.child(tag(Tag::Dev, "開発者"))))
            .child(sub("新しい PC と「表示設定を初期化」が使います。各 PC で変えた表示は残ります。"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .child(dl_row(
                        "いまの初期値",
                        div().flex().child(div().font_weight(FontWeight::BOLD).child(name)).child(format!(
                            "（{} 項目{}）",
                            ids.len(),
                            if who.is_empty() { String::new() } else { format!("・{who}") }
                        )),
                    ))
                    .child(dl_row("この PC の表示", format!("初期 {n_ini}・足した物 {n_add}"))),
            )
            .children(d["problem"].as_str().map(|p| err_text(p.to_string())))
            .child(acts)
            .when(developer, |c| {
                c.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .min_w_0()
                        .child(sub("決めた初期値は配布の置き場に置き、どの PC の初期化にも使います。"))
                        .when(!shared, |d| {
                            d.child(div().font_weight(FontWeight::BOLD).text_size(u(13.)).child("いまは配布の置き場に届きません。"))
                        }),
                )
            })
            .into_any_element()
    }
}

/// 表示の初期値の札のボタン（reset: 表示設定を初期化・set: いまの表示を初期値にする・clear: アプリの初期値に戻す）。
fn ini_act(kind: &'static str) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, w, cx| {
        if kind == "reset" {
            crate::views::pins::reset_pins(w, cx);
            return;
        }
        let t = api(cx).send(cx, if kind == "set" { "POST" } else { "DELETE" }, "/api/pins/default", json!({}));
        cx.spawn(async move |cx| {
            let r = t.await;
            cx.update(|cx| {
                model(cx).update(cx, |m, cx| m.load_pins_first(cx));
                match r {
                    Ok(_) => SettingsWindow::say(
                        if kind == "set" {
                            "いまの表示を初期値にしました（新しい PC と「表示設定を初期化」が使います）"
                        } else {
                            "初期値をアプリの初期値に戻しました"
                        },
                        false,
                        cx,
                    ),
                    Err(e) => SettingsWindow::say(e, true, cx),
                }
            });
        })
        .detach();
    }
}

/// 版（変わった回は「更新 4.5.0 → 4.6.0」の札を添える）。
fn ver_changed(x: &Value) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(u(6.))
        .child(ver(s(&x["version"])))
        .children(x["changedFrom"].as_str().map(|f| tag(Tag::On, format!("更新 {f} → {}", s(&x["version"])))))
        .into_any_element()
}

impl Overlay for SettingsWindow {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            self.shown = false;
            return div().into_any_element();
        }
        if !self.shown {
            self.shown = true;
            self.page = Page::Pc;
            self.on_open(cx);
        }
        if let Some(d) = self.days_pending.take() {
            self.days.update(cx, |s, cx| s.set_value(d, window, cx));
        }
        let body = match self.page {
            Page::Pc => self.pc_page(window, cx),
            Page::Sources => self.sources_page(window, cx),
            Page::Convs => self.convs_page(window, cx),
            Page::Fleet => self.fleet_page(window, cx),
            Page::Release => self.release_page(window, cx),
            Page::History => self.hist_page(window, cx),
            Page::Roles => self.roles_page(window, cx),
        };
        // 保存の帯（変えてから保存する頁だけ。頁を送っても隠れない）
        let foot = match self.page {
            Page::Sources => Some(self.src_foot(cx)),
            Page::Convs => self.conv_foot(cx),
            _ => None,
        };
        let vw = f32::from(window.viewport_size().width);
        let vh = f32::from(window.viewport_size().height);
        // 大きさは決め打ち（頁を替えても変わらず、中だけが送られる）
        let (w, h) = ((vw * 0.96).min(1480.), (vh * 0.92).min(920.));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(crate::keys::modal("settings"))
            .child(
                div()
                    .id("setModal")
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0f192873))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|me, _, w, cx| me.close(w, cx))),
            )
            .child(
                div()
                    .id("setWin")
                    .relative()
                    .flex()
                    .flex_col()
                    .w(u(w))
                    .h(u(h))
                    .bg(rgb(pal::SURFACE_2))
                    .rounded(u(12.))
                    .shadow_lg()
                    .overflow_hidden()
                    .text_size(u(13.5))
                    .occlude()
                    .child(self.head(cx))
                    .child(
                        div().flex().flex_1().min_h_0().child(self.tabs(window, cx)).child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .child(
                                    div()
                                        .relative()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_h_0()
                                        .child(
                                            div()
                                                .id("setBody")
                                                .flex_1()
                                                .min_h_0()
                                                .overflow_y_scroll()
                                                .track_scroll(&self.scroll)
                                                .px(u(18.))
                                                .pt(u(16.))
                                                // 下に保存の帯がある頁は、帯が余白の代わりになる
                                                .pb(u(if foot.is_some() { 8. } else { 18. }))
                                                .child(div().flex().flex_col().gap(u(14.)).child(body)),
                                        )
                                        // 下に続きがあると分かるように（ほかの一覧と同じ棒）
                                        .children(crate::widgets::vbar_auto(&self.scroll).1),
                                )
                                .children(foot),
                        ),
                    ),
            )
            .into_any_element()
    }
}

/// 測る道具（examples/flashbench.rs）が、手で押すのと同じ道で頁を動かす: 設定を開く・配布の頁を出す・ZIP を置く・配る版を選ぶ・読み直す・閉じる。
pub fn drive(step: &str, zip: &std::path::Path, cx: &mut App) {
    views(cx).settings.update(cx, |s, cx| match step {
        "open" => {
            s.open = true;
            cx.notify();
        }
        "release" => s.show(Page::Release, cx),
        "fleet" => s.show(Page::Fleet, cx),
        "place" => s.place_file(zip.to_path_buf(), cx),
        "dist" => s.distribute("4.8.0".into(), false, cx),
        "reload" => s.load_release(cx),
        _ => {
            s.open = false;
            cx.notify();
        }
    });
}

/// 頁 page を開く（撮影の場面）。
fn open_at(page: Page, cx: &mut App) {
    let s = views(cx).settings;
    s.update(cx, |s, cx| {
        s.open = true;
        s.shown = true;
        s.load_me(cx);
        s.show(page, cx);
    });
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    fn sources(lot: bool, cx: &mut App) {
        open_at(Page::Sources, cx);
        views(cx).settings.update(cx, |_, cx| {
            cx.spawn(async move |this, cx| {
                let bg = cx.background_executor().clone();
                bg.timer(Duration::from_millis(800)).await;
                let _ = this.update(cx, |me: &mut SettingsWindow, cx| me.demo_sources(cx));
                if lot {
                    bg.timer(Duration::from_millis(700)).await;
                    let _ = this.update(cx, |me: &mut SettingsWindow, cx| {
                        me.scroll.scroll_to_bottom();
                        me.src.menu = Some("lot_chars".into());
                        cx.notify();
                    });
                }
            })
            .detach()
        });
    }
    let mut out = vec![
        Scene { name: "settings", run: |_, cx| open_at(Page::Pc, cx), settle_ms: 900 },
        Scene {
            name: "settings-housekeep",
            run: |_, cx| {
                views(cx).settings.update(cx, |s, _| s.demo_hk());
                open_at(Page::Pc, cx)
            },
            settle_ms: 900,
        },
        Scene { name: "settings-sources", run: |_, cx| sources(false, cx), settle_ms: 2200 },
        // 下まで送り、ロット番号の合わせ方を開いた所
        Scene { name: "settings-sources-lot", run: |_, cx| sources(true, cx), settle_ms: 2200 },
        Scene { name: "fleet", run: |_, cx| open_at(Page::Fleet, cx), settle_ms: 900 },
        // 使用を止める欄・見出しで並べ替えた所
        Scene {
            name: "fleet-stop",
            run: |_, cx| {
                open_at(Page::Fleet, cx);
                views(cx).settings.update(cx, |s, cx| s.demo_stop("検査PC-01@ito", cx));
            },
            settle_ms: 900,
        },
        // 開発者をまだ決めていないので、禁止できない所
        Scene {
            name: "fleet-stop-nobody",
            run: |_, cx| {
                open_at(Page::Fleet, cx);
                views(cx).settings.update(cx, |s, cx| s.demo_stop("検査PC-01@ito", cx));
                views(cx).settings.update(cx, |s, _| s.stop.iter_mut().for_each(|x| x.nobody = true));
            },
            settle_ms: 900,
        },
        Scene {
            name: "fleet-sorted",
            run: |_, cx| {
                crate::prefs::set_pref(cx, "dt.sort.fleet", Some(("time", true)));
                open_at(Page::Fleet, cx)
            },
            settle_ms: 900,
        },
        Scene { name: "release", run: |_, cx| open_at(Page::Release, cx), settle_ms: 1200 },
        // ZIP を置いている所・置いた後・まだたどっている所・届かない所
        Scene { name: "release-place", run: |_, cx| release::demo("place", cx), settle_ms: 1400 },
        Scene { name: "release-placed", run: |_, cx| release::demo("placed", cx), settle_ms: 1400 },
        Scene { name: "release-switch", run: |_, cx| release::demo("switch", cx), settle_ms: 1400 },
        Scene { name: "release-switched", run: |_, cx| release::demo("switched", cx), settle_ms: 1400 },
        Scene { name: "release-wait", run: |_, cx| release::demo("wait", cx), settle_ms: 1400 },
        Scene { name: "release-lost", run: |_, cx| release::demo("lost", cx), settle_ms: 1400 },
        Scene { name: "settings-history", run: |_, cx| open_at(Page::History, cx), settle_ms: 900 },
        Scene { name: "settings-roles", run: |_, cx| open_at(Page::Roles, cx), settle_ms: 1200 },
        // 共有の名簿が消え、この PC の写しで決めている
        Scene {
            name: "settings-roles-lost",
            run: |_, cx| {
                open_at(Page::Roles, cx);
                views(cx).settings.update(cx, |_, cx| {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(600)).await;
                        let _ = this.update(cx, |me: &mut SettingsWindow, cx| {
                            me.roles = Some(Ok(serde_json::json!({"developers": ["yamada", "suzuki"], "shared": true, "copy": true, "lost": true,
                                "users": [], "me": {"login": "yamada", "developer": true}, "setBy": "yamada", "setAt": "2026-12-01T09:00:00"})));
                            cx.notify();
                        });
                    })
                    .detach()
                });
            },
            settle_ms: 1200,
        },
    ];
    out.extend(convs::scenes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_like_the_old_page() {
        assert_eq!(ago(Some(30)), "いま");
        assert_eq!(ago(Some(3 * 3600)), "3 時間前");
        assert_eq!(ago(Some(2 * 86400)), "2 日前");
        assert_eq!(hours(20), "1 分");
        assert_eq!(hours(7 * 3600 + 100), "7 時間");
        assert_eq!(hm(3725), "1:02");
    }
}
