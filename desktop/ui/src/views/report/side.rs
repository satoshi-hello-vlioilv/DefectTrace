//! 左の欄: 段の番号で使う順に並べる。① 画像（紙に並ぶ順・ページごとのまとまり・↑↓・外す）→ ② 紙（用紙・向き・1 枚の画像の数・
//! 画像ごとの情報・題と書き込み）。③ 出す は下の帯（report.rs の footer）。

use super::{sheet, PaperSize, ReportWindow, Shot, PER_PAGE, REPS};
use crate::keys::{KeySpot, Spot};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_link, btn_mini, check_label, radio, seg, seg_btn, step_no, tip, Squeeze, Step};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, Context, Div, FontWeight, ObjectFit, SharedString};
use gpui_component::input::{Input, Textarea};

/// 左の欄の幅・名前の列の幅（px）
pub const SIDE_W: f32 = 340.0;
const LABEL_W: f32 = 64.0;

/// 名前と操作の 1 行。
fn row(label: &'static str, ctl: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(div().keep().w(u(LABEL_W)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(label))
        .child(ctl)
}

/// 段の見出し（番号の札・太字・右に控えの字）。
pub(super) fn step_head(n: u8, title: &'static str, note: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(step_no(n, Step::Now))
        .child(div().keep().font_weight(FontWeight::BOLD).child(title))
        .child(div().squeeze_text().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(note.into()))
}

/// まとまりの小見出し（段の中。太字・右に控えの字）。
fn sec(title: &'static str, note: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(div().keep().font_weight(FontWeight::BOLD).text_size(u(fs::SM)).child(title))
        .child(div().squeeze_text().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(note.into()))
}

impl ReportWindow {
    /// 作る物（いちばん上。画像を並べる・1 枚まとめ）。
    fn what(&self, cx: &mut Context<Self>) -> Div {
        let b = |id: &'static str, t: &'static str, on: bool, help: &'static str, me: &Self, cx: &mut Context<Self>| {
            seg_btn(id, t, me.summary == on)
                .flex_1()
                .justify_center()
                .py(u(5.))
                .tooltip(tip(help))
                .on_click(cx.listener(move |me, _, _, cx| me.set_summary(on, cx)))
        };
        div().flex_none().px(u(16.)).pt(u(12.)).child(
            seg()
                .w_full()
                .child(b("rpKindImg", "画像を並べる", false, "渡した画像を、ロットの基本情報と一緒に紙に並べる", self, cx).border_l_0())
                .child(b(
                    "rpKindSum",
                    "1 枚まとめ",
                    true,
                    "MAP・分類別の件数・転写とピッチの候補・代表画像・所見を 1 枚に並べる",
                    self,
                    cx,
                )),
        )
    }

    /// 1 枚まとめの代表画像の選び（自動か、渡された画像か・何枚か）。
    fn reps(&self, cx: &mut Context<Self>) -> Div {
        let n = self.picks.len();
        let way = |id: &'static str, on: bool, t: String, note: &'static str, me: &Self, cx: &mut Context<Self>| {
            div()
                .id(id)
                .key_spot(id, Spot::default().on(on == me.auto))
                .flex()
                .gap(u(8.))
                .cursor_pointer()
                .on_click(cx.listener(move |me, _, _, cx| me.set_auto(on, cx)))
                .child(div().pt(u(2.)).child(radio(me.auto == on)))
                .child(div().flex().flex_col().min_w_0().child(t).child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(note)))
        };
        let count = seg().children(REPS.iter().enumerate().map(|(i, &k)| {
            seg_btn(("rpRep", k), k.to_string(), self.reps == k)
                .min_w(u(40.))
                .justify_center()
                .when(i == 0, |d| d.border_l_0())
                .on_click(cx.listener(move |me, _, _, cx| me.set_reps(k, cx)))
        }));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(u(10.))
            .px(u(16.))
            .pt(u(12.))
            .child(step_head(1, "代表画像", "MAP と件数はいつも載ります"))
            .child(way("rpAuto", true, "自動で選ぶ".into(), "所見のある画像 → 多い分類から、面積の大きい順", self, cx))
            .when(n > 0, |d| {
                d.child(way(
                    "rpMine",
                    false,
                    format!("{}から（{n} 枚の先頭から）", if self.from.is_empty() { "渡した画像".into() } else { self.from.to_string() }),
                    "紙に並ぶ順は「画像を並べる」で直せます",
                    self,
                    cx,
                ))
            })
            .child(row("枚数", count))
    }

    pub(super) fn side(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let paper = |id: &'static str, p: PaperSize, me: &Self, cx: &mut Context<Self>| {
            seg_btn(id, p.name(), me.paper == p)
                .min_w(u(48.))
                .justify_center()
                .on_click(cx.listener(move |me, _, _, cx| me.set_paper(p, cx)))
        };
        let orient = |id: &'static str, t: &'static str, land: bool, me: &Self, cx: &mut Context<Self>| {
            seg_btn(id, t, me.landscape == land)
                .min_w(u(48.))
                .justify_center()
                .on_click(cx.listener(move |me, _, _, cx| me.set_landscape(land, cx)))
        };
        let per = seg().children(PER_PAGE.iter().enumerate().map(|(i, &n)| {
            seg_btn(("rpPer", n), n.to_string(), self.per_page == n)
                .min_w(u(29.))
                .px(px(0.))
                .justify_center()
                .when(i == 0, |d| d.border_l_0())
                .on_click(cx.listener(move |me, _, _, cx| me.set_per_page(n, cx)))
        }));
        let info = self.info;
        let paper_box = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(u(8.))
            .px(u(16.))
            .pt(u(12.))
            .pb(u(10.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .child(step_head(2, "紙", if self.summary { "用紙・向き・ページの頭" } else { "用紙・並べ方・ページの頭" }))
            .child(row(
                "用紙",
                seg().child(paper("rpA4", PaperSize::A4, self, cx).border_l_0()).child(paper("rpA3", PaperSize::A3, self, cx)),
            ))
            .child(row(
                "向き",
                seg().child(orient("rpTate", "縦", false, self, cx).border_l_0()).child(orient("rpYoko", "横", true, self, cx)),
            ))
            .when(!self.summary, |d| d.child(row("1 枚に", div().id("rpPerBox").child(per).tooltip(tip("1 枚の紙に並べる画像の数")))))
            .when(!self.summary, |d| {
                d.child(row(
                    "情報",
                    check_label("rpInfo", info, div().text_size(u(fs::SM)).child("画像ごとに載せる"))
                        .tooltip(tip("画像の下に、欠陥No・分類・面と、カードの表示項目を載せる"))
                        .on_click(cx.listener(move |me, _, _, cx| me.set_info(!info, cx))),
                ))
            });
        let words = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(u(8.))
            .px(u(16.))
            .pb(u(12.))
            .child(sec("ページの頭", "ロットの基本情報の上と下に出す"))
            .child(row("題", div().flex_1().min_w_0().child(crate::widgets::field(&self.title, Input::new(&self.title)))))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(u(8.))
                    .child(div().keep().w(u(LABEL_W)).pt(u(4.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("書き込み"))
                    .child(
                        div()
                            .key_context("DtKeep")
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .child(Textarea::new(&self.note).h(u(68.)))
                            .child(crate::keys::typing(&self.note)),
                    ),
            );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(SIDE_W))
            .min_h_0()
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::SURFACE_2))
            .child(self.what(cx))
            .child(if self.summary { self.reps(cx).into_any_element() } else { self.order(cx) })
            .child(paper_box)
            .child(words)
            .into_any_element()
    }

    /// 画像の並び（紙に並ぶ順。ページごとに見出しを置く）。
    fn order(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.picks.len();
        let per = self.per_page.max(1);
        let pages = sheet::pages_of(n, per);
        let changed = self.picks != self.first;
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(16.))
            .pt(u(12.))
            .pb(u(6.))
            .child(step_head(1, "画像", format!("{n} 枚・紙に並ぶ順")))
            .child(div().flex_1())
            .when(changed, |d| {
                d.child(
                    btn_link("rpReset", "はじめの並びに戻す").text_size(u(fs::SM)).on_click(cx.listener(|me, _, _, cx| me.reset_order(cx))),
                )
            });
        let mut rows: Vec<AnyElement> = vec![];
        let picks = self.picks.clone();
        for (i, p) in picks.iter().enumerate() {
            if pages > 1 && i % per == 0 {
                rows.push(
                    div()
                        .pt(u(if i == 0 { 2. } else { 8. }))
                        .pb(u(2.))
                        .text_size(u(fs::XS))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(pal::SUB))
                        .child(sheet::page_label(sheet::page_of(i, per), pages))
                        .into_any_element(),
                );
            }
            rows.push(self.pick_row(i, p, n, cx));
        }
        let (gutter, bar) = crate::widgets::vbar_auto(&self.list_scroll);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(head)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("rpList")
                            .track_scroll(&self.list_scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .child(div().flex().flex_col().gap(u(4.)).pl(u(16.)).pr(u(16.) + gutter).pb(u(12.)).children(rows)),
                    )
                    .children(bar),
            )
            .into_any_element()
    }

    /// 並びの 1 行: 番号・縮小画像・名前・前へ・後へ・外す。
    fn pick_row(&mut self, i: usize, p: &super::Pick, n: usize, cx: &mut Context<Self>) -> AnyElement {
        let shot = self.fetch(p, false, cx);
        let thumb = div()
            .flex_none()
            .size(u(36.))
            .rounded(u(3.))
            .overflow_hidden()
            .bg(rgb(pal::CARD))
            .border_1()
            .border_color(rgb(pal::LINE))
            .when_some(if let Shot::Ready(img) = shot { Some(img) } else { None }, |d, img| {
                d.child(gpui::img(img).size_full().object_fit(ObjectFit::Contain))
            });
        let mv = |id: &'static str, t: &'static str, d: isize, ok: bool, help: &'static str, cx: &mut Context<Self>| {
            let b = btn_mini((id, i), t).w(u(26.)).px(px(0.)).justify_center().tooltip(tip(help));
            if ok {
                b.on_click(cx.listener(move |me, _, _, cx| me.shift(i, d, cx)))
            } else {
                b.text_color(rgb(pal::LINE)).cursor_default()
            }
        };
        div()
            .id(("rpRow", i))
            .key_spot(("rpRow", i), Spot::default())
            .flex()
            .items_center()
            .gap(u(6.))
            .px(u(6.))
            .py(u(3.))
            .rounded(u(4.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE2))
            .child(div().keep().w(u(20.)).text_right().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child((i + 1).to_string()))
            .child(thumb)
            .child(div().squeeze_text().flex_1().font_family(mono_font()).text_size(u(fs::SM)).child(p.key()))
            .child(mv("rpUp", "↑", -1, i > 0, "前へ", cx))
            .child(mv("rpDown", "↓", 1, i + 1 < n, "後へ", cx))
            .child(
                btn_mini(("rpDel", i), "外す")
                    .tooltip(tip("この画像を紙に載せない（画像一覧の選びは変わらない）"))
                    .on_click(cx.listener(move |me, _, _, cx| me.remove(i, cx))),
            )
            .into_any_element()
    }
}
