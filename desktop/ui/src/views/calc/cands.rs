//! 検査計の転写候補の帯（転写・ピッチ計算の画面の下部。入力＋転写計算の見方のときだけ）。
//!
//! 「画像を見る」の転写候補と同じく、組（基準の欠陥 → 候補の欠陥）を画像つきで並べ、押すと基準の位置を汚れ位置 A、候補の位置を B に
//! 入れて計算する（手で打ち直さない）。見出しには、どの検査データの候補か（結び付け。link.rs）を出す。
//! 表と起点は帯の上で送られ、帯は下に留まる（送っても候補が消えない）。たためる（この PC に覚える）。
//! 組は帯の幅に丸ごと入る枚数ずつ頁で出す（端で切れた札や、見えない横の送りを作らない）。◂ ▸ で頁を替える。

use super::link::{Link, SoilCand};
use super::{CalcMode, CalcView};
use crate::keys::{KeySpot, Spot};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::alike::Band;
use crate::views::map::parts::{face_tag, mark_span, thumb_box_in};
use crate::views::pairs::Defect;
use crate::widgets::{btn_link, btn_mini, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Div, FontWeight, SharedString, Stateful};

/// 画像の大きさ（論理 px。窓が低いときは小さくし、表と起点を広く残す）。
const TH: (f32, f32) = (104., 78.);
const TH_LOW: (f32, f32) = (84., 63.);
/// これより低い窓（論理 px）は小さい画像にする。
pub const LOW_H: f32 = 900.;
/// 札の間・帯の左右の余白・札の内側の余白と縁（論理 px。札の幅と入る枚数を決める）。
const GAP: f32 = 8.;
const PAD_X: f32 = 12.;
const CARD_IN: f32 = 6. * 2. + 2. * 2.;

/// 使い方の一言を見出しに出す帯の幅（論理 px）。
const HINT_W: f32 = 1120.;

/// 画像の大きさから札の幅（A と B の画像を横に 2 つ）。
fn card_w(th: (f32, f32)) -> f32 {
    th.0 * 2. + 4. + CARD_IN
}

/// 帯の幅に丸ごと入る札の数（1 枚は必ず出す）。
fn per_page(width: f32, th: (f32, f32)) -> usize {
    (((width - PAD_X * 2. + GAP) / (card_w(th) + GAP)).floor() as usize).max(1)
}

impl CalcView {
    /// 帯をたたんでいるか。
    fn dock_folded(&self, cx: &gpui::App) -> bool {
        pref::<bool>(cx, "calcDockFolded").unwrap_or(false)
    }

    /// 検査計の転写候補の帯（転写の見方で、計算するロットがあるときだけ）。
    pub fn cands_dock(&mut self, low: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.mode != CalcMode::Transfer || matches!(self.link(), Link::None) {
            return None;
        }
        let folded = self.dock_folded(cx);
        let shown_all = self.shown_cands(cx);
        let n = shown_all.len();
        let all = self.soil_cands().len();
        let img_only = crate::views::views(cx).pairs.read(cx).img_only();
        let loading = self.cands_loading() || matches!(self.link(), Link::Finding { .. });
        let me = cx.entity();
        let fold = btn_mini("calcDockFold", if folded { "開く ▴" } else { "たたむ ▾" })
            .tooltip(tip(if folded {
                "検査計の転写候補を開く"
            } else {
                "検査計の転写候補をたたむ（表と起点を広く見る）"
            }))
            .on_click(move |_, _, cx| {
                let f = me.read(cx).dock_folded(cx);
                set_pref(cx, "calcDockFolded", !f);
                me.update(cx, |_, cx| cx.notify());
            });
        let th = if low { TH_LOW } else { TH };
        // 頁: 帯の幅（初めの 1 回は測る前なので、窓の幅の代わりに大きめに見て 1 頁目）に入る枚数ずつ
        let per = per_page(if self.dock_w.get() > 0. { self.dock_w.get() } else { 1e4 }, th);
        let pages = n.div_ceil(per).max(1);
        self.dock_page = self.dock_page.min(pages - 1);
        let first = self.dock_page * per;
        let last = (first + per).min(n);
        let count = match (loading, img_only && n < all) {
            (true, _) => "読んでいます…".to_string(),
            (false, true) => format!("{n} / {all} 組"),
            (false, false) => format!("{n} 組"),
        };
        let count =
            if !loading && self.cands.iter().any(|c| c.rate.is_some()) { format!("{count}・一致率の高い順") } else { count };
        let pager = (!loading && !folded && pages > 1).then(|| {
            let step = |id: &'static str, label: &'static str, on: bool, d: isize, cx: &mut Context<Self>| {
                let me = cx.entity();
                btn_mini(id, label).when(!on, |b| b.opacity(0.4).cursor_default()).when(on, |b| {
                    b.on_click(move |_, _, cx| {
                        me.update(cx, |c, cx| {
                            c.dock_page = c.dock_page.saturating_add_signed(d);
                            cx.notify();
                        })
                    })
                })
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(4.))
                .child(step("calcDockPrev", "◂", first > 0, -1, cx).tooltip(tip("前の組")))
                .child(div().font_family(mono_font()).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!(
                    "{}–{} 組目",
                    first + 1,
                    last
                )))
                .child(step("calcDockNext", "▸", last < n, 1, cx).tooltip(tip("次の組")))
        });
        let only = crate::widgets::check_label("calcImgOnly", img_only, "画像ありのみ")
            .flex_none()
            .text_size(u(fs::SM))
            .tooltip(tip("基準と候補の両方に画像がある組だけ出す（「画像を見る」の転写候補と同じ設定）"))
            .on_click(|_, _, cx| {
                let p = crate::views::views(cx).pairs;
                p.update(cx, |p, cx| p.set_img_only(!p.img_only(), cx));
                crate::views::views(cx).calc.update(cx, |c, cx| {
                    c.dock_page = 0;
                    cx.notify();
                });
            });
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .px(u(12.))
            .py(u(6.))
            .child(div().flex_none().font_weight(FontWeight::BOLD).text_color(rgb(pal::XFER)).child("⇄ 検査計の転写候補"))
            .child(div().flex_none().font_family(mono_font()).text_color(rgb(pal::SUB)).child(count))
            .children(pager)
            .child(div().min_w_0().flex_1().overflow_hidden().children(self.link_line(cx)))
            // 使い方の一言は、帯が広いときだけ（狭いと検査データの行を削るので、札の説明〈tooltip〉に任せる）
            .when(!folded && n > 0 && self.dock_w.get() > HINT_W, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::SUB))
                        .child("押すと 基準 → 汚れ位置 A・候補 → B に入れて計算"),
                )
            })
            .child(only)
            .child(fold);
        let mut dock =
            div().id("calcDock").flex().flex_col().flex_none().bg(rgb(pal::PANE)).border_t_2().border_color(rgb(pal::XFER)).child(head);
        if folded {
            return Some(dock.into_any_element());
        }
        let body: AnyElement = if n == 0 && all > 0 && !loading {
            // 画像のある組が無い: 画像の無い組も出すボタン（1 手で）
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .px(u(12.))
                .pb(u(10.))
                .text_size(u(fs::SM))
                .text_color(rgb(pal::SUB))
                .child("基準と候補の両方に画像がある組はありません。")
                .child(
                    crate::widgets::btn("calcDockAll", format!("画像の無い組も出す（{all} 組）"))
                        .text_size(u(fs::SM))
                        .tooltip(tip("「画像ありのみ」を外す（「画像を見る」の転写候補と同じ設定）"))
                        .on_click(|_, _, cx| {
                            crate::views::views(cx).pairs.update(cx, |p, cx| p.set_img_only(false, cx));
                            crate::views::views(cx).calc.update(cx, |_, cx| cx.notify());
                        }),
                )
                .into_any_element()
        } else if n == 0 {
            let t = match self.link() {
                Link::Found { .. } if loading => "検査データの転写候補を読んでいます…",
                Link::Found { .. } => {
                    "このロットに転写候補（表と裏で幅方向の位置が近い欠陥の組）はありません。条件は「画像を見る」の転写候補と同じです"
                }
                Link::Finding { .. } => "検査データを探しています。見つかると、ここに組が画像つきで出ます",
                _ => "検査データが無いので、転写候補を出せません。汚れ位置 A・B は左の欄に打って入れます",
            };
            div().px(u(12.)).pb(u(10.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(t).into_any_element()
        } else {
            let lot = self.link().lot().map(|l| l.path.clone());
            let cards: Vec<Stateful<Div>> = (first..last)
                .map(|i| {
                    let c = shown_all[i].clone();
                    let used = self.cand_in_use(&c, cx);
                    self.cand_card(i, &c, used, lot.as_deref(), th, cx)
                })
                .collect();
            div()
                .id("calcDockList")
                .relative()
                .flex()
                .gap(u(GAP))
                .px(u(PAD_X))
                .pb(u(10.))
                .overflow_hidden()
                .child(crate::widgets::measure(self.dock_w.clone(), true, cx.entity_id()))
                .children(cards)
                .into_any_element()
        };
        dock = dock.child(body);
        Some(dock.into_any_element())
    }

    /// 組 1 つ（位置と B − A の見出し・基準 A と候補 B の画像・面と分類）。押すと A・B に入れて計算する。used: いま欄に入っている組。
    fn cand_card(&self, i: usize, c: &SoilCand, used: bool, lot: Option<&str>, th: (f32, f32), cx: &mut Context<Self>) -> Stateful<Div> {
        // 選んだ札・指した札は薄い青になるので、従の字は濃い灰で
        use crate::views::map::data::col::SUB_ON;
        let me = cx.entity();
        let who = cx.entity_id();
        let side = |tag: &'static str, d: &Defect, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .child(thumb_box_in(lot.map(|l| (l, "img")), d.img.as_deref(), th.0, th.1, false, who, cx).rounded(u(3.)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(3.))
                        .text_size(u(fs::XS))
                        .whitespace_nowrap()
                        .child(div().flex_none().font_weight(FontWeight::BOLD).text_color(rgb(pal::XFER)).child(tag))
                        .child(face_tag(&d.side, cx))
                        .child(mark_span(&d.kmark, &d.kcolor))
                        .child(div().min_w_0().overflow_hidden().text_color(rgb(SUB_ON)).child(d.kname.clone())),
                )
        };
        // 画像の一致率（右端。名前は説明に出す）
        let rate = c.rate.map(|t| {
            let b = Band::of(t);
            div()
                .id(SharedString::from(format!("calcCandSim{i}")))
                .tooltip(tip(format!(
                    "基準と候補の画像がどれだけ似ているか: {t}%（{}）。上の表の一致率〈転写距離の一致〉とは別の数",
                    b.name()
                )))
                .ml_auto()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(if b == Band::Far { SUB_ON } else { b.ink() }))
                .child(format!("画像一致 {t}%"))
        });
        div()
            .id(SharedString::from(format!("calcCand{i}")))
            .key_spot(SharedString::from(format!("calcCand{i}")), Spot::default())
            .flex()
            .flex_col()
            .flex_none()
            .w(u(card_w(th)))
            .gap(u(4.))
            .p(u(6.))
            .rounded(u(6.))
            .border_2()
            .border_color(rgb(if used { pal::ACC } else { pal::LINE }))
            .bg(rgb(if used { pal::ACCBG } else { pal::PANE }))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(pal::ACC)).bg(rgb(pal::ACCBG)))
            .tooltip(tip(format!(
                "汚れ位置 A {:.2} m（基準の欠陥）・B {:.2} m（候補の欠陥）を入れて計算する。幅差 {:+.1} mm",
                c.a, c.b, c.dx
            )))
            .on_click(move |_, w, cx| me.update(cx, |me, cx| me.pick_cand(i, w, cx)))
            // 見出しは 2 段（位置の組を大きく、B − A か「入力中」を下に小さく。狭い札でも切れない）
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(4.))
                    .font_family(mono_font())
                    .whitespace_nowrap()
                    .child(div().font_weight(FontWeight::BOLD).child(format!("{:.2} → {:.2}", c.a, c.b)))
                    .child(div().text_size(u(fs::XS)).text_color(rgb(SUB_ON)).child("m")),
            )
            .child(
                div()
                    .flex()
                    .mt(u(-4.))
                    .text_size(u(fs::SM))
                    .whitespace_nowrap()
                    .child(if used {
                        div().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child("✓ A・B に入力中")
                    } else {
                        div().font_family(mono_font()).text_color(rgb(SUB_ON)).child(format!("B−A {:+.2}", c.dy()))
                    })
                    .children(rate),
            )
            .child(div().flex().items_center().gap(u(4.)).child(side("A", &c.base, cx)).child(side("B", &c.cand, cx)))
    }
}

impl CalcView {
    /// どの検査データの候補か（帯の見出しの 1 行）: 見つかった「▣ LS3 2026/10/25 22:03・画像を見る ▸」（同じロット番号の検査が
    /// 何回かあれば、ほかの回へ替える）、探している・見つからない・探せないの字。結び付けが無ければ None。
    pub fn link_line(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line =
            |s: String| div().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(s);
        let el = match self.link().clone() {
            Link::None => return None,
            Link::Finding { lot_no } => line(format!("⟳ 検査データから {lot_no} を探しています…")).into_any_element(),
            Link::NotFound { lot_no, scanned, complete, range } => line(format!(
                "検査データに {lot_no} は見つかりません（{range}・{scanned} ロットを見ました{}）",
                if complete { "" } else { "。上限で止めました" }
            ))
            .id("calcLinkNone")
            .tooltip(tip("設定の設備の置き場の下で、条件の「ロットNo」が同じロットを探しました"))
            .into_any_element(),
            Link::Failed { message, .. } => line(format!("検査データを探せません: {message}")).into_any_element(),
            Link::Found { lots, sel, .. } => {
                let me = cx.entity();
                let l = &lots[sel];
                let open = crate::model::model(cx).read(cx).lot.as_ref().is_some_and(|x| x.path == l.path);
                let m = me.clone();
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(fs::SM))
                    .whitespace_nowrap()
                    .child(div().flex_none().text_color(rgb(pal::SUB)).child("▣ 検査データ"))
                    .child(div().flex_none().font_family(mono_font()).font_weight(FontWeight::BOLD).child(l.label()))
                    .child(if open {
                        div().flex_none().text_color(rgb(pal::SUB)).child("（開いているロット）").into_any_element()
                    } else {
                        btn_link("calcLinkOpen", "画像を見るで開く ▸")
                            .flex_none()
                            .text_size(u(fs::SM))
                            .tooltip(tip("このロットを「画像を見る」で開く（欠陥の画像を大きく見る・比べる）"))
                            .on_click(move |_, _, cx| m.update(cx, |c, cx| c.open_linked(cx)))
                            .into_any_element()
                    });
                // 同じロット番号の検査が何回かあれば、ほかの回へ替える
                for (i, o) in lots.iter().enumerate().filter(|(i, _)| *i != sel) {
                    let m = me.clone();
                    row = row.child(
                        btn_link(SharedString::from(format!("calcLinkAlt{i}")), format!("{} の回に替える", o.label()))
                            .flex_none()
                            .text_size(u(fs::SM))
                            .tooltip(tip("同じロット番号を別の回にも検査しています。その回の転写候補を出す"))
                            .on_click(move |_, _, cx| m.update(cx, |c, cx| c.select_link(i, cx))),
                    );
                }
                row.into_any_element()
            }
        };
        Some(el)
    }
}
