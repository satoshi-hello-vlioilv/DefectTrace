//! 設定の窓（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// 設定の窓
pub struct SettingsWindow {
    pub open: bool,
}

impl SettingsWindow {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        SettingsWindow { open: false }
    }
}

impl crate::views::Overlay for SettingsWindow {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return gpui::div();
        }
        crate::views::todo("設定の窓")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
