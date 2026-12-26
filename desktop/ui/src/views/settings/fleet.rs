//! 使用状況（数の札 → 絞り込み → PC の表）・版の行き渡り・更新を促す相手・使用の履歴（日ごとの使った PC の数 → PC で絞る → 表 → 記録を残す日数）。

use super::*;
use crate::keys::{KeySpot, Spot};
use std::collections::BTreeSet;

/// 表の幅（状態・PC 名・ログイン名・〈版は残り〉・最後・回数・時間・操作）。
const W_STATE: f32 = 140.;
const W_PC: f32 = 170.;
const W_LOGIN: f32 = 130.;
const W_LAST: f32 = 120.;
const W_COUNT: f32 = 150.;
/// 更新を促す相手の版の欄
/// 操作の 3 つ（更新を促す・履歴・記録を消す）は、出さない物も場所を取って同じ位置に並べる
const W_NUDGE: f32 = 96.;
const W_HIST: f32 = 72.;
const W_FORGET: f32 = 92.;
const W_OPS: f32 = W_NUDGE + W_HIST + W_FORGET + 36.;

impl SettingsWindow {
    /// 版の札（開発者は対象外・要更新 → 最新・最新）。
    fn ver_tag(r: &Value, latest: &str) -> Option<Div> {
        if r["developer"] == true {
            Some(tag(Tag::Dev, "対象外（開発者）"))
        } else if r["behind"] == true {
            Some(tag(Tag::Behind, format!("要更新 → {latest}")))
        } else if !latest.is_empty() && s(&r["version"]) == latest {
            Some(tag(Tag::Ok, "最新"))
        } else {
            None
        }
    }

    /// お願い済みの札（要更新の PC だけ）。
    fn nudged(r: &Value) -> Option<AnyElement> {
        let n = &r["nudged"];
        (n.is_object() && r["behind"] == true).then(|| {
            let at = md(&s(&n["at"]));
            let short: String = at.chars().skip(6).collect();
            tag(Tag::On, format!("お願い済み {short}"))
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
        let (w_state, w_last, w_count) = if tight { (112., 96., 130.) } else { (W_STATE, W_LAST, W_COUNT) };
        let latest = s(&f["latest"]);
        let my_key = s(&self.me["key"]);
        let kpi = |label: String, val: String, warn: bool| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .px(u(14.))
                .py(u(10.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .rounded(u(9.))
                .child(div().text_color(rgb(pal::SUB)).text_size(u(12.5)).child(label))
                .child(div().text_size(u(24.)).font_weight(FontWeight::BOLD).when(warn, |d| d.text_color(rgb(0xb3412f))).child(val))
        };
        let kpis = div()
            .flex()
            .gap(u(10.))
            .child(kpi(
                format!("最新版{}", if f["distributed"].is_string() { "（配っている版）" } else { "" }),
                if latest.is_empty() { "—".into() } else { latest.clone() },
                false,
            ))
            .child(kpi("いま使っている PC".into(), format!("{} 台", n("active")), false))
            .child(kpi("要更新の PC".into(), format!("{} 台", n("behind")), true))
            .child(kpi("記録のある PC".into(), format!("{} 台", n("all")), false));
        let filt = [
            ("all", format!("すべて {}", n("all"))),
            ("active", format!("使用中 {}", n("active"))),
            ("behind", format!("要更新 {}", n("behind"))),
        ];
        let seg = filter_seg().children(filt.into_iter().map(|(k, t)| {
            filter_btn(SharedString::from(format!("ff-{k}")), t, self.filter == k).on_click(cx.listener(move |me, _, _, cx| {
                me.filter = k;
                cx.notify();
            }))
        }));
        let rows: Vec<Value> = f["rows"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| match self.filter {
                "active" => r["active"] == true,
                "behind" => r["behind"] == true,
                _ => true,
            })
            .collect();
        let head = trow(
            vec![
                (Some(w_state), false, th("状態")),
                (Some(W_PC), false, th(if tight { "PC 名・ログイン名" } else { "PC 名" })),
                (Some(if tight { 0. } else { W_LOGIN }), false, th(if tight { "" } else { "ログイン名" })),
                (None, false, th("版")),
                (Some(w_last), false, th("最後")),
                (Some(w_count), true, th("回数・時間")),
                (Some(W_OPS), false, th("")),
            ],
            true,
        );
        let mut table = div().flex().flex_col().child(head);
        if rows.is_empty() {
            table = table.child(div().px(u(10.)).py(u(8.)).child(sub("まだ記録がありません（各 PC が開くと、ここに出ます）")));
        }
        for r in &rows {
            let key = s(&r["key"]);
            let (active, behind) = (r["active"] == true, r["behind"] == true);
            let pc = div().flex().items_center().gap(u(4.)).child(s(&r["pc"])).when(key == my_key, |d| d.child(tag(Tag::Me, "あなた")));
            let version = div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .items_start()
                .child(div().flex().items_center().gap(u(4.)).child(ver(s(&r["version"]))).children(Self::ver_tag(r, &latest)))
                .children(Self::nudged(r));
            let k2 = key.clone();
            let (pcn, login) = (s(&r["pc"]), s(&r["login"]));
            let ops = div()
                .flex()
                .justify_end()
                .gap(u(6.))
                .child(if behind {
                    self.nudge_btn(r, W_NUDGE, cx)
                } else {
                    op_btn(SharedString::from(format!("nudge-{key}")), "更新を促す", true, W_NUDGE).invisible()
                })
                .child(op_btn(SharedString::from(format!("hist-{key}")), "履歴", false, W_HIST).on_click(cx.listener(
                    move |me, _, _, cx| {
                        me.pc_filter = k2.clone();
                        me.show(Page::History, cx);
                    },
                )))
                .child({
                    let b = op_btn(SharedString::from(format!("forget-{key}")), "記録を消す", false, W_FORGET);
                    if active {
                        b.invisible()
                    } else {
                        let key = key.clone();
                        b.on_click(cx.listener(move |me, _, w, cx| {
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
                    }
                });
            let row = trow(
                vec![
                    (Some(w_state), false, state(active).into_any_element()),
                    (Some(W_PC), false, div().child(pc).when(tight, |d| d.child(sub(s(&r["login"])))).into_any_element()),
                    (Some(if tight { 0. } else { W_LOGIN }), false, div().when(!tight, |d| d.child(s(&r["login"]))).into_any_element()),
                    (None, false, version.into_any_element()),
                    (Some(w_last), false, div().child(if active { "いま".into() } else { ago(r["agoSec"].as_i64()) }).into_any_element()),
                    (
                        Some(w_count),
                        true,
                        div()
                            .child(format!("{} 回・{}", r["sessions"].as_i64().unwrap_or(0), hours(r["totalSec"].as_i64().unwrap_or(0))))
                            .into_any_element(),
                    ),
                    (Some(W_OPS), false, ops.into_any_element()),
                ],
                false,
            )
            .when(behind, |d| d.bg(rgb(0xfff7f5)));
            table = table.child(row);
        }
        div()
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(kpis)
            .child(div().flex().child(seg))
            .child(table)
            .child(sub(format!(
                "使用中 = {} 秒以内に心拍があった PC。要更新 = 配る版（決まっていなければ最新版）と違う版の PC（開発者は対象外）。",
                f["ttlSec"].as_i64().unwrap_or(75)
            )))
            .into_any_element()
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
            let how = div().flex().items_center().gap(u(10.)).child(state(active)).child(sub(at)).children(Self::nudged(r));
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
        let rows: Vec<&Value> = all.iter().filter(|x| pf.is_empty() || s(&x["key"]) == pf).take(300).collect();
        let mut table = div().flex().flex_col().child(trow(
            vec![
                (Some(170.), false, th("日付・時刻")),
                (Some(110.), true, th("使った時間")),
                (Some(200.), false, th("PC 名")),
                (Some(180.), false, th("ログイン名")),
                (None, false, th("版")),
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
