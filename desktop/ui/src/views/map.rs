//! MAP（右のブロック）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// MAP（右のブロック）
pub struct MapBlock {}

impl MapBlock {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        MapBlock {}
    }
}

impl Render for MapBlock {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("MAP（右のブロック）")
    }
}

/// 中央の大きな MAP
pub struct BigMap {}

impl BigMap {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        BigMap {}
    }
}

impl Render for BigMap {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("中央の大きな MAP")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
