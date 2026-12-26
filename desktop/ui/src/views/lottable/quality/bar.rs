//! 品質異常の帯（LotScope の lotlist.js の buildBar・renderBar と同じ並びと言葉）。
//!
//! 1 段目: 一覧を検索・プリセット ▾・条件 n ▾・列で絞り込む・（条件を検索して足す）…・表示列・Excel に出力
//! 2 段目（開いたときだけ）: 列で絞り込む（列・比べ方・値・条件に残す・解除・様子・✕）か、条件を作る（列・比べ方・値・適用・登録）
//! 件数の行: 全 n件・表・元データ・ロット番号の案内・効いている並べ替え

use super::super::vfilter::{self, is_text_op, no_value_op, op_group, op_label, rel_unit};
use super::*;
use crate::keys::{KeySpot, Spot};
use crate::widgets::{checkbox, select_box, select_list, select_opt, Tone};
use gpui::{canvas, ElementId, Focusable as _, StyleRefinement};

pub(super) use super::{TEAL, TEAL_BG, TEAL_LINE};
/// 帯の地
const BAR_BG: u32 = 0xf3f7f6;
/// Excel の緑・登録の琥珀・適用の紺
const XL: u32 = 0x1f7a45;
const REGISTER: u32 = 0xb7791f;
const APPLY: u32 = 0x2f5d8a;
/// 帯のボタンの高さ
const H: f32 = 30.;

/// 帯のボタン（白地・灰の線・角の丸い。LotScope の .filter-search-row button）
pub(super) fn tbtn(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    tbtn_hover(id, label, |s| s.border_color(rgb(TEAL)).bg(rgb(0xf7fbfa)))
}

/// 帯のボタンで、指を載せたときの見え方だけを替える物（適用・OK・× など）
pub(super) fn tbtn_hover(
    id: impl Into<ElementId>,
    label: impl IntoElement,
    hover: impl FnOnce(StyleRefinement) -> StyleRefinement,
) -> Stateful<Div> {
    tbtn_base(id, label).cursor_pointer().hover(hover)
}

/// 押せない帯のボタン（灰の字。押せない訳は tooltip で言う）
pub(super) fn tbtn_off(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    tbtn_base(id, label).text_color(rgb(pal::FAINT)).bg(rgb(pal::SURFACE_4))
}

/// 帯のボタンの形だけ（押せる・押せないで共通）
fn tbtn_base(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(u(5.))
        .h(u(H))
        .px(u(12.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(6.))
        .bg(rgb(pal::PANE))
        .text_color(rgb(pal::TXT))
        .text_size(u(fs::MD))
        .whitespace_nowrap()
        .child(label)
}

pub(super) fn caret() -> Div {
    div().flex_none().text_size(u(10.)).text_color(rgb(pal::SUB)).child("▾")
}

fn sub(s: impl Into<SharedString>) -> Div {
    div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(s.into())
}

/// 条件の中身を字の太さで分ける（列・値〈斜体でなく濃い字〉・比べ方〈青緑の太字〉。LotScope の fb-cond-text）
pub(super) fn cond_text(f: &Filt) -> Div {
    let b = |s: String| div().flex_none().font_weight(FontWeight::BOLD).text_color(rgb(TEAL)).child(s);
    let e = |s: String| div().flex_none().text_color(rgb(pal::TXT)).child(s);
    let v = f.v();
    let mut d = div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap(u(4.))
        .min_w_0()
        .child(div().flex_none().text_color(rgb(pal::SUB)).child(f.column.clone()));
    d = if rel_unit(&f.op).is_some() {
        let today = if f.op == "within_days" && f.value == "0" { "（今日）" } else { "" };
        d.child(b(format!("{}{}以内{today}", f.value, rel_unit(&f.op).unwrap_or("")))).child(sub("今日から"))
    } else if f.op == "in" {
        d.child(b("＝".into())).child(e(vfilter::in_text(&v)))
    } else if is_text_op(&f.op) {
        d.child(e(format!("「{}」", f.value))).child(b(op_label(&f.op)))
    } else if no_value_op(&f.op) {
        d.child(b(op_label(&f.op)))
    } else {
        let short = match f.op.as_str() {
            "gt" => ">",
            "gte" => ">=",
            "lt" => "<",
            "lte" => "<=",
            "date_range" => "の期間",
            _ => "",
        };
        d.child(b(short.into())).child(e(f.value.clone()))
    };
    d
}

/// 札（「🔒 固定」「一時」）
fn badge(text: &str, lock: bool) -> Div {
    div()
        .flex_none()
        .px(u(6.))
        .rounded(u(9.))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .when(lock, |d| d.bg(rgb(pal::AMBER_SOFT)).text_color(rgb(pal::AMBER_INK)))
        .when(!lock, |d| d.bg(rgb(pal::PLAIN_SOFT)).text_color(rgb(pal::PLAIN_INK)))
        .child(text.to_string())
}

/// 小窓の中の項目（題と小さな説明。LotScope の fb-cond-acts の button）
fn act_item(id: impl Into<ElementId>, title: impl Into<SharedString>, note: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .when(on, |d| d.key_spot(id, Spot::default()))
        .flex()
        .flex_col()
        .px(u(12.))
        .py(u(6.))
        .rounded(u(5.))
        .when(on, |d| d.cursor_pointer().hover(|s| s.bg(rgb(TEAL_BG))))
        .child(div().font_weight(FontWeight::BOLD).text_color(rgb(if on { pal::TXT } else { pal::FAINT })).child(title.into()))
        .child(sub(note))
}

impl LotTable {
    // ================================================================ 選ぶ欄（列・比べ方・表・値の候補）

    /// 選ぶ欄（鍵 k・今の字・幅・並び〈値・字・段の見出し〉・選んだときの動き）
    #[allow(clippy::too_many_arguments)]
    pub(super) fn q_select(
        &self,
        k: &str,
        label: String,
        w: f32,
        opts: Vec<(String, String, String)>,
        cur: &str,
        pick: fn(&mut LotTable, &str, &mut Context<LotTable>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.qs_ref().sel.as_deref() == Some(k);
        let kk = k.to_string();
        let trigger = select_box(SharedString::from(format!("qs:{k}")), label, w, open)
            .h(u(H))
            .rounded(u(6.))
            .text_size(u(fs::MD))
            .on_click(cx.listener(move |this, _, _, cx| this.q_toggle_sel(&kk, cx)));
        let d = div().relative().flex_none().child(trigger);
        if !open {
            return d;
        }
        let mut items: Vec<Stateful<Div>> = vec![];
        let mut last = String::new();
        for (i, (v, l, g)) in opts.into_iter().enumerate() {
            if !g.is_empty() && g != last {
                items.push(
                    div()
                        .id(SharedString::from(format!("qsg:{k}:{i}")))
                        .key_spot(SharedString::from(format!("qsg:{k}:{i}")), Spot::default())
                        .px(u(8.))
                        .pt(u(6.))
                        .pb(u(2.))
                        .text_size(u(fs::XS))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(pal::SUB))
                        .child(g.clone()),
                );
                last = g;
            }
            let on = v == cur;
            items.push(select_opt(SharedString::from(format!("qso:{k}:{i}")), l, on).text_size(u(fs::MD)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.qs_mut().sel = None;
                    pick(this, &v, cx);
                    cx.notify();
                },
            )));
        }
        let me = cx.entity().downgrade();
        d.child(crate::widgets::dismiss(window, move |_, cx| {
            let _ = me.update(cx, |t, cx| {
                if let Some(q) = t.qs.as_mut() {
                    q.sel = None;
                }
                cx.notify();
            });
        }))
        .child(crate::widgets::float_below(false, select_list(SharedString::from(format!("qsl:{k}")), w, items)))
    }

    /// 列の選び（表示名。計算列は ƒ・日付の列は 📅）
    pub(super) fn q_col_opts(&mut self) -> Vec<(String, String, String)> {
        let t = self.table();
        let q = self.qs_ref();
        t.ordered(&t.all_columns(), &self.lot_col)
            .into_iter()
            .map(|c| {
                let mark = if q.is_date(&c) {
                    "　📅"
                } else if t.is_computed(&c) {
                    "　ƒ"
                } else {
                    ""
                };
                (c.clone(), format!("{}{mark}", t.label(&c)), String::new())
            })
            .collect()
    }

    /// 比べ方の選び（段に分ける。今日から数える物は日付の列だけ）
    pub(super) fn q_op_opts(&self, col: &str) -> Vec<(String, String, String)> {
        let date = self.qs_ref().is_date(col);
        vfilter::OPS
            .iter()
            .filter(|o| rel_unit(o.0).is_none() || date)
            .map(|o| (o.0.to_string(), o.1.to_string(), op_group(o.2).to_string()))
            .collect()
    }

    /// 値の欄（× で消す・▾ で候補）。k: 入力の鍵（bval・aval）
    #[allow(clippy::too_many_arguments)]
    fn q_value_box(
        &mut self,
        k: &str,
        col: &str,
        op: &str,
        init: &str,
        ph: &str,
        off: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if off {
            return div()
                .flex()
                .flex_1()
                .min_w(u(160.))
                .h(u(H))
                .px(u(10.))
                .items_center()
                .rounded(u(6.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .bg(rgb(pal::SURFACE_4))
                .text_color(rgb(pal::FAINT))
                .child(ph.to_string());
        }
        let e = self.input(&format!("q:{k}"), init, ph, window, cx);
        let sugg = self.qs_ref().suggestions(col, op);
        let open = self.qs_ref().sel.as_deref() == Some(k);
        let kk = k.to_string();
        let kx = k.to_string();
        let has = !init.is_empty();
        let mut d = div()
            .relative()
            .flex()
            .flex_1()
            .min_w(u(160.))
            .h(u(H))
            .pl(u(2.))
            .pr(u(4.))
            .items_center()
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::PANE))
            .child(div().flex_1().min_w_0().child(crate::widgets::field(&e, Input::new(&e).appearance(false))))
            .when(has, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("qx:{k}")))
                        .flex_none()
                        .px(u(6.))
                        .text_color(rgb(pal::ACC))
                        .cursor_pointer()
                        .tooltip(tip("入力を消す"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if kx == "aval" {
                                this.q_clear_adhoc(cx);
                            } else {
                                if let Some(b) = this.qs_mut().build.as_mut() {
                                    b.value.clear();
                                }
                                this.drop_inputs("q:bval");
                                cx.notify();
                            }
                        }))
                        .child("×"),
                )
            });
        if !sugg.is_empty() {
            d = d.child(
                div()
                    .id(SharedString::from(format!("qv:{k}")))
                    .flex_none()
                    .px(u(6.))
                    .text_color(rgb(pal::ACC))
                    .cursor_pointer()
                    .tooltip(tip("値の候補から選ぶ（読み込んだ行の値）"))
                    .on_click(cx.listener(move |this, _, _, cx| this.q_toggle_sel(&kk, cx)))
                    .child("▾"),
            );
        }
        if open {
            let items: Vec<Stateful<Div>> = sugg
                .into_iter()
                .enumerate()
                .map(|(i, (v, l))| {
                    let kk = k.to_string();
                    select_opt(SharedString::from(format!("qvo:{k}:{i}")), l, false).on_click(cx.listener(move |this, _, _, cx| {
                        this.qs_mut().sel = None;
                        this.drop_inputs(&format!("q:{kk}"));
                        if kk == "aval" {
                            this.qs_mut().adhoc.value = v.clone();
                            this.q_apply_adhoc(true, cx);
                        } else if let Some(b) = this.qs_mut().build.as_mut() {
                            b.value = v.clone();
                        }
                        cx.notify();
                    }))
                })
                .collect();
            let me = cx.entity().downgrade();
            d = d
                .child(crate::widgets::dismiss(window, move |_, cx| {
                    let _ = me.update(cx, |t, cx| {
                        if let Some(q) = t.qs.as_mut() {
                            q.sel = None;
                        }
                        cx.notify();
                    });
                }))
                .child(div().absolute().top(u(H)).left_0().child(select_list(SharedString::from(format!("qvl:{k}")), 220., items)));
        }
        d
    }

    // ================================================================ 1 段目

    fn q_search_box(&self, w: &Window, cx: &App) -> Div {
        let typing = self.search.focus_handle(cx).is_focused(w);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .w(u(300.))
            .h(u(H))
            .pl(u(8.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(if typing { pal::ACC } else { pal::EDIT_LINE }))
            .bg(rgb(pal::PANE))
            .child(div().flex_none().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child("🔍"))
            .child(div().flex_1().min_w_0().child(crate::widgets::field(&self.search, Input::new(&self.search).appearance(false))))
    }

    fn q_preset_btn(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let st = self.qs_ref().preset_state();
        let (border, bg) = if st.total > 0 && st.off == 0 {
            (TEAL, TEAL_BG)
        } else if st.total > 0 {
            (pal::AMBER, pal::AMBER_SOFT)
        } else {
            (pal::LINE, pal::PANE)
        };
        let tipx = if st.empty {
            "プリセット（登録した条件の組み合わせ）と保存した見方はまだありません。\n押して「いまの条件と並べ替えを名前を付けて保存…」で保存できます。".to_string()
        } else if st.total > 0 {
            format!(
                "プリセット「{}」（条件{}件{}）\n押すと別のプリセットへ切り替えます。",
                st.name,
                st.total,
                if st.off > 0 { format!("／うち{}件は外しています", st.off) } else { String::new() }
            )
        } else {
            "プリセットを当てていません。押すと切り替えられます。".into()
        };
        tbtn("qPreset", div().text_color(rgb(pal::SUB)).child("プリセット"))
            .child(anchor(&self.qs_ref().anchors, "qPreset"))
            .border_color(rgb(border))
            .bg(rgb(bg))
            .child(div().font_weight(FontWeight::BOLD).child(st.name))
            .when(!st.note.is_empty(), |d| d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::AMBER_INK)).child(st.note)))
            .child(caret())
            .tooltip(tip(tipx))
            .on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.q_open(Pop::Preset, below(e), cx)))
    }

    /// 効いている条件の数（固定・列で絞り込むを含む）
    fn q_cond_count(&self) -> usize {
        let q = self.qs_ref();
        q.filters.iter().filter(|f| !f.off).count() + q.adhoc_active(&self.cols) as usize
    }

    fn q_cond_btn(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let n = self.q_cond_count();
        let q = self.qs_ref();
        let lines: Vec<String> = q
            .filters
            .iter()
            .map(Filt::label)
            .chain(q.adhoc_active(&self.cols).then(|| format!("列で絞り込み: {}", q.adhoc_label())))
            .collect();
        let tipx = if n > 0 {
            format!("効いている条件 {n}つ\n{}\n押すと中身を確かめたり、外したり、条件を足したりできます。", lines.join("\n"))
        } else {
            "効いている条件はありません。押すと、条件を足す・作る入口が開きます。".into()
        };
        tbtn("qCond", div().text_color(rgb(if n > 0 { TEAL } else { pal::SUB })).child("⏷"))
            .child(anchor(&q.anchors, "qCond"))
            .when(n > 0, |d| d.border_color(rgb(TEAL)).bg(rgb(TEAL_BG)))
            .child(div().font_weight(FontWeight::BOLD).child("条件"))
            .child(
                div()
                    .flex_none()
                    .min_w(u(20.))
                    .h(u(20.))
                    .px(u(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(10.))
                    .text_size(u(fs::SM))
                    .font_weight(FontWeight::BOLD)
                    .bg(rgb(if n > 0 { TEAL } else { pal::LINE2 }))
                    .text_color(rgb(if n > 0 { pal::PANE } else { pal::SUB }))
                    .child(n.to_string()),
            )
            .child(caret())
            .tooltip(tip(tipx))
            .on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.q_open(Pop::Cond, below(e), cx)))
    }

    fn q_adhoc_btn(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let q = self.qs_ref();
        let on = q.adhoc_active(&self.cols);
        let label = if on { format!("列で絞り込み中: {}", q.adhoc_label()) } else { "列で絞り込む".into() };
        let tipx = if on {
            format!("いま「{}」で絞り込んでいます。押すと開いて直せます", q.adhoc_label())
        } else {
            "列と比べ方を決めておき、値を打つとその場で絞り込みます（登録はしません）".into()
        };
        tbtn("qAdhoc", div().max_w(u(360.)).truncate().child(label))
            .when(on, |d| d.border_color(rgb(TEAL)).bg(rgb(TEAL_BG)).text_color(rgb(TEAL)).font_weight(FontWeight::BOLD))
            .when(q.adhoc_open && !on, |d| d.border_color(rgb(TEAL)))
            .tooltip(tip(tipx))
            .on_click(cx.listener(|this, _, _, cx| {
                let open = this.qs_ref().adhoc_open;
                this.q_set_adhoc_open(!open, cx)
            }))
    }

    /// 条件を検索して足す（欄と候補）
    fn q_token(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        self.qs_ref().token.as_ref()?;
        let fresh = !self.inputs.contains_key("q:token");
        let e = self.input("q:token", "", "列名・値を打つと候補が出ます", window, cx);
        if fresh {
            e.update(cx, |s, cx| s.focus(window, cx));
        }
        let items = self.q_token_items();
        let text = self.qs_ref().token.clone().unwrap_or_default();
        let mut list = div()
            .id("qSuggest")
            .occlude()
            .flex()
            .flex_col()
            .w(u(380.))
            .max_h(u(360.))
            .overflow_y_scroll()
            .py(u(4.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .shadow_lg();
        if items.is_empty() {
            list = list.child(div().px(u(12.)).py(u(8.)).text_color(rgb(pal::SUB)).child(if text.trim().is_empty() {
                "登録した条件がまだありません。列名か値を打ってください"
            } else {
                "当たる候補がありません（「条件を作る」で作れます）"
            }));
        }
        let mut last = String::new();
        for (i, (g, l, it)) in items.into_iter().enumerate() {
            if g != last {
                list = list.child(
                    div()
                        .px(u(10.))
                        .pt(u(6.))
                        .text_size(u(fs::XS))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(pal::SUB))
                        .child(g.clone()),
                );
                last = g;
            }
            list = list.child(
                div()
                    .id(("qTok", i))
                    .key_spot(("qTok", i), Spot::default())
                    .px(u(14.))
                    .py(u(4.))
                    .cursor_pointer()
                    .when(i == 0, |d| d.bg(rgb(TEAL_BG)))
                    .hover(|s| s.bg(rgb(TEAL_BG)))
                    .child(l)
                    .on_click(cx.listener(move |this, _, _, cx| this.q_pick_token(it.clone(), cx))),
            );
        }
        let me = cx.entity().downgrade();
        Some(
            div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(6.))
                .h(u(H))
                .pl(u(10.))
                .w(u(320.))
                .rounded(u(6.))
                .border_1()
                .border_color(rgb(TEAL))
                .bg(rgb(pal::PANE))
                .child(div().flex_none().text_size(u(fs::SM)).font_weight(FontWeight::BOLD).text_color(rgb(TEAL)).child("＋条件"))
                .child(div().flex_1().min_w_0().child(crate::widgets::field(&e, Input::new(&e).appearance(false))))
                .child(crate::widgets::dismiss(window, move |_, cx| {
                    let _ = me.update(cx, |t, cx| {
                        if let Some(q) = t.qs.as_mut() {
                            q.token = None;
                        }
                        t.drop_inputs("q:token");
                        cx.notify();
                    });
                }))
                .child(div().absolute().top(u(H + 2.)).left_0().child(list)),
        )
    }

    fn q_right_actions(&self, cx: &mut Context<Self>) -> Div {
        let ready = !self.cols.is_empty();
        let gate = |id: &'static str, label: Div| if ready { tbtn(id, label) } else { tbtn_off(id, label) };
        let xlsx = div().font_weight(FontWeight::BOLD).child("⤓ Excel に出力");
        let xlsx = if ready {
            tbtn_hover("lvXlsx", xlsx, |s| s.bg(rgb(pal::OK_SOFT))).border_color(rgb(XL)).text_color(rgb(XL))
        } else {
            tbtn_off("lvXlsx", xlsx)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .child(
                gate("lvCols", div().font_weight(FontWeight::BOLD).child("▥ 表示列"))
                    .tooltip(tip("この一覧に出す列・並び・幅・書式・読み替え・計算で作る列をまとめて設定します"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_cols(cx))),
            )
            .map(|d| {
                d.child(
                    gate("lvLook", self.look_label())
                        .relative()
                        .child(self.look_anchor())
                        .tooltip(tip("並び・まとめ（列の値でまとめる）と、列と文字: 詰め具合・セルの余白・入り切らない字・左に固定・行間"))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_look(cx))),
                )
            })
            .child(
                xlsx.tooltip(tip("いまの検索・条件・並びに当たる全件を、表示列の見え方のまま Excel（.xlsx）に出します"))
                    .on_click(cx.listener(|this, _, w, cx| this.export("xlsx", w, cx))),
            )
            .child(
                gate("lvCsv", div().child("CSV"))
                    .px(u(8.))
                    .text_color(rgb(pal::SUB))
                    .tooltip(tip("同じ物を CSV で保存します"))
                    .on_click(cx.listener(|this, _, w, cx| this.export("csv", w, cx))),
            )
    }

    // ================================================================ 2 段目

    /// 列で絞り込む（filter-adhoc-row）
    fn q_adhoc_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.table();
        let a = self.qs_ref().adhoc.clone();
        let mut col_opts = vec![(String::new(), "列を選ぶ…".to_string(), String::new())];
        if !a.column.is_empty() && !self.cols.is_empty() && !t.all_columns().contains(&a.column) {
            col_opts.push((a.column.clone(), format!("{}（この一覧にありません）", a.column), String::new()));
        }
        col_opts.extend(self.q_col_opts());
        let col_label = if a.column.is_empty() { "列を選ぶ…".to_string() } else { t.label(&a.column).to_string() };
        let col = self.q_select("acol", col_label, 180., col_opts, &a.column, |t, v, cx| t.q_adhoc_column(v, cx), window, cx);
        let ops = self.q_op_opts(&a.column);
        let op = self.q_select("aop", op_label(&a.op), 180., ops, &a.op, |t, v, cx| t.q_adhoc_op(v, cx), window, cx);
        let no_val = no_value_op(&a.op);
        let ph = if a.column.is_empty() {
            "先に列を選んでください".to_string()
        } else if no_val {
            "この条件では値は要りません".into()
        } else if let Some(un) = rel_unit(&a.op) {
            format!("数を打つと絞り込みます（例: 7 → 7{un}以内）")
        } else {
            "打つとその場で絞り込みます（Enterですぐ）".into()
        };
        let value = self.q_value_box("aval", &a.column, &a.op, &a.value, &ph, no_val || a.column.is_empty(), window, cx);
        let q = self.qs_ref();
        let on = q.adhoc_active(&self.cols);
        let label = q.adhoc_label();
        let (state, tone) = if a.column.is_empty() {
            ("列と比べ方を選ぶと使えます".to_string(), pal::SUB)
        } else if !q.adhoc_column_ok(&self.cols) {
            (format!("この一覧に「{}」の列がありません", a.column), pal::WARN_INK)
        } else if on {
            (format!("効いています: {label}"), TEAL)
        } else if rel_unit(&a.op).is_some() && !a.value.trim().is_empty() {
            ("「以内」は 0 以上の整数で入れてください（例: 7）".into(), pal::WARN_INK)
        } else {
            ("まだ効いていません（入力欄に打つと効きます）".into(), pal::SUB)
        };
        let keep = if on {
            tbtn("qKeep", "条件に残す")
                .border_color(rgb(TEAL))
                .text_color(rgb(TEAL))
                .font_weight(FontWeight::BOLD)
                .tooltip(tip(format!("「{label}」を上の条件へ移します（そのあと登録もできます）")))
                .on_click(cx.listener(|this, _, _, cx| this.q_keep_adhoc(cx)))
        } else {
            tbtn_off("qKeep", "条件に残す").tooltip(tip("効いている条件があるときだけ移せます"))
        };
        let clear = if on || !a.value.trim().is_empty() {
            tbtn("qAdhocClear", "解除")
                .tooltip(tip("入力を消して、この絞り込みを解除します"))
                .on_click(cx.listener(|this, _, _, cx| this.q_clear_adhoc(cx)))
        } else {
            tbtn_off("qAdhocClear", "解除")
        };
        div()
            .flex()
            .items_center()
            .gap(u(8.))
            .pt(u(8.))
            .mt(u(8.))
            .border_t_1()
            .border_color(rgb(pal::LINE2))
            .child(col)
            .child(op)
            .child(value)
            .child(keep)
            .child(clear)
            .child(
                div()
                    .flex_none()
                    .max_w(u(360.))
                    .truncate()
                    .text_size(u(fs::SM))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(tone))
                    .child(state),
            )
            .child(div().flex_1())
            .child(
                tbtn("qAdhocClose", "✕")
                    .px(u(10.))
                    .tooltip(tip("閉じます（Esc）。効いている絞り込みはそのまま残ります"))
                    .on_click(cx.listener(|this, _, _, cx| this.q_set_adhoc_open(false, cx))),
            )
    }

    /// 条件を作る（filter-body）
    fn q_builder(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let b = self.qs_ref().build.clone()?;
        let t = self.table();
        let cols = self.q_col_opts();
        let col =
            self.q_select("bcol", t.label(&b.column).to_string(), 180., cols, &b.column, |t, v, cx| t.q_builder_column(v, cx), window, cx);
        let ops = self.q_op_opts(&b.column);
        let op = self.q_select("bop", op_label(&b.op), 220., ops, &b.op, |t, v, cx| t.q_builder_op(v, cx), window, cx);
        let ph = match rel_unit(&b.op) {
            Some(un) => format!("数（例: 7 → 7{un}以内。0＝今日から）"),
            None if no_value_op(&b.op) => "この条件では値は要りません".into(),
            None => "値を入力/候補から選択".into(),
        };
        let value = self.q_value_box("bval", &b.column, &b.op, &b.value, &ph, no_value_op(&b.op), window, cx);
        let lab = |s: &str| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).pb(u(3.)).child(s.to_string());
        let note = if b.note.is_empty() {
            "「適用」は今だけ効かせる／「登録」は次回も使えるように保存する。両方押せます。".to_string()
        } else {
            b.note.clone()
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(u(6.))
                .pt(u(10.))
                .mt(u(8.))
                .border_t_1()
                .border_color(rgb(pal::LINE2))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child("条件を作る"))
                        .child(div().flex_1())
                        .child(
                            tbtn("qBodyClose", "✕ 閉じる")
                                .tooltip(tip("閉じます（Esc）"))
                                .on_click(cx.listener(|this, _, _, cx| this.q_set_body(false, None, cx))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(u(12.))
                        .child(div().flex().flex_col().child(lab("列")).child(col))
                        .child(div().flex().flex_col().child(lab("比べ方")).child(op))
                        .child(div().flex().flex_col().w(u(300.)).child(lab("値")).child(value))
                        .child(
                            tbtn_hover("qApply", div().font_weight(FontWeight::BOLD).child("適用"), |s| s.bg(rgb(0x244a6e)))
                                .bg(rgb(APPLY))
                                .border_color(rgb(APPLY))
                                .text_color(rgb(pal::PANE))
                                .tooltip(tip("この条件を今の一覧へ追加します（保存はしません）"))
                                .on_click(cx.listener(|this, _, _, cx| this.q_builder_apply(cx))),
                        )
                        .child(
                            tbtn("qRegister", div().font_weight(FontWeight::BOLD).child("登録"))
                                .border_color(rgb(REGISTER))
                                .text_color(rgb(REGISTER))
                                .bg(rgb(pal::AMBER_SOFT))
                                .tooltip(tip("この条件を登録します（一覧へは適用しません）"))
                                .on_click(cx.listener(|this, _, _, cx| this.q_builder_register(cx))),
                        ),
                )
                .child(div().text_size(u(fs::SM)).text_color(rgb(if b.note.is_empty() { pal::SUB } else { TEAL })).child(note)),
        )
    }

    /// 帯（1 段目と、開いている 2 段目）と件数の行
    pub(in crate::views::lottable) fn q_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let token = self.q_token(window, cx);
        let row1 = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .child(self.q_search_box(window, cx))
            .child(self.q_preset_btn(cx))
            .child(self.q_cond_btn(cx))
            .child(self.q_adhoc_btn(cx))
            .children(token)
            .child(div().flex_1())
            .child(self.q_right_actions(cx));
        let adhoc = self.qs_ref().adhoc_open.then(|| self.q_adhoc_row(window, cx));
        let body = self.q_builder(window, cx);
        let status = self.q_status(window, cx);
        let many = self.qs_ref().nodes.iter().map(|n| n.items.len()).sum::<usize>() > 1;
        let picker = if many { self.mach_bar(window, cx) } else { None };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(u(8.))
            .px(u(12.))
            .pt(u(10.))
            .pb(u(8.))
            .children(picker)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p(u(8.))
                    .rounded(u(8.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(BAR_BG))
                    .child(row1)
                    .children(adhoc)
                    .children(body),
            )
            .child(status)
            .into_any_element()
    }

    // ================================================================ 件数の行

    fn q_status(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let q = self.qs_ref();
        let count = match q.count {
            Some(n) => format!("全 {}件", fmt_n(n as u64)),
            None => String::new(),
        };
        let shown = match q.count {
            Some(n) if q.rows.len() < n => format!("（{} 件を読み込み・下へ送ると続きを読みます）", fmt_n(q.rows.len() as u64)),
            _ => String::new(),
        };
        let loading = q.loading;
        let tables = q.tables.clone();
        let table = q.table.clone();
        let sorts = q.sorts.clone();
        let opts: Vec<(String, String, String)> = tables.iter().map(|t| (t.clone(), q.raw_table(t).to_string(), String::new())).collect();
        let many = q.nodes.iter().map(|n| n.items.len()).sum::<usize>() > 1;
        let pick = if tables.len() > 1 {
            self.q_select(
                "table",
                self.qs_ref().raw_table(&table).to_string(),
                150.,
                opts,
                &table,
                |t, v, cx| t.q_pick_table(v, cx),
                window,
                cx,
            )
        } else {
            div()
                .flex_none()
                .px(u(10.))
                .h(u(H))
                .flex()
                .items_center()
                .rounded(u(6.))
                .border_1()
                .border_color(rgb(pal::LINE2))
                .child(if table.is_empty() { "—".to_string() } else { q.raw_table(&table).to_string() })
        };
        let (src, tone, src_tip) = self.q_source_flag();
        let t = self.table();
        let src_chip = div()
            .id("qSrc")
            .flex_none()
            .h(u(26.))
            .px(u(12.))
            .flex()
            .items_center()
            .rounded(u(13.))
            .border_1()
            .border_color(rgb(if tone == Tone::Warn { pal::AMBER } else { pal::LINE }))
            .bg(rgb(if tone == Tone::Warn { pal::AMBER_SOFT } else { pal::SURFACE_2 }))
            .text_size(u(fs::SM))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(if tone == Tone::Warn { pal::AMBER_INK } else { pal::TXT }))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(TEAL)))
            .tooltip(tip(format!("{src_tip}\n押すと、元が変わっていないか今すぐ確かめて読み直します（ふだんは 1 分ごと）")))
            .on_click(cx.listener(|this, _, _, cx| this.reload(cx)))
            .child(if src.is_empty() { "元データ —".to_string() } else { src });
        let gbar = self.group_bar(cx);
        let sort_chip = (!sorts.is_empty()).then(|| {
            let text = sorts.iter().map(|s| format!("{}{}", t.label(&s.column), s.arrow())).collect::<Vec<_>>().join(" › ");
            div()
                .id("qSorts")
                .flex()
                .flex_none()
                .items_center()
                .h(u(28.))
                .rounded(u(6.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .overflow_hidden()
                .cursor_pointer()
                .tooltip(tip("並べ替え（見出しを押す・Shift+押すで足す）。押すと向きを変える・外す"))
                .on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.q_open(Pop::Sorts, below(e), cx)))
                .child(anchor(&self.qs_ref().anchors, "qSorts"))
                .child(
                    div()
                        .px(u(10.))
                        .h_full()
                        .flex()
                        .items_center()
                        .bg(rgb(pal::SURFACE_2))
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::SUB))
                        .child("効いている物"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .px(u(10.))
                        .h_full()
                        .bg(rgb(pal::ACCBG))
                        .text_size(u(fs::SM))
                        .child(
                            div()
                                .size(u(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(u(9.))
                                .bg(rgb(pal::ACC))
                                .text_color(rgb(pal::PANE))
                                .text_size(u(fs::XS))
                                .font_weight(FontWeight::BOLD)
                                .child(sorts.len().to_string()),
                        )
                        .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child("並べ替え"))
                        .child(div().font_weight(FontWeight::BOLD).child(text))
                        .child(caret()),
                )
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(10.))
            .child(div().flex_none().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(count))
            .when(!shown.is_empty(), |d| d.child(div().flex_none().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(shown)))
            .when(loading, |d| d.child(div().flex_none().text_size(u(fs::SM)).text_color(rgb(pal::ACC)).child("読んでいます…")))
            // 設備ごとのファイルは表が 1 つなので、表は選ぶ物があるときだけ
            .when(!many || tables.len() > 1, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(u(6.))
                        .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("表"))
                        .child(pick),
                )
            })
            .child(src_chip)
            .child(
                div()
                    .flex_none()
                    .h(u(26.))
                    .px(u(12.))
                    .flex()
                    .items_center()
                    .rounded(u(13.))
                    .bg(rgb(pal::ACCBG))
                    .text_size(u(fs::SM))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(pal::ACC))
                    .child("ロット番号を押すと計算へ取り込み"),
            )
            .children(gbar)
            .children(sort_chip)
    }

    /// 元データの様子（写した時刻・古い・届かない）
    fn q_source_flag(&self) -> (String, Tone, String) {
        let s = &self.qs_ref().source;
        let at = |k: &str| {
            s[k].as_f64()
                .and_then(|t| chrono::DateTime::from_timestamp(t as i64, 0))
                .map(|d| d.with_timezone(&chrono::Local).format("%m/%d %H:%M").to_string())
        };
        let tipx = format!(
            "元: {}\n元の更新: {}\n手元へ写した: {}",
            s["configured"].as_str().unwrap_or(""),
            at("modified").unwrap_or_else(|| "—".into()),
            at("copied").unwrap_or_else(|| "—".into())
        );
        if let Some(n) = s["note"].as_str().filter(|n| !n.is_empty()) {
            return ("⚠ 元データ 前に写した物".into(), Tone::Warn, format!("{n}\n{tipx}"));
        }
        match at("modified") {
            Some(m) if s["stale"].as_bool() == Some(true) => {
                (format!("⚠ 元データ {m}"), Tone::Warn, format!("元が {} 時間より前から更新されていません\n{tipx}", s["staleHours"]))
            }
            Some(m) => (format!("元データ {m}"), Tone::Plain, tipx),
            None => (String::new(), Tone::Plain, tipx),
        }
    }

    // ================================================================ 小窓（条件・プリセット・並べ替え・値で絞る）

    pub(in crate::views::lottable) fn q_pops(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let modal = self.q_modal(window, cx);
        let Some((kind, at)) = self.qs.as_ref()?.pop.clone() else { return modal };
        // 帯のボタンの物は、ボタンの左下へ揃える（押した所に依らない）
        let at = kind
            .anchor()
            .and_then(|k| self.qs_ref().anchors.borrow().get(k).copied())
            .map(|b| point(b.origin.x, b.bottom() + px(4.)))
            .unwrap_or(at);
        let body = match kind {
            Pop::Cond => self.q_cond_menu(cx),
            Pop::Preset => self.q_preset_menu(cx),
            Pop::Sorts => self.q_sorts_menu(cx),
            Pop::Values(_) => self.q_values_pop(window, cx),
        };
        // ボタンの下に収まる高さまで（低い窓で上へずれてボタンや見出しを隠さないよう、溢れる分は小窓の中で送る）
        // 値で絞るは中の一覧が送れ、下の OK を隠さないよう窓へ収める（anchored が上へずらす）
        let room = kind.anchor().map(|_| (window.viewport_size().height - at.y - px(12.)).max(px(240.)));
        let card = div()
            .id("qPop")
            .occlude()
            .when_some(room, |d, r| d.max_h(r).overflow_y_scroll())
            .flex()
            .flex_col()
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .text_color(rgb(pal::TXT))
            .text_size(u(fs::MD))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // 選ぶ欄の並び（小窓の外に重ねて出す）を押したときは閉じない
                if this.qs_ref().sel.is_none() {
                    this.q_close_pop();
                    cx.notify();
                }
            }))
            .child(body);
        let me = cx.entity().downgrade();
        let shut = move |_: &mut Window, cx: &mut App| {
            let _ = me.update(cx, |this, cx| {
                this.q_close_pop();
                cx.notify();
            });
        };
        let card = crate::keys::popup("qPop", shut, card);
        let pop = deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(card)).with_priority(2).into_any_element();
        Some(match modal {
            Some(m) => div().child(pop).child(m).into_any_element(),
            None => pop,
        })
    }

    /// 条件 ▾（効いている条件と入口。LotScope の fb-cond-menu）
    fn q_cond_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.qs_ref();
        let rows = q.filters.clone();
        let adhoc = q.adhoc_active(&self.cols).then(|| q.adhoc_label());
        let n = rows.iter().filter(|f| !f.off).count() + adhoc.is_some() as usize;
        let paused = rows.iter().filter(|f| f.off).count();
        let mut list = div().flex().flex_col().px(u(10.)).pt(u(10.)).gap(u(2.)).child(
            div().px(u(2.)).pb(u(4.)).child(div().font_weight(FontWeight::BOLD).child("効いている条件")).child(sub(if n + paused > 0 {
                format!(
                    "{n}つ。この一覧に当てている絞り込みです{}",
                    if paused > 0 {
                        format!("（ほかに止めているのが {paused}つ。チェックで戻せます）")
                    } else {
                        String::new()
                    }
                )
            } else {
                "まだありません。下のどれかで足せます".into()
            })),
        );
        for (i, f) in rows.iter().enumerate() {
            let known = q.registered(f).is_some();
            let ff = f.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(if f.locked { pal::PIN_LINE } else { pal::LINE2 }))
                    .bg(rgb(if f.locked {
                        pal::PINBG
                    } else if f.off {
                        pal::SURFACE_2
                    } else {
                        pal::PANE
                    }))
                    .child(
                        div()
                            .id(("qOn", i))
                            .key_spot(("qOn", i), Spot::default())
                            .flex_none()
                            .cursor_pointer()
                            .tooltip(tip(if f.off {
                                "止めています（一覧に当てていません）。押すと戻します"
                            } else {
                                "効いています。押すと、外さずに止めます（もう 1 度押せば戻ります）"
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| this.q_toggle_filter(i, cx)))
                            .child(checkbox(("qOnBox", i), Some(!f.off))),
                    )
                    .when(f.locked, |d| d.child(badge("🔒 固定", true)))
                    .child(cond_text(f).flex_1().when(f.off, |d| d.opacity(0.5).line_through()))
                    .when(f.off, |d| d.child(badge("止めています", false)))
                    .when(!f.locked, |d| {
                        d.child(
                            tbtn(("qStar", i), if known { "★" } else { "☆" })
                                .h(u(26.))
                                .px(u(8.))
                                .when(known, |d| d.text_color(rgb(pal::AMBER)))
                                .tooltip(tip(if known {
                                    "登録済み（「登録した条件とプリセット」にあります）"
                                } else {
                                    "この条件を登録します。登録すると組み合わせ（プリセット）に入れられます"
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.q_save_one(&ff, cx);
                                })),
                        )
                    })
                    .child(
                        tbtn_hover(("qX", i), "×", |s| s.border_color(rgb(pal::DANGER)).text_color(rgb(pal::DANGER)))
                            .h(u(26.))
                            .px(u(8.))
                            .tooltip(tip("この条件を外します"))
                            .on_click(cx.listener(move |this, _, _, cx| this.q_remove_filter(i, false, cx))),
                    ),
            );
        }
        if let Some(l) = adhoc {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(pal::LINE2))
                    .child(badge("一時", false))
                    .child(div().flex_1().child(l))
                    .child(
                        tbtn("qXa", "×")
                            .h(u(26.))
                            .px(u(8.))
                            .tooltip(tip("列で絞り込みの入力を消して外します"))
                            .on_click(cx.listener(|this, _, _, cx| this.q_clear_adhoc(cx))),
                    ),
            );
        }
        let body_open = self.qs_ref().build.is_some();
        let has = !rows.is_empty();
        let acts = div()
            .flex()
            .flex_col()
            .p(u(6.))
            .mt(u(8.))
            .border_t_1()
            .border_color(rgb(pal::LINE2))
            .child(
                act_item("qActTok", "条件を検索して足す", "列名・値を打つと候補が出ます", true)
                    .on_click(cx.listener(|this, _, _, cx| this.q_open_token(cx))),
            )
            .child(
                act_item(
                    "qActBody",
                    if body_open { "「条件を作る」の欄を閉じる" } else { "条件を作る・登録する" },
                    "列・比べ方・値を選んで、いまだけ当てるか登録します",
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.q_close_pop();
                    this.q_set_body(!body_open, None, cx)
                })),
            )
            .child(
                act_item("qActPm", "登録した条件とプリセット", "条件の削除と、組み合わせ（プリセット）作り・いつも適用", true)
                    .on_click(cx.listener(|this, _, _, cx| this.q_open_modal(cx))),
            )
            .child(
                act_item("qActClr", "条件を全部外す", "「固定」の条件は確かめてから外します", has)
                    .when(has, |d| d.on_click(cx.listener(|this, _, _, cx| this.q_drop_all(false, cx)))),
            );
        div().w(u(480.)).flex().flex_col().child(list).child(acts).into_any_element()
    }

    /// 件数の行の「並べ替え」（向きを変える・外す）
    fn q_sorts_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.table();
        let sorts = self.qs_ref().sorts.clone();
        let mut d = div().w(u(340.)).flex().flex_col().gap(u(4.)).p(u(10.)).child(
            div()
                .child(div().font_weight(FontWeight::BOLD).child("並べ替え"))
                .child(sub("見出しを押すと ▲ → ▼ → 外す。Shift+押すでキーを足します（4 つまで）")),
        );
        for (i, s) in sorts.iter().enumerate() {
            let desc = s.dir == "desc";
            d = d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .py(u(3.))
                    .child(
                        div()
                            .size(u(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(u(10.))
                            .bg(rgb(pal::ACC))
                            .text_color(rgb(pal::PANE))
                            .text_size(u(fs::XS))
                            .font_weight(FontWeight::BOLD)
                            .child((i + 1).to_string()),
                    )
                    .child(div().flex_1().truncate().font_weight(FontWeight::BOLD).child(t.label(&s.column).to_string()))
                    .child(
                        tbtn(("qSd", i), if desc { "▼ 大きい順" } else { "▲ 小さい順" })
                            .h(u(26.))
                            .tooltip(tip("押すと向きを変えます"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let mut s = this.qs_ref().sorts.clone();
                                s[i].dir = if s[i].dir == "desc" { "asc".into() } else { "desc".into() };
                                this.q_set_sorts(s, cx)
                            })),
                    )
                    .child(tbtn(("qSx", i), "×").h(u(26.)).px(u(8.)).tooltip(tip("この並べ替えを外します")).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let mut s = this.qs_ref().sorts.clone();
                            s.remove(i);
                            this.q_set_sorts(s, cx)
                        },
                    ))),
            );
        }
        d.child(tbtn("qSortOff", "並べ替えを外す").mt(u(4.)).on_click(cx.listener(|this, _, _, cx| {
            this.q_close_pop();
            this.q_set_sorts(vec![], cx)
        })))
        .into_any_element()
    }

    // ================================================================ 当たる行が無いとき

    /// 行の無い訳（読めない・読んでいる）。表の代わりに真ん中へ
    pub(in crate::views::lottable) fn q_empty(&mut self) -> AnyElement {
        let q = self.qs_ref();
        let data = q.data_name();
        let msg: Div = if let Some((e, kind)) = &q.error {
            let head = match kind.as_str() {
                "no_source" => format!("{data}のデータ元が決まっていません"),
                "unreachable" => format!("{data}の元ファイルに届きません"),
                _ => format!("{data}を読めませんでした"),
            };
            div()
                .flex()
                .flex_col()
                .gap(u(6.))
                .items_center()
                .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::NG)).child(head))
                .child(div().max_w(u(560.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(e.clone()))
        } else {
            div().child(format!("{data}を読んでいます…"))
        };
        div().flex().flex_1().items_center().justify_center().p(u(30.)).text_color(rgb(pal::SUB)).child(msg).into_any_element()
    }

    /// 当たる行が 0 件の札（見出しは残し、その下の左に琥珀の札。LotScope の list-empty）。
    /// 何が効いているか・「以内」の手がかり・条件を外して全件を見る
    pub(in crate::views::lottable) fn q_none_note(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.qs_ref();
        let mut now: Vec<String> = q.filters.iter().filter(|f| !f.off).map(Filt::label).collect();
        if q.adhoc_active(&self.cols) {
            now.push(format!("列で絞り込み: {}", q.adhoc_label()));
        }
        if !q.search.is_empty() {
            now.insert(0, format!("検索「{}」", q.search));
        }
        let narrowed = !now.is_empty();
        let ink = |s: String| div().text_size(u(fs::SM)).text_color(rgb(pal::AMBER_INK)).child(s);
        let mut d = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(u(6.))
            .w(u(900.))
            .max_w_full()
            .px(u(18.))
            .py(u(14.))
            .rounded(u(8.))
            .bg(rgb(pal::AMBER_SOFT))
            .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::AMBER_INK)).child(if narrowed {
                "検索・絞り込みに当たる行がありません。"
            } else {
                "この表には行がありません。"
            }));
        if narrowed {
            d = d.child(ink(format!("いま効いているもの: {}", now.join(" ／ "))));
        }
        // 「以内」の条件の手がかり（いちばん新しい日付・その条件だけなら何件か）
        for h in &q.hints {
            d = d.child(ink(format!(
                "「{}」のいちばん新しい日付は {}（この条件だけなら {} 件）",
                h["column"].as_str().unwrap_or(""),
                h["newest"].as_str().unwrap_or("なし"),
                h["alone"].as_i64().unwrap_or(0)
            )));
        }
        if narrowed {
            d = d.child(
                tbtn_hover("qShowAll", div().font_weight(FontWeight::BOLD).child("条件を外して全件を見る"), |s| {
                    s.bg(rgb(0xd28f27))
                })
                .key_spot("qShowAll", Spot::default())
                .mt(u(4.))
                .bg(rgb(pal::AMBER))
                .border_color(rgb(pal::AMBER))
                .text_color(rgb(pal::AMBER_INK))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.qs_mut().adhoc.value.clear();
                    this.drop_inputs("q:aval");
                    if !this.qs_ref().search.is_empty() {
                        this.qs_mut().search.clear();
                        this.q_set_search_box(String::new(), cx);
                    }
                    this.q_drop_all(false, cx)
                })),
            );
        }
        div().absolute().top(px(self.look.head_h() + FROW_H + 12.)).left(u(12.)).right(u(12.)).child(d).into_any_element()
    }
}

/// 小窓を揃えるボタンの置き場を覚える（ボタンの子に置く）
pub(super) fn anchor(a: &Anchors, key: &'static str) -> impl IntoElement {
    let a = a.clone();
    canvas(move |b, _, _| a.borrow_mut().insert(key, b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// 押した所のすぐ下（小窓の位置）
pub(super) fn below(e: &ClickEvent) -> Point<Pixels> {
    let p = e.position();
    point(p.x - px(20.), p.y + px(18.))
}
