//! 設備を選ぶ部品（工程のまとまり → 設備 の 2 階層。40 台ほどでも探さずに選べる形）。
//!
//! 使う所は 2 つで、同じ形・同じ操作:
//! - ロット表の「通った設備」（幾つでも選べる。数は範囲のロットのうち通った数で、地の濃さの幅でも見せる）
//! - 作業実績・品質異常で見るデータ（1 つだけ。数は出さない）

use super::*;
use crate::keys::{KeySpot, Spot};

/// 前に選んだ設備の覚え（ロット表）と、その数
const P_RECENT: &str = "workRecent";
const RECENT: usize = 5;

/// 選べる物 1 つ
#[derive(Clone, Debug)]
pub(super) struct Item {
    pub id: String,
    pub label: String,
    /// 数（ロット表: 通ったロットの数）
    pub n: Option<usize>,
}

/// 工程のまとまり
#[derive(Clone, Debug)]
pub(super) struct Node {
    pub name: String,
    pub items: Vec<Item>,
}

/// 部品の様子
#[derive(Default)]
pub(super) struct MState {
    /// 選ぶ所を開いている
    pub open: bool,
    pub find: String,
    /// 開くボタンの左の端（小窓を、開いた所から右の空きに収める）
    x: Rc<std::cell::Cell<f32>>,
}

/// 通った数の棒の地（札の中で、左から数の割合だけ塗る）
const FILL: u32 = 0xc3daf4;

/// 設備の札（どこでも同じ形: 名前と数。選ぶと青地。max: 数のいちばん多い所＝札の幅いっぱい）
fn chip(id: impl Into<gpui::ElementId>, it: &Item, on: bool, max: usize) -> Stateful<Div> {
    let none = it.n == Some(0);
    let fill = it.n.filter(|_| !on && max > 0).map(|n| n as f32 / max as f32);
    div()
        .id(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(u(5.))
        .h(u(26.))
        .px(u(8.))
        .rounded(u(5.))
        .border_1()
        .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
        .bg(rgb(if on {
            pal::ACC
        } else if none {
            pal::SURFACE_2
        } else {
            pal::PANE
        }))
        .text_color(rgb(if on {
            pal::PANE
        } else if none {
            pal::SUB
        } else {
            pal::TXT
        }))
        .text_size(u(fs::MD))
        .whitespace_nowrap()
        .cursor_pointer()
        .when(!on, |d| d.hover(|s| s.border_color(rgb(pal::ACC))))
        .when(on, |d| d.font_weight(FontWeight::BOLD))
        .children(fill.map(|f| div().absolute().left_0().top_0().h_full().rounded(u(4.)).bg(rgb(FILL)).w(gpui::relative(f.min(1.)))))
        .child(div().relative().child(it.label.clone()))
        .children(
            it.n.map(|n| {
                div().relative().text_size(u(fs::XS)).text_color(rgb(if on { 0xd6e4f5 } else { pal::META })).child(fmt_n(n as u64))
            }),
        )
}

/// 添える説明の字
fn sub(t: &'static str) -> Div {
    div().min_w_0().truncate().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(t)
}

impl LotTable {
    /// 選べる設備（工程のまとまりごと）
    pub(super) fn mach_nodes(&self, cx: &App) -> Vec<Node> {
        if let Some(q) = &self.qs {
            return q.nodes.clone();
        }
        let Some(w) = &self.work else { return vec![] };
        let w = w.read(cx);
        let n = &self.walk_n.1;
        let item = |e: &String| Item { id: e.clone(), label: e.clone(), n: Some(n.get(e).copied().unwrap_or(0)) };
        w.groups.iter().map(|g| Node { name: g.0.clone(), items: g.1.iter().map(item).collect() }).collect()
    }

    /// 選んでいる設備
    pub(super) fn mach_on(&self, cx: &App) -> Vec<String> {
        match (&self.qs, &self.work) {
            (Some(q), _) => vec![q.node_id()],
            (_, Some(w)) => w.read(cx).on.clone(),
            _ => vec![],
        }
    }

    pub(super) fn mach_pick(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.qs.is_some() {
            self.mach.open = false;
            self.q_pick_node(id, cx);
        } else if let Some(w) = &self.work {
            w.update(cx, |w, cx| w.toggle(id, cx));
            // 前に選んだ物を、新しい順に覚える
            let mut old: Vec<String> = pref(cx, P_RECENT).unwrap_or_default();
            old.retain(|e| e != id);
            old.insert(0, id.into());
            old.truncate(RECENT);
            set_pref(cx, P_RECENT, old);
        }
        cx.notify();
    }

    fn mach_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let e = self.input("mc:find", &self.mach.find.clone(), "設備を探す", window, cx);
        div().w(u(170.)).flex_none().child(crate::widgets::field(&e, Input::new(&e)))
    }

    /// 探す字に当たるか（探していなければ、どれも当たる）。工程の名前でも探せる
    fn mach_hit(&self, node: &Node, it: &Item) -> bool {
        let (f, norm) = (dt_core::masters::norm(&self.mach.find), dt_core::masters::norm);
        f.is_empty() || norm(&node.name).contains(&f) || norm(&it.label).contains(&f)
    }

    /// live: 探している字に当たる（当たらない物は、矢印では止まらない）
    fn mach_chip(&self, id: String, it: &Item, on: bool, live: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let k = it.id.clone();
        let max = if it.n.is_some() { self.lots.len() } else { 0 };
        let id = SharedString::from(id);
        chip(id.clone(), it, on, max)
            .when(live, |d| d.key_spot(id, Spot::default().on(on)))
            .on_click(cx.listener(move |me, _, _, cx| me.mach_pick(&k, cx)))
    }

    /// 選ぶ所を開く・閉じるボタン（作業実績では、いま見ている工程の名前）
    fn mach_face(&self, name: String, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("mcOpen")
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .h(u(28.))
            .px(u(12.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(if open { pal::ACC } else { pal::LINE }))
            .bg(rgb(if open { pal::ACCBG } else { pal::PANE }))
            .cursor_pointer()
            .whitespace_nowrap()
            .hover(|s| s.border_color(rgb(pal::ACC)))
            .child(name)
            .child(div().text_size(u(10.)).text_color(rgb(pal::SUB)).child(if open { "▴" } else { "▾" }))
            .on_click(cx.listener(|me, _, _, cx| {
                me.mach.open = !me.mach.open;
                me.mach.find.clear();
                me.drop_inputs("mc:find");
                cx.notify();
            }))
    }

    fn mach_close(cx: &mut Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
        let me = cx.entity().downgrade();
        move |_, cx| {
            let _ = me.update(cx, |t, cx| {
                t.mach.open = false;
                cx.notify();
            });
        }
    }

    /// 帯に置く形
    pub(super) fn mach_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let nodes = self.mach_nodes(cx);
        if nodes.is_empty() {
            return None;
        }
        let on = self.mach_on(cx);
        let browse = self.qs.is_some();
        let open = self.mach.open;
        let here = nodes.iter().find(|n| n.items.iter().any(|i| on.contains(&i.id)));
        let name = match (browse, here) {
            (true, Some(n)) => n.name.clone(),
            _ if on.is_empty() || browse => "設備を選ぶ".into(),
            _ => "設備を足す".into(),
        };
        let mut face = self.mach_face(name, open, cx);
        if !browse && !open {
            face = face.tooltip(tip("選ぶと、その設備を通ったロットだけを、作業の順に並べます（表・傾向・幅位置・履歴で共通）"));
        }
        let x = self.mach.x.clone();
        let mut d = div()
            .relative()
            .flex_none()
            .child(face)
            .child(canvas(move |b, _, _| x.set(f32::from(b.origin.x)), |_, _, _, _| {}).absolute().size_full());
        if open {
            let card = self.mach_card(&nodes, window, cx);
            d = d.child(crate::widgets::dismiss(window, Self::mach_close(cx))).child(crate::widgets::float_below(false, card));
        }
        // 一覧を開かずに、同じ工程のほかの設備へ 1 手で替えられるように並べる
        let peers: Vec<_> = here
            .into_iter()
            .filter(|_| browse)
            .flat_map(|n| n.items.iter())
            .map(|it| self.mach_chip(format!("mb-p:{}", it.id), it, on.contains(&it.id), true, cx))
            .collect();
        Some(div().flex().flex_wrap().items_center().gap(u(6.)).child(d).children(peers).into_any_element())
    }

    fn mach_help(&self, cx: &App) -> &'static str {
        match (self.qs.is_some(), self.mach_on(cx).is_empty()) {
            (true, _) => "押すと、その設備の実績を開きます",
            (_, true) => "数と青い幅＝通ったロット",
            // 足す前に効き目が分かるように、ほかの工程の選びを込めた数にしてある
            _ => "数＝ほかの工程で絞った中で通ったロット",
        }
    }

    /// 小窓の中身（見出し・選ぶ面・いまの結果）
    fn mach_card(&mut self, nodes: &[Node], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let browse = self.qs.is_some();
        let n: usize = nodes.iter().map(|n| n.items.len()).sum();
        let find = self.mach_find(window, cx);
        let vs = window.viewport_size();
        // 開いた所から右の空きに収める（狭いときに、左の木まで覆わない）
        let room = (f32::from(vs.width) - self.mach.x.get() - 16.).max(600.);
        let help = self.mach_help(cx);
        div()
            .id("mcBoard")
            .occlude()
            .mt(u(4.))
            .w(px(f32::from(u(1000.)).min(room)))
            .max_h(px(f32::from(vs.height) * 0.75))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(u(10.))
            .p(u(12.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).whitespace_nowrap().child(format!("設備 {n} 台")))
                    .child(find)
                    .child(sub(help)),
            )
            .child(self.mach_flow(cx))
            .children((!browse).then(|| self.mach_result(cx)))
            .into_any_element()
    }

    /// 小窓の下: 選んだ結果（小窓を閉じなくても、効き目が分かる）
    fn mach_result(&self, cx: &mut Context<Self>) -> Div {
        let (total, hit) = (self.lots.len(), self.walk.as_ref().map_or(self.lots.len(), |k| k.len()));
        div()
            .flex()
            .items_center()
            .gap(u(10.))
            .pt(u(8.))
            .border_t_1()
            .border_color(rgb(pal::LINE2))
            .child(div().font_weight(FontWeight::BOLD).whitespace_nowrap().child(format!(
                "{} / {} ロット",
                fmt_n(hit as u64),
                fmt_n(total as u64)
            )))
            .children(
                self.work
                    .as_ref()
                    .filter(|w| w.read(cx).picked())
                    .map(|w| div().whitespace_nowrap().text_size(u(fs::SM)).child(w.read(cx).label())),
            )
            .child(sub("幾つでも選べます（同じ工程の中は「どれか」・別の工程は「どちらも」通ったロット）").flex_1())
            .child(crate::widgets::btn("mcDone", "閉じる").on_click(cx.listener(|me, _, _, cx| {
                me.mach.open = false;
                cx.notify();
            })))
    }

    /// 工程の名前（選んだ設備のある工程は青）
    fn mach_title(name: &str, has: bool) -> Div {
        div()
            .text_size(u(fs::SM))
            .font_weight(FontWeight::BOLD)
            .whitespace_nowrap()
            .text_color(rgb(if has { pal::ACC } else { pal::META }))
            .child(name.to_string())
    }

    /// 探す字に当たらない札は、並びを変えずに沈める（探しても、設備の場所が動かない）
    fn mach_items(&self, node: &Node, key: &str, on: &[String], cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let one = |it: &Item, cx: &mut Context<Self>| {
            let dim = !self.mach_hit(node, it);
            self.mach_chip(format!("{key}:{}", it.id), it, on.contains(&it.id), !dim, cx).when(dim, |d| d.opacity(0.25))
        };
        node.items.iter().map(|it| one(it, cx)).collect()
    }

    /// 面: 工程の流れ（左から右へ通る順。設備は縦に並べる）
    fn mach_flow(&self, cx: &mut Context<Self>) -> Div {
        let on = self.mach_on(cx);
        let nodes = self.mach_nodes(cx);
        let n = nodes.len();
        let cols: Vec<_> = nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                let has = node.items.iter().any(|x| on.contains(&x.id));
                let chips: Vec<_> = self.mach_items(node, "me-i", &on, cx).into_iter().map(|c| c.w_full().h(u(24.)).px(u(6.))).collect();
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(u(72.))
                    .gap(u(4.))
                    .p(u(5.))
                    .when(i > 0, |d| d.border_l_1().border_color(rgb(pal::LINE2)))
                    .when(has, |d| d.bg(rgb(pal::ACCBG)))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(Self::mach_title(&node.name, has))
                            .when(i + 1 < n, |d| d.child(div().text_size(u(fs::SM)).text_color(rgb(pal::FAINT)).child("›"))),
                    )
                    .children(chips)
            })
            .collect();
        // 工程が多くて入らないときは、次の段へ続ける
        div()
            .flex()
            .flex_wrap()
            .w_full()
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::PANE))
            .overflow_hidden()
            .children(cols)
    }

    /// 前に選んだ設備（1 手で選び直せる・2 台目も足せる）。帯が 1 段に収まる数だけ出す
    fn mach_recent(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let nodes = self.mach_nodes(cx);
        let on = self.mach_on(cx);
        let max = match (on.len(), window.viewport_size().width < u(1500.)) {
            (0, _) => RECENT,
            (1, true) => 2,
            (1 | 2, false) => 3,
            _ => 0,
        };
        let old: Vec<String> = pref(cx, P_RECENT).unwrap_or_default();
        let items: Vec<&Item> = old
            .iter()
            .filter(|e| !on.contains(e))
            .filter_map(|e| nodes.iter().flat_map(|n| &n.items).find(|i| &i.id == e))
            .take(max)
            .collect();
        if items.is_empty() {
            return None;
        }
        let chips: Vec<_> = items.into_iter().map(|it| self.mach_chip(format!("mb-r:{}", it.id), it, false, true, cx)).collect();
        Some(div().flex().flex_none().items_center().gap(u(6.)).child(sub("前に選んだ")).children(chips))
    }

    /// 撮影: 選ぶ所を開いた様子にする
    pub(super) fn mach_demo_open(&mut self, cx: &mut Context<Self>) {
        self.mach.open = true;
        cx.notify();
    }

    // ================================================================ ロット表の「通った設備」の帯

    /// 設備の履歴の条件（表・傾向・幅位置・履歴で共通）
    pub(super) fn work_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let w = self.work.clone()?;
        if self.lots.is_empty() {
            return None;
        }
        let (any, on, by_work, building, notes, err, label) = {
            let w = w.read(cx);
            (w.any?, w.on.clone(), w.by_work, w.building, w.notes.clone(), w.err.clone(), w.label())
        };
        let head = div().flex_none().text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child("通った設備");
        let frame = div().flex().flex_none().px(u(10.)).py(u(6.)).border_b_1().border_color(rgb(pal::LINE)).bg(rgb(pal::SURFACE_2));
        if !any {
            return Some(
                frame
                    .items_center()
                    .gap(u(10.))
                    .child(head)
                    .child(div().text_color(rgb(pal::SUB)).child("設備ごとの作業実績を登録すると、通った設備で絞り込み・比べられます"))
                    .child(crate::widgets::btn_mini("wkSet", "データ元を決める…").on_click(cx.listener(|_, _, _, cx| {
                        crate::views::views(cx).settings.update(cx, |s, cx| s.open_sources(cx));
                    })))
                    .into_any_element(),
            );
        }
        let total = self.lots.len();
        let (hit, have) = (self.walk.as_ref().map_or(total, |k| k.len()), self.walk_n.0);
        let picker = self.mach_bar(window, cx);
        let chips: Vec<AnyElement> = on
            .iter()
            .map(|e| {
                let k = e.clone();
                chip(SharedString::from(format!("wk-on:{e}")), &Item { id: e.clone(), label: e.clone(), n: None }, true, 0)
                    .tooltip(tip("押すと外す"))
                    .child(div().text_size(u(fs::SM)).child("×"))
                    .on_click(cx.listener(move |me, _, _, cx| me.mach_pick(&k, cx)))
                    .into_any_element()
            })
            .collect();
        let order = |id: &'static str, name: String, v: bool, help: &'static str, cx: &mut Context<Self>| {
            let w = w.clone();
            seg_btn(id, name, by_work == v).tooltip(tip(help)).on_click(cx.listener(move |_, _, _, cx| {
                w.update(cx, |w, cx| w.set_order(v, cx));
            }))
        };
        let last = on.last().cloned().unwrap_or_default();
        let mut line = div().flex().flex_wrap().items_center().gap(u(8.));
        line = line.child(head).children(picker);
        if on.is_empty() {
            let recent = self.mach_recent(window, cx);
            let short = recent.is_some();
            line = line.children(recent).child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(match short {
                true => format!("{have} / {total} ロットに実績"),
                false => format!("選ぶと、その設備を通ったロットだけを作業の順に並べます（{have} / {total} ロットに実績）"),
            }));
        } else {
            let w2 = w.clone();
            line = line
                .children(chips)
                .child(div().font_weight(FontWeight::BOLD).whitespace_nowrap().child(format!(
                    "{} / {} ロット",
                    fmt_n(hit as u64),
                    fmt_n(total as u64)
                )))
                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("並び"))
                .child(
                    seg()
                        .child(
                            order(
                                "wkByWork",
                                format!("{last} の作業順"),
                                true,
                                "選んだ設備で作業した時刻の順（いちばん後に選んだ設備の工程）",
                                cx,
                            )
                            .border_l_0(),
                        )
                        .child(order("wkByInsp", "画像検査の順".into(), false, "画像検査した時刻の順", cx)),
                )
                .child(crate::widgets::btn_mini("wkClear", "全部外す").tooltip(tip(label)).on_click(cx.listener(move |_, _, _, cx| {
                    w2.update(cx, |w, cx| w.clear(cx));
                })))
                .children(self.mach_recent(window, cx));
        }
        line = line.child(div().flex_1());
        // 表の行と列の数（見方の帯の字と同じ物を、右の端に）
        if let (LookAs::Table, Some(v)) = (self.look_as, self.view.as_ref().filter(|v| on.is_empty() || v.rows.len() != hit)) {
            line = line.child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(format!(
                "{} 行・{} 列",
                fmt_n(v.rows.len() as u64),
                v.cols.len()
            )));
        }
        if let Some((n, t)) = building {
            line = line.child(div().text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD).whitespace_nowrap().child(if t == 0 {
                "実績を確かめています".to_string()
            } else {
                format!("実績を読んでいます {n} / {t} 設備")
            }));
        }
        if let Some((n, why)) = w.read(cx).apart(self.lots.iter().map(|l| l.path.as_str())) {
            line = line.child(
                crate::widgets::flag(format!("鍵が違う実績 {n} ロット"), crate::widgets::Tone::Info).id("wkApart").tooltip(tip(why)),
            );
        }
        let bad: Vec<String> = err.into_iter().chain(notes).collect();
        if !bad.is_empty() {
            line = line.child(
                crate::widgets::flag(format!("⚠ 読めない実績 {}", bad.len()), crate::widgets::Tone::Warn)
                    .id("wkNotes")
                    .tooltip(tip(bad.join("\n"))),
            );
        }
        Some(frame.flex_col().gap(u(6.)).child(line.w_full()).into_any_element())
    }
}
