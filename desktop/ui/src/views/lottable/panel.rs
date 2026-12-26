//! 表示列の窓（版 4.14 の lotscope/lotlist-columns.js の「表示列の設定」）。
//!
//! 左: 列の一覧（出す・隠す・ドラッグで並べ替え・表示名・見え方〈実データ 1 件〉・作った列の削除）。右: 選んだ列の見え方を整える段
//! （1 見せ方・式 この列の作り方・2 値の整え方・3 読み替え・結果）。下: 保存した設定・書き出し・既定に戻す・保存。
//! 窓で直した物は下書き（保存するまで）。一覧にはすぐ出す。閉じるときに保存していなければ、どうするかを聞く。
//! 窓の大きさ・置き場をドラッグで変える（版 4.14 の floatPanel）は移していない（真ん中に決まった大きさで出す）。

use super::columns::{self, Format, Layout, Preset, Table, DATE_PRESETS, WIDTH_MODE_NOTE, W_MAX, W_MIN};
use super::rules::Rule;
use super::{overlay, Act, Ask, DragCol, DragLabel, LotTable};
use crate::keys::{KeySpot, Spot};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn, btn_mini, btn_primary, checkbox, close_x, seg, seg_btn, tip};
use gpui::prelude::*;
use gpui::{
    div, px, rgb, AnyElement, ClickEvent, Context, Div, Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point,
    SharedString, Window,
};
use gpui_component::input::Input;
use serde_json::Value;
use std::sync::Arc;

/// 表示列の窓の状態。
pub(super) struct Panel {
    /// 開いたばかり（次に描くとき、F2・Delete などのキーをこの窓で受けるようにする）
    grab: bool,
    chip: String,
    q: String,
    pub(super) focus: Option<String>,
    sel: Vec<String>,
    step: &'static str,
    more: bool,
    pub(super) note: String,
    menu: Option<(String, Point<Pixels>)>,
}

impl LotTable {
    // ---------------------------------------------------------------- 開く・閉じる

    pub(super) fn open_panel(&mut self, cx: &mut Context<Self>) {
        if self.cols.is_empty() {
            return;
        }
        let t = self.table();
        let first = t.visible(&t.all_columns(), &self.lot_col).into_iter().next();
        self.drop_inputs("lc:");
        self.panel = Some(Panel {
            grab: true,
            chip: String::new(),
            q: String::new(),
            focus: first,
            sel: vec![],
            step: "look",
            more: false,
            note: String::new(),
            menu: None,
        });
        cx.notify();
    }

    /// 閉じる（keep: 下書きを保存した・残す。でなければ捨てる）。作り方の窓は、この窓の下書きに当てる窓なので一緒に閉じる。
    pub(super) fn close_panel(&mut self, keep: bool, cx: &mut Context<Self>) {
        self.fx = None;
        self.drop_inputs("fx:");
        if !keep {
            self.st.discard(&self.tgt);
        }
        self.panel = None;
        self.drop_inputs("lc:");
        self.rerender(cx);
    }

    /// × ・Esc・道具の行のボタン: 直していれば聞く（作り方の窓の下書きも一緒に聞く）。
    pub(super) fn try_close_panel(&mut self, cx: &mut Context<Self>) {
        if self.st.changed_from(&self.tgt) || self.fx_dirty(cx) {
            self.ask = Some(unsaved_ask("表示列の窓を閉じる", vec!["表示列の設定".into()], Act::PanelSave, Act::PanelDiscard));
        } else {
            self.close_panel(false, cx);
        }
        cx.notify();
    }

    /// 字を打つ欄にいるか
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        self.inputs.values().any(|(i, _)| i.read(cx).focus_handle(cx).is_focused(window))
    }

    /// 一覧のキー（LotScope と同じ。↑↓ で選ぶのは共通の仕組み keys.rs）: Alt+↑↓ 並びを動かす・F2 表示名を直す・Delete 作った列を消す。
    /// 字を打っている欄があるときは何もしない（欄の字の消し・動きを奪わない）
    pub(super) fn panel_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel.is_none() || self.ask.is_some() || self.fx.is_some() {
            return;
        }
        if self.typing(window, cx) {
            return;
        }
        let Some(p) = &self.panel else { return };
        let (focus, sel) = (p.focus.clone(), p.sel.clone());
        let picked: Vec<String> = if sel.is_empty() { focus.iter().cloned().collect() } else { sel };
        let k = &e.keystroke;
        match (k.key.as_str(), k.modifiers.alt) {
            ("up" | "down", true) => self.move_cols(&picked, if k.key == "up" { "up" } else { "down" }, cx),
            ("f2", _) => {
                if let Some((i, _)) = focus.and_then(|c| self.inputs.get(&format!("lc:inl:{c}"))) {
                    i.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            ("delete", _) => self.remove_cols(&picked, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ---------------------------------------------------------------- 一覧の列

    fn list_cols(&mut self) -> Vec<String> {
        let t = self.table();
        let Some(p) = &self.panel else { return vec![] };
        let q = p.q.trim().to_lowercase();
        t.ordered(&t.all_columns(), &self.lot_col)
            .into_iter()
            .filter(|c| {
                let hidden = t.l.hidden.contains(c);
                match p.chip.as_str() {
                    "shown" if hidden => return false,
                    "src" if t.is_computed(c) => return false,
                    "calc" if !t.is_computed(c) => return false,
                    "hidden" if !hidden => return false,
                    _ => {}
                }
                q.is_empty() || c.to_lowercase().contains(&q) || t.label(c).to_lowercase().contains(&q)
            })
            .collect()
    }

    fn stage(&mut self, keys: &[&'static str], f: impl FnOnce(&mut Layout), cx: &mut Context<Self>) {
        self.st.stage(&self.tgt, keys, f);
        self.rerender(cx);
    }

    fn set_hidden(&mut self, cols: &[String], hide: bool, cx: &mut Context<Self>) {
        let lot = self.lot_col.clone();
        self.stage(
            &["hidden"],
            |l| {
                for c in cols.iter().filter(|c| **c != lot) {
                    l.hidden.retain(|h| h != c);
                    if hide {
                        l.hidden.push(c.clone());
                    }
                }
            },
            cx,
        );
    }

    /// 列を並びの いちばん上・1 つ上・1 つ下・いちばん下 へ（選んだ列はまとめて。並びは表全体の並び）。
    fn move_cols(&mut self, cols: &[String], where_: &str, cx: &mut Context<Self>) {
        let t = self.table();
        let full = t.ordered(&t.all_columns(), &self.lot_col);
        let moving: Vec<String> = full.iter().filter(|k| cols.contains(k)).cloned().collect();
        if moving.is_empty() {
            return;
        }
        let mut rest: Vec<String> = full.iter().filter(|k| !cols.contains(k)).cloned().collect();
        let first = full.iter().position(|k| *k == moving[0]).unwrap_or(0) as isize;
        let last = full.iter().position(|k| *k == moving[moving.len() - 1]).unwrap_or(0) as isize;
        let at = match where_ {
            "top" => 0,
            "bottom" => rest.len() as isize,
            "up" => first - 1,
            _ => last + 2 - moving.len() as isize,
        }
        .clamp(0, rest.len() as isize) as usize;
        for (i, m) in moving.into_iter().enumerate() {
            rest.insert(at + i, m);
        }
        if rest != full {
            self.stage(&["order"], |l| l.order = rest, cx);
        }
    }

    /// 一覧の行へ落とした列を、その行の前（下から運んだとき）か後ろ（上から運んだとき）へ。
    fn drop_on_row(&mut self, d: &DragCol, to: &str, cx: &mut Context<Self>) {
        if d.cols.iter().any(|c| c == to) {
            return;
        }
        let t = self.table();
        let full = t.ordered(&t.all_columns(), &self.lot_col);
        let fi = full.iter().position(|c| *c == d.cols[0]).unwrap_or(0);
        let ti = full.iter().position(|c| c == to).unwrap_or(0);
        let mut rest: Vec<String> = full.iter().filter(|k| !d.cols.contains(k)).cloned().collect();
        let at = rest.iter().position(|c| c == to).unwrap_or(0) + usize::from(fi < ti);
        for (i, m) in d.cols.iter().enumerate() {
            rest.insert((at + i).min(rest.len()), m.clone());
        }
        self.stage(&["order"], |l| l.order = rest, cx);
    }

    /// 作った列を消す（元データの列は消せない＝隠す。保存するまでは下書きなので、閉じれば元に戻る）。
    fn remove_cols(&mut self, cols: &[String], cx: &mut Context<Self>) {
        let t = self.table();
        let calc: Vec<String> = cols.iter().filter(|c| t.is_computed(c)).cloned().collect();
        if calc.is_empty() {
            return;
        }
        let names: String = calc.iter().take(5).map(|c| format!("「{}」", t.label(c))).collect::<String>()
            + &if calc.len() > 5 { format!(" ほか {} 列", calc.len() - 5) } else { String::new() };
        self.ask = Some(Ask {
            title: "作った列を削除".into(),
            lines: vec![format!("作った列 {names} を削除します（保存するまでは元に戻せます）。よろしいですか？")],
            input: None,
            buttons: vec![
                ("削除する".into(), "保存で確定します".into(), Act::DeleteCols(calc), true),
                ("戻る".into(), "何もしません".into(), Act::Back, false),
            ],
        });
        cx.notify();
    }

    pub(super) fn remove_cols_now(&mut self, calc: &[String], cx: &mut Context<Self>) {
        let list = self.list_cols();
        let gone = |k: &String| calc.contains(k);
        if let Some(p) = &mut self.panel {
            if p.focus.as_ref().is_some_and(gone) {
                let at = list.iter().position(|k| Some(k) == calc.first()).unwrap_or(0);
                let keep: Vec<&String> = list.iter().filter(|k| !gone(k)).collect();
                p.focus = keep.get(at.saturating_sub(1)).map(|s| (*s).clone());
            }
            p.sel.retain(|k| !gone(k));
            p.note = format!("{} 列を削除しました（保存で確定します。閉じると元に戻ります）", calc.len());
        }
        self.fx = None;
        self.drop_inputs("fx:");
        self.stage(
            &["formulas", "builds", "names", "formats", "aligns", "widths", "rules", "order", "hidden", "locks"],
            |l| {
                for c in calc {
                    l.formulas.remove(c);
                    l.builds.remove(c);
                    l.names.remove(c);
                    l.formats.remove(c);
                    l.aligns.remove(c);
                    l.widths.remove(c);
                    l.rules.remove(c);
                }
                l.order.retain(|k| !calc.contains(k));
                l.hidden.retain(|k| !calc.contains(k));
                l.locks.retain(|k| !calc.contains(k));
            },
            cx,
        );
    }

    /// 作った列を足す（名前が重なれば 2・3… を付ける）。after の右・無ければ末尾。足した列を選んで、作り方の窓を開く（式が空のとき）。
    /// 「＋ 列を作る」: 名前を聞く（既定「計算列」）。選んでいる列のすぐ後ろに足す
    fn ask_new_col(&mut self, cx: &mut Context<Self>) {
        let after = self.panel.as_ref().and_then(|p| p.focus.clone());
        let at = after
            .as_ref()
            .map(|c| format!("「{}」のすぐ後ろに足します", self.table().label(c)))
            .unwrap_or_else(|| "一覧の最後に足します".into());
        self.ask = Some(Ask {
            title: "新しい列を作る".into(),
            lines: vec![at, "作った後に「この列の作り方」で式やルールを決めます".into()],
            input: None,
            buttons: vec![("作る".into(), "列を足しました".into(), Act::NewCol(after), true)],
        });
        cx.notify();
    }

    pub(super) fn add_calc(&mut self, name: &str, formula: &str, after: Option<&str>, copy_of: Option<&str>, cx: &mut Context<Self>) {
        let t = self.table();
        let taken = t.all_columns();
        let base: String = name.trim().chars().take(40).collect();
        if base.is_empty() {
            return;
        }
        let mut name = base.clone();
        let mut i = 2;
        while taken.contains(&name) {
            name = format!("{base}{i}");
            i += 1;
        }
        let mut order = t.ordered(&taken, &self.lot_col);
        let at = after.and_then(|a| order.iter().position(|c| c == a)).map(|i| i + 1).unwrap_or(order.len());
        order.insert(at, name.clone());
        let (nm, fx) = (name.clone(), formula.to_string());
        let copy = copy_of.map(str::to_string);
        self.stage(
            &["formulas", "order", "builds", "formats", "aligns", "rules"],
            |l| {
                l.formulas.insert(nm.clone(), fx);
                l.order = order;
                if let Some(src) = copy {
                    if let Some(b) = l.builds.get(&src).cloned() {
                        l.builds.insert(nm.clone(), b);
                    }
                    if let Some(f) = l.formats.get(&src).cloned() {
                        l.formats.insert(nm.clone(), f);
                    }
                    if let Some(a) = l.aligns.get(&src).cloned() {
                        l.aligns.insert(nm.clone(), a);
                    }
                    if let Some(r) = l.rules.get(&src).cloned() {
                        l.rules.insert(nm.clone(), r);
                    }
                }
            },
            cx,
        );
        if let Some(p) = &mut self.panel {
            p.focus = Some(name.clone());
            p.sel = vec![name.clone()];
            p.step = "fx";
        }
        self.drop_inputs("lc:");
        if formula.is_empty() {
            self.open_formula(&name, cx);
        }
    }

    /// 列 c の見せ方・値の整え方・読み替え・幅を戻す（作り方〈式〉と並び・表示は残す）。
    fn reset_col(&mut self, c: &str, cx: &mut Context<Self>) {
        self.stage(
            &["names", "formats", "aligns", "widths", "rules", "locks"],
            |l| {
                l.names.remove(c);
                l.formats.remove(c);
                l.aligns.remove(c);
                l.widths.remove(c);
                l.rules.remove(c);
                l.locks.retain(|k| k != c);
            },
            cx,
        );
        self.drop_inputs("lc:");
    }

    /// 列 c の表示名を v にする（空・元の名前と同じなら外す）。
    fn set_name(&mut self, c: &str, v: &str, cx: &mut Context<Self>) {
        let name: String = v.trim().chars().take(40).collect();
        let cur = self.st.get(&self.tgt).names.get(c).cloned().unwrap_or_default();
        let want = if name == c { String::new() } else { name };
        if cur == want {
            return;
        }
        self.stage(
            &["names"],
            |l| {
                if want.is_empty() {
                    l.names.remove(c);
                } else {
                    l.names.insert(c.into(), want);
                }
            },
            cx,
        );
    }

    fn set_format(&mut self, c: &str, f: impl FnOnce(&mut Format), cx: &mut Context<Self>) {
        self.stage(
            &["formats"],
            |l| {
                let mut x = l.formats.get(c).cloned().unwrap_or_default();
                f(&mut x);
                if x.kind.is_empty() {
                    l.formats.remove(c);
                } else {
                    l.formats.insert(c.into(), x);
                }
            },
            cx,
        );
    }

    /// 入力欄の字（鍵は lc: の後ろ。done は Enter・欄を離れた）。
    pub(super) fn panel_input(&mut self, k: &str, v: &str, done: bool, _w: &mut Window, cx: &mut Context<Self>) {
        let (kind, col) = k.split_once(':').unwrap_or((k, ""));
        match kind {
            "filter" => {
                if let Some(p) = &mut self.panel {
                    p.q = v.to_string();
                }
                cx.notify();
            }
            "name" | "inl" if done => self.set_name(col, v, cx),
            "width" if done => {
                let n = columns::js_number(v).unwrap_or(0.).clamp(W_MIN as f64, W_MAX as f64) as f32;
                if n > 0. {
                    self.stage(&["widths"], |l| l.set_width(col, n), cx);
                }
            }
            "pattern" if done => {
                let p: String = v.chars().take(60).collect();
                self.set_format(col, |f| f.pattern = if p.is_empty() { "yyyy/MM/dd".into() } else { p }, cx);
            }
            "pre" if done => self.set_format(col, |f| f.prefix = v.chars().take(8).collect(), cx),
            "suf" if done => self.set_format(col, |f| f.suffix = v.chars().take(8).collect(), cx),
            _ => {}
        }
    }

    // ---------------------------------------------------------------- 保存した設定・書き出し・読み込み

    /// 保存した設定の表の名前（ロット表は版 4.14 と同じ "lots"。品質異常は "quality"）。
    fn preset_tag(&self) -> &'static str {
        if self.qs.is_some() {
            "quality"
        } else {
            "lots"
        }
    }

    fn presets(&self, cx: &App) -> Vec<Preset> {
        pref::<Vec<Preset>>(cx, self.keys.presets).unwrap_or_default()
    }

    fn load_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(p) = self.presets(cx).into_iter().find(|p| p.table == self.preset_tag() && p.name == name) else { return };
        let skipped = self.apply_body(&p.body, cx);
        self.note(format!(
            "「{}」を読み込みました{}",
            p.name,
            if skipped > 0 { format!("（{skipped}列ぶんは飛ばしました）") } else { String::new() }
        ));
    }

    pub(super) fn save_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let name: String = name.trim().chars().take(40).collect();
        if name.is_empty() {
            return;
        }
        let body = serde_json::to_value(&*self.st.get(&self.tgt)).unwrap_or(Value::Null);
        let mut list: Vec<Preset> = self.presets(cx).into_iter().filter(|x| !(x.table == self.preset_tag() && x.name == name)).collect();
        list.push(Preset { table: self.preset_tag().into(), name: name.clone(), body, saved_at: chrono::Utc::now().to_rfc3339() });
        set_pref(cx, self.keys.presets, list);
        self.note(format!("「{name}」として登録しました"));
        cx.notify();
    }

    pub(super) fn del_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let list: Vec<Preset> = self.presets(cx).into_iter().filter(|x| !(x.table == self.preset_tag() && x.name == name)).collect();
        set_pref(cx, self.keys.presets, list);
        cx.notify();
    }

    pub(super) fn export_layouts(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<(String, Value)> = if all {
            self.st.saved.iter().map(|(t, b)| (t.clone(), b.clone())).collect()
        } else {
            vec![(self.tgt.clone(), serde_json::to_value(&*self.st.get(&self.tgt)).unwrap_or(Value::Null))]
        };
        let v = columns::export_json(items);
        let name = format!("ロット表_表示列_{}.json", if all { "すべて" } else { "ロット表" });
        crate::save::save_file(&name, serde_json::to_vec_pretty(&v).unwrap_or_default(), window, cx);
    }

    fn import_layouts(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("読み込む".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(ps))) = rx.await else { return };
            let Some(p) = ps.into_iter().next() else { return };
            let r =
                std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
            let _ = this.update(cx, |me, cx| {
                let items = r.and_then(|v| columns::import_json(&v));
                match items {
                    Err(e) => me.note(format!("読み込めませんでした: {e}")),
                    Ok(items) => {
                        let mine = items.iter().position(|x| x.0 == me.tgt).or(if items.len() == 1 { Some(0) } else { None });
                        for (i, (t, b)) in items.iter().enumerate() {
                            if Some(i) != mine && !t.is_empty() && *t != me.tgt {
                                me.st.saved.insert(t.clone(), serde_json::to_value(columns::norm(b)).unwrap_or(Value::Null));
                                me.st.saved_changed = true;
                            }
                        }
                        let skipped = mine.map(|i| me.apply_body(&items[i].1.clone(), cx)).unwrap_or(0);
                        me.note(format!(
                            "読み込みました（{}件）{}{}",
                            items.len(),
                            if skipped > 0 {
                                format!("。この一覧に無い {skipped}列ぶんは飛ばしました")
                            } else {
                                String::new()
                            },
                            if mine.is_some() { "。保存すると確定します" } else { "" }
                        ));
                    }
                }
                me.persist(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 設定の中身を今の一覧に当てる（今の一覧に無い列は飛ばして数える）。下書きに入るので、保存するまで元に戻せる。
    fn apply_body(&mut self, body: &Value, cx: &mut Context<Self>) -> usize {
        let t = self.table();
        let (l, skipped) = columns::apply_body(body, &t.l, &t.all_columns());
        self.stage(&["formulas", "order", "hidden", "locks", "widths", "names", "formats", "aligns", "rules"], |x| *x = l, cx);
        self.drop_inputs("lc:");
        skipped
    }

    fn note(&mut self, s: String) {
        if let Some(p) = &mut self.panel {
            p.note = s;
        }
    }

    // ---------------------------------------------------------------- 描く

    pub(super) fn render_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if std::mem::take(&mut self.panel.as_mut()?.grab) {
            window.focus(&self.focus, cx);
        }
        let t = self.table();
        let rows = self.rows_all();
        let all = t.ordered(&t.all_columns(), &self.lot_col);
        let n_shown = all.iter().filter(|c| !t.l.hidden.contains(c) || **c == self.lot_col).count();
        let n_calc = all.iter().filter(|c| t.is_computed(c)).count();
        let cols = self.list_cols();
        let p = self.panel.as_ref()?;
        let (chip, focus, sel, q) = (p.chip.clone(), p.focus.clone(), p.sel.clone(), p.q.clone());
        let vs = window.viewport_size();
        let (w, h) = ((f32::from(vs.width) - 40.).min(1240.), (f32::from(vs.height) - 40.).min(780.));
        let title = format!(
            "表示列の設定（ロット表：{}）",
            self.scope.as_ref().map(|s| s.crumbs.iter().map(|c| c.1.clone()).collect::<Vec<_>>().join(" › ")).unwrap_or_default()
        );

        // ---- 左: 道具・札・一覧
        let filter = self.input("lc:filter", &q, "列名で絞り込み", window, cx);
        let tools = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(div().flex_1().child(crate::widgets::field(&filter, Input::new(&filter))))
            .child(
                btn("lcAddCol", "＋ 列を作る")
                    .tooltip(tip("元のデータの列から式で作る列を足します（見出しを押すと、式の答えで並べ替えられます）"))
                    .on_click(cx.listener(|this, _, _, cx| this.ask_new_col(cx))),
            )
            .child(
                btn("lcFitAll", "幅を内容に合わせる").tooltip(tip("いま並んでいる列の手で決めた幅を外して、内容に合わせます")).on_click(
                    cx.listener(|this, _, _, cx| {
                        let shown = this.shown_cols();
                        this.stage(
                            &["widths"],
                            |l| {
                                for c in &shown {
                                    if !l.locks.contains(c) {
                                        l.widths.remove(c);
                                    }
                                }
                            },
                            cx,
                        );
                    }),
                ),
            );
        let mut chips = div().flex().flex_wrap().items_center().gap(u(6.));
        for (k, txt, n) in [
            ("", format!("すべて {}", all.len()), all.len()),
            ("src", format!("元データ {}", all.len() - n_calc), all.len() - n_calc),
            ("calc", format!("計算・操作 {n_calc}"), n_calc),
            ("shown", format!("表示中 {n_shown}"), n_shown),
            ("hidden", format!("非表示中 {}", all.len() - n_shown), all.len() - n_shown),
        ] {
            // 0 件の札は出さない（押しても何も出ない札は読む量だけ増やす）。選んでいる札は 0 件でも外せるように残す
            if !k.is_empty() && n == 0 && chip != k {
                continue;
            }
            let on = chip == k;
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("chip:{k}")))
                    .key_spot(SharedString::from(format!("chip:{k}")), Spot::default())
                    .px(u(10.))
                    .py(u(2.))
                    .rounded(u(12.))
                    .border_1()
                    .text_size(u(fs::SM))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(pal::ACC)).border_color(rgb(pal::ACC)).text_color(rgb(pal::PANE)))
                    .when(!on, |d| d.border_color(rgb(pal::LINE)).hover(|s| s.bg(rgb(pal::ACCBG))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = &mut this.panel {
                            p.chip = k.into();
                        }
                        cx.notify();
                    }))
                    .child(txt),
            );
        }
        if !q.trim().is_empty() {
            chips = chips.child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!(
                "「{}」で絞り込み中（{}列中{}列）",
                q.trim(),
                all.len(),
                cols.len()
            )));
        }
        let shown_in = cols.iter().filter(|c| !t.l.hidden.contains(c) || **c == self.lot_col).count();
        let all_state = if !cols.is_empty() && shown_in == cols.len() {
            Some(true)
        } else if shown_in > 0 {
            None
        } else {
            Some(false)
        };
        let cols2 = cols.clone();
        let list_head = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .px(u(8.))
            .py(u(4.))
            .bg(rgb(pal::SURFACE_4))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .text_size(u(fs::SM))
            .text_color(rgb(pal::SUB))
            .font_weight(FontWeight::BOLD)
            .child(
                checkbox("lcAll", all_state)
                    .tooltip(tip("いま並んでいる列をまとめて出す／隠す"))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_hidden(&cols2, all_state == Some(true), cx))),
            )
            .child(div().w(u(220.)).child("列（ドラッグで並べ替え）"))
            .child(div().w(u(150.)).child("表示名"))
            .child(div().flex_1().child("見え方（実データ 1 件）"));
        let mut list = div().id("lcList").flex().flex_col().flex_1().min_h_0().overflow_y_scroll();
        if cols.is_empty() {
            list = list.child(div().p(u(12.)).text_color(rgb(pal::SUB)).child("当たる列がありません"));
        }
        for c in &cols {
            let row = self.render_list_row(c, &t, &rows, focus.as_deref() == Some(c), sel.contains(c), window, cx);
            list = list.child(row);
        }
        let left = div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .w(gpui::relative(0.56))
            .min_h_0()
            .p(u(12.))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .child(tools)
            .child(chips)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .rounded(u(6.))
                    .overflow_hidden()
                    .child(list_head)
                    .child(list),
            );

        // ---- 右: 選んだ列の段
        let right = div().id("lcDetail").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().p(u(12.)).gap(u(8.)).children(
            match focus.as_ref().filter(|c| all.contains(c)) {
                Some(c) => self.render_detail(c, &t, &rows, window, cx),
                None => {
                    vec![div().p(u(12.)).text_color(rgb(pal::SUB)).child("左で列を選ぶと、ここで見え方を整えられます。").into_any_element()]
                }
            },
        );

        // ---- 下: 保存した設定・書き出し・保存
        let p = self.panel.as_ref()?;
        let (more, note) = (p.more, p.note.clone());
        let presets: Vec<String> = self.presets(cx).into_iter().filter(|x| x.table == self.preset_tag()).map(|x| x.name).collect();
        let dirty = self.st.is_dirty(&self.tgt);
        let count = format!(
            "{n_shown} / {} 列{}",
            all.len(),
            if sel.len() > 1 {
                format!("／ {}列を選択中（そのままドラッグでまとめて移動）", sel.len())
            } else {
                String::new()
            }
        );
        let foot = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(12.))
            .py(u(8.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .child(btn("lcMore", if more { "保存した設定・書き出し ▴" } else { "保存した設定・書き出し ▾" }).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(p) = &mut this.panel {
                        p.more = !p.more;
                    }
                    cx.notify();
                },
            )))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(count))
            .child(div().min_w_0().truncate().text_size(u(fs::SM)).text_color(rgb(pal::OK_INK)).child(if !note.is_empty() {
                note
            } else if dirty {
                "一覧に反映しています（保存すると次に開いたときも同じ形で出ます）".into()
            } else {
                String::new()
            }))
            .child(div().flex_1())
            .child(
                btn("lcReset", "既定に戻す")
                    .tooltip(tip("並び・表示・幅・表示名・書式・揃え・読み替えを戻します。作った計算列（式）は残します"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stage(
                            &["order", "hidden", "widths", "locks", "names", "formats", "aligns", "rules"],
                            |l| {
                                l.order.clear();
                                l.hidden.clear();
                                l.widths.clear();
                                l.locks.clear();
                                l.names.clear();
                                l.formats.clear();
                                l.aligns.clear();
                                l.rules.clear();
                            },
                            cx,
                        );
                        this.drop_inputs("lc:");
                    })),
            )
            .child(btn_primary("lcSave", "保存").on_click(cx.listener(|this, _, _, cx| {
                this.st.save(&this.tgt);
                this.close_panel(true, cx);
                crate::model::model(cx).update(cx, |m, cx| m.set_status("列の設定を保存しました", false, cx));
            })));
        let presets_box = more.then(|| {
            let mut b = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(6.))
                .px(u(12.))
                .py(u(8.))
                .bg(rgb(pal::SURFACE_2))
                .border_t_1()
                .border_color(rgb(pal::LINE2));
            b = b.child(div().text_size(u(fs::SM)).font_weight(FontWeight::BOLD).child("保存した設定"));
            if presets.is_empty() {
                b = b.child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("（まだありません）"));
            }
            for (i, n) in presets.iter().enumerate() {
                let (n1, n2) = (n.clone(), n.clone());
                b = b.child(
                    div()
                        .flex()
                        .items_center()
                        .border_1()
                        .border_color(rgb(pal::LINE))
                        .rounded(u(4.))
                        .bg(rgb(pal::PANE))
                        .child(
                            div()
                                .id(("ps", i))
                                .key_spot(("ps", i), Spot::default())
                                .px(u(8.))
                                .py(u(2.))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(pal::ACCBG)))
                                .tooltip(tip("押すと読み込みます"))
                                .on_click(cx.listener(move |this, _, _, cx| this.load_preset(&n1, cx)))
                                .child(n.clone()),
                        )
                        .child(
                            div()
                                .id(("psx", i))
                                .px(u(6.))
                                .text_color(rgb(pal::SUB))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(pal::DANGER)))
                                .tooltip(tip("この保存した設定を削除"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ask = Some(Ask {
                                        title: "保存した設定を削除".into(),
                                        lines: vec![format!("保存した設定「{n2}」を削除します。よろしいですか？")],
                                        input: None,
                                        buttons: vec![
                                            ("削除する".into(), "元に戻せません".into(), Act::DelPreset(n2.clone()), true),
                                            ("戻る".into(), "何もしません".into(), Act::Back, false),
                                        ],
                                    });
                                    cx.notify();
                                }))
                                .child("×"),
                        ),
                );
            }
            b.child(div().flex_1())
                .child(btn_mini("lcPresetSave", "名前を付けて登録").on_click(cx.listener(|this, _, w, cx| {
                    let inp = cx.new(|cx| gpui_component::input::InputState::new(w, cx).placeholder("設定の名前"));
                    this.ask = Some(Ask {
                        title: "名前を付けて登録".into(),
                        lines: vec!["この列の設定に名前を付けて登録します（同じ名前は上書き）".into()],
                        input: Some(inp),
                        buttons: vec![
                            ("登録する".into(), "この PC に覚えます".into(), Act::SavePreset, true),
                            ("戻る".into(), "何もしません".into(), Act::Back, false),
                        ],
                    });
                    cx.notify();
                })))
                .child(btn_mini("lcExport", "書き出し…").on_click(cx.listener(|this, _, _, cx| {
                    this.ask = Some(Ask {
                        title: "表示列の設定の書き出し".into(),
                        lines: vec!["どの設定を書き出しますか？".into()],
                        input: None,
                        buttons: vec![
                            ("すべての一覧".into(), "保存したすべての表の設定".into(), Act::ExportAll, false),
                            ("この一覧だけ".into(), "ロット表のいまの設定".into(), Act::ExportOne, true),
                            ("戻る".into(), "何もしません".into(), Act::Back, false),
                        ],
                    });
                    cx.notify();
                })))
                .child(btn_mini("lcImport", "読み込み…").on_click(cx.listener(|this, _, _, cx| this.import_layouts(cx))))
        });

        let body = div()
            .flex()
            .flex_col()
            .w(px(w))
            .h(px(h - 50.))
            .child(div().flex().flex_1().min_h_0().child(left).child(right))
            .children(presets_box)
            .child(foot.flex_none());
        let card = crate::widgets::dialog_frame(
            title,
            "一覧の見せ方",
            vec![],
            close_x("lcClose").on_click(cx.listener(|this, _, _, cx| this.try_close_panel(cx))),
            body,
        );
        // 窓の空いた所を押したら、キー（↑↓・Delete など）を表で受ける（欄を押したときは欄のまま）
        let card = card.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _: &MouseDownEvent, w, cx| {
                if !this.typing(w, cx) {
                    w.focus(&this.focus, cx);
                }
            }),
        );
        let menu = self.render_row_menu(cx);
        Some(div().child(overlay("lcPanel", card, 1, window, cx)).children(menu).into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_list_row(
        &mut self,
        c: &str,
        t: &Table,
        rows: &[Arc<columns::Row>],
        focused: bool,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_lot = c == self.lot_col;
        let hidden = t.l.hidden.iter().any(|k| k == c) && !is_lot;
        let calc = t.is_computed(c);
        let chg = t.changes(c);
        let sample = rows.iter().find(|r| !formula_blank(&t.raw_of(c, r)));
        let smp: AnyElement = match sample.map(|r| t.cell(c, r)) {
            None => div().italic().text_color(rgb(pal::FAINT)).child("（値のある行がありません）").into_any_element(),
            Some(x) if x.text != x.raw => div()
                .flex()
                .gap(u(4.))
                .min_w_0()
                .child(div().line_through().text_color(rgb(pal::SUB)).child(x.raw))
                .child(div().truncate().child(x.text))
                .into_any_element(),
            Some(x) => div().truncate().child(x.text).into_any_element(),
        };
        let inl: AnyElement = if focused {
            let e = self.input(&format!("lc:inl:{c}"), t.l.names.get(c).map(String::as_str).unwrap_or(""), c, window, cx);
            div().relative().child(Input::new(&e)).child(crate::keys::typing(&e)).into_any_element()
        } else {
            div().truncate().child(t.l.names.get(c).cloned().unwrap_or_default()).into_any_element()
        };
        let (c1, c2, c3, c4, c5) = (c.to_string(), c.to_string(), c.to_string(), c.to_string(), c.to_string());
        let sel_now = self.panel.as_ref().map(|p| p.sel.clone()).unwrap_or_default();
        let drag_cols = if selected && sel_now.len() > 1 { sel_now } else { vec![c.to_string()] };
        let label = if drag_cols.len() > 1 { format!("{} 列", drag_cols.len()) } else { t.label(c).to_string() };
        let (me, own) = (cx.entity().downgrade(), c.to_string());
        let spot = Spot::default().on(focused).follow().run(move |_, cx| {
            let _ = me.update(cx, |this, cx| {
                if let Some(p) = &mut this.panel {
                    p.sel = vec![own.clone()];
                }
                this.focus_row(&own, cx);
            });
        });
        div()
            .id(SharedString::from(format!("lc:{c}")))
            .key_spot(SharedString::from(format!("lc:{c}")), spot)
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(8.))
            .h(px(32.))
            .border_b_1()
            .border_color(rgb(pal::LINE2))
            .text_size(u(fs::MD))
            .when(selected || focused, |d| d.bg(rgb(pal::ACCBG)))
            .when(focused, |d| d.border_l_2().border_color(rgb(pal::ACC)))
            .when(hidden, |d| d.text_color(rgb(pal::SUB)))
            .hover(|s| s.bg(rgb(pal::SURFACE_4)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| this.pick_row(&c1, e, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    if let Some(p) = &mut this.panel {
                        if !p.sel.contains(&c2) {
                            p.sel = vec![c2.clone()];
                            p.focus = Some(c2.clone());
                        }
                        p.menu = Some((c2.clone(), e.position));
                    }
                    cx.notify();
                }),
            )
            .on_drag(DragCol { cols: drag_cols, label, from_panel: true }, |d, _, _, cx| cx.new(|_| DragLabel(d.label.clone().into())))
            .drag_over::<DragCol>(|s, d, _, _| if d.from_panel { s.border_t_2().border_color(rgb(pal::ACC)) } else { s })
            .on_drop(cx.listener(move |this, d: &DragCol, _, cx| {
                if d.from_panel {
                    this.drop_on_row(d, &c3, cx)
                }
            }))
            .child(
                checkbox(SharedString::from(format!("vis:{c}")), Some(!hidden))
                    .when(is_lot, |d| {
                        d.opacity(0.5).tooltip(tip("ロット番号の列は押して開くので、隠せません（並びはどこへでも動かせます）"))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !is_lot {
                            this.set_hidden(std::slice::from_ref(&c4), !hidden, cx);
                        }
                    })),
            )
            .child(div().text_color(rgb(pal::FAINT)).text_size(u(fs::SM)).child("⠿"))
            .child(
                div()
                    .w(u(190.))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .min_w_0()
                    .child(kind_mark(calc))
                    .child(div().min_w_0().truncate().child(c.to_string()))
                    .when(!chg.is_empty(), |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("chg:{c}")))
                                .flex_none()
                                .px(u(3.))
                                .rounded(u(3.))
                                .bg(rgb(pal::AMBER_SOFT))
                                .text_color(rgb(pal::AMBER_INK))
                                .text_size(u(fs::XS))
                                .tooltip(tip(format!("変えたこと: {}", chg.join("・"))))
                                .child("変"),
                        )
                    }),
            )
            .child(div().w(u(150.)).min_w_0().child(inl))
            .child(div().flex_1().min_w_0().text_size(u(fs::SM)).child(smp))
            .child(if calc {
                btn_mini(SharedString::from(format!("del:{c}")), "削除")
                    .tooltip(tip("この列を削除（保存するまでは元に戻せます）"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.remove_cols(std::slice::from_ref(&c5), cx)
                    }))
                    .into_any_element()
            } else {
                div().w(u(40.)).into_any_element()
            })
            .into_any_element()
    }

    /// 行を押した（Ctrl で足す・Shift で範囲）。
    fn pick_row(&mut self, c: &str, e: &ClickEvent, cx: &mut Context<Self>) {
        let list = self.list_cols();
        let m = e.modifiers();
        let Some(p) = &mut self.panel else { return };
        if m.control || m.platform {
            if let Some(i) = p.sel.iter().position(|k| k == c) {
                p.sel.remove(i);
            } else {
                p.sel.push(c.into());
            }
        } else if m.shift {
            let a = p.focus.as_ref().and_then(|f| list.iter().position(|k| k == f)).unwrap_or(0);
            let b = list.iter().position(|k| k == c).unwrap_or(0);
            p.sel = list[a.min(b)..=a.max(b)].to_vec();
        } else {
            p.sel = vec![c.into()];
        }
        self.focus_row(c, cx);
    }

    /// 右の欄で直す列を c にする（書きかけの欄は、列ごとに作り直す）。
    fn focus_row(&mut self, c: &str, cx: &mut Context<Self>) {
        let Some(p) = &mut self.panel else { return };
        if p.focus.as_deref() != Some(c) {
            p.focus = Some(c.into());
            self.drop_inputs("lc:name:");
            self.drop_inputs("lc:inl:");
            self.drop_inputs("lc:width:");
            self.drop_inputs("lc:pattern:");
            self.drop_inputs("lc:pre:");
            self.drop_inputs("lc:suf:");
        }
        cx.notify();
    }

    fn render_detail(
        &mut self,
        c: &str,
        t: &Table,
        rows: &[Arc<columns::Row>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let l = t.l.clone();
        let f = l.formats.get(c).cloned().unwrap_or_default();
        let a = l.aligns.get(c).cloned().unwrap_or_default();
        let calc = t.is_computed(c);
        let fsrc = l.formula(c).to_string();
        let vals: Vec<String> =
            rows.iter().map(|r| super::formula::text_of(&t.raw_of(c, r))).filter(|v| !super::formula::js_trim(v).is_empty()).collect();
        let (mut nd, mut nn) = (0, 0);
        for v in &vals {
            if columns::parse_date_time(v).is_some() {
                nd += 1;
            } else if columns::js_number(&v.replace(',', "")).is_some_and(f64::is_finite) {
                nn += 1;
            }
        }
        let guess = if vals.is_empty() {
            "値がありません"
        } else if nd as f32 >= vals.len() as f32 * 0.8 {
            "日付らしい値が多い"
        } else if nn as f32 >= vals.len() as f32 * 0.8 {
            "数値らしい値が多い"
        } else {
            "文字が多い"
        };
        let mode = if l.locks.iter().any(|k| k == c) {
            "locked"
        } else if l.width(c).is_some() {
            "manual"
        } else {
            "auto"
        };
        let mut distinct: Vec<&Arc<columns::Row>> = vec![];
        let mut seen: Vec<String> = vec![];
        for r in rows {
            let k = super::formula::text_of(&t.raw_of(c, r));
            if !k.trim().is_empty() && !seen.contains(&k) {
                seen.push(k);
                distinct.push(r);
            }
            if distinct.len() >= 3 {
                break;
            }
        }
        let n_changed = distinct.iter().filter(|r| {
            let o = t.cell(c, r);
            o.text != o.raw
        });
        let n_changed = n_changed.count();
        let step_open = self.panel.as_ref().map(|p| p.step).unwrap_or("look");
        let mut out: Vec<AnyElement> = vec![];

        // 札（名前・元の項目名・値のある行・値の種類）
        let card = div()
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
                    .items_center()
                    .gap(u(8.))
                    .child(div().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(t.label(c).to_string()))
                    .child(div().flex_1())
                    .when(calc, |d| {
                        let cc = c.to_string();
                        d.child(
                            btn_mini("lcCardDel", "削除")
                                .text_color(rgb(pal::DANGER))
                                .tooltip(tip("この作った列を削除します（保存するまでは元に戻せます）"))
                                .on_click(cx.listener(move |this, _, _, cx| this.remove_cols(std::slice::from_ref(&cc), cx))),
                        )
                    }),
            )
            .child(dl(
                if calc { "作った列" } else { "元の項目名" },
                &format!("{c}{}", if calc { "（式で作る列。見出しを押すと、式の答えで並べ替えます）" } else { "" }),
            ))
            .child(dl("値のある行", &format!("{} / {}（空欄 {}）", vals.len(), rows.len(), rows.len() - vals.len())))
            .child(dl("値の種類", guess))
            .when(c == self.lot_col, |d| {
                d.child(dl("この列について", "ダブルクリックでそのロットを開きます。隠せません（並びはどこへでも動かせます）。"))
            });
        out.push(card.into_any_element());

        // 1 見せ方
        let (look, look_set) = t.step_look(c);
        let name_in = self.input(&format!("lc:name:{c}"), l.names.get(c).map(String::as_str).unwrap_or(""), c, window, cx);
        let width_in = self.input(&format!("lc:width:{c}"), &l.width(c).map(|w| w.to_string()).unwrap_or_default(), "自動", window, cx);
        let look_body = div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(field("表示名", crate::widgets::field(&name_in, Input::new(&name_in)).into_any_element()))
            .child(field(
                "幅",
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(self.seg_of("lcW", c, &[("auto", "自動"), ("manual", "手で決める"), ("locked", "固定")], mode, cx))
                    .when(mode != "auto", |d| {
                        d.child(div().w(u(80.)).child(crate::widgets::field(&width_in, Input::new(&width_in)))).child("px")
                    })
                    .into_any_element(),
            ))
            .child(
                div()
                    .pl(u(96.))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .child(WIDTH_MODE_NOTE.iter().find(|x| x.0 == mode).map(|x| x.1).unwrap_or("")),
            )
            .child(field(
                "データの揃え",
                self.seg_of("lcAD", c, &[("", "自動"), ("left", "左"), ("center", "中央"), ("right", "右")], &a.data, cx),
            ))
            .child(field(
                "見出しの揃え",
                self.seg_of(
                    "lcAH",
                    c,
                    &[("", "中央（既定）"), ("follow", "データに合わせる"), ("left", "左"), ("right", "右")],
                    &a.head,
                    cx,
                ),
            ));
        out.push(self.step("look", "1", "見せ方", &look, look_set, step_open, look_body, cx));

        // 式 この列の作り方
        let (fxs, fx_set) = t.step_fx(c);
        let chk = if fsrc.trim().is_empty() { None } else { Some(super::formula::check(&fsrc)) };
        let conv = self.conv_word(t, c);
        let how = if let Some(d) = t.conv_of(c) {
            format!("変換表「{}」が当たっています。値はこの表の決まりで出ます（ほかの表・画面でも同じ）", d.table)
        } else if t.is_built(c) {
            format!("組み立て {}行から作った式", l.builds.get(c).map(Vec::len).unwrap_or(0))
        } else if !fsrc.trim().is_empty() {
            "書いた式".into()
        } else {
            "組み立てる（表示ルールと同じ組み立て）か、式を書いて作れます".into()
        };
        let mut fx_body = div().flex().flex_col().gap(u(6.)).child(
            div()
                .p(u(8.))
                .rounded(u(4.))
                .bg(rgb(pal::SURFACE_4))
                .font_family(crate::theme::mono_font())
                .text_size(u(fs::SM))
                .when(matches!(chk, Some(Err(_))), |d| d.text_color(rgb(pal::DANGER)))
                .when(fsrc.trim().is_empty(), |d| d.text_color(rgb(pal::SUB)))
                .child(if !fsrc.trim().is_empty() {
                    fsrc.clone()
                } else if calc {
                    "（式がまだありません）".into()
                } else {
                    "式なし（元の値のまま）".into()
                }),
        );
        fx_body = fx_body.child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(how));
        match &chk {
            Some(Ok(cols)) => {
                fx_body = fx_body.child(
                    div()
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::OK_INK))
                        .child(format!("使える式です（使っている列: {}）", if cols.is_empty() { "なし".into() } else { cols.join("、") })),
                );
                let mut tr = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(fs::SM))
                    .child(div().text_color(rgb(pal::SUB)).child("先頭3件の結果"));
                for r in rows.iter().take(3) {
                    let v = super::formula::text_of(&t.raw_of(c, r));
                    tr = tr.child(chip_code(if v.is_empty() { "（空欄）".into() } else { v }));
                }
                fx_body = fx_body.child(tr);
            }
            Some(Err(e)) => fx_body = fx_body.child(div().text_size(u(fs::SM)).text_color(rgb(pal::DANGER)).child(e.clone())),
            None => {}
        }
        let (c1, c2, c3) = (c.to_string(), c.to_string(), c.to_string());
        fx_body = fx_body.child(
            div()
                .flex()
                .flex_wrap()
                .gap(u(8.))
                .child(
                    btn_primary("lcFxOpen", if fsrc.trim().is_empty() { "作り方を作る…" } else { "作り方を開く…" })
                        .tooltip(tip("別の窓で、組み立てるか式を書いて作ります（窓の中で打っている間は一覧を描き直しません）"))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_formula(&c1, cx))),
                )
                .when(!calc && !fsrc.trim().is_empty(), |d| {
                    d.child(
                        btn("lcFxClear", "式を外す")
                            .tooltip(tip("式を外し、元のデータの値をそのまま出します"))
                            .on_click(cx.listener(move |this, _, _, cx| this.set_formula(&c2, "", None, cx))),
                    )
                })
                .when_some(conv, |d, w| {
                    d.child(
                        btn("lcConv", w)
                            .tooltip(tip("値と出す字の対応を表にします。同じ項目があるすべての表・画面・印刷に当たります"))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_conv(&c3, cx))),
                    )
                }),
        );
        out.push(self.step("fx", "式", "この列の作り方", &fxs, fx_set, step_open, fx_body, cx));

        // 2 値の整え方
        let (fmts, fmt_set) = t.step_fmt(c);
        let mut fmt_body = div().flex().flex_col().gap(u(8.)).child(field(
            "種類",
            self.seg_of("lcK", c, &[("", "そのまま"), ("number", "数値"), ("datetime", "日付・時刻"), ("text", "文字")], &f.kind, cx),
        ));
        if f.kind == "number" {
            let decs: Vec<(String, String)> = std::iter::once((String::new(), "そのまま".to_string()))
                .chain((0..=6).map(|n| (n.to_string(), format!("{n}桁"))))
                .collect();
            let decs_ref: Vec<(&str, &str)> = decs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            let cc = c.to_string();
            fmt_body = fmt_body.child(field(
                "小数桁",
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(self.seg_of("lcDec", c, &decs_ref, &f.decimals, cx))
                    .child(
                        div()
                            .id("lcThou")
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.set_format(&cc, |f| f.thousands = !f.thousands, cx)))
                            .child(checkbox("lcThouBox", Some(f.thousands)))
                            .child("3桁ごとに区切る（1,234）"),
                    )
                    .into_any_element(),
            ));
        }
        if f.kind == "datetime" {
            let pat = if f.pattern.is_empty() { "yyyy/MM/dd".to_string() } else { f.pattern.clone() };
            let presets: Vec<(&str, &str)> = DATE_PRESETS.iter().map(|p| (*p, *p)).collect();
            let pin = self.input(&format!("lc:pattern:{c}"), &pat, "yyyy/MM/dd", window, cx);
            fmt_body = fmt_body
                .child(field(
                    "形",
                    div().flex().flex_wrap().gap(u(4.)).child(self.seg_of("lcPreset", c, &presets, &pat, cx)).into_any_element(),
                ))
                .child(field(
                    "自分で指定",
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(2.))
                        .child(div().w(u(240.)).child(crate::widgets::field(&pin, Input::new(&pin))))
                        .child(
                            div()
                                .text_size(u(fs::SM))
                                .text_color(rgb(pal::SUB))
                                .child("y=年 M=月 d=日 H=時 m=分 s=秒 ddd=曜日（2つ重ねると0埋め）"),
                        )
                        .into_any_element(),
                ));
        }
        if !f.kind.is_empty() && f.kind != "datetime" {
            let pre = self.input(&format!("lc:pre:{c}"), &f.prefix, "前（例: ¥）", window, cx);
            let suf = self.input(&format!("lc:suf:{c}"), &f.suffix, "後（例: mm）", window, cx);
            fmt_body = fmt_body.child(field(
                "単位",
                div()
                    .flex()
                    .gap(u(6.))
                    .child(div().w(u(120.)).child(crate::widgets::field(&pre, Input::new(&pre))))
                    .child(div().w(u(120.)).child(crate::widgets::field(&suf, Input::new(&suf))))
                    .into_any_element(),
            ));
        }
        out.push(self.step("fmt", "2", "値の整え方", &fmts, fmt_set, step_open, fmt_body, cx));

        // 3 読み替え
        let (rs, rule_set) = t.step_rule(c);
        let names: Vec<String> = self.st.rules.keys().cloned().collect();
        let cur = l.rules.get(c).cloned().unwrap_or_default();
        let mut opts: Vec<(String, String)> = vec![(String::new(), "しない".into())];
        opts.extend(names.iter().map(|n| (n.clone(), n.clone())));
        let opts_ref: Vec<(&str, &str)> = opts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let (c3, c4, cur2) = (c.to_string(), c.to_string(), cur.clone());
        let rule_body =
            div()
                .flex()
                .flex_col()
                .gap(u(8.))
                .child(field(
                    "ルール",
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(6.))
                        .child(self.seg_of("lcRule", c, &opts_ref, &cur, cx))
                        .child(
                            btn_mini("lcRuleNew", "＋ 新しいルールを作る…")
                                .on_click(cx.listener(move |this, _, _, cx| this.open_rule("", &c3, cx))),
                        )
                        .when(!cur.is_empty(), |d| {
                            d.child(
                                btn_mini("lcRuleEdit", "ルールを編集")
                                    .on_click(cx.listener(move |this, _, _, cx| this.open_rule(&cur2, &c4, cx))),
                            )
                        })
                        .into_any_element(),
                ))
                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(
                    "読み替えが当たった行はその言葉で確定し、当たらなければ書式で整形します。どちらもできない値は元のまま表示します。",
                ));
        out.push(self.step("rule", "3", "読み替え", &rs, rule_set, step_open, rule_body, cx));

        // 結果
        let res = if distinct.is_empty() {
            "値がありません".to_string()
        } else if n_changed > 0 {
            format!("{} 件中 {n_changed} 件が変わる", distinct.len())
        } else {
            "変わりません".into()
        };
        let mut tbl = div().flex().flex_col().text_size(u(fs::SM));
        if distinct.is_empty() {
            tbl = tbl.child(div().text_color(rgb(pal::SUB)).child("値のある行がありません"));
        } else {
            tbl = tbl.child(
                div()
                    .flex()
                    .gap(u(8.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(pal::SUB))
                    .child(div().w(u(180.)).child("元の値"))
                    .child(div().w(u(20.)))
                    .child(div().child("一覧に出る値")),
            );
            for r in &distinct {
                let o = t.cell(c, r);
                let same = o.text == o.raw;
                tbl = tbl.child(
                    div()
                        .flex()
                        .gap(u(8.))
                        .py(u(2.))
                        .border_t_1()
                        .border_color(rgb(pal::LINE2))
                        .child(div().w(u(180.)).truncate().child(o.raw.clone()))
                        .child(div().w(u(20.)).child("→"))
                        .child(
                            div()
                                .flex()
                                .gap(u(6.))
                                .when(o.color == "ok", |d| d.text_color(rgb(pal::OK)).font_weight(FontWeight::BOLD))
                                .when(o.color == "ng", |d| d.text_color(rgb(pal::NG)).font_weight(FontWeight::BOLD))
                                .when(o.color == "warn", |d| d.text_color(rgb(pal::WARN_INK)).font_weight(FontWeight::BOLD))
                                .when(o.color == "muted", |d| d.text_color(rgb(pal::SUB)))
                                .child(o.text)
                                .when(same, |d| d.child(div().text_color(rgb(pal::SUB)).child("変わりません"))),
                        ),
                );
            }
        }
        out.push(self.step("result", "", "結果", &res, n_changed > 0, step_open, tbl, cx));
        out
    }

    /// 段（見出しを押して開く・畳む。開くのは 1 つ。見出しの右に今の値〈変えていれば濃く〉）。
    #[allow(clippy::too_many_arguments)]
    fn step(
        &self,
        key: &'static str,
        mark: &str,
        title: &str,
        now: &str,
        set: bool,
        open: &str,
        body: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = open == key;
        div()
            .flex()
            .flex_col()
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
            .child(
                div()
                    .id(SharedString::from(format!("step:{key}")))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(10.))
                    .py(u(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(pal::SURFACE_4)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = &mut this.panel {
                            p.step = if p.step == key { "" } else { key };
                        }
                        cx.notify();
                    }))
                    .when(!mark.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .px(u(6.))
                                .rounded(u(9.))
                                .bg(rgb(pal::HEAD))
                                .text_color(rgb(pal::PANE))
                                .text_size(u(fs::XS))
                                .font_weight(FontWeight::BOLD)
                                .child(mark.to_string()),
                        )
                    })
                    .child(div().flex_none().font_weight(FontWeight::BOLD).child(title.to_string()))
                    .child(div().flex_1())
                    // 今の値は右の丸い札（変えていれば青の濃い字。LotScope の段の見出しと同じ置き場）
                    .when(!now.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .max_w(u(260.))
                                .truncate()
                                .px(u(10.))
                                .py(u(1.))
                                .rounded(u(10.))
                                .bg(rgb(if set { pal::ACCBG } else { pal::SURFACE_2 }))
                                .text_size(u(fs::SM))
                                .text_color(rgb(if set { pal::ACC } else { pal::SUB }))
                                .when(set, |d| d.font_weight(FontWeight::BOLD))
                                .child(now.to_string()),
                        )
                    })
                    .child(div().flex_none().w(u(14.)).text_color(rgb(pal::SUB)).child(if on { "⌄" } else { "›" })),
            )
            .when(on, |d| d.child(div().px(u(12.)).pb(u(10.)).pt(u(2.)).child(body)))
            .into_any_element()
    }

    /// 切り替えの組（radio）。押すと set_choice(組, 列, 値)。
    fn seg_of(&self, group: &'static str, c: &str, opts: &[(&str, &str)], cur: &str, cx: &mut Context<Self>) -> AnyElement {
        let mut s = seg().flex_wrap();
        for (i, (v, label)) in opts.iter().enumerate() {
            let (v2, cc) = (v.to_string(), c.to_string());
            s = s.child(
                seg_btn(SharedString::from(format!("{group}:{i}")), label.to_string(), *v == cur)
                    .when(i == 0, |d| d.border_l_0())
                    .on_click(cx.listener(move |this, _, _, cx| this.set_choice(group, &cc, &v2, cx))),
            );
        }
        s.into_any_element()
    }

    fn set_choice(&mut self, group: &str, c: &str, v: &str, cx: &mut Context<Self>) {
        match group {
            "lcW" => {
                let cur = self.view.as_ref().and_then(|x| x.cols.iter().position(|k| k == c).map(|i| x.widths[i])).unwrap_or(120.);
                self.stage(
                    &["widths", "locks"],
                    |l| {
                        l.locks.retain(|k| k != c);
                        if v == "auto" {
                            l.widths.remove(c);
                        } else {
                            if l.width(c).is_none() {
                                l.set_width(c, cur);
                            }
                            if v == "locked" {
                                l.locks.push(c.into());
                            }
                        }
                    },
                    cx,
                );
                self.drop_inputs("lc:width:");
            }
            "lcAD" | "lcAH" => {
                let head = group == "lcAH";
                self.stage(
                    &["aligns"],
                    |l| {
                        let a = l.aligns.entry(c.into()).or_default();
                        if head {
                            a.head = v.into();
                        } else {
                            a.data = v.into();
                        }
                    },
                    cx,
                );
            }
            "lcK" => self.set_format(
                c,
                |f| {
                    f.kind = v.into();
                    if v == "datetime" && f.pattern.is_empty() {
                        f.pattern = "yyyy/MM/dd".into();
                    }
                },
                cx,
            ),
            "lcDec" => self.set_format(c, |f| f.decimals = v.into(), cx),
            "lcPreset" => {
                self.set_format(c, |f| f.pattern = v.into(), cx);
                self.drop_inputs("lc:pattern:");
            }
            "lcRule" => self.stage(
                &["rules"],
                |l| {
                    if v.is_empty() {
                        l.rules.remove(c);
                    } else {
                        l.rules.insert(c.into(), v.into());
                    }
                },
                cx,
            ),
            _ => {}
        }
    }

    /// 一覧の行の右クリックのメニュー（選んだ列が 2 つ以上なら、まとめての操作）。
    fn render_row_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (c, at) = self.panel.as_ref()?.menu.clone()?;
        let t = self.table();
        let sel = self.panel.as_ref().map(|p| p.sel.clone()).unwrap_or_default();
        let list = self.list_cols();
        let many = sel.contains(&c) && sel.len() > 1;
        let cols: Vec<String> = if many { list.iter().filter(|k| sel.contains(k)).cloned().collect() } else { vec![c.clone()] };
        let calcs: Vec<String> = cols.iter().filter(|k| t.is_computed(k)).cloned().collect();
        let mut items: Vec<(String, &'static str, bool)> = vec![];
        let head = if many {
            format!("{} 列を選んでいます", cols.len())
        } else {
            format!("{}{}", t.label(&c), if t.is_computed(&c) { "（作った列）" } else { "" })
        };
        if many {
            let hid = cols.iter().filter(|k| t.l.hidden.contains(k) && **k != self.lot_col).count();
            let shown = cols.iter().filter(|k| !t.l.hidden.contains(k) && **k != self.lot_col).count();
            items.push((format!("◉ 選んだ列をすべて出す（{hid}）"), "show", hid > 0));
            items.push((format!("○ 選んだ列をすべて隠す（{shown}）"), "hide", shown > 0));
            items.push(("⤒ いちばん上へ".into(), "top", true));
            items.push(("⤓ いちばん下へ".into(), "bottom", true));
            items.push((
                if calcs.is_empty() {
                    "削除できる列がありません（元データの列は隠せます）".into()
                } else {
                    format!("選んだ作った列 {} 列を削除", calcs.len())
                },
                "del",
                !calcs.is_empty(),
            ));
        } else {
            let calc = t.is_computed(&c);
            let is_lot = c == self.lot_col;
            let hidden = t.l.hidden.contains(&c) && !is_lot;
            let fx = t.l.has_formula(&c);
            let ord = t.ordered(&t.all_columns(), &self.lot_col);
            let i = ord.iter().position(|k| *k == c).unwrap_or(0);
            let changed = t.l.names.contains_key(&c)
                || t.l.formats.contains_key(&c)
                || t.l.aligns.contains_key(&c)
                || t.l.widths.contains_key(&c)
                || t.l.rules.contains_key(&c)
                || t.l.locks.contains(&c);
            items.push((
                if hidden { "◉ 一覧に出す".into() } else { "○ 一覧から隠す".into() },
                if hidden { "show" } else { "hide" },
                !is_lot,
            ));
            items.push(("✎ 表示名を変える".into(), "rename", true));
            items.push(("⤒ いちばん上へ".into(), "top", i > 0));
            items.push(("↑ 1 つ上へ".into(), "up", i > 0));
            items.push(("↓ 1 つ下へ".into(), "down", i + 1 < ord.len()));
            items.push(("⤓ いちばん下へ".into(), "bottom", i + 1 < ord.len()));
            items.push((
                if fx {
                    "ƒ 作り方を開く…".into()
                } else if calc {
                    "ƒ 作り方を作る…".into()
                } else {
                    "ƒ 作り方（式）を付ける…".into()
                },
                "fx",
                true,
            ));
            items.push(("＋ この列から新しい列を作る…".into(), "derive", true));
            if calc {
                items.push(("⧉ この列を複製".into(), "dup", true));
            }
            items.push(("↺ 見せ方・整え方を戻す".into(), "reset", changed));
            if calc {
                items.push(("この列を削除".into(), "del", true));
            } else if fx {
                items.push(("式を外す（元の値に戻す）".into(), "unfx", true));
            } else {
                items.push(("この列を削除（元データの列は削除できません。隠せます）".into(), "del", false));
            }
        }
        let mut body = div()
            .id("lcRowMenu")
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
                if let Some(p) = &mut this.panel {
                    p.menu = None;
                }
                cx.notify();
            }))
            .child(div().px(u(12.)).py(u(4.)).font_weight(FontWeight::BOLD).border_b_1().border_color(rgb(pal::LINE2)).child(head));
        for (i, (label, act, on)) in items.into_iter().enumerate() {
            let (cols2, c2, calcs2) = (cols.clone(), c.clone(), calcs.clone());
            body = body.child(
                div()
                    .id(("rm", i))
                    .px(u(12.))
                    .py(u(4.))
                    .whitespace_nowrap()
                    .when(act == "del" && on, |d| d.text_color(rgb(pal::DANGER)))
                    .when(!on, |d| d.text_color(rgb(pal::FAINT)))
                    .when(on, |d| {
                        let d = d.key_spot(("rm", i), Spot::default());
                        d.cursor_pointer().hover(|s| s.bg(rgb(pal::ACCBG))).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = &mut this.panel {
                                p.menu = None;
                            }
                            this.row_menu_act(act, &c2, &cols2, &calcs2, cx);
                        }))
                    })
                    .child(label),
            );
        }
        let me = cx.entity().downgrade();
        let shut = move |_: &mut Window, cx: &mut App| {
            let _ = me.update(cx, |this, cx| {
                if let Some(p) = &mut this.panel {
                    p.menu = None;
                }
                cx.notify();
            });
        };
        Some(
            gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(px(8.)).child(crate::keys::popup(
                "lcRowMenu",
                shut,
                body,
            )))
            .with_priority(3)
            .into_any_element(),
        )
    }

    fn row_menu_act(&mut self, act: &str, c: &str, cols: &[String], calcs: &[String], cx: &mut Context<Self>) {
        let t = self.table();
        match act {
            "show" => self.set_hidden(cols, false, cx),
            "hide" => self.set_hidden(cols, true, cx),
            "top" | "up" | "down" | "bottom" => self.move_cols(cols, act, cx),
            "rename" => {
                if let Some(p) = &mut self.panel {
                    p.focus = Some(c.into());
                    p.sel = vec![c.into()];
                    p.step = "look";
                }
                cx.notify();
            }
            "fx" => {
                if let Some(p) = &mut self.panel {
                    p.focus = Some(c.into());
                    p.step = "fx";
                }
                self.open_formula(c, cx);
            }
            "derive" => {
                let name = format!("{}2", t.label(c));
                self.add_calc(&name, &format!("[{c}]"), Some(c), None, cx);
            }
            "dup" => {
                let name = format!("{}のコピー", t.label(c));
                let f = t.l.formula(c).to_string();
                self.add_calc(&name, &f, Some(c), Some(c), cx);
            }
            "reset" => self.reset_col(c, cx),
            "del" => self.remove_cols(calcs, cx),
            "unfx" => self.set_formula(c, "", None, cx),
            _ => {}
        }
    }

    /// 窓を閉じる前に、保存していない読み替えルールの窓が無いか（作り方の窓も同じ）。
    pub(super) fn save_rules(&mut self, cx: &mut Context<Self>) {
        set_pref(cx, self.keys.rules, &self.st.rules);
        self.st.touch();
    }

    /// 読み替えルールを置く（名前 → ルール）。
    pub(super) fn put_rule(&mut self, name: &str, r: Rule, cx: &mut Context<Self>) {
        self.st.rules.insert(name.into(), r);
        self.save_rules(cx);
    }
}

type App = gpui::App;

/// 保存していない変更の窓（版 4.14 の unsaved.js: [保存して進む]・[保存せずに進む]・[戻る]。どのボタンも右に、押した後に何が起きるかを一言）。
pub(super) fn unsaved_ask(what: &str, labels: Vec<String>, save: Act, discard: Act) -> Ask {
    let polite = if what.ends_with("閉じる") { "閉じます" } else { "進みます" };
    let mut lines = vec![format!("{what}前に、次の変更をどうしますか。")];
    lines.extend(labels.into_iter().map(|l| format!("・{l}")));
    Ask {
        title: "保存していない変更があります".into(),
        lines,
        input: None,
        buttons: vec![
            ("保存して進む".into(), format!("保存してから{polite}"), save, true),
            ("保存せずに進む".into(), "直した所は消えます".into(), discard, false),
            ("戻る".into(), "この画面に残ります".into(), Act::Back, false),
        ],
    }
}

fn formula_blank(v: &super::formula::V) -> bool {
    super::formula::js_trim(&super::formula::text_of(v)).is_empty()
}

/// 列の種類の印（元データ＝灰の点・計算・操作＝青緑の ƒ。色だけで分けない）。
fn kind_mark(calc: bool) -> AnyElement {
    if calc {
        div()
            .flex_none()
            .w(u(12.))
            .text_size(u(fs::SM))
            .italic()
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(pal::XFER))
            .child("ƒ")
            .into_any_element()
    } else {
        div().flex_none().w(u(12.)).flex().justify_center().child(div().size(u(6.)).rounded(u(3.)).bg(rgb(pal::FAINT))).into_any_element()
    }
}

fn dl(k: &str, v: &str) -> Div {
    div()
        .flex()
        .gap(u(8.))
        .text_size(u(fs::SM))
        .child(div().w(u(90.)).flex_none().text_color(rgb(pal::SUB)).child(k.to_string()))
        .child(div().flex_1().min_w_0().child(v.to_string()))
}

fn field(k: &str, v: AnyElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(div().w(u(88.)).flex_none().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(k.to_string()))
        .child(div().flex_1().min_w_0().child(v))
}

pub(super) fn chip_code(s: String) -> Div {
    div()
        .px(u(6.))
        .rounded(u(3.))
        .bg(rgb(pal::SURFACE_4))
        .border_1()
        .border_color(rgb(pal::LINE))
        .font_family(crate::theme::mono_font())
        .text_size(u(fs::SM))
        .child(s)
}
