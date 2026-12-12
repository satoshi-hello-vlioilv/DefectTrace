//! ロット表（窓「ロット表」）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// ロット表（窓「ロット表」）
pub struct LotTable {}

impl LotTable {
    /// ロット表の範囲を替える（木で節を押したとき・ロット表の窓に替えたとき、木が呼ぶ）。
    pub fn set_scope(&mut self, _scope: Option<crate::views::tree::Scope>, _cx: &mut Context<Self>) {}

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
