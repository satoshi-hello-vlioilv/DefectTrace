//! ロットNo で探す（木の絞込は読み込んだ日のロットだけを見るので、まだ開いていない日のロットはここで引く）。
//!
//! 中身の逆引き（/api/findlot。dt_core::findlot）に、新しい順に全部の設備を探させる。1 件ならそのまま開き、2 件以上（同じロットを
//! 別の設備・別の回で検査した）なら並べて選ばせる。直近（findlot::RECENT_DAYS 日）に無ければ、1 年まで広げて探せる。

use super::{dir_label, TreeView};
use crate::api::api;
use crate::keys::{KeySpot, Spot};
use crate::model::{model, Lot};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::calc::link::InspLot;
use crate::widgets::{btn_link, btn_mini};
use dt_core::findlot::{norm, HITS, RECENT_DAYS};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, FontWeight, SharedString, Window};
use serde_json::json;

/// 「広げて探す」の日数と、読むロットの上限。
const WIDE_DAYS: u64 = 366;
const WIDE_LOTS: usize = 30_000;
/// 見つけた並びの高さの上限（これより多ければ中で送る。下の木を押し出さない）。5 行半（続きがあると見て分かる）。
const LIST_H: f32 = 152.0;

/// 探す様子。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Find {
    #[default]
    None,
    /// 探している（days: 直近の何日か）
    Asking {
        no: String,
        days: u64,
    },
    /// 見つかった（新しい順。more: 数の上限で止めた）
    Found {
        no: String,
        lots: Vec<InspLot>,
        more: bool,
    },
    /// 無い（complete: 範囲を見終えた。false は読む数の上限で止めた）
    NotFound {
        no: String,
        days: u64,
        scanned: u64,
        complete: bool,
    },
    Failed {
        no: String,
        why: String,
    },
}

impl TreeView {
    /// 探す（ロットNo の一部でもよい。days: 直近の何日を見るか・all: 近い日で止めずに全部の回を並べる）。答えを待つ間に字を変えたら捨てる。
    pub(super) fn find(&mut self, no: String, days: u64, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let no = no.trim().to_string();
        if norm(&no).is_empty() {
            return;
        }
        let mut body = json!({"lot_no": no, "part": true, "all": all});
        if days > RECENT_DAYS {
            let from = chrono::Local::now().date_naive() - chrono::Days::new(days);
            body["from"] = json!(from.format("%Y-%m-%d").to_string());
            body["max_lots"] = json!(WIDE_LOTS);
        }
        self.find = Find::Asking { no: no.clone(), days };
        cx.notify();
        // 共有フォルダを読むので何十秒も掛かることがある（専用の糸で待つ）
        let t = api(cx).send_long(cx, "POST", "/api/findlot", body);
        self.find_task = Some(cx.spawn_in(window, async move |this, cx| {
            let r = t.await;
            let _ = this.update_in(cx, |me, window, cx| {
                me.find = match r {
                    Err(why) => Find::Failed { no, why },
                    Ok(v) => {
                        let mut lots: Vec<InspLot> = v["lots"].as_array().into_iter().flatten().map(InspLot::parse).collect();
                        match lots.len() {
                            0 => Find::NotFound { no, days, scanned: v["scanned"].as_u64().unwrap_or(0), complete: v["complete"] == true },
                            1 if !all => return me.open_found(lots.remove(0), window, cx),
                            n => Find::Found { no, lots, more: n >= HITS },
                        }
                    }
                };
                cx.notify();
            });
        }));
    }

    /// やめる・畳む（続いている問い合わせの答えは捨てる）。
    pub(super) fn find_clear(&mut self, cx: &mut Context<Self>) {
        self.find = Find::None;
        self.find_task = None;
        cx.notify();
    }

    /// 見つけたロットを開く（絞込の字は消し、木はそのロットまで開いて示す〈LotOpened〉）。
    fn open_found(&mut self, l: InspLot, window: &mut Window, cx: &mut Context<Self>) {
        self.find_clear(cx);
        self.filter.update(cx, |s, cx| s.set_value("", window, cx));
        let lot = Lot::from_path(&l.path, &l.eq);
        model(cx).update(cx, |m, cx| {
            m.set_status(format!("{} を開きました", l.label()), false, cx);
            m.open_lot(lot, cx)
        });
    }

    /// 探す様子・見つかったロットの並び（探していなければ None）。
    pub(super) fn find_result(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = |t: String| div().text_size(u(fs::SM)).line_height(u(16.)).child(t);
        let mut d = div().id("findResult").flex().flex_col().gap(u(4.)).px(u(8.)).py(u(6.)).rounded(u(4.)).border_1();
        d = match &self.find {
            Find::None => return None,
            Find::Asking { no, days } => d.border_color(rgb(pal::LINE)).bg(rgb(pal::ACCBG)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_1().min_w_0().child(line(format!("{no} を探しています…（直近 {days} 日）"))))
                    .child(btn_mini("findStop", "やめる").on_click(cx.listener(|me, _, _, cx| me.find_clear(cx)))),
            ),
            Find::Found { no, lots, more } => d
                .border_color(rgb(pal::ACC))
                .bg(rgb(pal::ACCBG))
                .child(
                    line(match more {
                        true => format!("{no} の新しい方から {} 件。開く検査を選んでください", lots.len()),
                        _ => format!("{no} は {} 件あります。開く検査を選んでください", lots.len()),
                    })
                    .font_weight(FontWeight::BOLD),
                )
                .child(div().id("findHits").flex().flex_col().gap(u(4.)).max_h(u(LIST_H)).overflow_y_scroll().children(
                    lots.iter().enumerate().map(|(i, l)| {
                        let l2 = l.clone();
                        div()
                            .id(SharedString::from(format!("findHit-{i}")))
                            .key_spot(SharedString::from(format!("findHit-{i}")), Spot::default())
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(u(8.))
                            .px(u(6.))
                            .h(u(24.))
                            .rounded(u(3.))
                            .border_1()
                            .border_color(rgb(pal::LINE))
                            .bg(rgb(pal::PANE))
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|s| s.border_color(rgb(pal::ACC)))
                            .on_click(cx.listener(move |me, _, w, cx| me.open_found(l2.clone(), w, cx)))
                            .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(l.eq.clone()))
                            .child(dir_label(l.name.get(..10).unwrap_or("")))
                            .child(div().font_family(mono_font()).child(l.time.get(..5).unwrap_or("").to_string()))
                            // 番号の一部で探したときは、どのロットかも出す
                            .when(norm(&l.lot_no) != norm(no), |d| {
                                d.child(div().font_family(mono_font()).text_color(rgb(pal::SUB)).child(l.lot_no.clone()))
                            })
                    }),
                )),
            Find::NotFound { no, days, scanned, complete } => {
                let (no2, days) = (no.clone(), *days);
                d.border_color(rgb(pal::AMBER))
                    .bg(rgb(pal::AMBER_SOFT))
                    .text_color(rgb(pal::AMBER_INK))
                    .child(line(format!("{no} は見つかりません")).font_weight(FontWeight::BOLD))
                    .child(line(if *complete {
                        format!("直近 {days} 日の {scanned} ロットには無し")
                    } else {
                        format!("新しい方から {scanned} ロットまで見て止めました")
                    }))
                    .when(days < WIDE_DAYS, |d| {
                        d.child(
                            div().flex().child(
                                btn_mini("findWide", "1 年前まで広げて探す")
                                    .on_click(cx.listener(move |me, _, w, cx| me.find(no2.clone(), WIDE_DAYS, false, w, cx))),
                            ),
                        )
                    })
            }
            Find::Failed { no, why } => {
                let no2 = no.clone();
                d.border_color(rgb(pal::DANGER_LINE))
                    .bg(rgb(pal::DANGER_BG))
                    .text_color(rgb(pal::NG))
                    .child(line(format!("{no} を探せませんでした: {why}")))
                    .child(
                        div().flex().child(
                            btn_link("findAgain", "もう一度探す")
                                .on_click(cx.listener(move |me, _, w, cx| me.find(no2.clone(), RECENT_DAYS, false, w, cx))),
                        ),
                    )
            }
        };
        Some(d.into_any_element())
    }
}
