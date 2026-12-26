//! 使用の禁止と許可（使用状況の頁の中。決まりは dt_core::access）: 止める欄（だれを・いつまで・理由）・許可するボタン・止めている札。

use super::*;
use crate::widgets::btn_danger;

/// 止めようとしている相手と、選んでいる物。
pub(super) struct Stop {
    pub key: String,
    login: String,
    pc: String,
    scope: &'static str,
    term: &'static str,
    /// 開発者をまだ決めていない（だれも禁止できない）
    pub nobody: bool,
    /// この PC の版には効かないときの断り
    old: Option<String>,
    /// 欄を見える所まで送った（開いたときに 1 度だけ）
    pub seen: std::rc::Rc<std::cell::Cell<bool>>,
    /// できなかった訳（欄を閉じずに、欄の中に出す）
    err: Option<String>,
}

impl Stop {
    /// この PC には効かないときの断り（その人のすべての PC を禁止したなら、ほかの PC には効くことも言う）。
    fn caveat(&self) -> Option<String> {
        let more = if self.scope == "person" {
            format!("（{} のほかの PC では使えなくなります）", self.login)
        } else {
            String::new()
        };
        self.old.as_ref().map(|t| format!("{t}{more}"))
    }
}

const TERMS: [(&str, &str); 4] = [("5m", "5 分"), ("1h", "1 時間"), ("today", "今日中"), ("open", "許可するまで")];

/// 止めている残り（「許可するまで」「あと 12 分」「23:59 まで」）。
pub(crate) fn left(b: &Value, now: chrono::NaiveDateTime) -> String {
    match dt_core::presence::parse(&b["until"]) {
        None => "許可するまで".into(),
        Some(t) if (t - now).num_minutes() < 60 => format!("あと {} 分", (t - now).num_minutes() + 1),
        Some(t) if t.date() == now.date() => format!("{} まで", t.format("%H:%M")),

        Some(t) => format!("{} まで", t.format("%-m/%-d %H:%M")),
    }
}

/// 古い版の PC には効かないことの断り（従う版なら None）。
pub(super) fn too_old(r: &Value) -> Option<String> {
    (r["obeys"] == false).then(|| format!("⚠ この PC は版 {} なので、更新するまで効きません", s(&r["version"])))
}

/// だれを止めているか（「この PC だけ」の普通の形なら None）。
pub(super) fn whom(b: &Value) -> Option<String> {
    whom_of(b["scope"].as_str().unwrap_or(""), &s(&b["pc"]), &s(&b["login"]))
}

fn whom_of(scope: &str, pc: &str, login: &str) -> Option<String> {
    match scope {
        "person" => Some(format!("{login} のすべての PC")),
        "pc" => Some(format!("{pc} を使う全員")),
        _ => None,
    }
}

/// 名前の後に助詞を続ける（英数で終わる名前の後だけ、空きを 1 つ入れる）。
pub(super) fn then(name: &str, rest: &str) -> String {
    format!("{name}{}{rest}", if name.ends_with(|c: char| c.is_ascii_alphanumeric()) { " " } else { "" })
}

impl SettingsWindow {
    /// 止めている札と残り（指を乗せると、だれがいつ・理由）。
    pub(super) fn stop_tag(r: &Value) -> Option<AnyElement> {
        let b = &r["blocked"];
        b.is_object().then(|| {
            let why = Some(s(&b["reason"])).filter(|x| !x.is_empty()).map(|x| format!("\n理由: {x}")).unwrap_or_default();
            let of = whom(b).map(|w| format!("（{w}）")).unwrap_or_default();
            div()
                .id(SharedString::from(format!("stopped-{}", s(&r["key"]))))
                .flex()
                .flex_col()
                .items_start()
                .tooltip(tip(format!("{} が {} に禁止しました{of}{why}", s(&b["by"]), md(&s(&b["at"])))))
                .child(tag(Tag::Stop, "禁止中"))
                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::DANGER)).child(left(b, dt_core::presence::now())))
                .into_any_element()
        })
    }

    /// 使用を禁止する・許可する（行のボタン。禁止できない相手〈自分・開発者〉は None）。
    pub(super) fn stop_btn(&self, r: &Value, w: f32, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let key = s(&r["key"]);
        let id = SharedString::from(format!("stop-{key}"));
        if r["blocked"].is_object() {
            let b = r["blocked"].clone();
            return Some(op_btn(id, "許可する", true, w).on_click(cx.listener(move |me, _, win, cx| me.allow(&b, win, cx))));
        }
        if r["developer"] == true || r["key"] == self.me["key"] {
            return None;
        }
        let r = r.clone();
        let on = self.stop.as_ref().is_some_and(|x| x.key == key);
        // ふだんは目立たせない（赤は、要更新の印と、欄の中の決めるボタンだけ）
        Some(op_btn(id, "使用を禁止", false, w).when(on, |d| d.border_color(rgb(pal::DANGER)).text_color(rgb(pal::DANGER))).on_click(
            cx.listener(move |me, _, win, cx| {
                if me.stop.as_ref().is_some_and(|x| x.key == key) {
                    return me.stop_close(cx);
                }
                me.stop_open(&r, win, cx);
            }),
        ))
    }

    /// 禁止する欄を開く。
    fn stop_open(&mut self, r: &Value, win: &mut Window, cx: &mut Context<Self>) {
        self.stop_why.update(cx, |i, cx| i.set_value("", win, cx));
        self.stop = Some(Stop {
            key: s(&r["key"]),
            login: s(&r["login"]),
            pc: s(&r["pc"]),
            scope: "here",
            term: "open",
            nobody: self.fleet.as_ref().is_some_and(|f| f["named"] == false),
            old: too_old(r),
            seen: Default::default(),
            err: None,
        });
        cx.notify();
    }

    /// 許可する（人・PC ごと止めていれば、まとめて許すことを確かめる）。
    fn allow(&mut self, b: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let id = s(&b["id"]);
        let name = whom(b).unwrap_or_else(|| format!("{}（{}）", s(&b["pc"]), s(&b["login"])));
        let msg = then(&name, &format!("の使用を許可しました。{SOON}"));
        let go = move |me: &mut Self, cx: &mut Context<Self>| me.post("/api/presence/allow", json!({"id": id}), cx, move |_| msg);
        if whom(b).is_some() {
            self.confirm(then(&name, "の使用を禁止しています。まとめて許可しますか？"), "許可する", window, cx, go);
        } else {
            go(self, cx);
        }
    }

    /// 止める欄を閉じる。
    pub(super) fn stop_close(&mut self, cx: &mut Context<Self>) {
        self.stop = None;
        cx.notify();
    }

    /// 欄を枠ごと（矢印は欄の中を動き、Esc は欄だけを閉じる）。
    fn stop_zone(&self, body: impl IntoElement, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        crate::keys::popup("stopForm", move |_, cx| me.update(cx, |me, cx| me.stop_close(cx)), body)
    }

    /// 選ぶ物を変えるボタンの組（だれを・いつまで）。
    fn stop_seg(
        &self,
        id: &'static str,
        now: &'static str,
        of: Vec<(&'static str, String)>,
        f: fn(&mut Stop, &'static str),
        cx: &mut Context<Self>,
    ) -> Div {
        filter_seg().children(of.into_iter().map(|(k, t)| {
            filter_btn(SharedString::from(format!("{id}-{k}")), t, now == k).on_click(cx.listener(move |me: &mut Self, _, _, cx| {
                if let Some(s) = me.stop.as_mut() {
                    f(s, k);
                    s.err = None;
                }
                cx.notify();
            }))
        }))
    }

    /// 止める欄: だれの何か → だれを → いつまで → 理由 → 何が起きるか → 止める。lines = 1 なら狭い欄（見出しを上に、選ぶ物を縦に）。
    pub(super) fn stop_form(&self, cx: &mut Context<Self>) -> Option<Div> {
        let st = self.stop.as_ref()?;
        let title = div().font_weight(FontWeight::BOLD).text_size(u(15.)).child(format!("{}（{}）の使用を禁止する", st.pc, st.login));
        let no = btn("stopNo", "やめる").on_click(cx.listener(|me, _, _, cx| me.stop_close(cx)));
        if st.nobody {
            let body = div()
                .flex()
                .flex_col()
                .gap(u(9.))
                .child(title)
                .child("開発者をまだ決めていないので、だれの使用も禁止できません（決めるまでは、全員が開発者です）。")
                .child(
                    div()
                        .flex()
                        .gap(u(8.))
                        .child(
                            btn_primary("stopRoles", "「権限」の頁で開発者を決める")
                                .on_click(cx.listener(|me, _, _, cx| me.show(Page::Roles, cx))),
                        )
                        .child(no),
                );
            return Some(self.stop_zone(body, cx));
        }
        let label = |t: &'static str| div().flex_none().w(u(64.)).text_color(rgb(pal::SUB)).child(t);
        let scopes = vec![
            ("here", "この PC のこの人".to_string()),
            ("person", format!("{} のすべての PC", st.login)),
            ("pc", "この PC を使う全員".into()),
        ];
        let who = self.stop_seg("stop-who", st.scope, scopes, |s, v| s.scope = v, cx);
        let terms = TERMS.into_iter().map(|(k, t)| (k, t.to_string())).collect();
        let term = self.stop_seg("stop-term", st.term, terms, |s, v| s.term = v, cx);
        let why = div().flex_1().min_w_0().max_w(u(620.)).child(crate::widgets::field(&self.stop_why, Input::new(&self.stop_why)));
        let go = btn_danger("stopGo", "使用を禁止する").on_click(cx.listener(|me, _, _, cx| me.stop_go(cx)));
        let row = || div().flex().items_center().gap(u(10.));
        // 古い版の PC には効かない。「使えません」と食い違わないよう、断りだけを出す
        let says = match st.caveat() {
            Some(t) => div().text_color(rgb(pal::WARN_INK)).child(t),
            None => sub(self.stop_says(st)),
        };
        let err = st.err.clone().map(|e| err_text(format!("⚠ 禁止できませんでした: {e}")));
        let body = div().flex().flex_col().gap(u(9.));
        let body = body
            .child(title)
            .child(row().child(label("だれを")).child(div().flex().child(who)))
            .child(row().child(label("いつまで")).child(term))
            .child(row().child(label("理由")).child(why))
            .children(err.map(|e| e.pl(u(74.))))
            .child(row().flex_wrap().pl(u(74.)).child(go).child(no).child(says));
        Some(self.stop_zone(body, cx))
    }

    /// 禁止すると何が起きるか。
    fn stop_says(&self, st: &Stop) -> String {
        let target = match st.scope {
            "person" => format!("{} は、どの PC でも", st.login),
            "pc" => format!("{} では、だれも（開発者を除く）", st.pc),
            _ => format!("{} の {} は", st.pc, st.login),
        };
        let long = match st.term {
            "open" => "許可されるまで",
            "today" => "今日のあいだ",
            "1h" => "1 時間",
            _ => "5 分のあいだ",
        };
        format!("{target}、{long} DefectTrace を使えません（{SOON}）")
    }

    /// 止める。できなければ欄も書いた理由も残し、訳を欄の中に出す。
    fn stop_go(&mut self, cx: &mut Context<Self>) {
        let Some(st) = &self.stop else { return };
        let why = self.stop_why.read(cx).value().to_string();
        let name = whom_of(st.scope, &st.pc, &st.login).unwrap_or_else(|| format!("{}（{}）", st.pc, st.login));
        let when = st.caveat().unwrap_or_else(|| SOON.into());
        let t = api(cx).send(cx, "POST", "/api/presence/block", json!({"key": st.key, "scope": st.scope, "term": st.term, "reason": why}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| match (r, me.stop.as_mut()) {
                (Err(e), Some(s)) => {
                    s.err = Some(e);
                    cx.notify();
                }
                (Err(e), None) => Self::say(e, true, cx),
                (Ok(_), _) => {
                    me.stop = None;
                    Self::say(then(&name, &format!("の使用を禁止しました。{when}")), false, cx);
                    me.reload(cx);
                }
            });
        })
        .detach();
    }

    /// 撮影の場面: 名前に pc を含む行の欄を開く。
    pub(super) fn demo_stop(&mut self, key: &str, cx: &mut Context<Self>) {
        let (pc, login) = key.split_once('@').unwrap_or((key, ""));
        self.stop = Some(Stop {
            key: key.into(),
            login: login.into(),
            pc: pc.into(),
            scope: "here",
            term: "open",
            nobody: false,
            old: None,
            seen: Default::default(),
            err: None,
        });
        cx.notify();
    }
}

/// 相手の画面に届くまで（心拍の間。いま使っていない PC にも当てはまる言い方にする）
const SOON: &str = "開いている画面には 20 秒ほどで届きます";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_ones_it_stopped() {
        let of = |scope: &str| then(&whom_of(scope, "検査PC-01", "ito").unwrap_or("検査PC-01（ito）".into()), "の使用");
        assert_eq!(
            [of("here"), of("person"), of("pc")],
            ["検査PC-01（ito）の使用", "ito のすべての PC の使用", "検査PC-01 を使う全員の使用"]
        );
    }

    #[test]

    fn says_how_long_it_stays() {
        let now = dt_core::presence::parse(&json!("2026-12-26T09:00:00")).unwrap();
        let l = |u: Value| left(&json!({"until": u}), now);
        assert_eq!(l(Value::Null), "許可するまで");
        assert_eq!(l(json!("2026-12-26T09:04:30")), "あと 5 分");
        assert_eq!(l(json!("2026-12-26T23:59:59")), "23:59 まで");
    }
}
