//! 重複検出（1 つの欠陥が、撮る中心をずらして何枚にも写った物）を 1 件と数える: 切り替え・札「⧉ 4枚」・候補の行の下の続きの画像。
//! どの画像が同じ欠陥かは中身（dt_core::likeness::bursts）が決め、状態（model.rs の Once）が一覧・候補・画像情報へ配る。

use crate::model::{model, Item};
use crate::theme::{fs, pal, u};
use crate::views::map::parts::thumb_box;
use crate::views::pairs::Defect;
use crate::widgets::{check_label, flag, tip, Tone};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, App, Div, EntityId, FontWeight, SharedString, Stateful};

/// 説明（どこでも同じ字）
const ABOUT: &str =
    "1 つの欠陥が、撮る中心をずらして何枚にも写った物（重複検出）を 1 件と数える。一覧では重ねた 1 枚になり、転写・ピッチの候補にも 1 件として並ぶ";

/// 切り替え（上の段に 1 つ。一覧・転写候補・ピッチ候補・1 枚まとめがこれに従う。重複検出の無いロットでは出さない）。
pub fn switch(cx: &App) -> Option<Stateful<Div>> {
    let m = model(cx).read(cx);
    let (groups, extra) = m.once.size();
    (extra > 0).then(|| {
        check_label("once", m.once.on, "重複を 1 件に")
            .text_size(u(fs::SM))
            .tooltip(tip(format!("{ABOUT}。このロットでは {groups} 件の欠陥が {} 枚に写っている", groups + extra)))
            .on_click(|_, _, cx| model(cx).update(cx, |m, cx| m.set_once(!m.once.on, cx)))
    })
}

/// 札（何枚に写っているか。どこでも同じ形。押すと続きの画像を出す・たたむ）。
fn badge(id: String, text: String, why: &str, key: String) -> Stateful<Div> {
    flag(text, Tone::Plain)
        .id(SharedString::from(id))
        .cursor_pointer()
        .text_color(rgb(pal::ACC))
        .border_color(rgb(pal::ACC))
        .bg(rgb(pal::PANE))
        .hover(|s| s.bg(rgb(pal::ACCBG)))
        .tooltip(tip(why.to_string()))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            model(cx).update(cx, |m, cx| m.unfold(&key, cx))
        })
}

/// 候補の行の札「⧉ 4枚 ▾」（押すと、行の下に続きの画像を並べる）。
pub fn row_tag(id: &str, d: &Defect, cx: &App) -> Option<Stateful<Div>> {
    let key = d.img.clone().filter(|_| d.shots > 1)?;
    let arrow = if model(cx).read(cx).once.folded(&key) { "▾" } else { "▴" };
    let why =
        format!("1 つの欠陥が {} 枚に写っている。比べるのは、写った画像の中でいちばん近い 2 枚。押すと続きの画像を出す・たたむ（選んでいる組は Space）", d.shots);
    Some(badge(format!("once-{id}"), format!("⧉ {}枚 {arrow}", d.shots), &why, key))
}

/// 候補の行の下に並べる、続きの画像（札を押して出している間だけ）。used: 一致率で比べた 1 枚（欠陥の番号）。
pub fn row_shots(id: &str, d: &Defect, used: Option<i64>, who: EntityId, cx: &mut App) -> Option<Div> {
    let key = d.img.as_deref().filter(|k| d.shots > 1 && !model(cx).read(cx).once.folded(k))?;
    let m = model(cx).read(cx);
    let of = |k: &String| m.imap.get(k).and_then(|v| v["d"].as_i64());
    let used = used.and_then(|i| m.once.group(key)?.iter().find(|k| of(k) == Some(i)).cloned());
    let strip = strip(id, key, used.as_deref(), 52., who, cx)?;
    let name = div().text_size(u(fs::SM)).whitespace_nowrap().child(format!("No.{} の画像 {}枚", d.no, d.shots));
    Some(div().flex().items_center().gap(u(10.)).px(u(8.)).py(u(3.)).border_b_1().border_color(rgb(pal::LINE2)).child(name).child(strip))
}

/// Space: 選んでいる画像の続きを出す・たたむ（札を押すのと同じ。一覧と転写候補）。
pub fn toggle(cx: &mut App) {
    let m = model(cx);
    if let Some(key) = m.read(cx).once_key() {
        m.update(cx, |m, cx| m.unfold(&key, cx));
    }
}

/// 一覧のカードの札: たたんでいれば「⧉ 4枚 ▸」・続きを隣に出していれば「⧉ 2/4 ◂」。まとめていなければ「重複 2/4」だけ（押せない）。
pub fn card_tag(it: &Item, cx: &App) -> Option<AnyElement> {
    let m = model(cx).read(cx);
    let key = it.mkey();
    let (n, k) = (m.once.group(&key)?.len(), m.once.nth(&key));
    Some(match (m.once.on, m.once.folded(&key)) {
        (false, _) => flag(format!("重複 {k}/{n}"), Tone::Plain).into_any_element(),
        (_, true) => {
            badge(format!("once-{key}"), format!("⧉ {n}枚 ▸"), "同じ欠陥の続きの画像を、隣に出す（Space）", key).into_any_element()
        }
        _ => {
            let text = if m.once.is_lead(&key) { "⧉ 代表 ◂".into() } else { format!("⧉ {k}/{n} ◂") };
            badge(format!("once-{key}"), text, "続きの画像をたたむ（Space）。代表は、欠陥が中央に写った 1 枚", key).into_any_element()
        }
    })
}

/// 写った画像の並び（一覧と同じ順。押すとその画像を選ぶ。いまの画像は青い枠・一致率で比べた 1 枚〈used〉には「比較」）。
fn strip(id: &str, key: &str, used: Option<&str>, size: f32, who: EntityId, cx: &mut App) -> Option<Div> {
    let m = model(cx).read(cx);
    let (g, lead) = (m.once.row(key), m.once.group(key)?[0].clone());
    let cur = m.current().map(Item::mkey);
    let cells: Vec<AnyElement> = g
        .iter()
        .enumerate()
        .map(|(k, x)| {
            let on = cur.as_ref() == Some(x);
            let to = x.clone();
            let name = if *x == lead { "代表".to_string() } else { (k + 1).to_string() };
            div()
                .id(SharedString::from(format!("{id}-{k}")))
                .flex()
                .flex_col()
                .items_center()
                .p(px(2.))
                .rounded(u(4.))
                .border_2()
                .border_color(if on { rgb(pal::ACC).into() } else { gpui::transparent_black() })
                .hover(|s| s.bg(rgb(pal::ACCBG)))
                .cursor_pointer()
                .child(thumb_box(Some(x), size, size, false, who, cx))
                .child(
                    div()
                        .text_size(u(fs::XS))
                        .line_height(u(15.))
                        .text_color(rgb(if used == Some(x) { pal::ACC } else { pal::SUB }))
                        .when(used == Some(x), |d| d.font_weight(FontWeight::BOLD))
                        .child(format!("{name}{}", if used == Some(x) { "・比較" } else { "" })),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    model(cx).update(cx, |m, cx| m.select_key(&to, cx))
                })
                .into_any_element()
        })
        .collect();
    Some(div().flex().flex_wrap().gap(u(2.)).children(cells))
}

/// 撮影: 見本の大きな汚れ（後ろの 7 枚。表で 4 枚・裏で 3 枚に写った 1 つの欠陥）を選んだ一覧。
fn big(cx: &mut App) -> Option<String> {
    let m = model(cx);
    m.update(cx, |m, cx| {
        m.set_view(crate::model::View::Grid, cx);
        let i = m.items.len().checked_sub(6)?;
        let key = m.items[i].mkey();
        let key = m.once.group(&key).map_or(key, |g| g[0].clone());
        m.select_key(&key, cx);
        Some(key)
    })
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<crate::views::Scene> {
    use crate::views::Scene;
    vec![
        Scene { name: "match-once", run: |_, cx| drop(big(cx)), settle_ms: 1800 },
        Scene {
            name: "match-once-open",
            run: |_, cx| {
                if let Some(k) = big(cx) {
                    model(cx).update(cx, |m, cx| m.unfold(&k, cx));
                }
            },
            settle_ms: 1800,
        },
        // 転写候補で、いちばん上の組の続きの画像を出した所
        Scene {
            name: "match-once-row",
            run: |_, cx| {
                if let Some(k) = big(cx) {
                    model(cx).update(cx, |m, cx| {
                        m.unfold(&k, cx);
                        m.set_view(crate::model::View::Pairs, cx);
                    });
                }
            },
            settle_ms: 1800,
        },
        Scene {
            name: "match-once-off",
            run: |_, cx| {
                big(cx);
                model(cx).update(cx, |m, cx| m.set_once(false, cx))
            },
            settle_ms: 2200,
        },
    ]
}
