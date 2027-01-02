//! 画像のカード（版 4.14 の app.js の fillCard・cardHead・cardMeta と style.css の .th）。
//!
//! カード = 枠（見出し「欠陥No:1」・縮小画像）＋欠陥の中身（分類と記号・表示項目の行）＋下の札（■ 面・転写候補 n・ファイル名）。
//! 枠の色は面の色（欠陥データが無ければ灰）、記号の色は分類の色。どちらも字を添える（色だけで区別しない）。

use crate::model::{key_of, Item};
use crate::theme::{css_color, fs, mono_font, pal, u};
use crate::widgets::tip;
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, App, Div, FontWeight, Hsla, Image, ObjectFit, SharedString};
use serde_json::Value;
use std::sync::Arc;

/// カードの色のうち、テーマに無い物（版 4.14 の style.css の値）。
pub mod col {
    /// 欠陥データの無いカードの枠
    pub const NO_SIDE: u32 = 0x9aa3ad;
    /// 指を乗せたカードの縁
    pub const HOVER: u32 = 0xb9c8dc;
    /// 縮小画像の地
    pub const IMG_BG: u32 = 0x222222;
    /// 選んだ（Ctrl・Shift で一緒に選んだ）が、画像情報に出ていないカードの縁（点線）
    pub const PICKED: u32 = 0x7fa3d6;
    /// 転写候補の札
    pub const PAIR_INK: u32 = 0xa14a00;
    pub const PAIR_BG: u32 = 0xfde7d4;
}

/// カードを描くのに要る物（一覧が 1 枚ごとに集める）。
pub struct CardData<'a> {
    pub item: &'a Item,
    /// /api/imgmap の map の 1 件（無ければ欠陥データなし）
    pub det: Option<&'a Value>,
    /// 表示項目（/api/imgmap の card の id・label）
    pub card: &'a [Value],
    /// 対応付けが済んで、どの画像にも欠陥データが無い（「欠陥データなし」と出す。まだなら「…」）
    pub linked: bool,
    pub thumb: Option<Arc<Image>>,
    /// 画像の幅（px）
    pub ts: f32,
    /// 項目の行の分として取る高さ（行の数。どのカードも同じ高さにする）
    pub lines: usize,
    pub selected: Picked,
    pub tag: Option<AnyElement>,
    /// 値の順に並べているときの、その値（見出しの隣。なぜこの順かが分かるように）
    pub value: Option<String>,
    /// 所見の札（値の枠の見出しの右。欠陥の写った画像には重ねない）
    pub note: Option<AnyElement>,
    /// 重複検出の札（同じ所の左）と、続きの画像を重ねてたたんでいるか・続きの画像の仲間か
    pub once: Option<AnyElement>,
    pub stacked: bool,
    pub mate: bool,
}

/// カードの選び（版 4.14 の .th.sel: カードの外の 3px の縁〈枠の幅を取らない〉）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    No,
    /// 一緒に選んだ（ドラッグで一緒に運ぶ）: 淡い青の点線
    With,
    /// いま画像情報に出ている 1 枚: 青の実線
    Current,
}

const LINE_H: f32 = 15.0;
const FOOT_H: f32 = 16.0;
/// 字の枠の、中身のほかの高さ（見出しの上 9・枠線 2×2・内側の余白 10＋6）
const FIELDSET_H: f32 = 29.0;

/// カードの高さ（画像の幅 ts・項目の行の数 lines）。画像の枠＋欠陥の枠＋下の札＋カードの余白（2×2）。
/// 一覧はこの高さで場所を取る（描いて測らない）ので、カードの作りを変えたらここも変える。
pub fn height(ts: f32, lines: usize) -> f32 {
    FIELDSET_H + ts + FIELDSET_H + LINE_H * lines as f32 + FOOT_H + 4.0
}

/// 字の枠（fieldset と legend）: 線の上に見出しを重ねる。
/// GPUI は枠の線を中身の後に描くので、見出しは枠の子ではなく後の兄弟にして線を隠す（ground: カードの地の色）。
fn fieldset(line: Hsla, ground: u32, legend: impl IntoElement, end: Option<AnyElement>, body: impl IntoElement) -> Div {
    let plate = || div().px(u(4.)).bg(rgb(ground)).text_size(u(fs::SM)).line_height(u(18.)).whitespace_nowrap();
    div()
        .relative()
        .pt(u(9.))
        .min_w_0()
        .child(div().border_2().border_color(line).px(u(6.)).pt(u(10.)).pb(u(6.)).min_w_0().child(body))
        .child(
            div()
                .absolute()
                .top_0()
                .left(u(8.))
                .right(u(8.))
                .flex()
                .justify_between()
                .gap(u(6.))
                .child(plate().flex_none().child(legend))
                .children(end.map(|e| plate().flex().min_w_0().overflow_hidden().child(e))),
        )
}

/// 項目の値の字（表示項目の書式を当てる）。
fn cell_text(c: &Value, det: &Value, i: usize, cx: &App) -> String {
    let id = c["id"].as_str().unwrap_or("");
    let v = det["vals"].get(i).map(key_of).unwrap_or_default();
    crate::views::pins::pin_text(id, &v, det["nums"].get(i).and_then(Value::as_f64), cx)
}

/// カードの中身（枠の外の大きさ・選んだ印・ドラッグ・押す は一覧が足す）。
pub fn card(d: CardData, group: SharedString, on_pairs: Option<AnyElement>, cx: &App) -> Div {
    let it = d.item;
    // 続けて並べている同じ欠陥の画像は、淡い青の地でつなぐ
    let ground = if d.mate { pal::ACCBG } else { pal::CARD };
    let side = d.det.and_then(|m| m["scolor"].as_str()).and_then(css_color).unwrap_or(rgb(col::NO_SIDE).into());
    let head: SharedString = match d.det.filter(|m| !m["no"].is_null()) {
        Some(m) => format!("欠陥No:{}", key_of(&m["no"])).into(),
        None => format!("{}/{}", it.cab, it.name).into(),
    };
    // 並べている値は、いつも見出しの隣（右は仕分けの札の場所。目で縦に追えるよう、札の有無で動かさない）
    let value = d.value.map(|v| div().font_family(mono_font()).font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(v));
    let head = div().flex().gap(u(6.)).child(head).children(value);
    let picture = div().flex().justify_center().child(
        div()
            .size(px(d.ts))
            .flex()
            .flex_none()
            .overflow_hidden()
            .bg(rgb(col::IMG_BG))
            .children(d.thumb.map(|t| gpui::img(t).size_full().object_fit(ObjectFit::Contain))),
    );
    let note = match (d.once, d.note) {
        (None, n) => n,
        (o, n) => Some(div().flex().gap(u(4.)).children(o).children(n).into_any_element()),
    };
    let meta = match d.det {
        Some(m) => {
            let kc = m["kcolor"].as_str().and_then(css_color).unwrap_or(rgb(pal::TXT).into());
            let mark = m["kmark"].as_str().filter(|s| !s.is_empty()).unwrap_or("●").to_string();
            let legend = div()
                .flex()
                .gap(u(6.))
                .font_weight(FontWeight::BOLD)
                .child(m["kname"].as_str().unwrap_or("").to_string())
                .child(div().text_color(kc).text_size(u(fs::MD)).child(mark));
            let rows = d.card.iter().enumerate().map(|(i, c)| {
                div()
                    .flex()
                    .justify_between()
                    .gap(u(6.))
                    .text_size(u(fs::CARD))
                    .line_height(u(LINE_H))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(c["label"].as_str().unwrap_or("").to_string()),
                    )
                    .child(div().flex_none().font_family(mono_font()).whitespace_nowrap().child(cell_text(c, m, i, cx)))
            });
            fieldset(side, ground, legend, note, div().flex().flex_col().children(rows))
        }
        // 対応付けの前も、項目が入る高さの枠を先に出す（値が付いても枠が動かない）
        None if !d.linked => fieldset(side, ground, div().text_color(rgb(pal::SUB)).child("…"), note, div().h(u(LINE_H * d.lines as f32))),
        None => fieldset(side, ground, div().text_color(rgb(pal::SUB)).child("欠陥データなし"), note, div()),
    };
    // 下の札: ■ 面（面の色・字）・転写候補 n（押すと転写候補の見方へ）／ファイル名
    let face = d.det.map(|m| {
        div()
            .flex()
            .gap(u(4.))
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(side)
            .child(format!("■ {}", m["sname"].as_str().unwrap_or("")))
            .children(on_pairs)
    });
    let foot = div()
        .flex()
        .justify_between()
        .gap(u(4.))
        .text_size(u(fs::CARD))
        .line_height(u(FOOT_H))
        .font_family(mono_font())
        .text_color(rgb(pal::SUB))
        .child(face.unwrap_or_else(div))
        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{}/{}", it.cab, it.name)));
    div()
        .group(group.clone())
        .relative()
        .flex()
        .flex_col()
        .w(px(d.ts + super::fit::CARD_EXTRA))
        .h(px(height(d.ts, d.lines)))
        .flex_none()
        .p(u(2.))
        .rounded(u(3.))
        .bg(rgb(ground))
        .cursor_pointer()
        // 続きの画像をたたんでいるカードは、紙を重ねた形に（右下へずらした 2 枚）
        .children(d.stacked.then(|| sheet(8.)))
        .children(d.stacked.then(|| sheet(5.)))
        .children(d.stacked.then(|| div().absolute().inset_0().rounded(u(3.)).bg(rgb(pal::CARD))))
        .child(fieldset(side, ground, head, None, picture))
        .child(meta)
        .child(div().flex_1())
        .child(foot)
        .children(d.tag.map(|t| div().absolute().top(u(4.)).right(u(8.)).child(t)))
        .child(ring(d.selected, group))
}

/// 重ねた紙 1 枚（by px だけ右下へずらす）。
fn sheet(by: f32) -> Div {
    div()
        .absolute()
        .top(px(by))
        .left(px(by))
        .right(px(-by))
        .bottom(px(-by))
        .rounded(u(3.))
        .border_1()
        .border_color(rgb(pal::SUB))
        .bg(rgb(pal::LINE))
}

/// カードの外の縁（outline: 3px・カードから 1px 離す。指を乗せると淡い青）。group はカードの group の名前。
fn ring(p: Picked, group: SharedString) -> Div {
    let d = div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(u(5.)).border_3();
    match p {
        Picked::Current => d.border_color(rgb(pal::ACC)),
        Picked::With => d.border_dashed().border_color(rgb(col::PICKED)),
        Picked::No => d.border_color(gpui::transparent_black()).group_hover(group, |s| s.border_color(rgb(col::HOVER))),
    }
}

/// 転写候補の札（押すと転写候補の見方で、この欠陥の候補を選ぶ）。
pub fn pair_badge(id: SharedString, n: usize) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(u(4.))
        .rounded(u(3.))
        .bg(rgb(col::PAIR_BG))
        .text_color(rgb(col::PAIR_INK))
        .font_family(crate::theme::ui_font())
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .tooltip(tip("転写候補を表示"))
        .child(format!("転写候補 {n}"))
}
