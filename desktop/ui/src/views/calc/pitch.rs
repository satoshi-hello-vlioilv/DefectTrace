//! ピッチの見方の置き方: 上に工程の表（1 行の要約に畳む。開くと全部の列）、左に工程と設備の一覧、右に選んだ物の表（中身は rolls.rs）。

use super::{data, rolls, CalcMode, CalcView};
use crate::keys::{KeySpot, Spot};
use crate::theme::{fs, pal, u};
use crate::widgets::{tip, vbar_auto};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, App, Context, Div, FontWeight, SharedString, Stateful, Window};

/// 工程の表を開いているか（PC ごとに覚える。毎回直す人は、開いたままで使える）
pub(super) const TABLE: &str = "dt.calc.table";

pub(super) fn table_open(cx: &App) -> bool {
    crate::prefs::pref(cx, TABLE).unwrap_or(false)
}

impl CalcView {
    fn measured(&self, w: f32, cx: &Context<Self>) -> (f32, impl IntoElement) {
        let got = self.rolls_w.get();
        (if got > 0. { got } else { w }, crate::widgets::measure(self.rolls_w.clone(), true, cx.entity_id()))
    }

    /// 左の一覧と右の表（どちらも自分で送る）。
    fn split(&self, list_w: f32, w: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (g, bar) = vbar_auto(&self.list_y);
        let (rw, m) = self.measured(w - f32::from(u(list_w)), cx);
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .w(u(list_w))
                    .flex_none()
                    .border_r_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::SURFACE_2))
                    .child(div().flex_none().p(u(8.)).pb(u(0.)).children(self.hits_btn(cx)).children(self.check_btn(cx)))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .id("calcRollList")
                                    .size_full()
                                    .p(u(8.))
                                    .pt(u(0.))
                                    .pr(u(8.) + g)
                                    .overflow_y_scroll()
                                    .track_scroll(&self.list_y)
                                    .child(self.pick_list(list_w - 16. - f32::from(g), window, cx)),
                            )
                            .children(bar),
                    ),
            )
            .child(div().relative().flex_1().min_w_0().min_h_0().child(m).child(self.boxed_detail(
                rw,
                f32::from(window.viewport_size().height) / f32::from(u(1.)),
                cx,
            )))
    }

    pub(super) fn pitch_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.mode != CalcMode::Pitch {
            return None;
        }
        self.compare.as_ref()?;
        let room = f32::from(window.viewport_size().width) - f32::from(u(super::STEPS_W));
        let list_w = if room < 1100. {
            372.
        } else if room < 1300. {
            500.
        } else {
            572.
        };
        let body = div().flex().flex_col().flex_1().min_h_0();
        let body = if self.rows.is_empty() {
            body
        } else {
            // 工程の表は 1 行の要約に畳む（板厚は下の一覧で直せる。ほかの欄を直すときに開く）
            let open = table_open(cx);
            let line = self.table_line(open, cx);
            let table = open.then(|| self.table_el(window, cx));
            body.child(line).children(table.map(|t| div().flex_none().child(t)))
        };
        let split = self.split(list_w, room, window, cx).border_t_1().border_color(rgb(pal::LINE));
        // 別のロットを引いている間は、前のロットの値と分かるように札を上に置き、値を薄くする（転写と同じ）
        let stale = self.stale_lot();
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(stale.as_ref().map(|no| super::stale_note(no, true)))
            .child(body.child(split).when(stale.is_some(), |d| d.opacity(super::STALE_OPACITY)));
        Some(body.into_any_element())
    }

    /// 工程の表の行 row が、いま比べている工程か。
    pub(super) fn row_picked(&self, row: &data::Row) -> bool {
        self.mode == CalcMode::Pitch && self.roll_sel() == Some(rolls::Sel::Group(key_of(row)))
    }

    /// 工程の表の候補の欄: 差の図と、合う本数。押すと、その工程のロールの表へ。
    pub(super) fn cands_cell(&self, cell: Stateful<Div>, w: f32, row: &data::Row, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = self.compare.clone() else { return cell.into_any_element() };
        let key = key_of(row);
        let Some(g) = c.groups.iter().find(|g| g.key == key) else { return cell.into_any_element() };
        let on = self.row_picked(row);
        let id = SharedString::from(format!("calcRollCell-{key}"));
        let name = g.best().map(|r| r.name.clone());
        let strip = rolls::strip(g, c.tolerance);
        let strip_w = (w / f32::from(u(1.)) - 230.).min(120.);
        cell.key_spot(id, Spot::default().on(on).follow())
            .cursor_pointer()
            .when(on, |d| d.bg(rgb(pal::ACCBG)))
            .hover(|s| s.bg(rgb(pal::ACCBG)))
            .gap(u(6.))
            .tooltip(tip({
                let hits: Vec<&str> = g.rolls.iter().filter(|r| r.hit).map(|r| r.name.as_str()).collect();
                let what = if hits.is_empty() { String::new() } else { format!("合うロール: {}\n", hits.join("／")) };
                format!("{what}押すと {} のロールマスタ {} 本と比べる", g.equipment, g.rolls.len())
            }))
            .on_click(cx.listener(move |me, _, _, cx| me.pick_roll_sel(rolls::Sel::Group(key.clone()), cx)))
            // 名前を先に入れ、余りに図（狭ければ図を省く。右の表に同じ図がある）
            .when(strip_w >= 36., |d| d.child(strip.flex_none().w(u(strip_w))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(u(fs::XS))
                    .text_color(rgb(pal::OK_INK))
                    .children(name),
            )
            .child(div().flex_none().child(rolls::verdict(g)))
            .into_any_element()
    }

    /// 工程の入力の要約（畳んだとき）。
    fn table_line(&self, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let done: Vec<_> = self.rows.iter().filter(|r| data::has_result(r)).collect();
        let t = |r: Option<&&data::Row>| r.map(|r| data::text(r.get("thickness"))).unwrap_or_default();
        div()
            .id("calcTableFold")
            .key_spot("calcTableFold", Spot::default())
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(10.))
            .py(u(5.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(pal::ACCBG)))
            .on_click(cx.listener(move |_, _, _, cx| {
                crate::prefs::set_pref(cx, TABLE, !open);
                cx.notify();
            }))
            .child(div().text_color(rgb(pal::SUB)).child(if open { "▾" } else { "▸" }))
            .child(div().font_weight(FontWeight::BOLD).child("工程の表"))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!(
                "{} 工程・板厚 {} → {} mm・{}",
                done.len(),
                t(done.first()),
                t(done.last()),
                if open { "押すと畳む" } else { "巻出・板幅・割り・総オフを見る、直すときに開く" }
            )))
            .into_any_element()
    }
}

/// 工程の表の行の、比較での鍵（`dt_core::rolls` の答えと同じ形）。
pub(super) fn key_of(row: &data::Row) -> String {
    format!("{}:{}", data::text(row.get("no")), data::text(row.get("equipment")).trim())
}
