//! 機能ブロックの配置（版 4.14 の layout-view.js。形は 3 回の案出しと別のエージェントの採点で G3 に決めた:
//! program/tools/proposals/2026-11-02-layout*）。
//!
//! 欄（左・左の 2 列目・右）の中に、ブロック（ロット tree・仕分け cls・画像情報 img・MAP map・ロット情報 lot）が上から並ぶ。
//! - 見出し: ⠿（つかんでほかの欄・上下へ移す）・▾ 名前（押すとたたむ）・数・⋯（移せる先・たたむ・高さを戻す）
//! - ブロックの間の境目をドラッグで高さ（隣の 2 つの比率を変える）
//! - 上の「画面の配置」: 欄の数（左・中・右／左2列・中・右／左・中／中・右）・よく使う形（標準・仕分けを広く・画像を大きく）・元に戻す
//!
//! 配置はこの PC に残す（prefs の dtLayout。版 4.14 の localStorage と同じ形）。欄の幅は w_<欄>。

use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::views::Scene;
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, App, AppContext, Context, Entity, FontWeight, Global, SharedString, Window};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 欄。
pub const COLS: [&str; 3] = ["left", "col2", "right"];
/// ブロック（見出しの名前）。
pub const BLOCKS: [(&str, &str); 5] = [("tree", "ロット"), ("cls", "仕分け"), ("img", "画像情報"), ("map", "MAP"), ("lot", "ロット情報")];

pub fn block_title(id: &str) -> &'static str {
    BLOCKS.iter().find(|b| b.0 == id).map(|b| b.1).unwrap_or("")
}

/// 欄の数の形。
pub const MODES: [(&str, &str, &[&str]); 4] = [
    ("lcr", "左・中・右", &["left", "right"]),
    ("llcr", "左2列・中・右", &["left", "col2", "right"]),
    ("lc", "左・中", &["left"]),
    ("cr", "中・右", &["right"]),
];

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
    /// 標準（左: ロット・仕分け／右: 画像情報・MAP・ロット情報）。窓の高さが 900px 未満ならロット情報をたたむ。
    pub fn standard(window_h: f32) -> Layout {
        let place = HashMap::from([
            ("left".to_string(), vec!["tree".to_string(), "cls".to_string()]),
            ("col2".to_string(), vec![]),
            ("right".to_string(), vec!["img".to_string(), "map".to_string(), "lot".to_string()]),
        ]);
        let w = HashMap::from([("tree", 1.0), ("cls", 1.15), ("img", 0.9), ("map", 1.6), ("lot", 0.5)].map(|(k, v)| (k.to_string(), v)));
        let fold = if window_h < 900.0 { HashMap::from([("lot".to_string(), true)]) } else { HashMap::new() };
        Layout { mode: "lcr".into(), place, w, fold, auto: HashMap::new() }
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
            let list = kept;
            self.place.insert(c.to_string(), list);
        }
        for (id, _) in BLOCKS {
            if !seen.iter().any(|s| s == id) {
                let home = std.place.iter().find(|(_, v)| v.iter().any(|x| x == id)).map(|(k, _)| k.clone()).unwrap_or("left".into());
                self.place.entry(home).or_default().push(id.to_string());
            }
        }
        for (k, v) in std.w {
            self.w.entry(k).or_insert(v);
        }
        self
    }

    /// 出している欄（形 mode の欄）。
    pub fn shown_cols(&self) -> &'static [&'static str] {
        MODES.iter().find(|m| m.0 == self.mode).map(|m| m.2).unwrap_or(&["left", "right"])
    }

    pub fn folded(&self, id: &str) -> bool {
        self.fold.get(id).copied().unwrap_or(false)
    }
}

/// 配置の状態（画面全体で 1 つ。`layout_state(cx)`）。
pub struct LayoutState {
    pub layout: Layout,
    /// 1 つ前の配置（「元に戻す」）
    pub prev: Option<Layout>,
    /// 欄の幅（px）
    pub widths: HashMap<String, f32>,
    /// 中身を貸し出しているブロック（中央の大きな MAP を出している間の map）。たたんで見せるが、利用者の配置は変えない
    pub away: Vec<String>,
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
        let layout = pref::<Layout>(cx, "dtLayout").map(|l| l.sanitize(window_h)).unwrap_or_else(|| Layout::standard(window_h));
        let widths = COLS.iter().map(|c| (c.to_string(), pref::<f32>(cx, &format!("w_{c}")).unwrap_or(default_width(c)))).collect();
        let e = cx.new(|_| LayoutState { layout, prev: None, widths, away: vec![] });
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

    /// 配置を替える（前の配置は「元に戻す」用に残す）。
    pub fn set(&mut self, l: Layout, cx: &mut Context<Self>) {
        self.prev = Some(std::mem::replace(&mut self.layout, l));
        set_pref(cx, "dtLayout", &self.layout);
        cx.notify();
    }

    pub fn toggle_fold(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut l = self.layout.clone();
        let now = l.folded(id);
        l.fold.insert(id.to_string(), !now);
        l.auto.remove(id);
        self.layout = l;
        set_pref(cx, "dtLayout", &self.layout);
        cx.notify();
    }

    pub fn shows_folded(&self, id: &str) -> bool {
        self.layout.folded(id) || self.away.iter().any(|a| a == id)
    }
}

/// ブロックの見出し（⠿ ▾ 名前 数 ⋯）。各ブロックの部（TreeView など）が自分の先頭に置く。
/// `bn` は見出しの右に出す数・名前（ロットなら「LS3・DL2」、MAP なら「58件（画像あり 9）」と「⤢ 中央で大きく」）。
pub fn block_head(id: &'static str, bn: Vec<AnyElement>, cx: &App) -> impl IntoElement {
    let ls = layout_state(cx);
    let folded = ls.read(cx).shows_folded(id);
    let title: SharedString = block_title(id).into();
    div()
        .id(SharedString::from(format!("bh-{id}")))
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .px(u(8.))
        .h(u(34.))
        .bg(rgb(pal::SURFACE_2))
        .border_b_1()
        .border_color(rgb(pal::LINE))
        .child(div().text_color(rgb(pal::FAINT)).cursor_grab().child("⠿"))
        .child(
            div()
                .id(SharedString::from(format!("bt-{id}")))
                .flex()
                .items_center()
                .gap(u(6.))
                .cursor_pointer()
                .text_color(rgb(pal::ACC))
                .on_click(move |_, _, cx| ls.update(cx, |s, cx| s.toggle_fold(id, cx)))
                .child(div().text_size(u(fs::XS)).child(if folded { "▸" } else { "▾" }))
                .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child(title)),
        )
        .child(
            div().flex().items_center().gap(u(6.)).min_w_0().overflow_hidden().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).children(bn),
        )
        .child(div().flex_1())
        .child(div().px(u(6.)).text_color(rgb(pal::SUB)).child("⋯"))
}

/// ブロック 1 つ（見出し＋中身。たたんでいるときは見出しだけ）。各ブロックの部はこれを返す。
pub fn block(id: &'static str, bn: Vec<AnyElement>, body: impl IntoElement, cx: &App) -> AnyElement {
    let folded = layout_state(cx).read(cx).shows_folded(id);
    div()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .bg(rgb(pal::PANE))
        .child(block_head(id, bn, cx))
        .when(!folded, |d| d.child(div().flex().flex_col().flex_1().min_h_0().child(body)))
        .into_any_element()
}

/// 画面の配置の選び（▥ 画面の配置 ▾）。
pub struct LayoutMenu {
    pub open: bool,
}

impl LayoutMenu {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        LayoutMenu { open: false }
    }
}

impl crate::views::Overlay for LayoutMenu {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for LayoutMenu {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 撮影の場面。
pub fn scenes() -> Vec<Scene> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
