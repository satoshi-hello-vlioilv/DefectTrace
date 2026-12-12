//! ロットサマリ（中央の上）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// ロットサマリ（中央の上）
pub struct SummaryBar {}

impl SummaryBar {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        SummaryBar {}
    }
}

impl Render for SummaryBar {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("ロットサマリ（中央の上）")
    }
}

/// 画像表示の項目（ツールバー）
pub struct CardZone {}

impl CardZone {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        CardZone {}
    }
}

impl Render for CardZone {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("画像表示の項目（ツールバー）")
    }
}

/// 画像情報（右のブロック）
pub struct ImageInfo {}

impl ImageInfo {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        ImageInfo {}
    }
}

impl Render for ImageInfo {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("画像情報（右のブロック）")
    }
}

/// ロット情報（右のブロック）
pub struct LotInfo {}

impl LotInfo {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        LotInfo {}
    }
}

impl Render for LotInfo {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("ロット情報（右のブロック）")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
