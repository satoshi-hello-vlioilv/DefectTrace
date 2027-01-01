//! 共通の部品（同じ物は同じ形・同じ色: ボタン・切り替え・札・ブロックの見出し・窓の枠・表の行）。
//!
//! どれも `Stateful<Div>`・`Div` を返すので、呼ぶ側が `.on_click(…)`・`.tooltip(…)` などを足す。

use crate::keys::{KeySpot, Spot};
use crate::theme::{fs, pal, u};
use gpui::prelude::*;
use gpui::{
    anchored, canvas, deferred, div, px, rgb, rgba, AnyElement, App, Div, ElementId, Entity, FontWeight, Pixels, SharedString, Stateful,
    Window,
};

/// 字の説明（指を乗せると出る）。`.tooltip(tip("…"))`
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let t: SharedString = text.into();
    move |w, cx| gpui_component::tooltip::Tooltip::new(t.clone()).build(w, cx)
}

/// ボタンの形（色と指を乗せたときの見た目は、呼ぶ形ごとに 1 度だけ決める。GPUI は hover を 2 度決められない）。
fn btn_base(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    let id = id.into();
    btn_shape(id.clone(), label).key_spot(id, Spot::default())
}

fn btn_shape(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(u(4.))
        .px(u(10.))
        .py(u(3.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(4.))
        .bg(rgb(pal::PANE))
        .text_color(rgb(pal::TXT))
        .text_size(u(fs::MD))
        .whitespace_nowrap()
        .cursor_pointer()
        .child(label)
}

/// ふつうのボタン（白地・灰の線）。
pub fn btn(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn_base(id, label).hover(|s| s.border_color(rgb(pal::ACC))).active(|s| s.bg(rgb(pal::ACCBG)))
}

/// 主のボタン（青地・白字。その場でいちばん押す物に 1 つだけ）。
pub fn btn_primary(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn_base(id, label).bg(rgb(pal::ACC)).border_color(rgb(pal::ACC)).text_color(rgb(pal::PANE)).hover(|s| s.bg(rgb(0x174a8c)))
}

/// 相手の使用を禁止する など、重い操作を決めるボタン（赤地・白字）。
pub fn btn_danger(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn_base(id, label)
        .bg(rgb(pal::DANGER))
        .border_color(rgb(pal::DANGER))
        .text_color(rgb(pal::PANE))
        .font_weight(FontWeight::BOLD)
        .hover(|s| s.bg(rgb(0xa93226)))
}

/// 今は押せないボタン（灰の地・淡い字。押せない訳は、呼ぶ側が字で隣に添える〈色だけで伝えない〉）。
pub fn btn_off(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn_shape(id, label).bg(rgb(pal::SURFACE_4)).text_color(rgb(pal::FAINT)).cursor_default()
}

/// 見出し帯（紺）の上のボタン（透明・淡い字）。
pub fn btn_ghost(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn_base(id, label)
        .bg(gpui::transparent_black())
        .border_color(rgb(pal::HEAD_LINE))
        .text_color(rgb(pal::HEAD_TXT))
        .text_size(u(fs::SM))
        .hover(|s| s.bg(rgba(0xffffff22)).border_color(rgb(pal::HEAD_TXT)))
}

/// 小さいボタン（欄の中の「項目▾」など）。
pub fn btn_mini(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn(id, label).px(u(6.)).py(u(1.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB))
}

/// 字だけのボタン（下線。「今後たずねない」など、従の操作）。
pub fn btn_link(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .key_spot(id, Spot::default())
        .flex_none()
        .px(u(4.))
        .text_color(rgb(pal::SUB))
        .underline()
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(|s| s.text_color(rgb(pal::ACC)))
        .child(label)
}

/// 切り替えの組（seg）の入れ物。中に `seg_btn` を並べる。
pub fn seg() -> Div {
    div().flex().flex_none().items_center().border_1().border_color(rgb(pal::LINE)).rounded(u(4.)).bg(rgb(pal::PANE)).overflow_hidden()
}

/// 切り替えの 1 つ（on: 選んでいる。青地・白字）。
pub fn seg_btn(id: impl Into<ElementId>, label: impl IntoElement, on: bool) -> Stateful<Div> {
    let id = id.into();
    let d = div()
        .id(id.clone())
        .key_spot(id, Spot::default())
        .flex()
        .flex_none()
        .items_center()
        .gap(u(4.))
        .px(u(10.))
        .py(u(3.))
        .text_size(u(fs::MD))
        .whitespace_nowrap()
        .cursor_pointer()
        .border_l_1()
        .border_color(rgb(pal::LINE))
        .child(label);
    if on {
        d.bg(rgb(pal::ACC)).text_color(rgb(pal::PANE))
    } else {
        d.text_color(rgb(pal::TXT)).hover(|s| s.bg(rgb(pal::ACCBG)))
    }
}

/// 札の種類（色の意味）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 記録落ちの可能性（赤地・白字）: 多量・上限・HDD
    Alert,
    /// 確かめる物なし（灰）: 画像なし
    Plain,
    /// 主の色（青）: 表の範囲・数
    Info,
    /// 注意（琥珀）
    Warn,
    /// 良い（緑）
    Ok,
    /// 気づき（すみれ色。機械が見つけた物。scout.rs）
    Hint,
}

/// 小さな札（多量 5・画像なし・表の範囲 など）。色だけで区別しないよう、必ず字を入れる。
pub fn flag(text: impl Into<SharedString>, tone: Tone) -> Div {
    let (bg, fg, line) = match tone {
        Tone::Alert => (pal::NG, pal::PANE, pal::NG),
        Tone::Plain => (pal::PLAIN_SOFT, pal::PLAIN_INK, pal::LINE),
        Tone::Info => (pal::ACC, pal::PANE, pal::ACC),
        Tone::Warn => (pal::AMBER_SOFT, pal::AMBER_INK, pal::AMBER),
        Tone::Ok => (pal::OK_SOFT, pal::OK_INK, pal::OK),
        Tone::Hint => (pal::HINT, pal::PANE, pal::HINT),
    };
    div()
        .flex_none()
        .px(u(4.))
        .rounded(u(3.))
        .border_1()
        .border_color(rgb(line))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .whitespace_nowrap()
        .line_height(u(16.))
        .child(text.into())
}

/// 数の札（タブの横の 2・9 など。丸い青地）。
pub fn count_badge(n: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px(u(6.))
        .rounded(u(9.))
        .bg(rgb(pal::ACC))
        .text_color(rgb(pal::PANE))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .line_height(u(16.))
        .child(n.into())
}

/// 薄い説明の字。
pub fn hint(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).p(u(2.)).child(text.into())
}

/// 何も無いときの真ん中の字（「左のツリーからロットを選択」など）。
pub fn empty(text: impl Into<SharedString>) -> Div {
    div().flex().flex_1().items_center().justify_center().p(u(30.)).text_color(rgb(pal::SUB)).child(text.into())
}

/// 置き場の枠の線。置き場の最初の子に置く（枠を置き場の border で描くと、中の札の角の ✎・× の上に線が重なる。
/// 置き場の border は透明にし、ドラッグの目安の色だけに使う）。
pub fn zone_frame(line: u32, dashed: bool) -> Div {
    div().absolute().inset(px(-1.)).rounded(u(4.)).border_1().when(dashed, |d| d.border_dashed()).border_color(rgb(line))
}

/// ドロップ先の欄（点線の枠・左に小さな名前「一覧」「画像表示」など）。over: 持って来ている間（緑）。
pub fn drop_zone(label: impl Into<SharedString>, over: bool) -> Div {
    let d = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(u(4.))
        .min_h(u(24.))
        .px(u(4.))
        .py(u(2.))
        .relative()
        .border_1()
        .border_color(gpui::transparent_black())
        .rounded(u(4.))
        .child(zone_frame(pal::LINE, true))
        .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).font_weight(FontWeight::BOLD).mr(u(2.)).child(label.into()));
    if over {
        d.bg(rgb(pal::DROP)).border_color(rgb(pal::OK))
    } else {
        d
    }
}

/// 窓（重ねて出す小窓）の枠: 見出し（名前・説明・右の操作・×）と中身。外の暗い幕は shell が敷く。
pub fn dialog_frame(
    title: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    right: Vec<AnyElement>,
    close: Stateful<Div>,
    body: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(rgb(pal::PANE))
        .rounded(u(8.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .shadow_lg()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(10.))
                .px(u(14.))
                .py(u(8.))
                .border_b_1()
                .border_color(rgb(pal::LINE))
                .child(div().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(title.into()))
                .child(div().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child(sub.into()))
                .child(div().flex_1())
                .children(right)
                .child(close),
        )
        .child(div().flex().flex_col().flex_1().min_h_0().child(body))
}

/// 窓を閉じる ×。
pub fn close_x(id: impl Into<ElementId>) -> Stateful<Div> {
    // 方向キーでは止まらない（Esc で閉じる。並びの初めに「閉じる」へ行かせない）
    div()
        .id(id)
        .flex_none()
        .size(u(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(4.))
        .text_size(u(18.))
        .text_color(rgb(pal::SUB))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal::LINE2)).text_color(rgb(pal::TXT)))
        .tooltip(tip("閉じる（Esc）"))
        .child("×")
}

/// 四角のチェック（on: Some(true) 入っている〈青地に ✓〉・Some(false) 空・None 一部〈−〉）。どのチェックもこの形。
pub fn checkbox(id: impl Into<ElementId>, on: Option<bool>) -> Stateful<Div> {
    let id = id.into();
    check_mark(id.clone(), on).key_spot(id, Spot::default())
}

/// 矢印で止まれる入力欄（Enter で打ち始め、↑ ↓ で離れる）。
pub fn field<T: gpui::Focusable + 'static>(st: &Entity<T>, input: impl IntoElement) -> Div {
    div().relative().child(input).child(crate::keys::typing(st)).key_spot(crate::keys::field_id(st), crate::keys::typed_spot(st))
}

/// チェックの印だけ（行ごと押せる所の中に置く。方向キーは行が受ける）。
pub fn check_mark(id: impl Into<ElementId>, on: Option<bool>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(u(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(3.))
        .border_1()
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .map(|d| match on {
            Some(true) => d.bg(rgb(pal::ACC)).border_color(rgb(pal::ACC)).text_color(rgb(pal::PANE)).child("✓"),
            None => d.bg(rgb(pal::ACC)).border_color(rgb(pal::ACC)).text_color(rgb(pal::PANE)).child("−"),
            Some(false) => d.bg(rgb(pal::PANE)).border_color(rgb(pal::FAINT)),
        })
}

/// チェックと名前（名前を押しても切り替わる。押したときの動きは呼ぶ側が `.on_click(…)` で足す）。
pub fn check_label(id: impl Into<ElementId>, on: bool, label: impl IntoElement) -> Stateful<Div> {
    let id: ElementId = id.into();
    div()
        .id(id.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap(u(5.))
        .whitespace_nowrap()
        .cursor_pointer()
        .key_spot(id.clone(), Spot::default())
        .child(check_mark(ElementId::NamedChild(std::sync::Arc::new(id), "box".into()), Some(on)))
        .child(label)
}

/// 丸の選び（on: 選んでいる〈青の輪に青の点〉）。名前は呼ぶ側が隣に置く。
pub fn radio(on: bool) -> Div {
    div()
        .flex_none()
        .size(u(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(8.))
        .border_1()
        .bg(rgb(pal::PANE))
        .border_color(rgb(if on { pal::ACC } else { pal::FAINT }))
        .when(on, |d| d.child(div().size(u(8.)).rounded(u(4.)).bg(rgb(pal::ACC))))
}

/// 選ぶ欄（今の値と ▾。押すと下に並びが開く）。開く・選ぶは呼ぶ側（`select_field` で並びと組む）。
pub fn select_box(id: impl Into<ElementId>, label: impl Into<SharedString>, w: f32, open: bool) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .key_spot(id, Spot::default())
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .w(px(w))
        .h(u(24.))
        .px(u(6.))
        .border_1()
        .border_color(if open { rgb(pal::ACC) } else { rgb(pal::LINE) })
        .rounded(u(4.))
        .bg(rgb(pal::PANE))
        .text_size(u(fs::SM))
        .text_color(rgb(pal::TXT))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(pal::ACC)))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label.into()))
        .child(div().flex_none().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("▾"))
}

/// 選ぶ欄の並びの 1 行（on: 今の値）。
pub fn select_opt(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .key_spot(id, Spot::default().on(on))
        .px(u(10.))
        .py(u(4.))
        .whitespace_nowrap()
        .cursor_pointer()
        .when(on, |d| d.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)))
        .hover(|s| s.bg(rgb(pal::ACCBG)))
        .child(label.into())
}

/// 選ぶ欄と、開いたときの並び（`select_opt` の行。長ければ中で送る）。並びは欄の下に重ねて出し、外を押すと on_close で閉じる。
pub fn select_field(
    window: &Window,
    trigger: Stateful<Div>,
    open: bool,
    list_id: impl Into<ElementId>,
    min_w: f32,
    opts: Vec<Stateful<Div>>,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let d = div().relative().flex_none().child(trigger);
    if !open {
        return d;
    }
    let list = select_list(list_id, min_w, opts);
    d.child(dismiss(window, on_close)).child(float_below(false, list))
}

/// 選ぶ欄の並び（開いたとき欄の下に重ねる。長ければ中で送る）。
pub fn select_list(id: impl Into<ElementId>, min_w: f32, opts: Vec<Stateful<Div>>) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .mt(px(2.))
        .min_w(px(min_w))
        .max_h(u(320.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .py(u(4.))
        .bg(rgb(pal::PANE))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(4.))
        .shadow_lg()
        .text_color(rgb(pal::TXT))
        .children(opts)
}

/// 何も無い所を押すと閉じる幕（小窓・選ぶ欄の後ろ。押した所の物は動かさない）。
pub fn dismiss(window: &Window, on: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    let vs = window.viewport_size();
    let on = std::rc::Rc::new(on);
    let esc = on.clone();
    deferred(
        anchored().position(gpui::point(px(0.), px(0.))).child(
            div()
                .id("dismiss")
                .w(vs.width)
                .h(vs.height)
                .occlude()
                .child(crate::keys::modal_closing("dismiss", move |w, cx| esc(w, cx)))
                .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| on(w, cx)),
        ),
    )
    .with_priority(1)
}

/// 押した物の下に重ねて出す（窓の端で折り返す）。right: 右の端をそろえる。
pub fn float_below(right: bool, child: impl IntoElement) -> impl IntoElement {
    let anchor = if right { gpui::Anchor::TopRight } else { gpui::Anchor::TopLeft };
    let spot = div().absolute().top_full().size_0();
    let spot = if right { spot.right_0() } else { spot.left_0() };
    spot.child(deferred(anchored().anchor(anchor).snap_to_window_with_margin(px(8.)).child(child)).with_priority(2))
}

/// 親の大きさを測って cell に入れる（幅なら wide = true。変われば who を描き直す）。親は relative にする。
/// 置き方を欄の幅・高さで切り替えるとき（窓の幅でなく、その欄が実際に取れた大きさで決める）に使う。
pub fn measure(cell: std::rc::Rc<std::cell::Cell<f32>>, wide: bool, who: gpui::EntityId) -> impl IntoElement {
    gpui::canvas(
        |b, _, _| b,
        move |b, _, _, cx| {
            let v = f32::from(if wide { b.size.width } else { b.size.height });
            if (v - cell.get()).abs() > 0.5 {
                cell.set(v);
                cx.notify(who);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// 字の体（幅を測るとき）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Ui,
    Bold,
    Mono,
}

/// 字の幅（論理 px）を測る。同じ字は覚えておく（表の列の幅を決めるのに、描くたびに何百と測るため）。
#[derive(Default)]
pub struct Ruler {
    seen: std::collections::HashMap<(Face, u32), std::collections::HashMap<String, f32>>,
}

impl Ruler {
    pub fn width(&mut self, s: &str, face: Face, size: f32, window: &mut Window) -> f32 {
        if s.is_empty() {
            return 0.;
        }
        let seen = self.seen.entry((face, size.to_bits())).or_default();
        if let Some(w) = seen.get(s) {
            return *w;
        }
        let font = match face {
            Face::Ui => gpui::font(crate::theme::ui_font()),
            Face::Bold => gpui::font(crate::theme::ui_font()).bold(),
            Face::Mono => gpui::font(crate::theme::mono_font()),
        };
        let run =
            gpui::TextRun { len: s.len(), font, color: gpui::Hsla::black(), background_color: None, underline: None, strikethrough: None };
        let w = f32::from(window.text_system().shape_line(SharedString::from(s.to_string()), px(size), &[run], None).width);
        if seen.len() > 20000 {
            seen.clear();
        }
        seen.insert(s.to_string(), w);
        w
    }
}

/// 帯・ツールバー・見出しの並べ方（全部の帯で同じ書き方にする）。伸び縮みする物（札の並び・字）と
/// 固定の物（ボタン・数）が 1 行に並ぶ所では、伸び縮みする側にこれを付け、固定の側は `keep` で縮ませない。
/// 狭くなると、伸び縮みする側が先に「…」で省かれるか次の段へ折り返し、ボタンへ食い込まない。
pub trait Squeeze: Styled + Sized {
    /// 縮められる 1 行の字（入らない分は「…」）。全部の字は tooltip で読めるようにする。
    fn squeeze_text(self) -> Self {
        self.min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
    }
    /// 縮められる札・まとまり（並びの幅を超えない。中の字は `squeeze_text` で縮む）。
    fn squeeze_box(self) -> Self {
        self.min_w_0().max_w_full().overflow_hidden()
    }
    /// 縮められる並び（残りの幅を取り、入らない札は次の段へ）。
    fn squeeze_row(self) -> Self {
        self.flex().flex_1().flex_wrap().items_center().min_w_0()
    }
    /// 並びの中で先に縮む物（縮む物が 2 つ並ぶとき、補いの字をこちらにして、主の字〈名前〉を後まで残す）。
    fn squeeze_first(mut self) -> Self {
        self.style().flex_shrink = Some(1000.);
        self
    }
    /// 縮ませない物（ボタン・数・印）。
    fn keep(self) -> Self {
        self.flex_none()
    }
}
impl<T: Styled + Sized> Squeeze for T {}

/// 引いている物（列の幅・仕切り・窓の角・図の上の印）を、ボタンを離したら必ず終える。
///
/// 終わりを泡の段（`on_mouse_up`）で聞くと、離した所の部品が押した扱い（`on_click`）で伝わりを止めたときに届かず、
/// 離しても引いたまま（手に付いてくる）になる（版 5.4.0 の列の幅の取っ手）。捕まえの段で、中で離したとき
/// （`capture_any_mouse_up`）も外で離したとき（`on_mouse_up_out`）も聞く。
/// 窓の外で離して離したことが届かなかったときは、引く側の `on_mouse_move` で `e.dragging()` が偽なら終える。
pub trait DragEnd: InteractiveElement + Sized {
    fn on_drag_end(self, f: impl Fn(&gpui::MouseUpEvent, &mut Window, &mut App) + 'static) -> Self {
        let f = std::rc::Rc::new(f);
        let g = f.clone();
        self.capture_any_mouse_up(move |e, w, cx| f(e, w, cx)).on_mouse_up_out(gpui::MouseButton::Left, move |e, w, cx| g(e, w, cx))
    }
}
impl<T: InteractiveElement + Sized> DragEnd for T {}

/// 送りの棒の分の空き（部品集の棒は中身の上に重ねて描く〈つまみ 6px・端から 4px〉ので、中身の右〈横の棒なら下〉にこの幅を取り、
/// 札・枠に被らせない。版 4.14 の overflow:auto〈棒の分だけ中身が狭まる〉に当たる）。
pub const BAR_GUTTER: f32 = 12.;

/// 縦にはみ出しているか（前に描いたときの測り。まだ描いていなければ false）。
pub fn overflows_y<H: gpui_component::scroll::ScrollbarHandle>(h: &H) -> bool {
    f32::from(h.content_size().height - h.viewport_bounds().size.height) > 0.5
}

/// 縦の棒と、その空き（版 4.14 の overflow:auto と同じく、はみ出しているときだけ棒の分の空きを取る。
/// はみ出さない欄では字を 1 字も削らない）。`(空きの幅, 枠に足す物)` を返す。中身は右に空きの幅を取り、枠は `relative` にして足す物を入れる。
/// はみ出しの有無は前に描いたときの測りで決めるので、描いた後に変わっていたら描き直す（空きを取ると幅が狭まり、はみ出しは減らないので行き来しない）。
pub fn vbar_auto<H: gpui_component::scroll::ScrollbarHandle + Clone>(h: &H) -> (Pixels, [AnyElement; 2]) {
    let used = overflows_y(h);
    let h2 = h.clone();
    let watch = canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            if overflows_y(&h2) != used {
                window.refresh();
            }
        },
    )
    .absolute()
    .size_0()
    .into_any_element();
    (px(if used { BAR_GUTTER } else { 0. }), [vbar(h).into_any_element(), watch])
}

/// 縦の送りの棒（はみ出すときは常に出す。隠れた行があると分かるように。どの一覧・ブロックもこれで揃える）。
/// 置く枠は `relative`、中身は右に `BAR_GUTTER` の空きを取る。
pub fn vbar<H: gpui_component::scroll::ScrollbarHandle + Clone>(h: &H) -> gpui_component::scroll::Scrollbar {
    gpui_component::scroll::Scrollbar::vertical(h).mode(gpui_component::scroll::ScrollbarMode::Always)
}

/// 横の送りの棒（`vbar` と同じ決まり。中身は下に `BAR_GUTTER` の空きを取る）。
pub fn hbar<H: gpui_component::scroll::ScrollbarHandle + Clone>(h: &H) -> gpui_component::scroll::Scrollbar {
    gpui_component::scroll::Scrollbar::horizontal(h).mode(gpui_component::scroll::ScrollbarMode::Always)
}

/// 段の様子（段の番号の札）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// 済んだ（✓。緑の枠）
    Done,
    /// いま手を動かす（塗った青に白の番号）
    Now,
    /// まだ（灰の枠に番号）
    Later,
}

/// 段の番号の札（①②③…）。済んだ段も番号は残し、右上に小さな ✓ の札を添える（順序を見せたまま、済んだことを形と字で示す。
/// 色だけに頼らない）。
pub fn step_no(n: u8, st: Step) -> Div {
    let (bg, ink, line) = match st {
        Step::Done => (pal::OK_SOFT, pal::OK_INK, pal::OK),
        Step::Now => (pal::ACC, pal::PANE, pal::ACC),
        Step::Later => (pal::PANE, pal::SUB, pal::LINE),
    };
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(20.))
        .rounded(u(10.))
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(line))
        .text_color(rgb(ink))
        .text_size(u(fs::SM))
        .font_weight(FontWeight::BOLD)
        .child(n.to_string())
        .when(st == Step::Done, |d| {
            d.child(
                div()
                    .absolute()
                    .top(u(-6.))
                    .right(u(-4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(u(13.))
                    .rounded(u(7.))
                    .bg(rgb(pal::OK))
                    .border_1()
                    .border_color(rgb(pal::PANE))
                    .text_color(rgb(pal::PANE))
                    .text_size(u(fs::CARD))
                    .line_height(u(11.))
                    .child("✓"),
            )
        })
}
