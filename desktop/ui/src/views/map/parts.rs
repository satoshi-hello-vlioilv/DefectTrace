//! MAP・転写候補・ピッチ候補が共に使う小さな部品: 縮小画像の取り置き・面の札・分類の記号・画像の枠。

use super::data::col;
use crate::api::api;
use crate::model::model;
use crate::theme::{css_color, fs, pal, u};
use gpui::prelude::*;
use gpui::{div, img, px, rgb, App, AppContext, Div, EntityId, FontWeight, Global, Hsla, Image, ObjectFit, SharedString, StyledImage};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// 取り置いた画像（縮小 /thumb・原寸 /img）。鍵は「ロット|まとまり|種類|cab/name」。取り置くのは新しく使った 2 ロットまで
/// （開いているロットと、転写・ピッチ計算が結び付けた検査データのロット）。3 つ目のロットを使うと、いちばん前に使ったロットの分を捨てる。
#[derive(Default)]
struct Thumbs {
    /// 取り置いているロット（前に使った順）
    lots: Vec<String>,
    /// None: 読んでいる途中・読めなかった
    got: HashMap<String, Option<Arc<Image>>>,
    /// 読み終えたら描き直す部（読んでいる途中に欲しがった物）
    wait: HashMap<String, Vec<EntityId>>,
}
impl Global for Thumbs {}

/// 取り置くロットの数。
const KEEP_LOTS: usize = 2;

impl Thumbs {
    /// ロット lot を使う（前に使った順の最後へ。あふれたロットの画像を捨てる）。
    fn touch(&mut self, lot: &str) {
        if self.lots.last().map(String::as_str) == Some(lot) {
            return;
        }
        self.lots.retain(|l| l != lot);
        self.lots.push(lot.to_string());
        while self.lots.len() > KEEP_LOTS {
            let old = format!("{}|", self.lots.remove(0));
            self.got.retain(|k, _| !k.starts_with(&old));
            self.wait.retain(|k, _| !k.starts_with(&old));
        }
    }
}

/// 画像 key（cab/name）の縮小画像（full: 原寸 /img）。開いているロットの物。まだ無ければ読み始め、読めたら who を描き直す。
pub fn image_of(key: &str, full: bool, who: EntityId, cx: &mut App) -> Option<Arc<Image>> {
    let m = model(cx).read(cx);
    let (Some(lot), g) = (m.lot.clone(), m.group.clone().unwrap_or_else(|| "img".into())) else { return None };
    image_in(&lot.path, &g, key, full, who, cx)
}

/// ロット lot（開いていなくてよい）の、まとまり g の画像 key（cab/name）。まだ無ければ読み始め、読めたら who を描き直す。
pub fn image_in(lot: &str, g: &str, key: &str, full: bool, who: EntityId, cx: &mut App) -> Option<Arc<Image>> {
    if !cx.has_global::<Thumbs>() {
        cx.set_global(Thumbs::default());
    }
    let t = cx.global_mut::<Thumbs>();
    t.touch(lot);
    let k = format!("{lot}|{g}|{}|{key}", if full { "img" } else { "thumb" });
    if let Some(v) = t.got.get(&k) {
        if v.is_none() {
            let w = t.wait.entry(k).or_default();
            if !w.contains(&who) {
                w.push(who);
            }
        }
        return v.clone();
    }
    t.got.insert(k.clone(), None);
    t.wait.insert(k.clone(), vec![who]);
    let (cab, name) = key.split_once('/').unwrap_or(("", key));
    let query = crate::api::q(&[("lot", lot), ("g", g), ("cab", cab), ("name", name)]);
    let task = api(cx).image(cx, if full { "/img" } else { "/thumb" }, query);
    cx.spawn(async move |cx| {
        let r = task.await.ok();
        cx.update(|cx| {
            let t = cx.global_mut::<Thumbs>();
            // 待つ間にあふれて捨てたロットなら入れない
            if !t.got.contains_key(&k) {
                return;
            }
            t.got.insert(k.clone(), r);
            for id in t.wait.remove(&k).unwrap_or_default() {
                cx.notify(id);
            }
        });
    })
    .detach();
    None
}

/// 画像の枠（w×h。暗い地に画像を収める。無ければ「画像なし」）。読んでいる間は地だけ。
pub fn thumb_box(key: Option<&str>, w: f32, h: f32, full: bool, who: EntityId, cx: &mut App) -> Div {
    let m = model(cx).read(cx);
    let lot = m.lot.as_ref().map(|l| (l.path.clone(), m.group.clone().unwrap_or_else(|| "img".into())));
    thumb_box_in(lot.as_ref().map(|(l, g)| (l.as_str(), g.as_str())), key, w, h, full, who, cx)
}

/// `thumb_box` のロットを決めた物（lot: ロットとまとまり。無ければ画像を読まない）。
pub fn thumb_box_in(lot: Option<(&str, &str)>, key: Option<&str>, w: f32, h: f32, full: bool, who: EntityId, cx: &mut App) -> Div {
    let d = div().flex().flex_none().items_center().justify_center().w(px(w)).h(px(h)).bg(rgb(col::THUMB_BG)).overflow_hidden();
    match key {
        None => d.text_color(rgb(col::THUMB_TXT)).text_size(u(fs::XS)).child("画像なし"),
        Some(k) => match lot.and_then(|(l, g)| image_in(l, g, k, full, who, cx)) {
            Some(im) => d.child(img(im).size_full().object_fit(ObjectFit::Contain)),
            None => d,
        },
    }
}

/// 面の色（面の答えの色の文字。読めなければ既定の青）。
pub fn side_color(side: &str, cx: &App) -> Hsla {
    css_color(&model(cx).read(cx).side_color(&Value::String(side.into()))).unwrap_or_else(|| rgb(col::SIDE).into())
}

pub fn side_name(side: &str, cx: &App) -> String {
    model(cx).read(cx).side_name(&Value::String(side.into()))
}

/// 面の札（色の地に白い字の名前。色だけで区別しないよう名前を必ず出す）。
pub fn face_tag(side: &str, cx: &App) -> Div {
    div()
        .flex_none()
        .px(u(4.))
        .rounded(u(3.))
        .bg(side_color(side, cx))
        .text_color(rgb(pal::PANE))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .line_height(u(16.))
        .whitespace_nowrap()
        .child(side_name(side, cx))
}

/// 分類の記号（分類の色の ● ▲ など）。
pub fn mark_span(mark: &str, color: &str) -> Div {
    let c = css_color(color).unwrap_or_else(|| rgb(pal::TXT).into());
    div().flex_none().text_color(c).child(SharedString::from(if mark.is_empty() { "●".to_string() } else { mark.to_string() }))
}

// ------------------------------------------------------------ 転写候補・ピッチ候補の条件の帯

/// 条件の帯（幅差・長さ差・並び など。折り返して並べる）。
pub fn pbar() -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_x(u(14.))
        .gap_y(u(6.))
        .px(u(10.))
        .py(u(6.))
        .bg(rgb(pal::PANE))
        .border_b_1()
        .border_color(rgb(pal::LINE))
}

/// 条件の欄（名前・入力・単位を 1 つに）。
pub fn fld() -> Div {
    div().flex().flex_none().items_center().gap(u(4.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap()
}

/// まとめの行（字と太字の組を 1 つの文にして並べる。太字は本文の色。幅が足りなければ文の中で折り返す〈語の組ごとに段を割らない〉）。
pub fn psum(pieces: Vec<(String, bool)>) -> Div {
    let mut text = String::new();
    let mut marks = vec![];
    for (t, b) in pieces {
        let at = text.len();
        text.push_str(&t);
        if b {
            let style =
                gpui::HighlightStyle { color: Some(rgb(pal::TXT).into()), font_weight: Some(FontWeight::BOLD), ..Default::default() };
            marks.push((at..text.len(), style));
        }
    }
    div()
        .flex_none()
        .px(u(12.))
        .py(u(4.))
        .min_h(u(24.))
        .text_size(u(fs::SM))
        .text_color(rgb(pal::SUB))
        .bg(rgb(pal::PANE))
        .border_b_1()
        .border_color(rgb(pal::LINE2))
        .child(gpui::StyledText::new(text).with_highlights(marks))
}

/// 数の入力欄（value: 覚えた値・placeholder: 空のときの字）。
pub fn num_input(
    value: &str,
    placeholder: &str,
    window: &mut gpui::Window,
    cx: &mut App,
) -> gpui::Entity<gpui_component::input::InputState> {
    let (v, p) = (value.to_string(), placeholder.to_string());
    cx.new(|cx| gpui_component::input::InputState::new(window, cx).default_value(v).placeholder(p))
}

/// 入力欄の字。
pub fn input_text(e: &gpui::Entity<gpui_component::input::InputState>, cx: &App) -> String {
    e.read(cx).value().trim().to_string()
}

/// 入力欄（小さい・幅 w）。
pub fn input_el(e: &gpui::Entity<gpui_component::input::InputState>, w: f32) -> impl IntoElement {
    use gpui_component::Sizable;
    div().w(px(w)).child(gpui_component::input::Input::new(e).small())
}

/// つまみ（線と玉は主の色。部品集の既定の色は theme が決めていないため、ここで決める）。
pub fn slider(e: &gpui::Entity<gpui_component::slider::SliderState>) -> gpui_component::slider::Slider {
    gpui_component::slider::Slider::new(e).bg(rgb(pal::ACC)).text_color(rgb(pal::ACC))
}

/// この PC に残した条件（版 4.14 の localStorage と同じく字で残す）。
pub fn remembered(key: &str, dflt: &str, cx: &App) -> String {
    crate::prefs::pref::<String>(cx, key).unwrap_or_else(|| dflt.to_string())
}

/// 数を小数 2 桁で（無ければ —）。
pub fn fmt2(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into())
}

/// 符号つき（+1.20・−0.50・±0.00）。
pub fn sgn(v: f64, d: usize) -> String {
    let s = if v > 0.0 {
        "+"
    } else if v < 0.0 {
        "−"
    } else {
        "±"
    };
    format!("{s}{:.*}", d, v.abs())
}

/// CSV の 1 行（どの値も " で包む。先頭に BOM を付けるのは呼ぶ側）。
pub fn csv(rows: &[Vec<String>]) -> Vec<u8> {
    let body = rows
        .iter()
        .map(|r| r.iter().map(|v| format!("\"{}\"", v.replace('"', "\"\""))).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\r\n");
    format!("\u{feff}{body}").into_bytes()
}

/// 数の値を CSV の字に（JavaScript の String(数) と同じく、整数は小数点なし）。
pub fn num_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 条件の選ぶ欄（版 4.14 の select。items は (値, 名前)）。open: 並びを開いている。押す・選ぶ・外を押すの動きは呼ぶ側。
#[allow(clippy::too_many_arguments)]
pub fn pick_field(
    window: &gpui::Window,
    id: &'static str,
    items: &'static [(&'static str, &'static str)],
    cur: &str,
    w: f32,
    open: bool,
    on_toggle: impl Fn(&mut gpui::Window, &mut App) + 'static,
    on_pick: impl Fn(&'static str, &mut gpui::Window, &mut App) + Clone + 'static,
    on_close: impl Fn(&mut gpui::Window, &mut App) + 'static,
) -> Div {
    let label = items.iter().find(|s| s.0 == cur).map(|s| s.1).unwrap_or(items[0].1);
    let opts = items
        .iter()
        .enumerate()
        .map(|(i, &(v, t))| {
            let f = on_pick.clone();
            crate::widgets::select_opt((id, i), t, v == cur).on_click(move |_, w, cx| f(v, w, cx))
        })
        .collect();
    let trigger = crate::widgets::select_box(id, label, w, open).on_click(move |_, w, cx| on_toggle(w, cx));
    crate::widgets::select_field(window, trigger, open, SharedString::from(format!("{id}-list")), w, opts, on_close)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_like_before() {
        assert_eq!(fmt2(Some(1.0)), "1.00");
        assert_eq!(fmt2(None), "—");
        assert_eq!(sgn(1.234, 2), "+1.23");
        assert_eq!(sgn(-0.5, 3), "−0.500");
        assert_eq!(sgn(0.0, 2), "±0.00");
        assert_eq!(num_text(3.0), "3");
        assert_eq!(num_text(3.25), "3.25");
    }

    #[test]
    fn csv_quotes_every_value() {
        let b = csv(&[vec!["a".into(), "b\"c".into()], vec!["1".into(), "".into()]]);
        assert_eq!(String::from_utf8(b).unwrap(), "\u{feff}\"a\",\"b\"\"c\"\r\n\"1\",\"\"");
    }
}
