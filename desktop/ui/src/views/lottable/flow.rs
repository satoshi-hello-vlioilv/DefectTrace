//! ロット表の見方「履歴」: 横に工程（通る順）・縦にロット。どのロットがどの設備をいつ通ったかを 1 枚で見渡す。
//! 設備の札を押すと、その設備を通ったロットだけに絞る（絞り込みは「通った設備」の帯と同じ物）。行をダブルクリックでロットを開く。

use super::work::{at, Op};
use super::*;
use crate::keys::{KeySpot, Spot};

/// 行の高さ・左のロットの欄の幅・工程の欄の幅（日付と時刻が入る幅・狭いときの日付だけの幅）
const ROW: f32 = 40.;
const LEFT: f32 = 146.;
const COL: f32 = 88.;
const COL_MIN: f32 = 58.;
/// 工程の中で設備を見分ける淡い地（字は必ず添える。色だけで区別しない）。範囲で 1 台しか通っていない工程は、
/// 見比べる物が無いので無彩色のまま（色は、設備が分かれている工程だけが目に入るように使う）
const TINT: [u32; 6] = [0xe3eefb, 0xfdeadd, 0xdff5ee, 0xfdf1cf, 0xf9e4ef, 0xe9e4fb];

impl LotTable {
    /// 札 1 つ（設備と作業開始。tint: 工程の中で見分ける地・day: 日付だけ）
    fn flow_cell(&self, id: String, o: &Op, tint: Option<usize>, on: bool, day: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let e = o.eq.clone();
        let end = o.end.map(|t| format!(" 〜 {}", at(t))).unwrap_or_default();
        div()
            .id(SharedString::from(id))
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .px(u(6.))
            .py(u(2.))
            .rounded(u(5.))
            .cursor_pointer()
            .bg(rgb(if on { pal::ACC } else { tint.map_or(pal::LINE2, |t| TINT[t % TINT.len()]) }))
            .text_color(rgb(if on { pal::PANE } else { pal::TXT }))
            .hover(|s| s.border_color(rgb(pal::ACC)))
            .border_1()
            .border_color(gpui::transparent_black())
            .tooltip(tip(format!("{}　{}{end}\n押すと、{} を通ったロットだけに絞る", o.eq, at(o.start), o.eq)))
            .on_click(cx.listener(move |me, _, _, cx| me.mach_pick(&e, cx)))
            .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::MD)).line_height(u(16.)).truncate().child(o.eq.clone()))
            .child(
                div()
                    .text_size(u(fs::XS))
                    .line_height(u(14.))
                    .text_color(rgb(if on { pal::PANE } else { pal::META }))
                    .truncate()
                    .child(if day { at(o.start).split(' ').next().unwrap_or_default().to_string() } else { at(o.start) }),
            )
    }

    pub(super) fn render_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(w) = self.work.clone() else { return div().into_any_element() };
        let lots = self.walked();
        let (groups, any) = {
            let w = w.read(cx);
            (w.groups.clone(), w.any == Some(true))
        };
        if !any || groups.is_empty() {
            return crate::widgets::empty(if any {
                "作業実績を読んでいます…"
            } else {
                "作業実績のデータ元がありません（設定の「データ元」で登録します）"
            })
            .into_any_element();
        }
        if lots.is_empty() {
            return crate::widgets::empty("選んだ設備を全部通ったロットはありません（上の札を外すと戻ります）").into_any_element();
        }
        // 全部の工程が 1 画面に入る形を選ぶ: 入らなければ日付だけに詰め、それでも入らなければ横に送る
        let seen = f32::from(self.flow_x.bounds().size.width);
        let seen = if seen > 0. { seen } else { f32::from(window.viewport_size().width) - 380. };
        let room = (seen - LEFT - crate::widgets::BAR_GUTTER) / groups.len() as f32;
        let day = room < COL;
        let col = if day { COL_MIN } else { COL };
        let wide = LEFT + col * groups.len() as f32 + crate::widgets::BAR_GUTTER;
        let mut head = div()
            .flex()
            .flex_none()
            .h(u(30.))
            .bg(rgb(TH_BG))
            .text_color(rgb(pal::PANE))
            .text_size(u(fs::SM))
            .font_weight(FontWeight::BOLD)
            .child(div().flex_none().w(u(LEFT)).px(u(10.)).flex().items_center().child("ロットNo・画像検査"));
        let on = w.read(cx).on.clone();
        for (i, (name, es)) in groups.iter().enumerate() {
            let has = es.iter().any(|e| on.contains(e));
            head = head.child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(u(col))
                    .items_center()
                    .justify_center()
                    .gap(u(4.))
                    .border_l_1()
                    .border_color(rgb(0x55657a))
                    .when(has, |d| d.bg(rgb(pal::ACC)))
                    .child(name.clone())
                    .when(i + 1 < groups.len() && !day, |d| d.child(div().text_color(rgb(0x9fb0c3)).child("›"))),
            );
        }
        let n = lots.len();
        let seen = &self.walk_n.1;
        let varied: Rc<Vec<bool>> =
            Rc::new(groups.iter().map(|g| g.1.iter().filter(|e| seen.get(*e).is_some_and(|n| *n > 0)).count() > 1).collect());
        let lots = Rc::new(lots);
        let groups = Rc::new(groups);
        let list = uniform_list(
            "lvFlow",
            n,
            cx.processor(move |me, range: std::ops::Range<usize>, _, cx| {
                let on = w.read(cx).on.clone();
                let rows: Vec<(usize, LotRef, String, Vec<Op>)> = range
                    .filter_map(|i| {
                        let l = lots.get(i)?.clone();
                        let no = me.lot_nos.get(&l.path).map(|k| k.no.clone()).unwrap_or_default();
                        Some((i, l.clone(), no, w.read(cx).ops(&l.path).to_vec()))
                    })
                    .collect();
                rows.into_iter()
                    .map(|(i, l, no, ops)| {
                        let p = l.path.clone();
                        let (me2, open) = (cx.entity().downgrade(), l.path.clone());
                        let spot = Spot::default().run(move |w, cx| {
                            let _ = me2.update(cx, |me, cx| me.open_lot(&open, w, cx));
                        });
                        let mut r = div()
                            .id(("flr", i))
                            .key_spot(("flr", i), spot)
                            .flex()
                            .h(u(ROW))
                            .w_full()
                            // 縦の送りの棒の分（一覧の右端に重なって出る）
                            .pr(px(crate::widgets::BAR_GUTTER))
                            .border_b_1()
                            .border_color(rgb(pal::LINE2))
                            .when(i % 2 == 1, |d| d.bg(rgb(ODD)))
                            .on_click(cx.listener(move |me, e: &ClickEvent, w, cx| {
                                if e.click_count() >= 2 {
                                    me.open_lot(&p, w, cx);
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_none()
                                    .justify_center()
                                    .w(u(LEFT))
                                    .px(u(10.))
                                    .child(div().font_weight(FontWeight::BOLD).truncate().child(if no.is_empty() {
                                        "（番号なし）".into()
                                    } else {
                                        no
                                    }))
                                    .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(format!(
                                            "画像検査 {}",
                                            l.name
                                                .get(5..16)
                                                .map(|s| s.replacen('_', "/", 1).replacen('_', " ", 1).replace('_', ":"))
                                                .unwrap_or_default()
                                        ))),
                            );
                        if ops.is_empty() {
                            return r
                                .child(
                                    div().flex().flex_1().items_center().px(u(12.)).text_color(rgb(pal::SUB)).child("実績に見つかりません"),
                                )
                                .into_any_element();
                        }
                        for (g, (_, es)) in groups.iter().enumerate() {
                            let here: Vec<&Op> = ops.iter().filter(|o| es.contains(&o.eq)).collect();
                            let mut cell = div()
                                .flex()
                                .flex_1()
                                .min_w(u(col))
                                .items_center()
                                .gap(u(2.))
                                .px(u(3.))
                                .border_l_1()
                                .border_color(rgb(pal::LINE2));
                            // 2 度通ったときは 2 つまで並べ、残りは数で
                            let more = here.len().saturating_sub(2);
                            for (k, o) in here.iter().take(2).enumerate() {
                                let tint = es.iter().position(|e| *e == o.eq).filter(|_| varied[g]);
                                cell = cell.child(me.flow_cell(format!("fl:{i}:{g}:{k}"), o, tint, on.contains(&o.eq), day, cx));
                            }
                            if more > 0 {
                                cell = cell.child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(format!("+{more}")));
                            }
                            if here.is_empty() {
                                cell = cell.justify_center().text_color(rgb(pal::FAINT)).child("—");
                            }
                            r = r.child(cell);
                        }
                        r.into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.flow_scroll)
        .flex_1()
        .w_full();
        div()
            .relative()
            .child(crate::keys::pane(crate::keys::CENTER))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .m(u(12.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .overflow_hidden()
            .child(
                div().id("lvFlowX").flex().flex_1().min_h_0().overflow_x_scroll().track_scroll(&self.flow_x).child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .h_full()
                        .min_w(u(wide))
                        .child(head.pr(px(crate::widgets::BAR_GUTTER)))
                        .child(div().flex().flex_1().min_h_0().child(list)),
                ),
            )
            .child(crate::widgets::vbar(&self.flow_scroll))
            .when(room < COL_MIN, |d| d.child(crate::widgets::hbar(&self.flow_x)))
            .into_any_element()
    }
}
