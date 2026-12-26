//! 機能ブロックの配置（版 4.14 の layout-view.js。形は 3 回の案出しと別のエージェントの採点で G3 に決めた:
//! program/tools/proposals/2026-11-02-layout*）。
//!
//! 欄（左・左の 2 列目・右）の中に、ブロック（ロット tree・仕分け cls・画像情報 img・MAP map・ロット情報 lot）が上から並ぶ。
//! - 見出し: ⠿（つかんでほかの欄・上下へ移す）・▾ 名前（押すとたたむ）・数・⋯（移せる先・たたむ・高さを戻す）
//! - ブロックの間の境目をドラッグで高さ（隣の 2 つの比率を変える。ダブルクリックで元の高さ）
//! - 見出しの帯の「▥ 配置 ▾」: 欄の数（左・中・右／左2列・中・右／左・中／中・右）・よく使う形（標準・仕分けを広く・画像を大きく）・元に戻す
//!
//! 配置はこの PC に残す（prefs の dtLayout。版 4.14 の localStorage と同じ形）。欄の幅は w_<欄>。

use crate::keys::{KeySpot, Spot};
use crate::model::{model, View};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::views::{views, Scene};
use crate::widgets::{tip, Squeeze};
use gpui::prelude::*;
use gpui::{
    div, px, rgb, AnyElement, App, AppContext, ClickEvent, Context, Entity, FontWeight, Global, MouseButton, Pixels, Point, SharedString,
    Window,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 欄。
pub const COLS: [&str; 3] = ["left", "col2", "right"];
/// 欄の名前（⋯ のメニュー）。
fn col_name(c: &str) -> &'static str {
    match c {
        "left" => "左の欄",
        "col2" => "左の 2 列目",
        _ => "右の欄",
    }
}
/// ブロック（見出しの名前）。
pub const BLOCKS: [(&str, &str); 5] = [("tree", "ロット"), ("cls", "仕分け"), ("img", "画像情報"), ("map", "MAP"), ("lot", "ロット情報")];

pub fn block_title(id: &str) -> &'static str {
    BLOCKS.iter().find(|b| b.0 == id).map(|b| b.1).unwrap_or("")
}

/// ブロックの名前を 'static にする（知らない名前は None）。
fn block_id(id: &str) -> Option<&'static str> {
    BLOCKS.iter().find(|b| b.0 == id).map(|b| b.0)
}

/// 欄の数の形。
pub const MODES: [(&str, &str, &[&str]); 4] = [
    ("lcr", "左・中・右", &["left", "right"]),
    ("llcr", "左2列・中・右", &["left", "col2", "right"]),
    ("lc", "左・中", &["left"]),
    ("cr", "中・右", &["right"]),
];
/// 欄の数の絵（欄の幅。0 は中央）。
const MODE_ICON: [&[f32]; 4] = [&[14., 0., 14.], &[10., 10., 0., 14.], &[14., 0.], &[0., 14.]];

/// 標準の置き場と高さの比率。
fn home(id: &str) -> &'static str {
    match id {
        "tree" | "cls" => "left",
        _ => "right",
    }
}
fn weight(id: &str) -> f32 {
    match id {
        "tree" => 1.0,
        "cls" => 1.15,
        "img" => 0.9,
        "map" => 1.6,
        _ => 0.5,
    }
}

/// よく使う形。
const PRESETS: [(&str, &str); 3] = [("std", "標準"), ("cls", "仕分けを広く"), ("big", "画像を大きく")];

/// 配置（prefs の dtLayout と同じ形）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Layout {
    pub mode: String,
    /// 欄 → 上から並ぶブロック
    pub place: HashMap<String, Vec<String>>,
    /// ブロックの高さの比率
    pub w: HashMap<String, f32>,
    /// たたんだブロック
    pub fold: HashMap<String, bool>,
    /// 窓が低いので自動でたたんだブロック
    #[serde(default)]
    pub auto: HashMap<String, bool>,
}

impl Layout {
    /// 標準（左: ロット・仕分け／右: 画像情報・MAP・ロット情報）。窓の高さが 900px 未満ならロット情報をたたむ
    /// （画像情報と MAP に高さを回す）。
    pub fn standard(window_h: f32) -> Layout {
        let place = HashMap::from([
            ("left".to_string(), vec!["tree".to_string(), "cls".to_string()]),
            ("col2".to_string(), vec![]),
            ("right".to_string(), vec!["img".to_string(), "map".to_string(), "lot".to_string()]),
        ]);
        let w = BLOCKS.iter().map(|(k, _)| (k.to_string(), weight(k))).collect();
        let fold = if window_h < 900.0 { HashMap::from([("lot".to_string(), true)]) } else { HashMap::new() };
        Layout { mode: "lcr".into(), place, w, fold, auto: HashMap::new() }
    }

    /// よく使う形（標準・仕分けを広く・画像を大きく）と、そのときの欄の幅（変えない欄は None）。
    pub fn preset(key: &str, window_h: f32) -> (Layout, Option<HashMap<String, f32>>) {
        let mut l = Layout::standard(window_h);
        match key {
            "cls" => {
                l.mode = "llcr".into();
                l.place.insert("left".into(), vec!["tree".into()]);
                l.place.insert("col2".into(), vec!["cls".into()]);
                (l, None)
            }
            "big" => {
                l.fold = HashMap::from([("lot".to_string(), true)]);
                (l, Some(HashMap::from([("left".to_string(), 250.0), ("right".to_string(), 300.0)])))
            }
            _ => (l, None),
        }
    }

    /// 覚えた配置を読み、知らないブロック・重なりを除き、欠けたブロックは標準の置き場へ。
    pub fn sanitize(mut self, window_h: f32) -> Layout {
        let std = Layout::standard(window_h);
        if !MODES.iter().any(|m| m.0 == self.mode) {
            self.mode = std.mode.clone();
        }
        let mut seen = vec![];
        for c in COLS {
            let list: Vec<String> = self.place.get(c).cloned().unwrap_or_default();
            let mut kept = vec![];
            for id in list {
                if BLOCKS.iter().any(|b| b.0 == id) && !seen.contains(&id) {
                    seen.push(id.clone());
                    kept.push(id);
                }
            }
            self.place.insert(c.to_string(), kept);
        }
        for (id, _) in BLOCKS {
            if !seen.iter().any(|s| s == id) {
                self.place.entry(home(id).to_string()).or_default().push(id.to_string());
            }
        }
        for (k, v) in std.w {
            let ok = self.w.get(&k).is_some_and(|x| *x > 0.0);
            if !ok {
                self.w.insert(k, v);
            }
        }
        self.fold.retain(|k, v| *v && block_id(k).is_some());
        let fold = self.fold.clone();
        self.auto.retain(|k, v| *v && fold.contains_key(k));
        self
    }

    /// 出している欄（形 mode の欄）。
    pub fn shown_cols(&self) -> &'static [&'static str] {
        MODES.iter().find(|m| m.0 == self.mode).map(|m| m.2).unwrap_or(&["left", "right"])
    }

    pub fn shown(&self, col: &str) -> bool {
        self.shown_cols().contains(&col)
    }

    pub fn folded(&self, id: &str) -> bool {
        self.fold.get(id).copied().unwrap_or(false)
    }

    /// ブロックのある欄。
    pub fn where_is(&self, id: &str) -> Option<&'static str> {
        COLS.into_iter().find(|c| self.place.get(*c).is_some_and(|l| l.iter().any(|x| x == id)))
    }

    fn list(&self, col: &str) -> Vec<String> {
        self.place.get(col).cloned().unwrap_or_default()
    }

    /// 欄の数に合わせて、隠れる欄のブロックを残る欄へ寄せ、空の欄には標準でそこに置くブロックを戻す。
    pub fn fit(&mut self) {
        let vis = self.shown_cols();
        for c in COLS {
            let from = self.list(c);
            if vis.contains(&c) || from.is_empty() {
                continue;
            }
            let to = if c == "col2" || vis.contains(&"left") { "left" } else { vis[0] };
            let dest = self.list(to);
            // 左の欄のブロックが右へ寄るときは上に、それ以外は下に足す（目で見た左右の順を保つ）
            let merged = if c == "left" && to == "right" { [from, dest].concat() } else { [dest, from].concat() };
            self.place.insert(to.into(), merged);
            self.place.insert(c.into(), vec![]);
        }
        for &c in vis {
            if !self.list(c).is_empty() {
                continue;
            }
            let want: Vec<&str> = if c == "col2" { vec!["cls"] } else { BLOCKS.iter().map(|b| b.0).filter(|id| home(id) == c).collect() };
            for id in want {
                let Some(from) = self.where_is(id) else { continue };
                // 元の欄を空にしない
                if from == c || self.list(from).len() <= 1 {
                    continue;
                }
                self.place.get_mut(from).unwrap().retain(|x| x != id);
                self.place.get_mut(c).unwrap().push(id.into());
            }
        }
    }

    /// ブロックを欄 col の index 番目へ移す（None は下の端）。隠れている欄へ移すときは、その欄を出す。
    pub fn move_to(&mut self, id: &str, col: &str, index: Option<usize>) {
        let from = self.where_is(id);
        for c in COLS {
            if let Some(l) = self.place.get_mut(c) {
                l.retain(|x| x != id);
            }
        }
        let arr = self.place.entry(col.to_string()).or_default();
        let i = index.unwrap_or(arr.len()).min(arr.len());
        arr.insert(i, id.to_string());
        if !self.shown(col) {
            self.mode = if col == "col2" { "llcr" } else { "lcr" }.into();
        }
        self.fold.remove(id);
        // 元の欄で、場所が足りずに自動でたたんだブロックは、場所が空いたので開き直す
        if from.is_some_and(|f| f != col) {
            let back: Vec<String> = self.auto.keys().filter(|x| self.where_is(x) == from).cloned().collect();
            for x in back {
                self.fold.remove(&x);
                self.auto.remove(&x);
            }
        }
    }
}

/// 1 つ前の配置（「元に戻す」。欄の幅も戻す）。
#[derive(Clone)]
struct Prev {
    layout: Layout,
    widths: HashMap<String, f32>,
}

/// 高さの境目を動かしているところ（上・下のブロック・つかんだ y・そのときの高さ・比率の和・重みに依らない高さ〈ロットの札〉）。
struct Split {
    a: String,
    b: String,
    y0: f32,
    ha: Option<f32>,
    hb: Option<f32>,
    sum: f32,
    fixed: (f32, f32),
}

/// 配置の状態（画面全体で 1 つ。`layout_state(cx)`）。
pub struct LayoutState {
    pub layout: Layout,
    prev: Option<Prev>,
    /// 欄の幅（px）
    pub widths: HashMap<String, f32>,
    /// 中身を貸し出しているブロック（中央の大きな MAP を出している間の map）。たたんで見せるが、利用者の配置は変えない
    pub away: Vec<String>,
    /// つかんで移しているブロック
    dragging: Option<&'static str>,
    /// 入れる所（このブロックの上か下）
    drop_at: Option<(&'static str, bool)>,
    split: Option<Split>,
    /// ブロックの中の縦の送り（ブロックごと。中身が高さに収まらないときに送ってスクロールバーを出す。`block` が使う）
    scrolls: std::cell::RefCell<HashMap<&'static str, gpui::ScrollHandle>>,
}

#[derive(Clone)]
pub struct LayoutHandle(pub Entity<LayoutState>);
impl Global for LayoutHandle {}

pub fn layout_state(cx: &App) -> Entity<LayoutState> {
    cx.global::<LayoutHandle>().0.clone()
}

/// 欄の幅の既定（版 4.14 の style.css）と、狭めすぎない下限。
pub fn default_width(col: &str) -> f32 {
    match col {
        "left" => 340.0,
        "col2" => 300.0,
        _ => 360.0,
    }
}

impl LayoutState {
    pub fn install(window_h: f32, cx: &mut App) -> Entity<LayoutState> {
        let mut layout = pref::<Layout>(cx, "dtLayout").map(|l| l.sanitize(window_h)).unwrap_or_else(|| Layout::standard(window_h));
        layout.fit();
        let widths = COLS.iter().map(|c| (c.to_string(), pref::<f32>(cx, &format!("w_{c}")).unwrap_or(default_width(c)))).collect();
        let e = cx.new(|_| LayoutState {
            layout,
            prev: None,
            widths,
            away: vec![],
            dragging: None,
            drop_at: None,
            split: None,
            scrolls: Default::default(),
        });
        cx.set_global(LayoutHandle(e.clone()));
        e
    }

    pub fn width(&self, col: &str) -> f32 {
        self.widths.get(col).copied().unwrap_or(default_width(col))
    }

    pub fn set_width(&mut self, col: &str, w: f32, cx: &mut Context<Self>) {
        self.widths.insert(col.to_string(), w.max(180.0));
        cx.notify();
    }

    /// 欄の幅を覚える（ドラッグを放したとき）。
    pub fn save_widths(&self, cx: &mut App) {
        for (c, w) in self.widths.clone() {
            set_pref(cx, &format!("w_{c}"), w);
        }
    }

    /// 配置を変える前に 1 つ前を取っておく（「元に戻す」）。
    fn remember(&mut self) {
        self.prev = Some(Prev { layout: self.layout.clone(), widths: self.widths.clone() });
    }

    /// 欄の数に合わせ、覚え、描き直す。
    fn apply(&mut self, cx: &mut Context<Self>) {
        self.layout.fit();
        set_pref(cx, "dtLayout", &self.layout);
        cx.notify();
    }

    pub fn can_undo(&self) -> bool {
        self.prev.is_some()
    }

    /// 1 つ前の配置に戻す。
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.prev.take() {
            self.layout = p.layout;
            self.widths = p.widths;
            self.save_widths(cx);
            self.apply(cx);
        }
    }

    /// 欄の数を替える。
    pub fn set_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        self.remember();
        self.layout.mode = mode.to_string();
        self.apply(cx);
    }

    /// よく使う形にする。
    pub fn preset(&mut self, key: &str, window_h: f32, cx: &mut Context<Self>) {
        self.remember();
        let (l, widths) = Layout::preset(key, window_h);
        self.layout = l;
        if let Some(w) = widths {
            self.widths.extend(w);
            self.save_widths(cx);
        }
        self.apply(cx);
    }

    pub fn move_to(&mut self, id: &str, col: &str, index: Option<usize>, cx: &mut Context<Self>) {
        self.remember();
        self.layout.move_to(id, col, index);
        self.apply(cx);
    }

    /// 欄の中で 1 つ上（-1）・下（+1）へ。
    pub fn shift(&mut self, id: &str, d: isize, cx: &mut Context<Self>) {
        let Some(c) = self.layout.where_is(id) else { return };
        let i = self.layout.list(c).iter().position(|x| x == id).unwrap_or(0) as isize;
        self.move_to(id, c, Some((i + d).max(0) as usize), cx);
    }

    pub fn toggle_fold(&mut self, id: &str, cx: &mut Context<Self>) {
        // 貸し出し中の見出しを押したら、貸した先から戻す（中央の大きな MAP をやめて画像一覧へ）
        if self.away.iter().any(|a| a == id) {
            if id == "map" {
                let m = model(cx);
                m.update(cx, |m, cx| {
                    if m.view == View::Map {
                        m.set_view(View::Grid, cx)
                    }
                });
            }
            return;
        }
        self.remember();
        let now = self.layout.folded(id);
        if now {
            self.layout.fold.remove(id);
        } else {
            self.layout.fold.insert(id.to_string(), true);
        }
        // 手でたたむ・開いた物は自動の印を外す
        self.layout.auto.remove(id);
        self.apply(cx);
    }

    /// 高さを標準の比率に戻す。
    pub fn reset_height(&mut self, ids: &[&str], cx: &mut Context<Self>) {
        self.remember();
        for id in ids {
            self.layout.w.insert(id.to_string(), weight(id));
        }
        self.apply(cx);
    }

    /// 貸し出す・戻す（中央の大きな MAP の間の map）。
    pub fn set_away(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let has = self.away.iter().any(|a| a == id);
        if on && !has {
            self.away.push(id.to_string());
        } else if !on && has {
            self.away.retain(|a| a != id);
        } else {
            return;
        }
        cx.notify();
    }

    /// ブロックの中身が画面に出ているか（出している欄に置いてあり、たたんでいない）。
    pub fn shows(&self, id: &str) -> bool {
        !self.shows_folded(id)
            && self.layout.shown_cols().iter().any(|c| self.layout.place.get(*c).is_some_and(|v| v.iter().any(|b| b == id)))
    }

    pub fn shows_folded(&self, id: &str) -> bool {
        self.layout.folded(id) || self.away.iter().any(|a| a == id)
    }

    // ------------------------------------------------------------ つかんで移す
    /// 指の下のブロック（上半分・下半分）を入れる所にする。指が外れたら消す。
    fn hover_drop(&mut self, id: &'static str, inside: bool, upper: bool, cx: &mut Context<Self>) {
        let want = if inside && self.dragging != Some(id) {
            Some((id, upper))
        } else if self.drop_at.is_some_and(|d| d.0 == id) || (inside && self.dragging == Some(id)) {
            None
        } else {
            return;
        };
        if self.drop_at != want {
            self.drop_at = want;
            cx.notify();
        }
    }

    /// 放したところへ移す。
    fn drop_block(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let at = self.drop_at.take();
        self.dragging = None;
        let Some((target, upper)) = at else {
            cx.notify();
            return;
        };
        let Some(col) = self.layout.where_is(target) else { return };
        let ids: Vec<String> = self.layout.list(col).into_iter().filter(|x| x != id).collect();
        let i = ids.iter().position(|x| x == target).unwrap_or(ids.len()) + usize::from(!upper);
        self.move_to(id, col, Some(i), cx);
    }

    // ------------------------------------------------------------ 高さの境目
    fn split_start(&mut self, a: &str, b: &str, y: f32, card: f32) {
        let sum = self.layout.w.get(a).copied().unwrap_or(1.0) + self.layout.w.get(b).copied().unwrap_or(1.0);
        self.remember();
        let of = |id: &str| if id == "tree" { card } else { 0.0 };
        self.split = Some(Split { a: a.into(), b: b.into(), y0: y, ha: None, hb: None, sum, fixed: (of(a), of(b)) });
    }

    /// 境目を動かしている間、上下のブロックが自分の高さを知らせる（つかんだときの高さ）。
    fn split_size(&mut self, id: &str, h: f32) {
        if let Some(s) = &mut self.split {
            if s.a == id && s.ha.is_none() {
                s.ha = Some(h);
            } else if s.b == id && s.hb.is_none() {
                s.hb = Some(h);
            }
        }
    }

    /// 上下の 2 つのブロックの比率を、動かした分だけ移す（高さの和は変えない）。
    fn split_move(&mut self, y: f32, cx: &mut Context<Self>) {
        const MIN: f32 = 64.0;
        let Some(s) = &self.split else { return };
        let (Some(ha), Some(hb)) = (s.ha, s.hb) else { return };
        let na = (ha + y - s.y0).clamp(MIN, (ha + hb - MIN).max(MIN));
        let wa = s.sum * upper_share(na, ha + hb, s.fixed);
        let (a, b, sum) = (s.a.clone(), s.b.clone(), s.sum);
        self.layout.w.insert(a, wa);
        self.layout.w.insert(b, sum - wa);
        cx.notify();
    }

    fn split_end(&mut self, cx: &mut Context<Self>) {
        if self.split.take().is_some() {
            set_pref(cx, "dtLayout", &self.layout);
            cx.notify();
        }
    }
}

/// ドラッグで運ぶ物: ブロック（見出しの ⠿）。
#[derive(Clone, Copy, Debug)]
pub struct DragBlock(pub &'static str);

/// ドラッグで運ぶ物: 高さの境目。
#[derive(Clone, Copy, Debug)]
pub struct DragSplit;

/// ブロックをつかんでいる間、指の下に出す札（⠿ 名前）。
struct BlockGhost(SharedString);

impl Render for BlockGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(u(10.))
            .py(u(3.))
            .rounded(u(6.))
            .bg(rgb(pal::PANE))
            .border_2()
            .border_color(rgb(pal::ACC))
            .shadow_lg()
            .text_color(rgb(pal::ACC))
            .text_size(u(fs::MD))
            .font_weight(FontWeight::BOLD)
            .child(self.0.clone())
    }
}

/// ブロックの見出し（⠿ ▾ 名前 数 ⋯）。`block` が先頭に置く。
/// `bn` は見出しの右に出す数・名前（ロットなら「LS3・DL2」、MAP なら「58件（画像あり 9）」と「⤢ 中央で大きく」）。
pub fn block_head(id: &'static str, bn: Vec<AnyElement>, cx: &App) -> impl IntoElement {
    let ls = layout_state(cx);
    let folded = ls.read(cx).shows_folded(id);
    let title: SharedString = block_title(id).into();
    let (ls1, ls2) = (ls.clone(), ls.clone());
    let menu = views(cx).layout_menu;
    div()
        .id(SharedString::from(format!("bh-{id}")))
        .flex()
        .flex_none()
        .items_center()
        .gap(u(4.))
        .pl(u(4.))
        .pr(u(6.))
        .h(u(32.))
        .bg(rgb(pal::SURFACE_2))
        .when(!folded, |d| d.border_b_1().border_color(rgb(pal::LINE2)))
        .child(
            div()
                .id(SharedString::from(format!("grip-{id}")))
                .px(u(3.))
                .rounded(u(4.))
                .text_color(rgb(pal::FAINT))
                .text_size(u(14.))
                .cursor_grab()
                .hover(|s| s.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)))
                .tooltip(tip("つかんで移す（ほかの欄・上下へ）"))
                .on_drag(DragBlock(id), move |d, _, _, cx| {
                    ls1.update(cx, |s, cx| {
                        s.dragging = Some(d.0);
                        cx.notify();
                    });
                    cx.new(|_| BlockGhost(format!("⠿ {}", block_title(d.0)).into()))
                })
                .child("⠿"),
        )
        .child(
            div()
                .id(SharedString::from(format!("bt-{id}")))
                .flex()
                .flex_none()
                .items_center()
                .gap(u(4.))
                .px(u(4.))
                .py(u(2.))
                .rounded(u(4.))
                .cursor_pointer()
                .text_color(rgb(pal::ACC))
                .hover(|s| s.bg(rgb(pal::ACCBG)))
                .tooltip(tip("押すとたたむ・開く"))
                .on_click(move |_, _, cx| ls2.update(cx, |s, cx| s.toggle_fold(id, cx)))
                .child(div().text_size(u(fs::XS)).child(if folded { "▸" } else { "▾" }))
                .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::MD)).child(title.clone())),
        )
        // 数・名前の並びが残りの幅を全部取る（空きを別の詰め物に取られて、空きがあるのに数が「…」で切れるのを防ぐ）
        .child(div().flex().flex_1().items_center().gap(u(6.)).squeeze_box().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).children(bn))
        .child(
            div()
                .id(SharedString::from(format!("bmore-{id}")))
                .flex_none()
                .px(u(7.))
                .rounded(u(4.))
                .border_1()
                .border_color(gpui::transparent_black())
                .text_color(rgb(pal::META))
                .text_size(u(15.))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(pal::LINE)).bg(rgb(pal::PANE)))
                .tooltip(tip(format!("{title}の配置（移す先・たたむ・高さを戻す）")))
                .on_click(move |e: &ClickEvent, _, cx| menu.update(cx, |m, cx| m.toggle_block(id, e.position(), cx)))
                .child("⋯"),
        )
}

/// ブロック 1 つ（見出し＋中身。たたんでいるときは見出しだけ）。各ブロックの部はこれを返す。
/// ⠿ でつかんだブロックを受け、指の下のブロックの上半分・下半分で入れる所を決めて「ここへ移す」の線を出す。
pub fn block(id: &'static str, bn: Vec<AnyElement>, body: impl IntoElement, cx: &App) -> AnyElement {
    let ls = layout_state(cx);
    let st = ls.read(cx);
    let folded = st.shows_folded(id);
    let lifted = st.dragging == Some(id) && cx.has_active_drag();
    let line = st.drop_at.filter(|d| d.0 == id && cx.has_active_drag()).map(|d| d.1);
    let sc = st.scrolls.borrow_mut().entry(id).or_default().clone();
    let (l1, l2, l3, l4) = (ls.clone(), ls.clone(), ls.clone(), ls.clone());
    div()
        .id(SharedString::from(format!("blk-{id}")))
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .bg(rgb(pal::PANE))
        .when(lifted, |d| d.opacity(0.45))
        .on_drag_move::<DragBlock>(move |e, _, cx| {
            let (b, p) = (e.bounds, e.event.position);
            let upper = p.y < b.center().y;
            l1.update(cx, |s, cx| s.hover_drop(id, b.contains(&p), upper, cx));
        })
        .on_drop::<DragBlock>(move |d, _, cx| l2.update(cx, |s, cx| s.drop_block(d.0, cx)))
        .on_drag_move::<DragSplit>(move |e, _, cx| {
            let h = f32::from(e.bounds.size.height);
            l3.update(cx, |s, _| s.split_size(id, h));
        })
        .on_drop::<DragSplit>(move |_, _, cx| l4.update(cx, |s, cx| s.split_end(cx)))
        .child(crate::keys::scroll_pane(id, sc))
        .child(block_head(id, bn, cx))
        .when(!folded, |d| d.child(block_body(id, body, &st.scrolls)))
        .children(crate::keys::zone_mark(id))
        .children(line.map(drop_line))
        .into_any_element()
}

/// ブロックの中身の枠（全部のブロックで一律）。中身はブロックの高さいっぱいに伸び（`flex_1` の物が残りを取る）、
/// 縮めきれない分（字・ボタン・札など縮まない物の高さの和）が高さを超えたら、枠の中を縦に送り、スクロールバーを出す。
/// 中身の側では送りを作らない（中身の一番外は `flex_1` にし、`min_h_0`・`overflow_y_scroll` を付けない。付けると
/// 中身が潰れて下が切れたまま送れない）。中の一覧（木・画像一覧など）が自分で送る物は、その一覧に `min_h_0` を付ける。
fn block_body(
    id: &'static str,
    body: impl IntoElement,
    scrolls: &std::cell::RefCell<HashMap<&'static str, gpui::ScrollHandle>>,
) -> AnyElement {
    let sc = scrolls.borrow_mut().entry(id).or_default().clone();
    let (gutter, bar) = crate::widgets::vbar_auto(&sc);
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id(SharedString::from(format!("bb-{id}")))
                .track_scroll(&sc)
                .flex()
                .flex_col()
                .size_full()
                .overflow_y_scroll()
                .child(div().flex().flex_col().flex_none().min_h_full().pr(gutter).child(body)),
        )
        .children(bar)
        .into_any_element()
}

/// 「ここへ移す」の線（ブロックの上端か下端）。
fn drop_line(upper: bool) -> AnyElement {
    let d = div().absolute().left(u(4.)).right(u(4.)).h(u(3.)).bg(rgb(pal::ACC));
    let d = if upper { d.top_0() } else { d.bottom_0() };
    d.child(
        div()
            .absolute()
            .right(u(4.))
            .when(upper, |x| x.top(u(4.)))
            .when(!upper, |x| x.bottom(u(4.)))
            .px(u(6.))
            .rounded(u(4.))
            .bg(rgb(pal::ACC))
            .text_color(rgb(pal::PANE))
            .text_size(u(fs::SM))
            .child("ここへ移す"),
    )
    .into_any_element()
}

/// 上のブロックを na の高さにする、上の重みの割合（total: 上下の高さの和・fixed: 重みに依らない高さ。shell の欄の高さの決め方の逆）。
fn upper_share(na: f32, total: f32, fixed: (f32, f32)) -> f32 {
    // 欄の高さ = 割合 × 和 ＋ 自分の fixed − 相手の fixed（相手の分は、こちらから取られる）
    ((na - fixed.0 + fixed.1) / total.max(1.0)).clamp(0.05, 0.95)
}

/// 木の上のロットの札のために、ロットの欄へ足す高さ（ほかのブロックから取る）。木を縮めると行が隠れるので、おもにほかから取る。
/// 全部は取らない（低い窓〈1536×864〉で、仕分けの説明に送りが出る）。
pub fn card_room(cx: &App) -> f32 {
    crate::views::views(cx).lot_card.read(cx).height(cx) * 0.78
}

/// ブロックの間の境目（ドラッグで上下の高さの比率・ダブルクリックで元の高さ）。shell の欄が、隣り合うブロックの間に置く。
pub fn hsplit(a: &'static str, b: &'static str, cx: &App) -> AnyElement {
    let ls = layout_state(cx);
    let st = ls.read(cx);
    // たたんだ側は動かさない（両方たたんでいれば細い線だけ）
    let off = st.shows_folded(a) || st.shows_folded(b);
    let both = st.shows_folded(a) && st.shows_folded(b);
    let on = st.split.as_ref().is_some_and(|s| s.a == a && s.b == b);
    let (l1, l2, l3, l4) = (ls.clone(), ls.clone(), ls.clone(), ls.clone());
    let base = div()
        .id(SharedString::from(format!("hsplit-{a}-{b}")))
        .flex_none()
        .relative()
        .border_b_1()
        .border_color(rgb(pal::LINE))
        .bg(if on { rgb(pal::ACC) } else { rgb(pal::LINE2) });
    if off {
        return base.h(if both { px(2.) } else { u(8.) }).into_any_element();
    }
    base.h(u(8.))
        .cursor_row_resize()
        .hover(|s| s.bg(rgb(pal::ACC)))
        .tooltip(tip("ドラッグで高さを変える（ダブルクリックで元の高さ）"))
        .child(
            div().absolute().top(u(2.)).left_1_2().ml(u(-18.)).w(u(36.)).h(u(3.)).border_t_1().border_b_1().border_color(rgb(pal::FAINT)),
        )
        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
            let card = card_room(cx);
            l1.update(cx, |s, _| s.split_start(a, b, f32::from(e.position.y), card))
        })
        .on_drag(DragSplit, |_, _, _, cx| cx.new(|_| gpui::EmptyView))
        .on_drag_move::<DragSplit>(move |e, _, cx| {
            let y = f32::from(e.event.position.y);
            l2.update(cx, |s, cx| s.split_move(y, cx));
        })
        .on_drop::<DragSplit>(move |_, _, cx| l3.update(cx, |s, cx| s.split_end(cx)))
        .on_click(move |e, _, cx| {
            if e.click_count() >= 2 {
                l4.update(cx, |s, cx| s.reset_height(&[a, b], cx));
            }
        })
        .into_any_element()
}

/// 'static のブロックの名前（shell が欄の並びから境目を作るとき）。
pub fn static_id(id: &str) -> Option<&'static str> {
    block_id(id)
}

// ================================================================ メニュー（画面の配置・ブロックの ⋯）
/// ⋯ のメニューの 1 行がすること。
type MenuAct = Box<dyn Fn(&mut LayoutState, &mut Context<LayoutState>)>;

/// 画面の配置の選び（▥ 配置 ▾）と、ブロックの ⋯ のメニュー。
pub struct LayoutMenu {
    pub open: bool,
    /// ⋯ を押したブロックと、押した所
    block: Option<(&'static str, Point<Pixels>)>,
}

impl LayoutMenu {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&layout_state(cx), |_, _, cx| cx.notify()).detach();
        LayoutMenu { open: false, block: None }
    }

    /// ⋯ を押した（同じブロックをもう一度押すと閉じる）。
    pub fn toggle_block(&mut self, id: &'static str, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.block = if self.block.is_some_and(|b| b.0 == id) { None } else { Some((id, at)) };
        self.open = false;
        cx.notify();
    }

    fn close_all(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.block = None;
        cx.notify();
    }

    /// 画面の配置のメニュー。
    fn layout_menu(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ls = layout_state(cx);
        let st = ls.read(cx);
        let mode = st.layout.mode.clone();
        let can_undo = st.can_undo();
        let narrow = f32::from(window.viewport_size().width) < 1400.0;
        let h = f32::from(window.viewport_size().height);
        let mode_opts = MODES.iter().zip(MODE_ICON).map(|((k, name, _), ic)| {
            let on = mode == *k;
            let ls = ls.clone();
            opt(SharedString::from(format!("mode-{k}")), on, false)
                .on_click(cx.listener(move |me, _, _, cx| {
                    ls.update(cx, |s, cx| s.set_mode(k, cx));
                    me.close_all(cx);
                }))
                .child(lay_icon(ic, on))
                .child(*name)
        });
        let presets = PRESETS.iter().map(|(k, name)| {
            let ls = ls.clone();
            opt(SharedString::from(format!("preset-{k}")), false, false)
                .on_click(cx.listener(move |me, _, _, cx| {
                    ls.update(cx, |s, cx| s.preset(k, h, cx));
                    me.close_all(cx);
                }))
                .child(*name)
        });
        let ls2 = ls.clone();
        let undo = opt("undo", false, !can_undo)
            .tooltip(tip("1 つ前の配置に戻す"))
            .when(can_undo, |d| {
                d.on_click(cx.listener(move |me, _, _, cx| {
                    ls2.update(cx, |s, cx| s.undo(cx));
                    me.close_all(cx);
                }))
            })
            .child("元に戻す");
        menu_box(480.)
            .id("layMenu")
            // 見出しの帯の「▥ 配置 ▾」のすぐ下
            .top(u(46.))
            .right(u(12.))
            .p(u(14.))
            .gap(u(10.))
            .child(h5("欄の数"))
            .child(grid4().children(mode_opts))
            .when(narrow, |d| {
                d.child(
                    div().text_size(u(fs::SM)).text_color(rgb(pal::WARN_INK)).child("この窓の幅では「左2列」にすると中央の画像一覧が狭くなります"),
                )
            })
            .child(h5("よく使う形"))
            .child(grid4().children(presets).child(undo))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).line_height(u(18.)).child(
                "ブロックは見出しの ⠿ をつかんで欄の間・上下へ移す。境目をドラッグで高さ・見出しの名前を押すとたたむ。配置はこの PC に残ります",
            ))
            .into_any_element()
    }

    /// ブロックの ⋯ のメニュー（移せる先・上へ・下へ・たたむ・高さを戻す）。
    fn block_menu(&self, id: &'static str, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ls = layout_state(cx);
        let st = ls.read(cx);
        let l = &st.layout;
        let here = l.where_is(id).unwrap_or("left");
        let mut items: Vec<(String, MenuAct, bool)> = vec![];
        for c in COLS {
            if c == here {
                continue;
            }
            let label = if l.shown(c) {
                format!("{}へ", col_name(c))
            } else if c == "col2" {
                "2 列目を足して移す".to_string()
            } else {
                format!("{}を出して移す", col_name(c))
            };
            items.push((label, Box::new(move |s, cx| s.move_to(id, c, None, cx)), true));
        }
        let ids = l.list(here);
        let i = ids.iter().position(|x| x == id).unwrap_or(0);
        if i > 0 {
            items.push(("上へ".into(), Box::new(move |s, cx| s.shift(id, -1, cx)), true));
        }
        if i + 1 < ids.len() {
            items.push(("下へ".into(), Box::new(move |s, cx| s.shift(id, 1, cx)), true));
        }
        let n_moves = items.len();
        items.push((if l.folded(id) { "開く" } else { "たたむ" }.into(), Box::new(move |s, cx| s.toggle_fold(id, cx)), true));
        let changed = l.w.get(id).is_some_and(|w| (w - weight(id)).abs() > 1e-4);
        items.push(("高さを戻す".into(), Box::new(move |s, cx| s.reset_height(&[id], cx)), changed));
        let vw = f32::from(window.viewport_size().width);
        let left = (f32::from(at.x) - 270.0).clamp(8.0, (vw - 288.0).max(8.0));
        let mut menu = menu_box(280.)
            .id("blkMenu")
            .left(u(left))
            .top(at.y + px(12.))
            .p(u(8.))
            .gap(u(2.))
            .child(div().px(u(8.)).pt(u(2.)).pb(u(4.)).child(h5(format!("{}を移す先", block_title(id)))));
        for (k, (label, f, enabled)) in items.into_iter().enumerate() {
            if k == n_moves {
                menu = menu.child(div().my(u(4.)).h(px(1.)).bg(rgb(pal::LINE2)));
            }
            let ls = ls.clone();
            let row = div()
                .id(SharedString::from(format!("bm-{k}")))
                .px(u(8.))
                .py(u(6.))
                .rounded(u(4.))
                .text_size(u(fs::MD))
                .text_color(rgb(if enabled { pal::TXT } else { pal::FAINT }))
                .when(enabled, |d| {
                    let d = d.key_spot(SharedString::from(format!("bm-{k}")), Spot::default());
                    d.cursor_pointer().hover(|s| s.bg(rgb(pal::ACCBG))).on_click(cx.listener(move |me, _, _, cx| {
                        ls.update(cx, |s, cx| f(s, cx));
                        me.close_all(cx);
                    }))
                })
                .child(label);
            menu = menu.child(row);
        }
        menu.into_any_element()
    }
}

fn h5(t: impl Into<SharedString>) -> gpui::Div {
    div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).font_weight(FontWeight::SEMIBOLD).child(t.into())
}

fn grid4() -> gpui::Div {
    div().grid().grid_cols(4).gap(u(8.))
}

/// メニューの枠（白・影・角丸）。
fn menu_box(w: f32) -> gpui::Div {
    div()
        .absolute()
        .w(u(w))
        .flex()
        .flex_col()
        .bg(rgb(pal::PANE))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(8.))
        .shadow_lg()
        .text_size(u(fs::MD))
        .occlude()
}

/// メニューの選び 1 つ（on: いまの形。disabled: 押せない）。
fn opt(id: impl Into<gpui::ElementId>, on: bool, disabled: bool) -> gpui::Stateful<gpui::Div> {
    let id = id.into();
    let d = div().id(id.clone());
    let d = if disabled { d } else { d.key_spot(id, Spot::default().on(on)) };
    let d = d.flex().flex_col().items_center().gap(u(4.)).p(u(6.)).rounded(u(6.)).text_size(u(12.5)).whitespace_nowrap();
    if on {
        d.border_2()
            .border_color(rgb(pal::ACC))
            .bg(rgb(pal::ACCBG))
            .text_color(rgb(pal::ACC))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
    } else if disabled {
        d.border_1().border_color(rgb(pal::LINE)).text_color(rgb(pal::FAINT))
    } else {
        d.border_1().border_color(rgb(pal::LINE)).text_color(rgb(pal::TXT)).cursor_pointer().hover(|s| s.bg(rgb(pal::ACCBG)))
    }
}

/// 欄の数の絵（欄は塗り・中央は枠）。
fn lay_icon(ic: &[f32], on: bool) -> gpui::Div {
    let fill = if on { 0x8fb0dc } else { 0xc9d6e8 };
    div().flex().gap(px(2.)).w(u(64.)).h(u(38.)).children(ic.iter().map(|w| {
        if *w > 0.0 {
            div().flex_none().w(u(*w)).h_full().rounded(px(2.)).bg(rgb(fill))
        } else {
            div().flex_1().h_full().rounded(px(2.)).bg(rgb(pal::SURFACE_4)).border_1().border_color(rgb(0xc9d6e8))
        }
    }))
}

impl crate::views::Overlay for LayoutMenu {
    fn is_open(&self) -> bool {
        self.open || self.block.is_some()
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.close_all(cx);
    }
}

impl Render for LayoutMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open && self.block.is_none() {
            return div().into_any_element();
        }
        let menu = match self.block {
            Some((id, at)) if !self.open => self.block_menu(id, at, window, cx),
            _ => self.layout_menu(window, cx),
        };
        // 外を押すと閉じる（透明の幕）
        div()
            .absolute()
            .inset_0()
            .child(crate::keys::modal("layout"))
            .child(div().id("layScrim").absolute().inset_0().on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| me.close_all(cx))))
            .child(menu)
            .into_any_element()
    }
}

/// 撮影の場面。
/// 撮影の場面の配置の形（PRESETS の鍵か MODES の鍵）を当てる。
pub fn apply(key: &str, w: &mut Window, cx: &mut App) {
    let h = f32::from(w.viewport_size().height);
    layout_state(cx).update(cx, |s, cx| if PRESETS.iter().any(|p| p.0 == key) { s.preset(key, h, cx) } else { s.set_mode(key, cx) })
}

/// 配置の形を当て、帯に札を出す（filter-on）。
fn apply_fon(key: &str, w: &mut Window, cx: &mut App) {
    apply(key, w, cx);
    crate::views::filters::scene_filter_on(w, cx);
}

pub fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "layout-menu",
            run: |_, cx| {
                views(cx).layout_menu.update(cx, |m, cx| {
                    m.open = true;
                    cx.notify();
                })
            },
            settle_ms: 300,
        },
        Scene {
            name: "layout-block-menu",
            run: |w, cx| {
                let x = f32::from(w.viewport_size().width) - 20.0;
                views(cx).layout_menu.update(cx, |m, cx| m.toggle_block("map", gpui::point(px(x), px(130.)), cx))
            },
            settle_ms: 300,
        },
        // 画面の配置の各形 × 一覧（ロットを開いた所）・帯に札が出た所（filter-on）。どの形でもブロック・帯が収まるかを見る
        // （標準・左・中・右は lot と filter-on の場面）
        Scene { name: "layout-cls", run: |w, cx| apply("cls", w, cx), settle_ms: 300 },
        Scene { name: "layout-cls-fon", run: |w, cx| apply_fon("cls", w, cx), settle_ms: 1500 },
        Scene { name: "layout-big", run: |w, cx| apply("big", w, cx), settle_ms: 300 },
        Scene { name: "layout-big-fon", run: |w, cx| apply_fon("big", w, cx), settle_ms: 1500 },
        Scene { name: "layout-llcr", run: |w, cx| apply("llcr", w, cx), settle_ms: 300 },
        Scene { name: "layout-llcr-fon", run: |w, cx| apply_fon("llcr", w, cx), settle_ms: 1500 },
        Scene { name: "layout-lc", run: |w, cx| apply("lc", w, cx), settle_ms: 300 },
        Scene { name: "layout-lc-fon", run: |w, cx| apply_fon("lc", w, cx), settle_ms: 1500 },
        Scene { name: "layout-cr", run: |w, cx| apply("cr", w, cx), settle_ms: 300 },
        Scene { name: "layout-cr-fon", run: |w, cx| apply_fon("cr", w, cx), settle_ms: 1500 },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 境目を動かすと、上のブロックは指の位置の高さになる（ロットの札の分があってもずれない）。
    #[test]
    fn the_split_follows_the_pointer_with_the_lot_card() {
        let (total, room) = (700.0, 100.0);
        // shell の欄の決め方: 元の高さ room / (1 − 割合) と、残りの割合分
        let tree = |share: f32| {
            let basis = room / (1.0 - share);
            basis + share * (total - basis)
        };
        for want in [250.0, 400.0, 550.0] {
            assert!((tree(upper_share(want, total, (room, 0.0))) - want).abs() < 0.5, "ロットが上: {want}");
            assert!((total - tree(1.0 - upper_share(want, total, (0.0, room))) - want).abs() < 0.5, "ロットが下: {want}");
        }
    }

    #[test]
    fn a_remembered_layout_keeps_every_block_once() {
        let mut l = Layout::standard(1000.0);
        l.place.insert("left".into(), vec!["tree".into(), "tree".into(), "nope".into()]);
        l.place.insert("right".into(), vec!["img".into()]);
        let l = l.sanitize(1000.0);
        let all: Vec<&String> = COLS.iter().flat_map(|c| l.place[*c].iter()).collect();
        assert_eq!(all.len(), 5);
        for (id, _) in BLOCKS {
            assert_eq!(all.iter().filter(|x| x.as_str() == id).count(), 1, "{id}");
        }
    }

    #[test]
    fn a_low_window_folds_the_lot_info() {
        assert!(Layout::standard(800.0).folded("lot"));
        assert!(!Layout::standard(1000.0).folded("lot"));
    }

    #[test]
    fn hiding_a_column_moves_its_blocks_and_keeps_left_right_order() {
        let mut l = Layout::standard(1000.0);
        l.mode = "cr".into();
        l.fit();
        assert_eq!(l.place["right"], ["tree", "cls", "img", "map", "lot"]);
        assert!(l.place["left"].is_empty());
        // 左を出し直すと、標準で左に置くブロックが戻る
        l.mode = "lcr".into();
        l.fit();
        assert_eq!(l.place["left"], ["tree", "cls"]);
    }

    #[test]
    fn moving_to_the_hidden_second_column_shows_it() {
        let mut l = Layout::standard(1000.0);
        l.move_to("cls", "col2", None);
        assert_eq!(l.mode, "llcr");
        assert_eq!(l.place["col2"], ["cls"]);
        assert_eq!(l.place["left"], ["tree"]);
        l.move_to("map", "right", Some(0));
        assert_eq!(l.place["right"], ["map", "img", "lot"]);
    }

    #[test]
    fn the_wide_classify_preset_uses_two_left_columns() {
        let (l, w) = Layout::preset("cls", 1000.0);
        assert_eq!((l.mode.as_str(), l.place["col2"].clone(), w), ("llcr", vec!["cls".to_string()], None));
        assert_eq!(Layout::preset("big", 1000.0).1.unwrap()["left"], 250.0);
    }
}
