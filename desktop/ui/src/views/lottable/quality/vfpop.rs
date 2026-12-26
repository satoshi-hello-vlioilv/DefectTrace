//! 値で絞る（LotScope の value-filter.js の面と、見出しの下の「値で絞る段」）。
//!
//! 面: 題（列名・「n を選んでいます」）→ ▲ 小さい順・▼ 大きい順 → 値を検索 → （すべて選択）と値のチェック（件数の帯）→
//! 条件で絞る（2 つまで「かつ」。字の比べ方は読み方の 1 行と、並んだ値のうち当たる数）→ 絞り込みを外す｜キャンセル｜OK

use super::super::vfilter::{Bit, Check};
use super::bar::{tbtn, tbtn_hover, tbtn_off, TEAL, TEAL_BG, TEAL_LINE};
use super::*;
use crate::keys::{KeySpot, Spot};
use crate::widgets::check_mark;

/// 値で絞る段の高さ
pub const FROW_H: f32 = 20.;
/// OK の琥珀
const OK_BG: u32 = 0xe8a33b;

impl LotTable {
    /// 値で絞る段の 1 つ（▾ をいつも出す。絞っている列は何で絞っているかの短い字を青緑で）
    pub(in crate::views::lottable) fn q_frow_cell(&self, c: &str, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let q = self.qs_ref();
        // 当てている物: この列の条件と、列で絞り込み（上の段）がこの列なら、それも
        let vs: Vec<_> =
            q.col_filters(c).iter().map(|f| f.v()).chain(q.adhoc_filter(&self.cols).filter(|f| f.column == c).map(|f| f.v())).collect();
        let on = !vs.is_empty();
        let txt = vfilter::col_text("", &vs).trim().to_string();
        let cc = c.to_string();
        div()
            .id(SharedString::from(format!("qf:{c}")))
            .flex()
            .flex_none()
            .items_center()
            .w(px(w))
            .h_full()
            .px(px(4.))
            .gap(px(2.))
            .bg(rgb(if on { TEAL_BG } else { 0xeef1f4 }))
            .border_b_1()
            .border_r_1()
            .border_color(rgb(if on { TEAL_LINE } else { pal::LINE }))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(TEAL_BG)))
            .tooltip(tip(format!(
                "{}押すと、値にチェックを入れて絞れます（Excel のフィルタ）。条件・並べ替えも",
                if on { format!("この列で絞り込んでいます: {txt}\n") } else { String::new() }
            )))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                let p = e.position();
                this.q_values_for(&cc, point(p.x - px(30.), p.y + px(12.)), cx)
            }))
            .child(
                div().flex_1().min_w_0().truncate().text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(TEAL)).child(if on {
                    txt
                } else {
                    String::new()
                }),
            )
            .child(div().flex_none().text_size(u(9.)).text_color(rgb(if on { TEAL } else { pal::SUB })).child("▾"))
            .into_any_element()
    }

    /// 値で絞るの面
    pub(super) fn q_values_pop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.table();
        let Some(s) = self.qs_ref().vf.as_ref() else { return div().into_any_element() };
        let (col, locked, truncated) = (s.column.clone(), s.locked.clone(), s.truncated);
        let view = s.vf.view();
        let conds = s.vf.conds.clone();
        let search_init = s.vf.search.clone();
        let mark = self.q_sort_mark(&col);
        let find = self.input("q:vfs", &search_init, "値を検索（* ? も）", window, cx);
        let cond_inputs: Vec<Entity<InputState>> = conds
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let ph = view.conds.as_ref().and_then(|v| v.rows.get(i)).map(|r| r.hint.clone()).unwrap_or_default();
                self.input(&format!("q:vfc{i}"), &c.value, &ph, window, cx)
            })
            .collect();
        // 題
        let head = div()
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child(t.label(&col).to_string()))
            .child(div().flex_none().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(view.state.clone()));
        // 並べ替え
        let sort_btn = |id: &'static str, label: &'static str, dir: &'static str, on: bool, cx: &mut Context<Self>| {
            let c = col.clone();
            tbtn(id, label)
                .flex_1()
                .justify_center()
                .bg(rgb(pal::SURFACE_2))
                .when(on, |d| d.bg(rgb(pal::ACCBG)).border_color(rgb(pal::ACC)).text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD))
                .tooltip(tip(if on {
                    "この向きで並べています（押すと並べ替えを外す）"
                } else {
                    "この列で並べ替えます"
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let s = if on { vec![] } else { vec![Sort { column: c.clone(), dir: dir.into() }] };
                    this.q_close_pop();
                    this.q_set_sorts(s, cx)
                }))
        };
        let asc_on = mark.is_some_and(|m| m.1 == 1 && m.2 == 1);
        let desc_on = mark.is_some_and(|m| m.1 == -1 && m.2 == 1);
        let sorts = div().flex().gap(u(8.)).child(sort_btn("qvAsc", "▲ 小さい順", "asc", asc_on, cx)).child(sort_btn(
            "qvDesc",
            "▼ 大きい順",
            "desc",
            desc_on,
            cx,
        ));
        // 値の一覧
        let mut list =
            div().id("qvList").flex().flex_col().max_h(u(300.)).overflow_y_scroll().rounded(u(6.)).border_1().border_color(rgb(pal::LINE));
        let all_on = match view.all {
            Check::On => Some(true),
            Check::Off => Some(false),
            Check::Mixed => None,
        };
        let next_all = view.all != Check::On;
        list = list.child(
            div()
                .id("qvAll")
                .key_spot("qvAll", Spot::default().first(true))
                .flex()
                .items_center()
                .gap(u(10.))
                .px(u(10.))
                .py(u(6.))
                .bg(rgb(pal::SURFACE_2))
                .border_b_1()
                .border_color(rgb(pal::LINE2))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(s) = this.qs_mut().vf.as_mut() {
                        s.vf.toggle_all(next_all);
                    }
                    cx.notify();
                }))
                .child(check_mark("qvAllBox", all_on))
                .child(div().font_weight(FontWeight::BOLD).child(view.all_label.clone())),
        );
        if view.wait {
            list = list.child(div().p(u(10.)).text_color(rgb(pal::SUB)).child("値を数えています…"));
        } else if !view.err.is_empty() {
            list = list.child(div().p(u(10.)).text_color(rgb(pal::NG)).child(view.err.clone()));
        } else if view.rows.is_empty() {
            list = list.child(div().p(u(10.)).text_color(rgb(pal::SUB)).child("当たる値がありません"));
        }
        for (i, r) in view.rows.iter().enumerate() {
            let (v, on) = (r.value.clone(), r.on);
            let bar = r.bar.unwrap_or(0.);
            list = list.child(
                div()
                    .id(("qvRow", i))
                    .key_spot(("qvRow", i), Spot::default())
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .px(u(10.))
                    .py(u(5.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(TEAL_BG)))
                    .when(r.zero, |d| d.opacity(0.55))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(s) = this.qs_mut().vf.as_mut() {
                            s.vf.toggle(&v, !on);
                        }
                        cx.notify();
                    }))
                    .child(check_mark(("qvBox", i), Some(r.on)))
                    .child(div().flex_1().min_w_0().truncate().when(r.blank, |d| d.text_color(rgb(pal::SUB))).child(r.label.clone()))
                    .child(div().flex_none().w(u(70.)).h(u(8.)).child(
                        div().h_full().w(gpui::relative(bar.max(0.04))).rounded(u(4.)).bg(rgb(if r.on { 0x9fd3cb } else { 0xd3e9e5 })),
                    ))
                    .child(
                        div()
                            .flex_none()
                            .w(u(52.))
                            .text_right()
                            .font_family(crate::theme::mono_font())
                            .text_size(u(fs::SM))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(pal::TXT))
                            .child(r.count.clone().unwrap_or_default()),
                    ),
            );
        }
        // 検索しているあいだの「いまの選びに足す」
        let add = view.add.map(|on| {
            crate::widgets::check_label("qvAdd", on, div().text_size(u(fs::SM)).child("いまの選びに足す")).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(s) = this.qs_mut().vf.as_mut() {
                        s.vf.add = !on;
                    }
                    cx.notify();
                },
            ))
        });
        // 条件で絞る
        let conds_el = view.conds.clone().map(|cv| {
            let mut d = div().flex().flex_col().gap(u(6.)).p(u(8.)).rounded(u(6.)).border_1().border_color(rgb(pal::LINE)).child(
                div()
                    .id("qvCtog")
                    .key_spot("qvCtog", Spot::default())
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(s) = this.qs_mut().vf.as_mut() {
                            s.vf.cond_toggle();
                        }
                        this.drop_inputs("q:vfc");
                        cx.notify();
                    }))
                    .child(div().text_size(u(10.)).text_color(rgb(pal::SUB)).child(if cv.open { "▾" } else { "▸" }))
                    .child(div().font_weight(FontWeight::BOLD).child("条件で絞る"))
                    .child(div().flex_1())
                    .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(cv.small.clone())),
            );
            if !cv.open {
                return d;
            }
            for (i, r) in cv.rows.iter().enumerate() {
                let k = format!("vfop{i}");
                let open = self.qs_ref().sel.as_deref() == Some(k.as_str());
                let kk = k.clone();
                let mut ops_list = vec![];
                let mut last = String::new();
                for (j, (op, l, g)) in cv.ops.iter().enumerate() {
                    if *g != last {
                        ops_list.push(
                            div()
                                .id(SharedString::from(format!("qvg:{i}:{j}")))
                                .key_spot(SharedString::from(format!("qvg:{i}:{j}")), Spot::default())
                                .px(u(8.))
                                .pt(u(6.))
                                .text_size(u(fs::XS))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(pal::SUB))
                                .child(g.clone()),
                        );
                        last = g.clone();
                    }
                    let op = op.clone();
                    ops_list.push(crate::widgets::select_opt(SharedString::from(format!("qvo:{i}:{j}")), l.clone(), op == r.op).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let q = this.qs_mut();
                            q.sel = None;
                            if let Some(s) = q.vf.as_mut() {
                                s.vf.cond_op(i, &op);
                            }
                            this.drop_inputs("q:vfc");
                            cx.notify();
                        }),
                    ));
                }
                let trigger = crate::widgets::select_box(SharedString::from(format!("qvop{i}")), r.op_label.clone(), 170., open)
                    .h(u(30.))
                    .rounded(u(6.))
                    .on_click(cx.listener(move |this, _, _, cx| this.q_toggle_sel(&kk, cx)));
                let opsel = div().relative().flex_none().child(trigger).when(open, |d| {
                    d.child(div().absolute().top(u(32.)).left_0().child(crate::widgets::select_list(
                        SharedString::from(format!("qvl{i}")),
                        200.,
                        ops_list,
                    )))
                });
                let value: AnyElement = if r.off {
                    div()
                        .flex_1()
                        .h(u(30.))
                        .px(u(8.))
                        .flex()
                        .items_center()
                        .rounded(u(6.))
                        .bg(rgb(pal::SURFACE_4))
                        .text_color(rgb(pal::FAINT))
                        .child("値は要りません")
                        .into_any_element()
                } else {
                    div().flex_1().min_w_0().child(crate::widgets::field(&cond_inputs[i], Input::new(&cond_inputs[i]))).into_any_element()
                };
                d = d.child(
                    div().flex().items_center().gap(u(6.)).child(opsel).child(value).child(
                        div()
                            .id(("qvCx", i))
                            .px(u(6.))
                            .text_color(rgb(pal::SUB))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(pal::DANGER)))
                            .tooltip(tip("この条件を消す"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(s) = this.qs_mut().vf.as_mut() {
                                    s.vf.cond_del(i);
                                }
                                this.drop_inputs("q:vfc");
                                cx.notify();
                            }))
                            .child("×"),
                    ),
                );
                if let Some(read) = &r.read {
                    d = d.child(read_line(read, r.hits.clone()));
                }
            }
            if let Some(a) = cv.add {
                d = d.child(
                    tbtn("qvCadd", a).h(u(28.)).self_start().border_dashed().text_color(rgb(TEAL)).border_color(rgb(TEAL_LINE)).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(s) = this.qs_mut().vf.as_mut() {
                                s.vf.cond_add();
                            }
                            cx.notify();
                        }),
                    ),
                );
            }
            d
        });
        let c2 = col.clone();
        let clear = if view.clear || !self.qs_ref().col_filters(&col).is_empty() {
            tbtn("qvClear", "絞り込みを外す")
                .tooltip(tip("この列の選び・条件を外します"))
                .on_click(cx.listener(move |this, _, _, cx| this.q_clear_column(&c2, cx)))
        } else {
            tbtn_off("qvClear", "絞り込みを外す")
        };
        let foot = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .pt(u(4.))
            .child(clear)
            .child(div().flex_1())
            .child(tbtn("qvCancel", "キャンセル").on_click(cx.listener(|this, _, _, cx| {
                this.q_close_pop();
                cx.notify();
            })))
            .child(
                tbtn_hover("qvOk", div().font_weight(FontWeight::BOLD).child("OK"), |s| s.bg(rgb(0xd28f27)))
                    .px(u(22.))
                    .bg(rgb(OK_BG))
                    .border_color(rgb(OK_BG))
                    .text_color(rgb(pal::PANE))
                    .on_click(cx.listener(|this, _, _, cx| this.q_apply_values(cx))),
            );
        div()
            .w(u(420.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .p(u(14.))
            .child(head)
            .when(!locked.is_empty(), |d| {
                d.child(
                    div()
                        .px(u(8.))
                        .py(u(4.))
                        .rounded(u(5.))
                        .bg(rgb(pal::PINBG))
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::AMBER_INK))
                        .child(format!("🔒 固定の条件（ここでは外せません）: {}", locked.join("、"))),
                )
            })
            .child(sorts)
            .child(crate::widgets::field(&find, Input::new(&find)))
            .children(add)
            .child(list)
            .when(truncated, |d| {
                d.child(
                    div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("頭の 1,000 個だけ並べています（上の欄で探すと絞れます）"),
                )
            })
            .children(conds_el)
            .child(foot)
            .into_any_element()
    }
}

/// 字の比べ方の読み方の 1 行（型の印・値の字・並んだ値のうち当たる数）
fn read_line(bits: &[Bit], hits: Option<String>) -> Div {
    let mut d = div().flex().flex_wrap().items_center().gap(u(2.)).px(u(8.)).py(u(4.)).rounded(u(5.)).bg(rgb(TEAL_BG)).text_size(u(fs::SM));
    for b in bits {
        d = d.child(match b {
            Bit::Text(t) => div().child(t.clone()),
            Bit::Bold(t) => div().font_weight(FontWeight::BOLD).child(t.clone()),
            Bit::Code(t) => div()
                .px(u(4.))
                .rounded(u(3.))
                .bg(rgb(pal::PANE))
                .font_family(crate::theme::mono_font())
                .font_weight(FontWeight::BOLD)
                .child(t.clone()),
        });
    }
    if let Some(h) = hits {
        d = d.child(div().flex_1()).child(div().text_color(rgb(TEAL)).font_weight(FontWeight::BOLD).child(h));
    }
    d
}
