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
    pub selected: bool,
    pub tag: Option<AnyElement>,
}

/// 字の枠（fieldset と legend）: 線の上に見出しを重ねる。
/// GPUI は枠の線を中身の後に描くので、見出しは枠の子ではなく後の兄弟にして線を隠す。
fn fieldset(line: Hsla, legend: impl IntoElement, body: impl IntoElement) -> Div {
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
                .px(u(4.))
                .bg(rgb(pal::CARD))
                .text_size(u(fs::SM))
                .line_height(u(18.))
                .whitespace_nowrap()
                .child(legend),
        )
}

/// 項目の値の字（表示項目の書式を当てる）。
fn cell_text(c: &Value, det: &Value, i: usize, cx: &App) -> String {
    let id = c["id"].as_str().unwrap_or("");
    let v = det["vals"].get(i).map(key_of).unwrap_or_default();
    crate::views::pins::pin_text(id, &v, det["nums"].get(i).and_then(Value::as_f64), cx)
}

/// カードの中身（枠の外の大きさ・選んだ印・ドラッグ・押す は一覧が足す）。
pub fn card(d: CardData, on_pairs: Option<AnyElement>, cx: &App) -> Div {
    let it = d.item;
    let side = d.det.and_then(|m| m["scolor"].as_str()).and_then(css_color).unwrap_or(rgb(col::NO_SIDE).into());
    let head: SharedString = match d.det.filter(|m| !m["no"].is_null()) {
        Some(m) => format!("欠陥No:{}", key_of(&m["no"])).into(),
        None => format!("{}/{}", it.cab, it.name).into(),
    };
    let picture = div().flex().justify_center().child(
        div()
            .size(px(d.ts))
            .flex_none()
            .bg(rgb(col::IMG_BG))
            .children(d.thumb.map(|t| gpui::img(t).size_full().object_fit(ObjectFit::Contain))),
    );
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
                    .text_size(u(fs::XS))
                    .line_height(u(15.))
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
            fieldset(side, legend, div().flex().flex_col().children(rows))
        }
        None => fieldset(side, div().text_color(rgb(pal::SUB)).child(if d.linked { "欠陥データなし" } else { "…" }), div()),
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
        .text_size(u(fs::XS))
        .line_height(u(16.))
        .font_family(mono_font())
        .text_color(rgb(pal::SUB))
        .child(face.unwrap_or_else(div))
        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{}/{}", it.cab, it.name)));
    div()
        .relative()
        .flex()
        .flex_col()
        .w(px(d.ts + super::fit::CARD_EXTRA))
        .flex_none()
        .p(u(2.))
        .rounded(u(4.))
        .bg(rgb(pal::CARD))
        .border_3()
        .border_color(if d.selected { rgb(pal::ACC).into() } else { gpui::transparent_black() })
        .cursor_pointer()
        .child(fieldset(side, head, picture))
        .child(meta)
        .child(foot)
        .children(d.tag.map(|t| div().absolute().top(u(4.)).right(u(8.)).child(t)))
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
