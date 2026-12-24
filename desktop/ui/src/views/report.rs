//! 印刷・PDF の小窓: 選んだ画像を、ロットの基本情報と一緒に紙に並べ、印刷する・PDF にして保存する。
//!
//! 紙面は中身（dt_core::report。POST /api/report/layout・pdf・print）が組む。この窓は選び（用紙・向き・1 枚の画像の数・
//! 画像ごとの情報・題・書き込み・画像の並び）を本文にして送り、答えの紙面をそのまま縮めて見本に描く（sheet）。
//! 選びを変えるたびに見本を組み直す。
//!
//! 開く口は入口に依らない: `open_from(ロット, 画像, どこから, …)`。
//! 入口は画像一覧の 2 つ: 画像を選ぶと一覧の下に浮く選びの帯（選んだ画像。grid の select_bar）と、絞りの帯の右端の「⎙ 印刷」（表示中の画像すべて。grid の print_shown_button）。
//!
//! 置き方（左から右・上から下が使う順。段の番号の見出しで導く）: 左の欄 = ① 画像（並び・ページごとのまとまり・↑↓・外す）→
//! ② 紙（用紙・向き・1 枚の数・情報・題と書き込み）、下の帯 = ③ 出す、右 = 見本（何ページか・見方）、下 = 終わった・失敗の知らせと操作（閉じる・印刷・PDF に保存）。主の操作は 1 つだけ青で、
//! どの PC でも「PDF に保存」（PC によって替えない）。印刷は 2 番手（できない PC では灰にし、できない訳を字で添える）。
//! 印刷できるかは、開いたときに 1 度だけ中身に尋ねる（Windows 以外の中身は 501 を返す）。

mod sheet;
mod side;

pub use sheet::Zoom;

use crate::api::{api, json_of};
use crate::model::{model, Item};
use crate::prefs::{pref, set_pref};
use crate::save::{save_file_then, SaveResult};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::{views, Overlay, Scene};
use crate::widgets::{btn, btn_link, btn_off, btn_primary, close_x, dialog_frame, flag, seg, seg_btn, Squeeze, Tone};
use gpui::prelude::*;
use gpui::{div, px, rgb, rgba, AnyElement, App, Context, Entity, Image, ScrollHandle, SharedString, Subscription, Task, Window};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// 1 枚に並べる画像の数の選び（中身の上限は 24）。
pub const PER_PAGE: [usize; 8] = [1, 2, 4, 6, 8, 12, 16, 24];
/// 選びを変えてから見本を組み直すまで（字を打っている間に何度も組まない）
const SETTLE: Duration = Duration::from_millis(150);
/// 1 枚まとめに載せる代表画像の数の選び（中身の上限は 8）
pub const REPS: [usize; 4] = [2, 4, 6, 8];

/// 紙に並べる画像 1 枚（画像の種類 g・塊 cab・名前）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub g: String,
    pub cab: String,
    pub name: String,
}

impl Pick {
    pub fn new(g: impl Into<String>, cab: impl Into<String>, name: impl Into<String>) -> Pick {
        Pick { g: g.into(), cab: cab.into(), name: name.into() }
    }
    /// cab/name（一覧の札の字）
    pub fn key(&self) -> String {
        format!("{}/{}", self.cab, self.name)
    }
    pub fn json(&self) -> Value {
        json!({"g": self.g, "cab": self.cab, "name": self.name})
    }
}

impl From<&Item> for Pick {
    fn from(it: &Item) -> Pick {
        Pick::new(&it.g, &it.cab, &it.name)
    }
}

/// 用紙。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperSize {
    A4,
    A3,
}

impl PaperSize {
    fn name(self) -> &'static str {
        match self {
            PaperSize::A4 => "A4",
            PaperSize::A3 => "A3",
        }
    }
}

/// 画像の絵（見本・並びの札）の読み具合。
#[derive(Clone)]
pub(crate) enum Shot {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

enum Fetch {
    Loading(#[allow(dead_code)] Task<()>),
    Ready(Arc<Image>),
    Failed,
}

/// 終わった・失敗の知らせ（下の帯）。
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// 作っている（PDF を作る・保存先を選ぶ・印刷の小窓）
    Busy(String),
    /// 済んだ（PDF なら保存した場所）
    Done(String, Option<PathBuf>),
    /// やめた（保存先・印刷先の小窓でやめた）
    Cancelled(String),
    Failed(String),
}

/// 印刷・PDF の小窓。
pub struct ReportWindow {
    pub open: bool,
    lot: String,
    lot_name: String,
    /// どこから渡された画像か（「選んだ画像」「表示中の画像」。見出しに出す）
    from: SharedString,
    picks: Vec<Pick>,
    /// 渡されたときの並び（「はじめの並びに戻す」）
    first: Vec<Pick>,
    paper: PaperSize,
    landscape: bool,
    per_page: usize,
    info: bool,
    /// 1 枚まとめ（MAP・件数・候補・代表画像を 1 枚に）。false なら画像を並べる
    summary: bool,
    /// 1 枚まとめの代表画像: 自動で選ぶか（false なら渡された画像）・枚数
    auto: bool,
    reps: usize,
    title: Entity<InputState>,
    note: Entity<TextareaState>,
    doc: Option<sheet::Doc>,
    doc_err: Option<String>,
    /// 見本を組み直している
    making: bool,
    _layout: Task<()>,
    pics: HashMap<String, Fetch>,
    /// この PC で印刷できるか（None: まだ尋ねている）
    pub can_print: Option<bool>,
    outcome: Option<Outcome>,
    zoom: Zoom,
    area_w: Rc<Cell<f32>>,
    area_h: Rc<Cell<f32>>,
    scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

impl ReportWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("空なら自動で付けます"));
        let note = cx.new(|cx| TextareaState::new(window, cx).placeholder("例: 夜勤で見つかった傷（4 行まで）"));
        let on_input = |me: &mut ReportWindow, e: &InputEvent, cx: &mut Context<ReportWindow>| {
            if matches!(e, InputEvent::Change) {
                me.relayout(cx);
            }
        };
        let subs = vec![
            cx.subscribe(&title, move |me, _, e: &InputEvent, cx| on_input(me, e, cx)),
            cx.subscribe(&note, move |me, _, e: &InputEvent, cx| on_input(me, e, cx)),
        ];
        ReportWindow {
            open: false,
            lot: String::new(),
            lot_name: String::new(),
            from: SharedString::default(),
            picks: vec![],
            first: vec![],
            paper: PaperSize::A4,
            landscape: false,
            per_page: 4,
            info: true,
            summary: false,
            auto: true,
            reps: 4,
            title,
            note,
            doc: None,
            doc_err: None,
            making: false,
            _layout: Task::ready(()),
            pics: HashMap::new(),
            can_print: None,
            outcome: None,
            zoom: Zoom::Page,
            area_w: Rc::new(Cell::new(0.0)),
            area_h: Rc::new(Cell::new(0.0)),
            scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            _subs: subs,
        }
    }

    /// 画像を渡して開く（from: どこから渡したか。見出しに「選んだ画像」などと出す。空なら出さない）。
    pub fn show(&mut self, lot: &str, images: Vec<Pick>, from: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if lot != self.lot {
            // ほかのロット: 題・書き込みは前のロットの物なので空にする。絵の覚えも捨てる
            self.title.update(cx, |s, cx| s.set_value("", window, cx));
            self.note.update(cx, |s, cx| s.set_value("", window, cx));
            self.pics.clear();
        }
        self.lot = lot.to_string();
        // 見出し・PDF の名前のロットは、紙と同じロットNo（無ければフォルダの名前）
        let opened = model(cx).read(cx).lot.as_ref().is_some_and(|l| l.path == lot);
        self.lot_name = opened
            .then(|| crate::views::calc::open_lot_no(cx))
            .flatten()
            .or_else(|| model(cx).read(cx).lot.as_ref().filter(|l| l.path == lot).map(|l| l.name.clone()))
            .unwrap_or_else(|| lot.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(lot).to_string());
        self.from = from;
        self.first = images.clone();
        self.picks = images;
        self.summary = false;
        self.auto = true;
        self.reps = pref::<usize>(cx, "reportReps").filter(|n| REPS.contains(n)).unwrap_or(4);
        // 紙の選びはこの PC で前に選んだ物（思い出させない）。1 枚に並べる数は、渡した枚数より多くしない
        self.paper = match pref::<String>(cx, "reportPaper").as_deref() {
            Some("A3") => PaperSize::A3,
            _ => PaperSize::A4,
        };
        self.landscape = pref::<bool>(cx, "reportLandscape").unwrap_or(false);
        self.info = pref::<bool>(cx, "reportInfo").unwrap_or(true);
        let per = pref::<usize>(cx, "reportPerPage").unwrap_or(4);
        self.per_page = fit_per_page(per, self.picks.len());
        self.zoom = Zoom::Page;
        self.doc = None;
        self.doc_err = None;
        self.outcome = None;
        self.open = true;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.probe_print(cx);
        self.relayout(cx);
    }

    // ---------------------------------------------------------------- 選び
    /// 作る物を替える（true: 1 枚まとめ・false: 画像を並べる）。
    pub fn set_summary(&mut self, on: bool, cx: &mut Context<Self>) {
        self.summary = on;
        self.doc = None;
        self.relayout(cx);
    }
    fn set_auto(&mut self, on: bool, cx: &mut Context<Self>) {
        self.auto = on;
        self.relayout(cx);
    }
    fn set_reps(&mut self, n: usize, cx: &mut Context<Self>) {
        self.reps = n;
        set_pref(cx, "reportReps", n);
        self.relayout(cx);
    }
    /// 紙に出す物が無い（1 枚まとめは、画像が無くても MAP と件数を出せる）。
    fn nothing(&self) -> bool {
        self.picks.is_empty() && !self.summary
    }
    fn set_paper(&mut self, p: PaperSize, cx: &mut Context<Self>) {
        self.paper = p;
        set_pref(cx, "reportPaper", p.name());
        self.relayout(cx);
    }
    fn set_landscape(&mut self, on: bool, cx: &mut Context<Self>) {
        self.landscape = on;
        set_pref(cx, "reportLandscape", on);
        self.relayout(cx);
    }
    fn set_per_page(&mut self, n: usize, cx: &mut Context<Self>) {
        self.per_page = n;
        set_pref(cx, "reportPerPage", n);
        self.relayout(cx);
    }
    fn set_info(&mut self, on: bool, cx: &mut Context<Self>) {
        self.info = on;
        set_pref(cx, "reportInfo", on);
        self.relayout(cx);
    }
    fn set_zoom(&mut self, z: Zoom, cx: &mut Context<Self>) {
        self.zoom = z;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }
    /// 並びの i 番目を d だけ動かす（-1: 前へ・1: 後へ）。
    fn shift(&mut self, i: usize, d: isize, cx: &mut Context<Self>) {
        let j = i as isize + d;
        if j < 0 || j as usize >= self.picks.len() {
            return;
        }
        self.picks.swap(i, j as usize);
        self.relayout(cx);
    }
    fn remove(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.picks.len() {
            self.picks.remove(i);
            self.relayout(cx);
        }
    }
    fn reset_order(&mut self, cx: &mut Context<Self>) {
        self.picks = self.first.clone();
        self.relayout(cx);
    }

    /// ページの数（見本が来る前も、並べる枚数から数える。中身と同じ数え方）。
    pub fn pages(&self) -> usize {
        if self.summary {
            return 1;
        }
        sheet::pages_of(self.picks.len(), self.per_page)
    }

    /// 問い合わせの本文（layout・pdf・print で同じ）。
    fn body(&self, cx: &App) -> Value {
        // 1 枚まとめ: 代表画像を自動で選ぶときは画像を渡さない。転写・ピッチは、いま画面で見ている条件で数える
        let take = if !self.summary {
            self.picks.len()
        } else if self.auto {
            0
        } else {
            self.reps
        };
        let v = views(cx);
        let mut b = json!({
            "lot": self.lot,
            "g": model(cx).read(cx).group.clone().unwrap_or_else(|| "img".into()),
            "images": self.picks.iter().take(take).map(Pick::json).collect::<Vec<_>>(),
            "paper": self.paper.name(),
            "landscape": self.landscape,
            "per_page": if self.summary { self.reps } else { self.per_page },
            "info": self.info,
            "title": self.title.read(cx).value().trim(),
            "note": self.note.read(cx).value().trim_end(),
            "hwnd": 0,
        });
        if self.summary {
            b["summary"] = json!(true);
            b["pitch"] = json!(v.pitch.read(cx).conditions(cx));
            b["pairs"] = json!(v.pairs.read(cx).conditions(cx));
        }
        b
    }

    /// 保存する PDF の名前（ロットの名前と題。ファイル名に使えない字は _）。
    pub fn file_name(&self, cx: &App) -> String {
        let t = self.title.read(cx).value().trim().to_string();
        let t = match t {
            t if !t.is_empty() => t,
            _ if self.summary => "ロットの1枚まとめ".into(),
            _ => format!("欠陥画像{}枚", self.picks.len()),
        };
        let raw = if self.lot_name.is_empty() { t } else { format!("{}_{t}", self.lot_name) };
        format!("{}.pdf", safe_name(&raw))
    }

    // ---------------------------------------------------------------- 見本を組む
    fn relayout(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.outcome, Some(Outcome::Busy(_))) {
            // 選びを変えた: 前の「保存しました」は今の見本の物ではない
            self.outcome = None;
        }
        if self.nothing() {
            self.doc = None;
            self.doc_err = None;
            self.making = false;
            self._layout = Task::ready(());
            cx.notify();
            return;
        }
        self.making = true;
        let (a, body) = (api(cx), self.body(cx));
        self._layout = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let r = cx.background_executor().spawn(async move { a.call_json("POST", "/api/report/layout", "", Some(&body)) }).await;
            let _ = this.update(cx, |me, cx| {
                me.making = false;
                match r.and_then(|v| serde_json::from_value::<sheet::Doc>(v).map_err(|e| format!("見本を読めません: {e}"))) {
                    Ok(d) => {
                        me.doc = Some(d);
                        me.doc_err = None;
                    }
                    Err(e) => me.doc_err = Some(e),
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    /// 画像の絵（無ければ読み始める）。full: 原寸（/img）。原寸が来るまでは縮小画像を出す。
    fn picture(&mut self, r: &sheet::ImgRef, full: bool, cx: &mut Context<Self>) -> Shot {
        let p = Pick::new(&r.g, &r.cab, &r.name);
        if full {
            if let Shot::Ready(img) = self.fetch(&p, true, cx) {
                return Shot::Ready(img);
            }
        }
        self.fetch(&p, false, cx)
    }

    fn fetch(&mut self, p: &Pick, full: bool, cx: &mut Context<Self>) -> Shot {
        let k = format!("{}|{}|{}|{}", if full { "img" } else { "thumb" }, p.g, p.cab, p.name);
        match self.pics.get(&k) {
            Some(Fetch::Ready(i)) => return Shot::Ready(i.clone()),
            Some(Fetch::Loading(_)) => return Shot::Loading,
            Some(Fetch::Failed) => return Shot::Failed,
            None => {}
        }
        let q = crate::api::q(&[("lot", &self.lot), ("g", &p.g), ("cab", &p.cab), ("name", &p.name)]);
        let t = api(cx).image(cx, if full { "/img" } else { "/thumb" }, q);
        let k2 = k.clone();
        let task = cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                // ほかのロットを開いて覚えを捨てていたら、入れない
                if let Some(slot) = me.pics.get_mut(&k2) {
                    *slot = r.map(Fetch::Ready).unwrap_or(Fetch::Failed);
                    cx.notify();
                }
            });
        });
        self.pics.insert(k, Fetch::Loading(task));
        Shot::Loading
    }

    // ---------------------------------------------------------------- 出す
    /// 印刷できるか中身に尋ねる（中身の無い本文で。Windows の中身は本文を読めず 400、ほかは 501）。
    fn probe_print(&mut self, cx: &mut Context<Self>) {
        if self.can_print.is_some() {
            return;
        }
        let a = api(cx);
        let t = cx.background_spawn(async move { a.0.call("POST", "/api/report/print", "", b"{}") });
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.can_print.is_none() {
                    me.can_print = Some(r.status != 501);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn busy(&self) -> bool {
        matches!(self.outcome, Some(Outcome::Busy(_)))
    }

    fn save_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.nothing() {
            return;
        }
        self.outcome = Some(Outcome::Busy("PDF を作っています…".into()));
        let (a, body, name, pages) = (api(cx), self.body(cx), self.file_name(cx), self.pages());
        let t = cx.background_spawn(async move { a.0.call("POST", "/api/report/pdf", "", &serde_json::to_vec(&body).unwrap_or_default()) });
        cx.spawn_in(window, async move |this, cx| {
            let r = t.await;
            let _ = this.update_in(cx, |me, window, cx| {
                if r.status >= 400 {
                    me.outcome = Some(Outcome::Failed(format!("PDF を作れません: {}", json_of(r).err().unwrap_or_default())));
                    cx.notify();
                    return;
                }
                me.outcome = Some(Outcome::Busy("保存先を選んでください…".into()));
                cx.notify();
                let this = cx.entity().downgrade();
                save_file_then(&name, r.body, window, cx, move |res, _, cx| {
                    let _ = this.update(cx, |me, cx| me.saved(res, pages, cx));
                });
            });
        })
        .detach();
        cx.notify();
    }

    /// 保存の結果を知らせに出す。
    pub fn saved(&mut self, r: SaveResult, pages: usize, cx: &mut Context<Self>) {
        self.outcome = Some(match r {
            SaveResult::Saved(p) => Outcome::Done(format!("PDF に保存しました（{pages} ページ）"), Some(p)),
            SaveResult::Cancelled => Outcome::Cancelled("保存をやめました（PDF は作っていません）".into()),
            SaveResult::Failed(e) => Outcome::Failed(e),
        });
        cx.notify();
    }

    fn print(&mut self, cx: &mut Context<Self>) {
        if self.busy() || self.nothing() || self.can_print != Some(true) {
            return;
        }
        self.outcome = Some(Outcome::Busy("印刷の小窓で、印刷先を選んでください…".into()));
        let (a, body) = (api(cx), self.body(cx));
        let t =
            cx.background_spawn(async move { a.0.call("POST", "/api/report/print", "", &serde_json::to_vec(&body).unwrap_or_default()) });
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let no_print = r.status == 501;
                me.outcome = Some(match json_of(r) {
                    _ if no_print => {
                        me.can_print = Some(false);
                        Outcome::Failed(dt_core::report::NO_PRINT.into())
                    }
                    Ok(v) if v["ok"] == true => Outcome::Done(
                        format!("印刷しました（{} ページ・{}）", v["pages"].as_u64().unwrap_or(0), v["printer"].as_str().unwrap_or("")),
                        None,
                    ),
                    Ok(_) => Outcome::Cancelled("印刷をやめました".into()),
                    Err(e) => Outcome::Failed(format!("印刷できません: {e}")),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // ---------------------------------------------------------------- 描く
    /// 見本（右）: 見出し（何ページか・見方）と、ページの並び。
    fn preview(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.pages();
        let orient = if self.landscape { "横" } else { "縦" };
        let zb = |id: &'static str, t: &'static str, z: Zoom, me: &Self, cx: &mut Context<Self>| {
            seg_btn(id, t, me.zoom == z).on_click(cx.listener(move |me, _, _, cx| me.set_zoom(z, cx)))
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .px(u(16.))
            .py(u(8.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(div().font_weight(gpui::FontWeight::BOLD).child("見本"))
            .child(
                div()
                    .id("rpPages")
                    .flex_none()
                    .px(u(8.))
                    .rounded(u(10.))
                    .bg(rgb(pal::ACCBG))
                    .text_color(rgb(pal::ACC))
                    .font_weight(gpui::FontWeight::BOLD)
                    .line_height(u(20.))
                    .whitespace_nowrap()
                    .child(format!("全 {n} ページ")),
            )
            .child(div().squeeze_text().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(if self.summary {
                format!("{} {orient}・MAP と件数と代表画像", self.paper.name())
            } else {
                format!("{} {orient}・1 枚に {} 画像・{} 枚", self.paper.name(), self.per_page, self.picks.len())
            }))
            .when(self.making, |d| d.child(div().keep().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("組み直しています…")))
            .child(div().flex_1())
            .child(div().keep().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("見方"))
            .child(seg().child(zb("rpZoomPage", "ページ全体", Zoom::Page, self, cx).border_l_0()).child(zb(
                "rpZoomWidth",
                "幅に合わせる",
                Zoom::Width,
                self,
                cx,
            )));
        let me = cx.entity_id();
        let (aw, ah) = (self.area_w.get(), self.area_h.get());
        let body: AnyElement = if self.nothing() {
            crate::widgets::empty("画像がありません。画像一覧で画像を選んでから、もう一度開いてください").into_any_element()
        } else if let (Some(e), None) = (&self.doc_err, &self.doc) {
            crate::widgets::empty(format!("見本を作れません: {e}")).text_color(rgb(pal::NG)).into_any_element()
        } else if let Some(doc) = self.doc.clone() {
            let (gutter, bar) = crate::widgets::vbar_auto(&self.scroll);
            let s = sheet::scale(doc.paper.w, doc.paper.h, aw - f32::from(gutter), ah, self.zoom);
            let pages: Vec<AnyElement> = (0..doc.pages.len()).map(|i| self.render_page(&doc, i, s, cx)).collect();
            let wrap = self.zoom == Zoom::Page;
            div()
                .relative()
                .size_full()
                .child(
                    div().id("rpScroll").track_scroll(&self.scroll).size_full().overflow_y_scroll().child(
                        div()
                            .flex()
                            .when(wrap, |d| d.flex_wrap().justify_center())
                            .when(!wrap, |d| d.flex_col().items_center())
                            .gap(px(sheet::GAP))
                            .p(px(sheet::PAD))
                            .pr(px(sheet::PAD) + gutter)
                            .children(pages),
                    ),
                )
                .children(bar)
                .into_any_element()
        } else {
            crate::widgets::empty("見本を作っています…").into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(head)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .bg(rgb(pal::BG))
                    .child(crate::widgets::measure(self.area_w.clone(), true, me))
                    .child(crate::widgets::measure(self.area_h.clone(), false, me))
                    .child(body),
            )
            .into_any_element()
    }

    /// 下の帯: 知らせ（左）と操作（右: 閉じる・印刷・PDF に保存）。
    fn footer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let empty = self.nothing();
        let busy = self.busy();
        let can = self.can_print == Some(true);
        let status: AnyElement = match &self.outcome {
            Some(o) => outcome_line(o, cx),
            None if self.can_print == Some(false) => div()
                .flex()
                .items_center()
                .gap(u(8.))
                .min_w_0()
                .child(flag("印刷できない PC", Tone::Plain))
                .child(
                    div()
                        .squeeze_text()
                        .text_color(rgb(pal::SUB))
                        .child("この PC では印刷できません。PDF に保存して、印刷できる PC で開いてください"),
                )
                .into_any_element(),
            None => div()
                .squeeze_text()
                .text_color(rgb(pal::SUB))
                .child(if self.summary {
                    "ロットの様子を 1 ページにまとめます".to_string()
                } else {
                    format!("{} 枚を {} ページに並べます", self.picks.len(), self.pages())
                })
                .into_any_element(),
        };
        // 主の操作は、どの PC でも「PDF に保存」（青・右端）。印刷は 2 番手（印刷できない PC では灰にし、訳を字で添える）
        let pdf_label = "PDF に保存…";
        let pdf = if empty || busy {
            btn_off("rpPdf", pdf_label)
        } else {
            btn_primary("rpPdf", pdf_label).on_click(cx.listener(|me, _, w, cx| me.save_pdf(w, cx)))
        };
        let print = if can && !empty && !busy {
            btn("rpPrint", "⎙ 印刷…").on_click(cx.listener(|me, _, _, cx| me.print(cx)))
        } else {
            btn_off("rpPrint", "⎙ 印刷…").when(self.can_print == Some(false), |d| d.tooltip(crate::widgets::tip(dt_core::report::NO_PRINT)))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .px(u(16.))
            .py(u(10.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::SURFACE_2))
            .child(side::step_head(3, "出す", ""))
            .child(div().flex().flex_1().min_w_0().items_center().child(status))
            .child(btn("rpClose", "閉じる").on_click(cx.listener(|me, _, w, cx| me.close(w, cx))))
            .child(print.min_w(u(96.)).justify_center())
            .child(pdf.min_w(u(120.)).justify_center())
            .into_any_element()
    }
}

/// 知らせの 1 行（札の字で種類が分かる。色だけで分けない）。
fn outcome_line(o: &Outcome, cx: &mut Context<ReportWindow>) -> AnyElement {
    let (tone, tag, text, path) = match o {
        Outcome::Busy(t) => (Tone::Info, "作業中", t.clone(), None),
        Outcome::Done(t, p) => (Tone::Ok, "済み", t.clone(), p.clone()),
        Outcome::Cancelled(t) => (Tone::Plain, "やめました", t.clone(), None),
        Outcome::Failed(t) => (Tone::Alert, "失敗", t.clone(), None),
    };
    let ink = if matches!(o, Outcome::Failed(_)) { pal::NG } else { pal::TXT };
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .min_w_0()
        .child(flag(tag, tone))
        .child(div().keep().text_color(rgb(ink)).when(path.is_none(), |d| d.squeeze_text()).child(text))
        .when_some(path, |d, p| {
            let p2 = p.clone();
            d.child(
                div().squeeze_text().font_family(mono_font()).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(p.display().to_string()),
            )
            .child(btn_link("rpReveal", "フォルダを開く").keep().on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&p2))))
        })
        .into_any_element()
}

/// 1 枚に並べる数: 前に選んだ数を、渡した枚数より多くしない（選べる数のうち、枚数以上で最も小さい物。1 枚なら 1）。
pub fn fit_per_page(per: usize, n: usize) -> usize {
    let per = PER_PAGE.iter().copied().find(|&p| p >= per).unwrap_or(PER_PAGE[PER_PAGE.len() - 1]);
    if n == 0 || n >= per {
        return per;
    }
    PER_PAGE.iter().copied().find(|&p| p >= n).unwrap_or(per).min(per)
}

/// ファイル名に使えない字（\ / : * ? " < > | と制御の字）を _ にする。
pub fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() {
        "report".into()
    } else {
        t
    }
}

impl Overlay for ReportWindow {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self._layout = Task::ready(());
        cx.notify();
    }
}

impl Render for ReportWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let vs = window.viewport_size();
        let (vw, vh) = (f32::from(vs.width), f32::from(vs.height));
        let (w, h) = ((vw * 0.96).min(1440.), (vh * 0.94).min(960.));
        let n = self.picks.len();
        let sub = if self.summary {
            format!("{} の 1 枚まとめ", self.lot_name)
        } else if self.from.is_empty() {
            format!("{} の {n} 枚", self.lot_name)
        } else {
            format!("{} の{}（{n} 枚）", self.lot_name, self.from)
        };
        let side = self.side(cx);
        let preview = self.preview(cx);
        let footer = self.footer(cx);
        let body =
            div().flex().flex_col().flex_1().min_h_0().child(div().flex().flex_1().min_h_0().child(side).child(preview)).child(footer);
        let card = dialog_frame("印刷・PDF", sub, vec![], close_x("rpX").on_click(cx.listener(|me, _, w, cx| me.close(w, cx))), body)
            .id("rpWin")
            .w(u(w))
            .h(u(h))
            .occlude();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("rpModal")
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0f192873))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|me, _, w, cx| me.close(w, cx))),
            )
            .child(card)
            .into_any_element()
    }
}

// ================================================================ 外から開く口

/// 画像を渡して印刷・PDF の小窓を開く（入口に依らない。lot: ロットの場所・images: 紙に並べる順）。from: どこから渡したか（「選んだ画像」「表示中の画像」など。見出しに出す）。
pub fn open_from(lot: &str, images: Vec<Pick>, from: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let from = from.into();
    let r = views(cx).report.clone();
    r.update(cx, |r, cx| r.show(lot, images, from, window, cx));
}

/// 開いているロットの 1 枚まとめを開く。画像は渡しておく（「画像を並べる」に替えても、選んだ・表示中の画像が並ぶ）。
pub fn open_summary(window: &mut Window, cx: &mut App) {
    let Some(lot) = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone()) else { return };
    let (its, sel) = views(cx).grid.read(cx).report_targets(cx);
    let picks: Vec<Pick> = {
        let items = &model(cx).read(cx).items;
        its.iter().filter_map(|&i| items.get(i)).map(Pick::from).collect()
    };
    open_from(&lot, picks, if sel { "選んだ画像" } else { "表示中の画像" }, window, cx);
    views(cx).report.update(cx, |r, cx| r.set_summary(true, cx));
}

/// 開いているロットの画像を渡して開く（Ctrl+P。選んだ画像があればそれ、無ければ画像一覧に見えている画像。どの入口とも同じ数え方）。
/// ロットを開いていない・渡す画像が無い・小窓が開いているときは何もしない。
pub fn open_for_lot(window: &mut Window, cx: &mut App) {
    if views(cx).report.read(cx).open {
        return;
    }
    let Some(lot) = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone()) else { return };
    let (its, sel) = views(cx).grid.read(cx).report_targets(cx);
    let picks: Vec<Pick> = {
        let items = &model(cx).read(cx).items;
        its.iter().filter_map(|&i| items.get(i)).map(Pick::from).collect()
    };
    if picks.is_empty() {
        return;
    }
    open_from(&lot, picks, if sel { "選んだ画像" } else { "表示中の画像" }, window, cx);
}

// ================================================================ 撮影の場面
/// 試験のロットの初めの n 枚を、紙の選び（用紙・向き・1 枚の数）と印刷できるかを決めて開く。
fn open_scene(n: usize, paper: &str, landscape: bool, per: usize, can_print: bool, window: &mut Window, cx: &mut App) {
    set_pref(cx, "reportPaper", paper);
    set_pref(cx, "reportLandscape", landscape);
    set_pref(cx, "reportPerPage", per);
    let (lot, picks) = {
        let m = model(cx).read(cx);
        let lot = m.lot.as_ref().map(|l| l.path.clone()).unwrap_or_default();
        (lot, m.items.iter().filter(|it| m.shown(it)).take(n).map(Pick::from).collect::<Vec<_>>())
    };
    views(cx).report.update(cx, |r, _| r.can_print = Some(can_print));
    open_from(&lot, picks, "選んだ画像", window, cx);
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene { name: "report-a4-4", run: |w, cx| open_scene(4, "A4", false, 4, true, w, cx), settle_ms: 1500 },
        Scene { name: "report-one", run: |w, cx| open_scene(1, "A4", false, 4, true, w, cx), settle_ms: 1500 },
        Scene { name: "report-a3-8", run: |w, cx| open_scene(8, "A3", true, 8, true, w, cx), settle_ms: 1800 },
        Scene {
            name: "report-done",
            run: |w, cx| {
                open_scene(4, "A4", false, 4, true, w, cx);
                let r = views(cx).report.clone();
                r.update(cx, |r, cx| {
                    let p = std::env::temp_dir().join(r.file_name(cx));
                    let pages = r.pages();
                    r.saved(SaveResult::Saved(p), pages, cx);
                });
            },
            settle_ms: 1500,
        },
        // 複数ページ（12 枚を 1 枚に 4 つ → 3 ページ。見本は横に並べて折り返し、並びはページごとに見出し）
        Scene { name: "report-pages", run: |w, cx| open_scene(12, "A4", false, 4, true, w, cx), settle_ms: 2000 },
        // 1 枚まとめ（縦・横）
        Scene {
            name: "report-summary",
            run: |w, cx| {
                open_scene(4, "A4", false, 4, true, w, cx);
                views(cx).report.update(cx, |r, cx| r.set_summary(true, cx));
            },
            settle_ms: 2500,
        },
        Scene {
            name: "report-summary-wide",
            run: |w, cx| {
                open_scene(4, "A4", true, 4, true, w, cx);
                views(cx).report.update(cx, |r, cx| r.set_summary(true, cx));
            },
            settle_ms: 2500,
        },
        Scene { name: "report-noprint", run: |w, cx| open_scene(4, "A4", false, 4, false, w, cx), settle_ms: 1500 },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_page_follows_the_count() {
        assert_eq!(fit_per_page(4, 1), 1, "1 枚なら 1 枚に 1 つ");
        assert_eq!(fit_per_page(4, 3), 4, "3 枚は 4 の升目");
        assert_eq!(fit_per_page(8, 5), 6);
        assert_eq!(fit_per_page(4, 9), 4, "多ければ前に選んだ数のまま");
        assert_eq!(fit_per_page(5, 20), 6, "選べない数は次に大きい選び");
        assert_eq!(fit_per_page(99, 100), 24);
        assert_eq!(fit_per_page(4, 0), 4);
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_name("2026_10_25_22_03_53_傷/穴?"), "2026_10_25_22_03_53_傷_穴_");
        assert_eq!(safe_name(" ... "), "report");
        assert_eq!(safe_name("a<b>c:d"), "a_b_c_d");
    }

    #[test]
    fn picks_come_from_items() {
        let it = Item { g: "img".into(), cab: "0001".into(), name: "3.bmp".into(), rank: 0 };
        let p = Pick::from(&it);
        assert_eq!(p.key(), "0001/3.bmp");
        assert_eq!(p.json(), json!({"g": "img", "cab": "0001", "name": "3.bmp"}));
    }
}
