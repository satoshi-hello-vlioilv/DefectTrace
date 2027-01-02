//! 画面の枠組み（版 4.14 の index.html の骨組み）: 見出し帯・帯（ショートカット・促し）・窓の切り替え・欄とブロック・中央・下の状態・
//! 重ねて出す窓。各部の中身は views の各ファイル。

use crate::keys::{self, Dir, Go, Leave, Typing};
use crate::model::{model, Mode, ModelEvent, View};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::layout::{layout_state, LayoutState};
use crate::views::{close_top, lotnav, once, views, Overlay, Views};
use crate::widgets::{btn_ghost, count_badge, tip, DragEnd};
use gpui::prelude::*;
use gpui::{
    actions, div, px, rgb, AnyElement, App, Context, Entity, FocusHandle, FontWeight, KeyBinding, MouseButton, MouseMoveEvent,
    MouseUpEvent, SharedString, Window,
};

actions!(
    dt,
    [OpenViewer, PressSpot, NextInput, PrevInput, CloseTop, FindItems, ToggleCalc, OpenPrint, LotNewer, LotOlder, LotDone, CopyImages]
);

/// 窓の幅がこれより狭いときは、見出しの帯の補いの字（開いているロット・今の版・勧める訳）を畳み、窓の切り替えと操作に幅を譲る。
pub const WIDE: f32 = 1600.0;

/// Ctrl+P・Ctrl+K を受ける所: 画面全体（入力欄に字を打っているときは受けない。入力欄の中の Ctrl+K・Ctrl+P を奪わない）。
pub const KEYS_OUTSIDE_INPUT: &str = "DtMain && !Input";
/// 1 行の欄に打っている間（複数行の欄は `DtKeep` で囲み、↑ ↓ を行の間の動きに残す）。
pub const KEYS_IN_LINE: &str = "(DtMain > Input) && !DtKeep";

/// Ctrl+K の行き先（計算の画面にいれば画像を見るへ、ほかからは計算の画面へ）。
pub fn calc_toggle_target(now: Mode) -> Mode {
    if now == Mode::Calc {
        Mode::Images
    } else {
        Mode::Calc
    }
}

/// キーの割り当て（画面全体。入力欄の中では入力欄が先に受ける）。
pub fn bind_keys(cx: &mut App) {
    let arrows = [
        ("up", "shift-up", Dir::Up),
        ("down", "shift-down", Dir::Down),
        ("left", "shift-left", Dir::Left),
        ("right", "shift-right", Dir::Right),
        ("pageup", "shift-pageup", Dir::PageUp),
        ("pagedown", "shift-pagedown", Dir::PageDown),
        ("home", "shift-home", Dir::Home),
        ("end", "shift-end", Dir::End),
    ];
    for (k, with_shift, dir) in arrows {
        let go = |extend| Go { dir, extend };
        cx.bind_keys([
            KeyBinding::new(k, go(false), Some(KEYS_OUTSIDE_INPUT)),
            KeyBinding::new(with_shift, go(true), Some(KEYS_OUTSIDE_INPUT)),
        ]);
    }
    cx.bind_keys([
        // 打っている欄（1 行）から、↑ ↓ で並びへ移る
        KeyBinding::new("up", Leave { dir: Dir::Up }, Some(KEYS_IN_LINE)),
        KeyBinding::new("down", Leave { dir: Dir::Down }, Some(KEYS_IN_LINE)),
        KeyBinding::new("space", PressSpot, Some(KEYS_OUTSIDE_INPUT)),
        // 字を打つ欄の間（部品集の Tab は、幕の後ろの欄や、矢印と別の輪が付くつまみへも行くため、ここで受ける）
        KeyBinding::new("tab", NextInput, Some("DtMain")),
        KeyBinding::new("shift-tab", PrevInput, Some("DtMain")),
    ]);
    cx.bind_keys([
        // 打っている欄の Enter は、その欄の物（所見を残す・木から探す など）
        KeyBinding::new("enter", OpenViewer, Some(KEYS_OUTSIDE_INPUT)),
        KeyBinding::new("escape", CloseTop, Some("DtMain")),
        KeyBinding::new("ctrl-f", FindItems, Some("DtMain")),
        // 計算の画面を開く・画像を見るへ戻る（切り替えの字の説明と、下の案内の行に出す）
        KeyBinding::new("ctrl-k", ToggleCalc, Some(KEYS_OUTSIDE_INPUT)),
        // 印刷・PDF（選んでいれば選んだ画像、無ければ表示中の画像。⎙ のボタンの字の説明と、下の案内の行に出す）
        KeyBinding::new("ctrl-p", OpenPrint, Some(KEYS_OUTSIDE_INPUT)),
        // ロットの送り（木の上下）・確認済にして次へ・選んだ画像のコピー
        KeyBinding::new("ctrl-up", LotNewer, Some(KEYS_OUTSIDE_INPUT)),
        KeyBinding::new("ctrl-down", LotOlder, Some(KEYS_OUTSIDE_INPUT)),
        KeyBinding::new("ctrl-enter", LotDone, Some(KEYS_OUTSIDE_INPUT)),
        KeyBinding::new("ctrl-c", CopyImages, Some(KEYS_OUTSIDE_INPUT)),
    ]);
}

/// 欄の幅を変えているところ（欄・つかんだ x・そのときの幅・右の欄なら逆向き）。
struct Resize {
    col: String,
    x0: f32,
    w0: f32,
    rev: bool,
}

pub struct MainView {
    focus: FocusHandle,
    views: Views,
    layout: Entity<LayoutState>,
    resize: Option<Resize>,
    ready: bool,
    /// 欄の高さ（測った値。ブロックの最小の高さが欄に入りきるかを見る）
    col_h: std::rc::Rc<std::cell::Cell<f32>>,
}

impl MainView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = model(cx);
        let views = Views::build(window, cx);
        let layout = layout_state(cx);
        cx.subscribe(&m, |_, _, e: &ModelEvent, cx| {
            if matches!(e, ModelEvent::ViewChanged | ModelEvent::LotOpened | ModelEvent::Status | ModelEvent::LinkReady) {
                cx.notify();
            }
        })
        .detach();
        cx.observe(&layout, |_, _, cx| cx.notify()).detach();
        // 見出しの道筋に計算しているロットを出す（取り込んだら描き直す）
        cx.observe(&views.calc, |_, _, cx| cx.notify()).detach();
        // 使用を止められた・許可された（心拍の答え）
        cx.observe(&views.desktop_bars, |_, _, cx| cx.notify()).detach();
        // 新着の知らせ・印
        cx.observe(&views.tree, |_, _, cx| cx.notify()).detach();
        cx.observe(&crate::marks::marks(cx), |_, _, cx| cx.notify()).detach();
        m.update(cx, |m, cx| m.load_pins_first(cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // 打っていた欄が小窓ごと消えても、キーは画面が受ける
        cx.on_focus_lost(window, |me, w, cx| w.focus(&me.focus, cx)).detach();
        cx.intercept_keystrokes(|_, _, _| keys::keyed()).detach();
        // ロットを開いた・画面を替えたら、矢印は中央（画像・表）が受ける。
        // キーで動かしている木・打っている欄から、キーで開いたときは、続けて次のロットを選べるように、そこに残す（Esc で画像へ）
        cx.subscribe(&m, |_, _, e: &ModelEvent, _| match e {
            ModelEvent::LotOpened if !keys::by_mouse() && (keys::marked() || keys::typing_now().is_some()) => {}
            ModelEvent::ViewChanged | ModelEvent::LotOpened => {
                keys::set_zone(None);
            }
            _ => {}
        })
        .detach();
        MainView { focus, views, layout, resize: None, ready: false, col_h: Default::default() }
    }

    // ------------------------------------------------------------ 見出し帯
    /// 使用を止められている間の画面: 見出し（名前と版・更新）と断りの面だけ。受けるキーは、面の中のボタンを選ぶ・押すだけ。
    fn blocked(&self, cover: AnyElement, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        div()
            .id("dt-main")
            .key_context("DtMain")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(pal::BG))
            .text_color(rgb(pal::TXT))
            .text_size(u(fs::MD))
            .font_family(crate::theme::ui_font())
            .on_action(cx.listener(|_, g: &Go, w, cx| {
                let g = g.clone();
                w.defer(cx, move |w, cx| arrow(g.dir, g.extend, w, cx));
            }))
            .on_action(|_: &PressSpot, w, cx| {
                w.defer(cx, |w, cx| {
                    keys::press(w, cx);
                })
            })
            .child(keys::begin())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(u(44.))
                    .px(u(12.))
                    .bg(rgb(pal::HEAD))
                    .text_color(rgb(pal::PANE))
                    .text_size(u(fs::LG))
                    .child(dt_core::brand::brand().name.clone()),
            )
            .child(cover)
            .into_any_element()
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx);
        // 転写・ピッチ計算のときは、開いているロットでなく、計算しているロット（LotDsp から取り込んだ物）を枠の札「計算 L7150C0」で出す。
        // 開いているロットと違うロットなら「⚠ 別のロット」の札を足す（色だけでなく印と字で分ける。開いているロットで計算し直す
        // ボタンは左の「計算するロット」の札の先頭）。引いている間は、引いているロットを出す（前に計算したロットより先に）
        let calc_crumb = (m.read(cx).mode == Mode::Calc).then(|| {
            let c = self.views.calc.read(cx);
            let (lab, busy) = (c.lot_label(), c.busy_lot());
            let other = crate::views::calc::other_lot(cx);
            let chip = div()
                .id("calcCrumb")
                .flex()
                .flex_none()
                .items_center()
                .gap(u(6.))
                .px(u(8.))
                .py(u(2.))
                .rounded(u(4.))
                .border_1()
                .border_color(rgb(pal::HEAD_LINE))
                .text_color(rgb(pal::HEAD_TXT))
                .whitespace_nowrap()
                .child("計算");
            let chip = match (busy, lab) {
                (Some(no), _) => chip
                    .tooltip(tip(format!("計算するロット {no} を LotDsp から引いています")))
                    .child(div().font_family(mono_font()).text_color(rgb(pal::PANE)).font_weight(FontWeight::BOLD).child(no))
                    .child("を引いています…"),
                (None, Some((no, via))) => chip
                    .tooltip(tip(if via.is_empty() {
                        format!("計算しているロット {no}")
                    } else {
                        format!("計算しているロット {no}（{via} から取り込み）")
                    }))
                    .child(div().font_family(mono_font()).text_color(rgb(pal::PANE)).font_weight(FontWeight::BOLD).child(no))
                    .when(!via.is_empty(), |d| d.child(format!("（{via}）"))),
                (None, None) => chip.tooltip(tip("計算するロットは、左の欄で LotDsp から引く")).child("まだ引いていません"),
            };
            div().flex().flex_none().items_center().gap(u(6.)).child(chip).children(other.map(|open| {
                crate::widgets::flag("⚠ 別のロット", crate::widgets::Tone::Warn)
                    .id("calcOther")
                    .tooltip(tip(format!("開いているロットは {open}。計算しているロットとは別です")))
            }))
        });
        // 品質異常は開いているロットと関わらない（見ている表を出す）
        let data = match m.read(cx).mode {
            Mode::Quality => Some((&self.views.quality, "品質異常")),
            Mode::Work => Some((&self.views.work, "作業実績")),
            _ => None,
        };
        let q_crumb = data.map(|(v, name)| {
            let mut path = v.read(cx).data_crumbs();
            let last = path.pop().unwrap_or_default();
            div()
                .flex()
                .gap(u(8.))
                .text_color(rgb(pal::HEAD_TXT))
                .whitespace_nowrap()
                .min_w_0()
                .overflow_hidden()
                .child(name)
                .children(path.into_iter().flat_map(|p| ["›".to_string(), p]))
                .child("›")
                .child(div().text_color(rgb(pal::PANE)).font_weight(FontWeight::BOLD).child(last))
        });
        let win_w = f32::from(window.viewport_size().width);
        // 画像を見る画面では、ロットの札（topbar.rs の LotCard）が開いているロットを示す。狭い窓では切り替えに幅を譲る
        let wide = win_w >= WIDE && m.read(cx).mode != Mode::Images;
        let crumb = m.read(cx).lot.clone().filter(|_| wide && calc_crumb.is_none() && q_crumb.is_none()).map(|l| {
            div()
                .flex()
                .gap(u(8.))
                .font_family(mono_font())
                .text_color(rgb(pal::HEAD_TXT))
                .whitespace_nowrap()
                .overflow_hidden()
                .child(l.eq.clone())
                .child("›")
                .child(l.date())
                .child("›")
                .child(div().text_color(rgb(pal::PANE)).font_weight(FontWeight::BOLD).child(l.time()))
        });
        // 新着の知らせは木の見出しに出す。木が出ていない窓・配置では、ここに
        let tree_on = matches!(m.read(cx).mode, Mode::Images | Mode::Table)
            && self.columns(f32::from(window.viewport_size().width), cx).iter().any(|c| self.live_ids(c.0, cx).iter().any(|i| i == "tree"));
        let news = (!tree_on).then(|| lotnav::fresh_pill(self.views.tree.read(cx).fresh(), cx)).flatten();
        let v = self.views.clone();
        let (v2, v3) = (v.clone(), v.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(14.))
            .px(u(12.))
            .h(u(44.))
            .bg(rgb(pal::HEAD))
            .text_color(rgb(pal::PANE))
            .child(
                div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).id("logo").tooltip(tip("検査計画像ビュワー")).child("DefectTrace"),
            )
            .child(self.tabs(cx))
            .children(crumb)
            .children(q_crumb)
            .children(calc_crumb)
            .child(div().flex_1())
            .children(news)
            .child(v.version_box.clone())
            .when(!m.read(cx).mode.full(), |d| {
                let lm = self.views.layout_menu.clone();
                d.child(
                    btn_ghost("layBtn", "▥ 配置 ▾")
                        .tooltip(tip("画面の配置: 欄の数・よく使う形を選ぶ（ブロックは見出しの ⠿ をつかんで移す）"))
                        .on_click(move |_, _, cx| {
                            lm.update(cx, |d, cx| {
                                d.open = !d.open;
                                cx.notify();
                            })
                        }),
                )
            })
            .child(btn_ghost("btnSources", "☰ データ項目").tooltip(tip("表示する項目を探して、表示先へ置く")).on_click(move |_, _, cx| {
                v2.data_items.update(cx, |d, cx| {
                    d.open = true;
                    cx.notify();
                })
            }))
            .child(
                btn_ghost("btnSettings", crate::views::settings::button_label(cx))
                    .tooltip(tip("この PC・使用状況・配布・使用の履歴"))
                    .on_click(move |_, _, cx| {
                        v3.settings.update(cx, |d, cx| {
                            d.open = true;
                            cx.notify();
                        })
                    }),
            )
    }

    /// 「転写・ピッチ計算」のタブに添える、開いているロットの工程の先取りの様子（取得中・✓ 取得済み・未取得）。読めなくても騒がず、
    /// 次の操作は計算の画面で出す。計算の画面を出している間は、画面そのものが様子を示すので添えない。
    fn ahead_mark(&self, mode: Mode, cx: &Context<Self>) -> Option<impl IntoElement> {
        use crate::views::calc::AheadState;
        if mode == Mode::Calc {
            return None;
        }
        let (text, ink, why) = match self.views.calc.read(cx).ahead_state(cx)? {
            AheadState::Asking(no) => ("取得中…", pal::HEAD_TXT, format!("開いているロット {no} の工程を LotDsp から取っています")),
            AheadState::Ready(no, at) => {
                ("✓ 取得済み", 0x8fd6a4, format!("開いているロット {no} の工程を取ってあります（{at}）。切り替えるとすぐ使えます"))
            }
            AheadState::Failed(why) => {
                ("未取得", pal::HEAD_TXT, format!("開いているロットの工程を先に取れませんでした: {why}。切り替えると次の操作が出ます"))
            }
        };
        Some(
            div()
                .id("calcAhead")
                .text_size(u(fs::SM))
                .font_weight(FontWeight::NORMAL)
                .text_color(rgb(ink))
                .whitespace_nowrap()
                .tooltip(tip(why))
                .child(text),
        )
    }

    // ------------------------------------------------------------ 窓の切り替え（画像を見る／ロット表 など。見出しの帯の中）
    fn tabs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let m = model(cx);
        let mode = m.read(cx).mode;
        let n = self.views.lot_table.read(cx).tab_count();
        let qn = self.views.quality.read(cx).tab_count();
        let tab =
            |id: &'static str, icon: &'static str, label: &'static str, on: bool, badge: Option<usize>, to: Mode, tipx: &'static str| {
                let m = m.clone();
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .px(u(9.))
                    .h_full()
                    .border_b_2()
                    .border_color(if on { rgb(pal::PANE) } else { gpui::transparent_black().into() })
                    .when(on, |d| d.bg(gpui::rgba(0xffffff22)))
                    .text_color(rgb(if on { pal::PANE } else { pal::HEAD_TXT }))
                    .whitespace_nowrap()
                    .text_size(u(fs::MD))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(pal::PANE)))
                    .tooltip(tip(tipx))
                    .on_click(move |_, _, cx| m.update(cx, |m, cx| m.set_mode(to, cx)))
                    .child(icon)
                    .child(label)
                    .children(badge.map(|n| count_badge(n.to_string())))
            };
        div()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .child(tab(
                "mode-grid",
                "▣",
                "画像を見る",
                mode == Mode::Images,
                None,
                Mode::Images,
                "開いたロットの画像・MAP・ロット情報を見る（計算の画面から Ctrl+K）",
            ))
            .child(tab(
                "mode-list",
                "▦",
                "ロット表",
                mode == Mode::Table,
                n,
                Mode::Table,
                "左の木で選んだ設備・年・月・日の下のロットを表にし、ロット単位の値を全件書き出す",
            ))
            .child(tab(
                "mode-quality",
                "▤",
                "品質異常",
                mode == Mode::Quality,
                qn,
                Mode::Quality,
                "品質データ（共有の品質の台帳を手元へ写した物）を一覧にし、条件で絞って書き出す。ロット番号をダブルクリックで計算へ",
            ))
            .child(tab(
                "mode-work",
                "▥",
                "作業実績",
                mode == Mode::Work,
                None,
                Mode::Work,
                "設備ごとの作業実績を一覧にする。ロットごとの設備の履歴は、ロット表の「履歴」と「通った設備」で使う",
            ))
            .child(
                tab(
                    "mode-calc",
                    "⇔",
                    "転写・ピッチ計算",
                    mode == Mode::Calc,
                    None,
                    Mode::Calc,
                    "LotDsp からロットの工程を取り込み、転写距離とロールのピッチを計算する（Ctrl+K。もう一度で画像を見るへ戻る）",
                )
                .children(self.ahead_mark(mode, cx)),
            )
    }

    // ------------------------------------------------------------ 欄（ブロックを上から並べる）
    /// 欄に出すブロック。ロット表のときは画像の見方のブロック（画像情報・MAP・ロット情報）を出さない（版 4.14 の layout-view.js の render）。
    fn live_ids(&self, col: &str, cx: &App) -> Vec<String> {
        // 転写・ピッチ計算は、窓いっぱいに自分の欄（検索・条件・結果）と表を並べる
        if model(cx).read(cx).mode.full() {
            return vec![];
        }
        let table = model(cx).read(cx).mode == Mode::Table;
        let ids = self.layout.read(cx).layout.place.get(col).cloned().unwrap_or_default();
        ids.into_iter().filter(|id| !(table && matches!(id.as_str(), "img" | "map" | "lot"))).collect()
    }

    /// 出す欄と、その幅。中央（画像一覧）に最小の幅（420px か窓の 38%）を残す: 欄の幅（覚えた幅か標準）の和が入りきらなければ、
    /// 欄を比率で細くする（覚えた幅は変えない。版 4.14 の roomForCenter）。中身の無い欄は出さない。
    fn columns(&self, window_w: f32, cx: &App) -> Vec<(&'static str, f32)> {
        const MIN_W: [(&str, f32); 3] = [("left", 180.), ("col2", 180.), ("right", 300.)]; // 右は MAP の操作が 1 行に入る幅
        let ls = self.layout.read(cx);
        let docks: Vec<&'static str> = ls.layout.shown_cols().iter().copied().filter(|c| !self.live_ids(c, cx).is_empty()).collect();
        let room = window_w - (window_w * 0.38).max(420.) - docks.len() as f32 * 5.;
        let sum: f32 = docks.iter().map(|c| ls.width(c)).sum();
        let k = if sum > room && sum > 0. { room / sum } else { 1. };
        docks
            .into_iter()
            .map(|c| {
                let min = MIN_W.iter().find(|m| m.0 == c).map_or(180., |m| m.1);
                (c, (ls.width(c) * k).round().max(min))
            })
            .collect()
    }

    fn column(&self, col: &'static str, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let ids = self.live_ids(col, cx);
        let ls = self.layout.read(cx);
        let weights: Vec<(String, f32, bool)> =
            ids.iter().map(|id| (id.clone(), ls.layout.w.get(id).copied().unwrap_or(1.0), ls.shows_folded(id))).collect();
        let open_sum = weights.iter().filter(|x| !x.2).map(|x| x.1).sum::<f32>().max(f32::EPSILON);
        let v = &self.views;
        // 最小の高さ（木・MAP）。欄に入りきらないときは MAP の分を減らす（ほかのブロックの見出しと木を押し出さない。
        // 減らした分は MAP の中を縦に送って見る）
        const HEAD: f32 = 32.0;
        const SPLIT: f32 = 8.0;
        let card = v.lot_card.read(cx).height(cx);
        let tree_min = if weights.iter().any(|x| x.0 == "tree" && !x.2) { v.tree.read(cx).min_height() + card } else { 0.0 };
        // ほかのブロック（木・MAP 以外）の見出しと境目。開いているブロックは中身にも最小の高さ（BODY_MIN）を残す
        // （0 まで潰すと、中身もスクロールバーも見えず、たたんだように見える。中身は block の枠が縦に送る）
        const BODY_MIN: f32 = 56.0;
        let heads = weights.iter().filter(|x| x.0 != "tree").count() as f32 * HEAD + weights.len().saturating_sub(1) as f32 * SPLIT;
        let n_open = weights.iter().filter(|x| x.0 != "tree" && x.0 != "map" && !x.2).count() as f32;
        let map_open = weights.iter().any(|x| x.0 == "map" && !x.2);
        let col_h = self.col_h.get();
        let want = v.map.read(cx).min_height(cx);
        // ロットの札に回せる余り: 木・MAP の図・ほかのブロックの中身（BODY）が、送らずに見える高さを先に取る
        const BODY: f32 = 165.0;
        if tree_min > 0.0 && col_h > 0.0 {
            let map = if map_open { want } else { 0.0 };
            let spare = col_h - (tree_min - card) - heads - map - n_open * BODY;
            v.lot_card.update(cx, |c, cx| c.set_room(spare, width, cx));
        }
        let (body_min, map_min) = if col_h > 0.0 {
            let avail = (col_h - tree_min - heads).max(0.0);
            let n = n_open + if map_open { 1.0 } else { 0.0 };
            let body = if n > 0.0 { (avail / n).min(BODY_MIN) } else { 0.0 };
            (body, want.min(HEAD + (avail - n_open * body).max(body)))
        } else {
            (BODY_MIN, want)
        };
        let mut children: Vec<AnyElement> = vec![];
        for (i, (id, w, folded)) in weights.into_iter().enumerate() {
            let view: AnyElement = match id.as_str() {
                "tree" => v.tree.clone().into_any_element(),
                "cls" => v.classify.clone().into_any_element(),
                "img" => v.image_info.clone().into_any_element(),
                "map" => v.map.clone().into_any_element(),
                "lot" => v.lot_info.clone().into_any_element(),
                _ => continue,
            };
            // ブロックの間の境目（ドラッグで上下の高さ・ダブルクリックで元の高さ。layout.rs）
            if i > 0 {
                if let (Some(a), Some(b)) = (crate::views::layout::static_id(&ids[i - 1]), crate::views::layout::static_id(&id)) {
                    children.push(crate::views::layout::hsplit(a, b, cx));
                }
            }
            let mut slot = div().flex().flex_col().min_h_0().overflow_hidden();
            if folded {
                slot = slot.flex_none();
            } else {
                // 開いているブロックの重みの和で割る（和が 1 未満だと、flex は空いた高さの一部しか配らず、下が空く）
                let share = w / open_sum;
                slot.style().flex_grow = Some(share);
                slot.style().flex_shrink = Some(1.0);
                // ロットの欄 = 重みの分 ＋ 札の分（card_room）になる元の高さ
                let basis = if id == "tree" && share < 0.99 { crate::views::layout::card_room(cx) / (1.0 - share) } else { 0.0 };
                slot.style().flex_basis = Some(px(basis).into());
                // ロットの木は、置き場を開いても木の行が隠れない高さより低くしない（版 4.14 の .blk[data-blk=tree] の最小の高さ）
                if id == "tree" {
                    slot = slot.min_h(px(tree_min));
                }
                // MAP は、図の下の凡例・横と縦の札が欄の下端で切れない高さより低くしない（欄に入りきる範囲で）
                if id == "map" {
                    slot = slot.min_h(px(map_min));
                } else if id != "tree" {
                    slot = slot.min_h(px(HEAD + body_min));
                }
            }
            children.push(slot.child(view).into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .min_h_0()
            .bg(rgb(pal::PANE))
            .relative()
            .child(crate::widgets::measure(self.col_h.clone(), false, cx.entity_id()))
            .children(children)
    }

    /// 欄の境目（ドラッグで幅を変える）。rev: 右の欄（左へ動かすと広がる）。
    fn splitter(&self, col: &'static str, rev: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.resize.as_ref().is_some_and(|r| r.col == col);
        div()
            .id(SharedString::from(format!("split-{col}")))
            .flex_none()
            .w(px(5.))
            .h_full()
            .bg(if on { rgb(pal::ACC) } else { rgb(pal::LINE) })
            .hover(|s| s.bg(rgb(pal::ACC)))
            .cursor_col_resize()
            .tooltip(tip("ドラッグで幅を変更"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |me, e: &gpui::MouseDownEvent, _, cx| {
                    let w0 = me.layout.read(cx).width(col);
                    me.resize = Some(Resize { col: col.into(), x0: f32::from(e.position.x), w0, rev });
                    cx.notify();
                }),
            )
    }

    fn on_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.resize else { return };
        if !e.dragging() {
            self.on_up(
                &gpui::MouseUpEvent { button: MouseButton::Left, position: e.position, modifiers: e.modifiers, click_count: 1 },
                window,
                cx,
            );
            return;
        }
        let dx = f32::from(e.position.x) - r.x0;
        let max = f32::from(window.viewport_size().width) * 0.6;
        let w = (r.w0 + if r.rev { -dx } else { dx }).clamp(180.0, max);
        let col = r.col.clone();
        self.layout.update(cx, |l, cx| l.set_width(&col, w, cx));
    }

    fn on_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.resize.take().is_some() {
            let l = self.layout.read(cx);
            let ws = l.widths.clone();
            for (c, w) in ws {
                crate::prefs::set_pref(cx, &format!("w_{c}"), w);
            }
            cx.notify();
        }
    }

    fn center(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx);
        let (mode, view) = (m.read(cx).mode, m.read(cx).view);
        let v = &self.views;
        if mode == Mode::Table {
            return div().flex().flex_col().flex_1().min_w_0().min_h_0().child(v.lot_table.clone());
        }
        if mode == Mode::Calc {
            return div().flex().flex_col().flex_1().min_w_0().min_h_0().child(v.calc.clone());
        }
        if mode == Mode::Quality {
            return div().flex().flex_col().flex_1().min_w_0().min_h_0().child(v.quality.clone());
        }
        if mode == Mode::Work {
            return div().flex().flex_col().flex_1().min_w_0().min_h_0().child(v.work.clone());
        }
        let body: AnyElement = match view {
            View::Grid => v.grid.clone().into_any_element(),
            View::Map => v.big_map.clone().into_any_element(),
            View::Pairs => v.pairs.clone().into_any_element(),
            View::Pitch => v.pitch.clone().into_any_element(),
            View::Compare => v.compare.clone().into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(pal::BG))
            .child(v.top.clone())
            .child(v.load_band.clone())
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
    }

    /// 打っている欄で ↑ ↓ を押した: 計算の表は上下の行の同じ列へ、ほかは欄を離れて並びへ。
    fn leave_input(&mut self, dir: Dir, w: &mut Window, cx: &mut Context<Self>) {
        if self.views.calc.update(cx, |c, cx| c.edit_move(dir.sign(), w, cx)) {
            return;
        }
        w.focus(&self.focus, cx);
        // 所見を書いた後は、次の画像へ（書いた字は、画像が替わるときに残る）
        if keys::zone().as_deref() == Some("img") {
            keys::set_zone(None);
        }
        w.defer(cx, move |w, cx| arrow(dir, false, w, cx));
    }

    /// 下の案内: いま矢印が何を動かすか（押した欄・中央の画面ごと）を先に、続けて、ほかのキー。
    fn key_hint(&self, typing: Option<Typing>, cx: &App) -> String {
        use crate::views::lottable::LookAs;
        let (mode, view) = (model(cx).read(cx).mode, model(cx).read(cx).view);
        match (typing, keys::modal_open()) {
            (Some(Typing::Lines), true) => return "↑↓ 行を動く / Enter 改行 / Esc 閉じる".into(),
            (Some(Typing::Line), true) => return "↑↓ ほかの項目へ / Tab 次の字の欄 / Esc 閉じる".into(),
            (None, true) => return "↑↓←→ 選ぶ / Enter 押す / Esc 閉じる".into(),
            _ => {}
        }
        let back = if mode == Mode::Images { "Esc 画像へ戻る" } else { "Esc 表へ戻る" };
        // 選んでいる欠陥が何枚にも写っているときだけ
        let more = if model(cx).read(cx).once_key().is_some() { " / Space 続きの画像" } else { "" };
        if typing.is_some() && self.views.calc.read(cx).is_editing() {
            return "Enter 下の行へ / ↑↓ 上下の行へ / Esc 直すのを終える".into();
        }
        if typing.is_some() {
            return match keys::zone().as_deref() {
                Some("tree") => format!("↓ 下の並びへ / Enter 1 件なら開く・ほかの日からも探す / {back}"),
                Some("img") => format!("Enter 所見を残す / ↑↓ 上下の画像へ（書いた字は残ります） / {back}"),
                Some(_) => format!("↑↓ この欄を動く / {back}"),
                None => format!("↑↓ 上下の欄へ / {back}"),
            };
        }
        match keys::zone().as_deref() {
            Some("tree") => return format!("↑↓ ロットの木を動く / → 広げる / ← たたむ / Enter 開く / {back}"),
            Some("map") if mode == Mode::Images && view == View::Grid => return format!("↑↓←→ 近い欠陥へ / Enter 拡大 / {back}"),
            Some(_) if keys::zone_only_scrolls() => return format!("↑↓ この欄を送る / ←→ 画像を送る / {back}"),
            Some(_) => return format!("↑↓←→ この欄を動く / Enter 押す / {back}"),
            None => {}
        }
        let done = crate::views::lotnav::done_label(cx);
        // 表の行: 横に送れるほど広い表だけ、← → を案内する
        let rows = |rest: &str| format!("↑↓ 行を選ぶ / {}{rest}", if keys::wide() { "←→ 横に送る / " } else { "" });
        let grouped = || rows("Enter まとまりを開閉・行ならロットを開く / 見出しを押す 並べ替え");
        let lots = format!("Ctrl+↑↓ 前後のロット / Ctrl+Enter {done}");
        let none = "↓ 条件を外すボタンへ / Enter 全件を見る / Ctrl+K 計算";
        match (mode, view) {
            (Mode::Calc, _) => "↑↓←→ 欄を選ぶ / Enter 直す（直している間は Enter で下の行へ） / Ctrl+K 画像を見るへ".into(),
            (Mode::Quality, _) if self.views.quality.read(cx).no_hits() => none.into(),
            (Mode::Work, _) if self.views.work.read(cx).no_hits() => none.into(),
            (Mode::Quality, _) if self.views.quality.read(cx).grouped() => grouped(),
            (Mode::Work, _) if self.views.work.read(cx).grouped() => grouped(),
            (Mode::Table, _) if self.views.lot_table.read(cx).grouped() && self.views.lot_table.read(cx).look_as == LookAs::Table => {
                grouped()
            }
            (Mode::Quality | Mode::Work, _) => rows("Enter そのロットの計算へ / 見出しを押す 並べ替え・右押し 絞る"),
            (Mode::Table, _) => match self.views.lot_table.read(cx).look_as {
                LookAs::Table => rows("Enter そのロットを開く / 見出しを押す 並べ替え / Ctrl+K 計算"),
                LookAs::Flow => rows("Enter そのロットを開く / 設備の札を押す その設備で絞る / Ctrl+K 計算"),
                LookAs::Trend => "↑↓←→ 棒・凡例・分け方を選ぶ / Enter 押す（棒ならそのロットを開く） / Ctrl+K 計算".into(),
                LookAs::Pos if self.views.lot_table.read(cx).pos.as_ref().is_some_and(|p| p.read(cx).on_streak()) => {
                    "↑↓ 幅位置を選ぶ（図で目立ちます） / Enter 目立たせる・戻す / ← ロットへ / Ctrl+K 計算".into()
                }
                LookAs::Pos => "↑↓←→ ロット・続いている幅位置を選ぶ / Enter そのロットを開く / Ctrl+K 計算".into(),
            },
            (_, View::Map) => format!("↑↓←→ 近い欠陥へ / Enter 拡大 / {lots}"),
            // 候補が 1 つも無いときは、効かないキーを出さない
            (_, View::Pairs) if self.views.pairs.read(cx).is_empty() => lots,
            (_, View::Pitch) if self.views.pitch.read(cx).is_empty() => lots,
            (_, View::Pairs) => format!("↑↓ 候補を選ぶ / Enter 並べて見る{more} / {lots}"),
            (_, View::Pitch) => format!("↑↓ 候補 / ←→ その中の欠陥 / Enter 拡大 / {lots}"),
            (_, View::Compare) => format!("↑↓ 行を選ぶ / {lots}"),
            _ => format!("↑↓←→ 画像を選ぶ（Shift 続けて選ぶ） / Enter 拡大{more} / {lots} / Ctrl+C コピー / Ctrl+P 印刷 / Ctrl+K 計算"),
        }
    }

    /// いま方向キーを受けている所の名前（下の案内の頭に出す）。
    fn receiver(&self, typing: Option<Typing>, cx: &App) -> (&'static str, bool) {
        if typing.is_some() {
            return ("字を打つ欄", true);
        }
        if keys::modal_open() {
            return ("窓", true);
        }
        if let Some(z) = keys::zone() {
            let name = crate::views::layout::BLOCKS.iter().find(|b| b.0 == &*z).map_or("欄", |b| b.1);
            return (name, true);
        }
        let m = model(cx).read(cx);
        let name = match (m.mode, m.view) {
            (Mode::Calc, _) => "計算",
            (Mode::Images, View::Grid) => "画像",
            (Mode::Images, View::Compare) => "比較",
            (Mode::Images, View::Map) => "MAP",
            (Mode::Images, _) => "候補",
            _ => "表",
        };
        (name, false)
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let typing = keys::typing_now();
        let m = model(cx).read(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .px(u(12.))
            .h(u(26.))
            .bg(rgb(pal::PANE))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .text_size(u(fs::SM))
            .child(div().text_color(if m.status_err { rgb(pal::NG) } else { rgb(pal::TXT) }).child(m.status.clone()))
            .child(hint_line(self.receiver(typing, cx), &self.key_hint(typing, cx)))
    }
}

/// 下の案内の行: 受けている所の名前 ＋ キー（キーの形）と、すること。入りきらない分は後ろから丸ごと落とす（字の途中で切らない）。
fn hint_line((who, moved): (&'static str, bool), hint: &str) -> gpui::Div {
    let name = div()
        .flex_none()
        .px(u(7.))
        .rounded(u(4.))
        .font_weight(gpui::FontWeight::BOLD)
        .map(|d| if moved { d.bg(rgb(pal::ACC)).text_color(rgb(pal::PANE)) } else { d.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)) })
        .child(who);
    let one = |s: &str| {
        let row = div().flex().flex_none().items_center().gap(u(4.)).h(u(26.)).whitespace_nowrap();
        match s.split_once(' ').filter(|(k, _)| k.starts_with(|c: char| c.is_ascii() || "↑↓←→".contains(c))) {
            Some((k, what)) => row
                .child(
                    div()
                        .px(u(5.))
                        .rounded(u(3.))
                        .border_1()
                        .border_color(rgb(pal::LINE))
                        .bg(rgb(pal::BG))
                        .text_color(rgb(pal::TXT))
                        .line_height(u(17.))
                        .child(k.to_string()),
                )
                .child(what.to_string()),
            None => row.child(s.to_string()),
        }
    };
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .justify_end()
        .gap(u(10.))
        .text_color(rgb(pal::SUB))
        .child(name)
        .child(div().flex().flex_wrap().min_w_0().h(u(26.)).overflow_hidden().gap_x(u(12.)).children(hint.split(" / ").map(one)))
}

/// 方向キーの行き先: いちばん上の窓・小窓 → 拡大・比べる窓 → 押した欄 → 中央（見えている画面だけが動く）。
fn arrow(dir: Dir, extend: bool, w: &mut Window, cx: &mut App) {
    if keys::modal_open() {
        keys::go(dir, w, cx);
        return;
    }
    let v = views(cx);
    if v.viewer.read(cx).is_open() {
        return step_image(dir, cx);
    }
    if v.pair_viewer.read(cx).is_open() {
        return v.pairs.update(cx, |p, cx| p.step(end_of(dir), cx));
    }
    let (mode, view) = (model(cx).read(cx).mode, model(cx).read(cx).view);
    match keys::zone().as_deref() {
        Some("map") if mode == Mode::Images && matches!(view, View::Grid) => return crate::views::map::go(dir, false, w, cx),
        Some(_) if keys::go(dir, w, cx) => return,
        _ => {}
    }
    match (mode, view) {
        (Mode::Images, View::Grid) => v.grid.update(cx, |g, cx| g.go(dir, extend, cx)),
        (Mode::Images, View::Map) => crate::views::map::go(dir, true, w, cx),
        (Mode::Images, View::Pairs) => v.pairs.update(cx, |p, cx| p.step(end_of(dir), cx)),
        (Mode::Images, View::Pitch) => v.pitch.update(cx, |p, cx| {
            let (dr, dc) = if dir.sideways() { (0, dir.sign()) } else { (end_of(dir), 0) };
            p.step(dr, dc, cx)
        }),
        _ => {
            keys::set_zone(None);
            keys::go(dir, w, cx);
        }
    }
}

/// 1 本の並びを送る数（PageUp・PageDown は 10・Home・End は端まで）。
fn end_of(dir: Dir) -> isize {
    dir.sign()
        * match dir {
            Dir::PageUp | Dir::PageDown => 10,
            Dir::Home | Dir::End => 1 << 20,
            _ => 1,
        }
}

/// 拡大の窓: 前後の画像へ（一覧の並びの順）。
fn step_image(dir: Dir, cx: &mut App) {
    model(cx).update(cx, |m, cx| m.step(end_of(dir), cx));
}

/// Enter: 印の付いた物を押す → 見えている画面の、選んでいる物を開く（ほかの画面で、裏の画像を開かない）。
fn enter(w: &mut Window, cx: &mut App) {
    if keys::press(w, cx) || keys::modal_open() {
        return;
    }
    let v = views(cx);
    if v.viewer.read(cx).is_open() || v.pair_viewer.read(cx).is_open() || model(cx).read(cx).mode != Mode::Images {
        return;
    }
    match model(cx).read(cx).view {
        View::Pairs => v.pairs.update(cx, |p, cx| p.open_viewer(w, cx)),
        View::Pitch => v.pitch.update(cx, |p, cx| p.open_member(cx)),
        _ if model(cx).read(cx).current().is_some() => v.viewer.update(cx, |v, cx| v.show(cx)),
        _ => {}
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.ready {
            // 画面が開けた（入れ替えた直後の版は、これが届かないと前の版へ戻る）
            self.ready = true;
            crate::api::api(cx).send(cx, "POST", "/__desktop/ready", serde_json::json!({})).detach();
        }
        // 使用を止められている間は、画面の代わりに断りの面だけを出す（中の状態は残るので、許可されれば開いていた所に戻る）
        if let Some(c) = self.views.desktop_bars.clone().update(cx, |b, cx| b.cover(cx)) {
            return self.blocked(c, window, cx);
        }
        let cols = self.columns(f32::from(window.viewport_size().width), cx);
        let w_of = |c: &str| cols.iter().find(|x| x.0 == c).map(|x| x.1);
        let (left, col2, right) = (w_of("left"), w_of("col2"), w_of("right"));
        let v = self.views.clone();
        div()
            .id("dt-main")
            .key_context("DtMain")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(pal::BG))
            .text_color(rgb(pal::TXT))
            .text_size(u(fs::MD))
            .font_family(crate::theme::ui_font())
            .on_action(cx.listener(|_, g: &Go, w, cx| {
                let g = g.clone();
                // 描く所の外で動かす（自分でマウスの出来事を流し、描き直して場所を取り直すため）
                w.defer(cx, move |w, cx| arrow(g.dir, g.extend, w, cx));
            }))
            .on_action(cx.listener(|me, l: &Leave, w, cx| me.leave_input(l.dir, w, cx)))
            .on_action(cx.listener(|_, _: &PressSpot, w, cx| {
                // 印の付いた物を押す。無ければ、選んでいる欠陥の続きの画像を出す・たたむ
                let more = !keys::modal_open() && model(cx).read(cx).once_key().is_some();
                if !keys::marked() && !more {
                    return cx.propagate();
                }
                w.defer(cx, move |w, cx| {
                    if !keys::press(w, cx) && more {
                        once::toggle(cx);
                    }
                });
            }))
            .on_action(cx.listener(|_, _: &OpenViewer, w, cx| w.defer(cx, enter)))
            .on_action(cx.listener(|me, _: &CloseTop, w, cx| {
                let main = me.focus.clone();
                if me.views.calc.update(cx, |c, cx| c.end_edit(cx)) {
                    return w.focus(&main, cx);
                }
                w.defer(cx, move |w, cx| {
                    // 小窓 → 窓 → 打っている欄・押した欄（中央へ戻す）
                    if !keys::escape(w, cx) && !close_top(w, cx) {
                        keys::set_zone(None);
                        w.focus(&main, cx);
                        w.refresh();
                    }
                })
            }))
            .on_action(|_: &NextInput, w, cx| w.defer(cx, |w, cx| keys::next_input(false, w, cx)))
            .on_action(|_: &PrevInput, w, cx| w.defer(cx, |w, cx| keys::next_input(true, w, cx)))
            .on_action(cx.listener(|_, _: &ToggleCalc, _, cx| {
                model(cx).update(cx, |m, cx| {
                    let to = calc_toggle_target(m.mode);
                    m.set_mode(to, cx)
                })
            }))
            .on_action(cx.listener(|_, _: &OpenPrint, w, cx| crate::views::report::open_for_lot(w, cx)))
            // ロットと画像の操作は、見えている「画像を見る」でだけ受ける（ほかの画面で、裏のロットを変えない）
            .when(model(cx).read(cx).mode == Mode::Images, |d| {
                d.on_action(cx.listener(|_, _: &LotNewer, _, cx| lotnav::step(false, false, cx)))
                    .on_action(cx.listener(|_, _: &LotOlder, _, cx| lotnav::step(true, false, cx)))
                    .on_action(cx.listener(|_, _: &LotDone, _, cx| lotnav::done_next(cx)))
                    .on_action(cx.listener(|_, _: &CopyImages, w, cx| crate::clip::run(crate::clip::Do::Copy, w, cx)))
            })
            .on_action(cx.listener(|me, _: &FindItems, _, cx| {
                me.views.data_items.update(cx, |d, cx| {
                    d.open = true;
                    cx.notify();
                })
            }))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_drag_end(cx.listener(Self::on_up))
            .child(keys::begin())
            .child(self.header(window, cx))
            .child(v.desktop_bars.clone())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when_some(left, |d, w| d.child(self.column("left", w, cx)).child(self.splitter("left", false, cx)))
                    .when_some(col2, |d, w| d.child(self.column("col2", w, cx)).child(self.splitter("col2", false, cx)))
                    .child(self.center(cx))
                    .when_some(right, |d, w| d.child(self.splitter("right", true, cx)).child(self.column("right", w, cx))),
            )
            // 窓を開いている間は、窓の幕より上に描く（いま使えるキーの案内が沈まない。小窓〈priority 2・3〉よりは下）
            .map(|d| if keys::modal_open() { d.child(gpui::deferred(self.footer(cx)).with_priority(1)) } else { d.child(self.footer(cx)) })
            // 重ねて出す窓（後に描く物が上。閉じているときは何も描かない）
            .child(v.viewer.clone())
            .child(v.pair_viewer.clone())
            .child(v.filter_window.clone())
            .child(v.settings.clone())
            .child(v.data_items.clone())
            .child(v.layout_menu.clone())
            .child(v.report.clone())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{KeyBindingContextPredicate, KeyContext};

    #[test]
    fn ctrl_k_toggles_calc() {
        assert_eq!(calc_toggle_target(Mode::Images), Mode::Calc);
        assert_eq!(calc_toggle_target(Mode::Table), Mode::Calc);
        assert_eq!(calc_toggle_target(Mode::Calc), Mode::Images);
    }

    #[test]
    fn ctrl_keys_leave_inputs_alone() {
        // 画面全体では受け、入力欄（gpui-component の "Input"）に字を打っているときは受けない
        let p = KeyBindingContextPredicate::parse(KEYS_OUTSIDE_INPUT).unwrap();
        let main = KeyContext::parse("DtMain").unwrap();
        let input = KeyContext::parse("Input mode=editor").unwrap();
        assert!(p.depth_of(std::slice::from_ref(&main)).is_some());
        assert!(p.depth_of(&[main, input]).is_none());
    }

    /// ↑ ↓: 1 行の欄からは並びへ移り、複数行の欄では行の間の動きに残す。
    #[test]
    fn up_and_down_leave_only_one_line_inputs() {
        let p = KeyBindingContextPredicate::parse(KEYS_IN_LINE).unwrap();
        let c = |s| KeyContext::parse(s).unwrap();
        assert!(p.depth_of(&[c("DtMain"), c("Input")]).is_some());
        assert!(p.depth_of(&[c("DtMain"), c("LotTableOverlay"), c("Input")]).is_some());
        assert!(p.depth_of(&[c("DtMain"), c("DtKeep"), c("Input")]).is_none());
        assert!(p.depth_of(&[c("DtMain")]).is_none());
    }
}
