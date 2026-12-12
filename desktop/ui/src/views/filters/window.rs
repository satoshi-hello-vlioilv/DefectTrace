//! フィルタの窓（「⚲ 作る・管理…」）と、帯の「条件 ▾」の小窓。
//!
//! 窓の形は 2 回の案出しと別のエージェントの採点で T2 に決めた（program/tools/proposals/2026-11-02-filter-win*）:
//! 画面の 94%×90% の大きな窓・3 列（登録した条件と例｜作る所と大きな分布｜当てはまる画像）・
//! 窓の大きさは「中・大・全画面」か右下の角で変え、この PC に残す。

use super::text::{fmt_axis, js_num, key_of, op_text, parse_list, parse_num, Cond, Edit, EXAMPLES, OPS, SCOPES};
use super::{col, dismiss, fbtn, fctx, filters, float_below, scope_badge, Filters};
use crate::api::{api, q};
use crate::model::model;
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_primary, close_x, seg, seg_btn, tip};
use gpui::prelude::*;
use gpui::{
    div, img, px, relative, rgb, rgba, AnyElement, App, Context, Div, Entity, FontWeight, Image, MouseButton, MouseDownEvent,
    MouseMoveEvent, ObjectFit, Pixels, Point, SharedString, Subscription, Task, Window,
};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::radio::Radio;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// 窓の大きさを覚える名前（版 4.14 と同じ）。
const SIZE: &str = "dtFilterWin";
/// 見本の格子に並べる数（多いときはここまで）。
const PREV_MAX: usize = 60;
/// 見本 1 枚の幅の下限と間（版 4.14 の minmax(112px,1fr)・gap 8px）。
const PV_MIN: f32 = 112.0;
const PV_GAP: f32 = 8.0;

/// 窓の大きさ（中・大・全画面・角で変えた大きさ）。
#[derive(Clone, Copy, Debug, PartialEq)]
enum WinSize {
    M,
    L,
    Full,
    Free(f32, f32),
}

impl WinSize {
    fn load(cx: &App) -> WinSize {
        match pref::<Value>(cx, SIZE) {
            Some(Value::String(s)) if s == "m" => WinSize::M,
            Some(Value::String(s)) if s == "full" => WinSize::Full,
            Some(Value::Object(o)) => match (o.get("w").and_then(Value::as_f64), o.get("h").and_then(Value::as_f64)) {
                (Some(w), Some(h)) if w > 0.0 && h > 0.0 => WinSize::Free(w as f32, h as f32),
                _ => WinSize::L,
            },
            _ => WinSize::L,
        }
    }
    fn save(self, cx: &mut App) {
        let v = match self {
            WinSize::M => json!("m"),
            WinSize::L => json!("l"),
            WinSize::Full => json!("full"),
            WinSize::Free(w, h) => json!({"w": w, "h": h}),
        };
        set_pref(cx, SIZE, v);
    }
    /// 窓の幅と高さ（画面の大きさ vw・vh に収める。版 4.14 の .f-win.fs-*）。
    fn px(self, vw: f32, vh: f32) -> (f32, f32) {
        let (w, h) = match self {
            WinSize::M => (1120f32.min(vw * 0.94), 720f32.min(vh * 0.90)),
            WinSize::L => (1600f32.min(vw * 0.94), 940f32.min(vh * 0.90)),
            WinSize::Full => (vw - 24.0, vh - 24.0),
            WinSize::Free(w, h) => (w.min(vw - 16.0), h.min(vh - 16.0)),
        };
        (w.max(900f32.min(vw * 0.96)).min(vw), h.max(540f32.min(vh * 0.92)).min(vh))
    }
}

/// 条件 1 つの入力欄（数・範囲の 2 つ目・数の並び）。
struct CondIns {
    v: Entity<InputState>,
    v2: Entity<InputState>,
    list: Entity<InputState>,
}

/// 開いている選ぶ欄（条件の番号と、項目・比べ方・つなぎ方）。
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Field(usize),
    Op(usize),
    All,
}

/// 右の列の数の字。
#[derive(Clone, Debug, PartialEq)]
enum Live {
    NoLot,
    /// 値を入れる前（このロットの全部）
    All(usize),
    /// 当てはまる画像・全部・当てはまる欠陥・全部の欠陥
    Hit(u64, usize, u64, u64),
    Err(String),
}

/// 項目の分布（このロット）。
struct Hist {
    key: String,
    n: u64,
    min: f64,
    max: f64,
    bins: Vec<u64>,
}

/// 欠陥のフィルタの窓（と帯の「条件 ▾」の小窓。Esc はどちらも閉じる）
pub struct FilterWindow {
    pub open: bool,
    /// 帯の「条件 ▾」の小窓
    pub pick: bool,
    f: Entity<Filters>,
    size: WinSize,
    /// 右下の角で大きさを変えているところ（つかんだ所・そのときの幅と高さ）
    resizing: Option<(Point<Pixels>, f32, f32)>,
    edit: Option<Edit>,
    scope: String,
    name_in: Option<Entity<InputState>>,
    ins: Vec<CondIns>,
    menu: Option<Menu>,
    live: Live,
    /// 右の列に並べる画像（cab/name）と、値を入れる前（全部・薄く）か
    prev: Vec<String>,
    prev_all: bool,
    hist: Option<Hist>,
    err: String,
    /// 消す前の確かめ中の条件（もう一度押すと消す）
    armed: Option<String>,
    thumbs: HashMap<String, Option<Arc<Image>>>,
    preview_task: Option<Task<()>>,
    armed_task: Option<Task<()>>,
    input_subs: Vec<Subscription>,
    _subs: Vec<Subscription>,
}

impl FilterWindow {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let f = filters(cx);
        let sub = cx.observe(&f, |me, f, cx| {
            // 項目が届く前に開いた窓は、届いたら項目を入れ直す
            let fields = f.read(cx).fields.clone();
            if let Some(e) = me.edit.as_mut() {
                if !fields.is_empty() {
                    for c in e.conds.iter_mut().filter(|c| c.field.is_empty()) {
                        c.field = Edit::blank(&fields).conds[0].field.clone();
                    }
                }
            }
            cx.notify();
        });
        FilterWindow {
            open: false,
            pick: false,
            f,
            size: WinSize::load(cx),
            resizing: None,
            edit: None,
            scope: "mine".into(),
            name_in: None,
            ins: vec![],
            menu: None,
            live: Live::NoLot,
            prev: vec![],
            prev_all: true,
            hist: None,
            err: String::new(),
            armed: None,
            thumbs: HashMap::new(),
            preview_task: None,
            armed_task: None,
            input_subs: vec![],
            _subs: vec![sub],
        }
    }

    // ---------------------------------------------------------------- 開く・閉じる
    pub fn set_pick(&mut self, on: bool, cx: &mut Context<Self>) {
        self.pick = on;
        if on {
            self.f.update(cx, |f, cx| f.load_counts(cx));
        }
        cx.notify();
    }

    pub fn toggle_pick(&mut self, cx: &mut Context<Self>) {
        self.set_pick(!self.pick, cx);
    }

    /// 窓を開く（edit: 直す条件。None なら作りかけか新しく）。
    pub fn open_win(&mut self, edit: Option<Value>, window: &mut Window, cx: &mut Context<Self>) {
        self.pick = false;
        self.f.update(cx, |f, cx| {
            f.load_fields(cx);
            f.load_counts(cx);
        });
        match edit {
            Some(f) => {
                self.scope = f["scope"].as_str().unwrap_or("mine").to_string();
                self.edit = Some(Edit::from_json(&f));
            }
            None if self.edit.is_some() => {}
            None => self.edit = Some(Edit::blank(&self.f.read(cx).fields)),
        }
        self.open = true;
        self.err.clear();
        self.size = WinSize::load(cx);
        self.rebuild(window, cx);
        self.preview(cx);
        cx.notify();
    }

    // ---------------------------------------------------------------- 作っている条件
    /// 入力欄を、作っている条件から作り直す（条件の数・比べ方が変わったとき）。
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.edit.clone() else { return };
        self.input_subs.clear();
        let mk = |v: String, ph: &str, window: &mut Window, cx: &mut Context<Self>| {
            let ph = ph.to_string();
            cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(v))
        };
        let name = mk(e.name.clone(), "例: 長い穴", window, cx);
        let ins: Vec<CondIns> = e
            .conds
            .iter()
            .map(|c| CondIns {
                v: mk(if c.op == "in" { String::new() } else { js_num(&c.v) }, "", window, cx),
                v2: mk(js_num(&c.v2), "", window, cx),
                list: mk(
                    c.v.as_array().map(|a| a.iter().map(js_num).collect::<Vec<_>>().join(",")).unwrap_or_default(),
                    "1,2,3",
                    window,
                    cx,
                ),
            })
            .collect();
        let mut subs = vec![cx.subscribe(&name, Self::on_input)];
        for i in &ins {
            subs.push(cx.subscribe(&i.v, Self::on_input));
            subs.push(cx.subscribe(&i.v2, Self::on_input));
            subs.push(cx.subscribe(&i.list, Self::on_input));
        }
        self.input_subs = subs;
        self.name_in = Some(name);
        self.ins = ins;
    }

    fn on_input(&mut self, _: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>) {
        if matches!(e, InputEvent::Change) {
            self.read_edit(cx);
            self.preview(cx);
        }
    }

    /// 作っている条件を、入力欄から読む（分類・面の「のどれか」は押したときに入れている）。
    fn read_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_mut() else { return };
        if let Some(n) = &self.name_in {
            e.name = n.read(cx).value().trim().to_string();
        }
        for (c, i) in e.conds.iter_mut().zip(&self.ins) {
            if c.op == "in" {
                if names_for(&c.field, cx).is_none() {
                    c.v = parse_list(&i.list.read(cx).value());
                }
            } else {
                c.v = parse_num(&i.v.read(cx).value());
                c.v2 = if c.op == "between" { parse_num(&i.v2.read(cx).value()) } else { json!("") };
            }
        }
    }

    fn new_edit(&mut self, e: Edit, window: &mut Window, cx: &mut Context<Self>) {
        self.edit = Some(e);
        self.menu = None;
        self.err.clear();
        self.rebuild(window, cx);
        self.preview(cx);
        cx.notify();
    }

    fn set_field(&mut self, i: usize, v: String, window: &mut Window, cx: &mut Context<Self>) {
        self.read_edit(cx);
        if let Some(c) = self.edit.as_mut().and_then(|e| e.conds.get_mut(i)) {
            c.field = v;
            if c.op == "in" {
                c.v = json!([]);
            }
        }
        self.menu = None;
        self.rebuild(window, cx);
        self.preview(cx);
        cx.notify();
    }

    fn set_op(&mut self, i: usize, op: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.read_edit(cx);
        if let Some(c) = self.edit.as_mut().and_then(|e| e.conds.get_mut(i)) {
            let was_in = c.op == "in";
            c.op = op.to_string();
            if op == "in" {
                c.v = json!([]);
            } else if was_in {
                c.v = json!("");
            }
        }
        self.menu = None;
        self.rebuild(window, cx);
        self.preview(cx);
        cx.notify();
    }

    fn toggle_in(&mut self, i: usize, k: f64, on: bool, cx: &mut Context<Self>) {
        if let Some(c) = self.edit.as_mut().and_then(|e| e.conds.get_mut(i)) {
            let mut vs: Vec<f64> = c.v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            vs.retain(|x| *x != k);
            if on {
                vs.push(k);
            }
            c.v = json!(vs);
        }
        self.preview(cx);
        cx.notify();
    }

    fn add_cond(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_edit(cx);
        let f = self.f.read(cx).fields.first().map(|f| f.0.clone()).unwrap_or_default();
        if let Some(e) = self.edit.as_mut() {
            e.conds.push(Cond::new(&f, ">="));
        }
        self.rebuild(window, cx);
        cx.notify();
    }

    fn remove_cond(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.read_edit(cx);
        let fields = self.f.read(cx).fields.clone();
        if let Some(e) = self.edit.as_mut() {
            if i < e.conds.len() {
                e.conds.remove(i);
            }
            if e.conds.is_empty() {
                *e = Edit::blank(&fields);
            }
        }
        self.rebuild(window, cx);
        self.preview(cx);
        cx.notify();
    }

    fn use_example(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (_, name, field, op) = EXAMPLES[i];
        let mut c = Cond::new(field, op);
        if op == "between" {
            c.v2 = json!("");
        }
        self.new_edit(Edit { id: String::new(), name: name.into(), all: true, conds: vec![c] }, window, cx);
        // 値を入れる所へ（分類・面は押して選ぶ）
        if op != "in" {
            if let Some(v) = self.ins.first().map(|i| i.v.clone()) {
                v.update(cx, |s, cx| s.focus(window, cx));
            }
        }
    }

    // ---------------------------------------------------------------- 当てはまる画像・分布
    /// 当てはまる画像を数え、見本を並べる（入れている間は 250ms 待つ）。
    fn preview(&mut self, cx: &mut Context<Self>) {
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update(cx, |me, cx| me.preview_now(cx));
        }));
    }

    fn preview_now(&mut self, cx: &mut Context<Self>) {
        self.load_hist(cx);
        let Some(c) = fctx(cx) else {
            self.live = Live::NoLot;
            self.prev.clear();
            cx.notify();
            return;
        };
        let Some(e) = self.edit.clone() else { return };
        if !e.ready() {
            // 値を入れる前は、このロットの画像を並べ、値を入れると絞られることを見せる
            self.live = Live::All(c.total);
            self.prev = model(cx).read(cx).items.iter().map(|it| it.mkey()).collect();
            self.prev_all = true;
            cx.notify();
            return;
        }
        let mut f = e.to_json();
        if e.name.is_empty() {
            f["name"] = json!("（名前なし）");
        }
        let t = api(cx).send(cx, "POST", "/api/filters/apply", json!({"lot": c.lot, "g": c.g, "filters": [f]}));
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                match r {
                    Ok(r) => {
                        let n = |k: &str| r[k].as_u64().unwrap_or(0);
                        me.live = Live::Hit(n("nimg"), c.total, n("ndet"), n("totaldet"));
                        me.prev = r["keys"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                            .unwrap_or_default();
                        me.prev_all = false;
                    }
                    Err(e) => me.live = Live::Err(e),
                }
                cx.notify();
            });
        }));
    }

    /// 1 つ目の数の条件の項目の分布（このロット）。
    fn load_hist(&mut self, cx: &mut Context<Self>) {
        let Some(c) = fctx(cx) else { return };
        let Some(field) = self.hist_cond().map(|x| x.field) else {
            self.hist = None;
            return;
        };
        let key = format!("{}|{field}", c.lot);
        if self.hist.as_ref().is_some_and(|h| h.key == key) {
            return;
        }
        let t = api(cx).get(cx, "/api/filters/hist", q(&[("lot", &c.lot), ("field", &field)]));
        cx.spawn(async move |this, cx| {
            if let Ok(h) = t.await {
                let _ = this.update(cx, |me, cx| {
                    me.hist = Some(Hist {
                        key,
                        n: h["n"].as_u64().unwrap_or(0),
                        min: h["min"].as_f64().unwrap_or(0.0),
                        max: h["max"].as_f64().unwrap_or(0.0),
                        bins: h["bins"].as_array().map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0)).collect()).unwrap_or_default(),
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn hist_cond(&self) -> Option<Cond> {
        self.edit.as_ref()?.conds.iter().find(|c| c.op != "in" && !c.field.is_empty()).cloned()
    }

    // ---------------------------------------------------------------- 絞る・保存・消す
    /// 「絞るだけ（保存しない）」。
    pub fn narrow_only(&mut self, cx: &mut Context<Self>) {
        self.read_edit(cx);
        let Some(e) = self.edit.clone() else { return };
        if !e.ready() {
            self.err = "条件の値を入れてください".into();
            cx.notify();
            return;
        }
        let mut f = e.to_json();
        f["name"] = json!(if e.name.is_empty() { "今だけの条件" } else { &e.name });
        f["scope"] = json!("temp");
        self.open = false;
        self.f.update(cx, |me, cx| {
            me.temp = Some(f);
            me.apply(cx);
        });
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.read_edit(cx);
        let Some(e) = self.edit.clone() else { return };
        let t = api(cx).send(cx, "POST", "/api/filters", json!({"scope": self.scope, "filter": e.to_json()}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| match r {
                Err(e) => {
                    me.err = e;
                    cx.notify();
                }
                Ok(saved) => {
                    let k = key_of(&saved);
                    me.f.update(cx, |f, cx| {
                        f.load_list(cx, move |f, cx| {
                            f.counts.remove(&k);
                            f.toggle(&k, true, cx);
                        })
                    });
                    let fields = me.f.read(cx).fields.clone();
                    me.edit = Some(Edit::blank(&fields));
                    me.name_in = None;
                    me.ins.clear();
                    me.open = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn delete(&mut self, k: String, cx: &mut Context<Self>) {
        if self.armed.as_ref() != Some(&k) {
            self.armed = Some(k);
            self.armed_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |me, cx| {
                    me.armed = None;
                    cx.notify();
                });
            }));
            cx.notify();
            return;
        }
        self.armed = None;
        let (scope, id) = k.split_once(':').unwrap_or(("", ""));
        let t = api(cx).send_bytes(cx, "DELETE", "/api/filters", q(&[("scope", scope), ("id", id)]), vec![]);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| match r {
                Err(e) => {
                    me.err = e;
                    cx.notify();
                }
                Ok(_) => me.f.update(cx, |f, cx| {
                    f.load_list(cx, move |f, cx| {
                        f.counts.remove(&k);
                        f.apply(cx);
                    })
                }),
            });
        })
        .detach();
    }

    /// 撮影の場面: 1 つ目の条件に値を入れる。
    pub fn scene_value(&mut self, v: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.ins.first().map(|i| i.v.clone()) {
            let v = v.to_string();
            i.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.read_edit(cx);
        self.preview_now(cx);
    }

    // ---------------------------------------------------------------- 描く: 登録した条件（小窓と窓で同じ形）
    fn lib(&self, tools: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (list, problems) = {
            let f = self.f.read(cx);
            (f.list.clone(), f.problems.clone())
        };
        if list.is_empty() && problems.is_empty() {
            return vec![hint("登録した条件はまだありません。「⚲ 作る・管理…」で作ります").into_any_element()];
        }
        let mut out = vec![];
        for (sc, _, long) in SCOPES {
            let items: Vec<Value> = list.iter().filter(|x| x["scope"] == sc).cloned().collect();
            let mut sec = div().flex().flex_col().gap(px(2.)).mt(u(4.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .mb(px(2.))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(scope_badge(sc))
                    .child(long),
            );
            if items.is_empty() {
                sec = sec.child(hint("なし").pl(u(22.)));
            }
            for x in items {
                sec = sec.child(self.lib_item(&x, tools, cx));
            }
            out.push(sec.into_any_element());
        }
        if !problems.is_empty() {
            out.push(div().text_size(u(fs::SM)).text_color(rgb(pal::NG)).child(problems.join(" / ")).into_any_element());
        }
        out
    }

    fn lib_item(&self, x: &Value, tools: bool, cx: &mut Context<Self>) -> AnyElement {
        let fr = self.f.read(cx);
        let k = key_of(x);
        let on = fr.active.contains(&k);
        let txt = fr.text(x, cx);
        let n = fr.counts.get(&k).copied().flatten();
        let can = fr.can_write(x);
        let fe = self.f.clone();
        let toggle = move |on: bool, fe: Entity<Filters>, k: String| {
            move |_: &_, _: &mut Window, cx: &mut App| fe.update(cx, |f, cx| f.toggle(&k, on, cx))
        };
        let id = |p: &str| SharedString::from(format!("{p}-{}-{k}", if tools { "w" } else { "p" }));
        let mut row = div()
            .id(id("f-item"))
            .flex()
            .items_center()
            .gap(u(6.))
            .py(px(2.))
            .text_size(u(fs::MD))
            .tooltip(tip(txt.clone()))
            .child(Checkbox::new(id("f-on")).checked(on).on_click({
                let (fe, k) = (fe.clone(), k.clone());
                move |v: &bool, _, cx: &mut App| fe.update(cx, |f, cx| f.toggle(&k, *v, cx))
            }))
            .child(
                div()
                    .id(id("f-nm"))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(u(6.))
                    .cursor_pointer()
                    .on_click(toggle(!on, fe.clone(), k.clone()))
                    .child(div().flex_none().child(x["name"].as_str().unwrap_or("").to_string()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(u(fs::SM))
                            .text_color(rgb(pal::SUB))
                            .child(txt),
                    ),
            )
            .child(div().flex_none().text_size(u(fs::MD)).whitespace_nowrap().child(n.map(|n| format!("{n} 枚")).unwrap_or_default()));
        if tools && can {
            let (xe, ke) = (x.clone(), k.clone());
            let armed = self.armed.as_ref() == Some(&k);
            row = row
                .child(
                    mini(id("f-edit"), "✎")
                        .tooltip(tip("直す"))
                        .on_click(cx.listener(move |me, _, w, cx| me.open_win(Some(xe.clone()), w, cx))),
                )
                .child(
                    mini(id("f-del"), if armed { "もう一度押すと消す" } else { "×" })
                        .text_color(rgb(pal::NG))
                        .tooltip(tip("消す"))
                        .on_click(cx.listener(move |me, _, _, cx| me.delete(ke.clone(), cx))),
                );
        }
        row.into_any_element()
    }

    /// 帯の「条件 ▾」の小窓の中身。
    pub fn pick_box(&mut self, vh: f32, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib(false, cx);
        div()
            .id("fPop")
            .occlude()
            .mt(u(4.))
            .w(u(520.))
            .max_h(px(vh * 0.6))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(u(6.))
            .px(u(14.))
            .py(u(12.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .text_size(u(fs::MD))
            .child(div().font_weight(FontWeight::BOLD).child("登録した条件（チェックで重ねる）"))
            .children(lib)
            .child(hint("チェックした条件を、どれも満たす欠陥の画像だけを出します"))
            .into_any_element()
    }

    // ---------------------------------------------------------------- 描く: 窓
    fn lib_col(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let have: Vec<String> = self.f.read(cx).fields.iter().map(|f| f.0.clone()).collect();
        let exs: Vec<AnyElement> = EXAMPLES
            .iter()
            .enumerate()
            .filter(|(_, e)| have.iter().any(|h| h == e.2))
            .map(|(i, e)| {
                div()
                    .id(SharedString::from(format!("f-ex-{i}")))
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(col::EX_LINE))
                    .bg(rgb(pal::PANE))
                    .text_color(rgb(pal::ACC))
                    .text_size(u(fs::MD))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(pal::ACCBG)))
                    .on_click(cx.listener(move |me, _, w, cx| me.use_example(i, w, cx)))
                    .child(e.0)
                    .into_any_element()
            })
            .collect();
        let lib = self.lib(true, cx);
        div()
            .id("fLib")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(270.))
            .gap(u(4.))
            .px(u(14.))
            .py(u(12.))
            .bg(rgb(col::BAND))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .overflow_y_scroll()
            .text_size(u(fs::MD))
            .child(div().font_weight(FontWeight::BOLD).child("登録した条件（チェックで重ねる）"))
            .children(lib)
            .child(hint("チェックした条件を、どれも満たす欠陥の画像だけを出します"))
            .when(!exs.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .mt(u(12.))
                        .pt(u(12.))
                        .border_t_1()
                        .border_color(rgb(pal::LINE))
                        .child(div().font_weight(FontWeight::BOLD).child("例から作る"))
                        .children(exs)
                        .child(hint("押すと右に条件の形が入ります。値を入れて確かめ、保存します")),
                )
            })
    }

    /// 選ぶ欄（押すと下に並びが開く）。
    fn select(&self, id: String, label: String, w: f32, menu: Menu, opts: Vec<(String, String)>, cx: &mut Context<Self>) -> AnyElement {
        let open = self.menu == Some(menu);
        let cur = label.clone();
        let list = div()
            .id(SharedString::from(format!("{id}-list")))
            .occlude()
            .mt(px(2.))
            .min_w(px(w))
            .max_h(u(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .py(u(4.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(4.))
            .shadow_lg()
            .children(opts.into_iter().enumerate().map(|(i, (v, t))| {
                let on = t == cur;
                div()
                    .id(SharedString::from(format!("{id}-o{i}")))
                    .px(u(10.))
                    .py(u(4.))
                    .text_size(u(14.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)))
                    .hover(|s| s.bg(rgb(pal::ACCBG)))
                    .on_click(cx.listener(move |me, _, w, cx| me.pick_menu(menu, &v, w, cx)))
                    .child(t)
            }));
        div()
            .relative()
            .flex_none()
            .child(
                div()
                    .id(SharedString::from(id.clone()))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .w(px(w))
                    .h(u(30.))
                    .px(u(8.))
                    .border_1()
                    .border_color(if open { rgb(pal::ACC) } else { rgb(pal::LINE) })
                    .rounded(u(4.))
                    .bg(rgb(pal::PANE))
                    .text_size(u(14.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |me, _, _, cx| {
                        me.menu = if me.menu == Some(menu) { None } else { Some(menu) };
                        cx.notify();
                    }))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label))
                    .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("▾")),
            )
            .when(open, |d| d.child(float_below(false, list)))
            .into_any_element()
    }

    fn pick_menu(&mut self, menu: Menu, v: &str, window: &mut Window, cx: &mut Context<Self>) {
        match menu {
            Menu::Field(i) => self.set_field(i, v.to_string(), window, cx),
            Menu::Op(i) => self.set_op(i, v, window, cx),
            Menu::All => {
                self.read_edit(cx);
                if let Some(e) = self.edit.as_mut() {
                    e.all = v == "1";
                }
                self.menu = None;
                self.preview(cx);
                cx.notify();
            }
        }
    }

    fn cond_row(&self, i: usize, c: &Cond, cx: &mut Context<Self>) -> AnyElement {
        let fields = self.f.read(cx).fields.clone();
        let flabel = fields.iter().find(|f| f.0 == c.field).map(|f| f.1.clone()).unwrap_or_else(|| c.field.clone());
        let field_opts: Vec<(String, String)> = if fields.is_empty() { vec![(c.field.clone(), c.field.clone())] } else { fields };
        let op_opts: Vec<(String, String)> = OPS.iter().map(|(o, t)| (o.to_string(), t.to_string())).collect();
        let mut row = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(self.select(format!("f-field-{i}"), flabel, 172.0, Menu::Field(i), field_opts, cx))
            .child(self.select(format!("f-op-{i}"), op_text(&c.op), 118.0, Menu::Op(i), op_opts, cx));
        let ins = &self.ins[i.min(self.ins.len().saturating_sub(1))];
        row = match (c.op.as_str(), names_for(&c.field, cx)) {
            ("in", Some(names)) => {
                let vs: Vec<f64> = c.v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                row.child(div().flex().flex_wrap().gap(u(10.)).children(names.into_iter().map(|(k, name)| {
                    let kv: f64 = k.parse().unwrap_or(f64::NAN);
                    Checkbox::new(SharedString::from(format!("f-in-{i}-{k}")))
                        .checked(vs.contains(&kv))
                        .label(name)
                        .on_click(cx.listener(move |me, v: &bool, _, cx| me.toggle_in(i, kv, *v, cx)))
                })))
            }
            ("in", None) => row.child(Input::new(&ins.list).w(u(110.)).h(u(30.))),
            ("between", _) => row.child(Input::new(&ins.v).w(u(80.)).h(u(30.))).child("〜").child(Input::new(&ins.v2).w(u(80.)).h(u(30.))),
            _ => row.child(Input::new(&ins.v).w(u(80.)).h(u(30.))),
        };
        row.child(
            mini(SharedString::from(format!("f-rm-{i}")), "×")
                .text_color(rgb(pal::NG))
                .tooltip(tip("この条件を外す"))
                .on_click(cx.listener(move |me, _, w, cx| me.remove_cond(i, w, cx))),
        )
        .into_any_element()
    }

    fn hist_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.hist_cond()?;
        let h = self.hist.as_ref().filter(|h| h.n > 0)?;
        let fr = self.f.read(cx);
        let label = fr.fields.iter().find(|f| f.0 == c.field).map(|f| f.1.clone()).unwrap_or_else(|| c.field.clone());
        let nb = h.bins.len().max(1);
        let w = (h.max - h.min) / nb as f64;
        let max = h.bins.iter().copied().max().unwrap_or(1).max(1);
        let span = if h.max > h.min { h.max - h.min } else { 1.0 };
        let at = |x: f64| (((x - h.min) / span).clamp(0.0, 1.0)) as f32;
        let bars = h.bins.iter().enumerate().map(|(i, &n)| {
            let x = h.min + (i as f64 + 0.5) * w;
            let mut bar = div().flex_none().w_full().bg(if c.covers(x, w) { rgb(pal::ACC) } else { rgb(col::BAR) });
            bar.style().flex_grow = Some(n as f32);
            bar.style().flex_basis = Some(px(0.).into());
            if n > 0 {
                bar = bar.min_h(px(2.));
            }
            let mut gap = div().flex_none().w_full();
            gap.style().flex_grow = Some((max - n) as f32);
            gap.style().flex_basis = Some(px(0.).into());
            div()
                .id(SharedString::from(format!("f-bin-{i}")))
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(3.))
                .h_full()
                .tooltip(tip(format!("{}〜{}: {n}", fmt_axis(h.min + i as f64 * w), fmt_axis(h.min + (i + 1) as f64 * w))))
                .child(gap)
                .child(bar)
        });
        // 入れた値の線と札（札は入れた値のまま: 2 を 2.0 にしない）・当てはまる所の淡い地
        let mut marks: Vec<AnyElement> = vec![];
        let line = |x: f64, t: String, right: bool| {
            let a = at(x);
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(a))
                .border_l_2()
                .border_color(rgb(col::MARK))
                .child({
                    let lab = div()
                        .absolute()
                        .top(px(3.))
                        .px(u(6.))
                        .rounded(u(4.))
                        .bg(rgb(col::MARK))
                        .text_color(rgb(pal::PANE))
                        .text_size(u(fs::SM))
                        .font_weight(FontWeight::BOLD)
                        .whitespace_nowrap()
                        .child(t);
                    if right {
                        lab.right(px(3.))
                    } else {
                        lab.left(px(3.))
                    }
                })
                .into_any_element()
        };
        let shade = |a: f32, b: f32| {
            div().absolute().top_0().bottom_0().left(relative(a)).w(relative((b - a).max(0.0))).bg(rgba(col::SHADE)).into_any_element()
        };
        if let Some(v) = c.v.as_f64() {
            let ot = op_text(&c.op);
            match c.op.as_str() {
                "between" if c.v2.as_f64().is_some() => {
                    let v2 = c.v2.as_f64().unwrap_or(v);
                    marks.push(shade(at(v), at(v2)));
                    marks.push(line(v, format!("≥ {}", js_num(&c.v)), false));
                    marks.push(line(v2, format!("≤ {}", js_num(&c.v2)), true));
                }
                ">=" | ">" => {
                    marks.push(shade(at(v), 1.0));
                    marks.push(line(v, format!("{ot} {}", js_num(&c.v)), at(v) > 0.8));
                }
                "<=" | "<" => {
                    marks.push(shade(0.0, at(v)));
                    marks.push(line(v, format!("{ot} {}", js_num(&c.v)), at(v) > 0.8));
                }
                _ => marks.push(line(v, format!("{ot} {}", js_num(&c.v)), at(v) > 0.8)),
            }
        }
        let axis = [h.min, (h.min + h.max) / 2.0, h.max].map(|x| div().child(fmt_axis(x)));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .flex_1()
                .min_h(u(170.))
                .max_h(u(380.))
                .child(hint(format!("{label} の分布（このロット {}〜{}・濃い所が当てはまる）", fmt_axis(h.min), fmt_axis(h.max))))
                .child(
                    div()
                        .relative()
                        .flex()
                        .items_end()
                        .gap(px(2.))
                        .flex_1()
                        .min_h_0()
                        .pt(px(22.))
                        .px(u(6.))
                        .border_1()
                        .border_color(rgb(pal::LINE))
                        .rounded(u(6.))
                        .bg(rgb(col::RES_BG))
                        .children(bars)
                        .child(div().absolute().top_0().bottom_0().left(u(6.)).right(u(6.)).children(marks)),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .px(u(6.))
                        .font_family(mono_font())
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::SUB))
                        .children(axis),
                )
                .into_any_element(),
        )
    }

    fn editor_col(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(e) = self.edit.clone() else { return div().id("fEd") };
        let dev = self.f.read(cx).developer;
        let rows: Vec<AnyElement> = e.conds.iter().enumerate().map(|(i, c)| self.cond_row(i, c, cx)).collect();
        let all_opts = vec![("1".to_string(), "すべて満たす（かつ）".to_string()), ("0".to_string(), "どれか（または）".to_string())];
        let all_label = if e.all { all_opts[0].1.clone() } else { all_opts[1].1.clone() };
        let all = (e.conds.len() > 1).then(|| self.select("fAll".into(), all_label, 190.0, Menu::All, all_opts, cx));
        let scope = |sc: &'static str, what: &'static str, ok: bool, tipx: &'static str, cx: &mut Context<Self>| {
            let on = self.scope == sc;
            Radio::new(SharedString::from(format!("fsc-{sc}")))
                .checked(on)
                .disabled(!ok)
                .tooltip(tipx)
                .on_click(cx.listener(move |me, _: &bool, _, cx| {
                    me.scope = sc.to_string();
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .whitespace_nowrap()
                        .when(!ok, |d| d.text_color(rgb(col::OFF)))
                        .child(scope_badge(sc))
                        .child(what),
                )
        };
        let name = self.name_in.clone();
        div()
            .id("fEd")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(u(440.))
            .gap(u(10.))
            .px(u(16.))
            .py(u(12.))
            .text_size(u(14.))
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_1().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(if e.id.is_empty() {
                        "新しい条件を作る"
                    } else {
                        "条件を直す"
                    }))
                    .child(fbtn("f-new", "＋ 新しく").on_click(cx.listener(|me, _, w, cx| {
                        let fields = me.f.read(cx).fields.clone();
                        me.new_edit(Edit::blank(&fields), w, cx)
                    }))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_none().w(u(52.)).text_color(rgb(pal::SUB)).text_size(u(fs::MD)).child("名前"))
                    .children(name.map(|n| Input::new(&n).w(u(240.)).h(u(30.)))),
            )
            .child(
                div().flex().flex_col().gap(u(6.)).children(rows).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .child(fbtn("f-add", "＋ 条件").on_click(cx.listener(|me, _, w, cx| me.add_cond(w, cx))))
                        .children(all),
                ),
            )
            .children(self.hist_view(cx))
            .child(
                div().flex().flex_col().gap(u(4.)).child(div().text_color(rgb(pal::SUB)).text_size(u(fs::MD)).child("置き場")).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(u(14.))
                        .child(scope("mine", "この PC", true, "この PC だけに保存します", cx))
                        .child(scope("share", "だれでも", true, "共有の置き場に保存します（だれでも使えます）", cx))
                        .child(scope(
                            "def",
                            "開発者だけ",
                            dev,
                            if dev {
                                "全員の既定の条件として保存します"
                            } else {
                                "既定の条件は開発者だけが保存できます"
                            },
                            cx,
                        )),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(u(6.))
                    .child(div().text_size(u(12.5)).text_color(rgb(pal::NG)).child(self.err.clone()))
                    .child(fbtn("f-temp", "絞るだけ（保存しない）").on_click(cx.listener(|me, _, _, cx| me.narrow_only(cx))))
                    .child(
                        btn_primary("f-save", "保存")
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(u(12.5))
                            .on_click(cx.listener(|me, _, _, cx| me.save(cx))),
                    ),
            )
    }

    fn thumb(&mut self, lot: &str, g: &str, key: &str, cx: &mut Context<Self>) -> Option<Arc<Image>> {
        let (cab, name) = key.split_once('/').unwrap_or((key, ""));
        let query = q(&[("lot", lot), ("g", g), ("cab", cab), ("name", name)]);
        if let Some(v) = self.thumbs.get(&query) {
            return v.clone();
        }
        self.thumbs.insert(query.clone(), None);
        let t = api(cx).image(cx, "/thumb", query.clone());
        cx.spawn(async move |this, cx| {
            if let Ok(im) = t.await {
                let _ = this.update(cx, |me, cx| {
                    me.thumbs.insert(query, Some(im));
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }

    fn res_col(&mut self, res_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let live: AnyElement = match &self.live {
            Live::NoLot => div().child("ロットを開くと、当てはまる画像の数が出ます").into_any_element(),
            Live::Err(e) => div().text_color(rgb(pal::NG)).child(e.clone()).into_any_element(),
            Live::All(t) => div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .child("このロットの画像 ")
                .child(big_n(t.to_string()))
                .child(" 枚")
                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("（条件の値を入れると、当てはまる画像だけに絞られます）"))
                .into_any_element(),
            Live::Hit(n, t, nd, td) => div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .child("当てはまる画像 ")
                .child(big_n(n.to_string()))
                .child(format!(" / {t} 枚（欠陥 {nd} / {td}）"))
                .into_any_element(),
        };
        let c = fctx(cx);
        let cols = (((res_w - 28.0 - 10.0) + PV_GAP) / (PV_MIN + PV_GAP)).floor().max(1.0) as u16;
        let keys: Vec<String> = self.prev.iter().take(PREV_MAX).cloned().collect();
        let more = self.prev.len().saturating_sub(PREV_MAX);
        let dim = self.prev_all;
        let figs: Vec<AnyElement> = match &c {
            Some(c) => keys
                .iter()
                .map(|k| {
                    let im = self.thumb(&c.lot, &c.g, k, cx);
                    div()
                        .id(SharedString::from(format!("f-pv-{k}")))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w_0()
                        .tooltip(tip(k.clone()))
                        .child(
                            div()
                                .w_full()
                                .aspect_ratio(4.0 / 3.0)
                                .rounded(u(3.))
                                .border_1()
                                .border_color(rgb(pal::LINE))
                                .bg(rgb(super::col::SC_DEF.2))
                                .overflow_hidden()
                                .when(dim, |d| d.opacity(0.55))
                                .children(im.map(|im| img(im).size_full().object_fit(ObjectFit::Cover))),
                        )
                        .child(
                            div()
                                .font_family(mono_font())
                                .text_size(u(fs::XS))
                                .text_color(rgb(pal::SUB))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(k.clone()),
                        )
                        .into_any_element()
                })
                .collect(),
            None => vec![],
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(u(320.))
            .min_h_0()
            .gap(u(8.))
            .px(u(14.))
            .py(u(12.))
            .bg(rgb(col::RES_BG))
            .border_l_1()
            .border_color(rgb(pal::LINE))
            .child(div().text_size(u(14.)).line_height(u(21.)).child(live))
            .child(
                div()
                    .id("fPrev")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().grid().grid_cols(cols).gap(px(PV_GAP)).children(figs))
                    .when(more > 0, |d| d.child(hint(format!("ほか {more} 枚（「絞るだけ」か「保存」で一覧に出ます）")).mt(u(6.)))),
            )
    }

    fn set_size(&mut self, s: WinSize, cx: &mut Context<Self>) {
        self.size = s;
        s.save(cx);
        cx.notify();
    }
}

impl crate::views::Overlay for FilterWindow {
    fn is_open(&self) -> bool {
        self.open || self.pick
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.menu = None;
        } else if self.open {
            self.open = false;
            self.resizing = None;
        } else {
            self.pick = false;
        }
        cx.notify();
    }
}

impl Render for FilterWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let vs = window.viewport_size();
        let (vw, vh) = (f32::from(vs.width), f32::from(vs.height));
        let (w, h) = self.size.px(vw, vh);
        // 右の列の幅（3 列: 270 ｜ 1fr（440 以上）｜ 1fr（320 以上））
        let inner = w - 36.0 - 2.0 - 270.0;
        let res_w = if inner / 2.0 >= 440.0 { inner / 2.0 } else { (inner - 440.0).max(320.0) };
        let size_btn = |id: &'static str, t: &'static str, s: WinSize, me: &Self, cx: &mut Context<Self>| {
            seg_btn(id, t, me.size == s).text_size(u(12.5)).py(px(2.)).on_click(cx.listener(move |me, _, _, cx| me.set_size(s, cx)))
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .child(div().text_size(u(16.)).font_weight(FontWeight::BOLD).child("欠陥のフィルタ"))
            .child(
                div().ml(u(12.)).text_size(u(fs::MD)).text_color(rgb(pal::SUB)).child("画像一覧を欠陥の項目で絞る・名前を付けて登録する"),
            )
            .child(div().flex_1())
            .child(
                div().flex().items_center().gap(u(6.)).pr(u(6.)).text_size(u(12.5)).text_color(rgb(pal::SUB)).child("窓の大きさ").child(
                    seg()
                        .child(size_btn("fs-m", "中", WinSize::M, self, cx).border_l_0())
                        .child(size_btn("fs-l", "大", WinSize::L, self, cx))
                        .child(size_btn("fs-full", "全画面", WinSize::Full, self, cx)),
                ),
            )
            .child(close_x("fClose").on_click(cx.listener(|me, _, _, cx| {
                me.open = false;
                cx.notify();
            })));
        let lib = self.lib_col(cx);
        let ed = self.editor_col(cx);
        let res = self.res_col(res_w, cx);
        let menu_open = self.menu.is_some();
        let me = cx.entity();
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .overflow_hidden()
            .child(lib)
            .child(ed)
            .child(res);
        let corner = div()
            .id("f-corner")
            .absolute()
            .right(px(3.))
            .bottom(px(1.))
            .text_size(u(fs::SM))
            .text_color(rgb(pal::FAINT))
            .cursor_nwse_resize()
            .tooltip(tip("ドラッグで窓の大きさを変える"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |me, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    me.resizing = Some((e.position, w, h));
                }),
            )
            .child("◢");
        div()
            .id("fModal")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(col::SCRIM))
            .occlude()
            .on_click(cx.listener(|me, _, _, cx| {
                me.open = false;
                cx.notify();
            }))
            .on_mouse_move(cx.listener(move |me, e: &MouseMoveEvent, _, cx| {
                if let Some((p0, w0, h0)) = me.resizing {
                    if !e.dragging() {
                        me.resizing = None;
                        me.size.save(cx);
                        return;
                    }
                    // 窓は真ん中に置くので、角を動かした分の 2 倍だけ広げる（角が指に付いてくる）
                    let dw = 2.0 * f32::from(e.position.x - p0.x);
                    let dh = 2.0 * f32::from(e.position.y - p0.y);
                    me.size =
                        WinSize::Free((w0 + dw).clamp(900f32.min(vw * 0.96), vw - 16.0), (h0 + dh).clamp(540f32.min(vh * 0.92), vh - 16.0));
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|me, _, _, cx| {
                    if me.resizing.take().is_some() {
                        me.size.save(cx);
                    }
                }),
            )
            .child(
                div()
                    .id("fWin")
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .w(px(w))
                    .h(px(h))
                    .px(u(18.))
                    .py(u(16.))
                    .bg(rgb(pal::PANE))
                    .rounded(u(10.))
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(head)
                    .child(body)
                    .child(corner),
            )
            .when(menu_open, |d| {
                d.child(dismiss(window, move |_, cx| {
                    me.update(cx, |me, cx| {
                        me.menu = None;
                        cx.notify();
                    })
                }))
            })
            .into_any_element()
    }
}

/// 分類（kindID）・面（group）の名前の並び（鍵・名前）。このロットに無ければ None（数の並びを入れる欄にする）。
fn names_for(field: &str, cx: &App) -> Option<Vec<(String, String)>> {
    let m = model(cx).read(cx);
    let names = match field {
        "kindID" => &m.kinds,
        "group" => &m.sides,
        _ => return None,
    };
    let o = names.as_object().filter(|o| !o.is_empty())?;
    Some(o.iter().map(|(k, v)| (k.clone(), v["name"].as_str().map(str::to_string).unwrap_or_else(|| k.clone()))).collect())
}

fn hint(t: impl Into<SharedString>) -> Div {
    div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).line_height(u(18.)).child(t.into())
}

fn big_n(t: String) -> Div {
    div().px(u(3.)).text_size(u(fs::LG)).font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(t)
}

/// 小さなボタン（✎・×）。
fn mini(id: impl Into<gpui::ElementId>, t: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(u(6.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(4.))
        .bg(rgb(pal::PANE))
        .text_size(u(fs::SM))
        .text_color(rgb(pal::SUB))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(pal::ACC)))
        .child(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_fits_the_screen() {
        assert_eq!(WinSize::L.px(1728.0, 1152.0), (1600.0, 940.0));
        let (w, h) = WinSize::M.px(1280.0, 720.0);
        assert!(w <= 1280.0 && h <= 720.0 && w >= 900.0);
        assert_eq!(WinSize::Free(5000.0, 5000.0).px(1536.0, 864.0), (1520.0, 848.0), "角で広げても画面から出さない");
    }
}
