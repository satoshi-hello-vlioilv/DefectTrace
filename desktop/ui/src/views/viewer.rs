//! 拡大の窓（計測つき）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// 拡大の窓（計測つき）
pub struct Viewer {
    pub open: bool,
}

impl Viewer {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Viewer { open: false }
    }
}

impl crate::views::Overlay for Viewer {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for Viewer {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return gpui::div();
        }
        crate::views::todo("拡大の窓（計測つき）")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
