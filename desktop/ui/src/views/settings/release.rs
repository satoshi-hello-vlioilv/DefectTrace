//! 配布の頁（版 4.14 の desktop.js の配布の頁）と、この PC の版・更新・ショートカット（設定の「この PC」の頁）。
//!
//! 形は 3 回の案出しと別のエージェントの採点で決めた（R12: program/tools/proposals/2026-10-27-release-modal*。設定の窓に移すとき N:
//!   2026-10-28-settings*）: 頭の段（置き場・読み直す・ZIP から版を置く）→ 手順の 1 行 → 版の表（状態を文で・使っている PC の台数・
//!   操作は行だけ・配っている版を大きく緑で）→ 新しい PC へ（配る入口のアドレスとコピー）→ 行き渡り・促す相手。

use super::*;
use crate::views::desktop::{apply_update, make_shortcut, when};
use gpui::{ClipboardItem, PathPromptOptions};

/// 版の新しさ（数で比べる: 4.10.0 は 4.9.0 より新しい）。
pub fn newer(a: &str, b: &str) -> bool {
    let p = |x: &str| -> Vec<u64> { x.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    let (x, y) = (p(a), p(b));
    for i in 0..3 {
        let (m, n) = (x.get(i).copied().unwrap_or(0), y.get(i).copied().unwrap_or(0));
        if m != n {
            return m > n;
        }
    }
    false
}

/// 配布の頁のボタン（青の線と字。pri: 主の青地・del: 赤字）。
fn rl_btn(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, kind: &str) -> Stateful<Div> {
    let l: SharedString = label.into();
    let b = match kind {
        "pri" => btn_primary(id, l).font_weight(FontWeight::SEMIBOLD),
        "del" => btn(id, l).text_color(rgb(pal::NG)).border_color(rgb(pal::DANGER_LINE)),
        "amber" => btn(id, l).bg(rgb(pal::AMBER)).border_color(rgb(pal::AMBER)).text_color(rgb(pal::TXT)).font_weight(FontWeight::BOLD),
        "bold" => btn(id, l).text_color(rgb(pal::ACC)).border_color(rgb(0xb7cbe6)).font_weight(FontWeight::SEMIBOLD),
        _ => btn(id, l).text_color(rgb(pal::ACC)).border_color(rgb(0xb7cbe6)),
    };
    b.px(u(12.)).py(u(5.)).text_size(u(13.5))
}

/// 置き場のアドレスの箱（等幅・灰の地）。
fn path_box(t: impl Into<SharedString>) -> Stateful<Div> {
    let t: SharedString = t.into();
    div()
        .id(SharedString::from(format!("path-{t}")))
        .flex_1()
        .min_w(u(200.))
        .px(u(8.))
        .py(u(4.))
        .rounded(u(4.))
        .border_1()
        .border_color(rgb(pal::LINE2))
        .bg(rgb(pal::SURFACE_4))
        .font_family(mono_font())
        .text_size(u(13.))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .tooltip(tip(t.clone()))
        .child(t)
}

fn note(t: impl Into<SharedString>) -> Div {
    div().text_size(u(12.5)).text_color(rgb(pal::SUB)).child(t.into())
}

/// 状態の札（配っている・この PC・置いただけ・推奨）。
fn st_tag(t: impl Into<SharedString>, kind: &str) -> Div {
    let (bg, line, ink) = match kind {
        "dist" => (pal::OK_SOFT, pal::OK, pal::OK_INK),
        "me" => (pal::ACCBG, 0xb7cdee, pal::ACC),
        "rec" => (pal::AMBER_SOFT, pal::AMBER, pal::WARN_INK),
        _ => (pal::SURFACE_4, pal::LINE, pal::META),
    };
    div()
        .flex_none()
        .px(u(8.))
        .rounded(u(10.))
        .border_1()
        .border_color(rgb(line))
        .bg(rgb(bg))
        .text_color(rgb(ink))
        .text_size(u(13.))
        .font_weight(FontWeight::BOLD)
        .line_height(u(20.))
        .whitespace_nowrap()
        .child(t.into())
}

impl SettingsWindow {
    /// 配布の置き場をたどる（cached: 覚えた答えを先に出し、裏で確かめ直す）。
    pub(super) fn load_release(&mut self, cached: bool, cx: &mut Context<Self>) {
        self.rel_loading = true;
        if !cached {
            self.rel = None;
        }
        let a = api(cx);
        let t = cx.background_spawn(async move {
            a.call_json("GET", "/__desktop/release", if cached { "cached=1" } else { "" }, None)
                .unwrap_or_else(|e| json!({"reachable": false, "why": e}))
        });
        cx.spawn(async move |this, cx| {
            let v = t.await;
            let _ = this.update(cx, |me, cx| {
                let again = cached && v["cached"] == true;
                me.rel = Some(v);
                me.rel_loading = again;
                cx.notify();
                if again {
                    me.load_release(false, cx);
                }
            });
        })
        .detach();
    }

    /// この PC（版・更新・ショートカット）。ショートカットは、ここからいつでも何度でも作れる。
    pub(super) fn this_pc(&self, cx: &mut Context<Self>) -> AnyElement {
        let (upd, inst) = (&self.upd, &self.inst);
        let cur = s(&upd["current"]);
        let ready = (upd["state"] == "ready").then(|| s(&upd["ready"])).filter(|x| !x.is_empty());
        let links = inst["shortcut"]["links"].as_array().map(Vec::len).unwrap_or(0);
        let installed = inst["installed"] == true;
        let row = || div().flex().flex_wrap().items_center().gap_x(u(12.)).gap_y(u(6.)).min_w_0();
        let grow = || div().flex().flex_wrap().items_center().flex_1().min_w(u(240.)).w_full();
        let mut v = row().child(grow().child("版 ").child(div().font_weight(FontWeight::BOLD).child(cur)).children(match &ready {
            Some(r) => vec![
                div().child(" → ").into_any_element(),
                div().font_weight(FontWeight::BOLD).child(r.clone()).into_any_element(),
                div().child(" を取り込み済み（開き直すと入れ替わります）").into_any_element(),
            ],
            None => vec![div().child("（いまの版）").into_any_element()],
        }));
        if let Some(r) = ready {
            v = v.child(
                div().flex().w_full().justify_end().child(
                    rl_btn("pc-apply", "↻ 開き直して更新", "amber")
                        .on_click(cx.listener(move |_, _, w, cx| apply_update(format!("{r} に入れ替えるため、開き直しています…"), w, cx))),
                ),
            );
        }
        let sc_text = if !installed {
            "この PC へ写していない形で開いているので、作れません（共有・BOX の exe から一度開くと作れます）".to_string()
        } else if links > 0 {
            "デスクトップ・スタートにあります（消したときも、ここから何度でも作れます）".into()
        } else {
            "ありません（作ると、次から共有の exe を探さずに開けます）".into()
        };
        let mut sc = row().child(grow().child(format!("ショートカット: {sc_text}")));
        if installed {
            sc = sc.child(div().flex().w_full().justify_end().child(rl_btn("pc-shortcut", "⌂ ショートカットを作る", "").on_click(
                cx.listener(|me, _, _, cx| {
                    me.sc_msg = Some((None, "作っています…".into()));
                    cx.notify();
                    let t = make_shortcut(cx);
                    cx.spawn(async move |this, cx| {
                        let (ok, msg) = t.await;
                        let _ = this.update(cx, |me, cx| {
                            me.sc_msg = Some((Some(ok), if ok { format!("✓ {msg}") } else { msg.clone() }));
                            Self::say(if ok { msg } else { format!("ショートカット: {msg}") }, !ok, cx);
                            if ok {
                                views(cx).desktop_bars.update(cx, |b, cx| b.shortcut_made(cx));
                            }
                            // 結果は押した所に出す（頁を読み直すと結果の文が消えるので、窓の答えだけ読み直す）
                            me.load_desk(cx);
                        });
                    })
                    .detach();
                }),
            )));
        }
        let msg = self.sc_msg.as_ref().map(|(ok, m)| {
            let c = match ok {
                None => pal::SUB,
                Some(true) => pal::OK_INK,
                Some(false) => pal::NG,
            };
            div().text_color(rgb(c)).when(*ok == Some(true), |d| d.font_weight(FontWeight::SEMIBOLD)).child(m.clone())
        });
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .px(u(14.))
            .py(u(10.))
            .rounded(u(8.))
            .border_1()
            .border_color(rgb(0xb7cbe6))
            .bg(rgb(0xf5f8fd))
            .child(v)
            .child(sc)
            .children(msg)
            .into_any_element()
    }

    /// 版の表の操作（配る・戻す・消す・推奨）。
    fn rel_act(&mut self, kind: &'static str, version: String, window: &mut Window, cx: &mut Context<Self>) {
        let after = |me: &mut Self, cx: &mut Context<Self>| {
            me.load_release(false, cx);
            me.load_fleet(cx, |_, _| {});
            views(cx).version_box.update(cx, |v, cx| v.refresh(cx));
        };
        let send = move |me: &mut Self, path: &'static str, body: Value, cx: &mut Context<Self>, msg: Box<dyn FnOnce(&Value) -> String>| {
            let t = api(cx).send(cx, "POST", path, body);
            cx.spawn(async move |this, cx| {
                let r = t.await;
                let _ = this.update(cx, |me, cx| {
                    match r {
                        Ok(v) => {
                            let m = msg(&v);
                            if !m.is_empty() {
                                Self::say(m, false, cx);
                            }
                        }
                        Err(e) => Self::say(e, true, cx),
                    }
                    after(me, cx);
                });
            })
            .detach();
            let _ = me;
        };
        match kind {
            "dist" => {
                let q = format!("版 {version} を配りますか？ 各 PC は次に確かめたとき（30 分ごと・開いたとき）にこの版を取り込みます。");
                self.confirm(q, "配る", window, cx, move |me, cx| {
                    let v2 = version.clone();
                    send(
                        me,
                        "/__desktop/release/distribute",
                        json!({"version": version}),
                        cx,
                        Box::new(move |r| {
                            let notes: Vec<String> = r["notes"].as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default();
                            format!(
                                "版 {v2} を配りました{}",
                                if notes.is_empty() { String::new() } else { format!("（{}）", notes.join(" / ")) }
                            )
                        }),
                    )
                });
            }
            "del" => {
                let q = format!("版 {version} を置き場から消しますか？（元に戻せません）");
                self.confirm(q, "消す", window, cx, move |me, cx| {
                    let v2 = version.clone();
                    send(
                        me,
                        "/__desktop/release/remove",
                        json!({"version": version}),
                        cx,
                        Box::new(move |_| format!("版 {v2} を消しました")),
                    )
                });
            }
            "rec" => {
                let on = !self.rel.as_ref().is_some_and(|r| r["distributed"]["recommended"].is_object());
                if on {
                    // 推奨する理由を書いてもらう（版 4.14 は prompt。ここでは行の下の入力欄）
                    let input = cx.new(|cx| InputState::new(window, cx).placeholder("推奨する理由（各 PC の見出しに出ます。120 字まで）"));
                    input.update(cx, |s, cx| s.focus(window, cx));
                    self.rec = Some((version, input));
                    cx.notify();
                } else {
                    send(
                        self,
                        "/__desktop/release/recommend",
                        json!({"version": version, "on": false, "note": ""}),
                        cx,
                        Box::new(|_| String::new()),
                    );
                }
            }
            _ => {}
        }
    }

    /// 推奨の札を付ける（理由の入力欄の「付ける」）。
    fn rec_send(&mut self, cx: &mut Context<Self>) {
        let Some((version, input)) = self.rec.take() else { return };
        let note: String = input.read(cx).value().chars().take(120).collect();
        let t = api(cx).send(cx, "POST", "/__desktop/release/recommend", json!({"version": version, "on": true, "note": note}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if let Err(e) = r {
                    Self::say(e, true, cx);
                }
                me.load_release(false, cx);
                views(cx).version_box.update(cx, |v, cx| v.refresh(cx));
            });
        })
        .detach();
        cx.notify();
    }

    /// ZIP から版を置く（選んで、確かめて置く。置いている間は進み具合の帯）。
    fn place_zip(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("版を置く ZIP を選ぶ".into()),
        });
        let a = api(cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(p) = paths.into_iter().next() else { return };
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let _ = this.update(cx, |me, cx| {
                me.prog = Some((0., 0.));
                Self::say(format!("{name} を確かめて置いています…"), false, cx);
                cx.notify();
            });
            let (a2, p2, n2) = (a.clone(), p.clone(), name.clone());
            let place = cx.background_spawn(async move {
                let bytes = std::fs::read(&p2).map_err(|e| format!("{} を読めません: {e}", p2.display()))?;
                crate::api::json_of(a2.0.call("POST", "/__desktop/release/place", &crate::api::q(&[("name", &n2)]), &bytes))
            });
            // 置き終わるまで 0.3 秒ごとに進み具合を読む
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let d2 = done.clone();
            let a3 = a.clone();
            let this2 = this.clone();
            let poll = cx.spawn(async move |cx| {
                while !d2.load(std::sync::atomic::Ordering::SeqCst) {
                    let a4 = a3.clone();
                    let p = cx.background_spawn(async move { a4.call_json("GET", "/__desktop/release/progress", "", None) }).await;
                    if let Ok(p) = p {
                        let (dn, tot) = (p["done"].as_f64().unwrap_or(0.), p["total"].as_f64().unwrap_or(0.));
                        let _ = this2.update(cx, |me, cx| {
                            if me.prog.is_some() {
                                me.prog = Some((dn, tot));
                                cx.notify();
                            }
                        });
                    }
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
            });
            let r = place.await;
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            drop(poll);
            let _ = this.update(cx, |me, cx| {
                me.prog = None;
                match r {
                    Ok(v) => Self::say(
                        format!("版 {} を置きました（まだ配っていません。試してから「この版を配る」を押してください）", s(&v["version"])),
                        false,
                        cx,
                    ),
                    Err(e) => Self::say(e, true, cx),
                }
                me.load_release(false, cx);
            });
        })
        .detach();
    }

    pub(super) fn release_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut page = div().flex().flex_col().gap(u(14.)).child(self.release_body(cx));
        if let Some(f) = self.fleet.clone().filter(|f| f["error"].is_null()) {
            page = page.child(div().flex().items_stretch().gap(u(16.)).child(Self::spread(&f)).child(self.behind_card(&f, cx)));
        }
        page.into_any_element()
    }

    fn release_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(v) = self.rel.clone() else { return note("置き場をたどっています…").into_any_element() };
        let me = &v["me"];
        let can = me["canRelease"] == true;
        let folder = [&v["appFolder"], &v["found"], &v["folder"]].into_iter().map(s).find(|x| !x.is_empty()).unwrap_or_default();
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .child(note("置き場"))
            .child(path_box(folder))
            .child(rl_btn("rel-check", "↻ 読み直す", "").tooltip(tip("置き場を読み直して、版の一覧を新しくする")).on_click(cx.listener(
                |_, _, _, cx| {
                    let t = api(cx).send(cx, "POST", "/__desktop/update/check", json!({}));
                    cx.spawn(async move |this, cx| {
                        let _ = t.await;
                        let _ = this.update(cx, |me, cx| me.load_release(false, cx));
                    })
                    .detach();
                },
            )))
            .when(can, |d| {
                d.child(rl_btn("rel-place", "＋ ZIP から版を置く…", "bold").on_click(cx.listener(|me, _, _, cx| me.place_zip(cx))))
            });
        if v["reachable"] != true {
            return div()
                .flex()
                .flex_col()
                .gap(u(14.))
                .child(head)
                .child(err_text(format!("置き場（{}）に届きません: {}", s(&v["folder"]), s(&v["why"]))))
                .child(note(
                    "BOX が同期されているかを確かめてください。版は置き場の下の DefectTrace\\versions\\<版> に置きます。\
                     別の場所にするときは、この PC の作業場所の config.json の update_source に書きます（空なら既定の置き場。「;」で区切って複数）。",
                ))
                .into_any_element();
        }
        let dist = v["distributed"].clone();
        let dv = s(&dist["version"]);
        let users: std::collections::HashMap<String, usize> = self
            .fleet
            .as_ref()
            .and_then(|f| f["rows"].as_array())
            .map(|rows| {
                let mut m = std::collections::HashMap::new();
                for r in rows {
                    *m.entry(s(&r["version"])).or_insert(0) += 1;
                }
                m
            })
            .unwrap_or_default();
        let mut table = div().flex().flex_col().child(trow(
            vec![
                (Some(200.), false, th("版・置いた日時")),
                (None, false, th("状態")),
                (Some(140.), true, th("使っている PC")),
                (Some(260.), false, th("")),
            ],
            true,
        ));
        let versions = v["versions"].as_array().cloned().unwrap_or_default();
        if versions.is_empty() {
            table = table.child(
                div().px(u(8.)).py(u(10.)).child(note("このアプリの版はまだ置いてありません。右上の「＋ ZIP から版を置く…」で置きます")),
            );
        }
        let rec_on = dist["recommended"].is_object();
        for r in &versions {
            let rv = s(&r["version"]);
            let on = rv == dv;
            let mine = rv == s(&me["current"]);
            let st: AnyElement = if on {
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(st_tag("配っている", "dist"))
                    .child("各 PC はこの版になります")
                    .children(rec_on.then(|| st_tag(format!("推奨: {}", s(&dist["recommended"]["note"])), "rec")))
                    .into_any_element()
            } else if mine {
                div().flex().items_center().gap(u(6.)).child(st_tag("この PC", "me")).child("この PC が使っている版").into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(st_tag("置いただけ", "new"))
                    .child("まだどの PC にも配っていません")
                    .into_any_element()
            };
            let mut acts = div().flex().justify_end().gap(u(6.));
            if can {
                if on {
                    let rv2 = rv.clone();
                    acts = acts.child(
                        rl_btn(SharedString::from(format!("rec-{rv}")), if rec_on { "推奨を外す" } else { "推奨の札を付ける" }, "")
                            .on_click(cx.listener(move |me, _, w, cx| me.rel_act("rec", rv2.clone(), w, cx))),
                    );
                } else {
                    let up = !dv.is_empty() && newer(&rv, &dv);
                    let back = !dv.is_empty() && !newer(&rv, &dv);
                    let (rv2, rv3) = (rv.clone(), rv.clone());
                    acts = acts
                        .child(
                            rl_btn(
                                SharedString::from(format!("dist-{rv}")),
                                if back { "この版に戻す" } else { "この版を配る" },
                                if up { "pri" } else { "" },
                            )
                            .on_click(cx.listener(move |me, _, w, cx| me.rel_act("dist", rv2.clone(), w, cx))),
                        )
                        .child(
                            rl_btn(SharedString::from(format!("del-{rv}")), "消す", "del")
                                .on_click(cx.listener(move |me, _, w, cx| me.rel_act("del", rv3.clone(), w, cx))),
                        );
                }
            }
            let placed = format!(
                "{} {}{}",
                when(&s(&r["placedAt"])),
                s(&r["placedBy"]),
                r["bytes"].as_f64().filter(|b| *b > 0.).map(|b| format!(" ・ {:.1} MB", b / 1e6)).unwrap_or_default()
            );
            let vcell = div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_size(u(if on { 22. } else { 17. }))
                        .when(on, |d| d.text_color(rgb(pal::OK_INK)))
                        .child(rv.clone()),
                )
                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(placed));
            let n = users.get(&rv).map(|n| format!("{n} 台")).unwrap_or_else(|| "—".into());
            let mut row = trow(
                vec![
                    (Some(200.), false, vcell.into_any_element()),
                    (None, false, div().text_size(u(14.5)).child(st).into_any_element()),
                    (Some(140.), true, div().child(n).into_any_element()),
                    (Some(260.), true, acts.into_any_element()),
                ],
                false,
            );
            if on {
                // 配っている版を大きく緑で（左に緑の帯）
                row = row.relative().bg(rgb(0xeef6ee)).child(div().absolute().left_0().top_0().bottom_0().w(u(4.)).bg(rgb(pal::OK)));
            }
            table = table.child(row);
            if self.rec.as_ref().is_some_and(|x| x.0 == rv) {
                let input = self.rec.as_ref().unwrap().1.clone();
                table = table.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .px(u(10.))
                        .py(u(8.))
                        .bg(rgb(pal::AMBER_SOFT))
                        .border_b_1()
                        .border_color(rgb(pal::LINE2))
                        .child(div().flex_none().text_color(rgb(pal::WARN_INK)).font_weight(FontWeight::SEMIBOLD).child("推奨する理由"))
                        .child(div().flex_1().child(Input::new(&input)))
                        .child(rl_btn("rec-ok", "付ける", "pri").on_click(cx.listener(|me, _, _, cx| me.rec_send(cx))))
                        .child(rl_btn("rec-cancel", "やめる", "").on_click(cx.listener(|me, _, _, cx| {
                            me.rec = None;
                            cx.notify();
                        }))),
                );
            }
        }
        let flow_n = |n: &str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(u(19.))
                .mr(u(4.))
                .rounded(u(10.))
                .border_1()
                .border_color(rgb(pal::SUB))
                .text_color(rgb(pal::SUB))
                .text_size(u(fs::XS))
                .font_weight(FontWeight::BOLD)
                .child(n.to_string())
        };
        let step = |n: &str, t: &str| div().flex().items_center().child(flow_n(n)).child(t.to_string());
        let ar = || div().text_color(rgb(pal::SUB)).child("→");
        let flow = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .text_size(u(13.5))
            .child(step("1", "ZIP から置く"))
            .child(ar())
            .child(step("2", "展開した exe で試す"))
            .child(ar())
            .child(step("3", "「この版を配る」"))
            .child(note("（各 PC は起動時と 30 分ごとに取り込む）"));
        let prog = self.prog.map(|(d, t)| {
            let k = if t > 0. { (d / t).clamp(0., 1.) as f32 } else { 0. };
            div().h(u(6.)).rounded(u(3.)).bg(rgb(pal::LINE2)).overflow_hidden().child(div().h_full().w(gpui::relative(k)).bg(rgb(pal::ACC)))
        });
        let entry = s(&v["entry"]["path"]);
        let problems: Vec<String> = v["problems"].as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(head)
            .children(prog)
            .child(flow)
            .child(table)
            .when(!entry.is_empty(), |d| {
                let e2 = entry.clone();
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .px(u(14.))
                        .py(u(12.))
                        .border_1()
                        .border_color(rgb(pal::LINE))
                        .rounded(u(8.))
                        .child(div().text_size(u(14.)).text_color(rgb(pal::SUB)).font_weight(FontWeight::SEMIBOLD).child("新しい PC へ"))
                        .child(div().flex().items_center().gap(u(8.)).child(path_box(entry.clone())).child(
                            rl_btn("rel-copy", "アドレスをコピー", "").on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(e2.clone()));
                                Self::say("配る入口のアドレスをコピーしました", false, cx);
                            }),
                        ))
                        .child(note("このアドレスの exe を開くだけで、配っている版がその PC に入ります")),
                )
            })
            .when(!problems.is_empty(), |d| d.child(err_text(format!("読めない物: {}", problems.join(" / ")))))
            .when(!can, |d| d.child(note("版を置く・配るのは、config.json の release_users に名前がある人だけです。")))
            .when(v["cached"] == true, |d| {
                d.child(note(format!("{} にたどった結果を出しています（確かめ直しています）", when(&s(&v["checkedAt"])))))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("4.10.0", "4.9.0"));
        assert!(!newer("4.0.0", "4.0.1"));
        assert!(!newer("4.0.1", "4.0.1"));
    }
}
