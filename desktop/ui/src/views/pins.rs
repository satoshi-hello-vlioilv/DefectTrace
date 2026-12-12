//! データ項目の窓（版 4.14 までの画面から移す。担当のエージェントが中身を作る）。

use crate::views::Scene;
use gpui::prelude::*;
use gpui::{Context, Window};

/// データ項目の窓
pub struct DataItems {
    pub open: bool,
}

impl DataItems {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        DataItems { open: false }
    }
}

impl crate::views::Overlay for DataItems {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for DataItems {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return gpui::div();
        }
        crate::views::todo("データ項目の窓")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![]
}

/// 「表示設定を初期化」（見出し帯の右）。表示項目を初期値に戻す（確かめてから）。
pub fn reset_pins(_window: &mut Window, _cx: &mut gpui::App) {}

/// 表示先の欄（list・summary・card・image・lot・mapx・mapy）: 置いた札を並べ、DragPin を受ける。
/// 他の部（MAP の横・縦の欄など）もこれを置く。
pub fn place_zone(place: &'static str, _cx: &mut gpui::App) -> gpui::AnyElement {
    crate::views::todo(place).into_any_element()
}

/// 札の値の字（書式 fmt を当てる。時刻・日の書式も）。pid: 表示項目の id。
pub fn pin_text(_pid: &str, value: &str, _num: Option<f64>, _cx: &gpui::App) -> String {
    value.to_string()
}
