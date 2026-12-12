//! 転写候補（中央）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// 転写候補（中央）
pub struct PairsView {}

impl PairsView {
    /// 見方の切り替え・タブの横に出す数（まだ無ければ None）。
    pub fn count(&self) -> Option<usize> {
        None
    }

    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        PairsView {}
    }
}

impl Render for PairsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("転写候補（中央）")
    }
}

/// 転写候補の比較の窓
pub struct PairViewer {
    pub open: bool,
}

impl PairViewer {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        PairViewer { open: false }
    }
}

impl crate::views::Overlay for PairViewer {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for PairViewer {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return gpui::div();
        }
        crate::views::todo("転写候補の比較の窓")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}

/// 欠陥（DETECT_INFO の番号 d）の転写候補の数（画像のカードの「転写候補 n」の札。無ければ 0）。
pub fn pair_count(_d: i64, _cx: &gpui::App) -> usize {
    0
}

/// カードの「転写候補 n」の札を押したとき: 転写候補の見方に替え、その欠陥の候補を選ぶ。
pub fn show_pairs_of(_d: i64, _window: &mut Window, _cx: &mut gpui::App) {}
