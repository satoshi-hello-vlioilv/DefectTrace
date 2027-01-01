//! ロットどうしの比較（中央の見方「ロット比較」）: 開いているロット（A）と、選んだロット（B）の欠陥を 1 つの MAP に重ね、
//! 同じ面・同じ幅位置に続いている所（中身は dt_core::compare）を帯と一覧で示す。
//!
//! 相手（B）は、はじめは 1 つ前に検査したロット。選ぶ欄か、木で Ctrl を押しながらロットを押して替える。
//! A と B は色と形の両方で分ける（A＝青の丸・B＝橙の四角の枠）。

use crate::api::api;
use crate::keys::{KeySpot, Spot};
use crate::model::{model, Lot, ModelEvent, View};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::map::data::{col, Mark, Pt, Shape};
use crate::views::map::draw::{self, paint_mark, Geom, HitIndex};
use crate::views::map::parts::thumb_box_in;
use crate::views::{views, Scene};
use crate::widgets::{btn_mini, empty, hint, measure, select_box, select_field, select_opt, tip};
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, rgb, size, AnyElement, App, Bounds, ClickEvent, Context, FontWeight, Hsla, MouseMoveEvent, SharedString,
    Task, TextAlign, Window,
};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// A・B の色（色の見分けの確かめを通した 1・2 番目の色）と形。
const A: (u32, Shape, &str) = (0x257de0, Shape::Circle, "A");
const B: (u32, Shape, &str) = (0xf47230, Shape::Square, "B");
/// 続いている所の帯の地
const LANE: u32 = 0xe8b44c;
/// 一覧に出す、続いている所の数の上限
const LIST: usize = 40;
/// 続いている所の見本に出す画像の数（A・B それぞれ）
const PICS: usize = 3;

/// 比べるロット 1 つの欠陥。
#[derive(Default)]
struct Side {
    pts: Vec<Pt>,
    kinds: Value,
    len_m: f64,
}

/// 続いている所 1 つ（a・b は DETECT_INFO の番号）。
struct Lane {
    side: String,
    x0: f64,
    x1: f64,
    /// 両方にある同じ分類の名前
    kind: Option<String>,
    a: Vec<i64>,
    b: Vec<i64>,
}

struct Data {
    a: Side,
    b: Side,
    /// A・B をつないだ点（描くたびに作らない）
    all: Vec<Pt>,
    lanes: Vec<Lane>,
    /// 図の横の半分の幅（mm）。幅位置は板の中央から（OS の側が負）。検査幅の無いロットがあれば None で、幅位置は OS の端から
    half: Option<f64>,
}

impl Data {
    fn parse(v: &Value) -> Data {
        let side = |s: &Value| Side {
            pts: s["points"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    Some(Pt {
                        x: p[0].as_f64()?,
                        y: p[1].as_f64()?,
                        side: p[2].to_string(),
                        kind: p[3].to_string(),
                        img: p[4].as_str().map(String::from),
                        no: crate::model::key_of(&p[5]),
                        i: p[6].as_i64()?,
                    })
                })
                .collect(),
            kinds: s["kinds"].clone(),
            len_m: s["len_m"].as_f64().unwrap_or(0.0),
        };
        let ids = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
        let lanes = v["lanes"].as_array().into_iter().flatten().map(|l| Lane {
            side: l["side"].to_string(),
            x0: l["x0"].as_f64().unwrap_or(0.0),
            x1: l["x1"].as_f64().unwrap_or(0.0),
            kind: l["kind"].as_str().map(String::from),
            a: ids(&l["a"]),
            b: ids(&l["b"]),
        });
        let (a, b) = (side(&v["a"]), side(&v["b"]));
        let all = a.pts.iter().chain(&b.pts).cloned().collect();
        let wide = |k: &str| v[k]["width"].as_f64().unwrap_or(0.0);
        let half = (v["mid"] == true).then(|| wide("a").max(wide("b")) / 2.0);
        Data { a, b, all, lanes: lanes.collect(), half }
    }
}

impl Side {
    /// 分類の名前（番号の意味は設備ごとに違うので、そのロットの表で引く）。
    fn kind_name(&self, k: &str) -> String {
        self.kinds[k]["name"].as_str().map(String::from).unwrap_or_else(|| format!("分類{k}"))
    }
}

pub struct CompareView {
    a: Option<Lot>,
    b: Option<Lot>,
    /// B を自分で選んだ（A を替えても、選んだ相手のまま比べる）
    chosen: bool,
    data: Option<Arc<Data>>,
    err: Option<String>,
    task: Option<Task<()>>,
    pick_open: bool,
    /// 選んだ所（lanes の番号）
    lane: Option<usize>,
    /// 右の一覧の送り（気づきから開いたとき、選んだ所まで送る）
    scroll: gpui::ScrollHandle,
    /// 読めたら選ぶ所（面・幅位置・気づきのわけ。気づきから開いたとき）
    want: Option<(String, f64, String)>,
    /// 気づきのわけを添える所（lanes の番号, わけ）
    why: Option<(usize, String)>,
    hover: Option<(usize, gpui::Point<gpui::Pixels>)>,
    hit: Rc<RefCell<HitIndex>>,
    /// 中央の幅（狭いときは右の一覧を細くする）
    w: Rc<Cell<f32>>,
}

impl CompareView {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&model(cx), |me, _, e: &ModelEvent, cx| {
            if matches!(e, ModelEvent::LotOpened | ModelEvent::ViewChanged) {
                me.sync(cx);
            }
        })
        .detach();
        CompareView {
            a: None,
            b: None,
            chosen: false,
            data: None,
            err: None,
            task: None,
            pick_open: false,
            lane: None,
            scroll: gpui::ScrollHandle::new(),
            want: None,
            why: None,
            hover: None,
            hit: Rc::default(),
            w: Rc::default(),
        }
    }

    /// 見ている間だけ、開いているロットに合わせて比べ直す。
    fn sync(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let lot = m.lot.clone();
        if m.view != View::Compare || lot.is_none() || (self.a == lot && self.b.is_some()) {
            return;
        }
        self.a = lot;
        if self.chosen && self.b != self.a {
            return self.load(cx);
        }
        self.chosen = false;
        self.b = None;
        self.data = None;
        self.err = None;
        let from = self.a.as_ref().map(|l| l.path.clone()).unwrap_or_default();
        let tree = views(cx).tree;
        self.task = Some(cx.spawn(async move |this, cx| {
            // 1 つ前（古い方）。無ければ 1 つ後
            for down in [true, false] {
                let t = tree.update(cx, |t, cx| t.seek(from.clone(), down, false, String::new(), cx));
                if let Some(b) = t.await {
                    let _ = this.update(cx, |me, cx| {
                        me.b = Some(b);
                        me.load(cx);
                    });
                    return;
                }
            }
            let _ = this.update(cx, |me, cx| {
                me.err = Some("比べる相手のロットが見つかりません。左の木で、Ctrl を押しながらロットを押すと選べます".into());
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 相手を選ぶ（選ぶ欄・木の Ctrl＋クリック）。
    pub fn set_other(&mut self, b: Lot, cx: &mut Context<Self>) {
        self.a = model(cx).read(cx).lot.clone();
        self.pick_open = false;
        if self.a.as_ref() == Some(&b) {
            model(cx).update(cx, |m, cx| m.set_status("開いているロットとは別のロットを選んでください", true, cx));
            return cx.notify();
        }
        self.b = Some(b);
        self.chosen = true;
        self.load(cx);
    }

    /// 開いているロットをロット b と比べ、面 side・幅位置 x の所を選び、わけ why を添える（気づきから）。相手は「選んだ」ことにしない（次のロットでは、また 1 つ前と比べる）。
    pub fn show_lane(&mut self, b: Lot, side: String, x: f64, why: String, cx: &mut Context<Self>) {
        self.a = model(cx).read(cx).lot.clone();
        (self.b, self.chosen, self.pick_open) = (Some(b), false, false);
        self.load(cx);
        self.want = Some((side, x, why));
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (Some(a), Some(b)) = (self.a.clone(), self.b.clone()) else { return };
        self.data = None;
        self.err = None;
        self.lane = None;
        (self.want, self.why) = (None, None);
        self.hover = None;
        let t = api(cx).send(cx, "POST", "/api/compare", json!({"a": a.path, "b": b.path}));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                match r {
                    Ok(v) => {
                        let d = Data::parse(&v);
                        let near = |l: &Lane, s: &str, x: f64| l.side == s && (l.x0 - 20.0..=l.x1 + 20.0).contains(&x);
                        me.why = me.want.take().and_then(|(s, x, why)| Some((d.lanes.iter().position(|l| near(l, &s, x))?, why)));
                        me.lane = me.why.as_ref().map(|w| w.0).or((!d.lanes.is_empty()).then_some(0));
                        if let Some(at) = me.lane.and_then(|l| listed(d.lanes.len(), me.lane).position(|i| i == l)) {
                            me.scroll.scroll_to_item(at);
                        }
                        me.data = Some(Arc::new(d));
                    }
                    Err(e) => me.err = Some(e),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 相手のロットを開く（A と B が入れ替わる）。
    fn swap(&mut self, cx: &mut Context<Self>) {
        let (Some(a), Some(b)) = (self.a.clone(), self.b.clone()) else { return };
        self.b = Some(a);
        self.chosen = true;
        model(cx).update(cx, |m, cx| m.open_lot(b, cx));
    }

    // ------------------------------------------------------------ 描く
    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 狭いとき: 設備・年・秒を省いて 1 段に収める（指すと全部出る）
        let slim = self.w.get() > 0.0 && self.w.get() < 800.0;
        let full = |l: &Lot| format!("{} {} {}", l.eq, l.date(), l.time());
        let when = |l: &Lot| match slim {
            true => format!("{} {}", l.date().get(5..).unwrap_or(""), l.time().get(..5).unwrap_or("")),
            false => format!("{} {}", l.date(), l.time()),
        };
        let name = |l: &Lot| if slim { when(l) } else { full(l) };
        let field_w = if slim { 200. } else { 320. };
        let lots = views(cx).tree.read(cx).known_lots(self.a.as_ref().map_or("", |l| &l.eq));
        let words = |l: &Lot| lots.iter().find(|x| x.0.path == l.path).map(|x| x.1.clone()).unwrap_or_default();
        let count = |f: fn(&Data) -> usize| self.data.as_ref().map(|d| format!("{} 件", f(d))).unwrap_or_default();
        let opts = if self.pick_open {
            lots.iter()
                .filter(|l| Some(&l.0) != self.a.as_ref())
                .take(200)
                .enumerate()
                .map(|(i, (l, w))| {
                    let b = l.clone();
                    select_opt(("cmp-o", i), format!("{} {}  {w}", l.date(), l.time()), Some(l) == self.b.as_ref())
                        .on_click(cx.listener(move |me, _, _, cx| me.set_other(b.clone(), cx)))
                })
                .collect()
        } else {
            vec![]
        };
        let label = self
            .b
            .as_ref()
            .map(|l| {
                // 狭いときは、並びの先頭（ロットNo）だけ
                let w = words(l);
                format!("{} {}", when(l), if slim { w.split(' ').next().unwrap_or("") } else { &w })
            })
            .unwrap_or_else(|| "選んでください".into());
        let me = cx.entity();
        let field = select_field(
            window,
            select_box("cmp-pick", label, field_w, self.pick_open)
                .tooltip(tip("比べる相手（読んである日のロット）。左の木で Ctrl を押しながらロットを押しても選べます"))
                .on_click(cx.listener(|me, _, _, cx| {
                    me.pick_open = !me.pick_open;
                    cx.notify();
                })),
            self.pick_open,
            "cmp-list",
            320.,
            opts,
            move |_, cx| {
                me.update(cx, |me, cx| {
                    me.pick_open = false;
                    cx.notify();
                })
            },
        );
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(u(if slim { 6. } else { 10. }))
            .gap_y(u(4.))
            .px(u(12.))
            .py(u(6.))
            .bg(rgb(pal::PANE))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(key(A))
            .child(
                div()
                    .id("cmp-a")
                    .key_spot("cmp-a", Spot::default())
                    .font_weight(FontWeight::BOLD)
                    .whitespace_nowrap()
                    .when_some(self.a.as_ref().map(full), |d, t| d.tooltip(tip(format!("開いているロット {t}"))))
                    .child(self.a.as_ref().map(name).unwrap_or_default()),
            )
            .child(div().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child(count(|d| d.a.pts.len())))
            .child(div().text_color(rgb(pal::SUB)).child("と"))
            .child(div().flex().flex_none().items_center().gap(u(8.)).child(key(B)).child(field))
            .child(div().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child(count(|d| d.b.pts.len())))
            .when(self.b.is_some(), |d| {
                d.child(
                    btn_mini("cmp-swap", if slim { "⇄" } else { "⇄ 入れ替える" })
                        .text_color(rgb(pal::ACC))
                        .tooltip(tip("相手のロットを開き、いまのロットを相手にする"))
                        .on_click(cx.listener(|me, _, _, cx| me.swap(cx))),
                )
            })
    }

    fn map(&self, d: Arc<Data>, cx: &mut Context<Self>) -> impl IntoElement {
        let (hit, hit2, hit3) = (self.hit.clone(), self.hit.clone(), self.hit.clone());
        let (lane, hover) = (self.lane, self.hover.map(|h| h.0));
        let d2 = d.clone();
        div()
            .id("cmp-map")
            .flex_1()
            .min_w(u(260.))
            .min_h_0()
            .h_full()
            .cursor_crosshair()
            .child(canvas(|_, _, _| {}, move |b, _, w, cx| *hit.borrow_mut() = paint(b, &d, lane, hover, w, cx)).size_full())
            .on_mouse_move(cx.listener(move |me, e: &MouseMoveEvent, _, cx| {
                let h = hit2.borrow().hit(e.position);
                if h.map(|x| x.0) != me.hover.map(|x| x.0) {
                    me.hover = h;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|me, on: &bool, _, cx| {
                if !*on && me.hover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |me, e: &ClickEvent, _, cx| {
                // 押した欠陥が入っている所を選ぶ
                let Some((k, _)) = hit3.borrow().hit(e.position()) else { return };
                let na = d2.a.pts.len();
                let (p, first) = if k < na { (&d2.a.pts[k], true) } else { (&d2.b.pts[k - na], false) };
                if let Some(l) = d2.lanes.iter().position(|l| if first { &l.a } else { &l.b }.contains(&p.i)) {
                    me.lane = Some(l);
                    cx.notify();
                }
            }))
    }

    /// 指している欠陥の札（どちらのロットの、どの欠陥か）。
    fn pop(&self, d: &Data, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (k, at) = self.hover?;
        let na = d.a.pts.len();
        let (p, s, w, lot) =
            if k < na { (&d.a.pts[k], &d.a, A, self.a.as_ref()?) } else { (d.b.pts.get(k - na)?, &d.b, B, self.b.as_ref()?) };
        let kind = s.kind_name(&p.kind);
        let who = cx.entity_id();
        let body = div()
            .p(u(8.))
            .flex()
            .flex_col()
            .gap(u(4.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(col::POP_LINE))
            .rounded(u(8.))
            .shadow_lg()
            .text_size(u(fs::SM))
            .child(
                div().flex().gap(u(6.)).items_center().font_weight(FontWeight::BOLD).child(key(w)).child(format!("欠陥No:{} {kind}", p.no)),
            )
            .child(thumb_box_in(Some((&lot.path, "img")), p.img.as_deref(), 120., 90., false, who, cx))
            .child(format!("{} ・ 長さ {:.1} m", spot(p.x, d.half.is_some()), p.y));
        Some(
            gpui::deferred(gpui::anchored().snap_to_window_with_margin(px(8.)).position(point(at.x + px(14.), at.y + px(14.))).child(body))
                .with_priority(2)
                .into_any_element(),
        )
    }

    /// 右の一覧: 続いている所（確からしい順）と、選んだ所の画像。
    fn list(&self, d: &Data, cx: &mut Context<Self>) -> impl IntoElement {
        let n = d.lanes.len();
        let rows = listed(n, self.lane).map(|i| (i, &d.lanes[i])).map(|(i, l)| {
            let on = self.lane == Some(i);
            let what = l.kind.clone().unwrap_or_else(|| "分類は混在".into());
            div()
                .id(("cmp-l", i))
                .key_spot(("cmp-l", i), Spot::default().on(on).follow())
                .flex()
                .flex_col()
                .gap(u(4.))
                .px(u(10.))
                .py(u(6.))
                .border_b_1()
                .border_color(rgb(pal::LINE2))
                .border_l_4()
                .border_color(if on { rgb(pal::ACC) } else { rgb(pal::LINE2) })
                .cursor_pointer()
                .map(|x| if on { x.bg(rgb(pal::ACCBG)) } else { x.hover(|s| s.bg(rgb(col::ROW_HOVER))) })
                .on_click(cx.listener(move |me, _, _, cx| {
                    me.lane = Some(i);
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .whitespace_nowrap()
                        .child(badge(i + 1))
                        .child(div().font_weight(FontWeight::BOLD).child(side_name(&l.side)))
                        .child(div().font_family(mono_font()).font_weight(FontWeight::BOLD).child(span(l.x0, l.x1, d.half.is_some())))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_color(rgb(if on { pal::TXT } else { pal::SUB }))
                                .child(what),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .text_size(u(fs::SM))
                        .child(key(A))
                        .child(format!("{} 件", l.a.len()))
                        .child(div().w(u(8.)))
                        .child(key(B))
                        .child(format!("{} 件", l.b.len())),
                )
                // 2 ロットの図だけでは分からない、どのロットから何ロット続くか
                .children(self.why.as_ref().filter(|w| on && w.0 == i).map(|w| {
                    div()
                        .flex()
                        .items_start()
                        .gap(u(5.))
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::HINT))
                        .child(div().flex_none().child(crate::scout::stamp()))
                        .child(div().flex_1().min_w_0().child(w.1.clone()))
                }))
                .children(on.then(|| self.pics(d, l, cx)))
        });
        let rows: Vec<AnyElement> = rows.map(|r| r.into_any_element()).collect();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(if self.w.get() > 0.0 && self.w.get() < 800.0 { 250. } else { 330. }))
            .h_full()
            .min_h_0()
            .bg(rgb(pal::PANE))
            .border_l_1()
            .border_color(rgb(pal::LINE))
            .child(
                div()
                    .flex_none()
                    .px(u(10.))
                    .py(u(8.))
                    .border_b_1()
                    .border_color(rgb(pal::LINE))
                    .child(div().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(if n == 0 {
                        "続いている欠陥はありません".into()
                    } else {
                        format!("同じ幅位置に続く欠陥 {n} か所")
                    }))
                    .child(hint("同じ面で、幅方向の位置がそろう欠陥が、両方のロットにある所（そろう数の多い順）")),
            )
            .relative()
            .child(crate::keys::pane(crate::keys::CENTER))
            .child(
                div()
                    .id("cmp-lanes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows)
                    .when(n > LIST, |x| x.child(hint(format!("ほか {} か所（多い順に {LIST} か所まで）", n - LIST)).px(u(10.)))),
            )
    }

    /// 選んだ所の、A・B の画像（画像のある欠陥を先に）。
    fn pics(&self, d: &Data, l: &Lane, cx: &mut Context<Self>) -> AnyElement {
        let who = cx.entity_id();
        let mut out = div().flex().flex_col().gap(u(4.));
        for (s, ids, w, lot) in [(&d.a, &l.a, A, &self.a), (&d.b, &l.b, B, &self.b)] {
            let Some(lot) = lot else { continue };
            let its: Vec<&Pt> = s.pts.iter().filter(|p| p.img.is_some() && ids.contains(&p.i)).take(PICS).collect();
            let mut row = div().flex().items_center().gap(u(4.)).child(key(w));
            if its.is_empty() {
                row = row.child(div().text_size(u(fs::SM)).child("残っている画像なし"));
            }
            for p in its {
                row = row.child(thumb_box_in(Some((&lot.path, "img")), p.img.as_deref(), 84., 63., false, who, cx));
            }
            out = out.child(row);
        }
        out.into_any_element()
    }
}

/// 一覧と図に出す所の番号: 多い順に LIST か所。選んだ所がその後ろなら、最後に足す（n: 全部の数）。
fn listed(n: usize, lane: Option<usize>) -> impl Iterator<Item = usize> {
    (0..n.min(LIST)).chain(lane.filter(move |&l| l >= LIST && l < n))
}

fn side_name(s: &str) -> &'static str {
    if s == "1" {
        "裏面"
    } else {
        "表面"
    }
}

/// 幅位置 1 つの言葉（mid: 板の中央から。そうでなければ OS の端から）
fn spot(x: f64, mid: bool) -> String {
    match mid {
        true => format!("{} {:.1} mm", if x < 0.0 { "OS側" } else { "DS側" }, x.abs()),
        false => format!("幅 {x:.1} mm"),
    }
}

fn span(x0: f64, x1: f64, mid: bool) -> String {
    let m = (x0 + x1) / 2.0;
    match (x1 - x0 < 0.95, mid) {
        (true, true) => format!("{} {:.0} mm", if m < 0.0 { "OS側" } else { "DS側" }, m.abs()),
        (true, false) => format!("{m:.0} mm"),
        (false, true) => dt_core::posmap::across(x0, x1),
        (false, false) => format!("{x0:.0}〜{x1:.0} mm"),
    }
}

/// 続いている所の番号（図の帯の上の番号と同じ形）。
fn badge(n: usize) -> gpui::Div {
    div()
        .flex_none()
        .min_w(u(20.))
        .px(u(4.))
        .rounded(u(4.))
        .bg(rgb(LANE))
        .text_color(rgb(pal::TXT))
        .text_size(u(fs::SM))
        .font_weight(FontWeight::BOLD)
        .text_center()
        .child(n.to_string())
}

/// A・B の見本（図と同じ色と形・字）。
fn key(w: (u32, Shape, &'static str)) -> gpui::Div {
    let ic = div().flex_none().size(u(11.)).map(|d| match w.1 {
        Shape::Circle => d.rounded(u(6.)).bg(rgb(w.0)),
        _ => d.border_2().border_color(rgb(w.0)),
    });
    div().flex().flex_none().items_center().gap(u(4.)).font_weight(FontWeight::BOLD).child(ic).child(SharedString::from(w.2))
}

/// 図の番号の札: 1 段の高さ・段の数・幅（すき間 1px を含む）。
const NUM_H: f32 = 15.0;
const NUM_ROWS: usize = 4;
fn num_w(i: usize) -> f32 {
    if i < 9 {
        15.0
    } else {
        21.0
    }
}

/// 重ねた MAP。points の番号は A の後に B。
fn paint(b: Bounds<gpui::Pixels>, d: &Data, lane: Option<usize>, hover: Option<usize>, window: &mut Window, cx: &mut App) -> HitIndex {
    draw::paint_empty(b, window);
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    if w < 60.0 || h < 80.0 {
        return HitIndex::default();
    }
    // 面の名前の下に、番号の札（NUM_ROWS 段）ぶんの場所を空ける
    let nums = NUM_H * NUM_ROWS as f32;
    let o = point(b.origin.x + px(8.), b.origin.y + px(6. + nums));
    let (w, h) = (w - 16.0, h - 12.0 - nums);
    let all = &d.all;
    let sides = vec!["0".to_string(), "1".to_string()];
    let mut g = Geom::new(w, h, sides.clone(), all, d.a.len_m.max(d.b.len_m), &Mark::default(), all.len());
    if let Some(half) = d.half {
        // 板の中央を図の真ん中に
        let h = half.max(-g.x0).max(g.x1);
        (g.x0, g.x1) = (-h, h);
    }
    let at = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
    let sub: Hsla = rgb(pal::SUB).into();
    let txt: Hsla = rgb(pal::TXT).into();
    for (i, s) in sides.iter().enumerate() {
        let x = g.left + i as f32 * (g.lw + g.gap);
        let r = Bounds::new(at(x, g.top), size(px(g.lw), px(g.ph)));
        window.paint_quad(fill(r, gpui::rgba(col::LANE)));
        draw::text(window, cx, side_name(s), at(x + 2.0, 12.0 - nums), txt, true, TextAlign::Left);
        // 狭いときは、真ん中の目盛りを省く（字が重なる）
        let ticks = [(0.0, TextAlign::Left), (0.5, TextAlign::Center), (1.0, TextAlign::Right)];
        for (f, al) in ticks.into_iter().filter(|t| t.0 != 0.5 || g.lw > 170.0) {
            let v = g.x0 + (g.x1 - g.x0) * f;
            let t = match (d.half.is_some(), f) {
                (true, 0.0) => format!("OS {:.0}", -v),
                (true, 1.0) => format!("DS {v:.0}"),
                (true, _) => "中央から mm".into(),
                (false, 0.5) => format!("{v:.0} mm"),
                (false, _) => format!("{v:.0}"),
            };
            draw::text(window, cx, &t, at(g.sx(v, s).unwrap_or(x), g.top + g.ph + 13.0), sub, false, al);
        }
    }
    for k in 0..=4 {
        let v = g.y1 * k as f64 / 4.0;
        let t = if k == 4 { format!("{v:.0}m") } else { format!("{v:.0}") };
        draw::text(window, cx, &t, at(g.left - 5.0, g.sy(v) + 4.0), sub, false, TextAlign::Right);
    }
    // 続いている所の帯（選んだ所は濃く・枠つき）と番号。番号は右の一覧と同じ物で、選んだ所・多い順に、重ならない所へ出す
    let mut tags: Vec<(usize, f32, usize)> = vec![];
    let order = lane.into_iter().chain(listed(d.lanes.len(), None).filter(|i| lane != Some(*i)));
    for i in order {
        let l = &d.lanes[i];
        if let (Some(a), Some(c)) = (g.sx(l.x0, &l.side), g.sx(l.x1, &l.side)) {
            let mid = (a + c) / 2.0;
            let clear = |row: usize| tags.iter().all(|t| t.2 != row || (t.1 - mid).abs() > (num_w(t.0) + num_w(i)) / 2.0);
            if let Some(row) = (0..NUM_ROWS).find(|r| clear(*r)) {
                tags.push((i, mid, row));
            }
        }
    }
    for (i, l) in listed(d.lanes.len(), lane).map(|i| (i, &d.lanes[i])).collect::<Vec<_>>().into_iter().rev() {
        let (Some(a), Some(c)) = (g.sx(l.x0, &l.side), g.sx(l.x1, &l.side)) else { continue };
        let on = lane == Some(i);
        let (x, wd) = (a.min(c) - 5.0, (c - a).abs() + 10.0);
        let r = Bounds::new(at(x, g.top), size(px(wd), px(g.ph)));
        let c: Hsla = rgb(LANE).into();
        window.paint_quad(fill(r, c.opacity(if on { 0.45 } else { 0.16 })));
        if on {
            let c: Hsla = rgb(pal::TXT).into();
            window.paint_quad(gpui::quad(r, px(0.), gpui::transparent_black(), px(1.), c, gpui::BorderStyle::Solid));
        }
    }
    // 上の段の番号は、細い線で帯へつなぐ
    for &(_, mid, row) in tags.iter().filter(|t| t.2 > 0) {
        let up = NUM_H * row as f32;
        window.paint_quad(fill(Bounds::new(at(mid - 0.5, g.top - up), size(px(1.0), px(up))), rgb(LANE)));
    }
    for (i, mid, row) in tags {
        let on = lane == Some(i);
        let c: Hsla = rgb(LANE).into();
        let foot = g.top - NUM_H * row as f32;
        let tag = Bounds::new(at(mid - num_w(i) / 2.0, foot - NUM_H), size(px(num_w(i) - 1.0), px(NUM_H - 1.0)));
        window.paint_quad(fill(tag, gpui::rgb(pal::PANE)));
        window.paint_quad(fill(tag, c.opacity(if on { 1.0 } else { 0.35 })));
        draw::text(window, cx, &(i + 1).to_string(), at(mid, foot - 4.0), txt, on, TextAlign::Center);
    }
    let r = (draw::mark_px(&Mark::default(), &g, all.len()) / 2.0).clamp(1.5, 5.0);
    let na = d.a.pts.len();
    let mut hits = Vec::with_capacity(all.len());
    for (k, p) in all.iter().enumerate() {
        let Some((x, y)) = g.at(p) else { continue };
        hits.push((k, x + 8.0, y + 6.0));
        let w = if k < na { A } else { B };
        let look = if k < na { "fill" } else { "line" };
        paint_mark(window, w.1, x, y, r, rgb(w.0).into(), if k < na { 0.75 } else { 0.5 }, look, 1.8, o, None);
    }
    if let Some((x, y)) = hover.and_then(|k| all.get(k)).and_then(|p| g.at(p)) {
        let c: Hsla = rgb(pal::TXT).into();
        let ring = Bounds::new(at(x - 9.0, y - 9.0), size(px(18.), px(18.)));
        window.paint_quad(gpui::quad(ring, px(9.), gpui::transparent_black(), px(2.), c, gpui::BorderStyle::Solid));
    }
    HitIndex::build(b, hits, 12.0)
}

impl Render for CompareView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root =
            div().id("compare").flex().flex_col().size_full().min_h_0().relative().child(measure(self.w.clone(), true, cx.entity_id()));
        if model(cx).read(cx).lot.is_none() {
            return root.child(empty("左のツリーからロットを選択"));
        }
        let root = root.child(self.bar(window, cx));
        let body: AnyElement = match (&self.data, &self.err) {
            (_, Some(e)) => empty(e.clone()).text_color(rgb(pal::NG)).into_any_element(),
            (None, _) => empty("比べています…").into_any_element(),
            (Some(d), _) => {
                let d = d.clone();
                let pop = self.pop(&d, cx);
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex().flex_1().min_w_0().p(u(8.)).child(self.map(d.clone(), cx)))
                    .child(self.list(&d, cx))
                    .children(pop)
                    .into_any_element()
            }
        };
        root.child(body)
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![Scene { name: "compare", run: |_, cx| model(cx).update(cx, |m, cx| m.set_view(View::Compare, cx)), settle_ms: 2500 }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answer_of_the_core() {
        let v = json!({"a": {"points": [[812.5, 100.0, 0, 4, "0000/1.bmp", 7, 3]], "kinds": {"4": {"name": "周期"}}, "len_m": 3000.0},
                       "b": {"points": [[813.0, 90.0, 0, 4, null, 2, 1]], "kinds": {}, "len_m": null},
                       "lanes": [{"side": 0, "x0": 812.5, "x1": 813.0, "kind": "周期", "a": [3], "b": [1]}]});
        let d = Data::parse(&v);
        assert_eq!((d.a.pts[0].side.as_str(), d.a.pts[0].no.as_str(), d.a.pts[0].i, d.b.pts[0].img.is_none()), ("0", "7", 3, true));
        assert_eq!((d.lanes[0].a.clone(), d.lanes[0].b.clone(), d.a.kind_name("4")), (vec![3], vec![1], "周期".to_string()));
        assert_eq!((span(812.5, 813.0, false), span(800.0, 812.4, false)), ("813 mm".to_string(), "800〜812 mm".to_string()));
        assert_eq!((span(-12.5, -12.0, true), span(20.0, 32.4, true)), ("OS側 12 mm".to_string(), "DS側 20〜32mm".to_string()));
        assert_eq!((spot(-3.04, true), d.half), ("OS側 3.0 mm".to_string(), None));
    }
}
