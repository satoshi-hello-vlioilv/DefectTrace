//! 表の見せ方（列と文字）: LotScope の「表の見せ方」の「列と文字」の段（lotlist.js の renderViewMenu）と同じ物。
//!
//! 詰め具合（余白と入り切らない字の組）・見本・セルの余白・入り切らない字・左に固定・行間。どれも触るとすぐ表に出る。
//! 覚えはこの PC（`tableLook`）で、ロット表と品質異常の表で同じ物を使う（LotScope の localStorage と同じ広さ）。

use super::columns::{Look, Overflow, FREEZE_MAX, GAPS, LINE_H, OVERFLOWS, PACKS, PAD_DEFAULT, PAD_MAX};
use super::*;
use crate::keys::{KeySpot, Spot};
use gpui::{Anchor, ScrollHandle, Subscription};
use gpui_component::slider::{SliderEvent, SliderState};

/// 小窓の名前（帯のボタンと同じ。LotScope と同じ言葉）
const LOOK_TITLE: &str = "表の見せ方";
/// 見本の列の幅（LotScope の SAMPLE_W）。
const SAMPLE_W: f32 = 124.;
/// 小窓の幅。
const POP_W: f32 = 520.;

/// 開いている小窓（つまみの状態）。
pub(super) struct LookPop {
    pad: Entity<SliderState>,
    gap: Entity<SliderState>,
    /// 窓が低くて入り切らないときの縦の送り（棒を出して、下に続きがあると見せる）
    scroll: ScrollHandle,
    _subs: [Subscription; 2],
}

impl LotTable {
    /// 帯の「表の見せ方 ▾」（押すと小窓。もう一度押すと閉じる）。呼ぶ側が帯の形のボタンに包む。
    pub(super) fn look_label(&self) -> Div {
        div().flex().items_center().gap(u(4.)).child(LOOK_TITLE).child(div().text_size(u(fs::XS)).child("▾"))
    }

    /// ボタンの場所を覚える（小窓をボタンの右下に揃える）。
    pub(super) fn look_anchor(&self) -> impl IntoElement {
        let at = self.look_at.clone();
        canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()
    }

    /// 開く・閉じる（つまみは描くときに作る）。
    pub(super) fn toggle_look(&mut self, cx: &mut Context<Self>) {
        self.look_open = !self.look_open;
        if !self.look_open {
            self.look_pop = None;
        }
        cx.notify();
    }

    fn make_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.look;
        let pad = cx.new(|_| SliderState::new().min(0.).max(PAD_MAX).step(1.).default_value(l.pad));
        let gap = cx.new(|_| SliderState::new().min(1.).max(GAPS.len() as f32).step(1.).default_value(l.gap as f32));
        let s1 = cx.subscribe_in(&pad, window, |me, _, ev: &SliderEvent, _, cx| {
            if let SliderEvent::Change(v) = ev {
                let look = Look { pad: v.start().round(), ..me.look };
                me.put_look(look, cx);
            }
        });
        let s2 = cx.subscribe_in(&gap, window, |me, _, ev: &SliderEvent, _, cx| {
            if let SliderEvent::Change(v) = ev {
                let look = Look { gap: v.start().round() as usize, ..me.look };
                me.put_look(look, cx);
            }
        });
        self.look_pop = Some(LookPop { pad, gap, scroll: ScrollHandle::new(), _subs: [s1, s2] });
    }

    /// 見せ方を変える（覚えて、両方の表を描き直す）。
    pub(super) fn put_look(&mut self, look: Look, cx: &mut Context<Self>) {
        let look = look.clean();
        self.look = look;
        crate::prefs::set_pref(cx, LOOK_KEY, look);
        let v = crate::views::views(cx);
        let me = cx.entity_id();
        for t in [v.lot_table, v.quality, v.work] {
            if t.entity_id() != me {
                t.update(cx, |_, cx| cx.notify());
            }
        }
        cx.notify();
    }

    /// つまみを覚えに合わせる（詰め具合のボタンで余白が変わったとき）。
    fn sync_sliders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.look_pop else { return };
        let l = self.look;
        p.pad.update(cx, |s, cx| s.set_value(l.pad, window, cx));
        p.gap.update(cx, |s, cx| s.set_value(l.gap as f32, window, cx));
    }

    /// いまの表の先頭の行から、いちばん長い値（32 字まで）。見本に使う（LotScope の sampleText）。
    fn sample_text(&self) -> String {
        let mut best = "2025-09-17T08:15:00".to_string();
        if let Some(v) = &self.view {
            for r in v.rows.iter().take(40) {
                for c in v.cols.iter().take(30) {
                    let s = v.table.cell(c, r).text;
                    let n = s.chars().count();
                    if n > best.chars().count() && n <= 32 {
                        best = s;
                    }
                }
            }
        }
        best
    }

    /// いまの表の大きさで見える行の数（見出しと値で絞る段を除いた高さ ÷ 行の高さ）。
    pub(super) fn rows_visible(&self, look: &Look) -> usize {
        let h = f32::from(self.grid_at.get().size.height);
        let frow = if self.qs.is_some() { quality::FROW_H } else { 0. };
        // 下の送りの棒の空きは送ったときの余白で、見える行は枠の線の内側の全部（撮った画像で数えて確かめた）
        ((h - look.head_h() - frow - 2.) / look.row_h(1)).floor().max(0.) as usize
    }

    /// 小窓（帯のボタンの右下に揃える）。
    pub(super) fn render_look(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.look_open {
            return None;
        }
        if self.look_pop.is_none() {
            self.make_sliders(window, cx);
        }
        let p = self.look_pop.as_ref()?;
        let (pad_s, gap_s, scroll) = (p.pad.clone(), p.gap.clone(), p.scroll.clone());
        let l = self.look;
        let b = self.look_at.get();
        let at = point(b.right(), b.bottom() + px(4.));
        let row = |label: &str, sub: Option<&str>, body: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .py(u(6.))
                .border_t_1()
                .border_color(rgb(pal::LINE2))
                .child(
                    div()
                        .w(u(96.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .text_color(rgb(pal::SUB))
                        .font_weight(FontWeight::BOLD)
                        .child(label.to_string())
                        .children(sub.map(|s| {
                            div().text_size(u(fs::XS)).font_weight(FontWeight::NORMAL).text_color(rgb(pal::FAINT)).child(s.to_string())
                        })),
                )
                .child(div().flex_1().min_w_0().child(body))
        };
        // 詰め具合（1 押しで余白と入り切らない字が決まる）
        let mut packs = crate::widgets::seg();
        for (i, (name, pad, ov)) in PACKS.iter().enumerate() {
            let (pad, ov) = (*pad, *ov);
            let ovn = OVERFLOWS.iter().find(|x| x.0 == ov).map_or("", |x| x.1);
            packs = packs.child(
                crate::widgets::seg_btn(SharedString::from(format!("lkPack{i}")), *name, l.pack() == Some(i))
                    .tooltip(tip(format!("余白 左右{pad}px・{ovn}")))
                    .on_click(cx.listener(move |me, _, w, cx| {
                        let look = Look { pad, overflow: ov, ..me.look };
                        me.put_look(look, cx);
                        me.sync_sliders(w, cx);
                    })),
            );
        }
        // 見本: いまの一覧でいちばん長い値を、同じ幅の列で「ふつう」と「いま」に並べる（どこで切れるかが見える）
        let txt = self.sample_text();
        let cell = |pad: f32, ov: Overflow| {
            let t = div().w_full().line_height(px(LINE_H)).child(txt.clone());
            let t = match ov {
                Overflow::Ellipsis => t.truncate(),
                Overflow::Clip => t.overflow_hidden().whitespace_nowrap(),
                Overflow::Wrap => t.overflow_hidden(),
            };
            div()
                .w(px(SAMPLE_W))
                .flex_none()
                .px(px(pad))
                .py(u(3.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .rounded(u(4.))
                .bg(rgb(pal::PANE))
                .text_size(u(fs::MD))
                .child(t)
        };
        let small = |s: &str| div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(s.to_string());
        let sample = div()
            .flex()
            .items_end()
            .gap(u(8.))
            .child(div().flex().flex_col().gap(u(2.)).child(small("ふつう")).child(cell(PAD_DEFAULT, Overflow::Ellipsis)))
            .child(div().pb(u(5.)).text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD).child("→"))
            .child(div().flex().flex_col().gap(u(2.)).child(small("いま")).child(cell(l.pad, l.overflow)));
        let pad_row =
            div().flex().items_center().gap(u(10.)).child(div().flex_1().child(crate::views::map::parts::slider(&pad_s))).child(
                div().w(u(88.)).flex_none().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(format!("左右 {}px", l.pad)),
            );
        let mut ovs = crate::widgets::seg();
        for (i, (ov, name, tipx)) in OVERFLOWS.iter().enumerate() {
            let ov = *ov;
            ovs = ovs.child(
                crate::widgets::seg_btn(SharedString::from(format!("lkOv{i}")), *name, l.overflow == ov).tooltip(tip(*tipx)).on_click(
                    cx.listener(move |me, _, _, cx| {
                        let look = Look { overflow: ov, ..me.look };
                        me.put_look(look, cx);
                    }),
                ),
            );
        }
        // 左に固定: 先頭の列を小さな列の図で出し、押した列までを固定（📌）。いちばん左の「しない」で外す。
        // 固定できる数（FREEZE_MAX）の 1 つ先まで出す（押せない列で上限が分かる。1 段に収める）
        let cols: Vec<String> = self.view.as_ref().map(|v| v.cols.iter().take(FREEZE_MAX + 1).cloned().collect()).unwrap_or_default();
        let t = self.view.as_ref().map(|v| v.table.clone());
        let fz = l.freeze;
        let mut fmap = div().flex().flex_wrap().gap(u(4.)).child(
            crate::widgets::seg_btn("lkFz0", "しない", fz == 0).rounded(u(4.)).border_1().tooltip(tip("固定しません")).on_click(
                cx.listener(|me, _, _, cx| {
                    let look = Look { freeze: 0, ..me.look };
                    me.put_look(look, cx);
                }),
            ),
        );
        for (i, c) in cols.iter().enumerate() {
            let name = t.as_ref().map_or(c.as_str(), |t| t.label(c)).to_string();
            let n = (i + 1).min(FREEZE_MAX);
            let on = i < fz;
            let ok = i < FREEZE_MAX;
            let label = if i + 1 == fz { format!("📌 {name}") } else { name.clone() };
            let b = div()
                .id(SharedString::from(format!("lkFz{}", i + 1)))
                .key_spot(SharedString::from(format!("lkFz{}", i + 1)), Spot::default())
                .px(u(8.))
                .h(u(26.))
                .flex()
                .items_center()
                .max_w(u(92.))
                .border_1()
                .rounded(u(4.))
                .text_size(u(fs::SM))
                .whitespace_nowrap()
                .overflow_hidden()
                .child(div().truncate().child(label))
                .map(|d| {
                    if !ok {
                        d.border_color(rgb(pal::LINE2))
                            .text_color(rgb(pal::FAINT))
                            .tooltip(tip(format!("固定できるのは{FREEZE_MAX}列までです")))
                    } else if on {
                        d.border_color(rgb(pal::ACC)).bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD)
                    } else {
                        d.border_color(rgb(pal::LINE)).bg(rgb(pal::PANE))
                    }
                })
                .when(ok, |d| {
                    d.cursor_pointer()
                        .tooltip(tip(format!("先頭から「{name}」まで（{}列）を、横に動かしても左に残します", i + 1)))
                        .on_click(cx.listener(move |me, _, _, cx| {
                            let look = Look { freeze: n, ..me.look };
                            me.put_look(look, cx);
                        }))
                });
            fmap = fmap.child(b);
        }
        let gap_row = div()
            .flex()
            .items_center()
            .gap(u(10.))
            .child(div().flex_1().child(crate::views::map::parts::slider(&gap_s)))
            .child(div().w(u(88.)).flex_none().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(GAPS[l.gap - 1].0));
        let head = div()
            .flex()
            .items_baseline()
            .gap(u(8.))
            .pb(u(6.))
            .child(div().font_weight(FontWeight::EXTRA_BOLD).child("列と文字"))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("列を狭めても読めるように詰め方を決めます"));
        let bottom = self.look_bottom(cx);
        let base = self.rows_visible(&Look::default());
        let now = self.rows_visible(&l);
        let visible = Some(if now == base {
            format!("いま {now} 行見えています")
        } else {
            format!("いま {now} 行見えています（ふつうより {}{} 行）", if now > base { "+" } else { "−" }, now.abs_diff(base))
        });
        let arr = self.arrange_section(cx);
        let body = div()
            .flex()
            .flex_col()
            .child(div().pb(u(8.)).font_weight(FontWeight::EXTRA_BOLD).child(LOOK_TITLE))
            .child(arr)
            .child(head)
            .child(row("詰め具合", None, packs.into_any_element()))
            .child(row("見本", Some("同じ幅の列"), sample.into_any_element()))
            .child(row("セルの余白", None, pad_row.into_any_element()))
            .child(row("入り切らない字", None, ovs.into_any_element()))
            .child(row("左に固定", Some("押した列まで"), fmap.into_any_element()))
            .child(row("行間", None, gap_row.into_any_element()))
            .children(visible.map(|v| div().pl(u(106.)).pb(u(4.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(v)))
            .child(bottom);
        // 窓の高さまでは送らずに全部見せる（入り切らなければ上へずらす: snap_to_window）。窓より高いときだけ中を縦に送り、棒で続きを見せる
        let room = (window.viewport_size().height - px(16.)).max(px(200.));
        let (gutter, bars) = crate::widgets::vbar_auto(&scroll);
        let card = div()
            .id("lookPop")
            .occlude()
            .relative()
            .w(u(POP_W))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .text_color(rgb(pal::TXT))
            .text_size(u(fs::MD))
            .on_mouse_down_out(cx.listener(|me, e: &MouseDownEvent, _, cx| {
                // ボタンを押したときは、ボタンの方で閉じる（ここで閉じると、すぐまた開く）
                if !me.look_at.get().contains(&e.position) {
                    me.look_open = false;
                    me.look_pop = None;
                    cx.notify();
                }
            }))
            .child(div().id("lookPopBody").max_h(room).overflow_y_scroll().track_scroll(&scroll).p(u(14.)).pr(u(14.) + gutter).child(body))
            .children(bars);
        let me = cx.entity().downgrade();
        let shut = move |_: &mut Window, cx: &mut App| {
            let _ = me.update(cx, |me, cx| {
                me.look_open = false;
                me.look_pop = None;
                cx.notify();
            });
        };
        let card = crate::keys::popup("lookPop", shut, card);
        Some(
            deferred(anchored().anchor(Anchor::TopRight).position(at).snap_to_window_with_margin(px(8.)).child(card))
                .with_priority(2)
                .into_any_element(),
        )
    }
}

// ================================================================ 引いているときの目印・枠の幅・列の幅をまとめて

impl LotTable {
    /// 幅を引いているあいだ、列の右端に縦の線（離すまで。幅の数は見出しに出す: 行の中身に重ねない）。
    pub(super) fn drag_guide(&self, cols: &[String], widths: &[f32], f: usize, sx: f32) -> Option<AnyElement> {
        let r = self.resize.as_ref()?;
        let i = cols.iter().position(|c| *c == r.col)?;
        let left: f32 = widths[..i].iter().sum::<f32>() - if i >= f { sx } else { 0. };
        let x = left + widths[i];
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .child(div().absolute().top_0().bottom_0().left(px(x - 1.)).w(px(2.)).bg(rgb(SORTED)))
                .into_any_element(),
        )
    }

    /// 引いている列の見出しに出す、列名といまの幅（「品種 133px」）。
    pub(super) fn drag_label(&self, c: &str, label: &str, w: f32) -> Option<String> {
        self.resize.as_ref().filter(|r| r.col == c)?;
        Some(format!("{label} {w}px"))
    }

    /// 表の枠を表の幅までに縮める（右に空の箱を残さない。縦の棒が表のすぐ右に来る）。
    pub(super) fn frame_w(&self, total: f32) -> f32 {
        total + crate::widgets::BAR_GUTTER + 2.
    }

    /// すべての列の手で決めた幅を外して、内容に合わせる（固定した列はそのまま）。
    fn auto_all(&mut self, cx: &mut Context<Self>) {
        self.st.patch(&self.tgt, &["widths"], |l| {
            let locks = l.locks.clone();
            l.widths.retain(|c, _| locks.contains(c));
        });
        self.rerender(cx);
    }

    /// 小窓の下: 見えている行の数と、列の幅をまとめて内容に合わせる。
    fn look_bottom(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let n = {
            let l = self.st.get(&self.tgt);
            l.widths.keys().filter(|c| !l.locks.contains(c)).count()
        };
        div()
            .flex()
            .items_center()
            .gap(u(10.))
            .pt(u(8.))
            .border_t_1()
            .border_color(rgb(pal::LINE2))
            .child(div().w(u(96.)).flex_none().text_color(rgb(pal::SUB)).font_weight(FontWeight::BOLD).child("列の幅"))
            .child(
                crate::widgets::btn(
                    "lkAutoAll",
                    if n > 0 {
                        format!("すべての列を内容に合わせる（手で決めた {n} 列）")
                    } else {
                        "すべての列を内容に合わせる".to_string()
                    },
                )
                .tooltip(tip("見出しの取っ手で決めた幅を外し、見出しと値に合わせて詰め直します（固定した列はそのまま）"))
                .on_click(cx.listener(|me, _, _, cx| me.auto_all(cx))),
            )
            .into_any_element()
    }
}
