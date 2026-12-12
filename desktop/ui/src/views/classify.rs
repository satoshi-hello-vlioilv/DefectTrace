//! 仕分け（左のブロック）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// 仕分け（左のブロック）
pub struct ClassifyView {}

impl ClassifyView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        ClassifyView {}
    }
}

impl Render for ClassifyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("仕分け（左のブロック）")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}

/// 画像のカードの左上に出す仕分けの札（そのグループに入っていれば）。key は cab/name。
pub fn card_tag(_key: &str, _cx: &gpui::App) -> Option<gpui::AnyElement> {
    None
}

/// 一覧を「グループ順」に並べるときの順（cab/name → 何番目）。CAB 順なら None。
pub fn group_order(_cx: &gpui::App) -> Option<std::collections::HashMap<String, usize>> {
    None
}
