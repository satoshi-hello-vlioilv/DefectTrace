//! 使用状況（数の札 → 絞り込み → PC の表）・版の行き渡り・更新を促す相手・使用の履歴（日ごとの使った PC の数 → PC で絞る → 表 → 記録を残す日数）。

use super::access::{then, too_old, whom};
use super::order::{arrange, num, sort_th};
use super::*;
use crate::keys::{KeySpot, Spot};
use crate::widgets::{btn_link, Face, Ruler};
use std::collections::BTreeSet;

/// 操作（更新を促す・履歴・記録を消す）は、出さない物も場所を取って同じ位置に並べる
const W_NUDGE: f32 = 92.;
const W_HIST: f32 = 52.;

impl SettingsWindow {
    /// 版の札（開発者は対象外・要更新 → 最新・最新）。
    fn ver_tag(r: &Value, latest: &str, short: bool) -> Option<Div> {
        if r["developer"] == true {
            Some(tag(Tag::Dev, if short { "対象外" } else { "対象外（開発者）" }))
        } else if r["behind"] == true {
            Some(tag(Tag::Behind, if short { "要更新".into() } else { format!("要更新 → {latest}") }))
        } else if !latest.is_empty() && s(&r["version"]) == latest {
            Some(tag(Tag::Ok, "最新"))
        } else {
            None
        }
    }

    /// お願い済みの札（要更新の PC だけ）。
    fn nudged(r: &Value, short: bool) -> Option<AnyElement> {
        let n = &r["nudged"];
        (n.is_object() && r["behind"] == true).then(|| {
            let at = md(&s(&n["at"]));
            let clock: String = at.chars().skip(6).collect();
            tag(Tag::On, if short { "お願い済み".into() } else { format!("お願い済み {clock}") })
                .id(SharedString::from(format!("nudged-{}", s(&r["key"]))))
                .tooltip(tip(format!("{} が {at} に促しました", s(&n["by"]))))
                .into_any_element()
        })
    }

    /// 更新を促す（もう 1 度押すと「再度促す」）。
    fn nudge_btn(&self, r: &Value, w: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = s(&r["key"]);
        let (pc, login) = (s(&r["pc"]), s(&r["login"]));
        op_btn(SharedString::from(format!("nudge-{key}")), if r["nudged"].is_object() { "再度促す" } else { "更新を促す" }, false, w)
            .text_color(rgb(pal::ACC))
            .border_color(rgb(0xb7cbe6))
            .on_click(cx.listener(move |me, _, _, cx| {
                let msg = format!("{pc}（{login}）に更新のお願いを出しました（その PC の画面に帯が出ます）");
                me.post("/api/presence/nudge", json!({"key": key}), cx, move |_| msg);
            }))
    }

    /// 要更新の PC にまとめて促す（まだ頼んでいない PC だけ。全部に頼んであれば、もう一度）
    pub(super) fn nudge_all(&mut self, cx: &mut Context<Self>) {
        let rows = self.fleet.iter().flat_map(|f| f["rows"].as_array().into_iter().flatten()).filter(|r| r["behind"] == true);
        let (old, new): (Vec<_>, Vec<_>) = rows.map(|r| (s(&r["key"]), r["nudged"].is_object())).partition(|x| x.1);
        let keys = if new.is_empty() { old } else { new };
        let n = keys.len();
        for (key, _) in keys {
            self.post("/api/presence/nudge", json!({"key": key}), cx, move |_| {
                format!("{n} 台に更新のお願いを出しました（その PC の画面に帯が出ます）")
            });
        }
    }

    pub(super) fn fleet_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(f) = self.fleet.clone() else { return sub("読んでいます…").into_any_element() };
        if let Some(e) = f["error"].as_str() {
            return err_text(format!("使用状況を読めません: {e}")).into_any_element();
        }
        let c = &f["counts"];
        let n = |k: &str| c[k].as_u64().unwrap_or(0);
        // 狭い窓では、ログイン名を PC 名の下に置き、版の札が切れずに入る幅を空ける
        let tight = narrow(window);
        let latest = s(&f["latest"]);
        let behind_label = match (latest.is_empty(), f["distributed"].is_string()) {
            (true, _) => "要更新".to_string(),
            (_, true) => format!("要更新（配る版 {latest}）"),
            _ => format!("要更新（最新版 {latest}）"),
        };
        // 数の札が、そのまま絞り込みになる（同じ数を 2 段に出さない）
        let kpi = |k: &'static str, label: String, ink: Option<u32>| {
            let (on, v) = (self.filter == k, n(k));
            let id = SharedString::from(format!("ff-{k}"));
            div()
                .id(id.clone())
                .key_spot(id, Spot::default().on(on))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .px(u(14.))
                .py(u(8.))
                .border_1()
                .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
                .bg(rgb(if on { pal::ACCBG } else { pal::PANE }))
                .rounded(u(9.))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(pal::ACC)))
                .tooltip(tip(if on {
                    "この PC だけを表に出しています"
                } else {
                    "押すと、この PC だけを表に出します"
                }))
                .on_click(cx.listener(move |me, _, _, cx| {
                    me.filter = k;
                    cx.notify();
                }))
                .child(div().text_color(rgb(if on { pal::ACC } else { pal::SUB })).text_size(u(12.5)).child(if on {
                    format!("✓ {label}")
                } else {
                    label
                }))
                .child(
                    div()
                        .text_size(u(22.))
                        .font_weight(FontWeight::BOLD)
                        .when_some(ink.filter(|_| v > 0), |d, c| d.text_color(rgb(c)))
                        .child(format!("{v} 台")),
                )
        };
        let kpis = div()
            .flex()
            .gap(u(10.))
            .child(kpi("all", "すべての PC".into(), None))
            .child(kpi("active", "使用中".into(), Some(pal::OK_INK)))
            .child(kpi("behind", behind_label, Some(0xb3412f)))
            .child(kpi("blocked", "使用を禁止中".into(), Some(pal::DANGER)));
        let mut rows: Vec<Value> = f["rows"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| match self.filter {
                "active" => r["active"] == true && r["held"] != true,
                "behind" => r["behind"] == true,
                "blocked" => r["blocked"].is_object(),
                _ => true,
            })
            .collect();
        arrange("fleet", &mut rows, fleet_val, cx);
        let table = self.fleet_table(&rows, &latest, tight, window, cx);
        // 開発者を決めていないと、だれの使用も禁止できない（押す前に分かるように）
        let nobody = (f["named"] == false).then(|| {
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(sub("開発者を決めると、使用の禁止と許可ができます（いまは全員が開発者です）"))
                .child(btn_link("fleetRoles", "「権限」の頁で決める").on_click(cx.listener(|me, _, _, cx| me.show(Page::Roles, cx))))
        });
        div()
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(kpis)
            .children(nobody)
            .child(table)
            .child(sub(format!(
                "使用中 = {} 秒以内に心拍があった PC。要更新 = 配る版（決まっていなければ最新版）と違う版の PC（開発者は対象外）。",
                f["ttlSec"].as_i64().unwrap_or(75)
            )))
            .into_any_element()
    }

    /// 欄を行の下に開く（赤い線で、どの行の続きかを示す）。下の行で開いたら、決めるボタンまで見えるように 1 度だけ送る。
    fn stop_under(&self, r: &Value, cx: &mut Context<Self>) -> Option<Div> {
        let st = self.stop.as_ref().filter(|x| r["key"] == json!(x.key))?;
        let (seen, scroll, who) = (st.seen.clone(), self.scroll.clone(), cx.entity_id());
        let bring = gpui::canvas(
            |b, _, _| b,
            move |b, _, _, cx| {
                if seen.replace(true) {
                    return;
                }
                let below = b.bottom() - scroll.bounds().bottom();
                if below > px(0.) {
                    let at = scroll.offset();
                    scroll.set_offset(gpui::point(at.x, at.y - below));
                    cx.notify(who);
                }
            },
        );
        Some(div().relative().border_b_1().border_color(rgb(pal::LINE)).child(bring.absolute().top_0().left_0().size_full()).child(
            div().px(u(16.)).py(u(12.)).border_l_4().border_color(rgb(pal::DANGER)).bg(rgb(pal::SURFACE_2)).children(self.stop_form(cx)),
        ))
    }

    /// 使用してよいかの札（許可・開発者・禁止中と残り）。
    fn use_tag(r: &Value) -> AnyElement {
        Self::stop_tag(r).unwrap_or_else(|| {
            div().text_color(rgb(pal::OK_INK)).child(if r["developer"] == true { "✓ 開発者" } else { "✓ 許可" }).into_any_element()
        })
    }

    /// 使用の欄: 許可／禁止中（と残り）・替えるボタン。
    fn use_cell(&self, r: &Value, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap(u(4.))
            .child(div().flex_none().w(u(76.)).child(Self::use_tag(r)))
            .children(self.stop_btn(r, 84., cx))
    }

    /// 状態: 使用中・使っていない・開いているが禁止の画面で止まっている。
    fn state_of(r: &Value) -> Div {
        if r["held"] == true {
            dot(pal::DANGER, "禁止の画面")
        } else {
            state(r["active"] == true)
        }
    }

    /// 禁止の訳と、だれがいつ、だれを（行の下の 1 段。指を乗せなくても読める）。
    fn held_line(r: &Value) -> Option<Div> {
        let b = &r["blocked"];
        b.is_object().then(|| {
            let why = Some(s(&b["reason"])).filter(|x| !x.is_empty()).map(|x| format!("理由: {x}"));
            div()
                .flex()
                .gap(u(14.))
                // 長い理由は 2 段まで（続きは札の説明に）
                .children(why.map(|w| div().min_w_0().line_clamp(2).text_ellipsis().child(w)))
                .child(div().flex_none().whitespace_nowrap().text_size(u(13.)).text_color(rgb(pal::META)).child(format!(
                    "{} が {} に、{}",
                    s(&b["by"]),
                    md(&s(&b["at"])),
                    then(&whom(b).unwrap_or_else(|| format!("この PC の {}", s(&b["login"]))), "を禁止")
                )))
                .children(
                    too_old(r).map(|t| div().flex_none().whitespace_nowrap().text_size(u(13.)).text_color(rgb(pal::WARN_INK)).child(t)),
                )
        })
    }

    /// PC の表。
    fn fleet_table(&mut self, rows: &[Value], latest: &str, slim: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let my_key = s(&self.me["key"]);
        // 欄の幅（広い窓・狭い窓。版は残り）
        let w = |wide: f32, tight: f32| if slim { tight } else { wide };
        let (w_state, w_pc, w_login, w_use) = (w(112., 100.), w(150., 114.), w(112., 86.), w(188., 184.));
        let (w_last, w_count, w_time) = (w(84., 70.), w(76., 60.), w(96., 74.));
        let forget = if slim { ("消す", 46.) } else { ("記録を消す", 86.) };
        let w_ops = W_NUDGE + W_HIST + forget.1 + 34.;
        let line = |[state, pc, login, used, ver, last, count, time, ops]: [AnyElement; 9]| {
            vec![
                (Some(w_state), false, state),
                (Some(w_pc), false, pc),
                (Some(w_login), false, login),
                (Some(w_use), false, used),
                (None, false, ver),
                (Some(w_last), false, last),
                (Some(w_count), true, count),
                (Some(w_time), true, time),
                (Some(w_ops), false, ops),
            ]
        };
        let h = |col: &'static str, label: &'static str| sort_th("fleet", col, label, matches!(col, "last" | "count" | "time"), cx);
        let head = [
            h("state", "状態"),
            h("pc", "PC 名"),
            h("login", "ログイン名"),
            h("use", "使用の許可"),
            h("version", "版"),
            h("last", "最後"),
            h("count", "回数"),
            h("time", "時間"),
            th("操作"),
        ];
        let mut table = div().flex().flex_col().child(trow(line(head), true));
        if rows.is_empty() {
            let none = match self.filter {
                "active" => "いま使用中の PC はありません",
                "behind" => "要更新の PC はありません",
                "blocked" => "使用を禁止中の PC はありません",
                _ => "まだ記録がありません（各 PC が開くと、ここに出ます）",
            };
            table = table.child(div().px(u(10.)).py(u(8.)).child(sub(none)));
        }
        let most = rows.iter().filter_map(|r| r["totalSec"].as_i64()).max().unwrap_or(1).max(1) as f32;
        for r in rows {
            let active = r["active"] == true;
            let here = self.stop.as_ref().is_some_and(|x| r["key"] == json!(x.key));
            let me = r["key"] == json!(my_key);
            let pc = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(u(4.))
                .min_w_0()
                .child(name_in(&s(&r["pc"]), w_pc - 20., &mut self.ruler, window))
                .when(me, |d| d.child(tag(Tag::Me, "あなた")));

            let version = div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .items_start()
                .child(div().flex().items_center().gap(u(4.)).child(ver(s(&r["version"]))).children(Self::ver_tag(r, latest, slim)))
                .children(Self::nudged(r, slim));
            // 使用中なら「最後」は言い直しなので薄く
            let last = if active { div().text_color(rgb(pal::META)).child("いま") } else { div().child(ago(r["agoSec"].as_i64())) };
            // 時間は、数の下の細い棒でも比べられる（いちばん長い PC を端まで）
            let total = r["totalSec"].as_i64().unwrap_or(0);
            let time = div()
                .relative()
                .w_full()
                .h(u(26.))
                .flex()
                .items_center()
                .justify_end()
                .child(
                    div().absolute().right_0().bottom_0().h(u(3.)).rounded(u(1.)).bg(rgb(0x8fb3df)).w(gpui::relative(total as f32 / most)),
                )
                .child(hours(total));
            let cells = line([
                Self::state_of(r).into_any_element(),
                pc.into_any_element(),
                name_in(&s(&r["login"]), w_login - 20., &mut self.ruler, window).into_any_element(),
                self.use_cell(r, cx).into_any_element(),
                version.into_any_element(),
                last.into_any_element(),
                div().child(format!("{} 回", r["sessions"].as_i64().unwrap_or(0))).into_any_element(),
                time.into_any_element(),
                self.row_ops(r, forget, cx).into_any_element(),
            ]);
            let tint = |d: Div| {
                d.when(r["behind"] == true, |d| d.bg(rgb(0xfff7f5)))
                    .when(r["blocked"].is_object(), |d| d.bg(rgb(pal::SURFACE_4)))
                    .when(here, |d| d.bg(rgb(pal::DANGER_BG)))
            };
            let held = Self::held_line(r);
            table = table
                .child(tint(trow(cells, false)).when(held.is_some(), |d| d.border_b_0()))
                // 訳は、使用の欄の左端にそろえる
                .children(held.map(|l| {
                    tint(
                        div()
                            .border_b_1()
                            .border_color(rgb(pal::LINE2))
                            .pl(u(10. + w_state + w_pc + w_login))
                            .pr(u(10.))
                            .pb(u(8.))
                            .min_w_0(),
                    )
                    .child(l)
                }))
                .children(self.stop_under(r, cx));
        }
        table
    }

    /// 行の操作: 更新を促す・履歴・記録を消す（出さない物も場所を取って、同じ位置に並べる）。
    fn row_ops(&self, r: &Value, (forget, w_forget): (&'static str, f32), cx: &mut Context<Self>) -> Div {
        let key = s(&r["key"]);
        let k2 = key.clone();
        let (pcn, login) = (s(&r["pc"]), s(&r["login"]));
        let gone = |w: f32| div().flex_none().w(u(w)).into_any_element();
        div()
            .flex()
            .justify_end()
            .gap(u(6.))
            .child(if r["behind"] == true { self.nudge_btn(r, W_NUDGE, cx).into_any_element() } else { gone(W_NUDGE) })
            .child(op_btn(SharedString::from(format!("hist-{key}")), "履歴", false, W_HIST).on_click(cx.listener(move |me, _, _, cx| {
                me.pc_filter = k2.clone();
                me.show(Page::History, cx);
            })))
            .child(if r["active"] == true || r["blocked"].is_object() {
                gone(w_forget)
            } else {
                op_btn(SharedString::from(format!("forget-{key}")), forget, false, w_forget)
                    .tooltip(tip("この PC の使用の記録を消す"))
                    .on_click(cx.listener(move |me, _, w, cx| {
                        let key = key.clone();
                        let pcn2 = pcn.clone();
                        me.confirm(
                            format!("{pcn}（{login}）の使用の記録を消しますか？（元に戻せません）"),
                            "消す",
                            w,
                            cx,
                            move |me, cx| {
                                me.post("/api/presence/forget", json!({"key": key}), cx, move |_| format!("{pcn2} の記録を消しました"));
                            },
                        );
                    }))
                    .into_any_element()
            })
    }

    /// 更新を促す相手（要更新の PC だけの表）。
    pub(super) fn behind_card(&self, f: &Value, cx: &mut Context<Self>) -> AnyElement {
        let b: Vec<&Value> = f["rows"].as_array().into_iter().flatten().filter(|r| r["behind"] == true).collect();
        let c = card().child(sec("要更新の PC").child(tag(Tag::Behind, format!("{} 台", b.len()))));
        if b.is_empty() {
            return c.child(sub("要更新の PC はありません")).into_any_element();
        }
        c.children(b.into_iter().map(|r| {
            let active = r["active"] == true;
            let at = if active { "いま".into() } else { ago(r["agoSec"].as_i64()) };
            let how = div().flex().items_center().gap(u(10.)).child(state(active)).child(sub(at)).children(Self::nudged(r, false));
            let cells = vec![
                (Some(120.), false, div().child(s(&r["pc"])).into_any_element()),
                (Some(90.), false, div().child(s(&r["login"])).into_any_element()),
                (Some(84.), false, ver(s(&r["version"])).into_any_element()),
                (None, false, how.into_any_element()),
                (Some(W_NUDGE + 20.), true, self.nudge_btn(r, W_NUDGE, cx).into_any_element()),
            ];
            trow(cells, false).h(u(38.)).bg(rgb(0xfff7f5))
        }))
        .into_any_element()
    }

    // ------------------------------------------------------------ 使用の履歴
    pub(super) fn hist_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let h = match &self.hist {
            None => return sub("読んでいます…").into_any_element(),
            Some(Err(e)) => return err_text(format!("使用の履歴を読めません: {e}")).into_any_element(),
            Some(Ok(h)) => h.clone(),
        };
        let all = h["sessions"].as_array().cloned().unwrap_or_default();
        // 日ごとの使った PC の数（直近 14 日）
        let today = chrono::Local::now().date_naive();
        let days: Vec<chrono::NaiveDate> = (0..14).rev().map(|i| today - chrono::Duration::days(i)).collect();
        let per: Vec<usize> = days
            .iter()
            .map(|d| {
                let p = d.format("%Y-%m-%d").to_string();
                all.iter().filter(|x| s(&x["start"]).starts_with(&p)).map(|x| s(&x["key"])).collect::<BTreeSet<_>>().len()
            })
            .collect();
        let top = per.iter().copied().max().unwrap_or(0).max(1) as f32;
        let bars = div().flex().items_end().gap(u(6.)).h(u(100.)).children(days.iter().zip(&per).map(|(d, n)| {
            div()
                .id(SharedString::from(format!("day-{d}")))
                .key_spot(SharedString::from(format!("day-{d}")), Spot::default())
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .gap(u(3.))
                .flex_1()
                .h_full()
                .tooltip(tip(format!("{}: {n} 台", d.format("%Y-%m-%d"))))
                .child(div().text_size(u(fs::SM)).child(if *n > 0 { n.to_string() } else { String::new() }))
                .child(div().w_full().h(u((*n as f32 / top * 64.).round())).bg(rgb(pal::ACC)).opacity(0.75).rounded(px(2.)))
                .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(d.format("%-d").to_string()))
        }));
        // PC で絞る（記録の順に、同じ PC は 1 つ）
        let mut pcs: Vec<(String, String)> = vec![];
        for x in &all {
            let k = s(&x["key"]);
            if !pcs.iter().any(|p| p.0 == k) {
                pcs.push((k, s(&x["pc"])));
            }
        }
        let pf = self.pc_filter.clone();
        let mut seg = filter_seg().child(filter_btn("pcf-all", "すべての PC", pf.is_empty()).on_click(cx.listener(|me, _, _, cx| {
            me.pc_filter.clear();
            cx.notify();
        })));
        for (k, pc) in pcs {
            let on = pf == k;
            seg = seg.child(filter_btn(SharedString::from(format!("pcf-{k}")), pc, on).on_click(cx.listener(move |me, _, _, cx| {
                me.pc_filter = k.clone();
                cx.notify();
            })));
        }
        let mut rows: Vec<&Value> = all.iter().filter(|x| pf.is_empty() || s(&x["key"]) == pf).collect();
        arrange("sessions", &mut rows, |x, c| sessions_val(x, c), cx);
        rows.truncate(300);
        let h = |col: &'static str, label: &'static str| sort_th("sessions", col, label, matches!(col, "start" | "end" | "sec"), cx);
        let mut table = div().flex().flex_col().child(trow(
            vec![
                (Some(170.), false, h("start", "日付・時刻")),
                (Some(110.), true, h("sec", "使った時間")),
                (Some(200.), false, h("pc", "PC 名")),
                (Some(180.), false, h("login", "ログイン名")),
                (None, false, h("version", "版")),
            ],
            true,
        ));
        if rows.is_empty() {
            table = table.child(div().px(u(10.)).py(u(8.)).child(sub("まだ記録がありません")));
        }
        for x in rows {
            table = table.child(trow(
                vec![
                    (Some(170.), false, div().child(md(&s(&x["start"]))).into_any_element()),
                    (Some(110.), true, div().child(hm(x["sec"].as_i64().unwrap_or(0))).into_any_element()),
                    (Some(200.), false, div().child(s(&x["pc"])).into_any_element()),
                    (Some(180.), false, div().child(s(&x["login"])).into_any_element()),
                    (None, false, ver_changed(x)),
                ],
                false,
            ));
        }
        let days_input = self.days.clone();
        let keep = card()
            .flex_row()
            .items_center()
            .gap(u(10.))
            .child(div().font_weight(FontWeight::BOLD).child("記録を残す日数"))
            .child(div().w(u(90.)).child(crate::widgets::field(&self.days, Input::new(&self.days))))
            .child("日")
            .child(btn("setDaysSave", "保存").on_click(cx.listener(move |me, _, _, cx| {
                let d: i64 = days_input.read(cx).value().trim().parse().unwrap_or(0);
                me.post("/api/presence/retention", json!({"days": d}), cx, |r| format!("記録を {} 日残します", s(&r["historyDays"])));
            })))
            .child(div().flex_1())
            .child(btn("setPrune", "古い記録を今すぐ整理").on_click(cx.listener(|me, _, _, cx| {
                me.post("/api/presence/prune", json!({}), cx, |r| format!("古い記録を {} 件消しました", s(&r["removed"])));
            })));
        div()
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(card().child(sec("日ごとの使った PC の数").child(sub("直近 14 日"))).child(bars))
            .child(div().flex().child(seg))
            .child(table)
            .child(keep)
            .into_any_element()
    }
}

/// 並べる値（使用状況の表）。状態は 禁止中 → 使用中 → 使っていない。
fn fleet_val(r: &Value, col: &str) -> crate::views::lottable::SortVal {
    match col {
        "state" => num(Some(match (r["held"] == true, r["active"] == true) {
            (true, _) => 1,
            (_, true) => 0,
            _ => 2,
        })),
        "use" => num(Some(if r["blocked"].is_object() { 0 } else { 1 })),
        "last" => (None, s(&r["lastAt"])),
        "count" => num(r["sessions"].as_i64()),
        "time" => num(r["totalSec"].as_i64()),
        c => (None, s(&r[c])),
    }
}

/// PC 名・ログイン名を w の幅に収める。長ければ 2 段に分ける（DESKTOP-7KQ2A0B のように、末尾まで見ないと見分けられない名前が
/// 多いので、切らない）。2 段にも入らない名前だけ、末尾を … にする。
fn name_in(name: &str, w: f32, ruler: &mut Ruler, window: &mut Window) -> Div {
    let mut fits = |t: &str| ruler.width(t, Face::Ui, f32::from(u(fs::MD)), window) <= f32::from(u(w));
    let parts = split_name(name, &mut fits);
    // 入ると分かっている字には省く決まりを付けない（幅の端数の丸めで、入る字まで … になる）
    let mut line = |t: &str| {
        let d = div().child(t.to_string());
        if fits(t) {
            d
        } else {
            d.w(u(w)).overflow_hidden().text_ellipsis()
        }
    };
    match parts {
        Some((a, b)) => div().flex().flex_col().line_height(u(17.)).child(line(a)).child(line(b)),
        None => line(name),
    }
}

/// 2 段に分ける所（1 段に入れば None）。両方の段が入る所のうち、「-」「.」「_」の後 → 真ん中に近い所 の順に選ぶ（1・2 字だけの段は
/// 作らない）。どこで分けても入らなければ、1 段目に入るだけ入れる。
fn split_name(name: &str, mut fits: impl FnMut(&str) -> bool) -> Option<(&str, &str)> {
    if fits(name) {
        return None;
    }
    let n = |t: &str| t.chars().count();
    // 1 段目に入る所まで
    let cuts: Vec<(&str, &str)> = name.char_indices().skip(1).map(|(i, _)| name.split_at(i)).take_while(|(a, _)| fits(a)).collect();
    let last = cuts.last().copied();
    let mid = |(a, b): &(&str, &str)| {
        let at_mark = a.ends_with(['-', '.', '_']) && n(a).min(n(b)) > 2;
        (!at_mark, n(a).abs_diff(n(b)))
    };
    cuts.into_iter().filter(|(_, b)| fits(b)).min_by_key(mid).or(last)
}

/// 並べる値（使用の履歴の表）。
fn sessions_val(x: &Value, col: &str) -> crate::views::lottable::SortVal {
    match col {
        "sec" => num(x["sec"].as_i64()),
        c => (None, s(&x[c])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::lottable::sort_cmp;

    #[test]
    fn long_names_break_where_they_can_be_read() {
        let at = |name: &'static str, n: usize| split_name(name, |t| t.chars().count() <= n);
        assert_eq!(at("検査PC-01", 9), None);
        assert_eq!(at("DESKTOP-7KQ2A0B", 15), None);
        assert_eq!(at("DESKTOP-7KQ2A0B", 9), Some(("DESKTOP-", "7KQ2A0B")));
        assert_eq!(at("matsumoto-t", 10), Some(("matsu", "moto-t")), "1 字だけの段は作らず、真ん中で分ける");
        assert_eq!(at("KENSAKEISOKUPC01", 6), Some(("KENSAK", "EISOKUPC01")), "2 段にも入らなければ、2 段目の末尾を … にする");
    }

    #[test]
    fn rows_sort_by_what_they_mean() {
        let order = |rows: Vec<Value>, c: &str, desc: bool| {
            let mut v = rows;
            v.sort_by(|a, b| sort_cmp(&fleet_val(a, c), &fleet_val(b, c), desc));
            v.iter().map(|r| s(&r["pc"])).collect::<String>()
        };
        let r = |pc: &str, v: &str, n: i64, on: bool, stop: bool| json!({"pc": pc, "version": v, "sessions": n, "active": on, "held": on && stop, "blocked": if stop { json!({}) } else { Value::Null }});
        let rows = || vec![r("a", "5.10.0", 9, false, false), r("b", "5.9.0", 10, true, false), r("c", "", 2, true, true)];
        assert_eq!(order(rows(), "version", false), "bac", "版は字でなく番号の順・空欄は最後");
        assert_eq!(order(rows(), "version", true), "abc");
        assert_eq!(order(rows(), "count", false), "cab");
        assert_eq!(order(rows(), "state", false), "bca", "見えている字の順: 使用中 → 禁止の画面 → 使っていない");
    }
}
