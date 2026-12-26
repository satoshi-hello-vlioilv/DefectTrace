//! 表の上の帯（見方の切り替え・凡例・列表示・CSV 出力）と工程の表（入力できる欄はその場で直す。直すと少し待って計算し直す）。
//!
//! 列は中身に詰めて、横に送らずに全部見える（幅の決め方は fit.rs）。利用者が列を足して入り切らないときだけ、左の 2 列（No.・設備）と
//! 右の答えを止めて間を横に送る（LotScope の sticky の列と同じ見え方）。行の高さはどの列も同じ。

use super::data::{self, Col, Hc, Kind, MatchTone, Row};
use super::fit::{self, Fit};
use super::{CalcMode, CalcView};
use crate::keys::{KeySpot, Spot};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn, btn_link, check_label, dismiss, flag, float_below, seg, seg_btn, select_opt, tip, Tone};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, Context, Div, FontWeight, SharedString, Stateful, Window};
use serde_json::Value;

const ROW_H: f32 = 28.;
const HEAD_H: f32 = 42.;

fn hc_color(h: Hc) -> u32 {
    match h {
        Hc::Input => pal::H_INPUT,
        Hc::Xfer => pal::XFER,
        Hc::Pitch => pal::PITCH,
        Hc::Meta => pal::META,
    }
}

/// 列の幅に固定する（見出しと行が同じ幅なので列がそろう）。
fn sized<E: Styled>(d: E, w: f32) -> E {
    d.flex_none().w(px(w))
}

/// 凡例の 1 つ（色の四角と字。色だけで区別しない）。
fn swatch(bg: u32, line: u32, text: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(4.))
        .child(div().size(u(12.)).rounded(u(2.)).bg(rgb(bg)).border_1().border_color(rgb(line)))
        .child(text)
}

/// 欄を描く行（何行目・行の中身・計算の答え・発見設備の行か）。
#[derive(Clone, Copy)]
struct RowAt<'a> {
    ri: usize,
    row: &'a Row,
    p: Option<&'a Value>,
    found: bool,
    fit: &'a Fit,
}

impl CalcView {
    /// 表の上の帯: 見方の切り替え（転写・ピッチ）・凡例・列表示・CSV 出力。
    pub fn toolbar_el(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let tabs = CalcMode::ALL.iter().enumerate().fold(seg(), |s, (i, m)| {
            let me = me.clone();
            let m = *m;
            let b = seg_btn(SharedString::from(format!("calcMode-{}", m.key())), m.label(), self.mode == m).on_click(move |_, _, cx| {
                me.update(cx, |c, cx| {
                    c.set_mode(m, cx);
                    cx.notify();
                })
            });
            s.child(if i == 0 { b.border_l_0() } else { b })
        });
        let legend = div()
            .flex()
            .items_center()
            .gap(u(10.))
            .text_size(u(fs::SM))
            .text_color(rgb(pal::SUB))
            .child(swatch(pal::EDIT_BG, pal::EDIT_LINE, "入力可"))
            .child(swatch(pal::RO_BG, pal::LINE, "自動計算"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(div().w(u(4.)).h(u(14.)).bg(rgb(pal::FOUND)))
                    .child(flag("発見", Tone::Alert))
                    .child("発見設備"),
            );
        let (m1, m2, m3) = (me.clone(), me.clone(), me.clone());
        let col_btn = btn("calcColBtn", if self.col_menu { "列表示 ▴" } else { "列表示 ▾" })
            .tooltip(tip("表に出す列を選ぶ（見方ごとに覚えます）"))
            .on_click(move |_, _, cx| {
                m1.update(cx, |c, cx| {
                    c.col_menu = !c.col_menu;
                    cx.notify();
                })
            });
        let mut col = div().relative().flex_none().child(col_btn);
        if self.col_menu {
            col = col
                .child(dismiss(window, move |_, cx| {
                    m2.update(cx, |c, cx| {
                        c.col_menu = false;
                        cx.notify();
                    })
                }))
                .child(float_below(true, self.col_menu_el(cx)));
        }
        let csv = btn("calcCsv", "CSV 出力").tooltip(tip("表に出している列を CSV で保存します"));
        let csv = if self.rows.is_empty() {
            csv.text_color(rgb(pal::FAINT)).cursor_default()
        } else {
            csv.on_click(move |_, w, cx| m3.update(cx, |c, cx| c.save_csv(w, cx)))
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(u(12.))
            .gap_y(u(6.))
            .px(u(10.))
            .py(u(6.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(tabs)
            .child(div().flex_1())
            .child(legend)
            .child(col)
            .child(csv)
            .into_any_element()
    }

    /// 列表示のメニュー（まとまりごとのチェック・既定に戻す）。
    fn col_menu_el(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let me = cx.entity();
        let ov = self.overrides();
        // 2 段組み: 左は作業実績入力、右はそのほか（低い窓でも送らずに全部見える）
        let mut cols2 = [div().flex().flex_col().flex_1().min_w_0(), div().flex().flex_col().flex_1().min_w_0()];
        for (gi, g) in data::groups(self.mode).into_iter().enumerate() {
            let keys: Vec<&'static str> = g.keys.iter().copied().filter(|k| !data::FIXED.contains(k)).collect();
            if keys.is_empty() {
                continue;
            }
            let side = usize::from(gi > 1);
            let mut list = std::mem::replace(&mut cols2[side], div());
            list = list.child(
                div().mt(u(6.)).mb(u(2.)).text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child(g.label),
            );
            for k in keys {
                let Some(c) = data::col(k) else { continue };
                let on = data::visible(self.mode, k, &ov);
                let me = me.clone();
                let name = if c.unit.is_empty() { c.name.to_string() } else { format!("{}（{}）", c.name, c.unit) };
                list = list.child(
                    check_label(SharedString::from(format!("calcCol-{k}")), on, name)
                        .py(u(2.))
                        .on_click(move |_, _, cx| me.update(cx, |c, cx| c.toggle_col(k, cx))),
                );
            }
            cols2[side] = list;
        }
        let [c0, c1] = cols2;
        let list = div().flex().gap(u(16.)).child(c0).child(c1);
        let me2 = cx.entity();
        div()
            .id("calcColMenu")
            .occlude()
            .mt(px(2.))
            .w(u(420.))
            .max_h(u(520.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(u(10.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .shadow_lg()
            .text_size(u(fs::SM))
            .child(div().font_weight(FontWeight::BOLD).child(format!("「{}」で出す列", self.mode.label())))
            .child(list)
            .child(
                div()
                    .mt(u(8.))
                    .pt(u(6.))
                    .border_t_1()
                    .border_color(rgb(pal::LINE2))
                    .child(btn_link("calcColReset", "既定に戻す").on_click(move |_, _, cx| me2.update(cx, |c, cx| c.reset_cols(cx)))),
            )
    }

    /// 見出しの 1 つ。
    fn head_cell(&self, c: &Col, gstart: bool, fit: &Fit) -> Div {
        let (name, unit) = fit::head_text(c, &fit.step);
        sized(div(), fit.w(c.key))
            .flex()
            .flex_col()
            .justify_end()
            .items_center()
            .h(px(HEAD_H))
            .pb(u(4.))
            .bg(rgb(pal::SURFACE_2))
            .border_t_3()
            .border_color(rgb(hc_color(c.hc)))
            .when(gstart, |d| d.border_l_1())
            .child(
                div()
                    .text_size(u(fs::SM))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(pal::TXT))
                    .whitespace_nowrap()
                    .line_height(u(16.))
                    .child(name),
            )
            .child(
                div().text_size(u(fs::XS)).text_color(rgb(pal::FAINT)).whitespace_nowrap().line_height(u(14.)).child(if unit.is_empty() {
                    " ".into()
                } else {
                    unit
                }),
            )
    }

    /// 行の 1 つの欄。
    /// 直せる欄 1 つ（表の外で、同じ欄を同じ動きで置く。今は比較の一覧の板厚）。
    pub(super) fn edit_cell(&self, ri: usize, c: &'static Col, fit: &Fit, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(ri) else { return div().into_any_element() };
        self.body_cell(RowAt { ri, row, p: None, found: false, fit }, c, false, window, cx)
    }

    fn body_cell(&self, at: RowAt, c: &'static Col, gstart: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let RowAt { ri, row, p, found, fit } = at;
        let (width, pad, mark) = (fit.w(c.key), fit.step.pad, fit.step.auto_mark);
        let id = SharedString::from(format!("calcCell-{ri}-{}", c.key));
        let base = sized(div().id(id), width)
            .flex()
            .items_center()
            .h(px(ROW_H))
            .px(u(pad))
            .border_b_1()
            .border_color(rgb(pal::LINE2))
            .text_size(u(fs::SM))
            .when(gstart, |d| d.border_l_1());
        let matched = p.is_some_and(|p| p["transfer_match"] == true) && self.mode == CalcMode::Transfer;
        let ro_bg = if found {
            pal::FOUND_BG
        } else if matched {
            pal::MATCH_BG
        } else {
            pal::RO_BG
        };
        let me = cx.entity();
        match c.kind {
            Kind::No => base
                .bg(rgb(pal::PANE))
                .justify_center()
                .relative()
                .font_family(mono_font())
                .text_color(rgb(if found {
                    pal::FOUND
                } else if matched {
                    pal::OK_INK
                } else {
                    pal::FAINT
                }))
                .when(found || matched, |d| {
                    d.font_weight(FontWeight::BOLD).child(div().absolute().left_0().top_0().bottom_0().w(u(4.)).bg(rgb(if found {
                        pal::FOUND
                    } else {
                        pal::OK
                    })))
                })
                .child(data::text(row.get("no")))
                .into_any_element(),
            Kind::Text | Kind::Num => {
                let editing = self.editing == Some((ri, c.key));
                if editing {
                    let bad = self.edit_err.clone();
                    return base
                        .bg(rgb(pal::PANE))
                        .px(u(1.))
                        .border_1()
                        .border_color(rgb(if bad.is_some() { pal::DANGER } else { pal::EDIT_FOCUS }))
                        .when_some(bad, |d, e| d.tooltip(tip(e)))
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .child(crate::keys::typing(&self.editor))
                                .child(gpui_component::input::Input::new(&self.editor).appearance(false).px(px(2.)).h(px(ROW_H - 4.))),
                        )
                        .into_any_element();
                }
                let auto = data::auto_col(c.key).and_then(|a| data::auto_value(a, row, p).map(|v| (a, v)));
                let (text, is_auto) = match &auto {
                    Some((a, v)) => (data::auto_text(a, v), true),
                    None => (data::text(row.get(c.key)), false),
                };
                let tipx = match &auto {
                    Some((a, v)) => {
                        format!("{} {}{}。手で入れるとその値を使います（消すと自動に戻ります）", a.why, data::auto_text(a, v), a.unit)
                    }
                    None => "押すと直せます（直すと計算し直します）".into(),
                };
                let num = c.kind == Kind::Num;
                let planned = c.key == "equipment" && fit::row_tag(row, None).is_some();
                let key = c.key;
                let spot = Spot::default().first(ri == 0 && key == "equipment");
                base.key_spot(SharedString::from(format!("calcCell-{ri}-{}", c.key)), spot)
                    .bg(rgb(pal::EDIT_BG))
                    .cursor_text()
                    .hover(|s| s.border_color(rgb(pal::EDIT_LINE)))
                    .when(num, |d| d.justify_end().font_family(mono_font()))
                    .gap(u(fit::GAP))
                    .tooltip(tip(tipx))
                    .on_click(move |_, w, cx| me.update(cx, |c, cx| c.start_edit(ri, key, w, cx)))
                    .when(is_auto, |d| {
                        d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::XFER)).font_weight(FontWeight::BOLD).child(mark))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .when(is_auto, |d| d.italic().text_color(rgb(pal::XFER)))
                            .when(c.key == "equipment", |d| {
                                d.font_weight(FontWeight::BOLD).text_color(rgb(if found {
                                    pal::FOUND
                                } else if matched {
                                    pal::OK_INK
                                } else {
                                    pal::TXT
                                }))
                            })
                            .child(text),
                    )
                    .when(c.key == "equipment" && found, |d| d.child(div().flex_1()).child(flag("発見", Tone::Alert)))
                    .when(planned, |d| d.child(div().flex_1()).child(flag("未実績", Tone::Plain)))
                    .into_any_element()
            }
            Kind::Select(opts, blank_label) => {
                let auto = data::auto_col(c.key).and_then(|a| data::auto_value(a, row, p).map(|v| (a, v)));
                let cur = data::text(row.get(c.key));
                let open = self.menu == Some((ri, c.key));
                let key = c.key;
                let shown: Div = match &auto {
                    Some((a, v)) => div()
                        .flex()
                        .gap(u(3.))
                        .child(div().text_size(u(fs::XS)).text_color(rgb(pal::XFER)).font_weight(FontWeight::BOLD).child(mark))
                        .child(div().italic().text_color(rgb(pal::XFER)).child(data::auto_text(a, v))),
                    None => div().child(if cur.is_empty() { blank_label.to_string() } else { cur.clone() }),
                };
                let m1 = me.clone();
                let trigger = base
                    .key_spot(SharedString::from(format!("calcCell-{ri}-{}", c.key)), Spot::default())
                    .bg(rgb(pal::EDIT_BG))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(pal::EDIT_LINE)))
                    .tooltip(tip(match &auto {
                        Some((a, v)) => {
                            format!("{} {}。選ぶとその値を使います（「{blank_label}」で自動に戻ります）", a.why, data::auto_text(a, v))
                        }
                        None => "押すと選べます".into(),
                    }))
                    .on_click(move |_, _, cx| {
                        m1.update(cx, |c, cx| {
                            c.menu = if c.menu == Some((ri, key)) { None } else { Some((ri, key)) };
                            c.editing = None;
                            cx.notify();
                        })
                    })
                    .child(shown)
                    .child(div().flex_1())
                    .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("▾"));
                if !open {
                    return trigger.into_any_element();
                }
                let o: Vec<_> = opts
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let me = me.clone();
                        let v: &'static str = v;
                        select_opt(
                            SharedString::from(format!("calcOpt-{ri}-{key}-{i}")),
                            if v.is_empty() { blank_label } else { v },
                            cur == v,
                        )
                        .on_click(move |_, _, cx| me.update(cx, |c, cx| c.pick_value(ri, key, v, cx)))
                    })
                    .collect();
                let m2 = me.clone();
                let field = crate::widgets::select_field(
                    window,
                    trigger,
                    true,
                    SharedString::from(format!("calcOptList-{ri}-{key}")),
                    width.max(56.),
                    o,
                    move |_, cx| {
                        m2.update(cx, |c, cx| {
                            c.menu = None;
                            cx.notify();
                        })
                    },
                );
                sized(field, width).into_any_element()
            }
            Kind::ReadOnly => {
                let full = data::text(row.get(c.key));
                let shown = fit::date_text(&full, fit.step.date);
                let why = "LotDsp から取り込んだ値（直しません）";
                let why = if shown == full { why.to_string() } else { format!("{full}\n{why}") };
                base.bg(rgb(ro_bg))
                    .px(u(pad + fit::DATE_PAD))
                    .text_color(rgb(pal::RO_INK))
                    .font_family(mono_font())
                    .tooltip(tip(why))
                    .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(shown))
                    .into_any_element()
            }
            Kind::Calc(_) | Kind::HeadTail | Kind::Match | Kind::Cands => {
                let cell = base.bg(rgb(ro_bg)).text_color(rgb(pal::RO_INK));
                let Some(p) = p else { return cell.into_any_element() };
                match c.kind {
                    Kind::Match => match data::match_of(p) {
                        Some((t, tone)) => cell
                            .justify_center()
                            .child(flag(
                                t,
                                match tone {
                                    MatchTone::Ok => Tone::Ok,
                                    MatchTone::Found => Tone::Alert,
                                    MatchTone::No | MatchTone::Na => Tone::Plain,
                                },
                            ))
                            .into_any_element(),
                        None => cell.into_any_element(),
                    },
                    Kind::HeadTail => {
                        let t = data::head_tail(p.get(c.key));
                        cell.justify_center()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(if t == "頭" { pal::H_INPUT } else { pal::PITCH }))
                            .child(t)
                            .into_any_element()
                    }
                    Kind::Cands if self.mode == CalcMode::Pitch && self.compare.is_some() => {
                        self.cands_cell(cell, width - pad * 2., row, cx)
                    }
                    Kind::Cands => {
                        let cs = data::cand_texts(p);
                        if cs.is_empty() {
                            return cell.text_color(rgb(pal::SUB)).child("該当なし").into_any_element();
                        }
                        let all = cs.join(" ／ ");
                        let more = cs.len().saturating_sub(1);
                        cell.gap(u(fit::CHIP_GAP))
                            .overflow_hidden()
                            .tooltip(tip(format!("候補ロール {} 本: {all}", cs.len())))
                            .child(
                                div()
                                    .min_w_0()
                                    .px(u(5.))
                                    .rounded(u(8.))
                                    .bg(rgb(pal::OK_SOFT))
                                    .border_1()
                                    .border_color(rgb(pal::PITCH))
                                    .text_color(rgb(pal::OK_INK))
                                    .text_size(u(fs::XS))
                                    .line_height(u(16.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(cs[0].clone()),
                            )
                            .when(more > 0, |d| {
                                d.child(
                                    div().flex_none().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(fit::more_text(more, &fit.step)),
                                )
                            })
                            .into_any_element()
                    }
                    _ => {
                        let strong = matched && matches!(c.key, "transfer_distance_m" | "agreement_percent");
                        cell.justify_end()
                            .font_family(mono_font())
                            .when(strong, |d| d.font_weight(FontWeight::BOLD).text_color(rgb(pal::OK_INK)))
                            .when(matches!(c.kind, Kind::Calc(None)), |d| d.justify_center().font_family(crate::theme::ui_font()))
                            .child(data::calc_text(c, p))
                            .into_any_element()
                    }
                }
            }
        }
    }

    /// 工程の表（取り込む前は案内）。
    pub fn table_el(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        if self.rows.is_empty() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(u(10.))
                .p(u(40.))
                .text_color(rgb(pal::SUB))
                .child(div().text_size(u(fs::LG)).child("工程はまだありません"))
                .child("左上の欄にロット番号を入れて「検索」を押すと、LotDsp から工程を取り込んで計算します。")
                .child(btn_link("calcManual", "手で工程を入れる（空の行を 10 行作る）").on_click(move |_, _, cx| {
                    me.update(cx, |c, cx| {
                        for _ in 0..10 {
                            c.add_row(cx);
                        }
                    })
                }))
                .into_any_element();
        }
        let ov = self.overrides();
        let cols = data::visible_cols(self.mode, &ov);
        // 左に止める列（No.・設備）・右に止める列（答え: 転写距離・一致率・判定／候補ロール）・その間（横に送る）
        let right_keys = data::pinned_right(self.mode);
        let fixed: Vec<&'static Col> = cols.iter().copied().filter(|c| data::FIXED.contains(&c.key)).collect();
        let right: Vec<&'static Col> = cols.iter().copied().filter(|c| right_keys.contains(&c.key)).collect();
        let rest: Vec<&'static Col> =
            cols.iter().copied().filter(|c| !data::FIXED.contains(&c.key) && !right_keys.contains(&c.key)).collect();
        let found_no = self.found.as_deref().and_then(data::found_no);
        let mode = self.mode;
        let gstart = |i: usize, list: &[&Col]| i > 0 && data::group_of(mode, list[i].key) != data::group_of(mode, list[i - 1].key);
        // 欄の幅（まだ測っていない 1 こま目は、窓の幅から左の欄を引いた幅とみる）。境の線（左 1px・右 2px）を除いて列に配る
        let room = if self.tbl_w.get() > 0. { self.tbl_w.get() } else { f32::from(window.viewport_size().width) - super::STEPS_W };
        let fit = self.fit(&cols, found_no, room - 3., window);
        let rest_w = fit.sum(&rest);
        let block = |me: &Self, list: &[&'static Col]| {
            div().flex().w_full().children(list.iter().enumerate().map(|(i, c)| me.head_cell(c, gstart(i, list), &fit)))
        };
        let mut fixed_col = div().flex().flex_col().flex_none().border_r_1().border_color(rgb(pal::LINE)).child(block(self, &fixed));
        let mut rest_col = div().flex().flex_col().w(px(rest_w)).child(block(self, &rest));
        let mut right_col = (!right.is_empty())
            .then(|| div().flex().flex_col().flex_none().border_l_2().border_color(rgb(pal::LINE)).child(block(self, &right)));
        let rows = self.rows.clone();
        let mut over: Option<Div> = None;
        for (ri, row) in rows.iter().enumerate() {
            let p = self.result_of(row);
            let found = fit::row_tag(row, found_no) == Some("発見");
            let line = |list: &[&'static Col], me: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                let mut r = div().flex().w_full();
                for (i, c) in list.iter().enumerate() {
                    r = r.child(me.body_cell(RowAt { ri, row, p: p.as_ref(), found, fit: &fit }, c, gstart(i, list), window, cx));
                }
                r
            };
            fixed_col = fixed_col.child(line(&fixed, self, window, cx));
            rest_col = rest_col.child(line(&rest, self, window, cx));
            if let Some(rc) = right_col.take() {
                right_col = Some(rc.child(line(&right, self, window, cx)));
            }
            // 選んだ工程（下・右のロール表が比べている行）
            if self.row_picked(row) {
                over = Some(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(HEAD_H + ROW_H * ri as f32 - 1.))
                        .h(px(ROW_H + 1.))
                        .border_2()
                        .border_color(rgb(pal::ACC)),
                );
            }
        }
        let add = btn_link("calcAddRow", "＋ 行を足す")
            .text_size(u(fs::SM))
            .tooltip(tip("手で工程を足します（設備名と板厚を入れると計算に入ります）"))
            .on_click(move |_, _, cx| me.update(cx, |c, cx| c.add_row(cx)));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .child(crate::widgets::measure(self.tbl_w.clone(), true, cx.entity_id()))
                    .child(fixed_col)
                    .child(if fit.over {
                        // 入り切らないとき: 間の列を横に送る（棒は止まっていても出す。右に列が隠れていると分かるように）
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id("calcTblX")
                                    .w_full()
                                    .pb(px(crate::widgets::BAR_GUTTER))
                                    .overflow_x_scroll()
                                    .track_scroll(&self.tbl_x)
                                    .child(rest_col),
                            )
                            .child(crate::widgets::hbar(&self.tbl_x))
                    } else {
                        div().flex_none().child(rest_col)
                    })
                    .children(right_col)
                    .children(over),
            )
            .child(
                div().flex().items_center().gap(u(12.)).px(u(8.)).py(u(4.)).child(add).children(
                    self.edit_err
                        .clone()
                        .map(|e| div().text_size(u(fs::SM)).text_color(rgb(pal::DANGER)).child(format!("⚠ {e}（数で入れてください）"))),
                ),
            )
            .into_any_element()
    }
}
