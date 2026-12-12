//! ピッチ候補（中央）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// ピッチ候補（中央）
pub struct PitchView {}

impl PitchView {
    /// 見方の切り替え・タブの横に出す数（まだ無ければ None）。
    pub fn count(&self) -> Option<usize> {
        None
    }

    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        PitchView {}
    }
}

impl Render for PitchView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("ピッチ候補（中央）")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
