//! 権限の頁（開発者だけ）: 開発者の名簿（共有の置き場の roles.json。dt_core::roles）を見て、足す・外す。
//! 足す相手は、使用状況に記録のある人から選ぶ（ログイン名を思い出させない）か、ログイン名を打つ。
//! 名簿が空の間は「だれでも開発者」なので、それを帯で知らせる（いまの困りごと: 自分以外も開発者になっている）。

use super::*;

/// 表の幅（ログイン名・出どころ・最後に使った・PC・操作）。
const W_NAME: f32 = 180.;
const W_LAST: f32 = 120.;
const W_OP: f32 = 120.;

impl SettingsWindow {
    /// 名簿を読む。
    /// 「権限」の頁を開く（名簿が無くなった知らせの帯から）。
    pub fn open_roles(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        self.shown = true;
        self.load_me(cx);
        self.show(Page::Roles, cx);
    }

    pub(super) fn load_roles(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/roles", String::new());
        cx.spawn(async move |this, cx| {
            let v = t.await;
            let _ = this.update(cx, |me, cx| {
                me.roles = Some(v);
                cx.notify();
            });
        })
        .detach();
    }

    /// 名簿を names にする（言葉を出し、読み直す）。
    fn save_roles(&mut self, names: Vec<String>, msg: String, cx: &mut Context<Self>) {
        let t = api(cx).send(cx, "POST", "/api/roles", json!({"developers": names}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                match &r {
                    Ok(_) => Self::say(msg, false, cx),
                    Err(e) => Self::say(e.clone(), true, cx),
                }
                me.roles = Some(r);
                // 自分の権限の札も読み直す
                me.load_me(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn roles_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let v = match &self.roles {
            None => return sub("読んでいます…").into_any_element(),
            Some(Err(e)) => return err_text(format!("権限を読めません: {e}")).into_any_element(),
            Some(Ok(v)) => v.clone(),
        };
        let strs = |x: &Value| -> Vec<String> { x.as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default() };
        let devs = strs(&v["developers"]);
        let conf = strs(&v["configUsers"]);
        let everyone = v["everyone"] == true;
        // 名簿のファイルだけが消えている（写しで決めている）ときは直せる: 直せば共有にも置き直る
        let lost = v["lost"] == true;
        let shared = v["shared"] == true && (v["copy"] != true || lost);
        let my = s(&v["me"]["login"]);
        let is = |list: &[String], n: &str| list.iter().any(|x| x.eq_ignore_ascii_case(n));
        // 使用状況の記録（ログイン名ごとに: PC・最後に使った秒・使用中か）
        let mut seen: Vec<(String, Vec<String>, Option<i64>, bool)> = vec![];
        for r in self.fleet.as_ref().and_then(|f| f["rows"].as_array()).into_iter().flatten() {
            let login = s(&r["login"]);
            if login.is_empty() {
                continue;
            }
            let (pc, ago_s, act) = (s(&r["pc"]), r["agoSec"].as_i64(), r["active"] == true);
            match seen.iter_mut().find(|x| x.0.eq_ignore_ascii_case(&login)) {
                Some(x) => {
                    x.1.push(pc);
                    x.2 = match (x.2, ago_s) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                    x.3 |= act;
                }
                None => seen.push((login, vec![pc], ago_s, act)),
            }
        }
        let last_of = |n: &str| {
            seen.iter().find(|x| x.0.eq_ignore_ascii_case(n)).map(|x| if x.3 { "いま".to_string() } else { ago(x.2) }).unwrap_or("—".into())
        };

        // ---- いまの決まり（帯）: だれでも開発者か・名簿の人だけか
        let band =
            if everyone {
                div()
                    .id("rolesEveryone")
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .px(u(12.))
                    .py(u(8.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(pal::AMBER))
                    .bg(rgb(pal::AMBER_SOFT))
                    .text_color(rgb(pal::AMBER_INK))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("⚠ いまは名簿が空なので、使っている人はだれでも開発者です（{} 人）", seen.len().max(1))),
                    )
                    .child(div().text_size(u(fs::SM)).child(
                        "下の「使っている人」から開発者にする人を選ぶと、名簿の人だけが開発者になります（あなたも名簿に入ります）。",
                    ))
                    .into_any_element()
            } else {
                div()
                    .px(u(12.))
                    .py(u(8.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::SURFACE_2))
                    .child(format!(
                        "名簿の {} 人だけが開発者です。ほかの人は利用者（設定の窓は「この PC」だけ）です。",
                        devs.len() + conf.iter().filter(|c| !is(&devs, c)).count()
                    ))
                    .into_any_element()
            };

        // ---- 開発者の名簿
        let head = trow(
            vec![
                (Some(W_NAME), false, th("ログイン名")),
                (None, false, th("どこで決めたか")),
                (Some(W_LAST), false, th("最後に使った")),
                (Some(W_OP), false, th("")),
            ],
            true,
        );
        let mut table = div().flex().flex_col().child(head);
        let mut names: Vec<(String, bool)> = devs.iter().map(|n| (n.clone(), true)).collect();
        names.extend(conf.iter().filter(|c| !is(&devs, c)).map(|c| (c.clone(), false)));
        if names.is_empty() {
            table = table.child(div().px(u(10.)).py(u(8.)).child(sub("まだだれもいません（だれでも開発者）")));
        }
        for (i, (n, in_shared)) in names.iter().enumerate() {
            let me_row = n.eq_ignore_ascii_case(&my);
            let name = div()
                .flex()
                .items_center()
                .gap(u(4.))
                .child(div().font_weight(FontWeight::BOLD).child(n.clone()))
                .when(me_row, |d| d.child(tag(Tag::Me, "あなた")));
            let src = if *in_shared { "名簿" } else { "この PC の設定" };
            let op: AnyElement = if !*in_shared {
                sub("config.json で外す").into_any_element()
            } else if me_row {
                op_btn(SharedString::from(format!("role-x-{i}")), "外す", false, W_OP - 20.)
                    .opacity(0.5)
                    .cursor_default()
                    .tooltip(tip("自分は外せません（だれも権限を直せなくならないように）。ほかの開発者に外してもらいます"))
                    .into_any_element()
            } else {
                let rest: Vec<String> = devs.iter().filter(|d| !d.eq_ignore_ascii_case(n)).cloned().collect();
                let msg = format!("{n} を開発者から外しました");
                op_btn(SharedString::from(format!("role-x-{i}")), "外す", false, W_OP - 20.)
                    .when(!shared, |b| b.opacity(0.5).cursor_default())
                    .when(shared, |b| b.on_click(cx.listener(move |me, _, _, cx| me.save_roles(rest.clone(), msg.clone(), cx))))
                    .into_any_element()
            };
            table = table.child(trow(
                vec![
                    (Some(W_NAME), false, name.into_any_element()),
                    (None, false, sub(src).into_any_element()),
                    (Some(W_LAST), false, div().child(last_of(n)).into_any_element()),
                    (Some(W_OP), false, op),
                ],
                false,
            ));
        }
        // ログイン名を打って足す
        let typed = self.role_input.read(cx).value().trim().to_string();
        let add_typed = {
            let mut list = devs.clone();
            list.push(typed.clone());
            let msg = format!("{typed} を開発者にしました");
            btn_primary("role-add", "開発者にする").when(typed.is_empty() || !shared, |b| b.opacity(0.5).cursor_default()).when(
                !typed.is_empty() && shared,
                |b| {
                    b.on_click(cx.listener(move |me, _, w, cx| {
                        me.role_input.update(cx, |i, cx| i.set_value("", w, cx));
                        me.save_roles(list.clone(), msg.clone(), cx);
                    }))
                },
            )
        };
        let add = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .mt(u(6.))
            .child(sub("ログイン名で足す"))
            .child(div().w(u(220.)).child(Input::new(&self.role_input)))
            .child(add_typed);
        let set_by = s(&v["setBy"]);
        let foot = (!set_by.is_empty()).then(|| sub(format!("最後に決めた人: {set_by}・{}", md(&s(&v["setAt"])))));
        let restore = lost.then(|| {
            let list = devs.clone();
            div()
                .id("rolesLost")
                .flex()
                .items_center()
                .gap(u(10.))
                .px(u(12.))
                .py(u(8.))
                .rounded(u(6.))
                .border_1()
                .border_color(rgb(pal::AMBER))
                .bg(rgb(pal::AMBER_SOFT))
                .text_color(rgb(pal::AMBER_INK))
                .child(div().flex_1().min_w_0().child(
                    "⚠ 共有の名簿（roles.json）が無くなったか壊れているので、この PC の写しで決めています。写しの無い PC では、だれでも開発者になることがあります。",
                ))
                .child(btn_primary("roles-restore", "名簿を置き直す").on_click(cx.listener(move |me, _, _, cx| {
                    me.save_roles(list.clone(), "名簿を共有に置き直しました".into(), cx)
                })))
        });
        let reach = (!shared).then(|| {
            err_text(if v["shared"] == true {
                "共有の名簿を読めないので、この PC の写しを出しています（直せません）".to_string()
            } else {
                "配布の置き場（共有フォルダ）に届かないので、名簿を直せません。この PC の写しで決めています".to_string()
            })
        });
        let list_card = card()
            .id("rolesList")
            .child(sec("開発者の名簿").child(tag(Tag::Dev, "開発者")))
            .child(sub("開発者は、版を置く・配る、使用状況の記録を消す、表示の初期値と既定のフィルタを決める、この名簿を直すことができます。名簿は配布の置き場に置き、どの PC にも同じに効きます。"))
            .child(band)
            .children(restore)
            .children(reach)
            .child(table)
            .child(add)
            .children(foot);

        // ---- 使っている人（使用状況の記録から。まだ名簿にいない人）
        let others: Vec<_> = seen.iter().filter(|x| !is(&devs, &x.0) && !is(&conf, &x.0)).cloned().collect();
        let mut people =
            card().id("rolesPeople").child(sec("使っている人").child(sub(format!("使用状況の記録から・{} 人", others.len())))).child(trow(
                vec![
                    (Some(W_NAME), false, th("ログイン名")),
                    (None, false, th("PC")),
                    (Some(W_LAST), false, th("最後に使った")),
                    (Some(W_OP), false, th("")),
                ],
                true,
            ));
        if others.is_empty() {
            people = people.child(div().px(u(10.)).py(u(8.)).child(sub("名簿にいない人はいません")));
        }
        for (i, (login, pcs, ago_s, act)) in others.into_iter().enumerate() {
            let mut list = devs.clone();
            list.push(login.clone());
            let msg = format!("{login} を開発者にしました");
            let me_row = login.eq_ignore_ascii_case(&my);
            people = people.child(trow(
                vec![
                    (
                        Some(W_NAME),
                        false,
                        div()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .child(login.clone())
                            .when(me_row, |d| d.child(tag(Tag::Me, "あなた")))
                            .into_any_element(),
                    ),
                    (None, false, div().overflow_hidden().text_ellipsis().child(pcs.join("・")).into_any_element()),
                    (Some(W_LAST), false, div().child(if act { "いま".into() } else { ago(ago_s) }).into_any_element()),
                    (
                        Some(W_OP),
                        false,
                        op_btn(SharedString::from(format!("role-add-{i}")), "開発者にする", false, W_OP - 20.)
                            .when(!shared, |b| b.opacity(0.5).cursor_default())
                            .when(shared, |b| b.on_click(cx.listener(move |me, _, _, cx| me.save_roles(list.clone(), msg.clone(), cx))))
                            .into_any_element(),
                    ),
                ],
                false,
            ));
        }
        two(list_card, people).into_any_element()
    }
}
