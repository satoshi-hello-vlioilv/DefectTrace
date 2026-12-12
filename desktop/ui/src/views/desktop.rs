//! 版・更新（見出し帯の右）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// 版・更新（見出し帯の右）
pub struct VersionBox {}

impl VersionBox {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        VersionBox {}
    }
}

impl Render for VersionBox {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("版・更新（見出し帯の右）")
    }
}

/// ショートカット・更新の促しの帯
pub struct DesktopBars {}

impl DesktopBars {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        DesktopBars {}
    }
}

impl Render for DesktopBars {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("ショートカット・更新の促しの帯")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
