//! ロット表の見方「幅位置の推移」: 横に幅位置（OS から mm）・縦にロット（新しい順。表・木と同じ）、欠陥の多さを濃さで見せる。
//!
//! 同じ幅位置に何ロットも続く欠陥（設備の側に原因があるときの出方）は縦の筋になる。筋は数でも拾い（dt_core::posmap）、
//! 図に番号の枠で示して、いつ始まり・いつ消えたかを一覧に言葉で並べる。升目に指を乗せると内訳、押すとそのロットを開く。

use super::{LotRef, Scope};
use crate::api::api;
use crate::keys::{KeySpot, Spot};
use crate::model::{model, Lot, Mode};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::map::data::col;
use crate::views::map::draw::text;
use crate::widgets::{empty, hint, seg, seg_btn, select_box, select_field, select_opt, tip, vbar_auto};
use dt_core::posmap::{self, Grid, Pick, Streak};
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, quad, rgb, size, AnyElement, App, BorderStyle, Bounds, ClickEvent, Context, Div, FontWeight, Hsla,
    MouseMoveEvent, Pixels, Point, ScrollHandle, SharedString, Task, TextAlign, Window,
};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// 1 度に読むロットの数（DETECT_INFO を読むので小さく。読めた分から描く）
const BATCH: usize = 20;
/// 升目の幅の選び（mm）
const STEPS: [(&str, f64); 3] = [("20", 20.0), ("50", 50.0), ("100", 100.0)];
const SIDES: [(&str, &str, Option<i64>); 3] = [("all", "両面", None), ("0", "表", Some(0)), ("1", "裏", Some(1))];
/// 濃さの色（薄い → 濃い。1 色相で、少ない・多いだけを表す）
const RAMP: [u32; 6] = [0xd6e4f5, 0xa9c8ea, 0x74a5da, 0x4580c4, 0x1e5aa8, 0x123b73];
/// 行の高さ（多ければ縮め、それでも入らなければ縦に送る）・左のロットの名前の幅・上の目盛りの高さ
const ROW_MIN: f32 = 15.0;
const ROW_MAX: f32 = 30.0;
const LEFT: f32 = 168.0;
const TOP: f32 = 34.0;
const RIGHT: f32 = 12.0;
/// 一覧に出す筋の数
const STREAKS: usize = 12;

#[derive(Clone)]
struct PLot {
    path: String,
    /// 日時（10/25 22:03）とロットNo
    at: String,
    no: String,
    v: Option<posmap::Lot>,
}

/// 描いたときの割り付け（指した升目を引く）。row は上から（新しい順）。
#[derive(Default, Clone, Copy)]
struct Hit {
    b: Option<Bounds<Pixels>>,
    cw: f32,
    rh: f32,
    cols: usize,
    rows: usize,
}

impl Hit {
    fn cell(&self, p: Point<Pixels>) -> Option<(usize, usize)> {
        let b = self.b.filter(|b| b.contains(&p))?;
        let (x, y) = (f32::from(p.x - b.origin.x) - LEFT, f32::from(p.y - b.origin.y));
        let row = (y / self.rh.max(1.0)) as usize;
        // 名前の上に指を乗せたときも、その行のロット（升目は無し＝cols）
        let c = if x < 0.0 { self.cols } else { ((x / self.cw.max(0.1)) as usize).min(self.cols) };
        (y >= 0.0 && row < self.rows).then_some((row, c))
    }
}

pub struct PosView {
    scope: String,
    eq: String,
    gen: u64,
    /// 古い順（posmap の行の順）
    lots: Vec<PLot>,
    total: usize,
    failed: usize,
    err: Option<String>,
    asked: usize,
    /// 読んだときの、通った設備での絞り込みと並び
    sig: String,
    again: bool,
    side: Option<i64>,
    kind: Option<String>,
    step: f64,
    menu: bool,
    grid: Arc<Grid>,
    streaks: Vec<Streak>,
    kinds: Vec<(posmap::Kind, i64)>,
    /// 選んだ筋（図でその枠だけを濃く出す）
    sel: Option<usize>,
    hover: Option<((usize, usize), Point<Pixels>)>,
    hit: Rc<RefCell<Hit>>,
    scroll: ScrollHandle,
    list: ScrollHandle,
    task: Option<Task<()>>,
}

impl PosView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let step = pref::<String>(cx, "posStep").and_then(|k| STEPS.iter().find(|s| s.0 == k)).map_or(20.0, |s| s.1);
        PosView {
            scope: String::new(),
            eq: String::new(),
            gen: 0,
            lots: vec![],
            total: 0,
            failed: 0,
            err: None,
            asked: 0,
            sig: String::new(),
            again: false,
            side: None,
            kind: None,
            step,
            menu: false,
            grid: Arc::default(),
            streaks: vec![],
            kinds: vec![],
            sel: None,
            hover: None,
            hit: Rc::default(),
            scroll: ScrollHandle::new(),
            list: ScrollHandle::new(),
            task: None,
        }
    }

    /// 次に出すときに読み直す（表の「読み直す」）。
    pub(super) fn stale(&mut self) {
        self.asked = 0;
        self.again = true;
    }

    /// 表の範囲のロットを読む（同じ範囲を読んであれば何もしない）。
    /// lots … 新しい順（通った設備で絞っていれば、その作業の順）・sig … 絞り込みの印
    pub(super) fn show(&mut self, scope: &Scope, lots: &[LotRef], sig: &str, cx: &mut Context<Self>) {
        if self.scope == scope.path && self.asked == lots.len() && self.sig == sig && self.err.is_none() {
            return;
        }
        (self.scope, self.eq) = (scope.path.clone(), scope.eq.clone());
        self.asked = lots.len();
        self.sig = sig.into();
        self.gen += 1;
        let gen = self.gen;
        self.lots.clear();
        (self.err, self.sel, self.hover) = (None, None, None);
        self.failed = 0;
        self.total = lots.len();
        self.rebuild();
        // 新しい方から読む（開いてすぐ、いまの様子が見える）
        let mut all: Vec<(String, String)> = lots.iter().map(|l| (l.name.clone(), l.path.clone())).collect();
        if sig.is_empty() {
            all.sort_by(|a, b| b.0.cmp(&a.0));
        }
        let a = api(cx);
        let cols = json!([{"file": "@pos", "key": "*"}, super::trend::lot_no_col(cx)]);
        let again = std::mem::take(&mut self.again);
        self.task = Some(cx.spawn(async move |this, cx| {
            for chunk in all.chunks(BATCH) {
                let paths: Vec<&String> = chunk.iter().map(|x| &x.1).collect();
                let t = cx.update(|cx| a.send(cx, "POST", "/api/lotrows", json!({"paths": paths, "cols": cols, "refresh": again})));
                let r = t.await;
                let go = this.update(cx, |me, cx| {
                    if me.gen != gen {
                        return false;
                    }
                    let r = r.map_err(|e| me.err = Some(e)).unwrap_or_default();
                    for (name, p) in chunk {
                        let v = posmap::parse(r[p.as_str()][0].as_str().unwrap_or(""));
                        me.failed += v.is_none() as usize;
                        let no = r[p.as_str()][1].as_str().unwrap_or("").trim().to_string();
                        me.lots.insert(0, PLot { path: p.clone(), at: short(name), no, v });
                    }
                    me.rebuild();
                    cx.notify();
                    true
                });
                if !go.unwrap_or(false) {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn rebuild(&mut self) {
        let lots: Vec<Option<posmap::Lot>> = self.lots.iter().map(|l| l.v.clone()).collect();
        self.kinds = posmap::kinds(&lots);
        let g = posmap::grid(&lots, &Pick { side: self.side, kind: self.kind.clone() }, self.step);
        self.streaks = posmap::streaks(&g);
        // いま続いている物を先に（手を打つのはこちら）
        self.streaks.sort_by_key(|s| !s.open);
        self.grid = Arc::new(g);
        self.sel = None;
        self.hover = None;
    }

    /// 撮影: 作り物の 48 ロット（決まった幅位置に続く筋を 3 本混ぜる）を入れ、筋の 1 つに指を乗せた様子にする。
    pub(super) fn pretend(&mut self, cx: &mut Context<Self>) {
        let k = |n: &str, c: &str, m: &str| posmap::Kind { name: n.into(), color: c.into(), mark: m.into() };
        let kinds = vec![k("汚れ", "#2577dd", "▲"), k("周期", "#c77800", "★"), k("キズ", "#2a9d4b", "■")];
        let from = chrono::NaiveDate::from_ymd_opt(2026, 10, 9).unwrap_or_default();
        self.lots = (0..48u64)
            .map(|i| {
                let r = |k: u64| (i * 7919 + k * 104_729 + 13) % 997;
                let mut cells: Vec<(i64, usize, i64, i64)> =
                    (0..14 + r(1) % 12).map(|j| ((r(j) % 2) as i64, (r(j + 40) % 3) as usize, (r(j * 3 + 7) % 165) as i64, 1)).collect();
                if (18..=36).contains(&i) && i != 27 {
                    cells.push((0, 1, 48, 5 + (r(2) % 9) as i64));
                }
                if i >= 39 {
                    cells.push((1, 2, 121, 3 + (r(3) % 6) as i64));
                }
                if (4..=9).contains(&i) {
                    cells.push((0, 0, 77, 4 + (r(4) % 3) as i64));
                }
                let day = from + chrono::Days::new(i / 3);
                let name = format!("{}_{:02}_{:02}_00", day.format("%Y_%m_%d"), 6 + (i % 3) * 6, r(9) % 60);
                PLot {
                    path: format!("/x/{name}"),
                    at: short(&name),
                    no: format!("L26-{i:04}"),
                    v: Some(posmap::Lot { width: Some(1650.0), kinds: kinds.clone(), cells }),
                }
            })
            .collect();
        (self.total, self.failed) = (self.lots.len(), 0);
        self.rebuild();
        let h = *self.hit.borrow();
        if let Some(b) = h.b {
            // 480〜500 mm の升目・新しい方から 20 本目あたり
            let rh = f32::from(b.size.height) / 48.0;
            let cw = (f32::from(b.size.width) - LEFT - RIGHT) / self.grid.cols as f32;
            self.hover = Some(((20, 24), point(b.origin.x + px(LEFT + 24.5 * cw), b.origin.y + px(20.5 * rh))));
        }
        cx.notify();
    }

    /// 指している升目（矢印の印の行が先〈升目は無し。内訳は図の右の端に出す〉。無ければマウス）
    fn pointed(&self) -> Option<((usize, usize), Point<Pixels>)> {
        let hit = self.hit.borrow();
        let key = crate::keys::pointed().and_then(|p| {
            let (row, _) = hit.cell(p)?;
            Some(((row, hit.cols), point(hit.b?.left() + px(LEFT + hit.cw * hit.cols as f32), p.y)))
        });
        key.or(self.hover)
    }

    /// 「続いている幅位置」の札に印があるか（下の案内を替える）
    pub fn on_streak(&self) -> bool {
        (0..self.streaks.len().min(STREAKS)).any(|i| crate::keys::marked_on(("pv-st", i)))
    }

    fn open(&self, i: usize, cx: &mut Context<Self>) {
        let Some(l) = self.lots.get(i) else { return };
        let lot = Lot::from_path(&l.path, &self.eq);
        model(cx).update(cx, |m, cx| {
            m.set_mode(Mode::Images, cx);
            m.open_lot(lot, cx);
        });
    }

    // ------------------------------------------------------------ 描く
    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lab = |t: &'static str| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(t);
        let grp = || div().flex().flex_none().items_center().gap(u(6.));
        let side = seg().children(SIDES.iter().enumerate().map(|(i, &(k, name, v))| {
            seg_btn(SharedString::from(format!("pv-side-{k}")), name, self.side == v).when(i == 0, |d| d.border_l_0()).on_click(
                cx.listener(move |me, _, _, cx| {
                    me.side = v;
                    me.rebuild();
                    cx.notify();
                }),
            )
        }));
        let step = seg().children(STEPS.iter().enumerate().map(|(i, &(k, v))| {
            seg_btn(SharedString::from(format!("pv-step-{k}")), format!("{k} mm"), self.step == v)
                .when(i == 0, |d| d.border_l_0())
                .on_click(cx.listener(move |me, _, _, cx| {
                    me.step = v;
                    set_pref(cx, "posStep", k);
                    me.rebuild();
                    cx.notify();
                }))
        }));
        let pick = |id: usize, name: String, v: Option<String>, on: bool, cx: &mut Context<Self>| {
            select_opt(("pv-kind", id), name, on).on_click(cx.listener(move |me, _, _, cx| {
                me.kind = v.clone();
                me.menu = false;
                me.rebuild();
                cx.notify();
            }))
        };
        let mut opts = vec![pick(0, "全部の分類".into(), None, self.kind.is_none(), cx)];
        for (i, (k, n)) in self.kinds.iter().enumerate() {
            opts.push(pick(i + 1, format!("{} {}（{n}）", k.mark, k.name), Some(k.name.clone()), self.kind.as_ref() == Some(&k.name), cx));
        }
        let me = cx.entity();
        let kind = select_field(
            window,
            select_box("pvKind", self.kind.clone().unwrap_or_else(|| "全部の分類".into()), 130., self.menu).on_click(cx.listener(
                |me, _, _, cx| {
                    me.menu = !me.menu;
                    cx.notify();
                },
            )),
            self.menu,
            "pvKindList",
            170.,
            opts,
            move |_, cx| {
                me.update(cx, |me, cx| {
                    me.menu = false;
                    cx.notify();
                })
            },
        );
        let done = self.lots.len();
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(u(16.))
            .gap_y(u(6.))
            .px(u(12.))
            .py(u(8.))
            .child(grp().child(lab("面")).child(side))
            .child(grp().child(lab("分類")).child(kind))
            .child(grp().child(lab("升目の幅")).child(step))
            .child(self.ramp())
            .child(div().flex_1())
            .when(done < self.total && self.err.is_none(), |d| {
                d.child(
                    div()
                        .text_color(rgb(pal::ACC))
                        .font_weight(FontWeight::BOLD)
                        .whitespace_nowrap()
                        .child(format!("読んでいます {done} / {} ロット", self.total)),
                )
            })
            .when(done >= self.total && self.failed > 0, |d| {
                d.child(
                    div()
                        .text_color(rgb(pal::WARN_INK))
                        .whitespace_nowrap()
                        .child(format!("⚠ 欠陥データを読めない {} ロットは空の行です", self.failed)),
                )
            })
    }

    /// 濃さの見本（1 件 → いちばん多い升目の件数）。
    fn ramp(&self) -> Div {
        let max = self.grid.max;
        let end = |t: String| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(t);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(6.))
            .child(end("1 件".into()))
            .child(div().flex().children(RAMP.iter().map(|c| div().w(u(16.)).h(u(12.)).bg(rgb(*c)))))
            .child(end(format!("{} 件", max.max(1))))
    }

    fn chart(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (hit, h2, h3) = (self.hit.clone(), self.hit.clone(), self.hit.clone());
        let data = Paint {
            grid: self.grid.clone(),
            names: self.lots.iter().map(|l| (l.at.clone(), l.no.clone(), l.v.is_none())).collect(),
            streaks: self.streaks.iter().take(STREAKS).cloned().collect(),
            sel: self.sel,
            hover: self.pointed().map(|h| h.0),
        };
        let g = self.grid.clone();
        let min_h = self.lots.len() as f32 * ROW_MIN;
        let max_h = self.lots.len() as f32 * ROW_MAX;
        let (gutter, bar) = vbar_auto(&self.scroll);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            // 目盛りは縦に送っても残す
            // （送りの棒の空きは親の余白で取る。canvas の余白は描く幅に効かず、升目とずれる）
            .child(
                div().flex_none().pr(gutter).child(canvas(|_, _, _| {}, move |b, _, w, cx| paint_axis(b, &g, w, cx)).h(px(TOP)).w_full()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().id("pv-scroll").track_scroll(&self.scroll).size_full().overflow_y_scroll().child(
                            div()
                                .id("pv-chart")
                                .h_full()
                                .min_h(px(min_h))
                                .max_h(px(max_h.max(min_h)))
                                .w_full()
                                .pr(gutter)
                                .cursor_pointer()
                                .child(canvas(|_, _, _| {}, move |b, _, w, cx| *hit.borrow_mut() = data.paint(b, w, cx)).size_full())
                                .on_mouse_move(cx.listener(move |me, e: &MouseMoveEvent, _, cx| {
                                    let h = h2.borrow().cell(e.position);
                                    if h != me.hover.map(|x| x.0) {
                                        me.hover = h.map(|c| (c, e.position));
                                        cx.notify();
                                    }
                                }))
                                .on_hover(cx.listener(|me, on: &bool, _, cx| {
                                    if !*on && me.hover.take().is_some() {
                                        cx.notify();
                                    }
                                }))
                                .on_click(cx.listener(move |me, e: &ClickEvent, _, cx| {
                                    let c = h3.borrow().cell(e.position());
                                    if let Some((r, _)) = c {
                                        me.open(me.lots.len() - 1 - r, cx);
                                    }
                                })),
                        ),
                    )
                    .children(bar),
            )
    }

    /// 続いている幅位置（筋）の一覧。
    fn list(&self, cx: &mut Context<Self>) -> Div {
        let (gutter, bar) = vbar_auto(&self.list);
        let rows = self.streaks.iter().take(STREAKS).enumerate().map(|(i, s)| self.streak(i, s, cx));
        let n = self.streaks.len();
        let none = div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(if self.lots.len() < 3 {
            "3 ロット以上の範囲を選ぶと、同じ幅位置に続く欠陥を拾います".to_string()
        } else {
            "3 ロット以上続いている幅位置はありません".into()
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(300.))
            .min_h_0()
            .border_l_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::SURFACE_2))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_baseline()
                    .gap(u(8.))
                    .px(u(12.))
                    .pt(u(10.))
                    .pb(u(6.))
                    .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child("続いている幅位置"))
                    .child(div().text_color(rgb(pal::SUB)).child(format!("{n} か所"))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().id("pv-list").track_scroll(&self.list).size_full().overflow_y_scroll().child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(u(6.))
                                .pl(u(12.))
                                .pr(u(12.) + gutter)
                                .pb(u(12.))
                                .children(rows)
                                .when(n == 0, |d| d.child(none))
                                .when(n > STREAKS, |d| d.child(hint(format!("続いている所・ロットの多い順に {STREAKS} か所まで")))),
                        ),
                    )
                    .children(bar),
            )
    }

    /// 筋 1 つの札: 番号・幅位置・続いたロット・いつからいつまで。
    fn streak(&self, i: usize, s: &Streak, cx: &mut Context<Self>) -> AnyElement {
        let on = self.sel == Some(i);
        let at = |r: usize| self.lots.get(r).map(|l| l.at.clone()).unwrap_or_default();
        div()
            .id(("pv-st", i))
            .key_spot(("pv-st", i), Spot::default().on(on).follow())
            .flex()
            .flex_col()
            .gap(u(2.))
            .px(u(10.))
            .py(u(6.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(if on { col::PAIR } else { pal::LINE }))
            .bg(rgb(if on { pal::AMBER_SOFT } else { pal::PANE }))
            .cursor_pointer()
            .hover(|d| d.border_color(rgb(col::PAIR)))
            .tooltip(tip("押すと、図でこの筋だけを目立たせる（もう一度で戻す）"))
            .on_click(cx.listener(move |me, _, _, cx| {
                me.sel = if me.sel == Some(i) { None } else { Some(i) };
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(badge(i + 1))
                    .child(
                        div()
                            .font_family(mono_font())
                            .font_weight(FontWeight::BOLD)
                            .text_size(u(fs::LG))
                            .whitespace_nowrap()
                            .child(format!("{:.0}〜{:.0} mm", s.x0, s.x1)),
                    )
                    .child(div().flex_1())
                    .child(state_tag(s.open)),
            )
            .child(div().text_size(u(fs::SM)).child(format!("{} ロット・欠陥 {} 件", s.lots, s.n)))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(if s.open {
                format!("{} から", at(s.from))
            } else {
                format!("{} 〜 {}", at(s.from), at(s.to))
            }))
            .into_any_element()
    }

    /// 指した升目の内訳。
    fn pop(&self) -> Option<AnyElement> {
        let ((row, c), at) = self.pointed()?;
        let i = self.lots.len().checked_sub(row + 1)?;
        let l = self.lots.get(i)?;
        // 上の方の行では下へ出す（図の上の切り替えのボタンを隠さない）
        let left = at.x > self.scroll.bounds().center().x;
        let below = at.y - self.scroll.bounds().top() < px(100.);
        let g = &self.grid;
        let cells = g.rows.get(i)?;
        let what = match cells.get(c) {
            Some(n) => format!("幅 {:.0}〜{:.0} mm に {n} 件", c as f64 * g.step, (c + 1) as f64 * g.step),
            None => String::new(),
        };
        let name = if l.no.is_empty() { l.at.clone() } else { format!("{}　{}", l.at, l.no) };
        let sum = match l.v {
            Some(_) => format!("このロットの合計 {} 件", cells.iter().sum::<i64>()),
            None => "欠陥データを読めません".into(),
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(u(3.))
            .p(u(10.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .text_size(u(fs::SM))
            .whitespace_nowrap()
            .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::MD)).child(name))
            .when(!what.is_empty(), |d| d.child(div().font_weight(FontWeight::BOLD).child(what)))
            .child(sum)
            .child(div().text_color(rgb(pal::SUB)).text_size(u(fs::XS)).child("押す＝このロットを開く"));
        Some(
            gpui::deferred(
                gpui::anchored()
                    .anchor(match (below, left) {
                        (true, false) => gpui::Anchor::TopLeft,
                        (true, true) => gpui::Anchor::TopRight,
                        (false, false) => gpui::Anchor::BottomLeft,
                        (false, true) => gpui::Anchor::BottomRight,
                    })
                    .snap_to_window_with_margin(px(8.))
                    .position(point(at.x + px(if left { -14. } else { 14. }), at.y + px(if below { 14. } else { -10. })))
                    .child(body),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

/// 2026_10_25_22_03_53 → 10/25 22:03
fn short(name: &str) -> String {
    let p: Vec<&str> = name.split('_').collect();
    match p[..] {
        [_, m, d, h, mi, ..] => format!("{m}/{d} {h}:{mi}"),
        _ => name.to_string(),
    }
}

/// 筋の番号の札（図の枠の番号と同じ）。
fn badge(n: usize) -> Div {
    div()
        .flex_none()
        .size(u(18.))
        .rounded(u(9.))
        .bg(rgb(BADGE))
        .text_color(rgb(pal::PANE))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(n.to_string())
}

/// 筋の番号の地（白い字が読める濃さの橙）
const BADGE: u32 = 0xb45309;

/// 続いている／消えた（字と色）。
fn state_tag(open: bool) -> Div {
    use crate::widgets::{flag, Tone};
    if open {
        flag("続いています", Tone::Alert)
    } else {
        flag("消えました", Tone::Plain)
    }
}

/// 件数の色（0 は None）。少ない方の違いが見えるよう、対数で段を分ける。
fn shade(n: i64, max: i64) -> Option<u32> {
    if n <= 0 {
        return None;
    }
    let t = if max <= 1 { 0.0 } else { (n as f64).ln() / (max as f64).ln() };
    Some(RAMP[((t * (RAMP.len() - 1) as f64).round() as usize).min(RAMP.len() - 1)])
}

fn col_w(w: f32, g: &Grid) -> f32 {
    ((w - LEFT - RIGHT) / g.cols.max(1) as f32).max(0.5)
}

/// 上の目盛り（幅位置 mm。左が OS・右が DS）。
fn paint_axis(b: Bounds<Pixels>, g: &Grid, window: &mut Window, cx: &mut App) {
    let w = f32::from(b.size.width);
    if g.cols == 0 || w < LEFT + 80.0 {
        return;
    }
    let cw = col_w(w, g);
    let at = |x: f32, y: f32| point(b.origin.x + px(x), b.origin.y + px(y));
    let sub: Hsla = rgb(pal::SUB).into();
    text(window, cx, "幅位置（OS から mm）", at(LEFT - 10.0, 27.0), sub, false, TextAlign::Right);
    let mm = cw as f64 / g.step;
    let every = [50.0, 100.0, 200.0, 500.0].into_iter().find(|s| s * mm >= 44.0).unwrap_or(1000.0);
    let mut v = 0.0;
    while v <= g.cols as f64 * g.step + 1e-6 {
        let x = LEFT + (v * mm) as f32;
        text(window, cx, &format!("{v:.0}"), at(x, 27.0), sub, false, TextAlign::Center);
        window.paint_quad(fill(Bounds::new(at(x, 30.0), size(px(1.), px(4.))), rgb(pal::FAINT)));
        v += every;
    }
    text(window, cx, "OS", at(LEFT, 12.0), rgb(pal::TXT).into(), true, TextAlign::Left);
    text(window, cx, "DS", at(LEFT + cw * g.cols as f32, 12.0), rgb(pal::TXT).into(), true, TextAlign::Right);
}

struct Paint {
    grid: Arc<Grid>,
    /// (日時, ロットNo, 読めない)。古い順
    names: Vec<(String, String, bool)>,
    streaks: Vec<Streak>,
    sel: Option<usize>,
    hover: Option<(usize, usize)>,
}

impl Paint {
    fn paint(&self, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Hit {
        let (g, n) = (&self.grid, self.names.len());
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if n == 0 || w < LEFT + 80.0 {
            return Hit::default();
        }
        let (cw, rh) = (col_w(w, g), h / n as f32);
        let wide = cw * g.cols as f32;
        let at = |x: f32, y: f32| point(b.origin.x + px(x), b.origin.y + px(y));
        let seen = window.content_mask().bounds;
        let sub: Hsla = rgb(pal::SUB).into();
        let gap = if cw > 5.0 { 1.0 } else { 0.0 };
        for r in 0..n {
            let y = r as f32 * rh;
            // 見えている行だけを描く（何千ロットでも止めない）
            if b.origin.y + px(y + rh) < seen.top() || b.origin.y + px(y) > seen.bottom() {
                continue;
            }
            let i = n - 1 - r;
            let (day, no, bad) = &self.names[i];
            let on = self.hover.is_some_and(|h| h.0 == r);
            window.paint_quad(fill(
                Bounds::new(at(LEFT, y), size(px(wide), px(rh - 1.0))),
                rgb(if on { pal::ACCBG } else { pal::SURFACE_2 }),
            ));
            // 日付は変わった行だけ濃く（日の切れ目が分かる）
            let first = r == 0 || self.names[i + 1].0.get(..5) != day.get(..5);
            let ink: Hsla = if first || on { rgb(pal::TXT).into() } else { sub };
            text(window, cx, day, at(4.0, y + rh / 2.0 + 4.0), ink, first, TextAlign::Left);
            text(window, cx, no, at(LEFT - 8.0, y + rh / 2.0 + 4.0), if *bad { rgb(pal::NG).into() } else { ink }, false, TextAlign::Right);
            for (c, &v) in g.rows[i].iter().enumerate() {
                if let Some(color) = shade(v, g.max) {
                    let r = Bounds::new(at(LEFT + c as f32 * cw, y), size(px((cw - gap).max(1.0)), px(rh - 1.0)));
                    window.paint_quad(fill(r, rgb(color)));
                }
            }
        }
        for (k, s) in self.streaks.iter().enumerate() {
            let quiet = self.sel.is_some_and(|x| x != k);
            let (x0, x1) = ((s.x0 / g.step) as f32 * cw, (s.x1 / g.step) as f32 * cw);
            let (y0, y1) = ((n - 1 - s.to) as f32 * rh, (n - s.from) as f32 * rh);
            let line: Hsla = rgb(col::PAIR).into();
            let r = Bounds::new(at(LEFT + x0 - 3.0, y0 - 1.0), size(px(x1 - x0 + 5.0), px(y1 - y0 + 1.0)));
            window.paint_quad(quad(
                r,
                px(3.),
                gpui::transparent_black(),
                px(if self.sel == Some(k) { 3. } else { 2. }),
                line.opacity(if quiet { 0.25 } else { 1.0 }),
                BorderStyle::Solid,
            ));
            // 番号は枠の右上（一覧の札と同じ番号）
            let c = at(LEFT + x1 + 12.0, y0 + 9.0);
            let ink: Hsla = rgb(BADGE).into();
            let r = Bounds::new(point(c.x - px(8.), c.y - px(8.)), size(px(16.), px(16.)));
            window.paint_quad(fill(r, ink.opacity(if quiet { 0.35 } else { 1.0 })).corner_radii(px(8.)));
            text(window, cx, &(k + 1).to_string(), point(c.x, c.y + px(4.)), rgb(pal::PANE).into(), true, TextAlign::Center);
        }
        // 矢印で選べる物として、行を 1 つずつ届ける（初めは、いちばん上＝新しいロット）
        for r in 0..n {
            let row = Bounds::new(at(0.0, r as f32 * rh), size(px(LEFT + wide), px(rh - 1.0)));
            crate::keys::place(("pv-row", r), row, Spot::default().first(r == 0), window);
        }
        if let Some((r, c)) = self.hover.filter(|h| h.1 < g.cols) {
            let q = Bounds::new(at(LEFT + c as f32 * cw - 1.0, r as f32 * rh - 1.0), size(px(cw + 2.0), px(rh + 1.0)));
            window.paint_quad(quad(q, px(0.), gpui::transparent_black(), px(2.), rgb(pal::TXT), BorderStyle::Solid));
        }
        Hit { b: Some(b), cw, rh, cols: g.cols, rows: n }
    }
}

impl Render for PosView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keys = crate::keys::pane(crate::keys::CENTER);
        let root =
            div().id("posview").relative().child(keys).flex().flex_col().flex_1().min_h_0().bg(rgb(pal::PANE)).child(self.bar(window, cx));
        if self.lots.iter().all(|l| l.v.is_none()) {
            return root.child(empty(match &self.err {
                Some(e) => format!("読めません: {e}"),
                None if self.lots.len() >= self.total => "この範囲に、欠陥データのあるロットがありません".into(),
                None => "欠陥の位置を読んでいます…".into(),
            }));
        }
        root.child(div().flex().flex_1().min_h_0().child(self.chart(cx)).child(self.list(cx)))
            .child(
                hint("縦の筋＝同じ幅位置に続く欠陥（設備に原因があるときの出方）・升目に指を乗せると件数・押すとそのロットを開く")
                    .flex_none()
                    .px(u(12.))
                    .py(u(6.))
                    .border_t_1()
                    .border_color(rgb(pal::LINE)),
            )
            .children(self.pop())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shades_grow_with_the_count() {
        assert_eq!(shade(0, 9), None);
        assert_eq!((shade(1, 9), shade(9, 9)), (Some(RAMP[0]), Some(RAMP[5])));
        assert!(shade(2, 9) != shade(1, 9), "1 件と 2 件は見分けられる");
        assert_eq!(shade(1, 1), Some(RAMP[0]));
    }

    #[test]
    fn a_pointed_cell_is_found() {
        let b = Bounds::new(point(px(10.), px(20.)), size(px(LEFT + 200.), px(100.)));
        let h = Hit { b: Some(b), cw: 10.0, rh: 20.0, cols: 20, rows: 5 };
        assert_eq!(h.cell(point(px(10. + LEFT + 25.), px(65.))), Some((2, 2)));
        assert_eq!(h.cell(point(px(12.), px(25.))), Some((0, 20)), "名前の上はその行だけ");
        assert_eq!(short("2026_10_25_22_03_53"), "10/25 22:03");
    }
}
