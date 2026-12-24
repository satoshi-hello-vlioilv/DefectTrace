//! 欠陥の傾向（ロット表の「グラフ」）: 表と同じ範囲のロットの欠陥数を、ロット・日・週・月で並べ、分類・設備・材質で積む
//! （まとめ方は dt_core::trend）。数のほか、1 ロットあたり・検査長 1 km あたりでも比べられる（検査の量の多い日を悪い日と見誤らない）。
//!
//! 棒を押すと、1 ロットならそのロットを開き、まとまりならその中のロットを並べる（上の道で戻る）。
//! 分類の色は検査計の設定の色（画面のどこでも同じ）。設備・材質は、隣り合う色を見分けられる決まった順の色。

use super::{LotRef, Scope};
use crate::api::{api, q};
use crate::model::{fmt_n, model, Lot, Mode};
use crate::prefs::{pref, set_pref};
use crate::theme::{css_color, fs, mono_font, pal, u};
use crate::views::map::data::shape_of;
use crate::views::map::draw::{paint_mark, text};
use crate::views::{pins, views};
use crate::widgets::{btn_link, empty, hbar, hint, seg, seg_btn, tip, BAR_GUTTER};
use dt_core::trend::{build, kinds_of, Bin, By, Lot as TLot, Metric, Part, Split, Trend, REST};
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, rgb, size, AnyElement, App, Bounds, ClickEvent, Context, FontWeight, Hsla, MouseMoveEvent, PathBuilder,
    Pixels, Point, ScrollHandle, SharedString, Task, TextAlign, Window,
};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

/// 1 度に読むロットの数（DETECT_INFO を読むので小さく。読めた分から描く）
const BATCH: usize = 20;
/// 設備・材質の色（この順で、隣り合う色の見分けを確かめてある）。「ほか」は灰
const HUES: [u32; 8] = [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647];
const MARKS: [&str; 5] = ["●", "▲", "■", "★", "▼"];
const GREY: u32 = 0x9aa3ad;
/// 平均の字を置く右の余白
const AVG_W: f32 = 48.0;
/// 棒の太さの上限・1 本の場所の最小（これより狭くなるなら横に送る）
const BAR_MAX: f32 = 24.0;
const SLOT_MIN: f32 = 9.0;
const SLOT_MAX: f32 = 110.0;
/// 棒がこの数までなら、全部の棒に値を添える
const LABEL_ALL: usize = 8;

const BYS: [(&str, &str, By); 4] =
    [("lot", "ロット", By::Lot), ("day", "日", By::Day), ("week", "週", By::Week), ("month", "月", By::Month)];
const SPLITS: [(&str, &str, Split); 3] = [("kind", "分類", Split::Kind), ("eq", "設備", Split::Eq), ("mat", "材質", Split::Material)];
const METRICS: [(&str, &str, Metric); 3] =
    [("count", "件数", Metric::Count), ("lot", "1 ロットあたり", Metric::PerLot), ("km", "1 km あたり", Metric::PerKm)];

/// 棒の位置（描いたときに覚え、指した棒を引く）。
#[derive(Default)]
struct Hit {
    b: Option<Bounds<Pixels>>,
    left: f32,
    slot: f32,
    n: usize,
}

impl Hit {
    fn bin(&self, p: Point<Pixels>) -> Option<usize> {
        let b = self.b.filter(|b| b.contains(&p))?;
        let x = f32::from(p.x - b.origin.x) - self.left;
        (x >= 0.0 && self.slot > 0.0).then(|| (x / self.slot) as usize).filter(|i| *i < self.n)
    }
}

pub struct TrendView {
    scope: String,
    gen: u64,
    lots: Vec<TLot>,
    /// 読む予定の数（設備で比べるときは、ほかの設備の分も）
    total: usize,
    failed: usize,
    err: Option<String>,
    /// ほかの設備も読んだ（設備で比べるときだけ。ほかの分け方では範囲の設備だけを数える）
    peers: bool,
    /// 読んだときの、表のロットの数（表が読み直されて変わったら、こちらも読み直す）
    asked: usize,
    /// 次に読むときは、覚えを使わない
    again: bool,
    by: Option<By>,
    split: Split,
    metric: Metric,
    /// 外した凡例（名前）
    off: HashSet<String>,
    /// 棒を押して降りたまとまり（名前と、ロットの場所）
    drill: Option<(String, Vec<String>)>,
    trend: Option<Arc<Trend>>,
    hover: Option<(usize, Point<Pixels>)>,
    hit: Rc<RefCell<Hit>>,
    scroll: ScrollHandle,
    /// 作り直した後の最初の描画で、新しい側（右の端）を出す
    to_end: Rc<Cell<bool>>,
    task: Option<Task<()>>,
}

impl TrendView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let find = |k: &str| pref::<String>(cx, k).unwrap_or_default();
        let split = SPLITS.iter().find(|s| s.0 == find("trendSplit")).map_or(Split::Kind, |s| s.2);
        let metric = METRICS.iter().find(|s| s.0 == find("trendMetric")).map_or(Metric::Count, |s| s.2);
        TrendView {
            scope: String::new(),
            gen: 0,
            lots: vec![],
            total: 0,
            failed: 0,
            err: None,
            peers: false,
            asked: 0,
            again: false,
            by: None,
            split,
            metric,
            off: HashSet::new(),
            drill: None,
            trend: None,
            hover: None,
            hit: Rc::default(),
            scroll: ScrollHandle::new(),
            to_end: Rc::new(Cell::new(true)),
            task: None,
        }
    }

    /// 次に出すときに読み直す（表の「読み直す」）。
    pub(super) fn stale(&mut self) {
        self.asked = 0;
        self.again = true;
    }

    /// 表の範囲のロットを読む（同じ範囲を読んであれば何もしない）。
    pub(super) fn show(&mut self, scope: &Scope, lots: &[LotRef], cx: &mut Context<Self>) {
        let peers = self.split == Split::Eq;
        if self.scope == scope.path && self.peers == peers && self.asked == lots.len() && self.err.is_none() {
            return;
        }
        if self.scope != scope.path {
            self.by = None;
        }
        self.scope = scope.path.clone();
        self.peers = peers;
        self.asked = lots.len();
        self.gen += 1;
        let gen = self.gen;
        self.lots.clear();
        self.off.clear();
        self.drill = None;
        self.trend = None;
        self.err = None;
        self.hover = None;
        self.failed = 0;
        self.total = lots.len();
        let mut all: Vec<(String, String)> = lots.iter().map(|l| (scope.eq.clone(), l.path.clone())).collect();
        let others: Vec<(String, String)> =
            if peers { views(cx).tree.read(cx).peers(&scope.path).into_iter().filter(|p| p.1 != scope.path).collect() } else { vec![] };
        let a = api(cx);
        let cols = columns(cx);
        let again = std::mem::take(&mut self.again);
        self.task = Some(cx.spawn(async move |this, cx| {
            for (eq, path) in others {
                // その設備に同じ年・月・日のフォルダが無ければ、ロットは無い
                let t = cx.update(|cx| a.get(cx, "/api/lots", q(&[("path", &path)])));
                let Ok(v) = t.await else { continue };
                all.extend(v["lots"].as_array().into_iter().flatten().filter_map(|l| Some((eq.clone(), l["path"].as_str()?.to_string()))));
            }
            let n = all.len();
            let _ = this.update(cx, |me, cx| {
                me.total = n;
                me.rebuild();
                cx.notify();
            });
            for chunk in all.chunks(BATCH) {
                let paths: Vec<&String> = chunk.iter().map(|x| &x.1).collect();
                let t = cx.update(|cx| a.send(cx, "POST", "/api/lotrows", json!({"paths": paths, "cols": cols, "refresh": again})));
                let r = t.await;
                let go = this.update(cx, |me, cx| {
                    if me.gen != gen {
                        return false;
                    }
                    match r {
                        Err(e) => {
                            me.failed += chunk.len();
                            me.err = Some(e);
                        }
                        Ok(v) => {
                            for (eq, p) in chunk {
                                match lot_of(eq, p, &v[p.as_str()]) {
                                    Some(l) => me.lots.push(l),
                                    None => me.failed += 1,
                                }
                            }
                        }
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

    /// 範囲の長さに合う区切り（選んでいなければ）: 40 ロットまではロットごと・45 日までは日・200 日までは週・それより長ければ月。
    fn auto(&self) -> By {
        let day = |l: &TLot| chrono::NaiveDate::parse_from_str(l.name.get(..10)?, "%Y_%m_%d").ok();
        let ds: Vec<_> = self.lots.iter().filter_map(day).collect();
        let span = ds.iter().max().zip(ds.iter().min()).map_or(0, |(a, b)| (*a - *b).num_days());
        match (self.total, span) {
            (n, _) if n <= 40 => By::Lot,
            (_, d) if d <= 45 => By::Day,
            (_, d) if d <= 200 => By::Week,
            _ => By::Month,
        }
    }

    /// 撮影: 作り物のロット 3 か月分（1 日 0〜3 ロット）を入れ、棒の 1 本に指を乗せた様子にする。
    pub(super) fn pretend(&mut self, cx: &mut Context<Self>) {
        let kinds = [("汚れ", "#2577dd", 9, "▲"), ("周期", "#c77800", 5, "★"), ("キズ", "#2a9d4b", 4, "■"), ("穴", "#dc2626", 2, "●")];
        let from = chrono::NaiveDate::from_ymd_opt(2026, 8, 1).unwrap_or_default();
        self.lots.clear();
        for i in 0..150u64 {
            let r = |k: u64| (i * 7919 + k * 104_729 + 13) % 17;
            let day = from + chrono::Days::new(i * 86 / 150);
            let name = format!("{}_{:02}_{:02}_00", day.format("%Y_%m_%d"), 6 + (i % 3) * 5, r(9) * 3);
            // 途中で周期の欠陥が増える（傾向が目に入るか）
            let up = |k: usize| if k == 1 && i > 100 { 3 } else { 1 };
            let ks = kinds.iter().enumerate().map(|(k, x)| Part {
                name: x.0.into(),
                color: x.1.into(),
                mark: x.3.into(),
                n: (x.2 * up(k) * (6 + r(k as u64)) / 10) as i64,
            });
            self.lots.push(TLot {
                path: format!("/x/{name}"),
                name,
                eq: "LS3".into(),
                lot_no: format!("L26-{i:04}"),
                material: "A5182".into(),
                len_m: Some(2000.0 + r(3) as f64 * 150.0),
                kinds: ks.collect(),
            });
        }
        (self.total, self.failed, self.by) = (self.lots.len(), 0, Some(By::Day));
        self.rebuild();
        // 61 本目の棒の上（縦軸の字 38.5px と右の余白 AVG_W を除いた幅に 86 本）
        let b = self.scroll.bounds();
        let x = b.left() + px(38.5) + (b.size.width - px(38.5 + AVG_W)) * (60.5 / 86.0);
        self.hover = Some((60, point(x, b.center().y)));
        cx.notify();
    }

    fn by_now(&self) -> By {
        if self.drill.is_some() {
            By::Lot
        } else {
            self.by.unwrap_or_else(|| self.auto())
        }
    }

    fn picked(&self) -> Vec<TLot> {
        match &self.drill {
            Some((_, ps)) => self.lots.iter().filter(|l| ps.contains(&l.path)).cloned().collect(),
            None => self.lots.clone(),
        }
    }

    fn rebuild(&mut self) {
        self.hover = None;
        self.to_end.set(true);
        self.trend = (!self.lots.is_empty()).then(|| Arc::new(build(&self.picked(), self.by_now(), self.split)));
    }

    fn click(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = self.trend.clone() else { return };
        let ls = self.picked();
        let Some(b) = t.bins.get(i) else { return };
        match &b.lots[..] {
            [] => {}
            [one] => {
                let lot = Lot::from_path(&ls[*one].path, &ls[*one].eq);
                model(cx).update(cx, |m, cx| {
                    m.set_mode(Mode::Images, cx);
                    m.open_lot(lot, cx);
                });
            }
            many => {
                self.drill = Some((b.label.clone(), many.iter().map(|&k| ls[k].path.clone()).collect()));
                self.rebuild();
                cx.notify();
            }
        }
    }

    // ------------------------------------------------------------ 描く
    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lab = |t: &'static str| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(t);
        let grp = || div().flex().flex_none().items_center().gap(u(6.));
        let now = self.by_now();
        let drilled = self.drill.is_some();
        let by = seg().children(BYS.iter().enumerate().map(|(i, &(k, name, v))| {
            seg_btn(SharedString::from(format!("tr-by-{k}")), name, now == v).when(i == 0, |d| d.border_l_0()).on_click(cx.listener(
                move |me, _, _, cx| {
                    me.drill = None;
                    me.by = Some(v);
                    me.rebuild();
                    cx.notify();
                },
            ))
        }));
        let split = seg().children(SPLITS.iter().enumerate().map(|(i, &(k, name, v))| {
            seg_btn(SharedString::from(format!("tr-sp-{k}")), name, self.split == v)
                .when(i == 0, |d| d.border_l_0())
                .when(v == Split::Eq, |d| d.tooltip(tip("ほかの設備の、同じ年・月・日のロットも読んで比べる")))
                .on_click(cx.listener(move |me, _, _, cx| {
                    me.split = v;
                    me.off.clear();
                    set_pref(cx, "trendSplit", k);
                    me.rebuild();
                    cx.notify();
                }))
        }));
        let metric = seg().children(METRICS.iter().enumerate().map(|(i, &(k, name, v))| {
            seg_btn(SharedString::from(format!("tr-me-{k}")), name, self.metric == v)
                .when(i == 0, |d| d.border_l_0())
                .when(v == Metric::PerKm, |d| d.tooltip(tip("検査長 1 km あたりの欠陥数（検査長の分からないロットは除く）")))
                .on_click(cx.listener(move |me, _, _, cx| {
                    me.metric = v;
                    set_pref(cx, "trendMetric", k);
                    cx.notify();
                }))
        }));
        let done = self.lots.len() + self.failed;
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(u(16.))
            .gap_y(u(6.))
            .px(u(12.))
            .py(u(8.))
            .child(grp().child(lab("横の区切り")).child(by))
            .child(grp().child(lab("縦の数")).child(metric))
            .child(grp().child(lab("色で分ける")).child(split))
            .child(div().flex_1())
            .when(done < self.total, |d| {
                d.child(div().text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD).whitespace_nowrap().child(format!(
                    "読んでいます {} / {} ロット",
                    fmt_n(done as u64),
                    fmt_n(self.total as u64)
                )))
            })
            .when(done >= self.total && self.failed > 0, |d| {
                d.child(
                    div()
                        .text_color(rgb(pal::WARN_INK))
                        .whitespace_nowrap()
                        .child(format!("⚠ 欠陥データを読めない {} ロットは入っていません", self.failed)),
                )
            })
            .when(drilled, |d| {
                let name = self.drill.as_ref().map(|x| x.0.clone()).unwrap_or_default();
                d.child(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(u(8.))
                        .child(btn_link("tr-back", "‹ 範囲の全体へ戻る").text_color(rgb(pal::ACC)).on_click(cx.listener(|me, _, _, cx| {
                            me.drill = None;
                            me.rebuild();
                            cx.notify();
                        })))
                        .child(div().font_weight(FontWeight::BOLD).child(format!("{name} のロット"))),
                )
            })
    }

    fn legend(&self, t: &Trend, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<AnyElement> = t
            .series
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let off = self.off.contains(&s.key);
                let key = s.key.clone();
                div()
                    .id(("tr-lg", i))
                    .flex()
                    .items_center()
                    .gap(u(5.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_size(u(fs::SM))
                    .when(off, |d| d.opacity(0.45).line_through())
                    .tooltip(tip(if off { "押すと戻す" } else { "押すと外す（残した物だけで比べる）" }))
                    .on_click(cx.listener(move |me, _, _, cx| {
                        if !me.off.remove(&key) {
                            me.off.insert(key.clone());
                        }
                        cx.notify();
                    }))
                    .child(sign(t, i))
                    .child(s.name.clone())
                    .child(div().font_family(mono_font()).text_color(rgb(pal::SUB)).child(fmt_n(s.total as u64)))
                    .into_any_element()
            })
            .collect();
        div().flex().flex_none().flex_wrap().gap_x(u(16.)).gap_y(u(4.)).px(u(12.)).pb(u(4.)).children(items)
    }

    fn shown(&self, t: &Trend) -> Vec<usize> {
        (0..t.series.len()).filter(|&i| !self.off.contains(&t.series[i].key)).collect()
    }

    fn chart(&self, t: Arc<Trend>, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (hit, h2, h3) = (self.hit.clone(), self.hit.clone(), self.hit.clone());
        let (shown, metric, hover) = (self.shown(&t), self.metric, self.hover.map(|h| h.0));
        // 多いときは横に送る（棒を細くしすぎて、指せない・読めない にしない）。初めは新しい側を出し、縦軸と平均の字は送っても残す
        let min_w = 70.0 + t.bins.len() as f32 * SLOT_MIN;
        if self.to_end.get() {
            let (s, to_end) = (self.scroll.clone(), self.to_end.clone());
            window.on_next_frame(move |w, _| {
                if s.bounds().size.width > px(0.) {
                    to_end.set(false);
                    s.set_offset(point(-s.max_offset().x, px(0.)));
                    w.refresh();
                }
            });
        }
        // 送れるときだけ、下に送りの棒と、その分の空きを出す（日付の字に重ねない）
        let long = self.scroll.max_offset().x > px(0.);
        let chart = div().id("tr-scroll").flex_1().min_h(u(160.)).w_full().overflow_x_scroll().track_scroll(&self.scroll).child(
            div()
                .id("tr-chart")
                .h_full()
                .w_full()
                .min_w(px(min_w))
                .when(long, |d| d.pb(px(BAR_GUTTER)))
                .cursor_pointer()
                .child(canvas(|_, _, _| {}, move |b, _, w, cx| *hit.borrow_mut() = paint(b, &t, &shown, metric, hover, w, cx)).size_full())
                .on_mouse_move(cx.listener(move |me, e: &MouseMoveEvent, _, cx| {
                    let h = h2.borrow().bin(e.position);
                    if h != me.hover.map(|x| x.0) {
                        me.hover = h.map(|i| (i, e.position));
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(|me, on: &bool, _, cx| {
                    if !*on && me.hover.take().is_some() {
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |me, e: &ClickEvent, _, cx| {
                    let i = h3.borrow().bin(e.position());
                    if let Some(i) = i {
                        me.click(i, cx);
                    }
                })),
        );
        div().flex().flex_col().flex_1().min_w_0().min_h_0().relative().child(chart).when(long, |d| d.child(hbar(&self.scroll)))
    }

    /// 指した棒の内訳。
    fn pop(&self, t: &Trend) -> Option<AnyElement> {
        let (i, at) = self.hover?;
        let b = t.bins.get(i)?;
        let shown = self.shown(t);
        let mut rows: Vec<(usize, f64)> = shown.iter().filter_map(|&k| Some((k, b.value(k, self.metric)?))).filter(|x| x.1 > 0.0).collect();
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        let act = match b.lots.len() {
            0 => "ロットはありません",
            1 => "押す＝このロットを開く",
            _ => "押す＝この中のロットを並べる",
        };
        let line = |c: Option<usize>, k: String, v: String, bold: bool| {
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .when(bold, |d| d.font_weight(FontWeight::BOLD))
                .child(div().flex_none().w(u(12.)).children(c.map(|i| sign(t, i))))
                .child(div().flex_1().whitespace_nowrap().child(k))
                .child(div().font_family(mono_font()).pl(u(16.)).child(v))
        };
        let total = b.total(&shown, self.metric).map(num).unwrap_or_else(|| "—".into());
        let body = div()
            .flex()
            .flex_col()
            .gap(u(3.))
            .min_w(u(200.))
            .p(u(10.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .text_size(u(fs::SM))
            .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::MD)).child(b.label.clone()))
            .child(line(None, format!("合計（{}）", unit(self.metric)), total, true))
            .children(rows.into_iter().map(|(k, v)| line(Some(k), t.series[k].name.clone(), num(v), false)))
            .child(div().text_color(rgb(pal::SUB)).child(foot(b)))
            .child(div().text_color(rgb(pal::SUB)).text_size(u(fs::XS)).child(act));
        let left = at.x > self.scroll.bounds().center().x;
        Some(
            // 棒は下から伸びるので上へ、左右は図の広く空いている側へ出す（比べたい隣の棒を隠しにくい）
            gpui::deferred(
                gpui::anchored()
                    .anchor(if left { gpui::Anchor::BottomRight } else { gpui::Anchor::BottomLeft })
                    .snap_to_window_with_margin(px(8.))
                    .position(point(at.x + px(if left { -16. } else { 16. }), at.y - px(12.)))
                    .child(body),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

/// 棒の素性: ロットの数と検査長。
fn foot(b: &Bin) -> String {
    let mut s = format!("{} ロット", b.lots.len());
    if b.len_m > 0.0 {
        s += &format!("・検査長 {:.1} km", b.len_m / 1000.0);
    }
    if b.no_len > 0 {
        s += &format!("（検査長が不明 {}）", b.no_len);
    }
    s
}

fn unit(m: Metric) -> &'static str {
    match m {
        Metric::Count => "件",
        Metric::PerLot => "件/ロット",
        Metric::PerKm => "件/km",
    }
}

/// 数の字（整数は 3 桁区切り・小さい数は小数）。
fn num(v: f64) -> String {
    if v >= 100.0 || v.fract() == 0.0 {
        fmt_n(v.round() as u64)
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// 名前の順の番号（色と記号の決まっていない物〈設備・材質〉に当てる。数の順が変わっても、同じ物は同じ見た目のまま）。
fn nth(t: &Trend, i: usize) -> usize {
    t.series.iter().filter(|x| x.key != REST && x.key < t.series[i].key).count()
}

fn color_of(t: &Trend, i: usize) -> Hsla {
    let s = &t.series[i];
    if s.key == REST {
        return rgb(GREY).into();
    }
    css_color(&s.color).unwrap_or_else(|| rgb(HUES[nth(t, i) % HUES.len()]).into())
}

/// 記号（色だけで見分けさせない）。
fn mark_of(t: &Trend, i: usize) -> &str {
    let s = &t.series[i];
    match s.mark.as_str() {
        _ if s.key == REST => "◆",
        "" => MARKS[nth(t, i) % MARKS.len()],
        m => m,
    }
}

/// 凡例と内訳の見本（色と記号）。
fn sign(t: &Trend, i: usize) -> gpui::Div {
    div().flex_none().w(u(12.)).text_center().text_color(color_of(t, i)).child(SharedString::from(mark_of(t, i).to_string()))
}

/// 縦軸の目盛りの幅（1・2・5 の倍数。およそ 4 段）。
fn step(max: f64) -> f64 {
    let raw = (max / 4.0).max(1e-9);
    let p = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0].iter().map(|k| k * p).find(|s| *s >= raw - 1e-12).unwrap_or(raw)
}

fn paint(b: Bounds<Pixels>, t: &Trend, shown: &[usize], metric: Metric, hover: Option<usize>, window: &mut Window, cx: &mut App) -> Hit {
    const TOP: f32 = 26.0;
    // ロットごとの棒は、名前（時刻）の下に日付の段を足す
    let days = t.bins.first().is_some_and(|b| b.short.contains(':'));
    let bot = if days { 40.0 } else { 24.0 };
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let n = t.bins.len();
    if n == 0 || w < 80.0 || h < 80.0 {
        return Hit::default();
    }
    let o = b.origin;
    let at = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
    let sub: Hsla = rgb(pal::SUB).into();
    let txt: Hsla = rgb(pal::TXT).into();
    let vals: Vec<Option<f64>> = t.bins.iter().map(|b| b.total(shown, metric)).collect();
    let top = vals.iter().flatten().copied().fold(0.0, f64::max);
    let st = step(top.max(1.0));
    let max = (top / st).ceil().max(1.0) * st;
    // 縦軸の字の幅に合わせて左を空ける
    let left = 16.0 + num(max).chars().count() as f32 * 7.5;
    // 平均（ロットのある区切りだけ）。右の余白に字を置く
    let have: Vec<f64> = vals.iter().zip(&t.bins).filter(|(_, b)| !b.lots.is_empty()).filter_map(|(v, _)| *v).collect();
    let avg = (have.len() >= 3).then(|| have.iter().sum::<f64>() / have.len() as f64);
    let right = if avg.is_some() { AVG_W } else { 12.0 };
    let ph = h - TOP - bot;
    let y = |v: f64| TOP + ph - (v / max) as f32 * ph;
    // 横に送っているときに見えている左と右（縦軸の字と平均の字は、いつも見える所に置く）
    let seen = window.content_mask().bounds;
    let (v0, v1) = (f32::from(seen.left() - o.x).max(0.0), f32::from(seen.right() - o.x).min(w));
    let mut v = 0.0;
    while v <= max + st * 0.01 {
        let r = Bounds::new(at(left, y(v)), size(px(w - left - right), px(1.)));
        window.paint_quad(fill(r, rgb(if v == 0.0 { pal::FAINT } else { pal::LINE2 })));
        v += st;
    }
    // 少ないときは左に寄せる（間が空きすぎて、見比べにくくならないように）
    let slot = ((w - left - right) / n as f32).min(SLOT_MAX);
    let bw = (slot * 0.72).clamp(2.0, BAR_MAX);
    if let Some(i) = hover {
        window.paint_quad(fill(Bounds::new(at(left + i as f32 * slot, TOP), size(px(slot), px(ph))), rgb(pal::ACCBG)));
    }
    // いちばん高い棒（値を添える。棒が少なければ全部に添える）
    let peak = vals.iter().enumerate().filter_map(|(i, v)| Some((i, (*v)?))).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
    // 名前は、重ならない間隔で間引く
    let widest =
        t.bins.iter().map(|b| b.short.chars().map(|c| if c.is_ascii() { 6.6 } else { 12.0 }).sum::<f32>()).fold(0.0, f32::max) + 10.0;
    let every = (widest / slot).ceil().max(1.0) as usize;
    for (i, bin) in t.bins.iter().enumerate() {
        let x = left + i as f32 * slot + (slot - bw) / 2.0;
        let mid = left + (i as f32 + 0.5) * slot;
        let mut base = 0.0;
        let parts: Vec<(usize, f64)> = shown.iter().filter_map(|&k| Some((k, bin.value(k, metric)?))).filter(|p| p.1 > 0.0).collect();
        for (j, &(k, v)) in parts.iter().enumerate() {
            let (y0, y1) = (y(base), y(base + v));
            // 積んだ物の間は地の色で 2px 空ける（細すぎる物は空けない）
            let gap = if j > 0 && y0 - y1 > 4.0 { 2.0 } else { 0.0 };
            let r = Bounds::new(at(x, y1), size(px(bw), px((y0 - y1 - gap).max(1.0))));
            let mut q = fill(r, color_of(t, k));
            if j + 1 == parts.len() {
                q = q.corner_radii(gpui::Corners { top_left: px(3.), top_right: px(3.), ..Default::default() });
            }
            window.paint_quad(q);
            // 入る大きさなら、棒の中に記号（凡例・MAP と同じ形）を白で置く
            let r = (bw * 0.36).min(4.5);
            if bw >= 6.0 && y0 - y1 >= r * 2.0 + 5.0 {
                let (my, white) = ((y0 + y1 - gap) / 2.0, rgb(pal::PANE).into());
                paint_mark(window, shape_of(mark_of(t, k)), mid, my, r, white, 1.0, "fill", 0.0, o, None);
            }
            base += v;
        }
        match vals[i] {
            Some(v) if (n <= LABEL_ALL || peak.is_some_and(|p| p.0 == i)) && v > 0.0 => {
                // 目盛りの線に字が重ならないよう、字の地を敷く
                let t = num(v);
                let half = t.chars().count() as f32 * 4.0 + 2.0;
                window.paint_quad(fill(Bounds::new(at(mid - half, y(v) - 17.0), size(px(half * 2.0), px(15.0))), rgb(pal::PANE)));
                text(window, cx, &t, at(mid, y(v) - 5.0), txt, true, TextAlign::Center)
            }
            // ロットはあるのに比べられない（検査長が分からない）
            None if !bin.lots.is_empty() => text(window, cx, "—", at(mid, TOP + ph - 5.0), sub, false, TextAlign::Center),
            _ => {}
        }
        if i % every == 0 {
            text(window, cx, &bin.short, at(mid, h - bot + 16.0), sub, false, TextAlign::Center);
        }
        let day = |b: &Bin| b.label.get(5..10).unwrap_or("").to_string();
        if days && (i == 0 || day(&t.bins[i - 1]) != day(bin)) {
            // 日付は、その日の棒の並びの真ん中に
            let len = t.bins[i..].iter().take_while(|b| day(b) == day(bin)).count();
            text(window, cx, &day(bin), at(left + (i as f32 + len as f32 / 2.0) * slot, h - 6.0), txt, true, TextAlign::Center);
            if i > 0 {
                let r = Bounds::new(at(left + i as f32 * slot, TOP + ph), size(px(1.), px(bot - 2.0)));
                window.paint_quad(fill(r, rgb(pal::FAINT)));
            }
        }
    }
    if let Some(avg) = avg {
        let mut p = PathBuilder::stroke(px(1.5)).dash_array(&[px(6.), px(4.)]);
        p.move_to(at(left, y(avg)));
        p.line_to(at(w - right, y(avg)));
        if let Ok(p) = p.build() {
            window.paint_path(p, sub);
        }
        // 字は点線の右の端に（横に送っているときは、地の色で下の棒を隠してから）
        if v1 < w {
            window.paint_quad(fill(Bounds::new(at(v1 - right, 0.0), size(px(right), px(h))), rgb(pal::PANE)));
        }
        text(window, cx, "平均", at(v1 - right + 6.0, y(avg) - 3.0), sub, true, TextAlign::Left);
        text(window, cx, &num(avg), at(v1 - right + 6.0, y(avg) + 12.0), sub, true, TextAlign::Left);
    }
    // 縦軸の字（送っているときは、地の色で下の棒を隠してから）
    if v0 > 0.0 {
        window.paint_quad(fill(Bounds::new(at(v0, 0.0), size(px(left - 2.0), px(h))), rgb(pal::PANE)));
    }
    text(window, cx, unit(metric), at(v0 + left - 6.0, 12.0), sub, false, TextAlign::Right);
    let mut v = 0.0;
    while v <= max + st * 0.01 {
        text(window, cx, &num(v), at(v0 + left - 6.0, y(v) + 4.0), sub, false, TextAlign::Right);
        v += st;
    }
    Hit { b: Some(b), left, slot, n }
}

/// 読む列: 分類ごとの数・検査長（m）・ロットNo・材質（表示項目の既定と同じ項目。名前や置き場を替えても変わらない）。
fn columns(cx: &App) -> Vec<Value> {
    let ini = dt_core::pins::defaults();
    let of = |id: &str| {
        let p = ini.iter().find(|p| p["id"] == id).cloned().unwrap_or_default();
        json!({"file": p["file"], "key": p["key"], "scale": p["scale"]})
    };
    vec![json!({"file": "@class", "key": "*"}), of("d_s_len"), lot_no_col(cx), of("d_s_mat")]
}

/// ロットNo の列（利用者が直した表示項目があればその項目）。
pub(super) fn lot_no_col(cx: &App) -> Value {
    let col = |p: &Value| json!({"file": p["file"], "key": p["key"], "scale": p["scale"]});
    let mine = model(cx).read(cx).pins.iter().find(|p| pins::is_lot_no_pin(p)).map(|p| json!({"file": p["file"], "key": p["key"]}));
    mine.unwrap_or_else(|| dt_core::pins::defaults().iter().find(|p| p["id"] == "d_s_lot").map(col).unwrap_or_default())
}

fn lot_of(eq: &str, path: &str, v: &Value) -> Option<TLot> {
    let s = |i: usize| match &v[i] {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        o => o.to_string(),
    };
    v[0].as_str()?;
    Some(TLot {
        path: path.into(),
        name: Lot::from_path(path, eq).name,
        eq: eq.into(),
        lot_no: s(2),
        material: s(3),
        len_m: s(1).parse().ok(),
        kinds: kinds_of(&s(0)),
    })
}

impl Render for TrendView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().id("trend").flex().flex_col().flex_1().min_h_0().bg(rgb(pal::PANE)).child(self.bar(cx));
        let done = self.lots.len() + self.failed >= self.total;
        let Some(t) = self.trend.clone() else {
            let msg = match &self.err {
                Some(e) => format!("読めません: {e}"),
                None if done => "この範囲に、欠陥データのあるロットがありません".into(),
                None => "欠陥の数を読んでいます…".into(),
            };
            return root.child(empty(msg));
        };
        let none = t.series.is_empty();
        root.child(self.legend(&t, cx))
            .when(none, |d| d.child(empty("この範囲のロットに、欠陥はありません")))
            .when(!none, |d| d.child(div().flex().flex_1().min_h_0().px(u(8.)).child(self.chart(t.clone(), window, cx))))
            .child(
                hint("棒に指を乗せると内訳・押すとそのロット（まとまりなら中のロット）・凡例を押すと外せます")
                    .flex_none()
                    .px(u(12.))
                    .pb(u(8.)),
            )
            .children(self.pop(&t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_axis_steps_are_round() {
        for (max, want) in [(7.0, 2.0), (100.0, 50.0), (43.0, 20.0), (3.0, 1.0), (1.0, 0.5)] {
            assert!((step(max) - want).abs() < 1e-9, "{max} → {}", step(max));
        }
        assert_eq!((num(1234.0), num(12.34), num(3.0), num(0.256)), ("1,234".into(), "12.3".into(), "3".into(), "0.26".to_string()));
    }

    #[test]
    fn a_row_of_the_table_becomes_a_lot() {
        let v = json!(["[[\"1\",\"穴\",\"#f00\",3]]", 3021.5, "L1", null]);
        let l = lot_of("LS3", "/x/2026_10_25_22_03_53", &v).unwrap();
        assert_eq!((l.len_m, l.lot_no.as_str(), l.material.as_str(), l.kinds[0].n), (Some(3021.5), "L1", "", 3));
        assert!(lot_of("LS3", "/x", &json!([null, null, null, null])).is_none(), "欠陥データを読めないロット");
    }

    #[test]
    fn colors_follow_the_name_not_the_rank() {
        let s = |k: &str, n| dt_core::trend::Series { key: k.into(), name: k.into(), color: String::new(), mark: String::new(), total: n };
        let a = Trend { series: vec![s("A5182", 9), s("A3104", 1)], bins: vec![] };
        let b = Trend { series: vec![s("A3104", 9), s("A5182", 1)], bins: vec![] };
        assert_eq!(color_of(&a, 0), color_of(&b, 1));
    }
}
