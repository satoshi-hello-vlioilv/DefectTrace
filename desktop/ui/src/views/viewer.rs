//! 拡大の窓（計測つき）（版 4.14 の app.js の viewer と measure-view.js）。
//!
//! 画面いっぱいに重ねて出す: 上の帯（名前・全体／1x／2x／4x・前・次・閉じる）・計測の帯・（開いていれば）物差しを合わせる欄・
//! 画像（全体表示か拡大。ホイールで拡大・ダブルクリックで全体⇔2x）・右の欄（計測の一覧・画像の項目・ロットの項目）。
//! 開くのは画像一覧のダブルクリックと Enter（shell の OpenViewer）、閉じるのは × と Esc（shell の CloseTop → close_top）。
//!
//! 計測の形は 2 回の案出しと別のエージェントの採点で H に決めた（program/tools/proposals/2026-11-02-measure*）:
//! 画像の上は線（枠）と端の印・番号だけで、欠陥を覆わない。モード無し: ドラッグ＝線・Shift＋ドラッグ＝枠・右クリック＝最後の 1 つを消す。
//! 画像を送ったら計測は消す（別の画像の線を残さない）。

mod measure;

use crate::api::{api, q};
use crate::model::{model, Item, ModelEvent};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::{info, Scene};
use crate::widgets::{btn, btn_primary, hint, tip, DragEnd};
use gpui::prelude::*;
use gpui::{
    canvas, div, point, px, quad, rgb, size, AnyElement, App, BorderStyle, Bounds, ClickEvent, Context, Corners, CursorStyle, Entity,
    FontWeight, Hsla, Image, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, RenderImage,
    ScrollEvent, ScrollHandle, SharedString, Subscription, Task, TextRun, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use measure::{Mark, Scale, MAX, MIN_SPAN, NUM};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

/// 拡大の窓の色（暗い地。版 4.14 の style.css の #viewer・.vbar・.mbar2・.mcal・#mSvg）。
mod dark {
    pub const BG: u32 = 0x111317;
    pub const BTN: u32 = 0x2c3a4f;
    pub const MBAR: u32 = 0x18212e;
    pub const BOX: u32 = 0x223044;
    pub const TXT: u32 = 0xe2e6ec;
    pub const HELP: u32 = 0xc9d2de;
    /// 計測の線・読みの色（黄）
    pub const MARK: u32 = 0xffd23f;
    /// 線の下の縁取り（暗い）
    pub const UNDER: u32 = 0x111111;
    pub const LIGHT: u32 = 0xe8edf4;
    pub const LIGHT_INK: u32 = 0x14202e;
}

/// 拡大の段（ホイールで 1 段ずつ）。
const STEPS: [f32; 6] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0];
/// 前後の画像を先に読んでおく数の上限（覚えておく画像）。
const KEEP: usize = 30;
/// これより短いドラッグは押しただけ（ダブルクリックの拡大などに任せる）。
const CLICK_PX: f32 = 4.0;
/// くっきりした絵の辺の上限（画面の画素。これより大きく拡大したら元の絵を補間で描く）
const SHARP_MAX: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// 全体（窓に収める）
    Fit,
    /// 原寸の何倍か
    X(f32),
}

/// 画像の上の絵の範囲（窓の座標）と、原寸の 1 画素が何 px か。計測の位置を原寸へ直すのに使う。
#[derive(Clone, Copy, Debug, Default)]
struct Pic {
    x: f32,
    y: f32,
    s: f32,
    nw: f32,
    nh: f32,
}

impl Pic {
    fn to_image(self, p: Point<Pixels>) -> (f32, f32) {
        let x = (f32::from(p.x) - self.x) / self.s;
        let y = (f32::from(p.y) - self.y) / self.s;
        (x.clamp(0.0, self.nw), y.clamp(0.0, self.nh))
    }
    fn to_screen(self, p: (f32, f32)) -> Point<Pixels> {
        point(px(self.x + p.0 * self.s), px(self.y + p.1 * self.s))
    }
}

/// ドラッグ中の計測（押した所の窓の座標も覚え、短すぎるドラッグを捨てる）。
struct Drag {
    mark: Mark,
    at: Point<Pixels>,
}

/// 物差しを合わせる欄。
enum Cal {
    /// まだ測っていない（先に測るよう伝える）
    NeedMark,
    /// 最後の計測の実際の長さを入れる
    Form { w: Entity<InputState>, l: Entity<InputState>, _subs: Vec<Subscription> },
}

/// 拡大の窓（計測つき）
pub struct Viewer {
    pub open: bool,
    zoom: Zoom,
    /// いま出している画像の鍵（g/cab/name）と画像
    shown: Option<(String, Arc<Image>)>,
    /// 読んだ画像（前後を先に読む。古い物から捨てる）
    cache: VecDeque<(String, Arc<Image>)>,
    loading: Vec<(String, Task<()>)>,
    scroll: ScrollHandle,
    pic: Rc<Cell<Option<Pic>>>,
    /// 画素をくっきり見せる絵（いまの画像を、描く大きさ〈画面の画素〉へ最近傍で引き伸ばした物。版 4.14 の image-rendering: pixelated）
    sharp: Option<(String, (u32, u32), Arc<RenderImage>)>,
    // ---- 計測
    marks: Vec<Mark>,
    drag: Option<Drag>,
    /// 計測を付けた画像（送ったら消す）
    mark_key: String,
    scale: Option<Scale>,
    /// 物差しを読んだ鍵（ロット・まとまり・設備）
    scale_key: String,
    scale_task: Option<Task<()>>,
    cal: Option<Cal>,
    note: Entity<crate::marks::NoteBox>,
}

impl Viewer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&model(cx), |me, _, e: &ModelEvent, cx| {
            if me.open && matches!(e, ModelEvent::Selected | ModelEvent::ImgInfo | ModelEvent::LotInfo | ModelEvent::LinkReady) {
                cx.notify();
            }
            if matches!(e, ModelEvent::LotOpened) {
                me.cache.clear();
                me.loading.clear();
                me.shown = None;
                me.scale_key.clear();
            }
        })
        .detach();
        Viewer {
            open: false,
            zoom: Zoom::Fit,
            shown: None,
            cache: VecDeque::new(),
            loading: vec![],
            scroll: ScrollHandle::new(),
            pic: Rc::new(Cell::new(None)),
            sharp: None,
            marks: vec![],
            drag: None,
            mark_key: String::new(),
            scale: None,
            scale_key: String::new(),
            scale_task: None,
            cal: None,
            note: cx.new(|cx| crate::marks::NoteBox::new(window, cx)),
        }
    }

    /// 選んでいる画像を開く（画像一覧のダブルクリック・Enter）。
    pub fn show(&mut self, cx: &mut Context<Self>) {
        if model(cx).read(cx).current().is_some() {
            self.open = true;
            cx.notify();
        }
    }

    pub fn set_zoom(&mut self, z: Zoom, cx: &mut Context<Self>) {
        self.zoom = z;
        cx.notify();
    }

    /// ホイールの 1 段（上で拡大・下で縮小。いちばん小さい段の下は全体）。
    fn wheel(&mut self, up: bool, cx: &mut Context<Self>) {
        let i = match self.zoom {
            Zoom::Fit => -1,
            Zoom::X(z) => STEPS.iter().position(|s| *s == z).map(|i| i as i32).unwrap_or(0),
        };
        let i = if up { (i + 1).min(STEPS.len() as i32 - 1) } else { i - 1 };
        self.set_zoom(if i < 0 { Zoom::Fit } else { Zoom::X(STEPS[i as usize]) }, cx);
    }

    // ------------------------------------------------------------ 画像を読む
    fn cached(&self, key: &str) -> Option<Arc<Image>> {
        self.cache.iter().find(|(k, _)| k == key).map(|(_, i)| i.clone())
    }

    /// 画像を読む（読み終えたら覚え、いまの画像なら出す）。
    fn fetch(&mut self, it: &Item, lot: &str, cx: &mut Context<Self>) {
        let key = item_key(it);
        if self.cached(&key).is_some() || self.loading.iter().any(|(k, _)| *k == key) {
            return;
        }
        let t = api(cx).image(cx, "/img", it.query(lot));
        let k2 = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.loading.retain(|(k, _)| *k != k2);
                if let Ok(img) = r {
                    me.cache.push_back((k2, img));
                    while me.cache.len() > KEEP {
                        if let Some((_, old)) = me.cache.pop_front() {
                            gpui::ImageSource::from(old).remove_asset(cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        self.loading.push((key, task));
    }

    /// いまの画像を出し、前後を先に読む。送ったら計測を消し、物差しを読む。
    fn sync(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let (Some(lot), Some(c)) = (m.lot.clone(), m.cur) else { return };
        let it = m.items[c].clone();
        let near: Vec<Item> = [c.checked_sub(1), Some(c + 1)].into_iter().flatten().filter_map(|i| m.items.get(i).cloned()).collect();
        let key = item_key(&it);
        if key != self.mark_key {
            self.mark_key = key.clone();
            self.marks.clear();
            self.drag = None;
            self.cal = None;
        }
        self.fetch(&it, &lot.path, cx);
        for n in &near {
            self.fetch(n, &lot.path, cx);
        }
        if self.shown.as_ref().is_none_or(|(k, _)| *k != key) {
            if let Some(img) = self.cached(&key) {
                self.shown = Some((key, img));
            }
        }
        self.load_scale(&lot.path, &it.g, &lot.eq, false, cx);
    }

    fn load_scale(&mut self, lot: &str, g: &str, eq: &str, force: bool, cx: &mut Context<Self>) {
        let k = format!("{lot}|{g}|{eq}");
        if !force && self.scale_key == k {
            return;
        }
        self.scale_key = k.clone();
        let t = api(cx).get(cx, "/api/scale", q(&[("lot", lot), ("g", g), ("eq", eq)]));
        self.scale_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.scale_key == k {
                    me.scale = r.ok().and_then(|v| Scale::from_json(&v));
                    cx.notify();
                }
            });
        }));
    }

    fn reload_scale(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let (Some(lot), Some(it)) = (m.lot.clone(), m.current().cloned()) else { return };
        self.load_scale(&lot.path, &it.g, &lot.eq, true, cx);
    }

    // ------------------------------------------------------------ 計測の操作
    fn on_down(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.pic.get() else { return };
        let at = p.to_image(e.position);
        self.drag = Some(Drag { mark: Mark { a: at, b: at, rect: e.modifiers.shift }, at: e.position });
        cx.notify();
    }

    fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(d), Some(p)) = (self.drag.as_mut(), self.pic.get()) else { return };
        d.mark.b = p.to_image(e.position);
        d.mark.rect |= e.modifiers.shift;
        cx.notify();
    }

    fn on_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.drag.take() else { return };
        let moved = f32::from(e.position.x - d.at.x).hypot(f32::from(e.position.y - d.at.y));
        if moved >= CLICK_PX {
            self.marks.push(d.mark);
            if self.marks.len() > MAX {
                self.marks.remove(0);
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------ 物差しを合わせる
    fn toggle_cal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cal.is_some() {
            self.cal = None;
            cx.notify();
            return;
        }
        let Some(last) = self.marks.last().copied() else {
            self.cal = Some(Cal::NeedMark);
            cx.notify();
            return;
        };
        let s = self.scale.clone();
        let ph = |span: f32, mm: Option<f32>, short: &str| -> String {
            if span < MIN_SPAN {
                short.into()
            } else {
                mm.map(measure::f2).unwrap_or_else(|| "mm".into())
            }
        };
        let pw = ph(last.dx(), s.as_ref().map(|s| last.dx() * s.x), "幅が短すぎます");
        let pl = ph(last.dy(), s.as_ref().map(|s| last.dy() * s.y), "長さが短すぎます");
        let w = cx.new(|cx| InputState::new(window, cx).placeholder(pw));
        let l = cx.new(|cx| InputState::new(window, cx).placeholder(pl));
        let enter = |me: &mut Viewer, _: Entity<InputState>, e: &InputEvent, cx: &mut Context<Viewer>| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                me.submit_cal(cx);
            }
        };
        let subs = vec![cx.subscribe(&w, enter), cx.subscribe(&l, enter)];
        let first = if last.dx() >= MIN_SPAN { &w } else { &l };
        first.update(cx, |s, cx| s.focus(window, cx));
        self.cal = Some(Cal::Form { w, l, _subs: subs });
        cx.notify();
    }

    fn submit_cal(&mut self, cx: &mut Context<Self>) {
        let (Some(Cal::Form { w, l, .. }), Some(last)) = (&self.cal, self.marks.last().copied()) else { return };
        let num = |e: &Entity<InputState>| e.read(cx).value().trim().parse::<f32>().ok();
        let Some((x, y)) = measure::calibrate(&last, num(w), num(l), self.scale.as_ref()) else { return };
        self.post_scale(json!({"x": x, "y": y}), cx);
    }

    /// 物差しを書く（x が null なら推定に戻す）。
    fn post_scale(&mut self, mut body: Value, cx: &mut Context<Self>) {
        let Some(eq) = model(cx).read(cx).lot.as_ref().map(|l| l.eq.clone()) else { return };
        body["eq"] = json!(eq);
        let t = api(cx).send(cx, "POST", "/api/scale", body);
        self.cal = None;
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| match r {
                Ok(_) => me.reload_scale(cx),
                Err(e) => model(cx).update(cx, |m, cx| m.set_status(e, true, cx)),
            });
        })
        .detach();
        cx.notify();
    }
}

impl crate::views::Overlay for Viewer {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.marks.clear();
        self.drag = None;
        self.mark_key.clear();
        self.cal = None;
        cx.notify();
    }
}

/// 画像の鍵（まとまり・塊・名前）。
fn item_key(it: &Item) -> String {
    format!("{}/{}/{}", it.g, it.cab, it.name)
}

// ================================================================ 描く
/// 暗い帯の上のボタン。
fn dark_btn(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    btn(id, label).bg(rgb(dark::BTN)).border_color(rgb(pal::HEAD_LINE)).text_color(rgb(pal::PANE))
}

/// 計測の帯の上の明るい小さなボタン。
fn light_btn(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    btn(id, label)
        .px(u(8.))
        .py(u(1.))
        .text_size(u(fs::SM))
        .bg(rgb(dark::LIGHT))
        .border_color(rgb(dark::LIGHT))
        .text_color(rgb(dark::LIGHT_INK))
}

fn color(v: u32) -> Hsla {
    rgb(v).into()
}

impl Viewer {
    /// 上の帯: 名前・拡大・前後・閉じる。
    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx).read(cx);
        let name = m.lot.as_ref().zip(m.current()).map(|(lot, it)| {
            let sum = m.lot_pins("summary").first().and_then(|p| p["value"].as_str().map(str::to_string)).unwrap_or_default();
            let what = match m.imap.get(&it.mkey()).filter(|d| !d["no"].is_null()) {
                Some(d) => format!(
                    "欠陥No:{}  {} [{}]",
                    crate::model::key_of(&d["no"]),
                    d["kname"].as_str().unwrap_or(""),
                    d["sname"].as_str().unwrap_or("")
                ),
                None => format!("{}/{}", it.cab, it.name),
            };
            format!("{}  {sum}  {}  {what}  ({}/{})", lot.eq, lot.name, m.cur.unwrap_or(0) + 1, m.items.len())
        });
        let zb = |id: &'static str, label: &'static str, z: Zoom, on: bool| {
            let d = div()
                .id(id)
                .px(u(10.))
                .py(u(3.))
                .border_l_1()
                .border_color(rgb(pal::HEAD_LINE))
                .text_color(rgb(pal::PANE))
                .cursor_pointer()
                .on_click(cx.listener(move |me, _, _, cx| me.set_zoom(z, cx)))
                .child(label);
            if on {
                d.bg(rgb(pal::ACC))
            } else {
                d.bg(rgb(dark::BTN)).hover(|s| s.bg(rgb(pal::HEAD_LINE)))
            }
        };
        let z = self.zoom;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(10.))
            .py(u(6.))
            .bg(rgb(pal::HEAD))
            .text_color(rgb(pal::PANE))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(mono_font()).children(name))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .border_1()
                    .border_color(rgb(pal::HEAD_LINE))
                    .rounded(u(4.))
                    .overflow_hidden()
                    .child(zb("vz-fit", "全体", Zoom::Fit, z == Zoom::Fit).border_l_0())
                    .child(zb("vz-1", "1x", Zoom::X(1.0), z == Zoom::X(1.0)))
                    .child(zb("vz-2", "2x", Zoom::X(2.0), z == Zoom::X(2.0)))
                    .child(zb("vz-4", "4x", Zoom::X(4.0), z == Zoom::X(4.0))),
            )
            .child(dark_btn("vPrev", "前").tooltip(tip("前の画像 (←)")).on_click(|_, _, cx| model(cx).update(cx, |m, cx| m.step(-1, cx))))
            .child(dark_btn("vNext", "次").tooltip(tip("次の画像 (→)")).on_click(|_, _, cx| model(cx).update(cx, |m, cx| m.step(1, cx))))
            .child(
                dark_btn("vCopy", "⧉ コピー")
                    .tooltip(tip(
                        "この画像を、ロット・欠陥の情報・所見と一緒の絵にしてコピー（Ctrl+C。メール・Excel に Ctrl+V で貼れます）",
                    ))
                    .on_click(|_, w, cx| crate::clip::run(crate::clip::Do::Copy, w, cx)),
            )
            .child(
                dark_btn("vSave", "⤓ 保存")
                    .tooltip(tip("この画像を、情報と一緒の絵（PNG）で保存"))
                    .on_click(|_, w, cx| crate::clip::run(crate::clip::Do::Save, w, cx)),
            )
            .child(
                btn_primary("vClose", "閉じる")
                    .tooltip(tip("閉じる（Esc）"))
                    .on_click(cx.listener(|me, _, w, cx| crate::views::Overlay::close(me, w, cx))),
            )
    }

    /// 計測の帯: 操作の説明・いまの読み・物差しと出どころ・合わせる…。
    fn measure_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.scale.as_ref();
        let last = self.drag.as_ref().map(|d| d.mark).or(self.marks.last().copied());
        let v = last.map(|m| measure::value(&m, s));
        let src = Scale::source(s);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(14.))
            .px(u(12.))
            .py(u(4.))
            .bg(rgb(dark::MBAR))
            .border_b_1()
            .border_color(rgb(dark::BTN))
            .text_color(rgb(dark::TXT))
            .whitespace_nowrap()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(dark::HELP))
                    .text_size(u(fs::SM))
                    .child("📏 ドラッグ＝線・Shift＋ドラッグ＝枠・右クリック＝消す・↑↓←→＝前後の画像・Esc＝閉じる"),
            )
            .children(v.as_ref().map(|v| {
                div()
                    .flex_none()
                    .font_family(mono_font())
                    .font_weight(FontWeight::BOLD)
                    .text_size(u(16.))
                    .text_color(rgb(dark::MARK))
                    .child(v.main.clone())
            }))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_family(mono_font())
                    .child(v.map(|v| v.parts).unwrap_or_else(|| "画像の上でドラッグすると、ここに長さが出ます".into())),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("mScale")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(8.))
                    .pl(u(8.))
                    .pr(u(4.))
                    .py(u(2.))
                    .bg(rgb(dark::BOX))
                    .border_1()
                    .border_color(rgb(pal::HEAD_LINE))
                    .rounded(u(6.))
                    .child(div().text_color(rgb(dark::HELP)).child("物差し"))
                    .children(s.map(|s| {
                        div().font_family(mono_font()).child(format!(
                            "幅 {} / 長さ {} mm/px",
                            measure::fmt_scale(s.x),
                            measure::fmt_scale(s.y)
                        ))
                    }))
                    .child(div().id("mSrc").text_color(rgb(dark::HELP)).text_size(u(fs::SM)).tooltip(tip(Scale::help(s))).child(src))
                    .child(
                        light_btn("mCalBtn", "合わせる…")
                            .tooltip(tip("長さの分かる所を測って、物差しを合わせる"))
                            .on_click(cx.listener(|me, _, w, cx| me.toggle_cal(w, cx))),
                    ),
            )
    }

    /// 物差しを合わせる欄（開いているときだけ）。
    fn cal_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cal = self.cal.as_ref()?;
        let bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(u(12.))
            .px(u(12.))
            .py(u(6.))
            .bg(rgb(dark::BOX))
            .border_b_1()
            .border_color(rgb(pal::HEAD_LINE))
            .text_color(rgb(dark::TXT));
        let close = light_btn("mCalX", "閉じる").on_click(cx.listener(|me, _, _, cx| {
            me.cal = None;
            cx.notify();
        }));
        Some(match cal {
            Cal::NeedMark => bar
                .child("長さの分かる所（物差しの目盛り・寸法の分かる穴など）を、先に画像の上で測ってください")
                .child(close)
                .into_any_element(),
            Cal::Form { w, l, .. } => {
                let last = self.marks.last().copied().unwrap_or(Mark { a: (0., 0.), b: (0., 0.), rect: false });
                let n = NUM[self.marks.len().saturating_sub(1).min(MAX - 1)];
                let field = |label: &'static str, st: &Entity<InputState>, span: f32| {
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .child(label)
                        .child(
                            div()
                                .w(u(96.))
                                .text_color(rgb(pal::TXT))
                                .relative()
                                .child(Input::new(st).disabled(span < MIN_SPAN))
                                .child(crate::keys::typing(st)),
                        )
                        .child("mm")
                        .child(div().text_size(u(fs::SM)).text_color(rgb(dark::HELP)).child(format!("({span:.1} px)")))
                };
                bar.child(format!("{n} の実際の長さ"))
                    .child(field("幅", w, last.dx()))
                    .child(field("長さ", l, last.dy()))
                    .child(
                        btn_primary("mCalOk", "この設備の物差しにする")
                            .text_size(u(fs::SM))
                            .on_click(cx.listener(|me, _, _, cx| me.submit_cal(cx))),
                    )
                    .when(self.scale.as_ref().is_some_and(|s| s.from == "calib"), |d| {
                        d.child(
                            light_btn("mCalReset", "推定に戻す")
                                .on_click(cx.listener(|me, _, _, cx| me.post_scale(json!({"x": null}), cx))),
                        )
                    })
                    .child(close)
                    .child(
                        div()
                            .text_size(u(fs::SM))
                            .text_color(rgb(dark::HELP))
                            .child("片方だけ入れたときは、もう片方は今の物差しのまま（無ければ同じ値）"),
                    )
                    .into_any_element()
            }
        })
    }

    /// 画像（全体表示・拡大）と、その上の計測の印。
    /// 画素をくっきり見せる絵（前に描いた大きさ〈pic〉で、画面の画素へ最近傍で引き伸ばす）。GPUI の絵の描き方は線形の補間だけ
    /// （wgpu の sampler が Linear 固定）なので、引き伸ばした絵を 1 画素ずつ描く。縮めるとき・大きすぎるときは元の絵（None）。
    fn sharp_image(&mut self, r: &Arc<RenderImage>, window: &mut Window) -> Option<Arc<RenderImage>> {
        let key = self.shown.as_ref()?.0.clone();
        let p = self.pic.get()?;
        let sz = r.size(0);
        let (w0, h0) = (sz.width.0.max(0) as u32, sz.height.0.max(0) as u32);
        let k = p.s * window.scale_factor();
        let (tw, th) = ((w0 as f32 * k).round() as u32, (h0 as f32 * k).round() as u32);
        if w0 == 0 || h0 == 0 || k <= 1.0 || p.nw as u32 != w0 || tw.max(th) > SHARP_MAX {
            return None;
        }
        if let Some((k0, s0, img)) = &self.sharp {
            if *k0 == key && *s0 == (tw, th) {
                return Some(img.clone());
            }
        }
        let src = r.as_bytes(0)?;
        let xs: Vec<usize> = (0..tw).map(|x| ((x as u64 * w0 as u64 / tw as u64) as usize).min(w0 as usize - 1) * 4).collect();
        let mut out = vec![0u8; tw as usize * th as usize * 4];
        for (y, row) in out.chunks_exact_mut(tw as usize * 4).enumerate() {
            let sy = ((y as u64 * h0 as u64 / th as u64) as usize).min(h0 as usize - 1);
            let line = &src[sy * w0 as usize * 4..(sy + 1) * w0 as usize * 4];
            for (d, &sx) in row.as_chunks_mut::<4>().0.iter_mut().zip(&xs) {
                d.copy_from_slice(&line[sx..sx + 4]);
            }
        }
        let frame = image::Frame::new(image::RgbaImage::from_raw(tw, th, out)?);
        let img = Arc::new(RenderImage::new(vec![frame]));
        if let Some((_, _, old)) = self.sharp.replace((key, (tw, th), img.clone())) {
            let _ = window.drop_image(old);
        }
        Some(img)
    }

    fn stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render = self.shown.as_ref().and_then(|(_, img)| img.clone().use_render_image(window, cx));
        let natural = render.as_ref().map(|r| {
            let s = r.size(0);
            (s.width.0 as f32, s.height.0 as f32)
        });
        let sharp = render.as_ref().and_then(|r| self.sharp_image(r, window));
        // 描く絵: くっきりした絵があればそれ、無ければ元の絵（どちらも板が印と同じ位置・倍率で描く）
        let art = sharp.or_else(|| render.clone());
        let marks: Vec<Mark> = self.marks.iter().copied().chain(self.drag.as_ref().map(|d| d.mark)).collect();
        let numbered = self.marks.len();
        let pic = self.pic.clone();
        let who = cx.entity_id();
        let zoom = self.zoom;
        // 絵と印を描く板。絵の位置と倍率（pic）を 1 か所で決め、絵も印も同じ pic で描く
        // （絵を img 要素に任せると、絵の画素の大きさが組み方に効いて枠からはみ出し、印とずれた。版 5.0.0 の採点で見つけた）。
        // 描くときに絵の範囲を覚え、計測の位置を原寸へ直すのにも使う。
        let board = canvas(
            |b, _, _| b,
            move |b, _, window, cx| {
                let Some((nw, nh)) = natural.filter(|(w, h)| *w > 0.0 && *h > 0.0) else {
                    pic.set(None);
                    return;
                };
                let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
                let p = match zoom {
                    Zoom::Fit => {
                        let s = (bw / nw).min(bh / nh);
                        Pic { x: f32::from(b.origin.x) + (bw - nw * s) / 2.0, y: f32::from(b.origin.y) + (bh - nh * s) / 2.0, s, nw, nh }
                    }
                    Zoom::X(z) => Pic { x: f32::from(b.origin.x), y: f32::from(b.origin.y), s: z, nw, nh },
                };
                // 描く大きさが変わったら、くっきりした絵をその大きさで作り直す（次の描き直しで）
                if pic.get().is_none_or(|q| (q.s - p.s).abs() > 1e-4 || q.nw != p.nw) {
                    cx.notify(who);
                }
                pic.set(Some(p));
                if let Some(art) = art.clone() {
                    let at = Bounds::new(point(px(p.x), px(p.y)), size(px(nw * p.s), px(nh * p.s)));
                    let _ = window.paint_image(b, at, Corners::default(), art, 0, false);
                }
                paint_marks(&marks, numbered, p, window, cx);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let base = div()
            .id("vStage")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .cursor(CursorStyle::Crosshair)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|me, _: &MouseDownEvent, _, cx| {
                    if me.marks.pop().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_click(cx.listener(|me, e: &ClickEvent, _, cx| {
                if matches!(e, ClickEvent::Mouse(m) if m.down.click_count == 2) {
                    let z = if me.zoom == Zoom::Fit { Zoom::X(2.0) } else { Zoom::Fit };
                    me.set_zoom(z, cx);
                }
            }));
        // ホイールは拡大・縮小（中の板が受けて止める。拡大中に動かすのは縦横のスクロールバー）
        let wheel = cx.listener(|me, e: &ScrollEvent, _, cx| {
            let dy = f32::from(e.delta.pixel_delta(px(16.)).y);
            if dy != 0.0 {
                me.wheel(dy > 0.0, cx);
            }
            cx.stop_propagation();
        });
        match (zoom, natural) {
            (Zoom::X(z), Some((nw, nh))) => base.child(
                div().id("vScroll").size_full().overflow_scroll().track_scroll(&self.scroll).child(
                    div()
                        .min_w_full()
                        .min_h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_scroll(wheel)
                        .child(div().relative().flex_none().w(px(nw * z)).h(px(nh * z)).child(board)),
                ),
            ),
            _ => base.overflow_hidden().child(div().relative().size_full().on_scroll(wheel).child(board)),
        }
    }

    /// 右の欄: 計測の一覧と比べ・画像の項目・ロットの項目（版 4.14 の renderImgInfo の vInfo と measure-view.js の panel）。
    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let info = model(cx).read(cx).img_info.clone();
        let mut col: Vec<AnyElement> = vec![];
        if let Some(b) = self.measure_box(info.as_ref(), cx) {
            col.push(b);
        }
        let m = model(cx).read(cx);
        if let Some(d) = &m.img_info {
            // 画像情報のブロックと同じ見出しと行（info.rs の 1 か所）
            if d["head"].is_object() {
                col.push(info::defect_head(&d["head"]));
            }
            col.push(self.note.clone().into_any_element());
            // 本画面の画像情報と同じ行（× で表示から外す・並べ替え。版 4.14 の vInfo は imgInfo と同じ中身）
            col.extend(info::image_rows(true, cx));
            if d["detect_index"].is_null() {
                col.push(
                    hint(if d["map_final"] == true {
                        "欠陥データとの対応なし"
                    } else {
                        "全画像の展開後に欠陥データと対応付けます"
                    })
                    .into_any_element(),
                );
            }
        } else if let Some(e) = &m.img_err {
            col.push(hint(e.clone()).text_color(rgb(pal::NG)).into_any_element());
        }
        col.push(
            div()
                .mt(u(8.))
                .mb(u(2.))
                .text_size(u(fs::XS))
                .text_color(rgb(pal::SUB))
                .font_weight(FontWeight::BOLD)
                .child("ロット")
                .into_any_element(),
        );
        col.extend(m.lot_pins("summary").iter().chain(m.lot_pins("lot").iter()).map(|p| info::value_row(p, cx)));
        div()
            .id("vInfo")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(340.))
            .h_full()
            .p(u(8.))
            .bg(rgb(pal::PANE))
            .text_color(rgb(pal::TXT))
            .overflow_y_scroll()
            .children(col)
    }

    /// 計測の一覧と、欠陥データの幅・長さとの比べ（測っていなければ出さない）。
    fn measure_box(&self, info: Option<&Value>, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.marks.is_empty() {
            return None;
        }
        let s = self.scale.as_ref();
        let cell = |t: String, num: bool| {
            let d = div().px(u(4.)).py(u(3.)).border_b_1().border_color(rgb(pal::LINE2));
            if num {
                d.flex_1().text_right().font_family(mono_font()).child(t)
            } else {
                d.child(t)
            }
        };
        let head = |a: &str, b: &str, c: &str| {
            div()
                .flex()
                .font_weight(FontWeight::BOLD)
                .child(cell(a.into(), false).w(u(28.)))
                .child(cell(b.into(), true))
                .child(cell(c.into(), true))
        };
        let mut rows: Vec<AnyElement> = vec![head("#", "測った", "px").child(div().w(u(28.))).into_any_element()];
        for (i, mk) in self.marks.iter().enumerate() {
            let v = measure::value(mk, s);
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .child(cell(NUM[i].into(), false).w(u(28.)))
                    .child(cell(format!("{} {}", if mk.rect { "枠" } else { "線" }, v.short), true))
                    .child(cell(v.px, true))
                    .child(div().w(u(28.)).flex().justify_center().child(
                        crate::widgets::btn_mini(SharedString::from(format!("mdel{i}")), "×").tooltip(tip("消す")).on_click(cx.listener(
                            move |me, _, _, cx| {
                                if i < me.marks.len() {
                                    me.marks.remove(i);
                                    cx.notify();
                                }
                            },
                        )),
                    ))
                    .into_any_element(),
            );
        }
        // 欠陥データの幅・長さと比べる: 枠があれば最後の枠、無ければ最後の線（線は 3 px 以上ある向きだけ）
        let mut cmp: Vec<AnyElement> = vec![];
        if let (Some(ci), Some(_)) = (measure::compare_index(&self.marks), s) {
            let cm = self.marks[ci];
            let cv = measure::value(&cm, s);
            let det = info.and_then(|d| d["detect"].as_array());
            let dval = |name: &str| -> String {
                det.and_then(|a| a.iter().find(|f| f[0] == name)).map(|f| crate::model::key_of(&f[1])).unwrap_or_default()
            };
            let span = |k: usize| cm.rect || if k == 0 { cm.dx() } else { cm.dy() } >= MIN_SPAN;
            for (name, k, mm, key) in [("幅", 0, cv.w, "width_mm"), ("長さ", 1, cv.l, "length_mm")] {
                let data = dval(key);
                if span(k) && !data.is_empty() {
                    cmp.push(
                        div()
                            .flex()
                            .child(cell(name.into(), false).w(u(40.)))
                            .child(cell(format!("{} mm", measure::f2(mm.unwrap_or(0.0))), true))
                            .child(cell(format!("{data} mm"), true))
                            .into_any_element(),
                    );
                }
            }
            if !cmp.is_empty() {
                cmp.insert(
                    0,
                    div()
                        .flex()
                        .mt(u(6.))
                        .font_weight(FontWeight::BOLD)
                        .child(cell(String::new(), false).w(u(40.)))
                        .child(cell(format!("{} 測った", NUM[ci]), true))
                        .child(cell("欠陥データ".into(), true))
                        .into_any_element(),
                );
            }
        }
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .mb(u(8.))
                .p(u(8.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .rounded(u(6.))
                .text_size(u(fs::MD))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .mb(u(4.))
                        .child(div().font_weight(FontWeight::BOLD).child("計測"))
                        .child(div().flex_1())
                        .child(crate::widgets::btn_mini("mclear", "すべて消す").on_click(cx.listener(|me, _, _, cx| {
                            me.marks.clear();
                            cx.notify();
                        }))),
                )
                .children(rows)
                .children(cmp)
                .into_any_element(),
        )
    }
}

/// 計測の印（線・枠・端の丸・番号）を描く。番号は終わりの端の外側（欠陥の上に置かない）。
fn paint_marks(marks: &[Mark], numbered: usize, p: Pic, window: &mut Window, cx: &mut App) {
    let under = Hsla { a: 0.55, ..color(dark::UNDER) };
    let line = color(dark::MARK);
    let stroke = |pts: &[Point<Pixels>], w: f32, c: Hsla, window: &mut Window| {
        let mut b = PathBuilder::stroke(px(w));
        b.move_to(pts[0]);
        for q in &pts[1..] {
            b.line_to(*q);
        }
        if let Ok(path) = b.build() {
            window.paint_path(path, c);
        }
    };
    for (i, m) in marks.iter().enumerate() {
        let (a, b) = (p.to_screen(m.a), p.to_screen(m.b));
        let pts: Vec<Point<Pixels>> = if m.rect { vec![a, point(b.x, a.y), b, point(a.x, b.y), a] } else { vec![a, b] };
        stroke(&pts, 5.0, under, window);
        stroke(&pts, 2.5, line, window);
        for e in [a, b] {
            let r = px(5.);
            window.paint_quad(quad(
                Bounds { origin: point(e.x - r, e.y - r), size: size(r * 2., r * 2.) },
                r,
                color(dark::UNDER),
                px(2.5),
                line,
                BorderStyle::Solid,
            ));
        }
        if i < numbered {
            let nx = b.x + px(if b.x >= a.x { 18. } else { -18. });
            let ny = b.y + px(if b.y >= a.y { 18. } else { -18. });
            let font = gpui::Font { weight: FontWeight::BOLD, ..gpui::font(crate::theme::ui_font()) };
            let text: SharedString = NUM[i].into();
            let run = TextRun { len: text.len(), font, color: line, background_color: None, underline: None, strikethrough: None };
            let shaped = window.text_system().shape_line(text, px(15.), &[run], None);
            let (w, h) = (shaped.width, px(18.));
            let r = px(10.);
            window.paint_quad(quad(
                Bounds { origin: point(nx - r, ny - r), size: size(r * 2., r * 2.) },
                r,
                under,
                px(0.),
                gpui::transparent_black(),
                BorderStyle::Solid,
            ));
            let _ = shaped.paint(point(nx - w / 2., ny - h / 2.), h, gpui::TextAlign::Left, None, window, cx);
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        self.sync(cx);
        let busy = self.shown.is_none();
        div()
            .id("viewer")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(dark::BG))
            .occlude()
            .child(crate::keys::front())
            .on_mouse_move(cx.listener(Self::on_move))
            .on_drag_end(cx.listener(Self::on_up))
            .child(self.bar(cx))
            .child(self.measure_bar(cx))
            .children(self.cal_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.stage(window, cx))
                    .when(busy, |d| {
                        d.child(div().absolute().top(u(120.)).left(u(40.)).text_color(rgb(dark::HELP)).child("画像を読んでいます…"))
                    })
                    .child(self.side(cx)),
            )
            .into_any_element()
    }
}

// ================================================================ 撮影の場面
fn open_viewer(_: &mut Window, cx: &mut App) {
    crate::views::views(cx).viewer.update(cx, |v, cx| v.show(cx));
}

/// 計測を 2 つ（線と、欠陥を囲む枠）付け、右の欄の比べと帯の読みを出す（試験のロットの画像は 96×72）。
fn open_with_marks(w: &mut Window, cx: &mut App) {
    open_viewer(w, cx);
    crate::views::views(cx).viewer.update(cx, |v, cx| {
        v.marks = vec![Mark { a: (8.0, 55.0), b: (50.0, 57.0), rect: false }, Mark { a: (61.0, 25.0), b: (79.0, 42.0), rect: true }];
        v.mark_key = model(cx).read(cx).current().map(item_key).unwrap_or_default();
        cx.notify();
    });
}

fn open_with_cal(w: &mut Window, cx: &mut App) {
    open_with_marks(w, cx);
    crate::views::views(cx).viewer.update(cx, |v, cx| v.toggle_cal(w, cx));
}

fn open_zoomed(w: &mut Window, cx: &mut App) {
    open_viewer(w, cx);
    crate::views::views(cx).viewer.update(cx, |v, cx| v.set_zoom(Zoom::X(2.0), cx));
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene { name: "viewer-open", run: open_viewer, settle_ms: 1500 },
        Scene { name: "viewer-zoom", run: open_zoomed, settle_ms: 1500 },
        Scene { name: "viewer-measure", run: open_with_marks, settle_ms: 1500 },
        Scene { name: "viewer-calib", run: open_with_cal, settle_ms: 1500 },
    ]
}
