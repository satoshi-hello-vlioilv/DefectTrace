//! 検索の帯: ロット番号の欄と「検索」・開いているロットで引く・取り込みの道（HTML のファイル・貼り付け）・LotDsp を開く・
//! 引いている間の段と経過秒と「中止」・読めなかった理由ごとの「何が起きたか・次に何をすればよいか」と、その操作・取り込みの知らせ。

use super::{data, CalcView, Search};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn, btn_link, btn_primary, flag, tip, Tone};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Div, FontWeight, SharedString, Window};

/// 読めなかったときに出す操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// もう一度「検索」
    Retry,
    /// LotDsp の窓を開いて引く（ログインはその窓で利用者が）
    Window,
    /// 取り込みの道（HTML のファイル・貼り付け）を開く
    Import,
    /// LotDsp を既定のブラウザで開く
    OpenLotDsp,
}

/// 読めなかった理由ごとの案内（何が起きたか・次に何をすればよいか・出す操作。主の操作は先頭）。
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub title: &'static str,
    pub next: &'static str,
    pub acts: Vec<Act>,
}

/// kind（中身の言葉）→ 案内。login_window: LotDsp の窓で読み直せるか（設定で使える）。
pub fn guide(kind: &str, login_window: bool) -> Guide {
    use Act::*;
    let g = |title, next, acts: &[Act]| Guide { title, next, acts: acts.to_vec() };
    match kind {
        "invalid" => g("ロット番号の形が違います", "ロット番号（例: L7150C0）を入れ直して、もう一度「検索」を押してください。", &[]),
        "busy" => g("ほかのロットを読んでいる途中です", "読み終わるのを待ってから、もう一度「検索」を押してください。", &[Retry]),
        "cancelled" => g("中止しました", "引き直すときは「検索」を押してください。", &[Retry]),
        "login" if login_window => g(
            "LotDsp にログインが要ります（VPN など）",
            "「LotDsp の窓で引く」を押し、開いた窓で ID・パスワードを入れてログインしてください。済めば続きはこのアプリが読みます（パスワードはこのアプリでは扱いません）。",
            &[Window, Import],
        ),
        "login" => g(
            "LotDsp にログインが要ります（VPN など）",
            "LotDsp を開いてログインし、進度情報の画面を保存（またはコピー）して「HTML を取り込む」から取り込んでください。",
            &[OpenLotDsp, Import],
        ),
        "not_found" => g("LotDsp にこのロットがありません", "ロット番号を確かめて、入れ直してください。", &[OpenLotDsp]),
        "unreachable" | "timeout" | "http" | "network" => g(
            "LotDsp に届きません（社外・VPN 未接続・サイトの停止）",
            "社内の網か VPN につないでから、もう一度。届かないままなら、保存した進度情報の画面から取り込めます。",
            &[Retry, Import],
        ),
        "disabled" => g(
            "このアプリで LotDsp を読む設定が切ってあります",
            "LotDsp で進度情報の画面を保存（またはコピー）して、「HTML を取り込む」から取り込んでください。",
            &[Import, OpenLotDsp],
        ),
        "no_browser" => g(
            "LotDsp を読むブラウザ（Edge）が見つかりません",
            "LotDsp を開いて進度情報の画面を保存（またはコピー）し、「HTML を取り込む」から取り込んでください。",
            &[Import, OpenLotDsp],
        ),
        "browser" => g("ブラウザを動かせませんでした", "もう一度。続くときは、保存した進度情報の画面から取り込んでください。", &[Retry, Import]),
        "screen" => g(
            "LotDsp の画面が思った形ではありませんでした",
            "LotDsp を開いて進度情報の画面を確かめ、保存（またはコピー）して取り込んでください。",
            &[OpenLotDsp, Import],
        ),
        "parse" => g(
            "進度情報を読み取れませんでした",
            "LotDsp の「進度情報」のタブを出した画面を、保存（またはコピー）して取り込んでください。",
            &[Import, OpenLotDsp],
        ),
        "not_ready" => g(
            "LotDsp の API の項目名をまだ学んでいません",
            "一度、画面（Edge）か保存した画面で読むと学びます。もう一度「検索」を押してください。",
            &[Retry, Import],
        ),
        _ => g("LotDsp を読めませんでした", "もう一度。続くときは、保存した進度情報の画面から取り込んでください。", &[Retry, Import]),
    }
}

/// 引いている間の段（道ごと。LotScope の FETCH_STEPS と同じ名前）。
pub fn steps(route: &str, window: bool) -> &'static [(&'static str, &'static str)] {
    if route == "api" {
        &[("call", "LotDsp の API に問い合わせ"), ("import", "取り込み・計算")]
    } else if window {
        &[
            ("reach", "LotDsp に届くか"),
            ("open", "LotDsp の窓を開く"),
            ("load", "LotDsp を開く"),
            ("login", "窓でログイン（あなた）"),
            ("search", "ロット番号で検索"),
            ("read", "進度情報を読む"),
            ("import", "取り込み・計算"),
        ]
    } else {
        &[
            ("reach", "LotDsp に届くか"),
            ("open", "見えない Edge を起動"),
            ("load", "LotDsp を開く"),
            ("search", "ロット番号で検索"),
            ("read", "進度情報を読む"),
            ("import", "取り込み・計算"),
        ]
    }
}

/// 段の様子: 済み・いま・まだ・飛ばした。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Done,
    Now,
    Todo,
    Skipped,
}

/// 段 i の様子（いまの段 stage・使い回したか reused）。
pub fn step_state(list: &[(&str, &str)], i: usize, stage: &str, reused: bool) -> StepState {
    let at = list.iter().position(|s| s.0 == stage).unwrap_or(0);
    let k = list[i].0;
    if i < at {
        if reused && matches!(k, "reach" | "open") {
            StepState::Skipped
        } else {
            StepState::Done
        }
    } else if i == at {
        StepState::Now
    } else {
        StepState::Todo
    }
}

fn note_box(bg: u32, line: u32) -> Div {
    div().flex().flex_col().gap(u(4.)).p(u(8.)).rounded(u(4.)).bg(rgb(bg)).border_1().border_color(rgb(line)).text_size(u(fs::SM))
}

impl CalcView {
    /// 検索の帯（左上。最初に見る物）。
    pub fn search_el(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let busy = self.busy();
        let (m1, m2, m3, m4) = (me.clone(), me.clone(), me.clone(), me.clone());
        let input = div().flex_1().min_w_0().child(gpui_component::input::Input::new(&self.query));
        let go = if busy {
            btn("calcSearch", "検索中…").text_color(rgb(pal::SUB)).cursor_default()
        } else {
            btn_primary("calcSearch", "検索")
                .tooltip(tip("LotDsp（ロット問い合わせ）の進度情報を読み、工程を取り込みます（Enter でも検索）"))
                .on_click(move |_, _, cx| m1.update(cx, |c, cx| c.search(false, cx)))
        };
        // 計算しているロットが開いているロットと別なら、欄のすぐ下に「開いているロットで計算する」（「⚠ 別のロット」の札は見出しとロット名の横）。
        // まだ何も取り込んでいなければ、開いているロットで引く小さな字のリンク
        let other = (!busy).then(|| self.other_lot(cx)).flatten();
        let open_no = super::open_lot_no(cx).filter(|n| *n != self.query_text(cx) || self.lot.is_none());
        let from_open = if let Some(no) = other {
            // 縦を取らない 1 行のボタン（札〈⚠ 別のロット〉と同じ琥珀。1280 幅の左の欄でも 1 段に入る字の大きさ・余白）
            Some(
                btn("calcFromOpen", format!("⟳ 開いているロット {no} で計算する"))
                    .justify_center()
                    .px(u(6.))
                    .text_size(u(fs::SM))
                    .whitespace_nowrap()
                    .bg(rgb(pal::AMBER_SOFT))
                    .border_color(rgb(pal::AMBER))
                    .text_color(rgb(pal::AMBER_INK))
                    .tooltip(tip(
                        "いま計算しているロットは、開いているロットと別です。DefectTrace で開いているロットの「ロットNo」（条件の XML）で LotDsp から引き直し、計算します",
                    ))
                    .on_click(move |_, w, cx| m2.update(cx, |c, cx| c.search_open_lot(w, cx)))
                    .into_any_element(),
            )
        } else {
            open_no.filter(|_| !busy).map(|no| {
                btn_link("calcFromOpen", format!("開いているロット {no} で検索"))
                    .text_size(u(fs::SM))
                    .tooltip(tip("DefectTrace で開いているロットの「ロットNo」（条件の XML）を入れて引きます"))
                    .on_click(move |_, w, cx| m2.update(cx, |c, cx| c.search_open_lot(w, cx)))
                    .into_any_element()
            })
        };
        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .child(
                crate::widgets::btn_mini("calcImportBtn", if self.import_open { "HTML を取り込む ▴" } else { "HTML を取り込む ▾" })
                    .tooltip(tip("LotDsp を読めないとき: 保存した進度情報の画面か、コピーした画面から取り込みます"))
                    .on_click(move |_, _, cx| {
                        m3.update(cx, |c, cx| {
                            c.import_open = !c.import_open;
                            cx.notify();
                        })
                    }),
            )
            .child(
                crate::widgets::btn_mini("calcOpenLotDsp", "LotDsp を開く ↗")
                    .tooltip(tip("このロットの進度情報を、既定のブラウザで LotDsp に開きます"))
                    .on_click(move |_, _, cx| m4.update(cx, |c, cx| c.open_lotdsp(cx))),
            );
        let mut body = div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .p(u(10.))
            .child(div().flex().items_center().gap(u(6.)).child(input).child(go))
            .children(from_open)
            .child(tools);
        if self.import_open {
            body = body.child(self.import_panel(cx));
        }
        match &self.search {
            Search::Busy { .. } => body = body.child(self.busy_panel(cx)),
            Search::Failed { .. } => body = body.child(self.fail_panel(cx)),
            Search::Idle => {}
        }
        // 取り込みの知らせは、取り込めたら「計算するロット」の札に 1 行で出す（同じロットを 2 度言わない。縦を詰める）
        if let (Some(rep), false, None) = (&self.report, busy, &self.lot) {
            body = body.child(self.report_panel(rep.clone(), false, cx));
        }
        // 取り込めたら、同じ札の下に「何のロットか」（要約）を続ける（検索 → 何のロットか を 1 つのまとまりに）
        // 引いている間は、前に計算したロットの要約を出さない（引いているロットと混同しない。下の条件〈汚れ位置 A/B〉を上に残す）
        if let Some(sum) = self.basic_summary(cx).filter(|_| !busy) {
            body = body.child(div().pt(u(8.)).border_t_1().border_color(rgb(pal::LINE2)).child(sum));
        }
        super::card("計算するロット", Some("ロット番号で LotDsp から引く".into()), false).child(body).into_any_element()
    }

    fn import_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let (m1, m2) = (cx.entity(), cx.entity());
        let step = |n: &'static str, t: &'static str| {
            div().flex().gap(u(6.)).child(div().flex_none().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(n)).child(t)
        };
        note_box(pal::SURFACE_2, pal::LINE)
            .child(step("1", "「LotDsp を開く」でこのロットの「進度情報」を出す"))
            .child(step("2", "その画面で Ctrl+A → Ctrl+C（またはページを保存）"))
            .child(step("3", "下のどちらかで取り込む"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(6.))
                    .pt(u(2.))
                    .child(
                        btn("calcPaste", "コピーした画面を取り込む")
                            .tooltip(tip("クリップボードの進度情報（Ctrl+C した物）を取り込みます"))
                            .on_click(move |_, _, cx| m1.update(cx, |c, cx| c.paste_clipboard(cx))),
                    )
                    .child(
                        btn("calcFile", "保存した HTML を選ぶ…")
                            .tooltip(tip("「名前を付けて保存」した進度情報の画面（.html）を選びます"))
                            .on_click(move |_, _, cx| m2.update(cx, |c, cx| c.pick_html_file(cx))),
                    ),
            )
    }

    fn busy_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let Search::Busy { lot, window, t0, stage, reused, route, cancelling } = &self.search else { return div() };
        let list = steps(route, *window);
        let secs = t0.elapsed().as_secs();
        let me = cx.entity();
        let rows = list.iter().enumerate().map(|(i, (_, label))| {
            let st = step_state(list, i, stage, *reused);
            let (mark, color, bold) = match st {
                StepState::Done => ("✓", pal::OK_INK, false),
                StepState::Now => ("●", pal::ACC, true),
                StepState::Todo => ("○", pal::FAINT, false),
                StepState::Skipped => ("－", pal::FAINT, false),
            };
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .text_color(rgb(if st == StepState::Todo { pal::SUB } else { pal::TXT }))
                .when(bold, |d| d.font_weight(FontWeight::BOLD))
                .child(div().w(u(14.)).flex_none().text_color(rgb(color)).child(mark))
                .child(*label)
                .when(st == StepState::Skipped, |d| d.child(div().text_color(rgb(pal::SUB)).child("（使い回し）")))
        });
        let login_hint = (stage == "login").then(|| {
            div()
                .text_color(rgb(pal::WARN_INK))
                .child("開いた LotDsp の窓で、ID・パスワードを入れてログインしてください。ロット番号は入れてあります。")
        });
        note_box(pal::ACCBG, pal::ACC)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_none().font_family(mono_font()).font_weight(FontWeight::BOLD).child(lot.clone()))
                    // 1 段に収める（どこから読むかは下の段の名前〈LotDsp に届くか…〉で分かる。見出しの札と同じ「引いています」）。
                    // 長いロット番号でも経過秒を押し出さない（字の方を … で切る）
                    .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child("を引いています"))
                    .child(
                        div()
                            .flex_none()
                            .font_family(mono_font())
                            .text_color(rgb(pal::ACC))
                            .font_weight(FontWeight::BOLD)
                            .child(format!("{secs} 秒")),
                    ),
            )
            .child(div().flex().flex_col().gap(u(2.)).pl(u(2.)).children(rows))
            .children(login_hint)
            .child(div().flex().justify_end().child(if *cancelling {
                btn("calcCancel", "中止しています…").text_color(rgb(pal::SUB)).cursor_default()
            } else {
                btn("calcCancel", "中止")
                    .tooltip(tip("LotDsp を読むのを止めます"))
                    .on_click(move |_, _, cx| me.update(cx, |c, cx| c.cancel(cx)))
            }))
    }

    fn fail_panel(&mut self, cx: &mut Context<Self>) -> Div {
        let Search::Failed { lot, kind, message, login_window } = &self.search else { return div() };
        let g = guide(kind, *login_window);
        let me = cx.entity();
        let acts = g.acts.iter().enumerate().map(|(i, a)| {
            let me = me.clone();
            let a = *a;
            let label: SharedString = match a {
                Act::Retry => "もう一度検索".into(),
                Act::Window => "LotDsp の窓で引く".into(),
                Act::Import => "HTML を取り込む".into(),
                Act::OpenLotDsp => "LotDsp を開く ↗".into(),
            };
            let id = SharedString::from(format!("calcAct-{i}"));
            let b = if i == 0 { btn_primary(id, label) } else { crate::widgets::btn_mini(id, label) };
            b.on_click(move |_, _, cx| {
                me.update(cx, |c, cx| match a {
                    Act::Retry => {
                        c.search = Search::Idle;
                        c.search(false, cx)
                    }
                    Act::Window => {
                        c.search = Search::Idle;
                        c.search(true, cx)
                    }
                    Act::Import => {
                        c.import_open = true;
                        cx.notify()
                    }
                    Act::OpenLotDsp => c.open_lotdsp(cx),
                })
            })
        });
        let (bg, line, ink) =
            if kind == "cancelled" { (pal::SURFACE_2, pal::LINE, pal::TXT) } else { (pal::DANGER_BG, pal::DANGER_LINE, pal::DANGER) };
        note_box(bg, line)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(6.))
                    .text_color(rgb(ink))
                    .font_weight(FontWeight::BOLD)
                    .child(if kind == "cancelled" { "■" } else { "⚠" })
                    .child(div().flex_1().child(g.title)),
            )
            .child(div().child(div().text_color(rgb(pal::TXT)).child(format!("次に: {}", g.next))))
            .child(div().flex().flex_wrap().gap(u(6.)).children(acts))
            .when(!message.is_empty(), |d| {
                d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(format!(
                    "{}{}",
                    if lot.is_empty() { String::new() } else { format!("{lot}: ") },
                    message
                )))
            })
    }

    /// 取り込みの知らせ。compact: 「計算するロット」の要約の中の 1 行（ロット番号・どこから・何時は言わない。どこからは見出しの
    /// 道筋に、何時は字の説明に出す）。
    pub(super) fn report_panel(
        &mut self,
        (rep, via, hm): (serde_json::Value, String, String),
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let (n, warn, planned, renamed) = data::report_counts(&rep);
        let lines = data::report_lines(&rep);
        let me = cx.entity();
        let open = self.report_open && !lines.is_empty();
        let lot = data::text(rep.get("lot_no"));
        let head = div()
            .id("calcReport")
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .when(!lines.is_empty(), |d| {
                d.cursor_pointer().on_click(move |_, _, cx| {
                    me.update(cx, |c, cx| {
                        c.report_open = !c.report_open;
                        cx.notify();
                    })
                })
            })
            .tooltip(tip(format!("{via} から {hm} に取り込みました")))
            .child(
                div()
                    .text_color(rgb(if warn > 0 { pal::WARN_INK } else { pal::OK_INK }))
                    .font_weight(FontWeight::BOLD)
                    .child(if warn > 0 { "⚠" } else { "✓" }),
            )
            .when(!compact, |d| d.child(div().font_family(mono_font()).font_weight(FontWeight::BOLD).child(lot)))
            .child(if compact { format!("{n} 工程を取り込み") } else { format!("{n} 工程を取り込みました") })
            .when(warn > 0, |d| d.child(flag(format!("注意 {warn}"), Tone::Warn)))
            .when(planned > 0, |d| d.child(flag(format!("未実績 {planned}"), Tone::Plain)))
            .when(renamed > 0, |d| d.child(flag(format!("読み替え {renamed}"), Tone::Plain)))
            .when(!lines.is_empty(), |d| d.child(div().text_color(rgb(pal::SUB)).child(if open { "▴ 閉じる" } else { "▾ 中身" })));
        let (bg, line) = if warn > 0 { (pal::AMBER_SOFT, pal::AMBER) } else { (pal::OK_SOFT, pal::OK) };
        let b = if compact { note_box(bg, line).py(u(4.)).px(u(6.)) } else { note_box(bg, line) };
        b.child(head)
            .when(open, |d| {
                d.child(div().flex().flex_col().gap(u(2.)).children(
                    lines.into_iter().map(|(w, t)| div().text_color(rgb(if w { pal::WARN_INK } else { pal::TXT })).child(format!("・{t}"))),
                ))
            })
            .when(!compact, |d| d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(format!("{via}・{hm}"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_says_what_happened_and_what_to_do() {
        for k in [
            "invalid",
            "busy",
            "cancelled",
            "disabled",
            "unreachable",
            "no_browser",
            "browser",
            "login",
            "not_found",
            "screen",
            "parse",
            "not_ready",
            "timeout",
            "??",
        ] {
            let g = guide(k, true);
            assert!(!g.title.is_empty() && !g.next.is_empty(), "{k}");
        }
        // ログインが要る: 窓を開いて引く操作が主（先頭）
        assert_eq!(guide("login", true).acts.first(), Some(&Act::Window));
        // 窓が使えない設定なら、LotDsp を開いて取り込む
        assert!(!guide("login", false).acts.contains(&Act::Window));
        assert!(guide("unreachable", false).acts.contains(&Act::Import));
    }

    #[test]
    fn steps_follow_the_stage() {
        let l = steps("direct", false);
        assert_eq!(l.len(), 6);
        assert_eq!(step_state(l, 0, "search", false), StepState::Done);
        assert_eq!(step_state(l, 1, "search", true), StepState::Skipped);
        assert_eq!(step_state(l, 3, "search", false), StepState::Now);
        assert_eq!(step_state(l, 4, "search", false), StepState::Todo);
        assert!(steps("direct", true).iter().any(|s| s.0 == "login"));
        assert_eq!(steps("api", false).len(), 2);
    }
}
