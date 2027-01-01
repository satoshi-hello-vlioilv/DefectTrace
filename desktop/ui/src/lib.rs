//! DefectTrace の画面（GPUI）。版 4.14 までの WebView（program/app/static の HTML・JS・CSS）を Rust に移した物。
//!
//! 作り:
//!   - api: 問い合わせ（中身 dt_core::app と窓のこと /__desktop/… を、関数で直接呼ぶ）
//!   - model: 開いているロットの状態（どの部も使う物）と知らせ
//!   - shell: 画面の枠組み（見出し帯・欄とブロック・中央・下の状態・重ねる窓）
//!   - views: 各部（1 ファイル 1 機能）
//!   - theme・widgets: 色と文字・共通の部品（同じ物は同じ形・同じ色）
//!   - keys: 方向キーの共通の仕組み（押せる物・欄・窓が場所を届け、矢印が近い物へ動く）
//!   - scout: 気づき（新しいロットの下見）を順に頼む係と、札・行の形
//!   - convs: 変換表の窓口（表は中身の dt_core::conversions。替わったら全部の画面を描き直す）
//!   - prefs: この PC の覚え
//!
//! 窓（exe。src/exe/main.rs）と撮影の道具（examples/shoot.rs）は、問い合わせの係と覚えの場所を渡し（`install`。窓は起動画面を先に出すので
//! `init` と `connect` に分けて）、`main_view`・`main_root` で画面を作る。

/// 部品の絵の置き場（窓と撮影の道具が、アプリを作るときに渡す。無いと gpui-component の絵が描かれない）。
pub use gpui_kit_assets::Assets;

pub mod api;
pub mod clip;
pub mod convs;
pub mod keys;
pub mod marks;
pub mod model;
/// 数の書式（中身 dt_core にある。印刷・PDF〈dt_core::report〉も画面と同じ書式で書くため）
pub use dt_core::numfmt;
pub mod prefs;
pub mod save;
pub mod scout;
pub mod shell;
pub mod theme;
pub mod views;
pub mod widgets;

pub use api::{api, Api, Backend, Res};
pub use views::desktop::Answers;

use gpui::{App, AppContext, Context, Entity, Window};
use std::path::PathBuf;
use std::sync::Arc;

/// 部品集・色・キーの準備。窓を開く前に 1 度（起動画面もこれで描く）。
pub fn init(cx: &mut App) {
    gpui_component::init(cx);
    theme::apply(cx);
    shell::bind_keys(cx);
    views::settings::bind_keys(cx);
}

/// 問い合わせの係と覚えの場所と、窓の初めの答え（`Answers::ask`）を渡し、状態を作る（窓は起動の仕事が済んでから。中身の係ができるまで画面は作れない）。
pub fn connect(cx: &mut App, backend: Arc<dyn Backend>, prefs: Option<PathBuf>, first: Answers) {
    cx.set_global(Api(backend));
    cx.set_global(prefs::Prefs::load(prefs));
    model::install(cx);
    marks::install(cx);
    scout::install(cx);
    views::desktop::Desk::install(first, cx);
    convs::install(cx);
}

/// 画面を使う準備（init と connect をまとめて。撮影の道具など、起動画面の要らない所）。
pub fn install(cx: &mut App, backend: Arc<dyn Backend>, prefs: Option<PathBuf>) {
    init(cx);
    let first = Answers::ask(&Api(backend.clone()));
    connect(cx, backend, prefs, first);
}

/// 画面の根（部品集の Root の中に枠組み）。窓の根を起動画面から差し替えるとき（`Window::replace_root`）に使う。
pub fn main_root(window: &mut Window, cx: &mut Context<gpui_component::Root>) -> gpui_component::Root {
    // 低い窓ではロット情報をたたんでおく
    let h = f32::from(window.viewport_size().height);
    views::layout::LayoutState::install(h, cx);
    let v = cx.new(|cx| shell::MainView::new(window, cx));
    gpui_component::Root::new(v, window, cx)
}

/// 窓の根を、起動画面から画面に差し替える。1 度描いて（見せずに）欄の幅と高さを測ってから出すので、測る前の仮の置き方は見えない。
pub fn show_main(window: &mut Window, cx: &mut App) {
    window.replace_root(cx, main_root);
    window.draw(cx).clear(cx);
    window.refresh();
}

/// 画面の根を新しく作る（窓を開くとき・撮影の道具）。
pub fn main_view(window: &mut Window, cx: &mut App) -> Entity<gpui_component::Root> {
    cx.new(|cx| main_root(window, cx))
}
