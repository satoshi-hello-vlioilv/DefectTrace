//! 欠陥のフィルタの帯（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// 欠陥のフィルタの帯
pub struct FilterBar {}

impl FilterBar {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        FilterBar {}
    }
}

impl Render for FilterBar {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("欠陥のフィルタの帯")
    }
}

/// 欠陥のフィルタの窓
pub struct FilterWindow {
    pub open: bool,
}

impl FilterWindow {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        FilterWindow { open: false }
    }
}

impl crate::views::Overlay for FilterWindow {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for FilterWindow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return gpui::div();
        }
        crate::views::todo("欠陥のフィルタの窓")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
