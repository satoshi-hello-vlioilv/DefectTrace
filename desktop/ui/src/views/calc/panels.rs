//! 左の欄の部品: 基本情報（取り込んだロットの項目。直さない）・解析条件（発見設備・発見板厚・発見ピッチ・汚れ位置 A/B・誤差）・
//! 結果（実転写距離・一致工程数・最有力の起点／合うロールの数）。

use super::{data, CalcMode, CalcView};
use crate::keys::{KeySpot, Spot};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_link, flag, select_box, select_field, select_opt, tip, Tone};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Div, Entity, FontWeight, Window};
use gpui_component::input::InputState;
use serde_json::Value;

/// 項目 1 つ（小さい名前の下に値）。
fn kv(label: &'static str, value: String, unit: &'static str, tag: Option<&'static str>) -> Div {
    div()
        .flex()
        .flex_col()
        .w(gpui::relative(0.5))
        .min_w_0()
        .py(u(3.))
        .pr(u(6.))
        .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(label))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(u(3.))
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_weight(FontWeight::BOLD)
                        .child(if value.is_empty() { "-".to_string() } else { value }),
                )
                .when(!unit.is_empty(), |d| d.child(div().flex_none().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(unit)))
                .children(tag.map(|t| flag(t, Tone::Plain))),
        )
}

/// 条件の 1 行（名前・欄・単位）。
fn cond_row(label: &'static str, field: impl IntoElement, unit: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(6.))
        .child(div().w(u(78.)).flex_none().text_color(rgb(pal::SUB)).child(label))
        .child(div().flex_1().min_w_0().child(field))
        .when(!unit.is_empty(), |d| d.child(div().w(u(22.)).flex_none().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(unit)))
}

fn num_field(e: &Entity<InputState>) -> impl IntoElement {
    use gpui_component::Sizable;
    crate::widgets::field(e, gpui_component::input::Input::new(e).small())
}

impl CalcView {
    /// 基本情報（取り込んだロットの項目。ここでは直さない）。札 1 枚（置き場を組み替えるときの部品 `Part::Basic`）。
    /// 既定の置き場では、検索の札の下に要約だけを入れる（`basic_summary`）。
    pub fn basic_el(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // ② 何のロットか: 済めば要約（材質・寸法・用途。2 行まで）に畳む。開くとロットNo・取り込みの知らせ・「詳しく」
        let ready = self.lot_ready();
        let open = ready && self.steps_open[2];
        let sum = if open { vec![] } else { self.step2_summary() };
        let card = self.step_card(2, None, sum, None, ready.then_some(open), cx);
        match self.basic_summary(cx).filter(|_| open) {
            Some(b) => card.child(div().px(u(10.)).py(u(8.)).child(b)).into_any_element(),
            None => card.into_any_element(),
        }
    }

    /// 何のロットを計算しているか: 要約（ロットNo・材質・寸法と、取り込みの知らせ 1 行）と、「詳しく」で開く全部の項目。
    /// ロットを取り込んでいなければ None。
    pub fn basic_summary(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        // 取り込みの知らせ（1 行。どこから・何時は見出しの道筋と字の説明に）
        let rep_el = self.report.clone().filter(|_| self.lot.is_some()).map(|r| self.report_panel(r, true, cx));
        let l = self.lot.as_ref()?;
        let t = |k: &str| data::text(l.get(k));
        let n = |k: &str, d: u8| data::fmt_num(data::num(l.get(k)), d);
        let (dens, dsrc) = match &self.result {
            Some(r) => (data::fmt_num(data::num(r.get("density")), 3), r["density_source"].as_str() == Some("default")),
            None => (n("density", 3), false),
        };
        let dash = |s: String| if s.is_empty() { "-".to_string() } else { s };
        let lot_no = dash(t("lot_no"));
        let mat = [t("material"), t("temper")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        let size = format!("{} × {} × {} mm", dash(n("product_thickness", 3)), dash(n("product_width", 1)), dash(n("product_length", 1)));
        let open = self.basic_open;
        let me = cx.entity();
        let toggle = btn_link("calcBasicMore", if open { "たたむ ▴" } else { "詳しく ▾" })
            .flex_none()
            .text_size(u(fs::SM))
            .tooltip(tip("検査No・鋳造No・指図・比重・用途など、取り込んだ項目を全部出す"))
            .on_click(move |_, _, cx| {
                me.update(cx, |c, cx| {
                    c.basic_open = !c.basic_open;
                    cx.notify();
                })
            });
        let mut out = div()
            .flex()
            .flex_col()
            .gap(u(2.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(8.))
                    .min_w_0()
                    .child(div().flex_none().font_family(mono_font()).font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child(lot_no))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(dash(mat)))
                    .child(div().flex_1())
                    .child(toggle),
            )
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!("厚さ × 幅 × 長さ　{size}")))
            .children(rep_el.map(|r| r.mt(u(4.))));
        if open {
            out = out.child(
                div()
                    .flex()
                    .flex_wrap()
                    .mt(u(4.))
                    .pt(u(4.))
                    .border_t_1()
                    .border_color(rgb(pal::LINE2))
                    .text_size(u(fs::SM))
                    .child(kv("検査No", t("inspection_no"), "", None))
                    .child(kv("鋳造No", t("casting_no"), "", None))
                    .child(kv("指図（オーダーNo）", t("order_no"), "", None))
                    .child(kv("材質", t("material"), "", None))
                    .child(kv("調質", t("temper"), "", None))
                    .child(kv("製品の厚さ", n("product_thickness", 3), "mm", None))
                    .child(kv("製品の幅", n("product_width", 1), "mm", None))
                    .child(kv("製品の長さ", n("product_length", 1), "mm", None))
                    .child(kv("比重", dens, "", dsrc.then_some("既定")))
                    .child(kv("用途コード", t("use_code"), "", None))
                    .child(kv("用途名称", t("use_name"), "", None)),
            );
        }
        Some(out)
    }

    /// 発見設備の選ぶ欄（工程から。実績の無い工程は選べない）。
    fn found_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let label = |me: &CalcView, v: &str| {
            let eq = v.split_once(':').map(|x| x.1).unwrap_or(v);
            format!("{}{}", v.replacen(':', ": ", 1), if me.has_meter(eq) { "　◉ 検査計" } else { "" })
        };
        let cur = self.found.clone().unwrap_or_default();
        let shown = if cur.is_empty() { "引くと選べます".to_string() } else { label(self, &cur) };
        let me = cx.entity();
        let (m1, m2) = (me.clone(), me.clone());
        let trigger = select_box("calcFound", shown, 158., self.found_open)
            .tooltip(tip("汚れを見つけた設備。既定は、実績の設備のうち検査計のある最後の設備（設備マスタの「検査計」）。手ではどの実績の設備でも選べます"))
            .on_click(move |_, _, cx| {
                m1.update(cx, |c, cx| {
                    c.found_open = !c.found_open && !c.rows.is_empty();
                    cx.notify();
                })
            });
        let opts: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !data::text(r.get("equipment")).trim().is_empty())
            .map(|(i, r)| {
                let v = data::found_value(r);
                let ok = data::has_result(r);
                let text = format!("{}{}", label(self, &v), if ok { "" } else { "（未実績）" });
                let o = select_opt(("calcFoundOpt", i), text, v == cur);
                if ok {
                    let me = me.clone();
                    o.on_click(move |_, _, cx| {
                        me.update(cx, |c, cx| {
                            c.found = Some(v.clone());
                            c.found_manual = true;
                            c.found_open = false;
                            c.schedule_recalc(cx);
                            cx.notify();
                        })
                    })
                } else {
                    o.text_color(rgb(pal::FAINT)).cursor_default()
                }
            })
            .collect();
        select_field(window, trigger, self.found_open, "calcFoundList", 220., opts, move |_, cx| {
            m2.update(cx, |c, cx| {
                c.found_open = false;
                cx.notify();
            })
        })
    }

    /// 解析条件（直すとすぐ計算し直す）。見方（転写・ピッチ）で使う欄だけを出す（値は保つ）。
    pub fn conditions_el(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sub = format!("{}の条件・直すとすぐ計算", if self.mode == CalcMode::Pitch { "ピッチ" } else { "転写" });
        let found_t = self
            .result
            .as_ref()
            .map(|r| data::fmt_num(data::num(r.get("found_thickness_mm")), 3))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "-".into());
        // 検査の設備（DefectTrace で開いているロットの設備）を発見設備にする近道
        let me = cx.entity();
        let eq = super::open_lot_equipment(cx);
        let shortcut = eq.and_then(|eq| {
            let i = self.row_of_equipment(&eq)?;
            let v = data::found_value(&self.rows[i]);
            (self.found.as_deref() != Some(v.as_str())).then(|| {
                btn_link("calcFoundEq", format!("検査の設備 {eq}（No.{}）を発見設備にする", data::text(self.rows[i].get("no"))))
                    .text_size(u(fs::SM))
                    .tooltip(tip("DefectTrace で開いているロットの設備名と同じ工程を、発見設備にします"))
                    .on_click(move |_, _, cx| {
                        me.update(cx, |c, cx| {
                            c.set_found_equipment(&eq, cx);
                        })
                    })
            })
        });
        // 汚れ位置 A/B の出どころ（転写候補の組から入れた等）。出すときは行の間を詰め、1280 の高さでも ④ 結果を押し出さない
        let src = (self.mode != CalcMode::Pitch).then(|| self.soil_source(cx)).flatten();
        let mut body = div()
            .flex()
            .flex_col()
            .gap(u(if src.is_some() { 4. } else { 6. }))
            .p(u(10.))
            .child(cond_row("発見設備", self.found_field(window, cx), ""))
            .children(shortcut.map(|s| div().pl(u(84.)).child(s)))
            .child(cond_row("発見板厚", div().font_family(mono_font()).font_weight(FontWeight::BOLD).child(found_t), "mm"));
        if self.mode == CalcMode::Pitch {
            body = body.child(cond_row("発見ピッチ", num_field(&self.pitch), "mm"));
        } else {
            body = body.child(cond_row("汚れ位置 A", num_field(&self.soil_a), "m")).child(cond_row(
                "汚れ位置 B",
                num_field(&self.soil_b),
                "m",
            ));
            // 入れた出どころ（A・B の下に小さく 1 行。手で直すと消える）
            body = body.children(src.map(|s| {
                div()
                    .id("calcSoilSrc")
                    .mt(u(-2.))
                    .text_size(u(fs::XS))
                    .text_color(rgb(pal::SUB))
                    .tooltip(tip("汚れ位置 A・B を入れた所。欄を手で直すと消えます"))
                    .child(format!("← {s}"))
            }));
        }
        body = body.child(cond_row("誤差", num_field(&self.tol), "%"));
        // ③ 解析条件は畳まない（汚れ位置 A/B を直すのに段を開く手を増やさない）
        self.step_card(3, Some(sub), vec![], None, None, cx)
            .child(div().border_t_1().border_color(rgb(pal::LINE2)).child(body))
            .into_any_element()
    }

    /// 結果（見方ごとの要点）。
    pub fn summary_el(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        // ④ 結果: ロットがあれば開く（無ければ見出しと「出ます」の字だけ）
        if self.lot.is_none() {
            // ロットを引かずにピッチだけで比べているときは、その結果を言う（右の表と食い違わない）
            let line = match self.compare.as_ref().filter(|_| self.mode == CalcMode::Pitch) {
                Some(c) => {
                    let hit: Vec<_> = c.groups.iter().filter(|g| g.hits > 0).collect();
                    format!("合うロール {} 本・{} 設備（右に一覧）", hit.iter().map(|g| g.hits).sum::<usize>(), hit.len())
                }
                None => "ロットを引いて条件を入れると出ます".into(),
            };
            return self.step_card(4, None, vec![line], None, None, _cx).into_any_element();
        }
        let body = self.result_body(_cx);
        self.step_card(4, None, vec![], None, None, _cx)
            .child(div().border_t_1().border_color(rgb(pal::LINE2)).child(body))
            .into_any_element()
    }

    /// 結果の中身（引いている間は、前のロットの値と分かる札を上に置き、値を薄くする）。
    pub(super) fn result_body(&mut self, cx: &mut Context<Self>) -> Div {
        let body = self.result_inner(cx);
        match self.stale_lot() {
            Some(no) => div()
                .flex()
                .flex_col()
                .child(div().px(u(10.)).pt(u(8.)).child(super::stale_note(&no, false)))
                .child(body.opacity(super::STALE_OPACITY)),
            None => body,
        }
    }

    fn result_inner(&mut self, cx: &mut Context<Self>) -> Div {
        let tile = |label: &'static str, value: String, unit: &'static str, big: bool| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .px(u(8.))
                .py(u(6.))
                .rounded(u(4.))
                .bg(rgb(pal::SURFACE_2))
                .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(label))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(u(3.))
                        .child(
                            div()
                                .font_family(mono_font())
                                .font_weight(FontWeight::BOLD)
                                .text_size(u(if big { 20. } else { fs::LG }))
                                .text_color(rgb(pal::TXT))
                                .child(value),
                        )
                        .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(unit)),
                )
        };
        let mut body = div().flex().flex_col().gap(u(6.)).p(u(10.));
        if let Some(e) = &self.calc_err {
            body = body.child(
                div()
                    .p(u(8.))
                    .rounded(u(4.))
                    .bg(rgb(pal::DANGER_BG))
                    .border_1()
                    .border_color(rgb(pal::DANGER_LINE))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::DANGER))
                    .child(format!("⚠ 計算できません: {e}")),
            );
        }
        let Some(r) = &self.result else {
            return body.child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("工程を取り込むと、ここに計算の結果が出ます"));
        };
        let procs = r["processes"].as_array().cloned().unwrap_or_default();
        if self.mode == CalcMode::Transfer {
            let ready = r["soil_positions_ready"] == true;
            let actual = if ready { data::fmt_num(data::num(r.get("actual_transfer_distance_m")), 3) } else { "-".into() };
            let matches = procs.iter().filter(|p| p["transfer_match"] == true).count();
            body = body.child(div().flex().gap(u(6.)).child(tile("実転写距離（B − A）", actual, "m", true)).child(tile(
                "一致工程数",
                matches.to_string(),
                "工程",
                false,
            )));
            if let Some(hint) = self.soil_hint(ready, "汚れ位置 A・B を入れると、実転写距離と比べて一致する工程を出します", cx)
            {
                body = body.child(div().text_size(u(fs::SM)).text_color(rgb(pal::WARN_INK)).child(hint));
            } else if let Some(o) = likely_origin(r) {
                body = body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap(u(6.))
                        .text_size(u(fs::SM))
                        // 1 行に収める（「一致」の札を 2 段目に落とさない）。「最有力の起点」は字の説明に
                        .child(
                            div()
                                .id("calcLikely")
                                .text_color(rgb(pal::SUB))
                                .tooltip(crate::widgets::tip("最有力の起点（予測の転写距離が実転写距離にいちばん近い工程）"))
                                .child("最有力"),
                        )
                        .child(div().font_weight(FontWeight::BOLD).child(format!(
                            "No.{} {}",
                            data::text(o.get("no")),
                            data::text(o.get("equipment"))
                        )))
                        .child(
                            div()
                                .text_color(rgb(pal::SUB))
                                .child(format!("一致率 {} %", data::fmt_num(data::num(o.get("agreement_percent")), 2))),
                        )
                        .child(if o["match"] == true { flag("一致", Tone::Ok) } else { flag("許容外", Tone::Plain) }),
                );
            }
        } else {
            let cands: usize = procs.iter().map(|p| p["roll_candidates"].as_array().map_or(0, Vec::len)).sum();
            let with = procs.iter().filter(|p| p["roll_candidates"].as_array().is_some_and(|a| !a.is_empty())).count();
            let tiles = div()
                .flex()
                .flex_wrap()
                .bg(rgb(pal::SURFACE_2))
                .child(tile("合うロール", cands.to_string(), "本", true))
                .child(tile("合うロールのある工程", with.to_string(), "工程", true));
            let tiles = tiles.child(
                div()
                    .w_full()
                    .px(u(8.))
                    .pb(u(5.))
                    .bg(rgb(pal::SURFACE_2))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::ACC))
                    .child("右に一覧を出す ▸"),
            );
            // 押すと、合うロールの全部（どの工程のどのロールか）を右に出す
            body = body.child(
                tiles
                    .id("calcResultHits")
                    .key_spot("calcResultHits", Spot::default())
                    .cursor_pointer()
                    .rounded(u(4.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .hover(|s| s.border_color(rgb(pal::ACC)))
                    .tooltip(crate::widgets::tip("押すと、合うロールの全部を右に出します"))
                    .on_click(cx.listener(|me, _, _, cx| me.pick_roll_sel(super::rolls::Sel::Hits, cx))),
            );
        }
        body
    }
}

/// 最有力の起点（likely_origin_no の origins）。
pub(crate) fn likely_origin(r: &Value) -> Option<Value> {
    let no = data::text(r.get("likely_origin_no"));
    (!no.is_empty()).then(|| r["origins"].get(&no).cloned()).flatten()
}
