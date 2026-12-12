//! 画像一覧（中央）（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// 画像一覧（中央）
pub struct GridView {}

impl GridView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        GridView {}
    }
}

impl Render for GridView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("画像一覧（中央）")
    }
}

/// 画像のまとまりのタブ・列の数
pub struct GridToolbar {}

impl GridToolbar {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        GridToolbar {}
    }
}

impl Render for GridToolbar {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("画像のまとまりのタブ・列の数")
    }
}

/// 読み込みの帯
pub struct LoadBand {}

impl LoadBand {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        LoadBand {}
    }
}

impl Render for LoadBand {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::views::todo("読み込みの帯")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}
