//! 表の並べ替え（見出しを押すと並べ替え → もう一度で逆 → 外す。字は ▲ から、回数・時間・日付は多い順・新しい順の ▼ から。選んだ並びは PC ごとに覚える）。

use super::*;
use crate::prefs::{pref, set_pref};
use crate::views::lottable::{sort_cmp, SortVal};

/// いまの並び（列・大きい順か）。外していれば None（読んだ順のまま）
type Order = Option<(String, bool)>;

fn slot(table: &str) -> String {
    format!("dt.sort.{table}")
}

/// 次の並び。big = 初めは大きい順（回数・時間・日付。知りたいのは多い方・新しい方なので 1 回で出す）
fn next(now: &Order, col: &str, big: bool) -> Order {
    match now {
        Some((c, d)) if c == col => (*d == big).then(|| (col.into(), !big)),
        _ => Some((col.into(), big)),
    }
}

/// 覚えている並びで並べる（同じ値どうしは、読んだ順のまま。空欄はどちらの向きでも最後）。
pub(super) fn arrange<T>(table: &str, rows: &mut [T], val: impl Fn(&T, &str) -> SortVal, cx: &App) {
    if let Some((c, desc)) = pref::<Order>(cx, &slot(table)).flatten() {
        rows.sort_by(|a, b| sort_cmp(&val(a, &c), &val(b, &c), desc));
    }
}

/// 押すと並べ替わる見出し。
pub(super) fn sort_th(table: &'static str, col: &'static str, label: &'static str, big: bool, cx: &App) -> AnyElement {
    let now = pref::<Order>(cx, &slot(table)).flatten();
    let on = now.as_ref().filter(|n| n.0 == col).map(|n| n.1);
    let id = SharedString::from(format!("sort-{table}-{col}"));
    let to = next(&now, col, big);
    div()
        .id(id.clone())
        .key_spot(id, Spot::default().on(on.is_some()))
        .flex()
        .items_center()
        .gap(u(3.))
        .px(u(4.))
        .mx(u(-4.))
        .rounded(u(4.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal::ACCBG)))
        .when(on.is_some(), |d| d.text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD))
        .tooltip(tip(if big {
            "押すと ▼ 大きい順・新しい順 → ▲ 逆 → 外す"
        } else {
            "押すと ▲ 小さい順 → ▼ 逆 → 外す"
        }))
        .on_click(move |_, w, cx| {
            set_pref(cx, &slot(table), to.clone());
            w.refresh();
        })
        .child(label)
        .child(match on {
            Some(true) => div().text_size(u(fs::XS)).child("▼"),
            Some(false) => div().text_size(u(fs::XS)).child("▲"),
            None => div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("↕"),
        })
        .into_any_element()
}

/// 並べる値（数）
pub(super) fn num(v: Option<i64>) -> SortVal {
    (v.map(|v| v as f64), v.map(|v| v.to_string()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_goes_one_way_then_back_then_off() {
        let to = |c: &str, d: bool| Some((c.to_string(), d));
        let a = next(&None, "pc", false);
        assert_eq!(a, to("pc", false));
        assert_eq!(next(&a, "pc", false), to("pc", true));
        assert_eq!(next(&to("pc", true), "pc", false), None);
        assert_eq!(next(&a, "time", true), to("time", true), "数は大きい順から");
        assert_eq!(next(&to("time", true), "time", true), to("time", false));
        assert_eq!(next(&to("time", false), "time", true), None);
    }
}
