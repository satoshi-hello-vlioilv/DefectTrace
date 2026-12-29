//! 配布の頁（版 4.14 の desktop.js の配布の頁）と、この PC の版・更新・ショートカット（設定の「この PC」の頁）。
//!
//! 形は 3 回の案出しと別のエージェントの採点で決めた（R12: program/tools/proposals/2026-10-27-release-modal*。設定の窓に移すとき N:
//!   2026-10-28-settings*）: 頭の段（置き場・読み直す・ZIP から版を置く）→ 手順の 1 行 → 版の表（状態を文で・使っている PC の台数・
//!   操作は行だけ・配っている版を大きく緑で）→ 新しい PC へ（配る入口のアドレスとコピー）→ 行き渡り・促す相手。

use super::*;
use crate::views::desktop::{apply_update, make_shortcut, when};
use gpui::{ClipboardItem, PathPromptOptions};

/// 置き場の答えがいつの物か。
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Age {
    /// 前の答えを出したまま、確かめ直している
    Checking,
    /// いま確かめた
    Fresh,
    /// 確かめ直せなかった（出しているのは前の答え）
    Failed,
}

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
    b.px(u(12.)).py(u(4.)).text_size(u(13.))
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
        "bad" => (pal::DANGER_BG, pal::DANGER_LINE, pal::DANGER),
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
        .text_size(u(12.5))
        .font_weight(FontWeight::BOLD)
        .line_height(u(20.))
        .whitespace_nowrap()
        .child(t.into())
}

impl SettingsWindow {
    /// 配布の置き場をたどる。共有をたどるのは遅いので、前の答えを出したまま裏で確かめ、違っていれば差し替える
    /// （まだ何も無いときだけ、窓が裏の確かめで覚えた答え〈cached=1〉を先に出す）。
    pub(super) fn load_release(&mut self, cx: &mut Context<Self>) {
        self.rel_turn += 1;
        let (turn, first) = (self.rel_turn, self.rel.is_none());
        self.rel_age = Age::Checking;
        cx.notify();
        let a = api(cx);
        cx.spawn(async move |this, cx| {
            for query in if first { &["cached=1", ""][..] } else { &[""][..] } {
                let a = a.clone();
                let r = cx.background_spawn(async move { a.call_json("GET", "/__desktop/release", query, None) }).await;
                let more = this.update(cx, |me, cx| {
                    if me.rel_turn != turn {
                        return false;
                    }
                    // 覚えが無くて、いまたどった答えなら、確かめ直すまでもない
                    let again = matches!(&r, Ok(v) if v["cached"] == true);
                    me.rel_age = match &r {
                        Ok(_) if again => Age::Checking,
                        Ok(_) => Age::Fresh,
                        Err(_) => Age::Failed,
                    };
                    match r {
                        Ok(v) => me.rel = Some(v),
                        Err(e) if me.rel.is_none() => me.rel = Some(json!({"reachable": false, "why": e})),
                        Err(_) => {}
                    }
                    cx.notify();
                    again
                });
                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// この PC（版・更新・ショートカット）。ショートカットは、ここからいつでも何度でも作れる。
    pub(super) fn this_pc(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = desk(cx).read(cx).now.clone();
        let (upd, inst) = (&d.upd, &d.inst);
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
                            desk(cx).update(cx, |d, cx| d.refresh(cx));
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

    /// 置き場を変える（置く・配る・推奨・消す）。押したらすぐ進み具合を出し、済んだら、答えに付いた変えた後の様子を出す
    /// （共有フォルダへの読み書きは長く掛かることがあるので、専用の糸で待つ）。
    fn rel_run(
        &mut self,
        prog: Prog,
        call: impl FnOnce(&crate::api::Api) -> crate::api::Res<Value> + Send + 'static,
        done: impl FnOnce(&Value) -> String + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.prog.is_some() {
            return;
        }
        self.prog = Some(prog);
        self.put = None;
        cx.notify();
        let work = api(cx).long(cx, move |a| call(a));
        // 終わるまで進み具合を読む
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let Ok(t) = this.update(cx, |_, cx| api(cx).get(cx, "/__desktop/release/progress", String::new())) else { return };
            let Ok(now) = t.await else { continue };
            let _ = this.update(cx, |me, cx| {
                if let Some(p) = &mut me.prog {
                    (p.stage, p.done, p.total) =
                        (s(&now["stage"]), now["done"].as_f64().unwrap_or(0.), now["total"].as_f64().unwrap_or(0.));
                    cx.notify();
                }
            });
        });
        cx.spawn(async move |this, cx| {
            let r = work.await;
            drop(poll);
            let _ = this.update(cx, |me, cx| {
                me.prog = None;
                // 結果は押した所に出す（同じ場所・同じ高さ）
                let (ok, msg) = match &r {
                    Ok(v) => (true, done(v)),
                    Err(e) => (false, e.clone()),
                };
                Self::say(msg.clone(), !ok, cx);
                me.put = Some((ok, if ok { format!("✓ {msg}") } else { msg }));
                match r {
                    Ok(mut v) if v["view"].is_object() => {
                        // 変える前からたどっていた答えは、後から届いても使わない
                        me.rel_turn += 1;
                        (me.rel, me.rel_age) = (Some(v["view"].take()), Age::Fresh);
                    }
                    _ => me.load_release(cx),
                }
                me.load_fleet(cx, |_, _| {});
                desk(cx).update(cx, |d, cx| d.follow(cx));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 決まった形（JSON）の操作を送る。
    fn rel_send(
        &mut self,
        prog: Prog,
        path: &'static str,
        body: Value,
        done: impl FnOnce(&Value) -> String + 'static,
        cx: &mut Context<Self>,
    ) {
        self.rel_run(prog, move |a| a.call_json("POST", path, "", Some(&body)), done, cx);
    }

    /// 版の表の操作（配る・戻す・消す・推奨）。
    fn rel_act(&mut self, kind: &'static str, version: String, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            "dist" => {
                // いま配っている版より古ければ「戻す」（押したボタンと同じ言葉で確かめる）
                let now = self.rel.as_ref().map(|r| s(&r["distributed"]["version"])).unwrap_or_default();
                let back = !now.is_empty() && !newer(&version, &now);
                let to = if back {
                    format!("配る版を {now} から {version} に戻しますか？")
                } else {
                    format!("版 {version} を配りますか？")
                };
                let q = format!("{to} 各 PC は次に確かめたとき（30 分ごと・開いたとき）にこの版を取り込みます。");
                self.confirm(q, if back { "戻す" } else { "配る" }, window, cx, move |me, cx| me.distribute(version, back, cx));
            }
            "del" => {
                let q = format!("版 {version} を置き場から消しますか？（元に戻せません）");
                self.confirm(q, "消す", window, cx, move |me, cx| {
                    let (prog, body) = (Prog::new(format!("版 {version} を消しています")), json!({"version": version}));
                    let said = |r: &Value| format!("版 {} を消しました{}", s(&r["version"]), notes(r));
                    me.rel_send(prog, "/__desktop/release/remove", body, said, cx);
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
                    self.recommend(version, None, cx);
                }
            }
            _ => {}
        }
    }

    /// 配る版を決める（確かめた後）。back: 前の版へ戻す。
    pub(super) fn distribute(&mut self, version: String, back: bool, cx: &mut Context<Self>) {
        let mut prog = Prog::new(format!("配る版を {version} に切り替えています"));
        prog.to = Some(version.clone());
        let said = move |r: &Value| format!("版 {} {}{}", s(&r["version"]), if back { "に戻しました" } else { "を配りました" }, notes(r));
        self.rel_send(prog, "/__desktop/release/distribute", json!({"version": version}), said, cx);
    }

    /// 推奨の札を付ける（note: 理由）・外す（None）。
    fn recommend(&mut self, version: String, note: Option<String>, cx: &mut Context<Self>) {
        let (doing, did) = if note.is_some() { ("付けて", "付けました") } else { ("外して", "外しました") };
        let prog = Prog::new(format!("版 {version} の推奨の札を{doing}います"));
        let body = json!({"version": version, "on": note.is_some(), "note": note.unwrap_or_default()});
        self.rel_send(prog, "/__desktop/release/recommend", body, move |_| format!("版 {version} の推奨の札を{did}"), cx);
    }

    /// 推奨の札を付ける（理由の入力欄の「付ける」）。
    fn rec_send(&mut self, cx: &mut Context<Self>) {
        let Some((version, input)) = self.rec.take() else { return };
        let note = input.read(cx).value().chars().take(120).collect();
        self.recommend(version, Some(note), cx);
    }

    /// ZIP から版を置く（選んで、確かめて置く。置いている間は進み具合の帯）。
    fn place_zip(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("版を置く ZIP を選ぶ".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(p) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |me, cx| me.place_file(p, cx));
        })
        .detach();
    }

    /// 選んだ ZIP を確かめて置く。
    pub(super) fn place_file(&mut self, p: std::path::PathBuf, cx: &mut Context<Self>) {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut prog = Prog::new(format!("{name} を置いています"));
        prog.note = "途中で閉じても、置きかけの版は配られません";
        let call = move |a: &crate::api::Api| {
            let bytes = std::fs::read(&p).map_err(|e| format!("{} を読めません: {e}", p.display()))?;
            crate::api::json_of(a.0.call("POST", "/__desktop/release/place", &crate::api::q(&[("name", &name)]), &bytes))
        };
        self.rel_run(prog, call, |v| format!("版 {} を置きました。試してから配ってください。", s(&v["version"])), cx);
    }

    pub(super) fn release_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // まだ答えが無い間も同じ枠を出す（届いた瞬間に、上の段の高さが変わらないように）
        let v = self.rel.clone().unwrap_or_default();
        let r = Rel::of(&v, self.fleet.as_ref(), self.rel.is_none());
        let col = || div().flex().flex_col().gap(u(12.)).min_w_0();
        let fleet = self.fleet.clone().filter(|f| f["error"].is_null());
        if r.lost {
            return col()
                .child(self.rel_place(&r, cx))
                .child(
                    card()
                        .gap(u(8.))
                        .child(err_text("配布の置き場に届きません").font_weight(FontWeight::SEMIBOLD))
                        .child(note(s(&v["why"])))
                        .children(LOST_STEPS.iter().enumerate().map(|(i, t)| {
                            div().flex().gap(u(8.)).child(note(format!("{}.", i + 1)).flex_none()).child(div().min_w_0().child(*t))
                        })),
                )
                .into_any_element();
        }
        let foot = |d: Div| {
            d.when(!r.problems.is_empty(), |d| d.child(err_text(format!("読めない物: {}", r.problems.join(" / ")))))
                .when(!r.can && !r.wait, |d| d.child(note("版を置く・配るのは開発者だけです（開発者は「権限」の頁で決めます）。")))
        };
        let page = col()
            .child(self.rel_strip(&r, cx))
            .child(self.rel_table(&r, narrow(window), cx))
            .children(fleet.map(|f| self.behind_card(&f, cx)))
            .child(self.rel_new_pc(&r))
            .child(self.rel_place(&r, cx));
        foot(page).into_any_element()
    }

    /// 配布の置き場（場所・届いているか・いつ確かめたか・読み直す）。
    fn rel_place(&self, r: &Rel, cx: &mut Context<Self>) -> AnyElement {
        let (kind, age) = match self.rel_age {
            _ if r.wait => ("new", "たどっています…".to_string()),
            Age::Checking => ("new", format!("↻ {} の様子を確かめ直し中", r.checked)),
            Age::Failed => ("rec", format!("{} の様子（読み直せませんでした）", r.checked)),
            Age::Fresh => ("dist", format!("✓ {} に確かめた最新", r.checked)),
        };
        card()
            .flex_row()
            .items_center()
            .gap(u(10.))
            .py(u(10.))
            .child(label("配布の置き場"))
            .child(path_box(r.folder.clone()))
            .when(!r.wait, |d| d.child(if r.lost { st_tag("届きません", "bad") } else { st_tag("届いています", "dist") }))
            // 言葉が替わっても幅を変えない（隣の札と場所の欄が動かないように）
            .when(!r.lost, |d| d.child(st_tag(age, kind).flex().justify_center().min_w(u(216.))))
            .child(rl_btn("rel-check", "↻ 読み直す", "").tooltip(tip("置き場を読み直して、版の一覧を新しくする")).on_click(cx.listener(
                |_, _, _, cx| {
                    let t = api(cx).send(cx, "POST", "/__desktop/update/check", json!({}));
                    cx.spawn(async move |this, cx| {
                        let _ = t.await;
                        let _ = this.update(cx, |me, cx| {
                            me.load_release(cx);
                            desk(cx).update(cx, |d, cx| d.follow(cx));
                        });
                    })
                    .detach();
                },
            )))
            .into_any_element()
    }

    /// 段③の番号の色: 灰 = これから・琥珀 = 替わっている途中・緑 = そろった
    fn join_tone(r: &Rel) -> u32 {
        match r.join {
            _ if r.wait || r.dist.is_empty() => pal::META,
            (n, all) if n == all => pal::OK,
            _ => pal::WARN_INK,
        }
    }

    /// そろった台数の棒
    fn join_bar(r: &Rel, h: f32) -> Div {
        let k = if r.join.1 > 0 { r.join.0 as f32 / r.join.1 as f32 } else { 0. };
        let back = if r.wait || r.dist.is_empty() { pal::LINE2 } else { 0xf2d8a0 };
        div()
            .h(u(h))
            .rounded(u(h / 2.))
            .bg(rgb(back))
            .overflow_hidden()
            .child(div().h_full().w(gpui::relative(k)).rounded(u(h / 2.)).bg(rgb(pal::OK)))
    }

    /// 段の帯: 1 枚の札に ①版を置く（押す所）▸ ②配っている版（いちばん大きい字）▸ ③そろった台数（棒）。下の 1 行は、置いている間の進み具合と結果
    fn rel_strip(&self, r: &Rel, cx: &mut Context<Self>) -> AnyElement {
        let part = |n: &str, t: &str, tone: u32, body: AnyElement, sub: String| {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(u(6.))
                .child(div().flex().items_center().gap(u(8.)).child(step_tone(n, tone)).child(label(t.to_string())))
                .child(div().flex().items_center().h(u(38.)).min_w_0().child(body))
                .child(note(sub))
        };
        let arrow = || div().flex_none().self_center().text_color(rgb(pal::FAINT)).text_size(u(16.)).child("▶");
        let tone3 = Self::join_tone(r);
        // 次の手: まだ配っていない新しい版があれば ② が主のボタン、無ければ ① が主のボタン
        let next = r.next().filter(|_| r.can);
        let put = self.rel_put_btn(r, next.is_none(), cx).into_any_element();
        // 切り替えている間は、選んだ版を先に出す（押した物が選ばれたと、すぐ分かるように）
        let to = self.prog.as_ref().and_then(|p| p.to.clone());
        let (big, tone) = match &to {
            Some(v) => (v.clone(), pal::WARN_INK),
            None if r.dist.is_empty() => ("—".into(), pal::FAINT),
            None => (r.dist.clone(), pal::OK_INK),
        };
        let now = ver(big).text_size(u(30.)).text_color(rgb(tone));
        let now = div().flex().items_center().gap(u(16.)).child(now).children(to.as_ref().map(|_| st_tag("切り替え中…", "rec")));
        let now = now.children(next.filter(|_| to.is_none()).map(|v| {
            let label = format!("{v} を配る");
            // 置き場を変えている間は、終わるまで押せない
            if self.prog.is_some() {
                return crate::widgets::btn_off("step-dist", label).py(u(7.)).px(u(18.)).text_size(u(14.));
            }
            rl_btn("step-dist", label, "pri")
                .py(u(7.))
                .px(u(18.))
                .text_size(u(14.))
                .on_click(cx.listener(move |me, _, w, cx| me.rel_act("dist", v.clone(), w, cx)))
        }));
        // 促すのは、まだ頼んでいない PC だけ。全部に頼んであれば、もう一度
        let ask = (r.behind > 0 && !r.wait).then(|| {
            let (label, what) = match r.unasked {
                0 => (
                    format!("{} 台に再度促す", r.behind),
                    format!("要更新の PC の全部に、更新のお願いの帯をもう一度出します。各 PC は {JOIN_NOTE}"),
                ),
                n => (
                    format!("未依頼の {n} 台に促す"),
                    format!("まだ頼んでいない {n} 台の画面に、更新のお願いの帯を出します（お願い済みは除きます）。各 PC は {JOIN_NOTE}"),
                ),
            };
            rl_btn("step-nudge", label, "").py(u(7.)).flex_none().tooltip(tip(what)).on_click(cx.listener(|me, _, _, cx| me.nudge_all(cx)))
        });
        let join = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(u(7.))
            .child(div().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(r.join_text()))
            .child(Self::join_bar(r, 10.));
        let join = div().flex().flex_1().items_center().gap(u(12.)).min_w_0().child(join).children(ask).into_any_element();
        let wait = match (r.behind, r.unasked) {
            (0, _) => JOIN_NOTE.to_string(),
            _ if r.wait => JOIN_NOTE.to_string(),
            (n, 0) => format!("あと {n} 台・すべてお願い済み"),
            (n, k) if n == k => format!("あと {n} 台・まだ頼んでいません"),
            (n, k) => format!("あと {n} 台・うち {k} 台は未依頼"),
        };
        card()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(u(20.))
                    .child(part("1", "版を置く", pal::META, put, r.newest.clone()).flex_1())
                    .child(arrow())
                    .child(
                        part(
                            "2",
                            "配る版を選ぶ",
                            if r.dist.is_empty() { pal::META } else { pal::ACC },
                            now.into_any_element(),
                            if to.is_some() {
                                "切り替わると、ここに選んだ人と時刻が出ます".into()
                            } else {
                                r.chosen.clone()
                            },
                        )
                        .flex_1(),
                    )
                    .child(arrow())
                    .child(part("3", "各 PC がそろう", tone3, join, wait).flex_1()),
            )
            .child(
                div().pt(u(6.)).border_t_1().border_color(rgb(pal::LINE2)).child(match &self.prog {
                    Some(p) => Self::rel_prog(p).into_any_element(),
                    None => div()
                        .flex()
                        .items_center()
                        .gap(u(12.))
                        .h(u(28.))
                        .child(self.rel_put_note().flex_1())
                        .children(self.rel_mine(r, cx))
                        .into_any_element(),
                }),
            )
            .into_any_element()
    }

    fn rel_put_btn(&self, r: &Rel, main: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let b = match r.can && self.prog.is_none() {
            true => if main { btn_primary("rel-place", PUT) } else { rl_btn("rel-place", PUT, "bold") }
                .on_click(cx.listener(|me, _, _, cx| me.place_zip(cx))),
            false => crate::widgets::btn_off("rel-place", PUT),
        };
        b.px(u(18.)).py(u(7.)).text_size(u(14.)).font_weight(FontWeight::BOLD)
    }
    /// 置くことの断り・置いた結果
    fn rel_put_note(&self) -> Div {
        match &self.put {
            Some((ok, m)) => div()
                .min_w_0()
                .text_size(u(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if *ok { pal::OK_INK } else { pal::NG }))
                .child(m.clone()),
            None => note("置くだけでは配りません。展開した exe で試してから、② で配ります。").min_w_0(),
        }
    }
    /// この PC は、配る版になっているか（取り込んでいる・取り込んだので開き直せば替わる・取り込めない）。配る版で動いていれば出さない
    fn rel_mine(&self, r: &Rel, cx: &mut Context<Self>) -> Option<AnyElement> {
        let upd = &desk(cx).read(cx).now.upd;
        if r.wait || r.dist.is_empty() || r.dist == r.mine {
            return None;
        }
        let row = div().flex().flex_none().items_center().gap(u(8.)).whitespace_nowrap();
        if upd["state"] == "ready" && upd["ready"] == json!(r.dist) {
            let dist = r.dist.clone();
            let go = rl_btn("rel-apply", "↻ 開き直して更新", "amber")
                .py(u(2.))
                .on_click(cx.listener(move |_, _, w, cx| apply_update(format!("{dist} に入れ替えるため、開き直しています…"), w, cx)));
            return Some(row.child(note(format!("この PC（{}）も取り込み済み", r.mine))).child(go).into_any_element());
        }
        let text = match () {
            _ if upd["busy"] == true => format!("この PC（{}）は {} を取り込んでいます…", r.mine, r.dist),
            _ if upd["state"] == "error" => format!("この PC は取り込めません: {}", s(&upd["problem"])),
            _ => return None,
        };
        Some(
            row.id("rel-mine")
                .max_w(u(460.))
                .overflow_hidden()
                .text_ellipsis()
                .tooltip(tip(text.clone()))
                .child(note(text))
                .into_any_element(),
        )
    }
    /// 置き場を変えている間の進み具合
    fn rel_prog(p: &Prog) -> Div {
        let k = if p.total > 0. { (p.done / p.total).clamp(0., 1.) as f32 } else { 0. };
        let mb = || format!("{:.1} / {:.1} MB", p.done / 1e6, p.total / 1e6);
        let size = match p.stage.as_str() {
            "entry" => "配る入口を置き換えています…".into(),
            "finish" => "写した物を確かめています…".into(),
            "copy" => mb(),
            _ if p.total > 0. => format!("ZIP を確かめています {}", mb()),
            _ => "置き場を確かめています…".into(),
        };
        div()
            .flex()
            .items_center()
            .h(u(28.))
            .gap(u(12.))
            .min_w_0()
            .whitespace_nowrap()
            .child(div().font_weight(FontWeight::BOLD).child(p.title.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w(u(80.))
                    .h(u(8.))
                    .rounded(u(4.))
                    .bg(rgb(pal::LINE2))
                    .overflow_hidden()
                    .child(div().h_full().w(gpui::relative(k)).rounded(u(4.)).bg(rgb(pal::ACC))),
            )
            .child(note(size))
            .when(!p.note.is_empty(), |d| d.child(note(p.note)))
    }

    /// 版の表（版・状態・置いた日時と人・元の ZIP・大きさ・使っている PC・操作）
    /// 使っている PC は棒で（指を乗せると、どの PC か）。tight: 狭い窓（元の ZIP を出さない）
    fn rel_table(&self, r: &Rel, tight: bool, cx: &mut Context<Self>) -> AnyElement {
        let cells = |c: [AnyElement; 7], head: bool| {
            let [a, b, d, z, m, n, o] = c;
            let mut v = vec![(Some(92.), false, a)];
            if tight {
                v.extend([(None, false, b), (Some(150.), false, d), (Some(74.), true, m)]);
            } else {
                v.extend([(Some(206.), false, b), (Some(170.), false, d), (None, false, z), (Some(84.), true, m)]);
            }
            v.extend([(Some(244.), false, n), (Some(196.), true, o)]);
            trow(v, head)
        };
        // 棒の物差しは全部の台数（③ の棒と同じく、満杯＝全部の PC）
        let all: usize = r.users.values().map(Vec::len).sum();
        let mut table = card().p(u(0.)).gap(u(0.)).overflow_hidden().child(
            cells(["版", "状態", "置いた日時・人", "元の ZIP", "大きさ", "使っている PC", ""].map(th), true)
                .bg(rgb(pal::SURFACE_4))
                .rounded_t(u(9.))
                .font_weight(FontWeight::BOLD),
        );
        if r.versions.is_empty() {
            table = table.child(div().px(u(14.)).py(u(14.)).child(note(r.empty_text())));
        }
        for x in &r.versions {
            let rv = s(&x["version"]);
            let on = rv == r.dist;
            let going = self.prog.as_ref().is_some_and(|p| p.to.as_deref() == Some(&*rv));
            let tags = if going { div().flex().child(st_tag("切り替え中…", "rec")) } else { Self::rel_tags(r, &rv) };
            let acts = self.rel_acts(r, &rv, cx);
            let row = cells(
                [
                    ver(rv.clone()).text_size(u(15.)).when(on, |d| d.text_color(rgb(pal::OK_INK))).into_any_element(),
                    tags.into_any_element(),
                    div().child(format!("{} {}", when(&s(&x["placedAt"])), s(&x["placedBy"]))).into_any_element(),
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .font_family(mono_font())
                        .text_size(u(12.5))
                        .text_color(rgb(pal::META))
                        .child([&x["source"], &x["zip"]].into_iter().map(s).find(|x| !x.is_empty()).unwrap_or_default())
                        .into_any_element(),
                    div()
                        .child(x["bytes"].as_f64().filter(|b| *b > 0.).map_or("—".into(), |b| format!("{:.1} MB", b / 1e6)))
                        .into_any_element(),
                    Self::rel_used(r, &rv, all.max(1) as f32).into_any_element(),
                    acts.into_any_element(),
                ],
                false,
            )
            // 推奨する理由を札の下に出す行だけ高く
            .h(u(if on && r.rec.as_ref().is_some_and(|w| !w.is_empty()) { 52. } else { 44. }))
            .when(on, |d| d.bg(rgb(0xf0f9f3)))
            .when(going, |d| d.bg(rgb(pal::AMBER_SOFT)));
            table = table.child(row);
            table = table.children(self.rel_rec_row(&rv, cx));
        }
        table.children(r.foot()).into_any_element()
    }

    /// 版の状態の札（配っている・推奨・前に配った・まだ配っていない・この PC）。推奨する理由は、札の下に字で
    fn rel_tags(r: &Rel, rv: &str) -> Div {
        let on = rv == r.dist;
        let mut tags = div().flex().items_center().gap(u(5.));
        if on {
            tags = tags.child(st_tag("配っている", "dist"));
            if r.rec.is_some() {
                tags = tags.child(st_tag("推奨", "rec"));
            }
        } else if rv == r.prev {
            tags = tags.child(st_tag("前に配った", "new"));
        } else if !r.dist.is_empty() && newer(rv, &r.dist) {
            tags = tags.child(st_tag("まだ配っていない", "new"));
        }
        if rv == r.mine {
            tags = tags.child(st_tag("この PC", "me"));
        }
        let why = r.rec.clone().filter(|w| on && !w.is_empty());
        div().min_w_0().child(tags).children(why.map(|w| note(w).text_color(rgb(pal::META)).mt(u(1.)).overflow_hidden().text_ellipsis()))
    }

    /// 版の行の操作（配る・戻す・推奨・消す）
    fn rel_acts(&self, r: &Rel, rv: &str, cx: &mut Context<Self>) -> Div {
        let acts = div().flex().justify_end().gap(u(6.));
        if !r.can {
            return acts;
        }
        let id = |k: &str| SharedString::from(format!("{k}-{rv}"));
        // 置き場を変えている間は、終わるまで押せない
        let act = |k: &'static str, label: &'static str, look: &str| {
            if self.prog.is_some() {
                return crate::widgets::btn_off(id(k), label).px(u(12.)).py(u(4.)).text_size(u(13.));
            }
            let v = rv.to_string();
            rl_btn(id(k), label, look)
                .on_click(cx.listener(move |me: &mut Self, _: &gpui::ClickEvent, w, cx| me.rel_act(k, v.clone(), w, cx)))
        };
        if rv == r.dist {
            return acts.child(act("rec", if r.rec.is_some() { "推奨を外す" } else { "推奨にする…" }, ""));
        }
        let back = !r.dist.is_empty() && !newer(rv, &r.dist);
        acts.child(act("dist", if back { "この版に戻す" } else { "この版を配る" }, "")).child(act("del", "消す", "del"))
    }

    /// 使っている PC（棒・台数・見方）。指を乗せると、どの PC か
    fn rel_used(r: &Rel, rv: &str, all: f32) -> AnyElement {
        let pcs = r.users.get(rv).cloned().unwrap_or_default();
        let (n, (word, tone)) = (pcs.len(), r.use_of(rv));
        let bar = div().h_full().w(gpui::relative(n as f32 / all)).rounded(u(4.)).bg(rgb(tone));
        div()
            .id(SharedString::from(format!("rel-used-{rv}")))
            .flex()
            .items_center()
            .gap(u(8.))
            .child(div().w(u(92.)).h(u(8.)).rounded(u(4.)).bg(rgb(pal::LINE2)).overflow_hidden().child(bar))
            .child(div().w(u(34.)).text_right().when(n == 0, |d| d.text_color(rgb(pal::SUB))).child(format!("{n} 台")))
            .when(n > 0, |d| d.child(note(word).text_color(rgb(pal::META)).flex_none().whitespace_nowrap()).tooltip(tip(pcs.join("\n"))))
            .into_any_element()
    }

    /// 推奨する理由を打つ行
    fn rel_rec_row(&self, rv: &str, cx: &mut Context<Self>) -> Option<Div> {
        let (_, input) = self.rec.as_ref().filter(|x| x.0 == rv)?;
        Some(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .px(u(12.))
                .py(u(8.))
                .bg(rgb(pal::AMBER_SOFT))
                .border_b_1()
                .border_color(rgb(pal::LINE2))
                .child(div().flex_none().text_color(rgb(pal::WARN_INK)).font_weight(FontWeight::SEMIBOLD).child("推奨する理由"))
                .child(div().flex_1().child(crate::widgets::field(input, Input::new(input))))
                .child(rl_btn("rec-ok", "推奨にする", "pri").on_click(cx.listener(|me, _, _, cx| me.rec_send(cx))))
                .child(rl_btn("rec-cancel", "やめる", "").on_click(cx.listener(|me, _, _, cx| {
                    me.rec = None;
                    cx.notify();
                }))),
        )
    }

    /// 新しい PC へ（配る入口のアドレスとコピー）。地は青緑
    fn rel_new_pc(&self, r: &Rel) -> AnyElement {
        card()
            .bg(rgb(0xf3faf9))
            .border_color(rgb(0xc4dfdb))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(label("新しい PC へ").text_color(rgb(pal::XFER)))
                    .child(div().flex().flex_1().min_w(u(280.)).child(path_box(r.entry.clone())))
                    .child(note("開いてもらうだけで、配っている版が入ります"))
                    .child(Self::copy_btn(r)),
            )
            .into_any_element()
    }
    fn copy_btn(r: &Rel) -> Stateful<Div> {
        let e = r.entry.clone();
        let b = rl_btn("rel-copy", "アドレスをコピー", "");
        // 道が分かるまでは押せない
        if e == "—" {
            return b.opacity(0.5).cursor_default();
        }
        b.on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(e.clone()));
            Self::say("配る入口のアドレスをコピーしました", false, cx);
        })
    }
}

/// 置き場に届かないときに確かめる順
const LOST_STEPS: [&str; 3] = [
    "ネットワーク（社内 LAN・VPN）につながっているかを確かめます。",
    "BOX の置き場なら、同期されているかを確かめて「読み直す」を押します。",
    "置き場を変えたときは、この PC の作業場所の config.json の update_source に新しい場所を書きます（空なら既定の置き場）。",
];
const PUT: &str = "ZIP から版を置く…";
/// 各 PC が替わる決まり
const JOIN_NOTE: &str = "30 分ごとに取り込み、開き直すと替わります";

/// 段の番号（丸）。塗りの色で、段の様子を言う。
fn step_tone(n: &str, tone: u32) -> Div {
    step_no(n).bg(rgb(tone)).border_color(rgb(tone)).text_color(rgb(pal::PANE))
}
fn step_no(n: &str) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(22.))
        .rounded(u(11.))
        .border_1()
        .border_color(rgb(pal::META))
        .text_color(rgb(pal::META))
        .text_size(u(12.5))
        .font_weight(FontWeight::BOLD)
        .child(n.to_string())
}

/// 札の見出しの字
fn label(t: impl Into<SharedString>) -> Div {
    div().flex_none().text_size(u(14.)).font_weight(FontWeight::BOLD).whitespace_nowrap().child(t.into())
}

/// 撮影の場面: 置いている所（place）・置いた後（placed）・配る版を切り替えている所（switch）・切り替わった所（switched）・まだたどっている所（wait）・届かない所（lost）。
pub(super) fn demo(kind: &'static str, cx: &mut App) {
    open_at(Page::Release, cx);
    views(cx).settings.update(cx, |_, cx| {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            let _ = this.update(cx, |me: &mut SettingsWindow, cx| {
                match kind {
                    "place" => {
                        let mut p = Prog::new("DefectTrace-4.8.0-windows.zip を置いています".into());
                        (p.stage, p.done, p.total) = ("copy".into(), 3.9e6, 6.2e6);
                        p.note = "途中で閉じても、置きかけの版は配られません";
                        me.prog = Some(p);
                    }
                    // 配る版を切り替えている所・切り替わった所（この PC は取り込み済み）
                    "switch" => {
                        let mut p = Prog::new("配る版を 4.7.0 に切り替えています".into());
                        (p.stage, p.done, p.total, p.to) = ("check".into(), 3.9e6, 6.2e6, Some("4.7.0".into()));
                        me.prog = Some(p);
                    }
                    "switched" => {
                        me.put = Some((true, "✓ 版 4.7.0 を配りました".into()));
                        if let Some(r) = me.rel.as_mut() {
                            r["distributed"]["previous"] = r["distributed"]["version"].take();
                            r["distributed"]["version"] = json!("4.7.0");
                        }
                        desk(cx).update(cx, |d, _| d.now.upd = json!({"state": "ready", "ready": "4.7.0", "current": "4.5.0", "direction": "up"}));
                    }
                    "placed" => {
                        me.put = Some((true, "✓ 版 4.8.0 を置きました。試してから配ってください。".into()));
                        // 置いた版が一覧の頭に来る（本物は置いた後に読み直す）
                        if let Some(v) = me.rel.as_mut().and_then(|r| r["versions"].as_array_mut()) {
                            let mut x = v[0].clone();
                            x["version"] = json!("4.8.0");
                            for k in ["source", "zip"] {
                                x[k] = json!("DefectTrace-4.8.0-windows.zip");
                            }
                            v.insert(0, x);
                        }
                    }
                    "wait" => me.rel = None,
                    _ => {
                        me.rel = Some(json!({"reachable": false, "folder": "\\\\server\\share\\90_Releases", "why": "ネットワーク パスが見つかりません"}));
                        me.rel_age = Age::Failed;
                    }
                }
                cx.notify();
            });
        })
        .detach()
    });
}

/// 置き場を変えている間の進み具合。
pub(super) struct Prog {
    /// 何をしているか
    title: String,
    /// 添える断り
    note: &'static str,
    /// 切り替える先の版（配る版を選んだとき）
    to: Option<String>,
    /// 段（窓の答えの stage）・済んだ大きさ・全部の大きさ
    stage: String,
    done: f64,
    total: f64,
}

impl Prog {
    fn new(title: String) -> Self {
        Prog { title, note: "", to: None, stage: String::new(), done: 0., total: 0. }
    }
}

/// 操作の答えに付いた断り（入口を置き換えられなかった など）。
fn notes(r: &Value) -> String {
    let n: Vec<String> = r["notes"].as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default();
    if n.is_empty() {
        String::new()
    } else {
        format!("（{}）", n.join(" / "))
    }
}

/// 配布の頁に出す事（置き場の答えと使用状況から、1 か所で決める）
struct Rel {
    /// まだ答えが無い・置き場に届かない
    wait: bool,
    lost: bool,
    can: bool,
    folder: String,
    checked: String,
    versions: Vec<Value>,
    /// 配っている版・前の版・推奨の理由・この PC の版
    dist: String,
    prev: String,
    rec: Option<String>,
    mine: String,
    /// いちばん新しい版の一言・配る版を選んだ人と時刻
    newest: String,
    chosen: String,
    entry: String,
    problems: Vec<String>,
    /// 版ごとの、使っている PC の名前・（そろった台数・開発者を除く全部）
    users: std::collections::HashMap<String, Vec<String>>,
    /// 要更新の PC が使っている版
    late: Vec<String>,
    join: (usize, usize),
    /// 要更新の PC の数・そのうち、まだ頼んでいない数
    behind: usize,
    unasked: usize,
}

impl Rel {
    fn of(v: &Value, fleet: Option<&Value>, wait: bool) -> Rel {
        let d = &v["distributed"];
        let versions = v["versions"].as_array().cloned().unwrap_or_default();
        let dist = s(&d["version"]);
        let prev = s(&d["previous"]);
        let rows = fleet.and_then(|f| f["rows"].as_array()).cloned().unwrap_or_default();
        let mut users = std::collections::HashMap::<String, Vec<String>>::new();
        for r in &rows {
            users.entry(s(&r["version"])).or_default().push(format!("{} {}", s(&r["pc"]), s(&r["login"])));
        }
        let staff = rows.iter().filter(|r| r["developer"] != true);
        let join = (staff.clone().filter(|r| s(&r["version"]) == dist).count(), staff.count());
        let mut chosen = format!("{} {} が選びました", when(&s(&d["setAt"])), s(&d["setBy"]));
        if !prev.is_empty() {
            chosen.push_str(&format!("・前は {prev}"));
        }
        Rel {
            wait,
            lost: !wait && v["reachable"] != true,
            can: v["me"]["canRelease"] == true,
            folder: [&v["appFolder"], &v["found"], &v["folder"]].into_iter().map(s).find(|x| !x.is_empty()).unwrap_or_else(|| "—".into()),
            checked: if v["checkedAt"].is_null() { "前".into() } else { when(&s(&v["checkedAt"])) },
            newest: match versions.first() {
                Some(x) => format!("いちばん新しい版 {}・{} {}", s(&x["version"]), when(&s(&x["placedAt"])), s(&x["placedBy"])),
                None => "GitHub の Releases の ZIP を選びます".into(),
            },
            chosen: if dist.is_empty() { "「配る」を押した版が、各 PC に入ります".into() } else { chosen },
            rec: d["recommended"].is_object().then(|| s(&d["recommended"]["note"])),
            mine: s(&v["me"]["current"]),
            entry: Some(s(&v["entry"]["path"])).filter(|x| !x.is_empty()).unwrap_or_else(|| "—".into()),
            problems: v["problems"].as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default(),
            versions,
            dist,
            prev,
            users,
            late: rows.iter().filter(|r| r["behind"] == true).map(|r| s(&r["version"])).collect(),
            join,
            behind: rows.iter().filter(|r| r["behind"] == true).count(),
            unasked: rows.iter().filter(|r| r["behind"] == true && !r["nudged"].is_object()).count(),
        }
    }
    /// まだ配っていない、いちばん新しい版（次に配る版）
    fn next(&self) -> Option<String> {
        self.versions.first().map(|x| s(&x["version"])).filter(|v| self.dist.is_empty() || newer(v, &self.dist))
    }
    /// 使っている PC の見方（言葉・色）: 配っている版・それより前・それより新しい
    fn use_of(&self, v: &str) -> (&'static str, u32) {
        match v {
            _ if v == self.dist => ("配っている版", pal::OK),
            _ if self.dist.is_empty() || newer(v, &self.dist) => ("試している", dev::BAR),
            _ if self.late.iter().any(|x| x == v) => ("要更新", 0xc0563f),
            _ => ("前の版", pal::FAINT),
        }
    }
    fn empty_text(&self) -> &'static str {
        if self.wait {
            "置き場をたどっています…"
        } else {
            "まだ版を置いてありません。「ZIP から版を置く…」で置きます。"
        }
    }
    /// 表の下の一言（③ に数えない PC・置き場に無い版〈開発中の版など〉を使っている PC）
    fn foot(&self) -> Option<Div> {
        let mut v: Vec<_> = self.users.iter().filter(|(k, _)| !self.versions.iter().any(|x| s(&x["version"]) == **k)).collect();
        v.sort();
        let list = v.iter().map(|(k, n)| format!("{k}（{} 台）", n.len())).collect::<Vec<_>>().join("・");
        // ③ の台数と合わないと見えないように、数えていない PC を言う
        let (all, staff) = (self.users.values().map(Vec::len).sum::<usize>(), self.join.1);
        let notes = [
            (all > staff).then(|| format!("使っている PC {all} 台のうち、開発者の {} 台は ③ に数えません", all - staff)),
            (!v.is_empty()).then(|| format!("ここに置いていない版: {list}")),
        ];
        let text = notes.into_iter().flatten().collect::<Vec<_>>().join("　／　");
        (!self.wait && !text.is_empty()).then(|| div().px(u(12.)).py(u(5.)).child(note(text)))
    }
    fn join_text(&self) -> String {
        match self.join {
            _ if self.wait => "たどっています…".into(),
            _ if self.dist.is_empty() => "配る版を選ぶと始まります".into(),
            (_, 0) => "使用の記録がまだありません".into(),
            (n, all) if n == all => format!("{all} 台すべてが {} です", self.dist),
            (n, all) => format!("{n} / {all} 台が {}", self.dist),
        }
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
