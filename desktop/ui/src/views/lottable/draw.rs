//! ロット表・品質異常の表を描く（上の帯・進み・見出しと行・見出しのメニュー・尋ねる窓）。状態と操作は親（lottable.rs）。

use super::*;
use crate::keys::{KeySpot, Spot};

impl LotTable {
    fn render_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.scope.is_some() && !self.cols.is_empty();
        // 範囲の道は削らない（狭いときは検索の欄が縮む）
        let mut scope = div().flex().flex_none().items_center().gap(u(4.)).whitespace_nowrap();
        match &self.scope {
            Some(s) => {
                scope =
                    scope.child(div().text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).mr(u(4.)).child("範囲"));
                let n = s.crumbs.len();
                for (i, (path, label)) in s.crumbs.iter().enumerate() {
                    if i + 1 == n {
                        scope = scope.child(div().text_size(u(14.)).font_weight(FontWeight::BOLD).child(label.clone()));
                    } else {
                        let (p, sc) = (path.clone(), s.clone());
                        scope = scope
                            .child(
                                div()
                                    .id(("lvScope", i))
                                    .key_spot(("lvScope", i), Spot::default())
                                    .px(u(2.))
                                    .text_color(rgb(pal::ACC))
                                    .underline()
                                    .cursor_pointer()
                                    .tooltip(tip(format!("範囲を「{label}」全体に広げる")))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_scope(
                                            Some(Scope { path: p.clone(), eq: sc.eq.clone(), crumbs: sc.crumbs[..=i].to_vec() }),
                                            cx,
                                        )
                                    }))
                                    .child(label.clone()),
                            )
                            .child(div().text_color(rgb(pal::SUB)).child("›"));
                    }
                }
            }
            None => scope = scope.child(div().text_color(rgb(pal::SUB)).child("範囲を選んでください")),
        }
        let count = match &self.view {
            // 設備の履歴があるときの数は、下の「通った設備」の帯に出す
            _ if self.work.as_ref().is_some_and(|w| w.read(cx).any == Some(true)) => String::new(),
            Some(_) if self.look_as != LookAs::Table => format!("{} ロット", fmt_n(self.lots.len() as u64)),
            Some(v) if ready => format!(
                "{}{} ロット・{} 列",
                fmt_n(v.rows.len() as u64),
                if v.rows.len() != self.lots.len() { format!(" / {}", fmt_n(self.lots.len() as u64)) } else { String::new() },
                v.cols.len()
            ),
            _ if self.scope.is_some() && self.lots.is_empty() && self.progress.is_none() && self.error.is_none() => {
                "ロットがありません".into()
            }
            _ => String::new(),
        };
        let dis = |b: Stateful<Div>| if ready { b } else { b.opacity(0.45).cursor_default() };
        let gbar = if self.look_as != LookAs::Table { None } else { self.group_bar(cx) };
        let now = self.look_as;
        // 狭いときは見方の字を短くして、検索とボタンを同じ段に収める
        let short = window.viewport_size().width < px(1700.);
        let to = |id: &'static str, name: &'static str, v: LookAs, help: &'static str, cx: &mut Context<Self>| {
            seg_btn(id, name, now == v).tooltip(tip(help)).on_click(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.look_as = v;
                cx.notify();
            }))
        };
        let chart_seg = seg()
            .child(to("lvAsTable", "▦ 表", LookAs::Table, "ロットの値を表で並べる", cx).border_l_0())
            .child(to(
                "lvAsChart",
                if short { "▥ 傾向" } else { "▥ 欠陥の傾向" },
                LookAs::Trend,
                "範囲のロットの欠陥数を、日・設備・材質・分類で並べる",
                cx,
            ))
            .child(to(
                "lvAsPos",
                if short { "▩ 幅位置" } else { "▩ 幅位置の推移" },
                LookAs::Pos,
                "同じ幅位置に続く欠陥が、いつ始まり・いつ消えたかを見る",
                cx,
            ))
            .when(self.work.as_ref().is_some_and(|w| w.read(cx).any != Some(false)), |d| {
                d.child(to("lvAsFlow", "⇉ 履歴", LookAs::Flow, "ロットごとに、どの設備をいつ通ったかを工程の順に並べる", cx))
            });
        // 狭いときは折り返す（ボタンを切らない）
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(10.))
            .py(u(6.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(scope)
            .child(chart_seg)
            .child(div().min_w_0().truncate().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child(count))
            // 検索とボタンは 1 まとまり（狭いときは、まとめて次の段へ）。グラフのときは使わないので出さない
            .when(now == LookAs::Table, |d| {
                d.child(
                div()
                    .flex()
                    .flex_1()
                    .justify_end()
                    .items_center()
                    .gap(u(8.))
                    .min_w(u(560.))
                    .child(
                        div()
                            .id("lvSearch")
                            .flex_1()
                            .min_w(u(100.))
                            .max_w(u(300.))
                            .tooltip(tip("どの列の字でも探せます"))
                            .child(crate::widgets::field(&self.search, Input::new(&self.search))),
                    )
                    .child(
                        dis(btn("lvReload", if short { "↻" } else { "↻ 読み直す" }))
                            .tooltip(tip(
                                "読み直す: 範囲のロットを、元のファイルから読む（ふだんは 1 度読んだ値を覚えて使い、同じロットは読み直しません）",
                            ))
                            .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                    )
                    .when(ready && self.filter_cols().is_empty(), |d| d.child(self.filter_menu(short, window, cx)))
                    .child(
                        dis(btn("lvCols", "表示列…"))
                            .tooltip(tip("出す列・並び・表示名・幅・値の整え方・計算で作る列・読み替え（LotScope と同じ表示列の設定）"))
                            .on_click(cx.listener(|this, _, _, cx| this.open_cols(cx))),
                    )
                    .map(|d| {
                        d.child(
                            dis(btn("lvLook", self.look_label()))
                                .relative()
                                .child(self.look_anchor())
                                .tooltip(tip(
                                    "並び・まとめ（列の値でまとめる）と、列と文字: 詰め具合・セルの余白・入り切らない字・左に固定・行間",
                                ))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_look(cx))),
                        )
                    })
                    .child(
                        dis(btn("lvCsv", "CSV"))
                            .tooltip(tip("いまの検索・並びの全件を、表示列の見え方のまま CSV で保存"))
                            .on_click(cx.listener(|this, _, w, cx| this.export("csv", w, cx))),
                    )
                    .child(
                        dis(btn_primary("lvXlsx", "Excel に出力"))
                            .tooltip(tip("いまの検索・並びの全件を、表示列の見え方のまま Excel（.xlsx）で保存"))
                            .on_click(cx.listener(|this, _, w, cx| this.export("xlsx", w, cx))),
                    ),
            )
            })
            // まとめているときの段の札は、帯の下に 1 行で（品質異常と同じく表のすぐ上。検索とボタンの置き場を動かさない）
            .when(ready && now == LookAs::Table && !self.filter_cols().is_empty(), |d| d.child(self.filter_chips(cx)))
            .children(gbar.map(|g| div().w_full().flex().items_center().child(g)))
    }

    /// 読み込みの進み（画像の読み込みと同じ帯の形: いまの段階・数・棒・残り時間）。
    fn render_progress(&self) -> Option<Div> {
        let p = self.progress.as_ref()?;
        let frac = (p.total > 0).then(|| p.n as f32 / p.total as f32);
        let mut r = div()
            .flex()
            .items_center()
            .gap(u(12.))
            .whitespace_nowrap()
            .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(p.phase.clone()));
        if p.total > 0 {
            r = r.child(div().font_family(crate::theme::mono_font()).child(format!(
                "{} / {} ロット",
                fmt_n(p.n as u64),
                fmt_n(p.total as u64)
            )));
        }
        r = r
            .child(
                div()
                    .flex_1()
                    .min_w(u(80.))
                    .h(u(8.))
                    .rounded(u(4.))
                    .bg(rgb(0xd9e3f0))
                    .overflow_hidden()
                    .child(div().h_full().rounded(u(4.)).bg(rgb(pal::ACC)).w(gpui::relative(frac.unwrap_or(0.3)))),
            )
            .child(div().text_color(rgb(pal::SUB)).child("あと"))
            .child(div().child(fmt_sec(p.eta)));
        if p.total > 0 {
            r = r.child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::OK)).child("✓ 読めた行から見られます"));
        }
        Some(
            div()
                .flex_none()
                .px(u(14.))
                .py(u(7.))
                .bg(rgb(0xeef4fc))
                .border_b_1()
                .border_color(rgb(0xc9d9ee))
                .border_l_4()
                .border_color(rgb(pal::ACC))
                .text_size(u(fs::MD))
                .child(r),
        )
    }

    fn render_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // 品質異常: 読めない・まだ読んでいないときは表の代わりに訳を出す（0 件のときは見出しを残して札を重ねる）
        if self.qs.as_ref().is_some_and(|q| self.cols.is_empty() || q.error.is_some()) {
            return self.q_empty();
        }
        if self.qs.is_none() && (self.scope.is_none() || self.cols.is_empty()) {
            let msg = self.error.clone().unwrap_or_else(|| "左の木で設備・年・月・日を選ぶと、その下のロットをここに一覧にします".into());
            return crate::widgets::empty(msg).into_any_element();
        }
        self.ensure_view(window);
        let Some(v) = &self.view else { return div().into_any_element() };
        let (cols, widths) = (v.cols.clone(), v.widths.clone());
        // まとめているときは見出し行も 1 行（畳んだまとまりの中は数えない）
        let n = if v.ents.is_empty() { v.rows.len() } else { v.shown.len() };
        let total: f32 = widths.iter().sum();
        let f = self.look.freeze.min(cols.len());
        let fw: f32 = widths[..f].iter().sum();
        // 右端の列が縦の棒の下に隠れないよう、棒の分だけ先まで送れるようにする
        self.hs.set_content(total + crate::widgets::BAR_GUTTER);
        let sx = self.hs.x();
        let l = self.st.get(&self.tgt);
        // 見出し
        let mut head_rest = div().absolute().top_0().left(px(fw - sx)).flex().h_full();
        let mut head_frozen = div().absolute().top_0().left_0().flex().h_full();
        for (i, c) in cols.iter().enumerate() {
            let th = self.render_th(i, c, widths[i], &l.locks, cx);
            if i < f {
                head_frozen = head_frozen.child(th);
            } else {
                head_rest = head_rest.child(th);
            }
        }
        let edge = |d: Div| {
            d.when(f > 0, |d| {
                d.shadow(vec![gpui::BoxShadow {
                    color: rgb(pal::LINE).into(),
                    offset: point(px(1.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
        };
        let head = div()
            .relative()
            .flex_none()
            .h(px(self.look.head_h()))
            .w_full()
            .overflow_hidden()
            .bg(rgb(pal::PANE))
            .child(head_rest)
            .child(edge(head_frozen))
            .child({
                let at = self.head_at.clone();
                canvas(move |b, _, _| at.set(b.origin), |_, _, _, _| {}).absolute().size_full()
            });
        // 品質異常: 見出しのすぐ下の「値で絞る段」（列ごとの ▾。絞っている列は何で絞っているか）
        let frow = self.qs.is_some().then(|| {
            let mut rest = div().absolute().top_0().left(px(fw - sx)).flex().h_full();
            let mut frozen = div().absolute().top_0().left_0().flex().h_full();
            for (i, c) in cols.iter().enumerate() {
                let cell = self.q_frow_cell(c, widths[i], cx);
                if i < f {
                    frozen = frozen.child(cell);
                } else {
                    rest = rest.child(cell);
                }
            }
            div()
                .relative()
                .flex_none()
                .h(px(quality::FROW_H))
                .w_full()
                .overflow_hidden()
                .bg(rgb(pal::PANE))
                .child(rest)
                .child(edge(frozen))
        });
        let none = self.qs.as_ref().is_some_and(|q| q.count == Some(0)).then(|| self.q_none_note(cx));
        let list = uniform_list(
            "lvRows",
            n,
            cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
                if this.qs.is_some() {
                    this.q_near_end(range.end, cx);
                }
                let Some(v) = &this.view else { return vec![] };
                let (t, cols, widths, aligns) = (v.table.clone(), v.cols.clone(), v.widths.clone(), v.aligns.clone());
                let sx = this.hs.x();
                let tints: Vec<Option<u32>> = cols.iter().map(|c| this.st.tint(&this.tgt, c)).collect();
                let grid = Grid { t: &t, cols: &cols, widths: &widths, aligns: &aligns, tints: &tints, sx };
                if v.ents.is_empty() {
                    let rows: Vec<(usize, Arc<Row>)> = range.filter_map(|i| v.rows.get(i).cloned().map(|r| (i, r))).collect();
                    return rows.into_iter().map(|(i, r)| this.render_row(i, &r, &grid, None, cx)).collect();
                }
                // まとめているとき: 見える物の i 番目（見出し行か行）
                let items: Vec<arrange::Ent> = range.filter_map(|i| v.shown.get(i).and_then(|&k| v.ents.get(k)).cloned()).collect();
                items
                    .iter()
                    .map(|e| match e.kind {
                        arrange::Kind::Row(i) => {
                            let r = this.view.as_ref().and_then(|v| v.rows.get(i).cloned());
                            r.map_or_else(|| div().into_any_element(), |r| this.render_row(i, &r, &grid, Some(e), cx))
                        }
                        arrange::Kind::Head { .. } => this.render_head(e, &grid, cx),
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .flex_1()
        .w_full()
        // 最後の行が横の棒の下に隠れないよう、下に棒の分の空き
        .pb(px(crate::widgets::BAR_GUTTER));
        // 横の回し（Shift＋ホイール・タッチパッドの横）を縦へ変えない（横は外側の on_scroll_wheel で動かす）
        let mut list = list;
        list.style().restrict_scroll_to_axis = Some(true);
        let hs = self.hs.clone();
        // 表は枠に入れる（左右 16px・下 14px の空き・線・角 8px。LotScope の .ll-grid-wrap と同じ。帯の箱と左右の端を揃える）
        div()
            .id("lvWrap")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .max_w(px(self.frame_w(total)))
            .mx(u(16.))
            .mb(u(14.))
            // 「通った設備」の帯の線と表の頭を離す
            .when(self.work.is_some(), |d| d.mt(u(10.)))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .overflow_hidden()
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, w, cx| {
                let d = e.delta.pixel_delta(w.line_height());
                let dx = if f32::from(d.x) != 0. {
                    f32::from(d.x)
                } else if e.modifiers.shift {
                    f32::from(d.y)
                } else {
                    0.
                };
                if dx != 0. {
                    hs.set_x(hs.x() - dx);
                    this.menu = None;
                    cx.notify();
                }
            }))
            .child(crate::keys::pane(crate::keys::CENTER))
            .child({
                let at = self.grid_at.clone();
                canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()
            })
            .child(head)
            .children(frow)
            .child(list)
            .children(self.drag_guide(&cols, &widths, f, sx))
            .children(none)
            // 送りの棒は止まっていても出す（右の列・下の行が隠れていると分かるように。木・ブロックと同じ widgets の棒）
            .child(crate::widgets::vbar(&self.list))
            .child(crate::widgets::hbar(&self.hs))
            .into_any_element()
    }

    fn render_th(&self, i: usize, c: &str, w: f32, locks: &[String], cx: &mut Context<Self>) -> AnyElement {
        let v = self.view.as_ref().expect("view");
        let t = &v.table;
        let calc = t.is_computed(c);
        let src = self.by_name.get(c);
        // 並べ替えの印（何番目・向き・いくつ）。品質異常は 4 つまで
        let mark = if self.qs.is_some() {
            self.q_sort_mark(c)
        } else if self.sort.0.is_empty() && self.by_work {
            // 設備の作業の順（新しい順）に並んでいる
            (c == COL_AT).then_some((0, -1, 1))
        } else {
            (self.sort.0 == c).then_some((0, self.sort.1, 1))
        };
        let sorted = mark.map(|m| m.1);
        // 品質異常: この列で絞っている（見出しの地を青緑に）
        let filtered = self.qs.as_ref().is_some_and(|q| q.filters_column(c, &self.cols));
        let locked = locks.iter().any(|k| k == c);
        let lotc = c == self.lot_col;
        let label = self.th_text(t, c);
        let facts = [
            t.conv_of(c).map(|d| {
                let how = if d.add.is_some() { "作った列" } else { "読み替えた値" };
                format!("⇄ 変換表「{}」で{how}です（右クリックで開けます）", d.table)
            }),
            mark.filter(|_| self.qs.is_some()).map(|(i, d, n)| {
                format!(
                    "― 並べ替え{}: {}",
                    if n > 1 { format!(" {}番目", i + 1) } else { String::new() },
                    if d == 1 { "▲ 小さい順" } else { "▼ 大きい順" }
                )
            }),
            filtered.then(|| "― この列で絞り込んでいます".to_string()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let tipx = format!(
            "{label}{}{}\n{}\nドラッグで列の入れ替え・右クリックで隠す・幅・色など",
            if calc {
                "（計算列・式）".to_string()
            } else {
                src.map(|s| format!("\n元: {}・{}", s.group, s.key)).unwrap_or_default()
            },
            if facts.is_empty() { String::new() } else { format!("\n{}", facts.join("\n")) },
            if self.qs.is_some() {
                "クリックで ▲ 小さい順 → ▼ 大きい順 → 外す。Shift+クリックで並べ替えのキーを足します（最大 4 つ）"
            } else {
                "クリックで ▲ 小さい順 → ▼ 大きい順 → 外す"
            }
        );
        let bg = self.st.tint(&self.tgt, c).unwrap_or(if filtered {
            quality::TEAL
        } else if lotc {
            pal::ACC
        } else if calc {
            TH_CALC
        } else {
            TH_BG
        });
        let head = v.aligns[i].1.clone();
        let (cc, cc2, cc3, cc4, cc5) = (c.to_string(), c.to_string(), c.to_string(), c.to_string(), c.to_string());
        let mut inner = div().flex().flex_1().min_w_0().items_center().child(match self.drag_label(c, &label, w) {
            // 幅を引いているあいだは、列名の代わりにいまの幅（行に重ねない）
            Some(t) => div().min_w_0().truncate().font_weight(FontWeight::BOLD).text_color(rgb(SORTED)).child(t),
            None => div().min_w_0().truncate().when(calc, |d| d.italic()).child(label.clone()),
        });
        inner = match head.as_str() {
            "center" => inner.justify_center(),
            "right" => inner.justify_end(),
            _ => inner,
        };
        // 並べ替えの印は列名の幅を取らない（下線と右下の小さな ▲▼・番号。LotScope の見出しと同じ。幅を詰めても列名が残る）
        let badge = mark.map(|(i, d, n)| {
            let arrow = if d == 1 { "▲" } else { "▼" };
            let txt = if n > 1 { format!("{arrow}{}", i + 1) } else { arrow.to_string() };
            div()
                .absolute()
                .right(px(self.look.pad.max(6.)))
                .bottom(px(2.))
                .text_size(u(fs::XS))
                .line_height(px(12.))
                .text_color(rgb(SORTED))
                .child(txt)
        });
        div()
            .id(SharedString::from(format!("th:{c}")))
            .group("th")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w(px(w))
            .h_full()
            .pl(px(self.look.pad))
            .pr(px(self.look.pad + 4.))
            .bg(rgb(bg))
            .hover(|s| s.bg(rgb(if lotc { 0x174a8c } else { TH_HOVER })))
            .text_color(rgb(pal::PANE))
            .font_weight(FontWeight::BOLD)
            .text_size(u(12.5))
            .border_b_1()
            .border_color(rgb(0xeef0f3))
            .cursor_pointer()
            .tooltip(tip(tipx))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| this.click_head(&cc, e.modifiers().shift, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.menu = Some(HeadMenu { col: cc2.clone(), at: e.position });
                    cx.notify();
                }),
            )
            .on_drag(DragCol { cols: vec![c.to_string()], label: label.clone(), from_panel: false }, |d, _, _, cx| {
                cx.new(|_| DragLabel(d.label.clone().into()))
            })
            .drag_over::<DragCol>(|s, d, _, _| if d.from_panel { s } else { s.border_l_2().border_color(rgb(SORTED)) })
            .on_drop(cx.listener(move |this, d: &DragCol, _, cx| this.drop_on_head(d, &cc3, cx)))
            // 掴める手がかり（見出しにマウスを乗せると左端に ⠿）
            .child(
                div()
                    .absolute()
                    .left(px(1.))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .text_size(u(11.))
                    .text_color(rgba(0xffffff8c))
                    .invisible()
                    .group_hover("th", |s| s.visible())
                    .child("⠿"),
            )
            .when(sorted.is_some(), |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(3.)).bg(rgb(SORTED))))
            .child(inner)
            .children(badge)
            // 取っ手で幅（ダブルクリックで自動）
            .child(
                div()
                    .id(SharedString::from(format!("grip:{c}")))
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(px(8.))
                    .h_full()
                    .when(!locked, |d| d.cursor_col_resize())
                    .when(locked, |d| d.cursor_not_allowed())
                    .tooltip(tip(if locked {
                        "この列は幅を固定しています（表示列で解けます）"
                    } else {
                        "ドラッグで列幅を調整（ダブルクリックで自動）"
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.start_resize(&cc4, f32::from(e.position.x), w, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if e.click_count() >= 2 {
                            this.auto_width(&cc5, cx);
                        }
                    }))
                    .child(
                        div()
                            .absolute()
                            .top(gpui::relative(0.22))
                            .bottom(gpui::relative(0.22))
                            .right(px(3.))
                            .w(px(2.))
                            .rounded(px(1.))
                            .bg(rgba(if locked { 0xffffff1a } else { 0xffffff47 }))
                            .hover(|s| s.bg(rgb(SORTED))),
                    ),
            )
            .into_any_element()
    }

    /// 1 行（g: まとめているときの飾り〈帯・字下げ・面・切れ目の線〉）。
    fn render_row(&self, i: usize, r: &Arc<Row>, grid: &Grid, g: Option<&arrange::Ent>, cx: &mut Context<Self>) -> AnyElement {
        let Grid { t, cols, widths, aligns, tints, sx } = *grid;
        let f = self.look.freeze.min(cols.len());
        let fw: f32 = widths[..f].iter().sum();
        // 行の縞・指を乗せた色は表の幅まで（右の空きまで縞を伸ばさない。LotScope と同じ）
        let row_w = (widths.iter().sum::<f32>() - sx).max(fw);
        let (ov, lines) = (self.look.overflow, self.view.as_ref().map_or(1, |v| v.lines));
        // まとめているときは、いちばん上の段のまとまりごとに交互の帯（行ごとの縞は使わない）
        let base = match g {
            Some(e) => {
                if e.alt {
                    pal::SURFACE_2
                } else {
                    pal::PANE
                }
            }
            None if i % 2 == 1 => ODD,
            None => pal::PANE,
        };
        let lv: &[String] = self.view.as_ref().map_or(&[], |v| v.lv.as_slice());
        let mut rest = div().absolute().top_0().left(px(fw - sx)).flex().h_full();
        let mut frozen = div().absolute().top_0().left_0().flex().h_full().bg(rgb(base)).group_hover("lrow", |s| s.bg(rgb(pal::ACCBG)));
        for (j, c) in cols.iter().enumerate() {
            let wait = !r.vals.contains_key(c) && self.by_name.contains_key(c) && *c != self.lot_col;
            let x: Cell = if wait { Cell { raw: String::new(), text: "…".into(), color: "" } } else { t.cell(c, r) };
            let mut td = div()
                .id(j)
                .flex_none()
                .w(px(widths[j]))
                .h_full()
                .flex()
                .when(ov != Overflow::Wrap, |d| d.items_center())
                .when(ov == Overflow::Wrap, |d| d.items_start().py(px(self.look.row_pad())))
                .px(px(self.look.pad))
                .border_b_1()
                .border_color(rgb(pal::LINE2));
            if let Some(hex) = tints[j] {
                td = td.bg(mix(hex, 0.14));
            }
            // まとめているとき: 先頭の列の字下げと左の細い線（この見出しの下）・まとまりの最後の線・段の列の面
            let deco = g.and_then(|e| lv.iter().position(|x| x == c).and_then(|d| e.deco.get(d).copied()));
            if let Some(e) = g {
                if j == 0 && e.ind > 0 {
                    td = td
                        .pl(px(self.look.pad + e.ind as f32 * group::IND + 4.))
                        .relative()
                        .child(group::ind_bar(e.ind - 1, group::CHILD_BAR));
                }
                if e.last {
                    td = td.border_color(rgb(group::LAST_LINE));
                }
            }
            if let Some(arrange::Deco::Rep(d) | arrange::Deco::Top { depth: d, .. }) = deco {
                td = td.bg(rgb(group::blk(d))).border_color(rgb(group::blk(d)));
            }
            // 入り切らない字: 「…」で切る・記号なしで切る・折り返す（表の見せ方）
            let mut txt = div().w_full().line_height(px(LINE_H));
            txt = match ov {
                Overflow::Ellipsis => txt.truncate(),
                Overflow::Clip => txt.overflow_hidden().whitespace_nowrap(),
                Overflow::Wrap => txt.overflow_hidden(),
            };
            txt = match aligns[j].0.as_str() {
                "right" => txt.text_right(),
                "center" => txt.text_center(),
                _ => txt,
            };
            txt = match x.color {
                "ok" => txt.text_color(rgb(pal::OK)).font_weight(FontWeight::BOLD),
                "ng" => txt.text_color(rgb(pal::NG)).font_weight(FontWeight::BOLD),
                "warn" => txt.text_color(rgb(pal::WARN_INK)).font_weight(FontWeight::BOLD),
                "muted" => txt.text_color(rgb(pal::SUB)),
                _ if wait => txt.text_color(rgb(pal::SUB)),
                _ => txt,
            };
            if *c == self.lot_col {
                txt = txt.font_weight(FontWeight::BOLD);
                // 品質異常: ロット番号を押すと計算へ取り込み（LotScope と同じ。青字・下線で押せると分かる）
                if self.qs.is_some() && !x.text.is_empty() {
                    txt = txt.text_color(rgb(pal::ACC)).underline();
                    let path = r.path.clone();
                    td = td.cursor_pointer().on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.open_lot(&path, w, cx);
                    }));
                }
            }
            // フィルタの件数: 押すと、その条件で絞ってロットを開く（1 件以上のときだけ）
            if self.by_name.get(c).is_some_and(|s| s.file == "@filter") && x.text.parse::<f64>().is_ok_and(|n| n > 0.0) {
                txt = txt.text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD).underline();
                let (path, c) = (r.path.clone(), c.clone());
                td = td.cursor_pointer().on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.open_with_filter(&path, &c, w, cx);
                }));
            }
            let mut body = x.text.clone();
            if j == 0 && r.error.is_some() {
                body.push_str(" （読めません）");
            }
            if !x.raw.is_empty() {
                td = td.tooltip(tip(if j == 0 { r.error.clone().map(|e| format!("{}\n{e}", x.raw)).unwrap_or(x.raw) } else { x.raw }));
            }
            let td = match deco {
                // 繰り返しを省いた値: 字は見せない（行に指を乗せると薄く出る。探させない）
                Some(arrange::Deco::Rep(_)) => {
                    td.child(txt.text_color(gpui::transparent_black()).group_hover("lrow", |s| s.text_color(rgb(pal::FAINT))).child(body))
                }
                // 面の始まり: 値を太字で 1 回だけ、横に件数（空欄のまとまりは「（空欄）」）
                Some(arrange::Deco::Top { len, empty, .. }) => {
                    let txt = if empty {
                        txt.text_color(rgb(pal::FAINT)).child("（空欄）")
                    } else {
                        txt.font_weight(FontWeight::EXTRA_BOLD).text_color(rgb(pal::TXT)).child(body)
                    };
                    td.child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .min_w_0()
                            .child(div().flex_shrink(1.).min_w(u(24.)).overflow_hidden().child(txt))
                            .children(
                                (len > 1).then(|| group::count_pill(format!("{len}件"), "この値が続く行（読んである行の中）").ml(u(6.))),
                            ),
                    )
                }
                _ => td.child(txt.child(body)),
            };
            if j < f {
                frozen = frozen.child(td);
            } else {
                rest = rest.child(td);
            }
        }
        let path = r.path.clone();
        let (me, open) = (cx.entity().downgrade(), r.path.clone());
        let spot = Spot::default().within(&self.list).run(move |w, cx| {
            let _ = me.update(cx, |this, cx| this.open_lot(&open, w, cx));
        });
        div()
            .id(SharedString::from(format!("lr:{}", r.path)))
            .group("lrow")
            .relative()
            .h(px(self.look.row_h(lines)))
            .w(px(row_w))
            .overflow_hidden()
            .bg(rgb(base))
            .hover(|s| s.bg(rgb(pal::ACCBG)))
            .text_size(u(fs::MD))
            .tooltip(tip(if self.qs.is_some() {
                "ダブルクリックでこのロット番号の転写・ピッチ計算へ（LotDsp から取り込む）"
            } else {
                "ダブルクリックでこのロットの画像を開く"
            }))
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                if e.click_count() >= 2 {
                    this.open_lot(&path, w, cx);
                }
            }))
            .child(rest)
            .child(frozen.when(f > 0, |d| {
                d.shadow(vec![gpui::BoxShadow {
                    color: rgb(pal::LINE).into(),
                    offset: point(px(1.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            }))
            .key_spot(SharedString::from(format!("lr:{}", r.path)), spot)
            // 見出しを付けないときの、まとまりの切れ目の線（上の段ほど濃い）
            .children(g.and_then(|e| e.gb).map(group::cut_line))
            .into_any_element()
    }

    fn render_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.table();
        let m = self.menu.as_ref()?;
        let c = m.col.clone();
        let l = t.l.clone();
        let lotc = c == self.lot_col;
        let mode = if l.locks.contains(&c) {
            "固定（動かさない）"
        } else if l.width(&c).is_some() {
            "手で決めた幅"
        } else {
            "内容に合わせる（自動）"
        };
        let hidden: Vec<String> = t.ordered(&t.all_columns(), &self.lot_col).into_iter().filter(|k| l.hidden.contains(k)).collect();
        let cur = self.st.tints.get(&self.tgt).and_then(|m| m.get(&c)).cloned();
        let ntint = self.st.tints.get(&self.tgt).map(|m| m.len()).unwrap_or(0);
        let item = |id: String, label: String, act: String, on: bool, cx: &mut Context<Self>| {
            let cc = c.clone();
            div()
                .id(SharedString::from(id.clone()))
                .px(u(12.))
                .py(u(4.))
                .text_size(u(fs::MD))
                .whitespace_nowrap()
                .when(on, |d| {
                    d.key_spot(SharedString::from(id), Spot::default())
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(pal::ACCBG)))
                        .on_click(cx.listener(move |this, _, _, cx| this.head_menu_act(&act, &cc, cx)))
                })
                .when(!on, |d| d.text_color(rgb(pal::FAINT)))
                .child(label)
                .into_any_element()
        };
        let cap = |s: String| {
            div().px(u(12.)).pt(u(6.)).pb(u(2.)).text_size(u(fs::XS)).text_color(rgb(pal::SUB)).font_weight(FontWeight::BOLD).child(s)
        };
        let mut body = div()
            .id("lvColMenu")
            .occlude()
            .flex()
            .flex_col()
            .min_w(u(240.))
            .py(u(4.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .px(u(12.))
                    .py(u(4.))
                    .font_weight(FontWeight::BOLD)
                    .border_b_1()
                    .border_color(rgb(pal::LINE2))
                    .child(t.label(&c).to_string()),
            )
            .when(self.qs.is_some(), |d| {
                d.child(item("cm-qvalues".into(), "この列の値で絞る…".into(), "qvalues".into(), true, cx))
                    .child(item("cm-qbuild".into(), "この列で条件を作る…".into(), "qbuild".into(), true, cx))
                    .child(div().h(px(1.)).my(u(4.)).bg(rgb(pal::LINE2)))
            })
            .child(item(
                "cm-hide".into(),
                if lotc { "この列を隠す（ロット番号の列は隠せません）".into() } else { "この列を隠す".into() },
                "hide".into(),
                !lotc,
                cx,
            ))
            .child({
                // この列でまとめる（いまの段の下に足す）・外す（LotScope の見出しの右クリックと同じ）
                let n = self.levels_in(&t).len();
                if self.arr.levels.iter().any(|x| x.column == c) {
                    item("cm-ungroup".into(), "この列のまとめを外す".into(), "ungroup".into(), true, cx)
                } else {
                    item("cm-group".into(), format!("この列でまとめる（{}段目に足す）", n + 1), "group".into(), n < arrange::MAX_LEVELS, cx)
                }
            })
            .when_some(self.conv_word(&t, &c), |d, w| {
                // 値の読み替え（変換表。作る・いま当たっている表を開く）
                d.child(item("cm-conv".into(), w, "conv".into(), true, cx))
            })
            .child(cap(format!("幅: {mode}")))
            .child(item("cm-auto".into(), "幅を内容に合わせる（自動）".into(), "auto".into(), true, cx))
            .child(item(
                "cm-lock".into(),
                if l.locks.contains(&c) { "幅の固定を解く".into() } else { "いまの幅で固定する".into() },
                "lock".into(),
                true,
                cx,
            ))
            .child(cap(format!(
                "色: {}　この端末だけ・一時的（列を動かすときの目印）",
                cur.as_ref().and_then(|k| TINTS.iter().find(|x| x.0 == k)).map(|x| x.1).unwrap_or("なし")
            )));
        let mut tints = div().flex().flex_wrap().gap(u(4.)).px(u(12.)).py(u(4.)).max_w(u(260.));
        for (k, name, hex, mean) in TINTS {
            let (cc, act) = (c.clone(), format!("tint:{k}"));
            let on = cur.as_deref() == Some(k);
            tints = tints.child(
                div()
                    .id(SharedString::from(format!("tint:{k}")))
                    .key_spot(SharedString::from(format!("tint:{k}")), Spot::default())
                    .size(u(20.))
                    .rounded(u(4.))
                    .bg(rgb(hex))
                    .border_2()
                    .border_color(if on { rgb(pal::TXT) } else { rgb(pal::PANE) })
                    .cursor_pointer()
                    .tooltip(tip(format!("{name} — {mean}")))
                    .on_click(cx.listener(move |this, _, _, cx| this.head_menu_act(&act, &cc, cx))),
            );
        }
        body = body.child(tints);
        if cur.is_some() {
            body = body.child(item("cm-untint".into(), "この列の色を外す".into(), "untint".into(), true, cx));
        }
        if ntint > 0 {
            body = body.child(item("cm-untintall".into(), format!("すべての色を外す（{ntint}列）"), "untintAll".into(), true, cx));
        }
        if !hidden.is_empty() {
            body = body.child(cap(format!("隠している列（{}）", hidden.len())));
            for (i, k) in hidden.iter().take(10).enumerate() {
                body = body.child(item(format!("cm-show{i}"), format!("「{}」を出す", t.label(k)), format!("show:{k}"), true, cx));
            }
            if hidden.len() > 10 {
                body = body.child(
                    div()
                        .px(u(12.))
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::SUB))
                        .child(format!("ほか{}件は「表示列」から", hidden.len() - 10)),
                );
            }
            body = body.child(item("cm-showall".into(), "すべての列を表示".into(), "showAll".into(), true, cx));
        }
        body = body.child(div().h(px(1.)).my(u(4.)).bg(rgb(pal::LINE2))).child(item(
            "cm-panel".into(),
            "表示列の設定を開く…".into(),
            "panel".into(),
            true,
            cx,
        ));
        let me = cx.entity().downgrade();
        let shut = move |_: &mut Window, cx: &mut App| {
            let _ = me.update(cx, |this, cx| {
                this.menu = None;
                cx.notify();
            });
        };
        let body = crate::keys::popup("lvColMenu", shut, body);
        Some(deferred(anchored().position(m.at).snap_to_window_with_margin(px(8.)).child(body)).with_priority(2).into_any_element())
    }

    fn render_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // 新しいルールの名前を聞く窓: 欄は window が要るので、描くときに作る
        if let Some(a) = &mut self.ask {
            let named = a.buttons.iter().find_map(|b| match &b.2 {
                Act::NewRule(_) => Some(("ルールの名前", String::new())),
                Act::NewCol(_) => Some(("列の名前", "計算列".to_string())),
                Act::QSaveView(init) => Some(("見方の名前", init.clone())),
                _ => None,
            });
            if let (None, Some((ph, init))) = (&a.input, named) {
                let e = cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(init));
                e.update(cx, |s, cx| s.focus(window, cx));
                a.input = Some(e);
            }
        }
        let a = self.ask.as_ref()?;
        let mut acts = div().flex().flex_col().gap(u(6.));
        for (i, (label, note, act, primary)) in a.buttons.iter().enumerate() {
            let act = act.clone();
            let b = if *primary { btn_primary(("ask", i), label.clone()) } else { btn(("ask", i), label.clone()) };
            acts = acts.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(b.min_w(u(150.)).justify_center().on_click(cx.listener(move |this, _, w, cx| this.ask_act(act.clone(), w, cx))))
                    .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(note.clone())),
            );
        }
        let mut body = div().flex().flex_col().gap(u(10.)).p(u(16.)).w(u(460.));
        for l in &a.lines {
            body = body.child(div().text_size(u(fs::MD)).child(l.clone()));
        }
        if let Some(inp) = &a.input {
            body = body.child(crate::widgets::field(inp, Input::new(inp)));
        }
        body = body.child(acts);
        let card = crate::widgets::dialog_frame(
            a.title.clone(),
            "",
            vec![],
            crate::widgets::close_x("askX").on_click(cx.listener(|this, _, _, cx| {
                this.ask = None;
                cx.notify();
            })),
            body,
        );
        Some(overlay("ask", card, 4, window, cx))
    }
}

/// 全面の暗い幕の上に真ん中寄せで出す（表示列・作り方・尋ねる窓。Esc で閉じる）。
pub(super) fn overlay(
    id: &'static str,
    card: impl IntoElement,
    prio: usize,
    window: &mut Window,
    cx: &mut Context<LotTable>,
) -> AnyElement {
    let vs = window.viewport_size();
    deferred(
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .id(id)
                .key_context("LotTableOverlay")
                .on_action(cx.listener(LotTable::close_overlay))
                .occlude()
                .w(vs.width)
                .h(vs.height)
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0f172a59))
                .child(crate::keys::modal(id))
                .child(card),
        ),
    )
    .with_priority(prio)
    .into_any_element()
}

/// 色を白に混ぜる（列の色の淡い地。版 4.14 の color-mix(in srgb, 色 14%, #fff)）。
fn mix(hex: u32, k: f32) -> Hsla {
    let ch = |s: u32| {
        let c = ((hex >> s) & 0xff) as f32;
        (c * k + 255. * (1. - k)).round() as u32
    };
    rgb((ch(16) << 16) | (ch(8) << 8) | ch(0)).into()
}

impl Render for LotTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.look = crate::prefs::pref::<Look>(cx, LOOK_KEY).unwrap_or_default().clean();
        self.read_arrange(cx);
        let grid = self.render_grid(window, cx);
        // 傾向（グラフ）: 表と同じ範囲のロットで描く
        let scope = self.scope.clone().filter(|_| !self.lots.is_empty());
        let chart: Option<AnyElement> = match self.look_as {
            LookAs::Table => None,
            LookAs::Trend => self.trend.clone().map(|t| {
                if let Some(s) = &scope {
                    t.update(cx, |t, cx| t.show(s, &self.lots, cx));
                }
                t.into_any_element()
            }),
            LookAs::Pos => self.pos.clone().map(|t| {
                if let Some(s) = &scope {
                    let lots = self.walked();
                    t.update(cx, |t, cx| t.show(s, &lots, &self.walk_sig, cx));
                }
                t.into_any_element()
            }),
            LookAs::Flow => Some(self.render_flow(window, cx)),
        };
        let menu = self.render_menu(cx);
        let panel = self.render_panel(window, cx);
        let fx = self.render_fx(window, cx);
        let ask = self.render_ask(window, cx);
        let bar =
            if self.qs.is_some() { self.q_bar(window, cx).into_any_element() } else { self.render_bar(window, cx).into_any_element() };
        let work = self.work_bar(window, cx);
        let qpop = self.q_pops(window, cx);
        let lpop = self.render_look(window, cx);
        div()
            .id("lotTable")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, w, cx| this.panel_key(e, w, cx)))
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(pal::PANE))
            .text_color(rgb(pal::TXT))
            .when(self.resize.is_some(), |d| d.cursor_col_resize())
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.resize.is_some() {
                    if e.dragging() {
                        this.move_resize(f32::from(e.position.x), cx);
                    } else {
                        this.end_resize(cx);
                    }
                }
            }))
            .on_drag_end(cx.listener(|this, _, _, cx| this.end_resize(cx)))
            .child(bar)
            .children(work)
            .children(if chart.is_some() { None } else { self.render_progress() })
            .child(chart.unwrap_or_else(|| grid.into_any_element()))
            .children(menu)
            .children(panel)
            .children(fx)
            .children(ask)
            .children(qpop)
            .children(lpop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tints_are_mixed_with_white() {
        assert_eq!(mix(0x000000, 0.14), rgb(0xdbdbdb).into());
    }
}
