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

/// ロット表の範囲: 木で最後に押した節（設備・年・月・日）と、設備からその節までの道（押すと広げられる）。
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub path: String,
    pub eq: String,
    /// (節の場所, 見出しの名前) を設備から順に
    pub crumbs: Vec<(String, String)>,
}
