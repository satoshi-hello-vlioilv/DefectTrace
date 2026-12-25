//! 読み込みの帯（版 4.14 の app.js の renderLoad と style.css の .lpband3）。
//!
//! 読み込みの段階（何を・どこまで・あとどれくらい・もう使えるか）。数は /api/status と、並べた数から（model の load）。
//! 見せ方は 3 回の案出しと採点で R4 に決めた（program/tools/proposals/2026-10-26-load-progress*）: 画像の上の段の下の 1 つの帯
//! （いまの段階・数・棒・残り時間・操作できます／段階の並び）。使えるようになるまでは大きく、使えると小さく（場所は変えない）。
//! 左下の状態も同じ言葉（model が書く）。

use crate::model::{fmt_sec, model, Mode, ModelEvent, Ph};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::tip;
use gpui::prelude::*;
use gpui::{div, px, rgb, Context, Div, FontWeight, SharedString, Window};
use std::time::{Duration, Instant};

/// 帯の色のうち、テーマに無い物（版 4.14 の style.css の .lpband3）。
mod col {
    pub const BG: u32 = 0xeef4fc;
    pub const LINE: u32 = 0xc9d9ee;
    pub const TRACK: u32 = 0xd9e3f0;
    pub const WAIT: u32 = 0xc5ccd6;
}

/// 窓がこれより狭いときは、済んだ段・待つ段をまとめて「済み n / 6」「残り n 段階」にする。
const NARROW: f32 = 1500.0;

/// 開いてからこの間に済む読み込みでは、帯を出さない（一瞬だけ割り込むと、下の一覧が押し下げられてすぐ戻る。左下の状態には出ている）。
const GRACE: Duration = Duration::from_millis(600);

/// 読み込みの帯
pub struct LoadBand {
    /// 帯を出してよい時刻
    from: Instant,
}

impl LoadBand {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&model(cx), |me: &mut Self, _, e: &ModelEvent, cx| {
            if matches!(e, ModelEvent::LotOpened) {
                me.from = Instant::now() + GRACE;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(GRACE).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            if matches!(e, ModelEvent::Progress | ModelEvent::LotOpened | ModelEvent::ViewChanged | ModelEvent::ItemsChanged) {
                cx.notify();
            }
        })
        .detach();
        LoadBand { from: Instant::now() }
    }
}

/// 段の印（✓ ● ○ !）。
fn icon(state: Ph, big: bool) -> Div {
    let (glyph, line, fill, ink) = match state {
        Ph::Done => ("✓", pal::OK, Some(pal::OK), pal::PANE),
        Ph::Run => ("●", pal::ACC, None, pal::ACC),
        Ph::Wait => ("○", col::WAIT, None, col::WAIT),
        Ph::Error => ("!", pal::NG, None, pal::NG),
    };
    let d = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(if big { 18. } else { 16. }))
        .rounded(u(9.))
        .border_1()
        .border_color(rgb(line))
        .text_color(rgb(ink))
        .text_size(u(fs::XS))
        .child(glyph);
    match fill {
        Some(f) => d.bg(rgb(f)),
        None => d,
    }
}

fn step_chip(id: SharedString, label: impl Into<SharedString>, state: Ph, why: impl Into<SharedString>, big: bool) -> gpui::Stateful<Div> {
    let ink = match state {
        Ph::Done => pal::TXT,
        Ph::Run => pal::ACC,
        Ph::Error => pal::NG,
        Ph::Wait => pal::SUB,
    };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(u(4.))
        .whitespace_nowrap()
        .text_color(rgb(ink))
        .when(state == Ph::Run, |d| d.font_weight(FontWeight::BOLD))
        .tooltip(tip(why))
        .child(icon(state, big))
        .child(label.into())
}

impl Render for LoadBand {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx).read(cx);
        let ld = m.load();
        // 画像の読み込みの帯は画像の画面だけ
        if m.lot.is_none() || ld.all || m.mode == Mode::Table || Instant::now() < self.from {
            return div();
        }
        let big = !ld.usable;
        let c = ld.cur.or_else(|| ld.steps.iter().position(|s| s.state != Ph::Done)).unwrap_or(ld.steps.len() - 1);
        let c = &ld.steps[c];
        let eta = if c.key == "thumbs" { fmt_sec(ld.eta) } else { "計算中".into() };
        let narrow = f32::from(window.viewport_size().width) < NARROW;
        let nd = ld.steps.iter().filter(|s| s.state == Ph::Done).count();
        let waits: Vec<&str> = ld.steps.iter().filter(|s| s.state == Ph::Wait).map(|s| s.label).collect();
        let mut r2: Vec<gpui::AnyElement> = vec![];
        if narrow && nd > 0 {
            r2.push(step_chip("lpsum".into(), format!("済み {nd} / 6"), Ph::Done, "済んだ段階", big).into_any_element());
        }
        for (i, s) in ld.steps.iter().enumerate() {
            if narrow && matches!(s.state, Ph::Done | Ph::Wait) {
                continue;
            }
            r2.push(step_chip(SharedString::from(format!("lp{i}")), s.label, s.state, s.label, big).into_any_element());
        }
        if narrow && !waits.is_empty() {
            r2.push(step_chip("lpwsum".into(), format!("残り {} 段階", waits.len()), Ph::Wait, waits.join("・"), big).into_any_element());
        }
        let bar_h = if big { 12. } else { 8. };
        // 測れない段は棒を 3 割だけ薄く出す（動かす飾りは使わない: 版 4.14 の prefers-reduced-motion と同じ見え方）
        let (frac, faint) = match c.frac {
            Some(f) => (f.clamp(0.0, 1.0), false),
            None => (0.3, true),
        };
        let bar = div()
            .flex_1()
            .min_w(u(80.))
            .h(u(bar_h))
            .rounded(u(bar_h / 2.))
            .bg(rgb(col::TRACK))
            .overflow_hidden()
            .child(div().h_full().rounded(u(bar_h / 2.)).bg(rgb(pal::ACC)).when(faint, |d| d.opacity(0.35)).w(gpui::relative(frac)));
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(u(if big { 8. } else { 5. }))
            .px(u(if big { 18. } else { 14. }))
            .py(u(if big { 14. } else { 7. }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .whitespace_nowrap()
                    .min_w_0()
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(pal::ACC))
                            .when(big, |d| d.text_size(u(17.)))
                            .child(format!("{}{}", c.label, c.verb)),
                    )
                    .child(div().flex_none().font_family(mono_font()).child(c.num.clone()))
                    .child(bar)
                    .child(div().flex_none().text_color(rgb(pal::SUB)).child("あと"))
                    .child(div().flex_none().font_weight(FontWeight::BOLD).child(eta))
                    .when(ld.usable, |d| {
                        d.child(div().flex_none().text_color(rgb(pal::OK)).font_weight(FontWeight::BOLD).child("✓ 操作できます"))
                    }),
            )
            .child(div().flex().items_center().gap(u(12.)).min_w_0().overflow_hidden().when(big, |d| d.text_size(u(14.))).children(r2))
            .when(big, |d| {
                d.child(
                    div()
                        .id("lpr3")
                        .text_size(u(12.5))
                        .text_color(rgb(pal::SUB))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .tooltip(tip("縮小画像は、見ている所から先に作ります"))
                        .child("画像の一覧と欠陥データがそろうと、操作できるようになります"),
                )
            });
        // 左の太い線（主の色）と下の細い線（帯の色）。GPUI の線は 4 辺で 1 色なので、左の線は細い板で描く
        div()
            .flex()
            .flex_none()
            .bg(rgb(col::BG))
            .border_b_1()
            .border_color(rgb(col::LINE))
            .text_size(u(fs::MD))
            .child(div().flex_none().w(px(if big { 6. } else { 4. })).bg(rgb(pal::ACC)))
            .child(body)
    }
}
