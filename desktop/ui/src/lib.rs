//! DefectTrace の画面（GPUI）。版 4.14 までの WebView（program/app/static の HTML・JS・CSS）を Rust に移した物。
//!
//! 作り:
//!   - api: 問い合わせ（中身 dt_core::app と窓のこと /__desktop/… を、関数で直接呼ぶ）
//!   - model: 開いているロットの状態（どの部も使う物）と知らせ
//!   - shell: 画面の枠組み（見出し帯・欄とブロック・中央・下の状態・重ねる窓）
//!   - views: 各部（1 ファイル 1 機能）
//!   - theme・widgets: 色と文字・共通の部品（同じ物は同じ形・同じ色）
//!   - prefs: この PC の覚え
//!
//! 窓（exe）と撮影の道具（examples/shoot.rs）は、`install` で問い合わせの係と覚えの場所を渡し、`main_view` で画面を作る。

pub mod api;
pub mod model;
pub mod numfmt;
pub mod prefs;
pub mod save;
pub mod shell;
pub mod theme;
pub mod views;
pub mod widgets;

pub use api::{api, Api, Backend, Res};

use gpui::{App, AppContext, Entity, Window};
use std::path::PathBuf;
use std::sync::Arc;

/// 画面を使う準備（部品集・色・キー・問い合わせの係・覚え・状態）。窓を開く前に 1 度。
pub fn install(cx: &mut App, backend: Arc<dyn Backend>, prefs: Option<PathBuf>) {
    gpui_component::init(cx);
    theme::apply(cx);
    shell::bind_keys(cx);
    cx.set_global(Api(backend));
    cx.set_global(prefs::Prefs::load(prefs));
    model::install(cx);
}

/// 画面の根（部品集の Root の中に枠組み）。window_h: 窓の高さ（低い窓ではロット情報をたたんでおく）。
pub fn main_view(window: &mut Window, cx: &mut App) -> Entity<gpui_component::Root> {
    let h = f32::from(window.viewport_size().height);
    views::layout::LayoutState::install(h, cx);
    let v = cx.new(|cx| shell::MainView::new(window, cx));
    cx.new(|cx| gpui_component::Root::new(v, window, cx))
}
