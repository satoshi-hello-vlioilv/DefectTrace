//! ロット表（窓「ロット表」）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// ロット表（窓「ロット表」）
pub struct LotTable {}

impl LotTable {
    /// 見方の切り替え・タブの横に出す数（まだ無ければ None）。
    pub fn tab_count(&self) -> Option<usize> {
        None
    }

    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        LotTable {}
    }
}

impl Render for LotTable {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("ロット表（窓「ロット表」）")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
