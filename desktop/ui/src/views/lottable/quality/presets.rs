//! プリセット（LotScope の openPresetMenu・openPresetModal）。
//!
//! 小窓: なし → 保存した見方 → 組み合わせ → 登録した条件（1件ずつ）→ いまの形（保存すると入る物）と「＋ 保存…」→ 窓を開く
//! 窓: 保存した見方（名前・入る物・当てる・いまの形で上書き・削除）と、登録した条件（組み合わせの名前・いつも適用〈固定〉・当てる・削除）

use super::bar::{tbtn, TEAL, TEAL_BG};
use super::*;
use crate::keys::{KeySpot, Spot};
use crate::widgets::{checkbox, radio};

fn sec(title: &str, note: &str) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(u(8.))
        .pt(u(10.))
        .pb(u(4.))
        .child(div().text_size(u(fs::SM)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child(title.to_string()))
        .when(!note.is_empty(), |d| d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::FAINT)).child(note.to_string())))
}

fn tag(t: String) -> Div {
    div().flex_none().px(u(8.)).py(u(1.)).rounded(u(10.)).bg(rgb(pal::SURFACE_4)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(t)
}

impl LotTable {
    /// プリセット ▾ の小窓
    pub(super) fn q_preset_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.qs_ref();
        let entries = q.entries();
        let cur = q.selected();
        let now = q.capture().tags();
        let pick = |i: usize, key: String, name: String, subt: String, on: bool, cx: &mut Context<Self>| {
            div()
                .id(("qPk", i))
                .key_spot(("qPk", i), Spot::default())
                .flex()
                .items_center()
                .gap(u(10.))
                .px(u(12.))
                .py(u(7.))
                .rounded(u(6.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(TEAL_BG)))
                .hover(|s| s.bg(rgb(TEAL_BG)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.q_close_pop();
                    this.q_switch_preset(&key, cx)
                }))
                .child(radio(on))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::BOLD).child(name))
                        .child(div().truncate().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(subt)),
                )
        };
        let mut d = div().w(u(640.)).flex().flex_col().p(u(12.)).child(
            div().child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child("プリセット")).child(
                div()
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .child("押すと切り替わります（足すのではなく入れ替え）。保存した見方は、条件・並べ替えなどがその形になります"),
            ),
        );
        d = d.child(
            pick(
                0,
                String::new(),
                "なし".into(),
                "プリセットの条件を入れません（保存した見方は、いまの形のまま外します）".into(),
                cur.is_empty(),
                cx,
            )
            .mt(u(8.)),
        );
        let sub_of = |e: &Entry| format!("{}条件 ／ {}", e.conds.len(), e.conds.iter().map(Filt::label).collect::<Vec<_>>().join(" ・ "));
        let mut i = 1;
        for (kind, title) in [
            (EntryKind::View, "保存した見方（条件・並べ替え・検索）"),
            (EntryKind::Combo, "組み合わせ"),
            (EntryKind::Single, "登録した条件（1件ずつ当てる）"),
        ] {
            let list: Vec<&Entry> = entries.iter().filter(|e| e.kind == kind).collect();
            if list.is_empty() {
                continue;
            }
            d = d.child(sec(title, ""));
            for e in list {
                let subt = e.view.as_ref().map(|v| v.tags().join("・")).unwrap_or_else(|| sub_of(e));
                d = d.child(pick(i, e.key.clone(), e.name.clone(), subt, e.key == cur, cx));
                i += 1;
            }
        }
        if entries.is_empty() {
            d = d.child(div().px(u(12.)).py(u(10.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(
                "登録した条件・保存した見方がまだありません。条件を作って「登録」するか、下でいまの形を保存すると、ここに並びます。",
            ));
        }
        d.child(div().h(px(1.)).my(u(6.)).bg(rgb(pal::LINE2)))
            .child(sec("いまの形", "保存すると入る物"))
            .child(div().flex().flex_wrap().gap(u(6.)).children(now.into_iter().map(tag)))
            .child(
                div()
                    .id("qViewSave")
                    .key_spot("qViewSave", Spot::default())
                    .mt(u(8.))
                    .px(u(14.))
                    .py(u(8.))
                    .rounded(u(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(TEAL))
                    .text_color(rgb(TEAL))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(TEAL_BG)))
                    .on_click(cx.listener(|this, _, _, cx| this.q_ask_save_view(cx)))
                    .child("＋ いまの条件と並べ替えを名前を付けて保存…"),
            )
            .child(
                tbtn("qPmOpen", div().font_weight(FontWeight::BOLD).child("登録した条件・プリセット・保存した見方を開く"))
                    .mt(u(12.))
                    .justify_center()
                    .border_color(rgb(TEAL))
                    .text_color(rgb(TEAL))
                    .on_click(cx.listener(|this, _, _, cx| this.q_open_modal(cx))),
            )
            .child(
                div()
                    .pt(u(6.))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .child("「いつも適用（固定）」の条件は、切り替えても入ったままです。"),
            )
            .into_any_element()
    }

    /// 登録した条件とプリセットの窓
    pub(super) fn q_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.qs.as_ref()?.modal {
            return None;
        }
        let q = self.qs_ref();
        let table = q.table.clone();
        let views: Vec<SavedView> = q.table_views().cloned().collect();
        let presets: Vec<Preset> = q.table_presets().cloned().collect();
        let th = |s: &str, w: Option<f32>| {
            let d = div().px(u(6.)).text_size(u(fs::SM)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child(s.to_string());
            match w {
                Some(w) => d.w(u(w)).flex_none(),
                None => d.flex_1(),
            }
        };
        let row = || div().flex().items_center().gap(u(6.)).px(u(6.)).py(u(5.)).border_b_1().border_color(rgb(pal::LINE2));
        let empty = |s: &str| div().px(u(10.)).py(u(12.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(s.to_string());
        // 保存した見方
        let mut vbox =
            div().flex().flex_col().child(row().child(th("名前", Some(200.))).child(th("入る物", None)).child(th("", Some(330.))));
        if views.is_empty() {
            vbox = vbox
                .child(empty("保存した見方はまだありません。「プリセット」の「いまの条件と並べ替えを名前を付けて保存…」で保存できます。"));
        }
        for v in &views {
            let name = self.input(&format!("q:pmv:{}", v.id), &v.name, "見方の名前", window, cx);
            let (a, b, c) = (v.clone(), v.id.clone(), v.id.clone());
            vbox = vbox.child(
                row()
                    .child(div().w(u(200.)).flex_none().child(crate::widgets::field(&name, Input::new(&name))))
                    .child(div().flex_1().flex().flex_wrap().gap(u(4.)).children(v.tags().into_iter().map(tag)))
                    .child(
                        div()
                            .w(u(330.))
                            .flex_none()
                            .flex()
                            .gap(u(6.))
                            .justify_end()
                            .child(
                                tbtn(SharedString::from(format!("pmva:{}", v.id)), "当てる")
                                    .h(u(26.))
                                    .on_click(cx.listener(move |this, _, _, cx| this.q_apply_view(&a, cx))),
                            )
                            .child(
                                tbtn(SharedString::from(format!("pmvp:{}", v.id)), "いまの形で上書き")
                                    .h(u(26.))
                                    .tooltip(tip("いまの条件・並べ替え・検索で上書きします"))
                                    .on_click(cx.listener(move |this, _, _, cx| this.q_overwrite_view(&b, cx))),
                            )
                            .child(
                                tbtn(SharedString::from(format!("pmvd:{}", v.id)), "削除")
                                    .h(u(26.))
                                    .text_color(rgb(pal::DANGER))
                                    .on_click(cx.listener(move |this, _, _, cx| this.q_ask_delete(&c, true, cx))),
                            ),
                    ),
            );
        }
        // 登録した条件
        let mut pbox = div().flex().flex_col().child(
            row()
                .child(th("条件", None))
                .child(th("組み合わせ（プリセット）の名前", Some(220.)))
                .child(th("", Some(170.)))
                .child(th("", Some(150.))),
        );
        if presets.is_empty() {
            pbox =
                pbox.child(empty("登録した条件はまだありません。「条件」→「条件を作る・登録する」か、効いている条件の ☆ で登録できます。"));
        }
        for p in &presets {
            let group = self.input(&format!("q:pmg:{}", p.id), &p.group, "（組み合わせに入れない）", window, cx);
            let (a, b, c, d) = (p.id.clone(), p.id.clone(), p.id.clone(), p.always);
            let label = p.filters.iter().map(Filt::label).collect::<Vec<_>>().join(" ・ ");
            pbox = pbox.child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .when(p.always, |e| e.child(div().text_size(u(fs::XS)).child("🔒")))
                            .child(div().min_w_0().truncate().font_weight(FontWeight::BOLD).child(p.name.clone())),
                    )
                    .child(div().w(u(220.)).flex_none().child(crate::widgets::field(&group, Input::new(&group))))
                    .child(
                        div()
                            .id(SharedString::from(format!("pml:{}", p.id)))
                            .key_spot(SharedString::from(format!("pml:{}", p.id)), Spot::default())
                            .w(u(170.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(u(6.))
                            .cursor_pointer()
                            .tooltip(tip("入れると、この表を開くたびにこの条件が入ります（外すときは確かめます）"))
                            .on_click(cx.listener(move |this, _, _, cx| this.q_set_always(&a, !d, cx)))
                            .child(checkbox(SharedString::from(format!("pmlb:{}", p.id)), Some(p.always)))
                            .child(div().text_size(u(fs::SM)).child("いつも適用（固定）")),
                    )
                    .child(
                        div()
                            .w(u(150.))
                            .flex_none()
                            .flex()
                            .gap(u(6.))
                            .justify_end()
                            .child(
                                tbtn(SharedString::from(format!("pma:{}", p.id)), "当てる")
                                    .h(u(26.))
                                    .tooltip(tip(label))
                                    .on_click(cx.listener(move |this, _, _, cx| this.q_apply_preset(&b, cx))),
                            )
                            .child(
                                tbtn(SharedString::from(format!("pmd:{}", p.id)), "削除")
                                    .h(u(26.))
                                    .text_color(rgb(pal::DANGER))
                                    .on_click(cx.listener(move |this, _, _, cx| this.q_ask_delete(&c, false, cx))),
                            ),
                    ),
            );
        }
        let body = div()
            .id("qPmBody")
            .flex()
            .flex_col()
            .w(u(940.))
            .max_h(u(620.))
            .overflow_y_scroll()
            .px(u(16.))
            .pb(u(16.))
            .child(sec("保存した見方", "条件・並べ替え・検索に名前を付けた物。プリセットの面から切り替えられます"))
            .child(vbox)
            .child(sec("登録した条件", "同じ「組み合わせの名前」を付けた条件は、プリセットで 1 つにまとめて切り替えられます"))
            .child(pbox)
            .child(
                div()
                    .pt(u(10.))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .child("名前は欄を離れる・Enter で保存します。「いつも適用（固定）」の条件は 🔒 で入り、外すときは確かめます。"),
            );
        let card = crate::widgets::dialog_frame(
            "登録した条件とプリセット",
            format!("表: {}", if table.is_empty() { "-".into() } else { table }),
            vec![],
            crate::widgets::close_x("qPmX").on_click(cx.listener(|this, _, _, cx| {
                this.qs_mut().modal = false;
                this.drop_inputs("q:pm");
                cx.notify();
            })),
            body,
        );
        Some(super::super::overlay("qPm", card, 3, window, cx))
    }
}
