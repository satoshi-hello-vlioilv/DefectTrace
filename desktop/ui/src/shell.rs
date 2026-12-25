//! 画面の枠組み（版 4.14 の index.html の骨組み）: 見出し帯・帯（ショートカット・促し）・窓の切り替え・欄とブロック・中央・下の状態・
//! 重ねて出す窓。各部の中身は views の各ファイル。

use crate::model::{model, Mode, ModelEvent, View};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::layout::{layout_state, LayoutState};
use crate::views::{close_top, lotnav, Views};
use crate::widgets::{btn_ghost, count_badge, seg, seg_btn, tip, DragEnd};
use gpui::prelude::*;
use gpui::{
    actions, div, px, rgb, AnyElement, App, Context, Entity, FocusHandle, FontWeight, KeyBinding, MouseButton, MouseMoveEvent,
    MouseUpEvent, SharedString, Window,
};

actions!(dt, [StepPrev, StepNext, OpenViewer, CloseTop, FindItems, ToggleCalc, OpenPrint, LotNewer, LotOlder, LotDone, CopyImages]);

/// Ctrl+P・Ctrl+K を受ける所: 画面全体（入力欄に字を打っているときは受けない。入力欄の中の Ctrl+K・Ctrl+P を奪わない）。
pub const KEYS_OUTSIDE_INPUT: &str = "DtMain && !Input";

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
    cx.bind_keys([
        KeyBinding::new("left", StepPrev, Some("DtMain")),
        KeyBinding::new("right", StepNext, Some("DtMain")),
        KeyBinding::new("enter", OpenViewer, Some("DtMain")),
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
        // 新着の知らせ・印
        cx.observe(&views.tree, |_, _, cx| cx.notify()).detach();
        cx.observe(&crate::marks::marks(cx), |_, _, cx| cx.notify()).detach();
        m.update(cx, |m, cx| m.load_pins_first(cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        MainView { focus, views, layout, resize: None, ready: false, col_h: Default::default() }
    }

    // ------------------------------------------------------------ 見出し帯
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
                .child(name)
                .children(path.into_iter().flat_map(|p| ["›".to_string(), p]))
                .child("›")
                .child(div().text_color(rgb(pal::PANE)).font_weight(FontWeight::BOLD).child(last))
        });
        let crumb = m.read(cx).lot.clone().filter(|_| calc_crumb.is_none() && q_crumb.is_none()).map(|l| {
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
        let news = (!tree_on).then(|| lotnav::fresh_pill(self.views.tree.read(cx).fresh())).flatten();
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
            .children(crumb)
            .children(q_crumb)
            .children(calc_crumb)
            .child(div().flex_1())
            .children(news)
            .child(v.version_box.clone())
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
            AheadState::Asking(no) => ("取得中…", pal::SUB, format!("開いているロット {no} の工程を LotDsp から取っています")),
            AheadState::Ready(no, at) => {
                ("✓ 取得済み", pal::OK_INK, format!("開いているロット {no} の工程を取ってあります（{at}）。切り替えるとすぐ使えます"))
            }
            AheadState::Failed(why) => {
                ("未取得", pal::SUB, format!("開いているロットの工程を先に取れませんでした: {why}。切り替えると次の操作が出ます"))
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

    // ------------------------------------------------------------ 窓の切り替え（画像を見る／ロット表）・画面の配置
    fn mode_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
                    .px(u(14.))
                    .h_full()
                    .border_b_2()
                    .border_color(if on { rgb(pal::ACC) } else { gpui::transparent_black().into() })
                    .text_color(if on { rgb(pal::ACC) } else { rgb(pal::SUB) })
                    .text_size(u(fs::LG))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(pal::ACC)))
                    .tooltip(tip(tipx))
                    .on_click(move |_, _, cx| m.update(cx, |m, cx| m.set_mode(to, cx)))
                    .child(icon)
                    .child(label)
                    .children(badge.map(|n| count_badge(n.to_string())))
            };
        let lm = self.views.layout_menu.clone();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .px(u(12.))
            .h(u(40.))
            .bg(rgb(pal::PANE))
            .border_b_1()
            .border_color(rgb(pal::LINE))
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
            .child(div().flex_1())
            .when(!mode.full(), |d| {
                d.child(
                    crate::widgets::btn("layBtn", "▥ 画面の配置 ▾")
                        .text_color(rgb(pal::ACC))
                        .tooltip(tip("欄の数・よく使う形を選ぶ（ブロックは見出しの ⠿ をつかんで移す）"))
                        .on_click(move |_, _, cx| {
                            lm.update(cx, |d, cx| {
                                d.open = !d.open;
                                cx.notify();
                            })
                        }),
                )
            })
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
        let tree_min = if weights.iter().any(|x| x.0 == "tree" && !x.2) { v.tree.read(cx).min_height() } else { 0.0 };
        // ほかのブロック（木・MAP 以外）の見出しと境目。開いているブロックは中身にも最小の高さ（BODY_MIN）を残す
        // （0 まで潰すと、中身もスクロールバーも見えず、たたんだように見える。中身は block の枠が縦に送る）
        const BODY_MIN: f32 = 56.0;
        let heads = weights.iter().filter(|x| x.0 != "tree").count() as f32 * HEAD + weights.len().saturating_sub(1) as f32 * SPLIT;
        let n_open = weights.iter().filter(|x| x.0 != "tree" && x.0 != "map" && !x.2).count() as f32;
        let map_open = weights.iter().any(|x| x.0 == "map" && !x.2);
        let col_h = self.col_h.get();
        let want = v.map.read(cx).min_height(cx);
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
                slot.style().flex_grow = Some(w / open_sum);
                slot.style().flex_shrink = Some(1.0);
                slot.style().flex_basis = Some(px(0.).into());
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

    // ------------------------------------------------------------ 中央
    fn view_seg(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx);
        let view = m.read(cx).view;
        let pc = self.views.pairs.read(cx).count();
        let tc = self.views.pitch.read(cx).count();
        // 段が狭いときは詰める（画像の種類・列と 1 段に収める）
        let w = self.views.card_zone.read(cx).row_w.get();
        let slim = w > 0.0 && w < 640.0;
        let b = |id: &'static str, label: AnyElement, v: View, t: Option<&'static str>| {
            let m = m.clone();
            let mut e = seg_btn(id, label, view == v)
                .when(slim, |d| d.px(u(5.)).text_size(u(fs::SM)))
                .on_click(move |_, _, cx| m.update(cx, |m, cx| m.set_view(v, cx)));
            if let Some(t) = t {
                e = e.tooltip(tip(t));
            }
            e
        };
        // 件数の場所は、分かる前から取っておく（後から付くと並びが折り返し、下の一覧が動く）
        let cnt = |n: Option<usize>| div().min_w(u(16.)).text_size(u(fs::XS)).children(n.map(|n| n.to_string())).into_any_element();
        seg()
            .child(b("v-grid", "画像一覧".into_any_element(), View::Grid, None).border_l_0())
            .child(b("v-map", "◫ MAP".into_any_element(), View::Map, Some("MAP を中央に大きく出す（欠陥に指を乗せると画像が出ます）")))
            .child(b(
                "v-pairs",
                div().flex().gap(u(4.)).child("転写候補").child(cnt(pc)).into_any_element(),
                View::Pairs,
                Some("表と裏で幅方向位置が近い欠陥の組"),
            ))
            .child(b(
                "v-pitch",
                div().flex().gap(u(4.)).child("ピッチ候補").child(cnt(tc)).into_any_element(),
                View::Pitch,
                Some("同一面・同一幅位置で等間隔に並ぶ欠陥"),
            ))
            .child(b(
                "v-compare",
                if slim { "ロット比較" } else { "⇄ ロット比較" }.into_any_element(),
                View::Compare,
                Some("ほかのロットと欠陥を重ね、同じ幅位置に続く欠陥を見つける"),
            ))
    }

    fn center(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx);
        let (mode, view) = (m.read(cx).mode, m.read(cx).view);
        let v = &self.views;
        let slim = v.card_zone.read(cx).slim();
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
            .child(
                // ロットのことを 1 枚に: 上に名前・送り・印・次へ、下に値
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .mx(u(10.))
                    .mt(u(4.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::PANE))
                    .overflow_hidden()
                    .children(lotnav::lot_bar(slim, cx).map(|b| {
                        div().flex().flex_none().px(u(8.)).py(u(2.)).bg(rgb(pal::ACCBG)).border_b_1().border_color(rgb(pal::LINE)).child(b)
                    }))
                    .child(v.summary.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .px(u(10.))
                    .py(u(6.))
                    .relative()
                    .child(crate::widgets::measure(v.card_zone.read(cx).row_w.clone(), true, v.card_zone.entity_id()))
                    .child(self.view_seg(cx))
                    .child(v.grid_toolbar.clone())
                    .child(v.card_zone.clone()),
            )
            .child(v.filter_bar.clone())
            .child(v.load_band.clone())
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(div().flex_1())
            .child(div().text_color(rgb(pal::SUB)).whitespace_nowrap().overflow_hidden().child(SharedString::from(if m.mode == Mode::Calc {
                "Ctrl+K 画像を見るへ / 黄色の欄は押すと直せます（Enter で下の行へ）/ 直すと少し待って計算し直します / 列は「列表示」・書き出しは「CSV 出力」".to_string()
            } else if matches!(m.mode, Mode::Quality | Mode::Work) {
                "見出しを押す 並べ替え / 見出しを右押し 値で絞る・条件を作る・列の操作 / ダブルクリック そのロットの計算へ / Esc 閉じる".to_string()
            } else if m.mode == Mode::Table && self.views.lot_table.read(cx).look_as != crate::views::lottable::LookAs::Table {
                match self.views.lot_table.read(cx).look_as {
                    crate::views::lottable::LookAs::Flow => "設備の札を押す その設備を通ったロットに絞る / 行をダブルクリック そのロットを開く / Ctrl+K 計算",
                    _ => "左の木で範囲を選ぶ / 図を押す そのロットを開く / Ctrl+K 計算",
                }
                .to_string()
            } else if m.mode == Mode::Table {
                "左の木で範囲を選ぶ / 行をダブルクリック そのロットを開く / 見出しを押す 並べ替え / Ctrl+K 計算".to_string()
            } else {
                format!("Ctrl+↑↓ 前後のロット / Ctrl+Enter {} / Ctrl+C 画像のコピー / Ctrl+P 印刷 / Ctrl+K 計算 / Enter 拡大 / ← → 画像を送る", crate::views::lotnav::done_label(cx))
            })))
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.ready {
            // 画面が開けた（入れ替えた直後の版は、これが届かないと前の版へ戻る）
            self.ready = true;
            crate::api::api(cx).send(cx, "POST", "/__desktop/ready", serde_json::json!({})).detach();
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
            .on_action(cx.listener(|_, _: &StepPrev, _, cx| model(cx).update(cx, |m, cx| m.step(-1, cx))))
            .on_action(cx.listener(|_, _: &StepNext, _, cx| model(cx).update(cx, |m, cx| m.step(1, cx))))
            .on_action(cx.listener(|me, _: &OpenViewer, _, cx| {
                if model(cx).read(cx).current().is_some() {
                    me.views.viewer.update(cx, |v, cx| {
                        v.open = true;
                        cx.notify();
                    });
                }
            }))
            .on_action(cx.listener(|_, _: &CloseTop, w, cx| {
                close_top(w, cx);
            }))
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
            .child(self.header(window, cx))
            .child(v.desktop_bars.clone())
            .child(self.mode_bar(cx))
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
            .child(self.footer(cx))
            // 重ねて出す窓（後に描く物が上。閉じているときは何も描かない）
            .child(v.viewer.clone())
            .child(v.pair_viewer.clone())
            .child(v.filter_window.clone())
            .child(v.settings.clone())
            .child(v.data_items.clone())
            .child(v.layout_menu.clone())
            .child(v.report.clone())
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
}
