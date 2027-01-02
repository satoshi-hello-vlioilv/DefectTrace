//! 画像を見る画面の、画像より上に出す物。高さを画像に返すため、効く相手のそばに分けて置く（案 L。3 回の案出しと別のエージェントの採点で決めた:
//! program/tools/proposals/2026-12-25-main-top.json）。
//!
//! - `TopBar`: 中央の道具の 1 段。見方・画像の種類・絞り込み・印刷とまとめ。使っている絞りの札は、絞っている間だけ下に出す
//! - `Tune`: 並び・列・画像の下の項目。一覧の見出しの行（いま見ている CAB の名前の右。grid.rs）に置く
//! - `LotCard`: 開いているロットの札（名前・送り・サマリ・印・次へ）。ロットの木の上に置き、木を出していない配置では中央の道具の上に置く
//!
//! 置き方は、窓の幅でなく、その欄が実際に取れた幅で決める（左右の欄の開き方で中央の幅が変わる）。

use crate::marks::{state_seg, Names};
use crate::model::{model, Mode, View};
use crate::theme::{fs, pal, u};
use crate::views::filters::{self, fbtn};
use crate::views::grid::{print_shown_button, sort_seg, summary_button};
use crate::views::layout::layout_state;
use crate::views::{classify, info, lotnav, once, pins, views, Scene};
use crate::widgets::{dismiss, float_below, hint, measure, seg, seg_btn, tip, Face, Ruler};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, App, Context, Div, SharedString, Stateful, Subscription, Window};
use std::collections::HashMap;
use std::{cell::Cell, rc::Rc};

/// 見方（id・見方・名前・説明）
const VIEWS: [(&str, View, &str, &str); 5] = [
    ("v-grid", View::Grid, "一覧", "画像一覧: 欠陥の画像を並べて見る"),
    ("v-map", View::Map, "MAP", "MAP を中央に大きく出す（欠陥に指を乗せると画像が出ます）"),
    ("v-pairs", View::Pairs, "転写", "転写候補: 表と裏で幅方向位置が近い欠陥の組"),
    ("v-pitch", View::Pitch, "ピッチ", "ピッチ候補: 同一面・同一幅位置で等間隔に並ぶ欠陥"),
    ("v-compare", View::Compare, "比較", "ロット比較: ほかのロットと欠陥を重ね、同じ幅位置に続く欠陥を見つける"),
];

/// 道具の段がこれより狭いときは、ボタンを詰めて 1 段に収める。
pub const ROOMY: f32 = 760.0;

/// ロットの札を木の上に置くか（置かないときは中央の道具の上）。
pub fn card_on_tree(cx: &App) -> bool {
    views(cx).lot_card.read(cx).on_tree(cx)
}

/// 開いている小窓（画像表示の項目）を閉じる（Esc。無ければ false）。
pub fn close(cx: &mut App) -> bool {
    views(cx).tune.update(cx, |t, cx| {
        cx.notify();
        std::mem::take(&mut t.open)
    })
}

/// 小窓の地。
fn panel(w: f32) -> Stateful<Div> {
    div()
        .id("topPanel")
        .occlude()
        .w(u(w))
        .flex()
        .flex_col()
        .gap(u(6.))
        .p(u(12.))
        .bg(rgb(pal::PANE))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(6.))
        .shadow_lg()
        .text_size(u(fs::MD))
        .text_color(rgb(pal::TXT))
}

fn label(t: &'static str) -> Div {
    div().flex_none().text_size(u(fs::SM)).text_color(rgb(pal::PLAIN_INK)).child(t)
}

// ================================================================ 中央の道具の段
pub struct TopBar {
    w: Rc<Cell<f32>>,
    watching: Vec<Subscription>,
}

impl TopBar {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&model(cx), |_, _, _, cx| cx.notify()).detach();
        let f = filters::filters(cx);
        cx.observe(&f, |_, _, cx| cx.notify()).detach();
        TopBar { w: Default::default(), watching: vec![] }
    }

    /// 見方の件数（転写・ピッチの候補の数）。
    fn count(v: View, cx: &App) -> Option<usize> {
        match v {
            View::Pairs => views(cx).pairs.read(cx).count(),
            View::Pitch => views(cx).pitch.read(cx).count(),
            _ => None,
        }
    }

    fn view_seg(pad: Option<f32>, cx: &App) -> Div {
        let now = model(cx).read(cx).view;
        seg().children(VIEWS.iter().enumerate().map(|(i, &(id, v, name, why))| {
            // 件数の場所は、分かる前から取っておく（後から付くと並びが動く）
            let n = matches!(v, View::Pairs | View::Pitch).then(|| {
                div()
                    .min_w(u(if pad.is_some() { 8. } else { 14. }))
                    .text_size(u(fs::XS))
                    .children(Self::count(v, cx).map(|n| n.to_string()))
            });
            // 広い欄では、カードの札（転写候補）と同じ言葉で
            let label = if pad.is_none() && n.is_some() { format!("{name}候補") } else { name.to_string() };
            seg_btn(id, label, now == v)
                .when_some(pad, |d, p| d.px(u(p)).gap(u(2.)).text_size(u(fs::SM)))
                .when(i == 0, |d| d.border_l_0())
                .tooltip(tip(why))
                .on_click(move |_, _, cx| model(cx).update(cx, |m, cx| m.set_view(v, cx)))
                .children(n)
        }))
    }

    /// 画像のまとまり（img・fm_img など。1 つだけなら出さない）。
    fn group_seg(pad: Option<f32>, cx: &App) -> Option<Div> {
        let m = model(cx).read(cx);
        (m.groups.len() >= 2).then(|| {
            seg().children(m.groups.iter().enumerate().map(|(i, name)| {
                let to = name.clone();
                seg_btn(SharedString::from(format!("gtab-{name}")), name.clone(), m.group.as_ref() == Some(name))
                    .when_some(pad, |d, p| d.px(u(p)).text_size(u(fs::SM)))
                    .when(i == 0, |d| d.border_l_0())
                    .tooltip(tip("画像フォルダ切替"))
                    .on_click(move |_, _, cx| model(cx).update(cx, |m, cx| m.set_group(&to, cx)))
            }))
        })
    }
}

impl Render for TopBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.watching.is_empty() {
            let v = views(cx);
            self.watching = vec![
                cx.observe(&v.pairs, |_, _, cx| cx.notify()),
                cx.observe(&v.pitch, |_, _, cx| cx.notify()),
                cx.observe(&v.classify, |_, _, cx| cx.notify()),
                cx.observe(&v.filter_window, |_, _, cx| cx.notify()),
            ];
        }
        // 切り替えのボタンの左右の余白（None: 広い欄。言葉も余白もふつう）
        let w = self.w.get();
        let tight = w < ROOMY;
        let pad = tight.then_some(if w < 500. { 3.5 } else { 5. });
        let (chips, err) = (filters::chips(cx), filters::problem(cx));
        let narrowed = (!chips.is_empty() || err.is_some()).then(|| {
            div()
                .id("fBar")
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(u(6.))
                .px(u(9.))
                .py(u(4.))
                .bg(rgb(pal::ACCBG))
                .border_t_1()
                .border_color(rgb(pal::LINE))
                .when(!chips.is_empty(), |d| d.child(label("絞り込み中")))
                .children(chips)
                .children(err.map(|e| div().text_size(u(fs::SM)).text_color(rgb(pal::NG)).child(e)))
        });
        let slim = |b: Stateful<Div>| b.px(u(if tight { 4. } else { 6. }));
        let paper = div()
            .flex()
            .flex_none()
            .gap(u(3.))
            .children(print_shown_button(tight, cx).map(slim))
            .children(summary_button(tight, cx).map(slim));
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .bg(rgb(pal::PANE))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(measure(self.w.clone(), true, cx.entity_id()))
            .when(!card_on_tree(cx), |d| d.child(views(cx).lot_card))
            .child(
                // ふつうは 1 段。欄をとても狭くしたときだけ折り返す（切って隠さない）
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(u(if tight { 4. } else { 6. }))
                    .px(u(9.))
                    .py(u(4.))
                    .whitespace_nowrap()
                    .child(Self::view_seg(pad, cx))
                    .children(Self::group_seg(pad, cx))
                    .children(filters::picker(self.w.get(), window, cx))
                    .child(div().flex_1())
                    .children(once::switch(cx))
                    .child(paper),
            )
            .children(narrowed)
    }
}

// ================================================================ 並び・列・画像の下の項目
pub struct Tune {
    open: bool,
    watching: Option<Subscription>,
}

impl Tune {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&model(cx), |_, _, _, cx| cx.notify()).detach();
        Tune { open: false, watching: None }
    }
}

impl Render for Tune {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let grid = views(cx).grid;
        if self.watching.is_none() {
            self.watching = Some(cx.observe(&grid, |_, _, cx| cx.notify()));
        }
        let (width, sort, k, max) = grid.read(cx).tuning();
        // 「並び」「列」の字まで入る幅か（列の数と、仕分けの「グループ」の分だけ広く要る）。足りなければ「列」を残す（数だけでは何の数か分からない）
        let need = 495. + 24. * max as f32 + if classify::has_groups(cx) { 55. } else { 0. };
        let (word, word_cols) = (width >= need, width >= need - 60.);
        let cols = seg().children((1..=max).map(move |n| {
            let grid = grid.clone();
            seg_btn(("cols", n), n.to_string(), n == k)
                .min_w(u(24.))
                .px(u(5.))
                .justify_center()
                .text_size(u(fs::SM))
                .when(n == 1, |d| d.border_l_0())
                .tooltip(tip(format!("横に {n} 枚ずつ並べる（今の幅とカードの項目では最大 {max} 列。項目を減らすか窓を広げると増える）")))
                .on_click(move |_, _, cx| grid.update(cx, |g, cx| g.set_cols(n, cx)))
        }));
        let zone = pins::place_zone("card", cx);
        let btn = fbtn("showBtn", "画像表示 ▾").px(u(6.)).tooltip(tip("画像表示: 各画像の下に出す項目を選ぶ・並べ替える"));
        let mut items = div().relative().flex_none().child(btn.on_click(cx.listener(|me, _, _, cx| {
            me.open = !me.open;
            cx.notify();
        })));
        if self.open {
            let body = panel(400.).child(zone).child(
                hint("画像の下に出す項目。並べ替えはドラッグ・外すのは ×（右の「画像情報」の行でも同じ）。足すときは、「画像情報」の項目を画像の一覧へドラッグ").whitespace_normal(),
            );
            // 外を押すと閉じる。窓の端に付くときも、枠と影が切れないように間を空ける
            let who = cx.entity();
            let shut = dismiss(window, move |_, cx| {
                who.update(cx, |me, cx| {
                    me.open = false;
                    cx.notify();
                })
            });
            items = items.child(shut).child(float_below(true, div().p(px(6.)).child(body)));
        }
        div()
            .flex()
            .flex_none()
            .items_center()
            .whitespace_nowrap()
            .gap(u(if word { 6. } else { 4. }))
            .when(word, |d| d.child(label("並び")))
            .child(sort_seg(sort, cx))
            .when(word_cols, |d| d.child(label("列").ml(u(4.))))
            .child(cols)
            .child(items)
    }
}

// ================================================================ 開いているロットの札
pub struct LotCard {
    /// 木の欄に、札を置ける余りがあるか（shell.rs が知らせる）
    fits: bool,
    /// サマリの札の幅
    ws: Vec<f32>,
    /// 前のロットのサマリの値（id → 字）。次のロットの値が届くまで、同じ段の数だけ場所を取っておく
    last: HashMap<String, String>,
    /// 木の欄の幅（札をまだ描いていない初めのコマは、これで組む）
    room: f32,
    w: Rc<Cell<f32>>,
    h: Rc<Cell<f32>>,
    ruler: Ruler,
}

impl LotCard {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&model(cx), |_, _, _, cx| cx.notify()).detach();
        let marks = crate::marks::marks(cx);
        cx.observe(&marks, |_, _, cx| cx.notify()).detach();
        cx.observe(&crate::scout::scout(cx), |_, _, cx| cx.notify()).detach();
        LotCard {
            fits: true,
            ws: vec![],
            last: HashMap::new(),
            room: 0.,
            w: Default::default(),
            h: Default::default(),
            ruler: Ruler::default(),
        }
    }

    /// 木の欄の余り（木・ほかのブロックに要る高さを除いた分）と幅を受け取る。札に要る高さ: 名前と印の段 54 ＋ サマリの段 22 ずつ。
    /// 置き場が変わるときは、木と中央も描き直す。
    pub fn set_room(&mut self, spare: f32, width: f32, cx: &mut Context<Self>) {
        self.room = width;
        let hints = crate::scout::card_lines(cx).len();
        let fits = spare >= 54. + 22. * rows(&self.ws, width - 16.) as f32 + 20. * hints as f32;
        if std::mem::replace(&mut self.fits, fits) != fits {
            cx.defer(|cx| cx.refresh_windows());
        }
    }

    /// 木の上に置くか: 画像を見る画面で木が開いていて、欄に余りがあるとき（MAP なども同じ欄に積んだ配置では、札がほかを縮めない）。
    fn on_tree(&self, cx: &App) -> bool {
        model(cx).read(cx).mode == Mode::Images && layout_state(cx).read(cx).shows("tree") && self.fits
    }

    /// 木の上で取っている高さ（木の最小の高さに足す。shell.rs）。
    pub fn height(&self, cx: &App) -> f32 {
        if self.on_tree(cx) && model(cx).read(cx).lot.is_some() {
            self.h.get()
        } else {
            0.0
        }
    }

    /// サマリの札（外す・並べ替えるのは札の上で）。幅は覚えておく（1 段に入るか・木の上に何段要るか）。
    /// 値が届くまでは、前のロットの値の長さで場所だけ取る（届いたとき、下の木と一覧が押し下げられない）。
    fn summary(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ready = model(cx).read(cx).lot_info.is_some();
        let items = if ready {
            let got = info::summary_items(cx);
            self.last = got.iter().map(|(id, _, v)| (id.clone(), v.clone())).collect();
            got
        } else {
            let kept = |id: &str| self.last.get(id).cloned().unwrap_or_else(|| "0000.00".into());
            info::summary_plan(cx).into_iter().map(|(id, l)| (id.clone(), l, kept(&id))).collect()
        };
        self.ws = items
            .iter()
            .map(|(id, l, v)| {
                let name = if l.is_empty() { 0. } else { self.ruler.width(l, Face::Ui, fs::SM, window) + 4. };
                // 値は太字（測りは細い字なので少し足す）・枠と余白・ロットNo の ⇔
                name + self.ruler.width(v, Face::Mono, fs::MD, window) * 1.02 + 16. + if pins::links(id, cx) { 13. } else { 0. }
            })
            .collect();
        if items.is_empty() {
            return vec![hint("ロット情報の項目をここへドラッグ").into_any_element()];
        }
        items
            .into_iter()
            .map(|(id, l, v)| {
                let c = pins::chip(&id, &l, Some(v), "summary", true, cx);
                if ready {
                    c
                } else {
                    div().opacity(0.).child(c).into_any_element()
                }
            })
            .collect()
    }
}

/// 幅 ws の物を左から並べて room で折り返すと、何段になるか。
fn rows(ws: &[f32], room: f32) -> usize {
    let (mut n, mut x) = (1, 0.);
    for w in ws {
        if x > 0. && x + w > room {
            n += 1;
            x = 0.;
        }
        x += w;
    }
    n
}

/// 段の数を変えずに折り返せる、いちばん狭い幅（段の長さがそろう）。
fn balanced(ws: &[f32], room: f32) -> f32 {
    let n = rows(ws, room);
    let mut w = room;
    while w > 40. && rows(ws, w - 8.) == n {
        w -= 8.;
    }
    w
}

impl Render for LotCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx).read(cx);
        if m.lot.is_none() || m.mode != Mode::Images {
            return div().into_any_element();
        }
        let on_tree = self.on_tree(cx);
        let w = if self.w.get() > 0. { self.w.get() } else { self.room.max(1.) };
        let row = || div().flex().items_center().whitespace_nowrap();
        // 送りのボタンの字（新しい方・古い方）は、右が空いている札でだけ
        let words = on_tree && w >= 300.;
        let who = row().gap(u(6.)).children(lotnav::name(cx)).children(lotnav::arrows(words, cx));
        let name_w = self.ruler.width(&lotnav::name_text(cx), Face::Ui, fs::MD, window) * 1.02 + 48.;
        let card = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .px(u(8.))
            .py(u(3.))
            .gap(u(3.))
            .bg(rgb(pal::ACCBG))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(measure(self.w.clone(), true, cx.entity_id()))
            .child(measure(self.h.clone(), false, cx.entity_id()));
        // サマリの段（入らない分は折り返す。段の数を変えない範囲で幅を狭め、1 つだけの段を作らない）
        let sum = self.summary(window, cx);
        let even = balanced(&self.ws, w - 16.);
        let lines = |sum: Vec<AnyElement>| row().flex_wrap().children(sum);
        let card = if on_tree {
            let verdict = row()
                .flex_wrap()
                .gap(u(4.))
                .children(state_seg("lotState", if w >= 338. { Names::Full } else { Names::Short }, w < 300., cx))
                .child(div().flex_1())
                .children(lotnav::done_button(w < 338., cx));
            card.child(div().flex().flex_col().child(who).child(lines(sum).max_w(px(even)))).child(verdict).children(
                // 気づき（自動の下見の理由）は、印のボタンの下に足す。開いた後に届くことがあり、上に足すと、押すところのボタンが動く
                Some(crate::scout::card_lines(cx)).filter(|h| !h.is_empty()).map(|h| div().flex().flex_col().children(h)),
            )
        } else {
            // 中央: 送り・印・次へ の右に、サマリが全部入れば 1 段。入らなければ、サマリは次の段にまとめる（途中で分けない）
            let short = w < 640.;
            let beside = w - 16. - name_w - if short { 252. } else { 324. };
            // 気づきは、ここでは判だけ（段を増やすと、下の画像が動く）
            let who = who
                .children(crate::scout::open_stamp(cx))
                .children(state_seg("lotState", if short { Names::Short } else { Names::Full }, false, cx))
                .children(lotnav::done_button(short, cx));
            if self.ws.iter().sum::<f32>() <= beside {
                card.child(who.child(div().flex_1()).child(lines(sum).flex_none()))
            } else {
                card.child(who).child(lines(sum).max_w(px(even)))
            }
        };
        pins::drop_target(card.id("summary"), "summary").into_any_element()
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）: 画像の下の項目の小窓・木をたたんだ所・一覧を送った所。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "top-show",
            run: |_, cx| {
                views(cx).tune.update(cx, |t, cx| {
                    t.open = true;
                    cx.notify();
                })
            },
            settle_ms: 500,
        },
        // 木をたたむと、ロットの札は中央の道具の上の 1 段に移る
        Scene {
            name: "top-center",
            run: |_, cx| {
                layout_state(cx).update(cx, |l, cx| l.toggle_fold("tree", cx));
            },
            settle_ms: 700,
        },
        Scene {
            name: "top-scroll",
            run: |_, cx| {
                crate::views::grid::scroll_to_row_probe(4, cx);
            },
            settle_ms: 900,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::{balanced, rows};

    #[test]
    fn the_summary_rows_are_counted_as_it_wraps() {
        let ws = [100., 80., 60.];
        assert_eq!(rows(&ws, 240.), 1);
        assert_eq!(rows(&ws, 239.), 2);
        assert_eq!(rows(&ws, 100.), 3);
        assert_eq!(rows(&ws, 50.), 3, "段より広い物も 1 つずつ置く");
        assert_eq!(rows(&[], 0.), 1);
        // 5 つと 1 つに分かれる所を、3 つずつにする
        let ws = [100.; 6];
        assert_eq!(rows(&ws, 520.), 2);
        assert!((300. ..308.).contains(&balanced(&ws, 520.)));
    }
}
