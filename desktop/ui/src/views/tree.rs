//! ロットの木（左のブロック「ロット」）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// ロットの木（左のブロック「ロット」）
pub struct TreeView {}

impl TreeView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        TreeView {}
    }
}

impl Render for TreeView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("ロットの木（左のブロック「ロット」）")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
