//! 起点の 2D（LotScope の 3D「計算の考え方」の代わり）: 工程を左から右へ並べた帯。
//!
//! 転写: 汚れが出た工程（起点）ごとに 1 行。起点から発見設備までの工程を並べ、各工程での汚れの間隔（spacing_m）を書く。
//! 右端の間隔が予測の転写距離で、実転写距離（B − A）との一致率（小さい方 ÷ 大きい方）を棒と % で見せる（許容の線より右なら一致）。
//! ピッチ: 工程ごとの入側・出側のピッチと候補ロールの数を、工程の順に並べる。

use super::data;
use super::{CalcMode, CalcView};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{flag, tip, Tone};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, Context, Div, FontWeight, SharedString};
use serde_json::Value;

/// 一致率の棒の幅（0〜100 %）。
const BAR_W: f32 = 120.;

fn section(title: &'static str, sub: &'static str) -> Div {
    div().flex().flex_col().gap(u(6.)).px(u(10.)).py(u(10.)).border_t_1().border_color(rgb(pal::LINE)).child(
        div()
            .flex()
            .items_baseline()
            .gap(u(8.))
            .child(div().font_weight(FontWeight::BOLD).child(title))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(sub)),
    )
}

/// 工程の札 1 つ（番号と設備・下に値。tag: 起点・発見・AN）。
fn chip(no: String, eq: String, value: String, tag: Option<(&'static str, Tone)>, line: u32, strong: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .px(u(6.))
        .py(u(2.))
        .rounded(u(4.))
        .bg(rgb(pal::PANE))
        .border_color(rgb(line))
        .map(|d| if strong { d.border_2() } else { d.border_1() })
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(4.))
                .text_size(u(fs::XS))
                .whitespace_nowrap()
                .child(div().font_weight(FontWeight::BOLD).child(format!("No.{no} {eq}")))
                .children(tag.map(|(t, tone)| flag(t, tone))),
        )
        .child(div().font_family(mono_font()).text_size(u(fs::SM)).whitespace_nowrap().child(value))
}

fn arrow() -> Div {
    div().flex_none().text_color(rgb(pal::FAINT)).child("→")
}

impl CalcView {
    /// 起点の 2D（転写）・工程ごとのピッチ（ピッチ）。答えが無ければ何も出さない。
    pub fn origins_el(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.result.clone() else { return div().into_any_element() };
        if self.mode == CalcMode::Pitch {
            return self.pitch_band(&r).into_any_element();
        }
        let Some(origins) = r["origins"].as_object() else { return div().into_any_element() };
        let mut list: Vec<&Value> = origins.values().collect();
        list.sort_by_key(|o| data::num(o.get("no")).map(|v| v as i64).unwrap_or(i64::MAX));
        let likely = data::text(r.get("likely_origin_no"));
        let ready = r["soil_positions_ready"] == true;
        let tol = self.input_num(&self.tol, _cx).unwrap_or(5.0).max(0.001);
        let mut sec = section(
            "起点ごとの転写距離",
            "汚れが出た工程（起点）から発見設備まで、工程を左から右へ。値は各工程での汚れの間隔（m）。右端が予測の転写距離",
        );
        if let Some(hint) = self.soil_hint(ready, "汚れ位置 A・B を入れると、予測と実転写距離の一致率を比べます", _cx)
        {
            sec = sec.child(div().text_size(u(fs::SM)).text_color(rgb(pal::WARN_INK)).child(hint));
        }
        for (oi, o) in list.into_iter().enumerate() {
            let no = data::text(o.get("no"));
            let is_likely = ready && no == likely;
            let matched = o["match"] == true;
            let rate = data::num(o.get("agreement_percent"));
            let over =
                data::over_tol(data::num(o.get("predicted_m")), data::num(r.get("actual_transfer_distance_m")), tol).filter(|_| !matched);
            // 左: 起点の名前と判定
            let head = div()
                .flex()
                .flex_col()
                .flex_none()
                .w(u(120.))
                .gap(u(2.))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(pal::TXT))
                        .whitespace_nowrap()
                        .child(format!("起点 No.{no} {}", data::text(o.get("equipment")))),
                )
                .child(div().flex().gap(u(4.)).when(is_likely, |d| d.child(flag("最有力", Tone::Warn))).when(ready, |d| {
                    d.child(match matched {
                        true => flag("一致", Tone::Ok),
                        _ => flag("許容外", Tone::Plain),
                    })
                }));
            // 中: 予測と一致率の棒（許容の線: 100 − 誤差 %）
            let pred = data::fmt_num(data::num(o.get("predicted_m")), 3);
            let fill = rate.map(|e| (e.clamp(0.0, 100.0) / 100.0 * BAR_W as f64) as f32).unwrap_or(0.);
            // 許容の境の一致率: 予測が短い側は 100−誤差、長い側は 100÷(1＋誤差)（一致率は「小さい方 ÷ 大きい方」なので、向きで違う）
            let long = data::num(o.get("predicted_m")) > data::num(r.get("actual_transfer_distance_m"));
            let edge = if long { 100.0 / (1.0 + tol / 100.0) } else { 100.0 - tol };
            let mark = (edge.clamp(0.0, 100.0) / 100.0 * BAR_W as f64) as f32;
            let metric = div()
                .flex()
                .flex_col()
                .flex_none()
                .w(u(196.))
                .gap(u(2.))
                .text_size(u(fs::SM))
                .child(
                    div()
                        .flex()
                        .gap(u(4.))
                        .child(div().text_color(rgb(pal::SUB)).child("予測"))
                        .child(div().font_family(mono_font()).font_weight(FontWeight::BOLD).child(if pred.is_empty() {
                            "-".into()
                        } else {
                            format!("{pred} m")
                        }))
                        .children(over.filter(|_| is_likely).map(|g| {
                            // 最有力でも一致ではないとき、許容まであといくつかを、棒の線の上（予測と同じ行）に書く
                            div()
                                .text_color(rgb(pal::AMBER_INK))
                                .font_weight(FontWeight::BOLD)
                                .whitespace_nowrap()
                                .child(format!("許容まで {g} %"))
                        })),
                )
                .when(ready, |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!("calcErr-{oi}")))
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .tooltip(tip(format!(
                                "一致率 = 予測と実転写距離の小さい方 ÷ 大きい方。縦の線より右（誤差 {} % の中）なら一致",
                                data::fmt_num(Some(tol), 2)
                            )))
                            .child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .w(px(BAR_W))
                                    .h(u(8.))
                                    .rounded(u(2.))
                                    .bg(rgb(pal::LINE2))
                                    .child(div().absolute().left_0().top_0().h_full().w(px(fill)).rounded(u(2.)).bg(rgb(if matched {
                                        pal::OK
                                    } else {
                                        pal::AMBER
                                    })))
                                    .child(div().absolute().top(px(-2.)).left(px(mark)).w(px(2.)).h(u(12.)).bg(rgb(pal::TXT))),
                            )
                            .child(div().font_family(mono_font()).text_size(u(fs::XS)).child(format!("{} %", data::fmt_num(rate, 1)))),
                    )
                });
            // 右: 工程の帯
            let steps = o["steps"].as_array().cloned().unwrap_or_default();
            let mut band = div().flex().flex_wrap().items_center().gap(u(4.)).flex_1().min_w_0();
            for (i, s) in steps.iter().enumerate() {
                if i > 0 {
                    band = band.child(arrow());
                }
                let tag = if s["is_origin"] == true {
                    Some(("起点", Tone::Info))
                } else if s["is_found"] == true {
                    Some(("発見", Tone::Alert))
                } else if s["annealing"] == true {
                    Some(("AN", Tone::Plain))
                } else {
                    None
                };
                let line = if s["is_origin"] == true {
                    pal::ACC
                } else if s["is_found"] == true {
                    pal::FOUND
                } else {
                    pal::LINE
                };
                band = band.child(chip(
                    data::text(s.get("no")),
                    data::text(s.get("equipment")),
                    format!("{} m", data::fmt_num(data::num(s.get("spacing_m")), 3)),
                    tag,
                    line,
                    s["is_origin"] == true || s["is_found"] == true,
                ));
            }
            sec = sec.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .px(u(8.))
                    .py(u(6.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(if is_likely { pal::AMBER } else { pal::LINE }))
                    .bg(rgb(if is_likely { pal::AMBER_SOFT } else { pal::SURFACE_2 }))
                    .child(head)
                    .child(metric)
                    .child(band),
            );
        }
        sec.into_any_element()
    }

    /// 工程ごとのピッチ（入側・出側）と候補ロールの数を工程の順に。
    fn pitch_band(&self, r: &Value) -> Div {
        let procs = r["processes"].as_array().cloned().unwrap_or_default();
        let found = self.found.as_deref().and_then(data::found_no);
        let mut band = div().flex().flex_wrap().items_center().gap(u(4.));
        for (i, p) in procs.iter().enumerate() {
            if i > 0 {
                band = band.child(arrow());
            }
            let n = p["roll_candidates"].as_array().map_or(0, Vec::len);
            let is_found = found.is_some_and(|f| data::text(p.get("no")) == f.to_string());
            let tag = if is_found {
                Some(("発見", Tone::Alert))
            } else if n > 0 {
                Some(("候補", Tone::Ok))
            } else {
                None
            };
            band = band.child(
                chip(
                    data::text(p.get("no")),
                    data::text(p.get("equipment")),
                    format!(
                        "入 {} ／ 出 {} mm",
                        or_dash(data::fmt_num(data::num(p.get("pitch_in_mm")), 0)),
                        or_dash(data::fmt_num(data::num(p.get("pitch_out_mm")), 0))
                    ),
                    tag,
                    if is_found {
                        pal::FOUND
                    } else if n > 0 {
                        pal::PITCH
                    } else {
                        pal::LINE
                    },
                    is_found || n > 0,
                )
                .when(n > 0, |d| {
                    let names = data::cand_texts(p);
                    let more = if names.len() > 1 { format!(" ほか {} 本", names.len() - 1) } else { String::new() };
                    d.child(
                        div()
                            .text_size(u(fs::XS))
                            .text_color(rgb(pal::OK_INK))
                            .whitespace_nowrap()
                            .child(format!("候補 {}{more}", names.first().cloned().unwrap_or_default())),
                    )
                }),
            );
        }
        section(
            "工程ごとのロールのピッチ",
            "発見ピッチを板厚の比で各工程に戻した値（mm）。候補はロールマスタの径が ピッチ÷π の誤差の中に入るロール",
        )
        .child(band)
    }
}

fn or_dash(s: String) -> String {
    if s.is_empty() {
        "-".into()
    } else {
        s
    }
}
