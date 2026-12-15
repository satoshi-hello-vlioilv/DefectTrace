//! 左の欄の段（① ロットを引く → ② 何のロットか → ③ 解析条件 → ④ 結果）。番号の札で使う順を示し、済んだ段は番号を ✓ に替える。
//! - ① と ② は、済むと要約（2 行まで。切らない）に畳む（押せば開く）。① の要約の下には、開いているロットを常に出す
//!   （計算しているロットと別なら「開いているロットで計算する」のボタン）。
//! - ③ 解析条件は畳まない（汚れ位置 A/B を直すのに段を開く手を増やさない）。④ 結果はロットがあれば開いている。
//! - いま手を動かす段だけ、枠を青にする（最初に見る所を 1 つに）。

use super::{data, CalcMode, CalcView, Search};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn, step_no, tip, Step};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, App, Context, Div, FontWeight, SharedString};

pub const TITLES: [&str; 4] = ["ロットを引く", "何のロットか", "解析条件", "結果"];

impl CalcView {
    /// 条件がそろったか（転写: 汚れ位置 A・B／ピッチ: 発見ピッチ）。
    pub(super) fn conditions_ready(&self, cx: &App) -> bool {
        match self.mode {
            CalcMode::Transfer => self.input_num(&self.soil_a, cx).is_some() && self.input_num(&self.soil_b, cx).is_some(),
            CalcMode::Pitch => self.input_num(&self.pitch, cx).is_some_and(|v| v > 0.0),
        }
    }

    /// 取り込み済み（引いている間・読めなかったときは済んでいない）。
    pub(super) fn lot_ready(&self) -> bool {
        self.lot.is_some() && !self.busy()
    }

    /// いま手を動かす段（1〜4）。
    pub fn active_step(&self, cx: &App) -> u8 {
        if !self.lot_ready() {
            1
        } else if !self.conditions_ready(cx) {
            3
        } else {
            4
        }
    }

    /// 段 n の様子。
    pub(super) fn step_state(&self, n: u8, cx: &App) -> Step {
        let done = match n {
            1 | 2 => self.lot_ready(),
            3 => self.lot_ready() && self.conditions_ready(cx),
            _ => self.lot_ready() && self.conditions_ready(cx) && self.result.is_some(),
        };
        if done {
            Step::Done
        } else if self.active_step(cx) == n {
            Step::Now
        } else {
            Step::Later
        }
    }

    /// ① が開いているか（ロットが無い・引いている・読めなかった・取り込みの道を開いた・押して開いた）。
    pub(super) fn step1_open(&self) -> bool {
        !self.lot_ready() || matches!(self.search, Search::Failed { .. }) || self.import_open || self.steps_open[1]
    }

    /// ① の要約（畳んだとき。1 行目: ロットNo・どこから・工程の数、2 行目: 取り込みの注意〈あれば〉）。
    pub(super) fn step1_summary(&self) -> Vec<String> {
        let Some((no, via)) = self.lot_label() else { return vec![] };
        let warn = self.report.as_ref().map(|r| data::report_counts(&r.0).1).unwrap_or(0);
        let via = if via.is_empty() { "手入力".to_string() } else { via };
        let mut v = vec![format!("{no}・{via}・{} 工程", self.rows.len())];
        if warn > 0 {
            v.push(format!("⚠ 取り込みの注意 {warn} 件（開くと中身）"));
        }
        v
    }

    /// ② の要約（畳んだとき。1 行目: 材質・寸法、2 行目: 用途）。
    pub(super) fn step2_summary(&self) -> Vec<String> {
        let Some(l) = self.lot.as_ref().filter(|_| self.lot_ready()) else {
            return vec![if self.busy() { "引き終えると出ます".into() } else { "ロットを引くと出ます".into() }];
        };
        let t = |k: &str| data::text(l.get(k));
        let dim = |k: &str, d: u8| data::fmt_num(data::num(l.get(k)), d);
        let mut v: Vec<String> = vec![];
        let mat = format!("{} {}", t("material"), t("temper")).trim().to_string();
        if !mat.is_empty() {
            v.push(mat);
        }
        let (th, w) = (dim("product_thickness", 3), dim("product_width", 1));
        if !th.is_empty() || !w.is_empty() {
            v.push(format!("厚 {} × 幅 {} mm", if th.is_empty() { "-" } else { &th }, if w.is_empty() { "-" } else { &w }));
        }
        let mut out = vec![v.join("・")];
        let use_name = t("use_name");
        if !use_name.trim().is_empty() {
            out.push(format!("用途 {use_name}"));
        }
        out
    }

    /// 開いているロットの行（① の見出しの下に常に出す）: 計算しているロットと同じなら字で、別なら「開いているロットで計算する」の
    /// ボタン（琥珀。押すとそのロットで引き直す）。開いているロットが無ければ None。
    pub(super) fn open_lot_line(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = super::open_lot_no(cx)?;
        let cur = self.busy_lot().or_else(|| self.lot_label().map(|l| l.0));
        let text = |s: String| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(u(6.))
                .text_size(u(fs::SM))
                .text_color(rgb(pal::SUB))
                .id("calcOpenLot")
                .tooltip(tip("DefectTrace で開いているロット（画像を見ているロット）。計算しているロットと同じかを ✓ で示します"))
                .child("▣ 開いているロット")
                .child(div().font_family(mono_font()).font_weight(FontWeight::BOLD).text_color(rgb(pal::TXT)).child(open.clone()))
                .child(s)
                .into_any_element()
        };
        if self.busy() {
            // 引いている間は番号だけ（引いているロットは下の札に出ている）
            return Some(text(String::new()));
        }
        if cur.as_deref() == Some(open.as_str()) {
            return Some(text("と同じ ✓".into()));
        }
        let me = cx.entity();
        Some(
            btn("calcFromOpen", format!("⟳ 開いているロット {open} で計算する"))
                .justify_center()
                .px(u(6.))
                .text_size(u(fs::SM))
                .whitespace_nowrap()
                .bg(rgb(pal::AMBER_SOFT))
                .border_color(rgb(pal::AMBER))
                .text_color(rgb(pal::AMBER_INK))
                .tooltip(tip(if cur.is_some() {
                    "いま計算しているロットは、開いているロットと別です。DefectTrace で開いているロットの「ロットNo」（条件の XML）で LotDsp から引き直し、計算します"
                } else {
                    "DefectTrace で開いているロットの「ロットNo」（条件の XML）で LotDsp から引き、計算します"
                }))
                .on_click(move |_, w, cx| me.update(cx, |c, cx| c.search_open_lot(w, cx)))
                .into_any_element(),
        )
    }

    /// 段の札: 見出し（番号・名前・控えの字・要約〈2 行まで〉・開閉の印）と、その下に足す物。
    /// fold: Some(開いているか) なら見出しを押して開け閉めできる（① ②）。None は畳まない（③ ④）。
    pub(super) fn step_card(
        &self,
        n: u8,
        sub: Option<String>,
        summary: Vec<String>,
        extra: Option<AnyElement>,
        fold: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Div {
        let st = self.step_state(n, cx);
        let title = TITLES[(n - 1) as usize];
        let me = cx.entity();
        let open = fold.unwrap_or(true);
        let head = div()
            .id(SharedString::from(format!("calcStep{n}")))
            .flex()
            .items_start()
            .gap(u(8.))
            .px(u(10.))
            .py(u(7.))
            .when_some(fold, |d, open| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(pal::ACCBG)))
                    .tooltip(tip(if open { format!("{title}を畳む") } else { format!("{title}を開く") }))
                    .on_click(move |_, _, cx| {
                        me.update(cx, |c, cx| {
                            c.steps_open[n as usize] = !open;
                            if n == 1 && open {
                                c.import_open = false;
                            }
                            cx.notify();
                        })
                    })
            })
            .child(div().pt(u(1.)).child(step_no(n, st)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(u(2.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(u(8.))
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(match st {
                                        Step::Later => pal::SUB,
                                        Step::Now => pal::ACC,
                                        Step::Done => pal::TXT,
                                    }))
                                    .child(title),
                            )
                            .children(sub.map(|s| div().min_w_0().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(s))),
                    )
                    // 要約は 2 行まで。行ごとに分けてあり、切らない（1 行に収まる字にしてある）
                    .children(
                        summary.into_iter().filter(|s| !s.is_empty()).take(2).map(|s| {
                            div().text_size(u(fs::SM)).text_color(rgb(if st == Step::Later { pal::SUB } else { pal::TXT })).child(s)
                        }),
                    ),
            )
            .when_some(fold, |d, open| {
                d.child(div().flex_none().pt(u(2.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(if open { "▴" } else { "▾" }))
            });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(if self.active_step(cx) == n { pal::ACC } else { pal::LINE }))
            .rounded(u(6.))
            .overflow_hidden()
            .child(head)
            .children(extra.map(|e| div().px(u(10.)).pb(u(8.)).child(e)))
            .when(open && fold.is_some(), |d| d.child(div().border_t_1().border_color(rgb(pal::LINE2))))
    }
}
