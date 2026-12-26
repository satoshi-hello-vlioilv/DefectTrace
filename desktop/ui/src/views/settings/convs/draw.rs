//! 変換表の頁を描く（一覧・判定表・セルの小窓・実データ・履歴・取り込み）。状態と操作は親（convs.rs）。

use super::*;
use crate::keys::{KeySpot, Spot};
use crate::shell::CloseTop;

/// セルの小窓に出す実データの値の数・まだ表に無い値の数
const VALUES: usize = 14;
/// 表の中に薄い行で出す、まだ表に無い値の数
const GHOSTS: usize = 4;

fn small(t: impl Into<SharedString>) -> Div {
    div().text_size(u(12.5)).text_color(rgb(pal::SUB)).max_w_full().child(t.into())
}
fn strong(t: impl Into<SharedString>) -> Div {
    div().flex_none().text_size(u(14.)).font_weight(FontWeight::BOLD).whitespace_nowrap().child(t.into())
}
/// 空の値は、空と分かる字で。
fn seen(v: &str) -> String {
    if v.is_empty() {
        "（空欄）".into()
    } else {
        v.into()
    }
}
fn count(n: u64) -> String {
    format!("{} 件", crate::model::fmt_n(n))
}
fn col() -> Div {
    div().flex().flex_col().gap(u(12.)).min_w_0()
}
fn row() -> Div {
    div().flex().items_center().gap(u(8.)).min_w_0()
}

/// 一覧に並ぶ表（id・表・書きかけか）
type Listed = Vec<(String, Table, bool)>;

const NEW: &str = "＋ 新しい変換表";

impl SettingsWindow {
    pub(in crate::views::settings) fn convs_page(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let c = convs(cx).read(cx);
        let problem = c.problem.clone();
        let t = self.conv_now();
        let main = match (&self.conv.side, t) {
            (Side::History(_), _) => self.conv_history_view(narrow(window), cx),
            (Side::Import(_), _) => self.conv_import_view(cx),
            (_, None) => self.conv_welcome(window, cx),
            (_, Some(t)) => self.conv_editor(&t, window, cx),
        };
        let list = if narrow(window) { 200. } else { 236. };
        let page = div()
            .flex()
            .items_start()
            .gap(u(14.))
            .child(div().w(u(list)).flex_none().child(self.conv_list(window, cx)))
            .child(main.flex_1());
        col()
            .when(!problem.is_empty(), |d| {
                d.child(err_text(format!("共有の変換表を読めません（{problem}）。この PC の写しで動いています。")))
            })
            .child(page)
            .into_any_element()
    }

    // ------------------------------------------------------------ 一覧
    fn conv_tools(&self, cx: &Context<Self>) -> Div {
        // いま見ている物の印（一覧の選びと同じ色）
        let lit = |b: Stateful<Div>, on: bool| b.when(on, |b| b.bg(rgb(pal::ACCBG)).border_color(rgb(pal::ACC)).text_color(rgb(pal::ACC)));
        row()
            .gap(u(4.))
            .child(
                lit(btn_mini("cvIn", "取り込む"), matches!(self.conv.side, Side::Import(_)))
                    .flex_1()
                    .justify_center()
                    .tooltip(tip("LotScope・DefectTrace で書き出した変換表のファイルを取り込みます（入れる前に違いを見せます）"))
                    .on_click(cx.listener(|me, _, _, cx| me.conv_import(cx))),
            )
            .child(
                btn_mini("cvOut", "書き出す")
                    .flex_1()
                    .justify_center()
                    .tooltip(tip("すべての変換表を 1 つのファイルに書き出します"))
                    .on_click(cx.listener(|me, _, w, cx| me.conv_export(w, cx))),
            )
            .child(
                lit(btn_mini("cvHist", "履歴"), matches!(self.conv.side, Side::History(_)))
                    .flex_1()
                    .justify_center()
                    .tooltip(tip("直した記録を見て、前の形に戻します"))
                    .on_click(cx.listener(|me, _, _, cx| me.conv_history(cx))),
            )
    }

    /// 「＋ 新しい変換表」と、読む項目を選ぶ小窓
    /// main: 主のボタンか（まだ 1 つも無い所の案内だけ。ふだんの主は「この表を保存」）
    fn conv_new_btn(&self, main: bool, window: &Window, cx: &Context<Self>) -> Div {
        let open = self.conv.pop == Some(Pop::New(main));
        let b = if main { btn_primary("cvFirst", NEW) } else { btn("cvNew", NEW).text_color(rgb(pal::ACC)) };
        let b = b.py(u(5.)).justify_center().on_click(cx.listener(move |me, _, _, cx| {
            me.conv.pop = (!open).then_some(Pop::New(main));
            cx.notify();
        }));
        let d = div().relative().flex_none().child(b);
        if !open {
            return d;
        }
        let me = cx.entity().downgrade();
        let known = self.conv.known.iter().map(|c| {
            let k = c.clone();
            btn_mini(SharedString::from(format!("cvk-{c}")), c.clone())
                .text_color(rgb(pal::TXT))
                .on_click(cx.listener(move |me, _, _, cx| me.conv_for_column(&k, cx)))
        });
        let body = pop_box(460.)
            .child(strong("どの項目を読みますか"))
            .child(small("読んだデータにある項目です。選ぶと、実際の値を見ながら読み替えを作れます。"))
            .child(row().flex_wrap().gap(u(5.)).children(known))
            .child(
                row()
                    .child(btn("cvkNone", "項目を選ばずに作る").on_click(cx.listener(|me, _, _, cx| me.conv_for_column("新しい項目", cx)))),
            );
        d.child(dismiss(window, move |_, cx| {
            let _ = me.update(cx, |me, cx| {
                me.conv.pop = None;
                cx.notify();
            });
        }))
        .child(float_below(false, body))
    }

    fn conv_badges(t: &Table, draft: bool) -> Vec<Div> {
        let mut v = vec![];
        if draft {
            v.push(tag(Tag::Me, "書きかけ"));
        }
        if !t.apply.on() {
            v.push(tag(Tag::On, "切").bg(rgb(pal::PLAIN_SOFT)).border_color(rgb(pal::LINE)).text_color(rgb(pal::PLAIN_INK)));
        }
        v
    }

    /// 一覧の区分（読み替える・足す）と、絞り込みに当たる表。
    fn conv_groups(&self) -> [(&'static str, Listed); 2] {
        let q = conversions::norm(&self.conv.find);
        let hit = |t: &Table| {
            let words = std::iter::once(&t.name).chain(t.inputs.iter().flat_map(|i| &i.columns)).chain(t.rows.iter().map(|r| &r.out));
            q.is_empty() || words.into_iter().any(|w| conversions::norm(w).contains(&q)) || conversions::norm(&t.summary()).contains(&q)
        };
        let (a, b): (Vec<_>, Vec<_>) = self.conv_list_of().into_iter().filter(|x| hit(&x.1)).partition(|x| x.1.apply.replaces());
        [("値を読み替える", a), ("新しい項目を足す", b)]
    }

    fn conv_list(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let mut d = card().p(u(10.)).gap(u(8.)).child(self.conv_new_btn(false, window, cx).w_full());
        if conversions::current().tables.len() > 6 {
            d = d.child(self.conv_field(At::Find, "表・項目・値で探す", window, cx));
        }
        for (g, list) in self.conv_groups() {
            if list.is_empty() {
                continue;
            }
            d = d.child(div().pt(u(4.)).px(u(4.)).text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child(g));
            for (id, t, draft) in list {
                // 履歴・取り込みを見ている間は、どの表も選んでいない
                let on = id == self.conv.cur && matches!(self.conv.side, Side::Edit);
                let id2 = id.clone();
                d = d.child(
                    div()
                        .id(SharedString::from(format!("cv-{id}")))
                        .key_spot(SharedString::from(format!("cv-{id}")), Spot::default().on(on).follow())
                        .relative()
                        .flex()
                        .flex_col()
                        .gap(u(1.))
                        .pl(u(12.))
                        .pr(u(6.))
                        .py(u(5.))
                        .rounded(u(6.))
                        .cursor_pointer()
                        .when(on, |d| {
                            d.bg(rgb(pal::ACCBG))
                                .child(div().absolute().left_0().top(u(5.)).bottom(u(5.)).w(u(3.)).rounded(u(2.)).bg(rgb(pal::ACC)))
                        })
                        .when(!on, |d| d.hover(|s| s.bg(rgb(pal::SURFACE_4))))
                        .on_click(cx.listener(move |me, _, _, cx| me.conv_pick(&id2, cx)))
                        .child(
                            row()
                                .gap(u(5.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .when(on, |d| d.text_color(rgb(pal::ACC)))
                                        .child(t.name.clone()),
                                )
                                .children(Self::conv_badges(&t, draft))
                                // 行の数は、札（書きかけ・切）が無いとき（名前を先に見せる）
                                .when(!draft && t.apply.on(), |d| {
                                    let n = small(format!("{} 行", t.rows.len())).text_size(u(fs::XS)).flex_none();
                                    d.child(div().flex_1()).child(n.when(on, |d| d.text_color(rgb(pal::META))))
                                }),
                        )
                        .child({
                            // 読む項目と、どう替わるか（選んだ行は淡い青の地なので、字を濃くする）
                            let reads = t.inputs.iter().map(|i| i.name.clone()).collect::<Vec<_>>().join("・");
                            small(format!("{reads}: {}", t.summary()))
                                .text_size(u(fs::SM))
                                .when(on, |d| d.text_color(rgb(pal::META)))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                        }),
                );
            }
        }
        d.child(div().pt(u(6.)).border_t_1().border_color(rgb(pal::LINE2)).child(self.conv_tools(cx))).into_any_element()
    }

    /// 1 つも無いとき（何ができるかを、例で見せる）
    fn conv_welcome(&self, window: &Window, cx: &Context<Self>) -> Div {
        let ex = |from: &str, to: &str| {
            row()
                .child(chip(from.to_string()))
                .child(div().text_color(rgb(pal::SUB)).child("→"))
                .child(chip(to.to_string()).bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)))
        };
        card()
            .gap(u(12.))
            .p(u(24.))
            .child(strong("コードを読める言葉に・いくつかの項目から区分を作る").text_size(u(16.)))
            .child(small("作った変換表は、ロット表・品質異常・作業実績・サマリ・画像情報・印刷で、その項目がある所に自動で当たります。元のデータは変えません。"))
            .child(row().gap(u(28.)).child(ex("処置 = 保留", "保")).child(ex("不良区分 = 寸法・板厚 ≦ 0.5", "急ぐ")))
            .child(row().child(self.conv_new_btn(true, window, cx)).child(btn("cvIn2", "ファイルから取り込む…").py(u(5.)).on_click(cx.listener(
                |me, _, _, cx| me.conv_import(cx),
            ))))
            .child(small("LotScope の変換表で「書き出す」としたファイルも、そのまま取り込めます。"))
    }

    // ------------------------------------------------------------ 表を直す
    fn conv_editor(&self, t: &Table, window: &Window, cx: &Context<Self>) -> Div {
        let tr = self.conv_tried(t);
        let line = div().h(u(1.)).bg(rgb(pal::LINE2));
        col()
            .child(card().child(self.conv_head(t, window, cx)).child(line).child(self.conv_apply(t, window, cx)))
            .child(card().gap(u(10.)).child(self.conv_rule(t, &tr)).child(self.conv_grid(t, &tr, window, cx)))
    }

    /// 決まりの読み方（行の順が効くこと）と、実際のデータにどれだけ当たっているか
    fn conv_rule(&self, t: &Table, tr: &Tried) -> Div {
        let how = if tr.total > 0 && tr.missed == 0 {
            small(format!("✓ 実際のデータ {}の値は、すべてこの表に当たります", count(tr.total))).text_color(rgb(pal::OK_INK))
        } else if tr.total > 0 {
            let kinds = self.conv_missed(tr).len();
            small(format!(
                "実際のデータ {}のうち {}が当たりません（{kinds} 種。「＋ 行にする」で足せます）",
                count(tr.total),
                count(tr.missed)
            ))
        } else if self.conv.asking.contains(&samples_key(t)) {
            small("実際のデータの値を数えています…")
        } else {
            small("この項目を持つデータは、まだこの PC に読み込まれていません")
        };
        row()
            .flex_wrap()
            .child(strong(if t.is_code() { "値の対応" } else { "決まり" }))
            .child(small("上の行から見て、初めに当たった行の値を出します"))
            .child(div().flex_1())
            .child(how)
    }

    /// 名前・様子
    fn conv_head(&self, t: &Table, window: &Window, cx: &Context<Self>) -> AnyElement {
        let draft = self.conv.drafts.contains_key(&self.conv.cur);
        let state = if draft {
            tag(Tag::Me, "書きかけ・まだ保存していません").into_any_element()
        } else {
            let by = if t.by.is_empty() { String::new() } else { format!("（{}）", t.by) };
            small(format!("✓ {} に保存した形{by}", crate::views::desktop::when(&t.at))).into_any_element()
        };
        row()
            .flex_wrap()
            .child(div().w(u(260.)).text_size(u(16.)).font_weight(FontWeight::BOLD).child(self.conv_field(
                At::Name,
                "変換表の名前",
                window,
                cx,
            )))
            .child(state)
            .child(div().flex_1())
            .child(btn_mini("cvCopy", "写しを作る").on_click(cx.listener({
                let t = t.clone();
                move |me, _, _, cx| {
                    me.conv_add(
                        Table {
                            name: format!("{} の写し", t.name), id: String::new(), at: String::new(), by: String::new(), ..t.clone()
                        },
                        cx,
                    )
                }
            })))
            .child(btn_mini("cvDel", "消す…").text_color(rgb(pal::NG)).on_click(cx.listener(|me, _, w, cx| me.conv_drop(w, cx))))
            .into_any_element()
    }

    fn conv_save_btns(&self, cx: &Context<Self>) -> Div {
        let draft = self.conv.drafts.contains_key(&self.conv.cur);
        let save = if draft && !self.conv.busy {
            btn_primary("cvSave", "この表を保存").on_click(cx.listener(|me, _, _, cx| me.conv_save(cx)))
        } else {
            btn_off("cvSave", "この表を保存")
        };
        row().child(save.font_weight(FontWeight::BOLD)).when(draft, |d| {
            d.child(btn("cvUndo", "変更をやめる").on_click(cx.listener(|me, _, _, cx| {
                me.conv.edit = None;
                me.conv.drafts.remove(&me.conv.cur.clone());
                me.conv_load(cx);
                cx.notify();
            })))
        })
    }

    /// 保存の帯（データ元の頁と同じ所・同じ形）
    pub(in crate::views::settings) fn conv_foot(&self, cx: &Context<Self>) -> Option<Div> {
        let shared = convs(cx).read(cx).shared;
        let note = self.conv.note.clone();
        if !matches!(self.conv.side, Side::Edit) || self.conv_now().is_none() {
            return note.map(|n| foot().child(note_text(n)));
        }
        Some(foot().child(self.conv_save_btns(cx)).children(note.map(note_text)).child(div().flex_1()).child(small(if shared {
            "保存すると、全員の PC に当たります"
        } else {
            "共有の置き場を決めていないので、この PC だけに当たります"
        })))
    }

    /// 当て方（読み替える・足す）と、比べ方の決まり
    fn conv_apply(&self, t: &Table, window: &Window, cx: &Context<Self>) -> AnyElement {
        let rep = t.apply.replaces();
        let first = t.inputs.first().map(|i| i.name.clone()).unwrap_or_default();
        let mode = seg()
            .child(
                seg_btn("cvRep", "値を読み替える", rep)
                    .on_click(cx.listener(|me, _, _, cx| me.conv_change(|t| t.apply.mode = "replace".into(), cx))),
            )
            .child(seg_btn("cvAdd", "新しい項目を足す", !rep).on_click(cx.listener(|me, _, _, cx| {
                me.conv_change(
                    |t| {
                        t.apply.mode = "add".into();
                        if t.apply.place.is_empty() {
                            t.apply.place = "after".into();
                        }
                    },
                    cx,
                )
            })));
        let mut line = row().flex_wrap().child(mode);
        if rep {
            line = line.child(small(format!("「{first}」の値を、出す値に替えて見せます")));
        } else {
            let place = [("after", format!("「{first}」の右")), ("left", "左の端".into()), ("end", "右の端".into())];
            line = line
                .child(small("名前"))
                .child(div().w(u(150.)).child(self.conv_field(At::Added, &t.name, window, cx)))
                .child(small("置き場"))
                .child(seg().children(place.into_iter().map(|(k, l)| {
                    seg_btn(SharedString::from(format!("cvp-{k}")), l, t.apply.place == k)
                        .on_click(cx.listener(move |me, _, _, cx| me.conv_change(|t| t.apply.place = k.into(), cx)))
                })));
        }
        let auto = t.apply.on();
        let loose = t.loose;
        col()
            .gap(u(8.))
            .child(line)
            .child(
                row()
                    .flex_wrap()
                    .gap(u(18.))
                    .child(
                        check_label("cvAuto", auto, "この項目がある表・画面・印刷に、自動で当てる")
                            .on_click(cx.listener(move |me, _, _, cx| me.conv_change(|t| t.apply.auto = Some(!auto).filter(|x| !x), cx))),
                    )
                    .child(
                        check_label("cvLoose", loose, "全角と半角・大文字と小文字を同じと見る")
                            .on_click(cx.listener(move |me, _, _, cx| me.conv_change(|t| t.loose = !loose, cx))),
                    )
                    .when(!auto, |d| d.child(small(format!("当てる所の式に conv('{}', […]) と書きます", t.name)))),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ 打つ所
    /// 枠のある打つ所（名前・足す項目・試す値）。
    fn conv_field(&self, at: At, empty: &str, window: &Window, cx: &Context<Self>) -> AnyElement {
        let text = self.conv_text(at);
        let shown = if text.is_empty() { div().text_color(rgb(pal::SUB)).child(empty.to_string()) } else { div().child(text) };
        self.conv_cell(at, shown.into_any_element(), window, cx).bg(rgb(pal::PANE)).border_color(rgb(pal::LINE)).into_any_element()
    }

    /// 打つ所 1 つ（ふだんは字・押すと入力欄。打っている間は、すぐ下に助けの小窓）。
    fn conv_cell(&self, at: At, shown: AnyElement, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let base = div()
            .id(SharedString::from(format!("cvc-{at:?}")))
            .relative()
            .flex()
            .flex_1()
            .items_center()
            .min_w_0()
            .h(u(30.))
            .rounded(u(4.))
            .border_1()
            .border_color(rgb(pal::LINE2));
        let Some(e) = self.conv.edit.as_ref().filter(|e| e.at == at) else {
            return base
                .px(u(8.))
                .cursor_text()
                .overflow_hidden()
                .whitespace_nowrap()
                .hover(|s| s.border_color(rgb(pal::ACC)).bg(rgb(pal::PANE)))
                .key_spot(SharedString::from(format!("cvc-{at:?}")), Spot::default())
                .on_click(cx.listener(move |me, _, w, cx| me.conv_edit(at, w, cx)))
                .child(shown);
        };
        let step = |r: isize, c: isize| move |me: &mut Self, w: &mut Window, cx: &mut Context<Self>| me.conv_move(r, c, w, cx);
        let (next, prev, down, up) = (step(0, 1), step(0, -1), step(1, 0), step(-1, 0));
        base.border_color(rgb(pal::ACC))
            .bg(rgb(pal::EDIT_BG))
            .key_context("ConvCell")
            .on_action(cx.listener(move |me, _: &CellNext, w, cx| next(me, w, cx)))
            .on_action(cx.listener(move |me, _: &CellPrev, w, cx| prev(me, w, cx)))
            .on_action(cx.listener(move |me, _: &CellDown, w, cx| down(me, w, cx)))
            .on_action(cx.listener(move |me, _: &CellUp, w, cx| up(me, w, cx)))
            .on_action(cx.listener(move |me, _: &CellPaste, _, cx| {
                if !me.conv_paste(false, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|me, _: &CloseTop, _, cx| {
                me.conv.edit = None;
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    // 字の大きさは、打つ前の字と同じに（押した瞬間に大きさが変わらない）
                    .child(Input::new(&e.input).appearance(false).text_size(u(if at == At::Name { 16. } else { 13.5 })).px(u(8.))),
            )
            .children(self.conv_help(at, &e.input, window, cx).map(|p| float_below(false, p)))
    }

    /// 打っているセルの助け: 比べ方・読み方・実データの値（押すと入る）。
    fn conv_help(&self, at: At, input: &Entity<InputState>, _window: &Window, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let t = self.conv_now()?;
        let text = input.read(cx).value().to_string();
        let set = |v: String| {
            let e = input.clone();
            move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App| {
                // 入力欄から離れない（離れると書き戻して閉じる）
                window.prevent_default();
                cx.stop_propagation();
                e.update(cx, |s, cx| s.set_value(v.clone(), window, cx));
                cx.refresh_windows();
            }
        };
        let press = |id: String, label: String, on: bool, v: String| {
            btn_mini(SharedString::from(id), label)
                .text_color(rgb(if on { pal::ACC } else { pal::TXT }))
                .when(on, |b| b.bg(rgb(pal::ACCBG)).border_color(rgb(pal::ACC)))
                .on_mouse_down(gpui::MouseButton::Left, set(v))
        };
        match at {
            At::When(_, i) => {
                let tests = cell::parse(&text);
                let op = tests.as_ref().ok().and_then(|x| x.first()).map(|x| x.op.clone()).unwrap_or_default();
                let ops = [
                    ("", "問わない"),
                    ("eq", "同じ"),
                    ("ne", "違う"),
                    ("starts", "で始まる"),
                    ("contains", "を含む"),
                    ("range", "数の範囲"),
                    ("empty", "空欄"),
                ];
                let read = match &tests {
                    Ok(x) if x.is_empty() => small("どの値でも当たります"),
                    Ok(x) => {
                        let name = t.inputs.get(i).map(|x| x.name.clone()).unwrap_or_default();
                        let l = x.iter().map(Test::label).collect::<Vec<_>>().join(" または ");
                        div().text_size(u(13.)).text_color(rgb(pal::ACC)).child(format!("「{name}」が {l} のとき"))
                    }
                    Err(e) => err_text(e.clone()).text_size(u(13.)),
                };
                let had: Vec<String> = tests.iter().flatten().flat_map(|x| x.values()).collect();
                let adds = !matches!(op.as_str(), "range" | "empty" | "filled");
                let vals = self.conv_values(&t, i);
                let chips = vals.into_iter().take(VALUES).map(|(v, n)| {
                    let on = had.contains(&v);
                    let q = cell::show(&[Test::eq(&v)]);
                    let next = match (&tests, adds) {
                        _ if on => {
                            let mut x = tests.clone().unwrap_or_default();
                            if let Some(a) = x.first_mut() {
                                a.v.retain(|y| s(y) != v);
                            }
                            x.retain(|y| !y.blank());
                            cell::show(&x)
                        }
                        (Ok(x), true) if !x.is_empty() => {
                            let mut x = x.clone();
                            x[0].v.push(json!(v));
                            cell::show(&x)
                        }
                        _ => q,
                    };
                    press(format!("cvv-{v}"), format!("{} {n}", seen(&v)), on, next)
                });
                let chips: Vec<_> = chips.collect();
                Some(
                    pop_box(470.)
                        .child(row().gap(u(4.)).children(ops.map(|(k, l)| press(format!("cvo-{k}"), l.into(), op == k, with_op(&text, k)))))
                        .child(read)
                        .when(!chips.is_empty(), |d| {
                            d.child(small("実際のデータの値と件数（押すと入ります）")).child(row().flex_wrap().gap(u(4.)).children(chips))
                        })
                        .child(
                            small("打ち方: A・B ＝ どちらか ／ ≦ 30 ／ 8 〜 10 ／ T* ＝ T で始まる　　Enter 下へ・Tab 右へ")
                                .text_size(u(fs::XS)),
                        ),
                )
            }
            At::Other => Some(
                pop_box(360.)
                    .child(small("どの行にも当たらなかった値を、どう出しますか"))
                    .child(row().gap(u(4.)).child(press("cvk".into(), KEEP.into(), text == KEEP, KEEP.into())).child(press(
                        "cvb".into(),
                        "空欄にする".into(),
                        text.is_empty(),
                        String::new(),
                    )))
                    .child(small("決めた字にするときは、そのまま打ちます（= で始めると式）").text_size(u(fs::XS))),
            ),
            At::Out(_) => {
                let mut outs: Vec<String> = vec![];
                for r in t.rows.iter().filter(|r| !r.out.is_empty()) {
                    if !outs.contains(&r.out) {
                        outs.push(r.out.clone());
                    }
                }
                let err = text.strip_prefix('=').and_then(|f| dt_core::formula::check(f).err());
                Some(
                    pop_box(360.)
                        .when(!t.is_code() && !outs.is_empty(), |d| {
                            d.child(small("この表で使っている値")).child(
                                row()
                                    .flex_wrap()
                                    .gap(u(4.))
                                    .children(outs.into_iter().take(VALUES).map(|o| press(format!("cvu-{o}"), o.clone(), o == text, o))),
                            )
                        })
                        .children(err.map(|e| err_text(e).text_size(u(13.))))
                        .child(
                            small(format!(
                                "= で始めると式です（例: =[{}] & \" 号\"）　　Enter 下へ・Tab 右へ",
                                t.inputs.first().map_or("", |x| &x.name)
                            ))
                            .text_size(u(fs::XS)),
                        ),
                )
            }
            _ => None,
        }
    }

    /// 読む項目 i の実データの値（件数の多い順）。
    fn conv_values(&self, t: &Table, i: usize) -> Vec<(String, u64)> {
        let mut by: HashMap<&str, u64> = HashMap::new();
        let sm = self.conv_samples(t).unwrap_or_default();
        for (vs, n) in sm.iter() {
            if let Some(v) = vs.get(i).filter(|v| !v.is_empty()) {
                *by.entry(v).or_default() += n;
            }
        }
        let mut v: Vec<_> = by.into_iter().map(|(a, b)| (a.to_string(), b)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    // ------------------------------------------------------------ 判定表
    fn conv_grid(&self, t: &Table, tr: &Tried, window: &Window, cx: &Context<Self>) -> AnyElement {
        const NO: f32 = 34.;
        const HIT: f32 = 118.;
        const OPS: f32 = 84.;
        let asked = self.conv_samples(t).is_some_and(|x| !x.is_empty());
        let line = |head: bool| {
            div().flex().items_center().min_h(u(if head { 38. } else { 36. })).border_b_1().border_color(rgb(if head {
                pal::LINE
            } else {
                pal::LINE2
            }))
        };
        let box_ = |w: Option<f32>| {
            let d = div().flex().items_center().px(u(4.)).min_w_0();
            match w {
                Some(w) => d.flex_none().w(u(w)),
                None => d.flex_1(),
            }
        };
        let arrow = || box_(Some(26.)).justify_center().text_color(rgb(pal::SUB)).child("→");
        let top = tr.hits.iter().copied().max().unwrap_or(0).max(1) as f32;
        let hits = |n: u64, tone: u32| {
            box_(Some(HIT)).when(asked, |d| {
                d.gap(u(6.))
                    .child({
                        let bar = div().h_full().w(gpui::relative((n as f32 / top).min(1.))).bg(rgb(tone));
                        div().w(u(34.)).h(u(6.)).rounded(u(3.)).bg(rgb(pal::LINE2)).overflow_hidden().child(bar)
                    })
                    .child(div().flex_1().text_right().text_size(u(12.5)).when(n == 0, |d| d.text_color(rgb(pal::SUB))).child(count(n)))
            })
        };
        let mut heads = line(true).bg(rgb(pal::SURFACE_4)).text_size(u(12.5)).font_weight(FontWeight::BOLD).child(box_(Some(NO)));
        for i in 0..t.inputs.len() {
            heads = heads.child(box_(None).child(self.conv_input_head(t, i, window, cx)));
        }
        heads = heads
            .child(arrow())
            .child(box_(None).child(div().px(u(8.)).text_color(rgb(pal::ACC)).child("出す値")))
            .child(box_(Some(HIT)).justify_end().text_color(rgb(pal::META)).child(if asked { "当たった件数" } else { "" }))
            .child(box_(Some(OPS)));
        let mut d = div().flex().flex_col().border_1().border_color(rgb(pal::LINE)).rounded(u(8.)).overflow_hidden().child(heads);
        let n = t.rows.len();
        for (r, x) in t.rows.iter().enumerate() {
            let mut l =
                line(false).child(box_(Some(NO)).justify_center().text_size(u(12.)).text_color(rgb(pal::SUB)).child((r + 1).to_string()));
            for (i, inp) in t.inputs.iter().enumerate() {
                let shown = match x.when.get(&inp.name) {
                    Some(ts) => div().overflow_hidden().text_ellipsis().child(cell::show(ts)),
                    None => div().text_color(rgb(pal::SUB)).child("–"),
                };
                l = l.child(box_(None).child(self.conv_cell(At::When(r, i), shown.into_any_element(), window, cx)));
            }
            let out = if x.out.is_empty() {
                div().text_color(rgb(pal::WARN_INK)).child("空欄になります")
            } else {
                div().overflow_hidden().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(x.out.clone())
            };
            let op = |id: String, l: &'static str, on: bool, f: fn(&mut Table, usize)| {
                let key = SharedString::from(id);
                div()
                    .id(key.clone())
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(u(24.))
                    .rounded(u(4.))
                    .text_color(rgb(if on { pal::SUB } else { pal::LINE }))
                    .when(on, |d| {
                        let d = d.key_spot(key, Spot::default());
                        d.cursor_pointer().hover(|s| s.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC))).on_click(cx.listener(
                            move |me, _, _, cx| {
                                me.conv.edit = None;
                                me.conv_change(|t| f(t, r), cx);
                            },
                        ))
                    })
                    .child(l)
            };
            l = l
                .child(arrow())
                .child(box_(None).child(self.conv_cell(At::Out(r), out.into_any_element(), window, cx)))
                .child(hits(tr.hits.get(r).copied().unwrap_or(0), pal::ACC))
                .child(
                    box_(Some(OPS))
                        .justify_end()
                        .child(
                            op(format!("cvUp{r}"), "↑", r > 0, |t, r| t.rows.swap(r, r - 1)).tooltip(tip("上へ（上の行が先に当たります）")),
                        )
                        .child(op(format!("cvDn{r}"), "↓", r + 1 < n, |t, r| t.rows.swap(r, r + 1)).tooltip(tip("下へ")))
                        .child(op(format!("cvRm{r}"), "×", true, |t, r| drop(t.rows.remove(r))).tooltip(tip("この行を消す"))),
                );
            d = d.child(l);
        }
        // どれにも当たらないとき（表の最後の行として）
        let keep = t.keeps_other();
        let blank = t.other.is_empty();
        let shown = match (keep, blank) {
            (true, _) => div().text_color(rgb(pal::META)).child(KEEP),
            (_, true) => div().text_color(rgb(pal::META)).child("空欄"),
            _ => div().overflow_hidden().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(t.other.clone()),
        };
        let gap = keep || blank;
        // どれにも当たらない値（件数の多い順。押すと本物の行になる）
        let missed = self.conv_missed(tr);
        let make = |vs: &Vec<String>| {
            let k = vs.clone();
            cx.listener(move |me: &mut Self, _: &gpui::ClickEvent, w: &mut Window, cx| {
                me.conv_rows_from(std::slice::from_ref(&k), cx);
                let last = me.conv_now().map_or(1, |t| t.rows.len()) - 1;
                me.conv_edit(At::Out(last), w, cx);
            })
        };
        let tint = rgb(if gap { pal::EDIT_BG } else { pal::SURFACE_2 });
        let ghost = |vs: &Vec<String>, n: u64| {
            line(false)
                .id(SharedString::from(format!("cvg-{}", vs.join("/"))))
                .key_spot(SharedString::from(format!("cvg-{}", vs.join("/"))), Spot::default())
                .bg(tint)
                .cursor_pointer()
                .hover(|s| s.bg(rgb(pal::ACCBG)))
                .on_click(make(vs))
                .child(box_(Some(NO)).justify_center().text_size(u(12.)).text_color(rgb(pal::META)).child("└"))
                .children(vs.iter().map(|v| {
                    let t = div().px(u(8.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(rgb(pal::META));
                    box_(None).child(t.child(seen(v)))
                }))
                .child(arrow())
                .child(box_(None).child(div().px(u(8.)).whitespace_nowrap().text_color(rgb(pal::ACC)).child("＋ 行にする")))
                .child(hits(n, if gap { pal::AMBER } else { pal::FAINT }))
                .child(box_(Some(OPS)))
        };
        let more = || {
            let all: Vec<Vec<String>> = missed.iter().take(100).map(|x| x.0.clone()).collect();
            line(false).bg(tint).child(box_(Some(NO))).child(
                row().px(u(12.)).child(small(format!("ほかに {} 種", missed.len() - GHOSTS))).when(gap, |d| {
                    d.child(btn_mini("cvAll", "すべて行にする").on_click(cx.listener(move |me, _, _, cx| me.conv_rows_from(&all, cx))))
                }),
            )
        };
        let ghosts = missed.iter().take(GHOSTS).map(|(vs, n)| ghost(vs, *n).into_any_element());
        let ghosts: Vec<_> = ghosts.chain((missed.len() > GHOSTS).then(|| more().into_any_element())).collect();
        let other = line(false)
            .bg(rgb(pal::SURFACE_2))
            .child(box_(Some(NO)))
            .children((0..t.inputs.len()).map(|i| {
                let l = div().px(u(8.)).text_color(rgb(pal::META)).whitespace_nowrap();
                box_(None).when(i == 0, |d| d.child(l.child("どれにも当たらないとき")))
            }))
            .child(arrow())
            .child(box_(None).child(self.conv_cell(At::Other, shown.into_any_element(), window, cx)))
            .child(hits(tr.missed, pal::FAINT))
            .child(box_(Some(OPS)));
        // 値を入れて試す（項目の列の真下に打つ）
        let ans = self.conv_answer(t);
        let attempt = line(false)
            .border_b_0()
            .min_h(u(44.))
            .child(box_(Some(NO)).justify_center().text_size(u(12.)).font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child("試す"))
            .children((0..t.inputs.len()).map(|i| box_(None).child(self.conv_field(At::Try(i), "値を入れて試す", window, cx))))
            .child(arrow())
            .child(box_(None).child(div().px(u(8.)).min_w_0().children(ans.as_ref().map(|x| answer(&x.1)))))
            .child(box_(Some(HIT + OPS)).children(ans.map(|x| small(hit_words(x.0)).whitespace_nowrap())));
        d = d.child(other).children(ghosts).child(attempt);
        col()
            .gap(u(10.))
            .child(d)
            .child(
                row()
                    .child(btn("cvRow", "＋ 行を足す").on_click(cx.listener(move |me, _, w, cx| {
                        me.conv_done(cx);
                        me.conv_change(|t| t.rows.push(Row::default()), cx);
                        let last = me.conv_now().map_or(0, |t| t.rows.len()).saturating_sub(1);
                        me.conv_edit(At::When(last, 0), w, cx);
                    })))
                    .child(btn("cvPaste", "表計算から貼り付け").tooltip(tip("Excel などで「元の値・出す値」の列を選んでコピーし、ここを押すと行になります（セルの中で Ctrl+V でも同じ）")).on_click(
                        cx.listener(|me, _, _, cx| {
                            me.conv_paste(true, cx);
                        }),
                    ))
                    .when(t.inputs.len() < INPUTS_MAX, |d| {
                        d.child(btn("cvInput", "＋ 読む項目を足す").tooltip(tip("いくつかの項目の組み合わせで決める表にします")).on_click(cx.listener(
                            |me, _, _, cx| {
                                let n = me.conv_now().map_or(0, |t| t.inputs.len());
                                me.conv_change(
                                    |t| {
                                        let name = (2..).map(|i| format!("項目 {i}")).find(|x| !t.inputs.iter().any(|i| i.name == *x)).unwrap_or_default();
                                        t.inputs.push(Reads { name, kind: "text".into(), columns: vec![] });
                                    },
                                    cx,
                                );
                                me.conv.pop = Some(Pop::Head(n));
                            },
                        )))
                    }),
            )
            .into_any_element()
    }

    /// 読む項目の見出し（押すと、どの項目を読むか・字か数か・外す）。
    fn conv_input_head(&self, t: &Table, i: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
        let x = &t.inputs[i];
        let open = self.conv.pop == Some(Pop::Head(i));
        let b = div()
            .id(SharedString::from(format!("cvh-{i}")))
            .key_spot(SharedString::from(format!("cvh-{i}")), Spot::default())
            .flex()
            .items_center()
            .gap(u(5.))
            .px(u(8.))
            .h(u(28.))
            .rounded(u(4.))
            .min_w_0()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(pal::ACCBG)))
            .on_click(cx.listener(move |me, _, _, cx| {
                me.conv_done(cx);
                me.conv.pop = (!open).then_some(Pop::Head(i));
                cx.notify();
            }))
            .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(x.name.clone()))
            .child(div().flex_none().text_size(u(fs::XS)).font_weight(FontWeight::NORMAL).text_color(rgb(pal::META)).child(if x.num() {
                "数 ▾"
            } else {
                "字 ▾"
            }));
        let d = div().relative().min_w_0().child(b);
        if !open {
            return d.into_any_element();
        }
        let me = cx.entity().downgrade();
        let kind = |k: &'static str, l: &'static str| {
            seg_btn(SharedString::from(format!("cvt-{k}")), l, x.num() == (k == "num"))
                .on_click(cx.listener(move |me, _, _, cx| me.conv_change(|t| t.inputs[i].kind = k.into(), cx)))
        };
        let known = self.conv.known.iter().map(|c| {
            let on = x.columns.contains(c);
            let k = c.clone();
            btn_mini(SharedString::from(format!("cvn-{c}")), c.clone())
                .text_color(rgb(if on { pal::ACC } else { pal::TXT }))
                .when(on, |b| b.bg(rgb(pal::ACCBG)).border_color(rgb(pal::ACC)))
                .on_click(cx.listener(move |me, _, _, cx| {
                    // 名前をまだ決めていなければ、項目の名前を見出しにする
                    let fresh =
                        me.conv_now().is_some_and(|t| t.inputs[i].columns.is_empty() || t.inputs[i].columns == [t.inputs[i].name.clone()]);
                    if fresh && !on {
                        me.conv_put(At::Head(i), &k, cx);
                        me.conv_change(|t| t.inputs[i].columns = vec![k.clone()], cx);
                    } else {
                        me.conv_change(
                            |t| match on {
                                true => t.inputs[i].columns.retain(|c| *c != k),
                                false => t.inputs[i].columns.push(k.clone()),
                            },
                            cx,
                        );
                    }
                }))
        });
        let line =
            |l: &str, d: AnyElement| row().child(div().w(u(76.)).flex_none().text_color(rgb(pal::SUB)).child(l.to_string())).child(d);
        let body = pop_box(480.)
            .font_weight(FontWeight::NORMAL)
            .text_size(u(13.))
            .child(line("見出し", self.conv_field(At::Head(i), "", window, cx)))
            .child(line("読む項目", self.conv_field(At::Columns(i), "下から選ぶか、名前を打つ", window, cx)))
            .child(small(
                "データによって名前が違うときは、いくつか選びます（先にある物を読みます）。別の変換表の名前を書くと、その答えを読みます。",
            ))
            .child(row().flex_wrap().gap(u(4.)).children(known))
            .child(line("比べ方", seg().child(kind("text", "字")).child(kind("num", "数")).into_any_element()))
            .when(t.inputs.len() > 1, |d| {
                d.child(row().child(btn_mini("cvHeadRm", "この項目を外す").text_color(rgb(pal::NG)).on_click(cx.listener(
                    move |me, _, _, cx| {
                        me.conv.pop = None;
                        me.conv_change(
                            |t| {
                                let x = t.inputs.remove(i);
                                for r in &mut t.rows {
                                    r.when.remove(&x.name);
                                }
                            },
                            cx,
                        );
                    },
                ))))
            });
        d.child(dismiss(window, move |_, cx| {
            let _ = me.update(cx, |me, cx| {
                me.conv_done(cx);
                me.conv.pop = None;
                cx.notify();
            });
        }))
        .child(float_below(false, body))
        .into_any_element()
    }

    /// 試した値の答え（当たった行・出る値）。何も打っていなければ無い
    fn conv_answer(&self, t: &Table) -> Option<(Option<usize>, String)> {
        let vals: Vec<dt_core::formula::V> =
            (0..t.inputs.len()).map(|i| dt_core::formula::V::Str(self.conv.tries.get(i).cloned().unwrap_or_default())).collect();
        self.conv.tries.iter().any(|x| !x.is_empty()).then(|| {
            let (hit, v) = conversions::Ready::new(t).find(&vals);
            (hit, dt_core::formula::text_of(&v))
        })
    }

    // ------------------------------------------------------------ 履歴・取り込み
    fn conv_back(&self, t: &str, cx: &Context<Self>) -> Div {
        row()
            .child(btn("cvSideX", "‹ 戻る").on_click(cx.listener(|me, _, _, cx| {
                (me.conv.side, me.conv.note) = (Side::Edit, None);
                cx.notify();
            })))
            .child(strong(t.to_string()).text_size(u(15.)))
    }

    /// tight: 狭い窓（した事は「変わった所」に指を乗せると出す）
    fn conv_history_view(&self, tight: bool, cx: &Context<Self>) -> Div {
        let Side::History(h) = &self.conv.side else { return div() };
        let d = card()
            .gap(u(10.))
            .child(self.conv_back("変換表の履歴", cx))
            .child(small("直す前の形へ戻せます。戻したことも履歴に残るので、戻し過ぎてもやり直せます。"));
        let list = match h {
            None => return d.child(small("読んでいます…")),
            Some(Err(e)) => return d.child(err_text(e.clone())),
            Some(Ok(l)) if l.is_empty() => return d.child(small("まだ履歴がありません（保存すると、ここに並びます）。")),
            Some(Ok(l)) => l,
        };
        let line = |c: [AnyElement; 6], head: bool| {
            let [at, by, why, name, what, back] = c;
            let mut v = vec![(Some(96.), false, at), (Some(if tight { 64. } else { 84. }), false, by)];
            if !tight {
                v.push((Some(80.), false, why));
            }
            v.extend([(Some(if tight { 112. } else { 136. }), false, name), (None, false, what), (Some(110.), true, back)]);
            trow(v, head)
        };
        let one = |t: String| div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(t);
        let mut b = div().flex().flex_col().child(line(["日時", "直した人", "した事", "変換表", "変わった所", ""].map(th), true));
        for p in list.iter().take(100) {
            let (no, id, name) = (s(&p["no"]), s(&p["id"]), s(&p["name"]));
            let (why, what) = (s(&p["why"]), s(&p["what"]));
            let all = format!("{why}: {what}");
            let back = btn_mini(SharedString::from(format!("cvb-{no}")), "この前に戻す");
            let cells = [
                div().child(crate::views::desktop::when(&s(&p["at"]))).into_any_element(),
                one(s(&p["by"])).into_any_element(),
                div().child(why).into_any_element(),
                one(name.clone()).into_any_element(),
                one(what)
                    .id(SharedString::from(format!("cvw-{no}")))
                    .key_spot(SharedString::from(format!("cvw-{no}")), Spot::default())
                    .min_w_0()
                    .text_color(rgb(pal::META))
                    .tooltip(tip(all))
                    .into_any_element(),
                back.on_click(cx.listener(move |me, _, w, cx| me.conv_back_to(no.clone(), id.clone(), name.clone(), w, cx)))
                    .into_any_element(),
            ];
            b = b.child(line(cells, false));
        }
        d.child(b)
    }

    fn conv_import_view(&self, cx: &Context<Self>) -> Div {
        let Side::Import(list) = &self.conv.side else { return div() };
        let now = conversions::current();
        let n = list.iter().filter(|x| x.1).count();
        let mut d = card()
            .gap(u(10.))
            .child(self.conv_back("取り込む変換表を確かめる", cx))
            .child(small("同じ名前の表は置き換わります（前の形は履歴に残ります）。いまと同じ表は外してあります。"));
        for (i, (t, on)) in list.iter().enumerate() {
            let old = now.get(&t.name);
            let (k, l) = match old {
                None => (Tag::Ok, "足す".to_string()),
                Some(o) if o.same(t) => (Tag::On, "いまと同じ".into()),
                Some(o) => (Tag::Me, format!("置き換える（{} 行 → {} 行）", o.rows.len(), t.rows.len())),
            };
            // 置き換える表は、いまの表から変わる所を（履歴と同じ書き方で）
            let what = old.filter(|o| !o.same(t)).map_or_else(|| t.summary(), |o| t.changes_from(o));
            d = d.child(
                row()
                    .px(u(6.))
                    .py(u(6.))
                    .border_b_1()
                    .border_color(rgb(pal::LINE2))
                    .child(check_label(SharedString::from(format!("cvi-{i}")), *on, t.name.clone()).w(u(240.)).on_click(cx.listener(
                        move |me, _, _, cx| {
                            if let Side::Import(l) = &mut me.conv.side {
                                l[i].1 = !l[i].1;
                            }
                            cx.notify();
                        },
                    )))
                    .child(tag(k, l))
                    .child(small(what).flex_1().overflow_hidden().text_ellipsis().whitespace_nowrap()),
            );
        }
        let go = if n > 0 && !self.conv.busy {
            btn_primary("cvTake", format!("{n} 個を取り込む")).on_click(cx.listener(|me, _, _, cx| me.conv_take(cx)))
        } else {
            btn_off("cvTake", "取り込む物を選んでください")
        };
        d.child(row().child(go))
    }
}

/// 試した答え
fn answer(v: &str) -> Div {
    chip(seen(v)).bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD)
}
fn hit_words(hit: Option<usize>) -> String {
    hit.map_or("どの行にも当たりません".into(), |r| format!("{} 行目に当たりました", r + 1))
}
fn chip(t: String) -> Div {
    div().flex_none().px(u(8.)).py(u(2.)).rounded(u(4.)).bg(rgb(pal::SURFACE_4)).whitespace_nowrap().child(t)
}

fn pop_box(w: f32) -> Stateful<Div> {
    div()
        .id("cvPop")
        .occlude()
        .flex()
        .flex_col()
        .gap(u(8.))
        .mt(u(4.))
        .w(u(w))
        .max_h(u(420.))
        .overflow_y_scroll()
        .p(u(12.))
        .bg(rgb(pal::PANE))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(8.))
        .shadow_lg()
        .text_color(rgb(pal::TXT))
        .whitespace_normal()
}

fn foot() -> Div {
    row().px(u(18.)).min_h(u(46.)).rounded_br(u(12.)).border_t_1().border_color(rgb(pal::LINE)).bg(rgb(pal::PANE))
}

fn note_text((ok, m): (bool, String)) -> Div {
    div().min_w_0().font_weight(FontWeight::SEMIBOLD).text_color(rgb(if ok { pal::OK_INK } else { pal::NG })).child(m)
}
