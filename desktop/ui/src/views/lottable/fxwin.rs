//! 作り方の窓（版 4.14 の lotscope/lotlist-rules.js の makeEditor: 「この列の作り方」と「読み替えルール」の 2 つの窓）。
//!
//! 読み替えルール: 上から順に見て、最初に当てはまったものを表示する。行の中は「かつ」「または」でつなげ、「かつ」が先に結ぶ。
//!   先に決めたい所は「＋ かっこ」か条件の「（ ）」でくくる。各行の「読み方」で確かめられる。
//! この列の作り方: 「組み立てる」（表示ルールと同じ組み立て。できる式を当てる）か「式を書く」（計算・文字の加工など何でも。
//!   部品から作る〈式ビルダー〉・書いている最中の候補）。当てると表示列の下書きに入る（表示列の「保存」で確定）。
//! 左の「試した結果」は、実データの先頭 12 件を一覧のセルと同じ道で評価して数える（保存しないと試せない、にしない）。
//! 選ぶ欄（列・比べ方・つなぎ・色）は、押すと出る小さな選びの一覧にした（GPUI に select が無いため。版 4.14 は <select>）。

use super::builder::{self, Spec, Term};
use super::formula::{self, Suggestion};
use super::panel::{chip_code, unsaved_ask};
use super::rules::{self, Cond, Group, Item, Rule, RuleRow, Side, COLORS, OPS, PAREN_MAX, SELF_KEY};
use super::{overlay, Act, Ask, LotTable};
use crate::keys::{KeySpot, Spot};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn, btn_mini, btn_primary, close_x, seg, seg_btn, tip};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, ClickEvent, Context, Div, Entity, FontWeight, Pixels, Point, SharedString, Subscription, Window};
use gpui_component::input::{Input, InputEvent, Textarea, TextareaState};
use std::ops::Range;

const TRY_ROWS: usize = 12;

/// 試した 1 件（当たった行・条件が見た値・出す字・色）。
type Tried = (Option<usize>, Option<String>, String, &'static str);

/// 押すと出る選びの一覧（鍵・置く所・[値, 言葉]）。
struct Pick {
    key: String,
    at: Point<Pixels>,
    opts: Vec<(String, String)>,
}

/// 作り方の窓・読み替えルールの窓の状態。
pub(super) struct FxWin {
    /// この列の作り方（false なら読み替えルール）
    fx: bool,
    column: String,
    computed: bool,
    rule_name: String,
    draft: Vec<RuleRow>,
    mode: String,
    tab: &'static str,
    written: String,
    synced: String,
    shot: String,
    show_fx: bool,
    spec: Spec,
    pick: Option<Pick>,
    ta: Option<(Entity<TextareaState>, Subscription)>,
    sugg: Option<(Range<usize>, Vec<Suggestion>)>,
    note: String,
}

impl FxWin {
    fn now(&self) -> String {
        serde_json::to_string(&(&self.draft, &self.mode, if self.fx && self.tab == "write" { self.written.as_str() } else { "" }))
            .unwrap_or_default()
    }
    fn has_self(&self) -> bool {
        !(self.fx && self.computed)
    }
    fn self_left(&self, cols: &[String]) -> Side {
        if self.has_self() {
            Side::this()
        } else {
            Side::column(cols.first().map(String::as_str).unwrap_or(""))
        }
    }
    fn blank_cond(&self, join: &str, cols: &[String]) -> Cond {
        Cond { join: join.into(), left: Some(self.self_left(cols)), op: "eq".into(), right: Some(Side::value("")), right2: None }
    }
    fn blank_row(&self, cols: &[String]) -> RuleRow {
        RuleRow { conditions: vec![Item::Cond(self.blank_cond("and", cols))], text: String::new(), color: (!self.fx).then(String::new) }
    }
    fn build_expr(&self) -> String {
        rules::formula_of(&self.draft, &self.column, self.computed).0
    }
    fn current_expr(&self) -> String {
        if !self.fx || self.tab == "build" {
            self.build_expr()
        } else {
            self.written.clone()
        }
    }
}

impl LotTable {
    /// 作り方の窓へ渡す列（元の列はその列自身を先頭に。計算列は自分を指せない〈輪になる〉ので外す）。
    fn fx_columns(&mut self) -> Vec<String> {
        let t = self.table();
        let Some(w) = &self.fx else { return vec![] };
        let all = t.all_columns();
        if w.fx {
            all.into_iter().filter(|k| *k != w.column || !w.computed).collect()
        } else {
            all
        }
    }
    /// 式で書く名前（表示名）。
    fn fx_names(&mut self) -> Vec<String> {
        let t = self.table();
        let Some(w) = &self.fx else { return vec![] };
        let mut out: Vec<String> = if w.fx && !w.computed { vec![w.column.clone()] } else { vec![] };
        out.extend(t.all_columns().into_iter().filter(|k| *k != w.column));
        out.into_iter().map(|k| t.label(&k).to_string()).collect()
    }

    pub(super) fn fx_dirty(&self, _cx: &gpui::App) -> bool {
        self.fx.as_ref().is_some_and(|w| w.now() != w.shot)
    }

    /// 作り方の窓を開く（組み立ての行は、式と合うときだけ「組み立てる」で開く）。
    pub(super) fn open_formula(&mut self, c: &str, cx: &mut Context<Self>) {
        let t = self.table();
        let computed = t.is_computed(c);
        let f = t.l.formula(c).to_string();
        let b = t.l.builds.get(c).filter(|b| !b.is_empty()).cloned();
        let names = self.fx_names_for(c, computed);
        let mut w = FxWin {
            fx: true,
            column: c.into(),
            computed,
            rule_name: String::new(),
            draft: vec![],
            mode: "raw".into(),
            tab: "build",
            written: f.clone(),
            synced: String::new(),
            shot: String::new(),
            show_fx: true,
            spec: builder::blank("calc", &names),
            pick: None,
            ta: None,
            sugg: None,
            note: String::new(),
        };
        let cols = t.all_columns();
        let from_build = b.as_ref().is_some_and(|b| rules::formula_of(b, c, computed).0 == f);
        w.draft = b.unwrap_or_else(|| vec![w.blank_row(&cols)]);
        w.tab = if !f.trim().is_empty() && !from_build { "write" } else { "build" };
        w.synced = if from_build { f } else { w.build_expr() };
        w.shot = w.now();
        self.drop_inputs("fx:");
        self.fx = Some(w);
        cx.notify();
    }

    fn fx_names_for(&mut self, c: &str, computed: bool) -> Vec<String> {
        let t = self.table();
        let mut out: Vec<String> = if computed { vec![] } else { vec![c.to_string()] };
        out.extend(t.all_columns().into_iter().filter(|k| k != c));
        out.into_iter().map(|k| t.label(&k).to_string()).collect()
    }

    /// 読み替えルールの窓を開く（name が空なら新規＝名前を聞く）。
    pub(super) fn open_rule(&mut self, name: &str, c: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() {
            self.ask = Some(Ask {
                title: "新しい表示ルール".into(),
                lines: vec!["複数の列から使い回すための名前を付けます（例: 有無フラグ、合否）".into()],
                input: None,
                buttons: vec![
                    ("作る".into(), "名前を付けて組み立てへ".into(), Act::NewRule(c.into()), true),
                    ("戻る".into(), "何もしません".into(), Act::Back, false),
                ],
            });
            cx.notify();
            return;
        }
        let cols = self.table().all_columns();
        let saved = self.st.rules.get(name).cloned();
        let mut w = FxWin {
            fx: false,
            column: c.into(),
            computed: false,
            rule_name: name.chars().take(60).collect(),
            draft: vec![],
            mode: saved.as_ref().map(|r| if r.mode == "shown" { "shown" } else { "raw" }).unwrap_or("raw").into(),
            tab: "build",
            written: String::new(),
            synced: String::new(),
            shot: String::new(),
            show_fx: false,
            spec: Spec::default(),
            pick: None,
            ta: None,
            sugg: None,
            note: String::new(),
        };
        w.draft = saved.map(|r| r.rows).filter(|r| !r.is_empty()).unwrap_or_else(|| vec![w.blank_row(&cols)]);
        w.shot = w.now();
        self.drop_inputs("fx:");
        self.fx = Some(w);
        cx.notify();
    }

    /// 撮影用: 区分の読み替えルールを作って開く。
    pub(super) fn demo_rule(&mut self, cx: &mut Context<Self>) {
        let c = self.shown_cols().get(4).cloned().unwrap_or_default();
        self.demo_rule_book();
        self.open_rule("材質の区分", &c, cx);
    }

    /// 撮影用: 作った列の作り方の窓を「≡ 保存したルール」で開く。
    pub(super) fn demo_saved_rules(&mut self, cx: &mut Context<Self>) {
        self.demo_rule_book();
        self.add_calc("材質の区分", "", None, None, cx);
        if let Some(w) = &mut self.fx {
            w.tab = "saved";
        }
        cx.notify();
    }

    fn demo_rule_book(&mut self) {
        let rows: Vec<RuleRow> = serde_json::from_value(serde_json::json!([
            {"conditions": [{"left": {"kind": "self"}, "op": "eq", "right": {"kind": "value", "value": "A5182"}},
                            {"join": "or", "items": [{"left": {"kind": "self"}, "op": "startsWith", "right": {"kind": "value", "value": "A6"}},
                                                     {"join": "and", "left": {"kind": "self"}, "op": "notEmpty"}]}],
             "text": "アルミ", "color": "ok"},
            {"conditions": [], "text": "その他", "color": "muted"}
        ]))
        .unwrap_or_default();
        self.st.rules.insert("材質の区分".into(), Rule { rows, mode: "raw".into() });
        self.st.touch();
    }

    /// 尋ねた名前で新しいルールを開く（Act::NewRule）。
    pub(super) fn new_rule(&mut self, name: &str, c: &str, cx: &mut Context<Self>) {
        let n: String = name.trim().chars().take(60).collect();
        if !n.is_empty() {
            self.open_rule(&n, c, cx);
        }
    }

    /// 列 c の作り方を下書きに入れる（build は組み立ての行・書いた式なら None）。元の列で式が空なら式を外す。
    pub(super) fn set_formula(&mut self, c: &str, formula: &str, build: Option<Vec<RuleRow>>, cx: &mut Context<Self>) {
        let calc = self.table().is_computed(c);
        self.st.stage(&self.tgt, &["formulas", "builds"], |l| {
            if !formula.trim().is_empty() || calc {
                l.formulas.insert(c.into(), formula.into());
            } else {
                l.formulas.remove(c);
            }
            match build.filter(|b| !b.is_empty()) {
                Some(b) => {
                    l.builds.insert(c.into(), b);
                }
                None => {
                    l.builds.remove(c);
                }
            }
        });
        self.rerender(cx);
    }

    /// 「当てる」（作り方）・「保存」（読み替え）。
    pub(super) fn fx_save(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(w) = &self.fx else { return true };
        if !w.fx {
            let (name, col, rule) = (w.rule_name.clone(), w.column.clone(), Rule { rows: w.draft.clone(), mode: w.mode.clone() });
            let n = rule.rows.len();
            self.put_rule(&name, rule, cx);
            self.st.stage(&self.tgt, &["rules"], |l| {
                l.rules.insert(col, name.clone());
            });
            crate::model::model(cx).update(cx, |m, cx| m.set_status(format!("表示ルール「{name}」を保存しました（{n}行）"), false, cx));
            self.rerender(cx);
            return true;
        }
        let expr = w.current_expr();
        if !expr.trim().is_empty() {
            if let Err(e) = formula::check(&expr) {
                if let Some(w) = &mut self.fx {
                    w.note = format!("式に誤りがあるので当てられません: {e}");
                }
                cx.notify();
                return false;
            }
        }
        let build = (w.tab == "build").then(|| w.draft.clone());
        let c = w.column.clone();
        self.set_formula(&c, &expr, build, cx);
        true
    }

    fn close_fx(&mut self, cx: &mut Context<Self>) {
        self.fx = None;
        self.drop_inputs("fx:");
        cx.notify();
    }

    /// × と Esc で閉じる: 直していれば聞く（「やめる」は言葉どおり捨てる）。選びの一覧が出ていれば、それだけ閉じる。
    pub(super) fn try_close_fx(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &mut self.fx else { return };
        if w.pick.is_some() || w.sugg.is_some() {
            w.pick = None;
            w.sugg = None;
            cx.notify();
            return;
        }
        if w.now() != w.shot {
            let label = if w.fx { format!("「{}」の作り方", w.column) } else { format!("表示ルール「{}」", w.rule_name) };
            self.ask = Some(unsaved_ask("窓を閉じる", vec![label], Act::FxApply, Act::FxDiscard));
        } else {
            self.close_fx(cx);
        }
        cx.notify();
    }

    pub(super) fn rule_delete_now(&mut self, name: &str, cx: &mut Context<Self>) {
        self.st.rules.remove(name);
        self.save_rules(cx);
        self.st.stage(&self.tgt, &["rules"], |l| l.rules.retain(|_, v| v != name));
        self.close_fx(cx);
        self.rerender(cx);
    }

    fn rule_usage(&mut self, name: &str) -> Vec<String> {
        let t = self.table();
        t.l.rules.iter().filter(|(_, n)| *n == name).map(|(c, _)| format!("ロット表・{}", t.label(c))).collect()
    }

    // ---------------------------------------------------------------- 組み立ての操作

    fn edit_draft(&mut self, f: impl FnOnce(&mut FxWin, &[String]), cx: &mut Context<Self>) {
        let cols = self.fx_columns();
        if let Some(w) = &mut self.fx {
            f(w, &cols);
        }
        // 行・条件の並びが変わったら欄を作り直す（場所の鍵がずれるため）
        self.drop_inputs("fx:val:");
        self.drop_inputs("fx:expr:");
        self.drop_inputs("fx:text:");
        cx.notify();
    }

    fn cond_mut<'a>(w: &'a mut FxWin, path: &str) -> Option<&'a mut Cond> {
        let (list, i) = rules::locate(&mut w.draft, path)?;
        match &mut list[i] {
            Item::Cond(c) => Some(c),
            Item::Group(_) => None,
        }
    }

    /// 選びの一覧で選んだ。
    fn fx_choose(&mut self, key: &str, v: &str, cx: &mut Context<Self>) {
        if let Some(w) = &mut self.fx {
            w.pick = None;
        }
        let parts: Vec<&str> = key.splitn(3, '|').collect();
        let (kind, path, side) = (parts[0], parts.get(1).copied().unwrap_or(""), parts.get(2).copied().unwrap_or(""));
        let v = v.to_string();
        match kind {
            "kind" => self.edit_draft(
                |w, cols| {
                    let Some(c) = Self::cond_mut(w, path) else { return };
                    let sd = match v.as_str() {
                        "column" => Side::column(cols.first().map(String::as_str).unwrap_or("")),
                        "value" => Side::value(""),
                        "calc" => Side::calc(""),
                        _ => Side::this(),
                    };
                    match side {
                        "left" => {
                            c.left = Some(sd);
                            if v == "calc" {
                                c.op = "formula".into();
                                c.right = None;
                                c.right2 = None;
                            } else if c.op == "formula" {
                                c.op = "eq".into();
                                c.right = Some(Side::value(""));
                            }
                        }
                        "right" => c.right = Some(sd),
                        _ => c.right2 = Some(sd),
                    }
                },
                cx,
            ),
            "col" => self.edit_draft(
                |w, _| {
                    if let Some(c) = Self::cond_mut(w, path) {
                        let s = match side {
                            "left" => &mut c.left,
                            "right" => &mut c.right,
                            _ => &mut c.right2,
                        };
                        if let Some(s) = s {
                            s.column = v.clone();
                        }
                    }
                },
                cx,
            ),
            "op" => self.edit_draft(
                |w, _| {
                    if let Some(c) = Self::cond_mut(w, path) {
                        c.op = v.clone();
                        if rules::no_right(&c.op) {
                            c.right = None;
                            c.right2 = None;
                        } else if c.right.is_none() {
                            c.right = Some(Side::value(""));
                        }
                        if c.op == "between" && c.right2.is_none() {
                            c.right2 = Some(Side::value(""));
                        }
                        if c.op != "between" {
                            c.right2 = None;
                        }
                    }
                },
                cx,
            ),
            "join" => self.edit_draft(
                |w, _| {
                    if let Some((list, i)) = rules::locate(&mut w.draft, path) {
                        list[i].set_join(&v);
                    }
                },
                cx,
            ),
            "color" => self.edit_draft(
                |w, _| {
                    if let Some(r) = path.parse::<usize>().ok().and_then(|i| w.draft.get_mut(i)) {
                        r.color = Some(v.clone());
                    }
                },
                cx,
            ),
            "fbcol" => {
                // 式ビルダーの項: 列か「値を打つ…」
                if let Some(w) = &mut self.fx {
                    if let Some(t) = term_mut(&mut w.spec, path) {
                        if v == "__val" {
                            t.col = None;
                        } else {
                            t.col = Some(v.clone());
                            t.val.clear();
                        }
                    }
                }
                self.drop_inputs("fx:fb:");
                cx.notify();
            }
            "fbsel" => {
                if let Some(w) = &mut self.fx {
                    set_spec(&mut w.spec, path, &v);
                }
                self.drop_inputs("fx:fb:");
                cx.notify();
            }
            _ => {}
        }
    }

    /// 入力欄の字（鍵は fx: の後ろ）。
    pub(super) fn fx_input(&mut self, k: &str, v: &str, _done: bool, _w: &mut Window, cx: &mut Context<Self>) {
        let parts: Vec<&str> = k.splitn(3, ':').collect();
        let (kind, path, side) = (parts[0], parts.get(1).copied().unwrap_or(""), parts.get(2).copied().unwrap_or(""));
        let Some(w) = &mut self.fx else { return };
        match kind {
            "val" | "expr" => {
                if let Some(c) = Self::cond_mut(w, path) {
                    let s = match side {
                        "left" => &mut c.left,
                        "right" => &mut c.right,
                        _ => &mut c.right2,
                    };
                    if let Some(s) = s {
                        if kind == "expr" {
                            s.expr = v.into();
                        } else {
                            s.value = v.into();
                        }
                    }
                }
            }
            "text" => {
                if let Some(r) = path.parse::<usize>().ok().and_then(|i| w.draft.get_mut(i)) {
                    r.text = v.into();
                }
            }
            "fb" => {
                if side == "val" {
                    if let Some(t) = term_mut(&mut w.spec, path) {
                        t.val = v.into();
                    }
                } else {
                    set_spec(&mut w.spec, path, v);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// 書いた式の欄（複数行）。打つと候補（関数・列名）を出す。
    fn fx_textarea(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<TextareaState>> {
        let w = self.fx.as_mut()?;
        if let Some((e, _)) = &w.ta {
            return Some(e.clone());
        }
        let init = w.written.clone();
        let e = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder("例: [製造板厚] * [幅]　／　if([数量] > 100, '大', '小')");
            s.set_value(init, window, cx);
            s
        });
        let sub = cx.subscribe_in(&e, window, |this, s, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let (v, cur) = (s.read(cx).value().to_string(), s.read(cx).cursor());
                let names = this.fx_names();
                if let Some(w) = &mut this.fx {
                    w.written = v.clone();
                    w.sugg = formula::suggest(&v, cur, &names);
                }
                cx.notify();
            }
        });
        w.ta = Some((e.clone(), sub));
        Some(e)
    }

    fn set_written(&mut self, s: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(w) = &mut self.fx {
            w.written = s.clone();
            w.sugg = None;
            if let Some((e, _)) = &w.ta {
                e.update(cx, |st, cx| {
                    st.set_value(s, window, cx);
                    st.focus(window, cx);
                });
            }
        }
        cx.notify();
    }

    /// 保存したルール（LotScope の「≡ 保存したルール」）: カードを押すと、そのルールを組み立てに入れる
    fn render_saved_rules(&mut self, t: &super::columns::Table, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().gap(u(8.));
        if self.st.rules.is_empty() {
            list = list.child(
                div()
                    .p(u(12.))
                    .rounded(u(6.))
                    .bg(rgb(pal::SURFACE_2))
                    .text_color(rgb(pal::SUB))
                    .child("まだ保存したルールがありません。列の「読み替え」か、下の「新しいルールを作る」で作れます。"),
            );
        }
        let book: Vec<(String, Rule)> = self.st.rules.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (i, (name, r)) in book.iter().enumerate() {
            let outs: Vec<String> = r.rows.iter().map(|x| x.text.clone()).filter(|x| !x.is_empty()).take(4).collect();
            let conds = r.rows.iter().filter(|x| !x.is_default()).count();
            let used = self.rule_usage(name);
            let first = r
                .rows
                .iter()
                .find(|x| !x.is_default())
                .map(|x| rules::read_of(&x.conditions, "この列", &|c| t.label(c).to_string()))
                .unwrap_or_default();
            let (n, rr) = (name.clone(), r.clone());
            list = list.child(
                div()
                    .id(("fxSaved", i))
                    .key_spot(("fxSaved", i), Spot::default())
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .px(u(14.))
                    .py(u(10.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(pal::ACC)).bg(rgb(pal::ACCBG)))
                    .tooltip(tip("押すと、このルールを「組み立てる」に入れます（当てると、この列の値になります）"))
                    .on_click(cx.listener(move |this, _, _, cx| this.use_saved_rule(&n, &rr, cx)))
                    .child(div().flex_none().text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD).child("≡"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(u(2.))
                            .child(div().font_weight(FontWeight::BOLD).child(name.clone()))
                            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).truncate().child(format!(
                                "条件 {conds} 段{}{}",
                                if first.is_empty() { String::new() } else { format!("（1 段目: {first}）") },
                                if outs.is_empty() { String::new() } else { format!(" → {}", outs.join("・")) }
                            ))),
                    )
                    .child(div().flex_none().text_size(u(fs::SM)).text_color(rgb(pal::FAINT)).child(if used.is_empty() {
                        "使っていない".to_string()
                    } else {
                        format!("{} 列で使用", used.len())
                    })),
            );
        }
        list = list.child(
            div()
                .id("fxSavedNew")
                .key_spot("fxSavedNew", Spot::default())
                .flex()
                .items_center()
                .justify_center()
                .py(u(8.))
                .rounded(u(6.))
                .border_1()
                .border_dashed()
                .border_color(rgb(pal::ACC))
                .text_color(rgb(pal::ACC))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(pal::ACCBG)))
                .on_click(cx.listener(|this, _, w, cx| this.set_tab("build", false, w, cx)))
                .child("＋ 新しいルールを作る…（組み立てるで作り、ルールとして保存できます）"),
        );
        list.into_any_element()
    }

    /// 保存したルールを組み立てに入れる（条件が見る値の決まり〈元のデータ・表示の値〉も合わせる）
    /// 「この列」はこの窓では作る列そのもの（空）になるので、ルールを読み替えに使っている列へ置き換える。
    /// 使っている列が無いときは残し、比べる列を選び直すよう伝える
    fn use_saved_rule(&mut self, name: &str, r: &Rule, cx: &mut Context<Self>) {
        let t = self.table();
        let used = t.l.rules.iter().find(|(_, n)| *n == name).map(|(c, _)| c.clone());
        let mut rows = r.rows.clone();
        let note = match (rules::uses_self(&rows), &used) {
            (false, _) => format!("ルール「{name}」を組み立てに入れました。「当てる」でこの列の値になります"),
            (true, Some(c)) => {
                rules::bind_self(&mut rows, c);
                format!("ルール「{name}」を組み立てに入れました（「この列」は、このルールを使っている「{}」で比べます）", t.label(c))
            }
            (true, None) => {
                format!("ルール「{name}」を組み立てに入れました。「この列」で比べている所は、比べる列を選び直してください")
            }
        };
        let Some(w) = &mut self.fx else { return };
        if !rows.is_empty() {
            w.draft = rows;
        }
        w.mode = if r.mode == "shown" { "shown" } else { "raw" }.into();
        w.tab = "build";
        w.note = note;
        self.drop_inputs("fx:val:");
        cx.notify();
    }

    fn set_tab(&mut self, t: &'static str, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &mut self.fx else { return };
        if !w.fx || (t == w.tab && !force) {
            return;
        }
        if t == "write" && !force {
            // 組み立てを変えていたら、その式を書く欄へ（書いた式を直していなければ置き換える）
            let e = w.build_expr();
            if w.written.trim().is_empty() || (e != w.synced && w.written == w.synced) {
                w.written = e.clone();
            }
            w.synced = e;
        }
        w.tab = t;
        let s = w.written.clone();
        if t == "write" {
            self.set_written(s, window, cx);
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- 試した結果

    /// 実データの先頭 12 件（(当たった行, 条件が見た値, 出す字, 色)）。行ごとに当たった数も返す。
    fn recount(&mut self) -> (Vec<Tried>, Vec<usize>) {
        let t = self.table();
        let rows: Vec<_> = self.rows_all().into_iter().take(TRY_ROWS).collect();
        let Some(w) = &self.fx else { return (vec![], vec![]) };
        let mut hits = vec![0; w.draft.len()];
        let mut out = vec![];
        let c = w.column.as_str();
        if w.fx {
            let expr = w.current_expr();
            let cc = if expr.trim().is_empty() { None } else { formula::compiled(&expr) };
            for r in &rows {
                let fr = t.base_row(r, Some(c));
                let hit = if w.tab == "build" { rules::match_rows(&w.draft, &fr, c).map(|x| x.0) } else { None };
                if let Some(i) = hit {
                    hits[i] += 1;
                }
                let seen = (!w.computed).then(|| r.vals.get(c).cloned().unwrap_or_default());
                let v = match &cc {
                    Some(cc) => formula::text_of(&cc.run(&fr)),
                    None if expr.trim().is_empty() => seen.clone().unwrap_or_default(),
                    None => String::new(),
                };
                out.push((hit, seen, v, ""));
            }
        } else {
            let shown = w.mode == "shown";
            for r in &rows {
                let vr = t.rule_row(r, c, shown);
                let hit = rules::match_rows(&w.draft, &vr, c).map(|x| x.0);
                if let Some(i) = hit {
                    hits[i] += 1;
                }
                let seen = formula::text_of(&vr(SELF_KEY));
                let o = t.cell_with(c, r, Some((&w.draft, shown)));
                out.push((hit, Some(seen), o.text, o.color));
            }
        }
        (out, hits)
    }

    // ---------------------------------------------------------------- 描く

    pub(super) fn render_fx(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.fx.as_ref()?;
        let t = self.table();
        let cols = self.fx_columns();
        let (picked, hits) = self.recount();
        let w = self.fx.as_ref()?;
        let (fx, tab, column, computed) = (w.fx, w.tab, w.column.clone(), w.computed);
        let label_of = |k: &str| if t.label(k) != k { format!("{}（{k}）", t.label(k)) } else { k.to_string() };
        let vs = window.viewport_size();
        let (ww, hh) = (
            (f32::from(vs.width) - 40.).min(if fx { 1240. } else { 1180. }),
            (f32::from(vs.height) - 40.).min(if fx { 780. } else { 760. }),
        );
        let title = if fx { format!("「{}」の作り方", t.label(&column)) } else { format!("表示ルール「{}」", w.rule_name) };
        let usage = if fx {
            if computed {
                "式で作る列（元のデータに無い列。並べ替えもできます）。組み立てるか、式を書いて作ります".to_string()
            } else {
                "元のデータの値を、組み立てた式・書いた式で作り替えます".into()
            }
        } else {
            let name = w.rule_name.clone();
            let used = self.rule_usage(&name);
            if used.is_empty() {
                "まだどの列でも使っていません".into()
            } else {
                format!(
                    "使っている列: {}{}（直すと全部に効きます）",
                    used.iter().take(4).cloned().collect::<Vec<_>>().join("、"),
                    if used.len() > 4 { format!(" ほか{}件", used.len() - 4) } else { String::new() }
                )
            }
        };
        let w = self.fx.as_ref()?;

        // ---- 左: 試した結果
        let hit_n = picked.iter().filter(|p| p.0.is_some()).count();
        let show_hits = !fx || tab == "build";
        let cap = if fx {
            format!(
                "{}先頭{}件・{}の結果",
                if !computed { format!("{} の", label_of(&column)) } else { String::new() },
                picked.len(),
                if tab == "build" { "組み立てた式" } else { "書いた式" }
            )
        } else {
            format!(
                "{} の先頭{}件・{}で比べています",
                label_of(&column),
                picked.len(),
                if w.mode == "shown" { "表示の値" } else { "元のデータ" }
            )
        };
        let mut tries = div().flex().flex_col().gap(u(2.));
        if picked.is_empty() {
            tries = tries.child(div().text_color(rgb(pal::SUB)).child("データがありません"));
        }
        for (k, (hit, seen, out, color)) in picked.iter().enumerate() {
            let seen = match seen {
                None => format!("{}件目", k + 1),
                Some(s) if s.is_empty() => "（空欄）".into(),
                Some(s) => s.clone(),
            };
            tries = tries.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .py(u(2.))
                    .border_b_1()
                    .border_color(rgb(pal::LINE2))
                    .text_size(u(fs::SM))
                    .when(show_hits && hit.is_none(), |d| d.text_color(rgb(pal::SUB)))
                    .child(div().max_w(u(110.)).truncate().child(chip_code(seen)))
                    .child("→")
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .when(*color == "ok", |d| d.text_color(rgb(pal::OK)))
                            .when(*color == "ng", |d| d.text_color(rgb(pal::NG)))
                            .when(*color == "warn", |d| d.text_color(rgb(pal::WARN_INK)))
                            .when(*color == "muted", |d| d.text_color(rgb(pal::SUB)))
                            .child(if out.is_empty() { "（空欄）".to_string() } else { out.clone() }),
                    )
                    .when(show_hits, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(u(fs::XS))
                                .text_color(rgb(if hit.is_some() { pal::ACC } else { pal::FAINT }))
                                .child(match hit {
                                    Some(i) => format!("{}行目", i + 1),
                                    None => "当てはまらず".into(),
                                }),
                        )
                    }),
            );
        }
        let aside = div()
            .id("lrTry")
            .flex()
            .flex_col()
            .gap(u(6.))
            .w(u(300.))
            .flex_none()
            .p(u(12.))
            .bg(rgb(pal::SURFACE_2))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .overflow_y_scroll()
            .child(div().font_weight(FontWeight::BOLD).child("試した結果"))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(cap))
            .when(show_hits, |d| {
                d.child(
                    div()
                        .flex()
                        .gap(u(8.))
                        .text_size(u(fs::SM))
                        .child(div().text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD).child(format!("当てはまった {hit_n}件")))
                        .child(div().text_color(rgb(pal::SUB)).child(format!("当てはまらない {}件", picked.len() - hit_n))),
                )
            })
            .child(tries);

        // ---- 真ん中: 組み立てる｜式を書く
        let mut main = div().id("lrMain").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().p(u(12.)).gap(u(10.));
        if fx {
            let mut tabs = div().flex().gap(u(6.));
            for (k, n, sub) in [
                ("build", "組み立てる", "条件で分ける（表示ルールと同じ組み立て）"),
                ("write", "式を書く", "計算・文字の加工など何でも"),
                ("saved", "≡ 保存したルール", "登録したルールで列を作る"),
            ] {
                let on = tab == k;
                tabs = tabs.child(
                    div()
                        .id(SharedString::from(format!("tab:{k}")))
                        .key_spot(SharedString::from(format!("tab:{k}")), Spot::default())
                        .flex()
                        .flex_col()
                        .px(u(14.))
                        .py(u(6.))
                        .rounded(u(6.))
                        .border_1()
                        .cursor_pointer()
                        .when(on, |d| d.bg(rgb(pal::ACCBG)).border_color(rgb(pal::ACC)).text_color(rgb(pal::ACC)))
                        .when(!on, |d| d.border_color(rgb(pal::LINE)).hover(|s| s.bg(rgb(pal::SURFACE_4))))
                        .on_click(cx.listener(move |this, _, w, cx| this.set_tab(k, false, w, cx)))
                        .child(div().font_weight(FontWeight::BOLD).child(n))
                        .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(sub)),
                );
            }
            main = main.child(tabs);
        }
        if !fx || tab == "build" {
            for e in self.render_build(&t, &cols, &hits, window, cx) {
                main = main.child(e);
            }
        } else if tab == "saved" {
            main = main.child(self.render_saved_rules(&t, cx));
        } else {
            for e in self.render_write(&t, window, cx) {
                main = main.child(e);
            }
        }

        // ---- 下
        let w = self.fx.as_ref()?;
        let rname = w.rule_name.clone();
        let saved_rule = self.st.rules.contains_key(&rname);
        let note = w.note.clone();
        let foot = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(12.))
            .py(u(8.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .when(fx && !computed && t.l.has_formula(&column), |d| {
                let c = column.clone();
                d.child(
                    btn("lrClear", "式を外す（元の値に戻す）")
                        .text_color(rgb(pal::DANGER))
                        .tooltip(tip("この列の式を外し、元のデータの値をそのまま出します"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_fx(cx);
                            this.set_formula(&c, "", None, cx);
                        })),
                )
            })
            .when(!fx && saved_rule, |d| {
                d.child(btn("lrDelete", "このルールを削除").text_color(rgb(pal::DANGER)).on_click(cx.listener(move |this, _, _, cx| {
                    let used = this.rule_usage(&rname);
                    let mut lines = vec![format!("表示ルール「{rname}」を削除します。")];
                    if !used.is_empty() {
                        lines.push(format!("いま {}件の列で使っています。消すと、その列は元の値のまま表示されます。", used.len()));
                    }
                    lines.push("よろしいですか？".into());
                    this.ask = Some(Ask {
                        title: "表示ルールを削除".into(),
                        lines,
                        input: None,
                        buttons: vec![
                            ("削除する".into(), "元に戻せません".into(), Act::RuleDelete(rname.clone()), true),
                            ("戻る".into(), "何もしません".into(), Act::Back, false),
                        ],
                    });
                    cx.notify();
                })))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(u(fs::SM))
                    .text_color(rgb(if note.is_empty() { pal::SUB } else { pal::DANGER }))
                    .child(if !note.is_empty() {
                        note
                    } else if fx {
                        "当てると一覧に出ます。表示列の設定の「保存」で確定します".into()
                    } else {
                        String::new()
                    }),
            )
            .child(btn("lrCancel", "やめる").on_click(cx.listener(|this, _, _, cx| this.close_fx(cx))))
            .child(btn_primary("lrSave", if fx { "当てる" } else { "保存" }).on_click(cx.listener(|this, _, w, cx| {
                if this.fx_save(w, cx) {
                    this.close_fx(cx);
                }
            })));

        let body = div()
            .flex()
            .flex_col()
            .w(px(ww))
            .h(px(hh - 50.))
            .child(
                div()
                    .px(u(14.))
                    .py(u(4.))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .border_b_1()
                    .border_color(rgb(pal::LINE2))
                    .child(usage),
            )
            .child(div().flex().flex_1().min_h_0().child(aside).child(main))
            .child(foot);
        let card = crate::widgets::dialog_frame(
            title,
            if fx { "この列の作り方" } else { "読み替えルール" },
            vec![],
            close_x("lrClose").on_click(cx.listener(|this, _, w, cx| this.try_close_fx(w, cx))),
            body,
        );
        let pick = self.render_pick(cx);
        Some(div().child(overlay("lrPanel", card, 2, window, cx)).children(pick).into_any_element())
    }

    fn render_build(
        &mut self,
        t: &super::columns::Table,
        cols: &[String],
        hits: &[usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let w = self.fx.as_ref().expect("fx");
        let fx = w.fx;
        let lead = if fx {
            "上から順に見て、最初に当てはまった行の値を出します。行の中は「かつ」「または」でつなげ、「かつ」が先に結びます。先に決めたい所は「＋ かっこ」でくくります。組み立てた物は下の「できる式」になり、「当てる」とこの列の式になります。"
        } else {
            "上から順に見て、最初に当てはまったものを表示します。行の中は「かつ」「または」でつなげ、「かつ」が先に結びます（A かつ B または C ＝（A かつ B）または C）。先に決めたい所は「＋ かっこ」か条件の「（ ）」でくくります（A かつ（B または C））。各行の「読み方」で確かめられます。"
        };
        let mut out: Vec<AnyElement> = vec![div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(lead).into_any_element()];
        if !fx {
            let mode = w.mode.clone();
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(div().text_size(u(fs::SM)).font_weight(FontWeight::BOLD).child("列の値"))
                    .child(
                        seg()
                            .child(seg_btn("lrRaw", "元のデータ", mode == "raw").border_l_0().on_click(cx.listener(|this, _, _, cx| {
                                if let Some(w) = &mut this.fx {
                                    w.mode = "raw".into();
                                }
                                cx.notify();
                            })))
                            .child(seg_btn("lrShown", "表示の値", mode == "shown").on_click(cx.listener(|this, _, _, cx| {
                                if let Some(w) = &mut this.fx {
                                    w.mode = "shown".into();
                                }
                                cx.notify();
                            }))),
                    )
                    .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(if mode == "shown" {
                        "この列も他の列も、作り方の式→値の整え方の後の値で比べます"
                    } else {
                        "この列も他の列も、処理する前のデータで比べます（式の列は式の結果）"
                    }))
                    .into_any_element(),
            );
        }
        if fx && w.tab == "build" && !w.written.trim().is_empty() && w.written != w.synced {
            out.push(
                div()
                    .p(u(8.))
                    .rounded(u(4.))
                    .bg(rgb(pal::AMBER_SOFT))
                    .text_color(rgb(pal::AMBER_INK))
                    .text_size(u(fs::SM))
                    .child("「式を書く」の式は、組み立てに戻せません。ここで「当てる」と、組み立てた式で置き換わります（書いた式を使うなら「式を書く」で当ててください）。")
                    .into_any_element(),
            );
        }
        let n = w.draft.len();
        let has_default = w.draft.iter().any(RuleRow::is_default);
        if n == 0 {
            out.push(div().text_color(rgb(pal::SUB)).child("「＋ 行を追加」から作ります。").into_any_element());
        }
        for ri in 0..n {
            out.push(self.render_rule_row(ri, t, cols, hits, window, cx));
        }
        out.push(
            div()
                .flex()
                .gap(u(8.))
                .child(btn("lrAddRow", "＋ 行を追加").on_click(cx.listener(|this, _, _, cx| {
                    this.edit_draft(
                        |w, cols| {
                            let r = w.blank_row(cols);
                            w.draft.push(r);
                        },
                        cx,
                    )
                })))
                .child(
                    btn("lrAddDef", "＋ どれにも当てはまらないとき")
                        .when(has_default, |d| {
                            d.opacity(0.45).tooltip(tip(
                                "「どれにも当てはまらないとき」は1つだけです（2つ目は上のものに遮られて、決して使われません）",
                            ))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !has_default {
                                this.edit_draft(
                                    |w, _| {
                                        w.draft.push(RuleRow { conditions: vec![], text: String::new(), color: (!w.fx).then(String::new) })
                                    },
                                    cx,
                                )
                            }
                        })),
                )
                .when(!fx, |d| {
                    d.child(
                        btn("lrToFx", "式にする")
                            .tooltip(tip("このルールと同じ意味の式を作ります。「この列の作り方」にそのまま使えます"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(w) = &mut this.fx {
                                    w.show_fx = !w.show_fx;
                                }
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        );
        // できる式
        let w = self.fx.as_ref().expect("fx");
        if w.show_fx {
            let (expr, notes) = if fx {
                rules::formula_of(&w.draft, &w.column, w.computed)
            } else {
                rules::to_formula(&w.draft, &w.column, None, w.mode == "shown")
            };
            let chk = formula::check(&expr);
            let c = w.column.clone();
            let expr2 = expr.clone();
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .p(u(10.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::SURFACE_2))
                    .child(
                        div()
                            .flex()
                            .gap(u(8.))
                            .items_center()
                            .child(div().font_weight(FontWeight::BOLD).child(if fx { "できる式" } else { "このルールと同じ意味の式" }))
                            .child(
                                div()
                                    .text_size(u(fs::SM))
                                    .text_color(rgb(pal::SUB))
                                    .child("行＝if の入れ子（上から順）・条件＝and／or（and が先・かっこは中が先）・どれにも当てはまらないとき＝最後の値"),
                            ),
                    )
                    .child(div().p(u(8.)).rounded(u(4.)).bg(rgb(pal::PANE)).border_1().border_color(rgb(pal::LINE)).font_family(crate::theme::mono_font()).text_size(u(fs::SM)).child(expr.clone()))
                    .child(div().text_size(u(fs::SM)).text_color(rgb(if chk.is_ok() { pal::OK_INK } else { pal::DANGER })).child(match &chk {
                        Ok(_) => format!("使える式です（{}字）", formula::len16(&expr)),
                        Err(e) => e.clone(),
                    }))
                    .children(notes.into_iter().map(|n| div().text_size(u(fs::SM)).text_color(rgb(pal::WARN_INK)).child(format!("・{n}"))))
                    .child(
                        div()
                            .flex()
                            .gap(u(6.))
                            .child(btn_mini("lrFxCopy", "コピー").on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(expr2.clone()));
                                if let Some(w) = &mut this.fx {
                                    w.note = String::new();
                                }
                                crate::model::model(cx).update(cx, |m, cx| m.set_status("式をコピーしました", false, cx));
                            })))
                            .when(fx, |d| {
                                let e = expr.clone();
                                d.child(btn_mini("lrFxEdit", "式を書く で直す").tooltip(tip("この式を「式を書く」で続けて直します（直した式は組み立てに戻せません）")).on_click(
                                    cx.listener(move |this, _, w, cx| {
                                        if let Some(x) = &mut this.fx {
                                            x.written = e.clone();
                                            x.synced = e.clone();
                                        }
                                        this.set_tab("write", true, w, cx);
                                    }),
                                ))
                            })
                            .when(!fx && chk.is_ok(), |d| {
                                let e = expr.clone();
                                d.child(btn_mini("lrFxPut", "「この列の作り方」にする").on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_formula(&c, &e, None, cx);
                                    crate::model::model(cx).update(cx, |m, cx| {
                                        m.set_status("「この列の作り方」にしました（表示列の設定で「保存」すると確定します）", false, cx)
                                    });
                                })))
                            }),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    fn render_rule_row(
        &mut self,
        ri: usize,
        t: &super::columns::Table,
        cols: &[String],
        hits: &[usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let w = self.fx.as_ref().expect("fx");
        let row = w.draft[ri].clone();
        let (fx, n) = (w.fx, w.draft.len());
        let def = row.is_default();
        let dead = w.draft[..ri].iter().any(RuleRow::is_default);
        let stat = if dead {
            "この上に「どれにも当てはまらないとき」があるため、ここへは決して来ません".to_string()
        } else {
            match hits.get(ri) {
                Some(0) => "試したデータでは1件も当たりませんでした（データ側に無いだけかもしれません）".into(),
                Some(k) => format!("試したデータのうち {k}件がこの行になりました"),
                None => String::new(),
            }
        };
        let has_self = w.has_self();
        let self_label =
            if t.label(&w.column) != w.column { format!("{}（{}）", t.label(&w.column), w.column) } else { w.column.clone() };
        let label_of = |k: &str| if t.label(k) != k { format!("{}（{k}）", t.label(k)) } else { k.to_string() };
        let read = (!def).then(|| rules::read_of(&row.conditions, &self_label, &label_of));
        let conds: AnyElement = if def {
            div().font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child("どれにも当てはまらないとき").into_any_element()
        } else {
            self.render_items(&row.conditions, &ri.to_string(), true, t, cols, window, cx)
        };
        let text_in = self.input(
            &format!("fx:text:{ri}"),
            &row.text,
            if has_self {
                "元の値のまま（=で始めると式）"
            } else {
                "空欄（=で始めると式。例: =[重量] / [板幅]）"
            },
            window,
            cx,
        );
        let color = row.color.clone().unwrap_or_default();
        let color_label = COLORS.iter().find(|c| c.0 == color).map(|c| c.1).unwrap_or("色なし");
        let rank = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(u(2.))
            .w(u(28.))
            .flex_none()
            .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child((ri + 1).to_string()))
            .child(arrow_btn(("lrUp", ri), "▲", ri > 0, "1つ上へ").on_click(cx.listener(move |this, _, _, cx| {
                this.edit_draft(
                    |w, _| {
                        if ri > 0 {
                            w.draft.swap(ri, ri - 1)
                        }
                    },
                    cx,
                )
            })))
            .child(arrow_btn(("lrDn", ri), "▼", ri + 1 < n, "1つ下へ").on_click(cx.listener(move |this, _, _, cx| {
                this.edit_draft(
                    |w, _| {
                        if ri + 1 < w.draft.len() {
                            w.draft.swap(ri, ri + 1)
                        }
                    },
                    cx,
                )
            })));
        let then = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child(if fx { "→ 値" } else { "→ 表示" }))
            .child(div().w(u(240.)).child(crate::widgets::field(&text_in, Input::new(&text_in))))
            .when(!fx, |d| {
                let b = self.pick_btn(
                    &format!("color|{ri}"),
                    color_label,
                    COLORS.iter().map(|c| (c.0.to_string(), c.1.to_string())).collect(),
                    cx,
                );
                // 色の選びは、その色で書く（色名も書くので色だけで分けない）
                d.child(b)
            })
            .when(!def, |d| d.children(self.add_buttons(&ri.to_string(), 0, cx)))
            .child(btn_mini(("lrRowDel", ri), "×").tooltip(tip("この行を消す")).on_click(cx.listener(move |this, _, _, cx| {
                this.edit_draft(
                    |w, _| {
                        w.draft.remove(ri);
                    },
                    cx,
                )
            })));
        div()
            .flex()
            .gap(u(8.))
            .p(u(10.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .when(def, |d| d.bg(rgb(pal::SURFACE_2)))
            .when(dead, |d| d.opacity(0.6))
            .child(rank)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(u(6.))
                    .child(conds)
                    .children(read.filter(|r| !r.is_empty()).map(|r| {
                        div()
                            .flex()
                            .gap(u(6.))
                            .text_size(u(fs::SM))
                            .child(div().flex_none().font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child("読み方"))
                            .child(div().min_w_0().child(r))
                    }))
                    .child(then)
                    .when(!stat.is_empty(), |d| {
                        d.child(div().text_size(u(fs::SM)).text_color(rgb(if dead { pal::DANGER } else { pal::SUB })).child(stat))
                    }),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_items(
        &mut self,
        items: &[Item],
        base: &str,
        top: bool,
        t: &super::columns::Table,
        cols: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut out = div().flex().flex_col().gap(u(4.));
        for (i, it) in items.iter().enumerate() {
            let p = format!("{base}.{i}");
            out = out.child(match it {
                Item::Group(g) => self.render_group(g, &p, i, top, t, cols, window, cx),
                Item::Cond(c) => self.render_cond(c, &p, i, top, t, cols, window, cx),
            });
        }
        out.into_any_element()
    }

    fn join_el(&self, join: &str, path: &str, i: usize, top: bool, cx: &mut Context<Self>) -> AnyElement {
        if i == 0 {
            return div()
                .w(u(64.))
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(pal::SUB))
                .child(if top { "もし" } else { "" })
                .into_any_element();
        }
        let or = join == "or";
        div()
            .w(u(64.))
            .flex_none()
            .child(self.pick_btn(
                &format!("join|{path}"),
                if or { "または" } else { "かつ" },
                vec![("and".into(), "かつ".into()), ("or".into(), "または".into())],
                cx,
            ))
            .into_any_element()
    }

    fn add_buttons(&self, path: &str, depth: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut v = vec![];
        for (k, label, join, paren, why) in [
            ("and", "＋ かつ", "and", false, "前と両方当てはまるときだけ、にします"),
            ("or", "＋ または", "or", false, "別のまとまりを足します。どれかのまとまりが当てはまればよい"),
            ("paren", "＋ かっこ", "and", true, "かっこを足します。かっこの中を先に決めます（例: A かつ（B または C））"),
        ] {
            if paren && depth >= PAREN_MAX {
                continue;
            }
            let p = path.to_string();
            v.push(
                btn_mini(SharedString::from(format!("add:{k}:{path}")), label)
                    .tooltip(tip(why))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let p = p.clone();
                        this.edit_draft(
                            |w, cols| {
                                let c = w.blank_cond(if paren { "and" } else { join }, cols);
                                let item = if paren {
                                    Item::Group(Group { join: join.into(), items: vec![Item::Cond(c)] })
                                } else {
                                    Item::Cond(c)
                                };
                                if let Some(list) = rules::list_at(&mut w.draft, &p) {
                                    list.push(item);
                                }
                            },
                            cx,
                        )
                    }))
                    .into_any_element(),
            );
        }
        v
    }

    #[allow(clippy::too_many_arguments)]
    fn render_group(
        &mut self,
        g: &Group,
        path: &str,
        i: usize,
        top: bool,
        t: &super::columns::Table,
        cols: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let d = rules::depth_of(path);
        let (p1, p2) = (path.to_string(), path.to_string());
        let body = self.render_items(&g.items, path, false, t, cols, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(u(4.))
            .p(u(6.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(if i > 0 && g.join == "or" { pal::AMBER } else { pal::LINE }))
            .bg(rgb([0xf6f9fb, 0xeef3f8, 0xe6edf5, 0xdfe7f1][d.min(3)]))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(self.join_el(&g.join, path, i, top, cx))
                    .child(div().font_weight(FontWeight::BOLD).child("（ かっこ"))
                    .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("中を先に決めます"))
                    .child(div().flex_1())
                    .child(
                        btn_mini(SharedString::from(format!("unwrap:{path}")), "かっこを外す")
                            .tooltip(tip("かっこだけを外します（中の条件は残ります）"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let p = p1.clone();
                                this.edit_draft(
                                    |w, _| {
                                        if let Some((list, i)) = rules::locate(&mut w.draft, &p) {
                                            if let Item::Group(g) = list.remove(i) {
                                                let j = if g.join.is_empty() { "and".to_string() } else { g.join.clone() };
                                                for (k, mut x) in g.items.into_iter().enumerate() {
                                                    if k == 0 {
                                                        x.set_join(&j);
                                                    }
                                                    list.insert(i + k, x);
                                                }
                                            }
                                        }
                                    },
                                    cx,
                                )
                            })),
                    )
                    .child(btn_mini(SharedString::from(format!("gdel:{path}")), "×").tooltip(tip("かっこを中の条件ごと消す")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let p = p2.clone();
                            this.edit_draft(|w, _| del_at(w, &p), cx)
                        }),
                    )),
            )
            .child(div().pl(u(16.)).child(body))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .pl(u(16.))
                    .children(self.add_buttons(path, d + 1, cx))
                    .child(div().flex_1())
                    .child("）"),
            )
            .into_any_element()
    }

    /// 条件の片側（種類の選び＋中身）。
    #[allow(clippy::too_many_arguments)]
    fn side_el(
        &mut self,
        sd: Option<&Side>,
        which: &str,
        path: &str,
        t: &super::columns::Table,
        cols: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let w = self.fx.as_ref().expect("fx");
        let has_self = w.has_self();
        let selfc = w.column.clone();
        let kind = sd.map(|s| s.kind.as_str()).filter(|k| !k.is_empty()).unwrap_or(if which == "left" {
            if has_self {
                "self"
            } else {
                "column"
            }
        } else {
            "value"
        });
        let kinds: Vec<(String, String)> = if which == "left" {
            let mut v = vec![];
            if has_self {
                v.push(("self".into(), "この列".into()));
            }
            v.push(("column".into(), "他の列".into()));
            v.push(("calc".into(), "式".into()));
            v
        } else {
            vec![("value".into(), "固定値".into()), ("column".into(), "他の列".into()), ("calc".into(), "式".into())]
        };
        let kl = kinds.iter().find(|k| k.0 == kind).map(|k| k.1.clone()).unwrap_or_default();
        let label_of = |k: &str| if t.label(k) != k { format!("{}（{k}）", t.label(k)) } else { k.to_string() };
        let mut v = vec![self.pick_btn(&format!("kind|{path}|{which}"), &kl, kinds, cx)];
        match kind {
            "column" => {
                let cur = sd.map(|s| s.column.clone()).unwrap_or_default();
                let opts = cols.iter().map(|c| (c.clone(), label_of(c))).collect();
                v.push(self.pick_btn(
                    &format!("col|{path}|{which}"),
                    &if cur.is_empty() { "（列を選ぶ）".into() } else { label_of(&cur) },
                    opts,
                    cx,
                ));
            }
            "value" => {
                let e = self.input(&format!("fx:val:{path}:{which}"), sd.map(|s| s.value.as_str()).unwrap_or(""), "値", window, cx);
                v.push(div().w(u(150.)).child(crate::widgets::field(&e, Input::new(&e))).into_any_element());
            }
            "calc" => {
                let expr = sd.map(|s| s.expr.clone()).unwrap_or_default();
                let e = self.input(
                    &format!("fx:expr:{path}:{which}"),
                    &expr,
                    if which == "left" {
                        "例: extract([この列],'[0-9]+') > 100 and [区分] <> 'X'"
                    } else {
                        "extract([この列],'[0-9]+')"
                    },
                    window,
                    cx,
                );
                let why =
                    if expr.trim().is_empty() { Some("式を入れてください".to_string()) } else { formula::check(&expr).err() };
                v.push(
                    div()
                        .flex()
                        .flex_col()
                        .w(u(300.))
                        .child(crate::widgets::field(&e, Input::new(&e)))
                        .child(div().text_size(u(fs::SM)).text_color(rgb(if why.is_some() { pal::DANGER } else { pal::OK_INK })).child(
                            why.unwrap_or_else(|| {
                                if which == "left" {
                                    "使える式です（真なら当てはまる）".into()
                                } else {
                                    "使える式です".into()
                                }
                            }),
                        ))
                        .into_any_element(),
                );
            }
            _ => v.push(
                div()
                    .px(u(6.))
                    .py(u(2.))
                    .rounded(u(4.))
                    .bg(rgb(pal::ACCBG))
                    .text_color(rgb(pal::ACC))
                    .child(label_of(&selfc))
                    .into_any_element(),
            ),
        }
        v
    }

    #[allow(clippy::too_many_arguments)]
    fn render_cond(
        &mut self,
        c: &Cond,
        path: &str,
        i: usize,
        top: bool,
        t: &super::columns::Table,
        cols: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let left = self.side_el(c.left.as_ref(), "left", path, t, cols, window, cx);
        let lkind = c.left.as_ref().map(|s| s.kind.as_str()).unwrap_or("");
        let is_fx = c.op == "formula" && lkind == "calc";
        let mut row = div().flex().flex_wrap().items_center().gap(u(6.)).child(self.join_el(&c.join, path, i, top, cx)).children(left);
        if !is_fx {
            let ops: Vec<(String, String)> =
                OPS.iter().filter(|(v, _)| *v != "formula" || lkind == "calc").map(|(a, b)| (a.to_string(), b.to_string())).collect();
            let ol = OPS.iter().find(|o| o.0 == c.op).map(|o| o.1).unwrap_or("＝ と等しい");
            row = row.child(self.pick_btn(&format!("op|{path}"), ol, ops, cx));
            if !rules::no_right(&c.op) {
                row = row.children(self.side_el(c.right.as_ref(), "right", path, t, cols, window, cx));
                if c.op == "between" {
                    row = row.child(div().child("〜")).children(self.side_el(c.right2.as_ref(), "right2", path, t, cols, window, cx));
                }
            }
        }
        let (p1, p2) = (path.to_string(), path.to_string());
        if rules::depth_of(path) < PAREN_MAX {
            row = row.child(
                btn_mini(SharedString::from(format!("wrap:{path}")), "（ ）")
                    .tooltip(tip("この条件をかっこでくくります（かっこの中に条件を足せます）"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let p = p1.clone();
                        this.edit_draft(
                            |w, _| {
                                if let Some((list, i)) = rules::locate(&mut w.draft, &p) {
                                    let mut it = list[i].clone();
                                    let j = if it.join().is_empty() { "and".to_string() } else { it.join().to_string() };
                                    it.set_join("and");
                                    list[i] = Item::Group(Group { join: j, items: vec![it] });
                                }
                            },
                            cx,
                        )
                    })),
            );
        }
        row.child(btn_mini(SharedString::from(format!("cdel:{path}")), "×").tooltip(tip("この条件を消す")).on_click(cx.listener(
            move |this, _, _, cx| {
                let p = p2.clone();
                this.edit_draft(|w, _| del_at(w, &p), cx)
            },
        )))
        .when(i > 0 && c.join == "or", |d| d.pt(u(4.)).border_t_1().border_color(rgb(pal::AMBER)))
        .into_any_element()
    }

    fn render_write(&mut self, t: &super::columns::Table, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ta = self.fx_textarea(window, cx);
        let w = self.fx.as_ref().expect("fx");
        let v = w.written.clone();
        let computed = w.computed;
        let state = if v.trim().is_empty() {
            (
                if computed {
                    "式を入れてください（空のままなら、この列は空欄）"
                } else {
                    "式が空なら、元の値をそのまま出します"
                }
                .to_string(),
                true,
            )
        } else {
            match formula::check(&v) {
                Ok(cols) => {
                    (format!("使える式です（使っている列: {}）", if cols.is_empty() { "なし".into() } else { cols.join("、") }), true)
                }
                Err(e) => (e, false),
            }
        };
        let mut out: Vec<AnyElement> = vec![];
        if let Some(ta) = ta {
            out.push(
                div()
                    .key_context("DtKeep")
                    .relative()
                    .child(crate::keys::typing(&ta))
                    .h(u(150.))
                    .child(Textarea::new(&ta).h(u(150.)).text_size(u(fs::MD)).font_family(crate::theme::mono_font()))
                    .into_any_element(),
            );
        }
        // 書いている最中の候補（押すと入れる）
        if let Some((range, list)) = w.sugg.clone() {
            let mut b = div()
                .flex()
                .flex_col()
                .max_h(u(180.))
                .rounded(u(4.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .bg(rgb(pal::PANE))
                .shadow_md();
            for (i, s) in list.into_iter().take(10).enumerate() {
                let (r, s2, text) = (range.clone(), s.clone(), v.clone());
                b = b.child(
                    div()
                        .id(("sg", i))
                        .key_spot(("sg", i), Spot::default())
                        .flex()
                        .gap(u(8.))
                        .px(u(8.))
                        .py(u(3.))
                        .cursor_pointer()
                        .hover(|x| x.bg(rgb(pal::ACCBG)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            let (nv, _) = formula::apply_suggestion(&text, r.clone(), &s2);
                            this.set_written(nv, w, cx);
                        }))
                        .child(
                            div()
                                .font_family(crate::theme::mono_font())
                                .font_weight(FontWeight::BOLD)
                                .child(format!("{}{}", s.label, s.args)),
                        )
                        .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).truncate().child(s.note.clone())),
                );
            }
            out.push(b.into_any_element());
        }
        out.push(
            div().text_size(u(fs::SM)).text_color(rgb(if state.1 { pal::OK_INK } else { pal::DANGER })).child(state.0).into_any_element(),
        );
        out.push(self.render_parts(t, window, cx));
        // 書き方
        let mut help = div().flex().flex_col().gap(u(2.)).text_size(u(fs::SM));
        for (a, b) in formula::HELP {
            help = help.child(
                div()
                    .flex()
                    .gap(u(8.))
                    .child(div().w(u(320.)).flex_none().font_family(crate::theme::mono_font()).child(*a))
                    .child(div().text_color(rgb(pal::SUB)).child(*b)),
            );
        }
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(u(4.))
                .p(u(10.))
                .rounded(u(6.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .child(div().font_weight(FontWeight::BOLD).child("書き方"))
                .child(help)
                .into_any_element(),
        );
        out
    }

    /// 部品から作る（式ビルダー。条件で分けるは「組み立てる」の方で作るので、ここでは出さない）。
    fn render_parts(&mut self, t: &super::columns::Table, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let names = self.fx_names();
        let w = self.fx.as_ref().expect("fx");
        let spec = w.spec.clone();
        let f = builder::build(&spec);
        let chk = (!f.is_empty()).then(|| formula::check(&f));
        let pv: Vec<String> = match (&chk, formula::compiled(&f)) {
            (Some(Ok(_)), Some(c)) => {
                let col = w.column.clone();
                self.rows_all().iter().take(3).map(|r| formula::text_of(&c.run(&t.base_row(r, Some(&col))))).collect()
            }
            _ => vec![],
        };
        let mut kinds = seg().flex_wrap();
        for (i, (k, n, why)) in builder::KINDS.iter().enumerate() {
            let k2 = k.to_string();
            let names2 = names.clone();
            kinds = kinds.child(
                seg_btn(SharedString::from(format!("fbk:{k}")), *n, spec.kind == *k)
                    .when(i == 0, |d| d.border_l_0())
                    .tooltip(tip(*why))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(w) = &mut this.fx {
                            w.spec = builder::blank(&k2, &names2);
                        }
                        this.drop_inputs("fx:fb:");
                        cx.notify();
                    })),
            );
        }
        let sentence = self.sentence(&spec, &names, window, cx);
        let (fa, fb) = (f.clone(), f.clone());
        let ok = matches!(chk, Some(Ok(_)));
        div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .p(u(10.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .child(
                div().flex().gap(u(8.)).items_center().child(div().font_weight(FontWeight::BOLD).child("部品から作る")).child(
                    div()
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::SUB))
                        .child("計算する・文字をつなぐ・取り出す・空なら別の値・丸める（作った式を欄に入れます）"),
                ),
            )
            .child(kinds)
            .child(sentence)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("できる式"))
                    .child(
                        div()
                            .px(u(6.))
                            .rounded(u(3.))
                            .bg(rgb(pal::SURFACE_4))
                            .font_family(crate::theme::mono_font())
                            .text_size(u(fs::SM))
                            .when(matches!(chk, Some(Err(_))), |d| d.text_color(rgb(pal::DANGER)))
                            .child(if f.is_empty() { "（まだ組み立てていません）".to_string() } else { f.clone() }),
                    )
                    .children(match &chk {
                        Some(Err(e)) => vec![div().text_size(u(fs::SM)).text_color(rgb(pal::DANGER)).child(e.clone()).into_any_element()],
                        _ if !pv.is_empty() => {
                            std::iter::once(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("先頭の結果").into_any_element())
                                .chain(
                                    pv.into_iter().map(|v| chip_code(if v.is_empty() { "（空欄）".into() } else { v }).into_any_element()),
                                )
                                .collect()
                        }
                        _ => vec![],
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(u(6.))
                    .child(
                        btn_primary("fbApply", "式にする")
                            .when(!ok, |d| d.opacity(0.45))
                            .tooltip(tip("組み立てた式で、式の欄を置き換えます"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if ok {
                                    this.set_written(fa.clone(), w, cx)
                                }
                            })),
                    )
                    .child(
                        btn("fbInsert", "式の欄に足す")
                            .when(!ok, |d| d.opacity(0.45))
                            .tooltip(tip("式の欄のカーソルの所へ足します（いまの式に組み込むとき）"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if !ok {
                                    return;
                                }
                                let Some(x) = &this.fx else { return };
                                let cur = x.ta.as_ref().map(|(e, _)| e.read(cx).cursor()).unwrap_or(x.written.len()).min(x.written.len());
                                let mut s = x.written.clone();
                                let at = (0..=cur).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
                                s.insert_str(at, &fb);
                                this.set_written(s, w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// 組み立ての文（形ごと）。
    fn sentence(&mut self, s: &Spec, cols: &[String], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let word = |t: &str| div().text_color(rgb(pal::SUB)).child(t.to_string()).into_any_element();
        let mut v: Vec<AnyElement> = vec![];
        match s.kind.as_str() {
            "calc" | "join" => {
                for (i, t) in s.terms.iter().enumerate() {
                    if i > 0 {
                        if s.kind == "calc" {
                            let op = builder::OPS.iter().find(|o| o.0 == t.op).map(|o| o.1).unwrap_or("＋");
                            v.push(self.pick_btn(
                                &format!("fbsel|op.{i}"),
                                op,
                                builder::OPS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
                                cx,
                            ));
                        } else {
                            v.push(word("と"));
                        }
                    }
                    v.extend(self.term_el(t, &format!("terms.{i}"), cols, window, cx));
                    if i > 1 {
                        v.push(
                            btn_mini(SharedString::from(format!("fbx{i}")), "×")
                                .tooltip(tip("この項を外します"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(w) = &mut this.fx {
                                        if i < w.spec.terms.len() {
                                            w.spec.terms.remove(i);
                                        }
                                    }
                                    this.drop_inputs("fx:fb:");
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                }
                let calc = s.kind == "calc";
                v.push(
                    btn_mini("fbAdd", if calc { "＋ 項を足す" } else { "＋ 足す" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(w) = &mut this.fx {
                                w.spec.terms.push(Term { op: if calc { "+".into() } else { String::new() }, ..Default::default() });
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                if calc {
                    let mut opts = vec![(String::new(), "そのまま".to_string())];
                    opts.extend((0..=4).map(|n| (n.to_string(), format!("{n}桁に丸める"))));
                    let cur = opts.iter().find(|o| o.0 == s.decimals).map(|o| o.1.clone()).unwrap_or_default();
                    v.push(word("小数"));
                    v.push(self.pick_btn("fbsel|decimals", &cur, opts, cx));
                } else {
                    let e = self.input("fx:fb:sep:x", &s.sep, "なし", window, cx);
                    v.push(word("区切り"));
                    v.push(div().w(u(60.)).child(crate::widgets::field(&e, Input::new(&e))).into_any_element());
                }
            }
            "cut" => {
                v.extend(self.term_el(&s.from, "from", cols, window, cx));
                v.push(word("の"));
                let cur = builder::CUTS.iter().find(|c| c.0 == s.how).map(|c| c.1).unwrap_or("左から");
                v.push(self.pick_btn("fbsel|how", cur, builder::CUTS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), cx));
                if s.how == "mid" {
                    let e = self.input("fx:fb:start:x", &s.start, "1", window, cx);
                    v.push(div().w(u(50.)).child(crate::widgets::field(&e, Input::new(&e))).into_any_element());
                    v.push(word("文字目から"));
                }
                let e = self.input("fx:fb:count:x", &s.count, "2", window, cx);
                v.push(div().w(u(50.)).child(crate::widgets::field(&e, Input::new(&e))).into_any_element());
                v.push(word("文字"));
            }
            "fill" => {
                v.extend(self.term_el(&s.from, "from", cols, window, cx));
                v.push(word("が空なら"));
                v.extend(self.term_el(&s.alt, "alt", cols, window, cx));
                v.push(word("を出す"));
            }
            "round" => {
                v.extend(self.term_el(&s.from, "from", cols, window, cx));
                v.push(word("を小数"));
                let opts: Vec<(String, String)> = (0..=5).map(|n| (n.to_string(), format!("{n}桁"))).collect();
                let cur = format!("{}桁", s.decimals);
                v.push(self.pick_btn("fbsel|decimals", &cur, opts, cx));
                v.push(word("に丸める"));
            }
            "count" => {
                v.extend(self.term_el(&s.from, "from", cols, window, cx));
                let cur = builder::COUNTS.iter().find(|c| c.0 == s.how).map(|c| c.1).unwrap_or("の文字数");
                v.push(self.pick_btn("fbsel|how", cur, builder::COUNTS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), cx));
                if s.how == "count" {
                    v.push(word("（数える字"));
                    v.extend(self.term_el(&s.what, "what", cols, window, cx));
                    v.push(word("）"));
                }
            }
            "span" => {
                v.extend(self.term_el(&s.from, "from", cols, window, cx));
                v.push(word("から"));
                v.extend(self.term_el(&s.to, "to", cols, window, cx));
                v.push(word("までを"));
                let cur = builder::SPANS.iter().find(|c| c.0 == s.unit).map(|c| c.1).unwrap_or("分");
                v.push(self.pick_btn("fbsel|unit", cur, builder::SPANS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), cx));
                v.push(word("で"));
            }
            _ => {}
        }
        div().flex().flex_wrap().items_center().gap(u(6.)).children(v).into_any_element()
    }

    /// 項の欄: 列の選び（「値を打つ…」で打つ欄に替わる）。
    fn term_el(&mut self, t: &Term, path: &str, cols: &[String], window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut opts = vec![("__val".to_string(), "値を打つ…".to_string())];
        opts.extend(cols.iter().map(|c| (c.clone(), c.clone())));
        let cur = t.col.clone().unwrap_or_else(|| "値を打つ…".into());
        let mut v = vec![self.pick_btn(&format!("fbcol|{path}"), &cur, opts, cx)];
        if t.col.is_none() {
            let e = self.input(&format!("fx:fb:{path}:val"), &t.val, "数か文字", window, cx);
            v.push(div().w(u(110.)).child(crate::widgets::field(&e, Input::new(&e))).into_any_element());
        }
        v
    }

    /// 押すと選びの一覧を出すボタン。
    fn pick_btn(&self, key: &str, label: &str, opts: Vec<(String, String)>, cx: &mut Context<Self>) -> AnyElement {
        let k = key.to_string();
        btn_mini(SharedString::from(format!("pk:{key}")), format!("{label} ▾"))
            .text_color(rgb(if key.starts_with("color|") { tone(key_color(key, self)) } else { pal::TXT }))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if let Some(w) = &mut this.fx {
                    w.pick = Some(Pick { key: k.clone(), at: e.position(), opts: opts.clone() });
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_pick(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.fx.as_ref()?.pick.as_ref()?;
        let (key, at, opts) = (p.key.clone(), p.at, p.opts.clone());
        let mut b = div()
            .id("lrPick")
            .occlude()
            .flex()
            .flex_col()
            .min_w(u(160.))
            .max_h(u(360.))
            .overflow_y_scroll()
            .py(u(4.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if let Some(w) = &mut this.fx {
                    w.pick = None;
                }
                cx.notify();
            }));
        for (i, (v, l)) in opts.into_iter().enumerate() {
            let k = key.clone();
            b = b.child(
                div()
                    .id(("pko", i))
                    .key_spot(("pko", i), Spot::default())
                    .px(u(12.))
                    .py(u(3.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(pal::ACCBG)))
                    .when(key.starts_with("color|"), |d| d.text_color(rgb(tone(&v))))
                    .on_click(cx.listener(move |this, _, _, cx| this.fx_choose(&k, &v, cx)))
                    .child(l),
            );
        }
        let me = cx.entity().downgrade();
        let shut = move |_: &mut Window, cx: &mut gpui::App| {
            let _ = me.update(cx, |this, cx| {
                if let Some(w) = &mut this.fx {
                    w.pick = None;
                }
                cx.notify();
            });
        };
        let b = crate::keys::popup("lrPick", shut, b);
        Some(gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(px(8.)).child(b)).with_priority(3).into_any_element())
    }
}

fn arrow_btn(id: impl Into<gpui::ElementId>, label: &'static str, on: bool, why: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(u(4.))
        .text_size(u(fs::XS))
        .rounded(u(3.))
        .when(on, |d| d.cursor_pointer().text_color(rgb(pal::SUB)).hover(|s| s.bg(rgb(pal::ACCBG))).tooltip(tip(why)))
        .when(!on, |d| d.text_color(rgb(pal::LINE)))
        .child(label)
}

/// 条件・かっこを消す（中が空になったかっこも消す）。
fn del_at(w: &mut FxWin, path: &str) {
    if let Some((list, i)) = rules::locate(&mut w.draft, path) {
        list.remove(i);
    }
    if let Some(r) = path.split('.').next().and_then(|x| x.parse::<usize>().ok()).and_then(|i| w.draft.get_mut(i)) {
        rules::prune(&mut r.conditions);
    }
}

fn term_mut<'a>(s: &'a mut Spec, path: &str) -> Option<&'a mut Term> {
    match path.split_once('.') {
        Some(("terms", i)) => s.terms.get_mut(i.parse::<usize>().ok()?),
        _ => match path {
            "from" => Some(&mut s.from),
            "alt" => Some(&mut s.alt),
            "what" => Some(&mut s.what),
            "to" => Some(&mut s.to),
            _ => None,
        },
    }
}

fn set_spec(s: &mut Spec, k: &str, v: &str) {
    match k {
        "decimals" => s.decimals = v.into(),
        "sep" => s.sep = v.into(),
        "how" => s.how = v.into(),
        "count" => s.count = v.into(),
        "start" => s.start = v.into(),
        "unit" => s.unit = v.into(),
        x if x.starts_with("op.") => {
            if let Some(t) = x[3..].parse::<usize>().ok().and_then(|i| s.terms.get_mut(i)) {
                t.op = v.into();
            }
        }
        _ => {}
    }
}

/// 表示ルールの色の字の色。
fn tone(k: &str) -> u32 {
    match k {
        "ok" => pal::OK,
        "ng" => pal::NG,
        "warn" => pal::WARN_INK,
        "muted" => pal::SUB,
        _ => pal::TXT,
    }
}

/// 色の選びのボタンの鍵（color|行）から、その行の色。
fn key_color<'a>(key: &str, t: &'a LotTable) -> &'a str {
    let i = key.trim_start_matches("color|").parse::<usize>().ok();
    t.fx.as_ref().and_then(|w| w.draft.get(i?)).and_then(|r| r.color.as_deref()).unwrap_or("")
}
