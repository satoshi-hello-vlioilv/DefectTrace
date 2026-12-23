//! ロットを順に見ていくための部品: 新着の知らせ・前後のロットへの送り・印と「確認済にして次へ」。
//! どこに置いても同じ形・同じ言葉（置き場は shell.rs が決める）。

use crate::marks::{id_of, marks, state_seg};
use crate::model::{model, Lot, Mode};
use crate::theme::{fs, pal, u};
use crate::views::{views, Scene};
use crate::widgets::{btn, btn_primary, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, App, FontWeight, SharedString};

/// 前後のロットへ（down: 木の下＝古い方。todo: 未確認だけ）。
pub fn step(down: bool, todo: bool, cx: &mut App) {
    views(cx).tree.update(cx, |t, cx| t.step_lot(down, todo, cx));
}

/// 開いているロットを確認済にして、次（木の下）の未確認のロットへ。「要注意」を付けたロットは、その印を残して進む。
pub fn done_next(cx: &mut App) {
    let Some(id) = model(cx).read(cx).lot.as_ref().map(id_of) else { return };
    if marks(cx).read(cx).state(&id) != "warn" {
        marks(cx).update(cx, |m, cx| m.set_state(id, "ok", cx));
    }
    step(true, true, cx);
}

/// 新着の知らせ（無ければ None）。押すと、来た順に開く。
pub fn fresh_pill(f: &[Lot]) -> Option<AnyElement> {
    let last = f.last()?;
    let names: Vec<String> = f.iter().take(6).map(|l| format!("{} {} {}", l.eq, l.date(), l.time())).collect();
    let more = if f.len() > 6 { format!("\nほか {} ロット", f.len() - 6) } else { String::new() };
    Some(
        div()
            .id("freshPill")
            .flex()
            .flex_none()
            .items_center()
            .rounded(u(14.))
            .bg(rgb(pal::ACCBG))
            .border_1()
            .border_color(rgb(pal::ACC))
            .text_color(rgb(pal::ACC))
            .text_size(u(fs::SM))
            .whitespace_nowrap()
            .child(
                div()
                    .id("freshGo")
                    .pl(u(10.))
                    .pr(u(6.))
                    .py(u(2.))
                    .cursor_pointer()
                    .font_weight(FontWeight::BOLD)
                    .tooltip(tip(format!("新しく来たロット（押すと {} {} を開く）\n{}{more}", last.eq, last.time(), names.join("\n"))))
                    .on_click(|_, _, cx| {
                        model(cx).update(cx, |m, cx| m.set_mode(Mode::Images, cx));
                        views(cx).tree.update(cx, |t, cx| t.open_fresh(cx))
                    })
                    .child(format!("● 新着 {} ロット", f.len())),
            )
            .child(
                div()
                    .id("freshX")
                    .px(u(7.))
                    .py(u(2.))
                    .cursor_pointer()
                    .tooltip(tip("この知らせを消す（開かない）"))
                    .on_click(|_, _, cx| views(cx).tree.update(cx, |t, cx| t.clear_fresh(cx)))
                    .child("×"),
            )
            .into_any_element(),
    )
}

/// 前後のロットのボタン（木の上＝新しい・下＝古い）。
fn arrows(slim: bool, cx: &App) -> Option<AnyElement> {
    model(cx).read(cx).lot.as_ref()?;
    let b = |id: &'static str, t: &'static str, down: bool, why: &'static str| {
        btn(id, t)
            .px(u(if slim { 5. } else { 8. }))
            .py(u(2.))
            .text_size(u(fs::SM))
            .tooltip(tip(why))
            .on_click(move |_, _, cx| step(down, false, cx))
    };
    Some(
        div()
            .flex()
            .flex_none()
            .gap(u(4.))
            .child(b("lotUp", if slim { "▲ 上" } else { "▲ 新しい方" }, false, "木の 1 つ上（新しい）のロットを開く（Ctrl+↑）"))
            .child(b("lotDown", if slim { "▼ 下" } else { "▼ 古い方" }, true, "木の 1 つ下（古い）のロットを開く（Ctrl+↓）"))
            .into_any_element(),
    )
}

/// 開いているロットに、もう印があるか（あれば、付け直さずに次へ）。
fn marked(cx: &App) -> bool {
    model(cx).read(cx).lot.as_ref().is_some_and(|l| !marks(cx).read(cx).state(&id_of(l)).is_empty())
}

/// 次へ のボタンと Ctrl+Enter がすること（ボタンの字と下の案内を同じ言葉にする）。
pub fn done_label(cx: &App) -> &'static str {
    if marked(cx) {
        "次の未確認へ"
    } else {
        "確認済にして次へ"
    }
}

/// 「確認済にして次へ」（印を付け、次の未確認のロットを開く）。
fn done_button(cx: &App) -> Option<AnyElement> {
    model(cx).read(cx).lot.as_ref()?;
    let marked = marked(cx);
    let t: SharedString = format!("{}{} ▼", if marked { "" } else { "✓ " }, done_label(cx)).into();
    Some(
        btn_primary("lotDone", t)
            .py(u(2.))
            .text_size(u(fs::SM))
            .font_weight(FontWeight::BOLD)
            .tooltip(tip(if marked {
                "いまの印は残し、次の未確認のロットを開く（Ctrl+Enter）"
            } else {
                "確認済の印を付け、次の未確認のロットを開く（Ctrl+Enter）"
            }))
            .on_click(|_, _, cx| done_next(cx))
            .into_any_element(),
    )
}

/// 開いているロットの名前・送り・印・次へ の 1 まとまり。slim: 狭い所（送りは「新・古」だけ・名前は日時だけ。指を乗せると全部出る）。
pub fn lot_bar(slim: bool, cx: &App) -> Option<AnyElement> {
    let l = model(cx).read(cx).lot.clone()?;
    let at = format!("{} {}", l.date().get(5..).unwrap_or(""), l.time().get(..5).unwrap_or(""));
    Some(
        div()
            .id("lotBar")
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .child(
                div()
                    .id("lotName")
                    .font_weight(FontWeight::BOLD)
                    .whitespace_nowrap()
                    .tooltip(tip(format!("開いているロット {} {} {}", l.eq, l.date(), l.time())))
                    .child(if slim { at } else { format!("{} {at}", l.eq) }),
            )
            .child(arrows(slim, cx)?)
            .children(state_seg("lotState", cx))
            .children(done_button(cx))
            .into_any_element(),
    )
}

/// 撮影の場面（examples/shoot.rs が撮る）: 印・所見・新着のある画面。
pub fn scenes() -> Vec<Scene> {
    fn setup(cx: &mut App) {
        let (Some(l), Some(it)) = (model(cx).read(cx).lot.clone(), model(cx).read(cx).items.first().cloned()) else { return };
        let id = id_of(&l);
        let others = views(cx).tree.read(cx).known_lots(&l.eq);
        marks(cx).update(cx, |m, cx| {
            m.set_state(id.clone(), "warn", cx);
            m.set_note(&id, &it.g, &it.mkey(), "ロール傷の疑い。次の材でも確認", cx);
        });
        views(cx).tree.update(cx, |t, cx| t.pretend_fresh(others.iter().filter(|o| o.0 != l).map(|o| o.0.clone()).collect(), cx));
        model(cx).update(cx, |m, cx| m.select(0, cx));
    }
    vec![
        Scene { name: "marks", run: |_, cx| setup(cx), settle_ms: 1500 },
        Scene {
            name: "marks-done",
            // 確認済のロットを開いていて、もう 1 つは要注意（新着も画像の選びも無い）
            run: |_, cx| {
                let Some(l) = model(cx).read(cx).lot.clone() else { return };
                let others = views(cx).tree.read(cx).known_lots(&l.eq);
                marks(cx).update(cx, |m, cx| {
                    m.set_state(id_of(&l), "ok", cx);
                    if let Some((o, _)) = others.iter().find(|o| o.0 != l) {
                        m.set_state(id_of(o), "warn", cx);
                    }
                });
            },
            settle_ms: 1500,
        },
        Scene {
            name: "marks-viewer",
            run: |_, cx| {
                setup(cx);
                views(cx).viewer.update(cx, |v, cx| v.show(cx))
            },
            settle_ms: 1500,
        },
    ]
}
