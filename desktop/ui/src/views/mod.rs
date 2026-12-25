//! 画面の各部。1 つのファイルが 1 つの機能（版 4.14 までの static の JS 1 つ〜2 つに当たる）。
//!
//! 各部は GPUI の Entity。作るのは shell（`Views::build`）で、どの部からも `views(cx).viewer` のように取れる
//! （たとえば画像一覧がダブルクリックで拡大の窓を開く）。開いているロットの状態は `crate::model::model(cx)`。

pub mod calc;
pub mod classify;
pub mod compare;
pub mod desktop;
pub mod filters;
pub mod grid;
pub mod info;
pub mod layout;
pub mod lotnav;
pub mod lottable;
pub mod map;
pub mod pairs;
pub mod pins;
pub mod pitch;
pub mod report;
pub mod settings;
pub mod splash;
pub mod tree;
pub mod viewer;

use crate::theme::{pal, u};
use gpui::prelude::*;
use gpui::{div, rgb, App, AppContext, Entity, Global, Window};

/// 画面の各部（どこからでも `views(cx)` で取る）。
#[derive(Clone)]
pub struct Views {
    pub tree: Entity<tree::TreeView>,
    pub classify: Entity<classify::ClassifyView>,
    pub grid: Entity<grid::GridView>,
    pub grid_toolbar: Entity<grid::GridToolbar>,
    pub load_band: Entity<grid::LoadBand>,
    pub viewer: Entity<viewer::Viewer>,
    pub map: Entity<map::MapBlock>,
    pub big_map: Entity<map::BigMap>,
    pub pairs: Entity<pairs::PairsView>,
    pub pair_viewer: Entity<pairs::PairViewer>,
    pub pitch: Entity<pitch::PitchView>,
    pub compare: Entity<compare::CompareView>,
    pub summary: Entity<info::SummaryBar>,
    pub card_zone: Entity<info::CardZone>,
    pub image_info: Entity<info::ImageInfo>,
    pub lot_info: Entity<info::LotInfo>,
    pub data_items: Entity<pins::DataItems>,
    pub lot_table: Entity<lottable::LotTable>,
    /// 品質異常（ロット表と同じ部品。出どころが品質データ）
    pub quality: Entity<lottable::LotTable>,
    /// 作業実績（設備ごとの実績の一覧。同じ部品）
    pub work: Entity<lottable::LotTable>,
    pub filter_bar: Entity<filters::FilterBar>,
    pub filter_window: Entity<filters::FilterWindow>,
    pub settings: Entity<settings::SettingsWindow>,
    pub version_box: Entity<desktop::VersionBox>,
    pub desktop_bars: Entity<desktop::DesktopBars>,
    pub layout_menu: Entity<layout::LayoutMenu>,
    pub report: Entity<report::ReportWindow>,
    pub calc: Entity<calc::CalcView>,
}

impl Global for Views {}

pub fn views(cx: &App) -> Views {
    cx.global::<Views>().clone()
}

impl Views {
    /// 各部を作り、どこからでも取れるようにする（作る順に、前の部を使ってよい）。
    pub fn build(window: &mut Window, cx: &mut App) -> Views {
        let v = Views {
            tree: cx.new(|cx| tree::TreeView::new(window, cx)),
            classify: cx.new(|cx| classify::ClassifyView::new(window, cx)),
            grid: cx.new(|cx| grid::GridView::new(window, cx)),
            grid_toolbar: cx.new(|cx| grid::GridToolbar::new(window, cx)),
            load_band: cx.new(|cx| grid::LoadBand::new(window, cx)),
            viewer: cx.new(|cx| viewer::Viewer::new(window, cx)),
            map: cx.new(|cx| map::MapBlock::new(window, cx)),
            big_map: cx.new(|cx| map::BigMap::new(window, cx)),
            pairs: cx.new(|cx| pairs::PairsView::new(window, cx)),
            pair_viewer: cx.new(|cx| pairs::PairViewer::new(window, cx)),
            pitch: cx.new(|cx| pitch::PitchView::new(window, cx)),
            compare: cx.new(|cx| compare::CompareView::new(window, cx)),
            summary: cx.new(|cx| info::SummaryBar::new(window, cx)),
            card_zone: cx.new(|cx| info::CardZone::new(window, cx)),
            image_info: cx.new(|cx| info::ImageInfo::new(window, cx)),
            lot_info: cx.new(|cx| info::LotInfo::new(window, cx)),
            data_items: cx.new(|cx| pins::DataItems::new(window, cx)),
            lot_table: cx.new(|cx| lottable::LotTable::new(window, cx)),
            quality: cx.new(|cx| lottable::LotTable::new_data(lottable::quality::Role::Quality, window, cx)),
            work: cx.new(|cx| lottable::LotTable::new_data(lottable::quality::Role::Work, window, cx)),
            filter_bar: cx.new(|cx| filters::FilterBar::new(window, cx)),
            filter_window: cx.new(|cx| filters::FilterWindow::new(window, cx)),
            settings: cx.new(|cx| settings::SettingsWindow::new(window, cx)),
            version_box: cx.new(|cx| desktop::VersionBox::new(window, cx)),
            desktop_bars: cx.new(|cx| desktop::DesktopBars::new(window, cx)),
            layout_menu: cx.new(|cx| layout::LayoutMenu::new(window, cx)),
            report: cx.new(|cx| report::ReportWindow::new(window, cx)),
            calc: cx.new(|cx| calc::CalcView::new(window, cx)),
        };
        cx.set_global(v.clone());
        v
    }
}

/// 撮影の場面: 試験のロットを開いて読み終えたあと `run` を呼び、`settle_ms` だけ待ってから撮る。
/// 名前は `<部>-<状態>`（例 `viewer-measure`）。撮った画像は `<名前>-<幅>.png`。
pub struct Scene {
    pub name: &'static str,
    pub run: fn(&mut Window, &mut App),
    pub settle_ms: u64,
}

/// 全部の場面（examples/shoot.rs が使う）。
pub fn all_scenes() -> Vec<Scene> {
    [
        tree::scenes(),
        classify::scenes(),
        grid::scenes(),
        viewer::scenes(),
        map::scenes(),
        pairs::scenes(),
        pitch::scenes(),
        compare::scenes(),
        lotnav::scenes(),
        info::scenes(),
        pins::scenes(),
        lottable::scenes(),
        filters::scenes(),
        settings::scenes(),
        desktop::scenes(),
        layout::scenes(),
        splash::scenes(),
        report::scenes(),
        calc::scenes(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// 重ねて出す窓（拡大・比較・フィルタ・設定・データ項目・配置の選び・印刷と PDF）。Esc で上から閉じる。
pub trait Overlay {
    fn is_open(&self) -> bool;
    fn close(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>)
    where
        Self: Sized;
}

/// 開いている窓のうちいちばん上を閉じる（無ければ false）。重なりの順は shell が描く順の逆。
pub fn close_top(window: &mut Window, cx: &mut App) -> bool {
    let v = views(cx);
    macro_rules! try_close {
        ($e:expr) => {
            if $e.read(cx).is_open() {
                $e.update(cx, |x, cx| x.close(window, cx));
                return true;
            }
        };
    }
    try_close!(v.report);
    try_close!(v.layout_menu);
    try_close!(v.data_items);
    try_close!(v.settings);
    try_close!(v.filter_window);
    try_close!(v.pair_viewer);
    try_close!(v.viewer);
    false
}

/// ドラッグで運ぶ物: 画像のカード（画像一覧 → 仕分けのグループ）。keys は cab/name。
#[derive(Clone, Debug)]
pub struct DragImages {
    pub keys: Vec<String>,
    pub label: String,
}

/// ドラッグで運ぶ物: 表示項目（データ項目の窓・置き場 → 置き場）。pin_id は置いてある札を移すとき。
#[derive(Clone, Debug)]
pub struct DragPin {
    pub file: String,
    pub key: String,
    /// lot・image・both（置ける場所の見分け）
    pub scope: String,
    pub pin_id: Option<String>,
    pub label: String,
}

/// ドラッグ中に指の下に出す札（運ぶ物の名前）。
pub struct DragPreview(pub gpui::SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .px(u(8.))
            .py(u(2.))
            .rounded(u(10.))
            .bg(rgb(pal::PINBG))
            .border_1()
            .border_color(rgb(pal::PIN_LINE))
            .text_color(rgb(pal::PIN))
            .text_size(u(12.))
            .child(self.0.clone())
    }
}
