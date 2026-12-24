//! 転写候補（中央の見方「転写候補」）と、組を並べて比べる窓。版 4.14 の app.js の transfer candidates・pair viewer の部。
//!
//! 表と裏で幅方向位置が近い欠陥の組（/api/pairs）を、基準の面（表基準・裏基準）の欠陥ごとにまとめて並べる。
//! 条件（幅差・長さ差・裏面の反転）を変えたら読み直し（打つたびに読まないよう 250ms 待つ）、画像ありのみ・並びは手元で並べ直す。
//! 候補を押すと MAP にその組の線を出し、ダブルクリック・Enter で並べて比べる窓を開く。← → ↑ ↓ で候補を送る。

use crate::api::{api, q};
use crate::model::{model, ModelEvent, Ph, View};
use crate::prefs::set_pref;
use crate::theme::{fs, mono_font, pal, u};
use crate::views::map::data::{col, text_of};
use crate::views::map::parts::{
    self, face_tag, fld, fmt2, input_el, input_text, mark_span, num_input, pbar, psum, remembered, sgn, thumb_box,
};
use crate::views::{views, Scene};
use crate::widgets::{btn, btn_primary, check_label, empty, measure, seg, seg_btn, tip};
use gpui::prelude::*;
use gpui::{
    actions, div, px, rgb, AnyElement, App, AppContext, Context, Div, Entity, EntityId, FocusHandle, FontWeight, KeyBinding, ScrollHandle,
    SharedString, Task, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::slider::{SliderEvent, SliderState};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

actions!(dt_pairs, [PairPrev, PairNext, PairOpen]);

/// 表と裏の欠陥の番号の組。
pub type Pair = (i64, i64);

/// 欠陥 1 つ（/api/pairs の defects・/api/pitch の members の 1 つ）。
#[derive(Clone, Debug, PartialEq)]
pub struct Defect {
    /// DETECT_INFO の番号
    pub i: i64,
    pub no: String,
    pub side: String,
    pub x: Option<f64>,
    pub y: f64,
    pub a: Option<f64>,
    pub kname: String,
    pub kmark: String,
    pub kcolor: String,
    pub img: Option<String>,
}

impl Defect {
    pub fn parse(v: &Value) -> Defect {
        Defect {
            i: v["i"].as_i64().unwrap_or(-1),
            no: text_of(&v["no"]),
            side: crate::model::key_of(&v["side"]),
            x: v["x"].as_f64(),
            y: v["y"].as_f64().unwrap_or(0.0),
            a: v["a"].as_f64(),
            kname: text_of(&v["kname"]),
            kmark: text_of(&v["kmark"]),
            kcolor: text_of(&v["kcolor"]),
            img: v["img"].as_str().map(str::to_string),
        }
    }
}

/// /api/pairs の答え。
#[derive(Clone, Debug, Default)]
pub struct PairsData {
    pub ok: bool,
    pub msg: String,
    pub defects: HashMap<i64, Defect>,
    /// [表の番号, 裏の番号, 幅差, 長さ差]
    pub pairs: Vec<(i64, i64, f64, f64)>,
    pub front: String,
    pub back: String,
    pub nf: usize,
    pub nb: usize,
    pub mirror: bool,
    /// 画像を展開し終えた後の答えか
    pub fin: bool,
    /// スキャン方向（cond/SystemCond.xml の scan_direction）が分かるか・表裏同じか
    pub scan: Option<bool>,
}

impl PairsData {
    pub fn parse(d: &Value) -> PairsData {
        let empty = vec![];
        PairsData {
            ok: d["ok"] == true,
            msg: text_of(&d["msg"]),
            defects: d["defects"].as_array().unwrap_or(&empty).iter().map(Defect::parse).map(|x| (x.i, x)).collect(),
            pairs: d["pairs"]
                .as_array()
                .unwrap_or(&empty)
                .iter()
                .map(|p| {
                    (p[0].as_i64().unwrap_or(-1), p[1].as_i64().unwrap_or(-1), p[2].as_f64().unwrap_or(0.0), p[3].as_f64().unwrap_or(0.0))
                })
                .collect(),
            front: crate::model::key_of(&d["front"]),
            back: crate::model::key_of(&d["back"]),
            nf: d["nf"].as_u64().unwrap_or(0) as usize,
            nb: d["nb"].as_u64().unwrap_or(0) as usize,
            mirror: d["mirror"] == true,
            fin: d["final"] == true,
            scan: (d["scan"]["known"] == true).then(|| d["scan"]["same"] == true),
        }
    }
}

/// 候補 1 つ（基準の欠陥から見た幅差・長さ差、組の表・裏の番号、この欠陥がいくつの基準の候補か）。
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    pub d: i64,
    pub dx: f64,
    pub dy: f64,
    pub f: i64,
    pub b: i64,
    pub dup: usize,
}

/// 基準の欠陥 1 つと、その候補。
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub base: i64,
    pub cands: Vec<Cand>,
    pub mdx: f64,
    pub mdy: f64,
}

/// 並び（長さ方向順・候補数の多い順・幅差の小さい順・長さ差の小さい順）。
pub const SORTS: [(&str, &str); 4] = [("y", "長さ方向順"), ("n", "候補数の多い順"), ("dx", "幅差の小さい順"), ("dy", "長さ差の小さい順")];

/// 組を基準の欠陥ごとにまとめる（版 4.14 の groupsOf）。front: 表基準・img_only: 画像のある欠陥だけ。
pub fn groups_of(d: &PairsData, front: bool, img_only: bool, sort: &str) -> Vec<Group> {
    if !d.ok {
        return vec![];
    }
    let okd = |x: &Defect| !img_only || x.img.is_some();
    let mut order: Vec<i64> = vec![];
    let mut map: HashMap<i64, Group> = HashMap::new();
    for &(f, b, dx, dy) in &d.pairs {
        let (Some(fd), Some(bd)) = (d.defects.get(&f), d.defects.get(&b)) else { continue };
        let (base, cand) = if front { (fd, bd) } else { (bd, fd) };
        if !okd(base) || !okd(cand) {
            continue;
        }
        let g = map.entry(base.i).or_insert_with(|| {
            order.push(base.i);
            Group { base: base.i, cands: vec![], mdx: 0.0, mdy: 0.0 }
        });
        g.cands.push(Cand { d: cand.i, dx: if front { dx } else { -dx }, dy: if front { dy } else { -dy }, f, b, dup: 0 });
    }
    let mut cnt: HashMap<i64, usize> = HashMap::new();
    for g in map.values() {
        for c in &g.cands {
            *cnt.entry(c.d).or_default() += 1;
        }
    }
    let mut arr: Vec<Group> = order.into_iter().filter_map(|k| map.remove(&k)).collect();
    for g in &mut arr {
        g.cands.sort_by(|a, b| a.dy.abs().total_cmp(&b.dy.abs()));
        for c in &mut g.cands {
            c.dup = cnt[&c.d];
        }
        g.mdx = g.cands.iter().map(|c| c.dx.abs()).fold(f64::INFINITY, f64::min);
        g.mdy = g.cands.iter().map(|c| c.dy.abs()).fold(f64::INFINITY, f64::min);
    }
    let by = |g: &Group| d.defects[&g.base].y;
    match sort {
        "n" => arr.sort_by(|a, b| b.cands.len().cmp(&a.cands.len()).then(by(a).total_cmp(&by(b)))),
        "dx" => arr.sort_by(|a, b| a.mdx.total_cmp(&b.mdx)),
        "dy" => arr.sort_by(|a, b| a.mdy.total_cmp(&b.mdy)),
        _ => arr.sort_by(|a, b| by(a).total_cmp(&by(b))),
    }
    arr
}

/// 一覧に一度に出す基準の数（候補が数万組あっても描くのが遅くならないよう、さらに表示で足す）。
const PAGE: usize = 150;

/// 転写候補（中央）。
pub struct PairsView {
    data: Option<Arc<PairsData>>,
    /// 一覧の欄の幅（測った値。カードの置き方を決める）
    list_w: std::rc::Rc<std::cell::Cell<f32>>,
    err: Option<String>,
    /// 欠陥 i → 組の数（画像のカードの「転写候補 n」の札）
    pair_n: HashMap<i64, usize>,
    /// 表基準か
    front: bool,
    tol: Entity<InputState>,
    tol_r: Entity<SliderState>,
    maxdy: Entity<InputState>,
    mirror: bool,
    img_only: bool,
    sort: &'static str,
    /// 並びの選ぶ欄を開いている
    sort_open: bool,
    plist: Vec<Group>,
    pshow: usize,
    /// 選んだ候補（基準の位置・候補の位置）
    sel: Option<(usize, usize)>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    reload: Option<Task<()>>,
    task: Option<Task<()>>,
}

impl PairsView {
    /// 見方の切り替え・タブの横に出す数（まだ無ければ None）。
    pub fn count(&self) -> Option<usize> {
        self.data.as_ref().filter(|d| d.ok).map(|d| d.pairs.len())
    }

    /// 画像ありのみか（転写・ピッチ計算の下部の転写候補も、この 1 つに従う）。
    pub fn img_only(&self) -> bool {
        self.img_only
    }

    /// 画像ありのみを切り替える（この PC に覚える。転写・ピッチ計算の帯からも）。
    pub fn set_img_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.img_only = on;
        set_pref(cx, "pImgOnly", if on { "1" } else { "0" });
        self.pshow = PAGE;
        self.rebuild(cx);
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.bind_keys([
            KeyBinding::new("left", PairPrev, Some("DtPairs")),
            KeyBinding::new("up", PairPrev, Some("DtPairs")),
            KeyBinding::new("right", PairNext, Some("DtPairs")),
            KeyBinding::new("down", PairNext, Some("DtPairs")),
            KeyBinding::new("enter", PairOpen, Some("DtPairs")),
        ]);
        let tol0 = remembered("pTol", "5", cx);
        let tol = num_input(&tol0, "", window, cx);
        let tol_r = cx.new(|_| SliderState::new().min(0.0).max(30.0).step(0.5).default_value(tol0.parse::<f32>().unwrap_or(5.0)));
        let maxdy = num_input(&remembered("pMaxDy", "", cx), "制限なし", window, cx);
        let sort = SORTS.iter().map(|s| s.0).find(|k| *k == remembered("pSort", "y", cx)).unwrap_or("y");
        cx.subscribe_in(&tol, window, |me, e, ev: &InputEvent, window, cx| {
            if let InputEvent::Change = ev {
                let t = input_text(e, cx);
                set_pref(cx, "pTol", &t);
                if let Ok(v) = t.parse::<f32>() {
                    me.tol_r.update(cx, |s, cx| s.set_value(v, window, cx));
                }
                me.reload(cx);
            }
        })
        .detach();
        cx.subscribe_in(&tol_r, window, |me, s, ev: &SliderEvent, window, cx| {
            if let SliderEvent::Change(v) = ev {
                let t = parts::num_text(v.start() as f64);
                let _ = s;
                me.tol.update(cx, |i, cx| i.set_value(t.clone(), window, cx));
                set_pref(cx, "pTol", &t);
                me.reload(cx);
            }
        })
        .detach();
        cx.subscribe(&maxdy, |me, e, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                let t = input_text(&e, cx);
                set_pref(cx, "pMaxDy", &t);
                me.reload(cx);
            }
        })
        .detach();
        let m = model(cx);
        cx.subscribe_in(&m, window, |me, _, e: &ModelEvent, window, cx| match e {
            ModelEvent::LotOpened => {
                me.data = None;
                me.err = None;
                me.pair_n.clear();
                me.plist.clear();
                me.sel = None;
                me.task = None;
                me.reload = None;
                cx.notify();
            }
            ModelEvent::LinkReady => me.load(cx),
            ModelEvent::ViewChanged => {
                if model(cx).read(cx).view == View::Pairs {
                    window.focus(&me.focus, cx);
                }
                cx.notify();
            }
            _ => {}
        })
        .detach();
        PairsView {
            data: None,
            err: None,
            pair_n: HashMap::new(),
            front: remembered("pBase", "front", cx) != "back",
            tol,
            tol_r,
            maxdy,
            mirror: remembered("pMirror", "0", cx) == "1",
            img_only: remembered("pImgOnly", "1", cx) != "0",
            sort,
            sort_open: false,
            list_w: Default::default(),
            plist: vec![],
            pshow: PAGE,
            sel: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            reload: None,
            task: None,
        }
    }

    /// 条件を変えた: 打ち終えてから読み直す（250ms）。
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update(cx, |me, cx| me.load(cx));
        }));
    }

    /// 探す条件（問い合わせの字。1 枚まとめも同じ条件で数える）。
    pub fn conditions(&self, cx: &App) -> String {
        let tol = input_text(&self.tol, cx).parse::<f64>().unwrap_or(0.0).max(0.0);
        q(&[("tol", &parts::num_text(tol)), ("maxdy", &input_text(&self.maxdy, cx)), ("mirror", if self.mirror { "1" } else { "0" })])
    }

    /// /api/pairs を読む。
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let (Some(lot), g, gen) = (m.lot.clone(), m.group.clone().unwrap_or_else(|| "img".into()), m.gen) else { return };
        let query = format!("{}&{}", q(&[("lot", &lot.path), ("g", &g)]), self.conditions(cx));
        if self.data.is_none() {
            model(cx).update(cx, |m, cx| m.set_phase("pairs", Ph::Run, gen, cx));
        }
        let t = api(cx).get(cx, "/api/pairs", query);
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let mm = model(cx);
                if mm.read(cx).gen != gen {
                    return;
                }
                match r {
                    Ok(d) => {
                        let d = PairsData::parse(&d);
                        me.pair_n.clear();
                        for &(f, b, _, _) in &d.pairs {
                            *me.pair_n.entry(f).or_default() += 1;
                            *me.pair_n.entry(b).or_default() += 1;
                        }
                        me.data = Some(Arc::new(d));
                        me.err = None;
                        me.sel = None;
                        me.rebuild(cx);
                        mm.update(cx, |m, cx| m.set_phase("pairs", Ph::Done, gen, cx));
                    }
                    Err(e) => {
                        me.err = Some(e);
                        mm.update(cx, |m, cx| m.set_phase("pairs", Ph::Error, gen, cx));
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 基準・画像ありのみ・並びが変わった: まとめ直す。
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.plist = self.data.as_ref().map(|d| groups_of(d, self.front, self.img_only, self.sort)).unwrap_or_default();
        crate::views::map::redraw(cx);
        cx.notify();
    }

    /// MAP に描く線: (読めたか, 一覧の組〈表・裏の番号〉, 選んだ組)。
    pub fn map_lines(&self) -> (bool, Vec<Pair>, Option<Pair>) {
        let ok = self.data.as_ref().is_some_and(|d| d.ok);
        let all = self.plist.iter().flat_map(|g| g.cands.iter().map(|c| (c.f, c.b))).collect();
        (ok, all, self.cur().map(|(_, c)| (c.f, c.b)))
    }

    fn cur(&self) -> Option<(&Group, &Cand)> {
        let (gi, ci) = self.sel?;
        let g = self.plist.get(gi)?;
        Some((g, g.cands.get(ci)?))
    }

    fn def(&self, i: i64) -> Option<&Defect> {
        self.data.as_ref()?.defects.get(&i)
    }

    /// 候補を選ぶ（MAP に組の線・その画像の画像情報）。
    pub fn select(&mut self, gi: usize, ci: usize, cx: &mut Context<Self>) {
        let Some(g) = self.plist.get(gi) else { return };
        if ci >= g.cands.len() {
            return;
        }
        if gi >= self.pshow {
            self.pshow = gi + 50;
        }
        self.sel = Some((gi, ci));
        self.scroll.scroll_to_item(gi);
        // 画像情報は、基準に画像があれば基準、無ければ候補（画像一覧の選びは動かさない: 版 4.14 と同じ）
        let base = self.def(g.base).cloned();
        let cand = self.def(g.cands[ci].d).cloned();
        let img = base.and_then(|d| d.img).or_else(|| cand.and_then(|d| d.img));
        if let Some(key) = img {
            let m = model(cx);
            let i = m.read(cx).items.iter().position(|it| it.mkey() == key);
            if let Some(i) = i {
                m.update(cx, |m, cx| m.select(i, cx));
            }
        }
        crate::views::map::redraw(cx);
        views(cx).pair_viewer.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn flat(&self) -> Vec<(usize, usize)> {
        self.plist.iter().enumerate().flat_map(|(gi, g)| (0..g.cands.len()).map(move |ci| (gi, ci))).collect()
    }

    /// 候補を送る（← ↑ 前・→ ↓ 次）。
    pub fn step(&mut self, dir: isize, cx: &mut Context<Self>) {
        let fl = self.flat();
        if fl.is_empty() {
            return;
        }
        let k = self.sel.and_then(|s| fl.iter().position(|x| *x == s)).map(|k| k as isize).unwrap_or(-1);
        let k = (k + dir).clamp(0, fl.len() as isize - 1) as usize;
        self.select(fl[k].0, fl[k].1, cx);
    }

    /// 並べて比べる窓を開く（選んでいなければ最初の候補）。
    pub fn open_viewer(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_none() {
            self.step(1, cx);
        }
        if self.sel.is_none() {
            return;
        }
        views(cx).pair_viewer.update(cx, |p, cx| {
            p.open = true;
            cx.notify();
        });
    }

    /// MAP で押した欠陥を含む候補を選ぶ（基準なら最初の候補、候補なら その組）。
    pub fn pick_defect(&mut self, i: i64, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(gi) = self.plist.iter().position(|g| g.base == i) {
            self.select(gi, 0, cx);
            return;
        }
        let hit = self.plist.iter().enumerate().find_map(|(gi, g)| g.cands.iter().position(|c| c.d == i).map(|ci| (gi, ci)));
        if let Some((gi, ci)) = hit {
            self.select(gi, ci, cx);
        }
    }

    /// 画像のカードの札から: 基準をその欠陥の面にし、画像ありのみを外して、その欠陥の候補を選ぶ。
    fn show_of(&mut self, d: i64, cx: &mut Context<Self>) {
        let Some(data) = self.data.clone() else { return };
        let Some(def) = data.defects.get(&d) else { return };
        let front = def.side == data.front;
        if self.front != front {
            self.front = front;
            set_pref(cx, "pBase", if front { "front" } else { "back" });
        }
        self.img_only = false;
        self.pshow = usize::MAX;
        self.rebuild(cx);
        model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
        if let Some(gi) = self.plist.iter().position(|g| g.base == d) {
            self.select(gi, 0, cx);
        }
    }

    fn set_base(&mut self, front: bool, cx: &mut Context<Self>) {
        self.front = front;
        set_pref(cx, "pBase", if front { "front" } else { "back" });
        self.pshow = PAGE;
        self.sel = None;
        self.rebuild(cx);
    }

    fn csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone().filter(|_| !self.plist.is_empty()) else {
            model(cx).update(cx, |m, cx| m.set_status("出力する転写候補がありません", true, cx));
            return;
        };
        let mut rows: Vec<Vec<String>> = vec![[
            "基準面",
            "基準No",
            "基準分類",
            "基準幅方向OS(mm)",
            "基準長さ方向(m)",
            "基準面積(mm2)",
            "基準画像",
            "候補面",
            "候補No",
            "候補分類",
            "候補幅方向OS(mm)",
            "候補長さ方向(m)",
            "候補面積(mm2)",
            "候補画像",
            "幅差(mm)",
            "転写距離_長さ差(m)",
            "基準の候補数",
            "候補の重複数",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()];
        let n = |v: Option<f64>| v.map(parts::num_text).unwrap_or_default();
        for g in &self.plist {
            let b = &d.defects[&g.base];
            for c in &g.cands {
                let e = &d.defects[&c.d];
                rows.push(vec![
                    parts::side_name(&b.side, cx),
                    b.no.clone(),
                    b.kname.clone(),
                    n(b.x),
                    parts::num_text(b.y),
                    n(b.a),
                    b.img.clone().unwrap_or_default(),
                    parts::side_name(&e.side, cx),
                    e.no.clone(),
                    e.kname.clone(),
                    n(e.x),
                    parts::num_text(e.y),
                    n(e.a),
                    e.img.clone().unwrap_or_default(),
                    parts::num_text(c.dx),
                    parts::num_text(c.dy),
                    g.cands.len().to_string(),
                    c.dup.to_string(),
                ]);
            }
        }
        let lot = model(cx).read(cx).lot.clone();
        let name = format!(
            "転写候補_{}_{}.csv",
            lot.as_ref().map(|l| l.eq.as_str()).unwrap_or(""),
            lot.as_ref().map(|l| l.name.as_str()).unwrap_or("")
        );
        crate::save::save_file(&name, parts::csv(&rows), window, cx);
    }

    // ------------------------------------------------------------ 描く

    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let base_btn = |id: &'static str, t: &'static str, front: bool, on: bool| {
            let me = me.clone();
            seg_btn(id, t, on).on_click(move |_, _, cx| me.update(cx, |v, cx| v.set_base(front, cx)))
        };
        let (m1, m2, m3) = (me.clone(), me.clone(), me.clone());
        pbar()
            .child(div().id("baseSeg").tooltip(tip("どちらの面を基準に候補をまとめるか")).child(
                seg().child(base_btn("b-front", "表基準", true, self.front).border_l_0()).child(base_btn(
                    "b-back",
                    "裏基準",
                    false,
                    !self.front,
                )),
            ))
            .child(
                fld()
                    .id("f-pTol")
                    .tooltip(tip("表と裏の幅方向位置(OS～)の差の許容範囲"))
                    .child("幅差 ±")
                    .child(input_el(&self.tol, 64.))
                    .child("mm")
                    .child(div().w(u(90.)).child(super::map::parts::slider(&self.tol_r))),
            )
            .child(fld().id("f-pMaxDy").tooltip(tip("空欄＝制限なし")).child("長さ差 ≤").child(input_el(&self.maxdy, 64.)).child("m"))
            .child(fld().id("f-pMirror").tooltip(tip("裏面の幅方向が表面と逆向きに記録されている場合にON")).child(
                check_label("pMirror", self.mirror, "裏面の幅方向を反転").on_click(move |_, _, cx| {
                    m1.update(cx, |me, cx| {
                        me.mirror = !me.mirror;
                        set_pref(cx, "pMirror", if me.mirror { "1" } else { "0" });
                        me.reload(cx);
                        cx.notify();
                    })
                }),
            ))
            .child(
                fld().child(
                    check_label("pImgOnly", self.img_only, "画像ありのみ")
                        .on_click(move |_, _, cx| m2.update(cx, |me, cx| me.set_img_only(!me.img_only, cx))),
                ),
            )
            .child(fld().child("並び").child({
                let (e1, e2, e3) = (me.clone(), me.clone(), me.clone());
                super::map::parts::pick_field(
                    window,
                    "pSort",
                    &SORTS,
                    self.sort,
                    160.,
                    self.sort_open,
                    move |_, cx| {
                        e1.update(cx, |me, cx| {
                            me.sort_open = !me.sort_open;
                            cx.notify();
                        })
                    },
                    move |v, _, cx| {
                        e2.update(cx, |me, cx| {
                            me.sort_open = false;
                            me.sort = v;
                            set_pref(cx, "pSort", v);
                            me.rebuild(cx);
                            cx.notify();
                        })
                    },
                    move |_, cx| {
                        e3.update(cx, |me, cx| {
                            me.sort_open = false;
                            cx.notify();
                        })
                    },
                )
            }))
            .child(div().flex_1())
            .child(
                btn("pCsv", "CSV").tooltip(tip("表示中の候補をCSVで保存")).on_click(move |_, w, cx| m3.update(cx, |me, cx| me.csv(w, cx))),
            )
    }

    fn summary(&self, cx: &App) -> Option<Div> {
        if let Some(e) = &self.err {
            return Some(psum(vec![(e.clone(), false)]));
        }
        let d = self.data.as_ref()?;
        if !d.ok {
            return None;
        }
        let (bname, nbase) = if self.front { (parts::side_name(&d.front, cx), d.nf) } else { (parts::side_name(&d.back, cx), d.nb) };
        let npair: usize = self.plist.iter().map(|g| g.cands.len()).sum();
        let multi = self.plist.iter().filter(|g| g.cands.len() > 1).count();
        let tol = input_text(&self.tol, cx);
        let md = input_text(&self.maxdy, cx);
        let mut cond = format!("件 ／ 条件：幅差 ±{tol}mm");
        if !md.is_empty() {
            cond += &format!("・長さ差 ≤ {md}m");
        }
        if d.mirror {
            cond += "・裏反転";
        }
        if self.img_only {
            cond += "・画像ありのみ";
        }
        if !d.fin {
            cond += "（画像展開中）";
        }
        if let Some(same) = d.scan {
            cond += &format!(" ／ スキャン方向：{}", if same { "表裏同一（反転不要）" } else { "表裏逆（反転ONを推奨）" });
        }
        let t = |s: &str| (s.to_string(), false);
        let b = |s: String| (s, true);
        Some(psum(vec![
            t(&format!("{bname} ")),
            b(nbase.to_string()),
            t("件中 "),
            b(self.plist.len().to_string()),
            t("件に候補 ／ ペア "),
            b(npair.to_string()),
            t("組 ／ 複数候補 "),
            b(multi.to_string()),
            t(&cond),
        ]))
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.data.clone() else {
            return empty(if self.err.is_some() { "" } else { "ロットを選択してください" }).into_any_element();
        };
        if !d.ok {
            return empty(d.msg.clone()).into_any_element();
        }
        if self.plist.is_empty() {
            let t = if d.nf > 0 && d.nb > 0 {
                "条件に合う転写候補はありません。幅差の許容を広げると候補が増えます。".to_string()
            } else {
                format!("条件に合う転写候補はありません。（表 {}件・裏 {}件：片面のみのため組を作れません）", d.nf, d.nb)
            };
            return empty(t).into_any_element();
        }
        let who = cx.entity_id();
        let me = cx.entity();
        let tol = input_text(&self.tol, cx).parse::<f64>().unwrap_or(0.5).max(0.5);
        let fit = Fit::of(self.list_w.get());
        let bname = if self.front { parts::side_name(&d.front, cx) } else { parts::side_name(&d.back, cx) };
        let show = self.pshow.min(self.plist.len());
        // 計算に使った組（開いているロットを計算していて、汚れ位置 A・B がこの組の基準・候補の位置と同じ）に札を付ける
        let (used, likely) = {
            let c = views(cx).calc.read(cx);
            (c.used_soil(cx), c.likely_text())
        };
        let mut rows: Vec<AnyElement> = Vec::with_capacity(show + 1);
        for (gi, g) in self.plist[..show].iter().enumerate() {
            let base = &d.defects[&g.base];
            let n = g.cands.len();
            let head = div()
                .px(u(7.))
                .rounded(u(9.))
                .text_size(u(fs::XS))
                .font_weight(FontWeight::BOLD)
                .bg(rgb(if n > 1 { col::MANY_BG } else { col::BADGE_BG }))
                .text_color(rgb(if n > 1 { col::MANY_INK } else { pal::ACC }))
                .child(format!("候補 {n}"))
                .into_any_element();
            let gsel = self.sel.is_some_and(|s| s.0 == gi);
            let mut cands: Vec<AnyElement> = vec![];
            for (ci, c) in g.cands.iter().enumerate() {
                let e = &d.defects[&c.d];
                let pos = (50.0 + (c.dx / tol) * 50.0).clamp(0.0, 100.0) as f32;
                let dup = (c.dup > 1).then(|| {
                    div()
                        .id(SharedString::from(format!("dup-{gi}-{ci}")))
                        .text_size(u(fs::XS))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(col::MANY_INK))
                        .tooltip(tip(format!("この欠陥は{}件の{bname}欠陥の候補になっています", c.dup)))
                        .child(format!("他でも候補 ×{}", c.dup))
                        .into_any_element()
                });
                let lab = |t: &'static str| {
                    div().font_family(crate::theme::ui_font()).text_size(u(fs::XS)).text_color(rgb(pal::SUB)).mr(u(4.)).child(t)
                };
                // 狭い置き方（Below・Column）では、2 つの欄が裏のカードの下で幅を分け合う
                let dl = |w: f32| {
                    div()
                        .map(|d| if fit.below() { d.flex_1().min_w_0() } else { d.w(u(w)).flex_none() })
                        .flex()
                        .flex_col()
                        .items_end()
                        .font_family(mono_font())
                        .text_size(u(fs::SM))
                        .line_height(u(16.))
                };
                let dl1 = dl(150.)
                    .child(lab("転写距離（長さ差）"))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(u(3.))
                            .child(div().text_size(u(fs::MD)).font_weight(FontWeight::BOLD).child(sgn(c.dy, 2)))
                            .child("m"),
                    )
                    .child(div().text_color(rgb(pal::SUB)).child(format!("{} → {}", fmt2(Some(base.y)), fmt2(Some(e.y)))))
                    .child(match used.filter(|&u| crate::views::calc::same_pair(u, base.y, e.y)) {
                        Some(_) => used_tag(SharedString::from(format!("pcUsed-{gi}-{ci}")), likely.clone()).mt(u(3.)).into_any_element(),
                        None => calc_btn(SharedString::from(format!("pcCalc-{gi}-{ci}")), base.y, e.y).mt(u(3.)).into_any_element(),
                    });
                let dl2 = dl(140.)
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .child(lab("幅差"))
                            .child(div().text_size(u(fs::MD)).font_weight(FontWeight::BOLD).mr(u(3.)).child(sgn(c.dx, 2)))
                            .child("mm"),
                    )
                    .child(dxbar(pos, tol, SharedString::from(format!("dx-{gi}-{ci}"))))
                    .child(div().text_color(rgb(pal::SUB)).child(format!("{} / {}", fmt2(base.x), fmt2(e.x))));
                let on = self.sel == Some((gi, ci));
                let m = me.clone();
                let row = div()
                    .id(SharedString::from(format!("pc-{gi}-{ci}")))
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .p(u(2.))
                    .rounded(u(4.))
                    .cursor_pointer()
                    .tooltip(tip("クリックでMAPに表示／ダブルクリックで並べて比較"))
                    .map(|d| if on { d.bg(rgb(pal::ACCBG)) } else { d.hover(|s| s.bg(rgb(col::ROW_HOVER))) })
                    .on_click(move |e, w, cx| {
                        cx.stop_propagation();
                        let dbl = e.click_count() >= 2;
                        m.update(cx, |me, cx| {
                            w.focus(&me.focus, cx);
                            me.select(gi, ci, cx);
                            if dbl {
                                me.open_viewer(w, cx);
                            }
                        });
                    })
                    .child(dcard(e, dup, who, cx).map(|d| if fit.below() { d.flex_shrink_1().min_w(u(CARD_MIN)) } else { d }));
                let row = match fit {
                    Fit::Wide => row.child(dl1).child(dl2),
                    Fit::Stack => row.child(div().flex().flex_col().gap(u(4.)).child(dl1).child(dl2)),
                    // 転写距離・幅差は裏のカードの下の段へ（版 4.14 の狭い幅の .pc と同じく、横へはみ出させない）
                    Fit::Below | Fit::Column => {
                        row.flex_col().items_stretch().gap(u(4.)).child(div().flex().gap(u(8.)).px(u(4.)).child(dl1).child(dl2))
                    }
                };
                cands.push(row.into_any_element());
            }
            let m = me.clone();
            let pg = div()
                .id(SharedString::from(format!("pg-{gi}")))
                .flex()
                .items_start()
                .gap(u(8.))
                .p(u(6.))
                .bg(rgb(pal::PANE))
                .border_1()
                .rounded(u(6.))
                .cursor_pointer()
                .map(|d| if gsel { d.border_color(rgb(pal::ACC)).shadow_xs() } else { d.border_color(rgb(pal::LINE)) })
                .on_click(move |e, w, cx| {
                    let dbl = e.click_count() >= 2;
                    m.update(cx, |me, cx| {
                        w.focus(&me.focus, cx);
                        me.select(gi, 0, cx);
                        if dbl {
                            me.open_viewer(w, cx);
                        }
                    });
                })
                .map(|d| if fit == Fit::Column { d.flex_col().items_stretch() } else { d })
                .child(dcard(base, Some(head), who, cx).map(|d| if fit.below() { d.flex_shrink_1().min_w(u(CARD_MIN)) } else { d }))
                .child(div().flex().flex_col().flex_1().min_w_0().children(cands));
            rows.push(if gsel {
                div().rounded(u(7.)).border_1().border_color(rgb(pal::ACC)).child(pg).into_any_element()
            } else {
                pg.into_any_element()
            });
        }
        if self.plist.len() > show {
            let m = me.clone();
            rows.push(
                div()
                    .flex()
                    .justify_center()
                    .child(btn("pMore", format!("さらに表示（残り {} 件）", self.plist.len() - show)).on_click(move |_, _, cx| {
                        m.update(cx, |me, cx| {
                            me.pshow = me.pshow.saturating_add(PAGE);
                            cx.notify();
                        })
                    }))
                    .into_any_element(),
            );
        }
        div()
            .id("pairList")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(u(8.))
            .p(u(8.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .relative()
            .child(measure(self.list_w.clone(), true, who))
            .children(rows)
            .into_any_element()
    }
}

/// 狭まったときのカードの縮み（縮小画像と 1 行の字が入る幅）。
const CARD_MIN: f32 = 236.0;

/// 組のカードの置き方（一覧の欄の幅で決める。窓の幅では決めない: 欄の幅は左右の欄の開き方で変わる）。
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    /// 表・裏・転写距離・幅差を横 1 列
    Wide,
    /// 転写距離と幅差を裏の右に縦に積む
    Stack,
    /// 転写距離・幅差を裏のカードの下の段へ
    Below,
    /// さらに狭い: 表のカードの下に裏（とその下の転写距離・幅差）
    Column,
}

impl Fit {
    /// 欄の幅 w（測る前は 0）から。境は、横に並べる物の幅の合計（カード 260・間 8〜12・欄 150/140・枠と余白）。
    fn of(w: f32) -> Fit {
        match w {
            w if w <= 0.0 || w >= 880.0 => Fit::Wide,
            w if w >= 730.0 => Fit::Stack,
            w if w >= 2.0 * CARD_MIN + 60.0 => Fit::Below,
            _ => Fit::Column,
        }
    }

    fn below(self) -> bool {
        matches!(self, Fit::Below | Fit::Column)
    }
}

/// 幅差の位置（許容 ±tol mm の中のどこか。真ん中の線が 0）。
fn dxbar(pos: f32, tol: f64, id: SharedString) -> impl IntoElement {
    div()
        .id(id)
        .relative()
        .w_full()
        .h(u(8.))
        .mt(u(3.))
        .rounded(u(4.))
        .bg(rgb(pal::LINE2))
        .tooltip(tip(format!("許容 ±{}mm 内の位置", parts::num_text(tol))))
        .child(div().absolute().left(gpui::relative(0.5)).top(px(-2.)).bottom(px(-2.)).w(px(1.)).bg(rgb(pal::SUB)))
        .child(
            div().absolute().top_0().bottom_0().left(gpui::relative(pos / 100.0)).ml(px(-1.5)).w(px(3.)).rounded(px(2.)).bg(rgb(pal::ACC)),
        )
}

/// 欠陥のカード（縮小画像・面・No.・分類・幅方向・長さ方向・面積。左の線は面の色）。
pub fn dcard(d: &Defect, extra: Option<AnyElement>, who: EntityId, cx: &mut App) -> Div {
    let line = |t: &str, v: String, unit: &str| {
        div()
            .flex()
            .gap(u(3.))
            .whitespace_nowrap()
            .child(t.to_string())
            .child(div().font_family(mono_font()).font_weight(FontWeight::BOLD).child(v))
            .child(unit.to_string())
    };
    div()
        .flex()
        .flex_none()
        .items_start()
        .gap(u(8.))
        .w(u(260.))
        .px(u(6.))
        .py(u(3.))
        .rounded(u(3.))
        .border_l_4()
        .border_color(parts::side_color(&d.side, cx))
        .bg(rgb(pal::CARD))
        .child(thumb_box(d.img.as_deref(), 72., 72., false, who, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .text_size(u(fs::XS))
                .line_height(u(15.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(6.))
                        .font_weight(FontWeight::BOLD)
                        .text_size(u(fs::SM))
                        .child(face_tag(&d.side, cx))
                        .child(div().font_family(mono_font()).child(format!("No.{}", d.no)))
                        .child(div().flex().gap(u(4.)).child(d.kname.clone()).child(mark_span(&d.kmark, &d.kcolor)))
                        .children(extra),
                )
                .child(line("幅方向OS～", fmt2(d.x), "mm"))
                .child(line("長さ方向", fmt2(Some(d.y)), "m"))
                .child(div().flex().gap(u(3.)).child("面積").child(div().font_family(mono_font()).child(fmt2(d.a))).child("mm²")),
        )
}

impl Render for PairsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.bar(window, cx);
        let sum = self.summary(cx);
        let list = self.list(cx);
        div()
            .id("pairView")
            .key_context("DtPairs")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .on_action(cx.listener(|me, _: &PairPrev, _, cx| me.step(-1, cx)))
            .on_action(cx.listener(|me, _: &PairNext, _, cx| me.step(1, cx)))
            .on_action(cx.listener(|me, _: &PairOpen, w, cx| me.open_viewer(w, cx)))
            .child(bar)
            .children(sum)
            .child(list)
    }
}

// ------------------------------------------------------------ 並べて比べる窓

/// 転写候補の比較の窓（基準と候補の画像を左右に並べる。← → で候補を送る・Esc で閉じる）。
pub struct PairViewer {
    pub open: bool,
}

impl PairViewer {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        PairViewer { open: false }
    }
}

impl crate::views::Overlay for PairViewer {
    fn is_open(&self) -> bool {
        self.open
    }
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }
}

/// 窓の帯のボタン（暗い地）。
fn pv_btn(id: &'static str, t: &'static str) -> gpui::Stateful<Div> {
    btn(id, t).bg(rgb(col::PV_BTN)).border_color(rgb(pal::HEAD_LINE)).text_color(rgb(pal::PANE))
}

fn pv_side(d: &Defect, role: &str, who: EntityId, cx: &mut App) -> Div {
    let b = |t: String| div().font_weight(FontWeight::BOLD).child(t);
    let pic = match &d.img {
        Some(k) => match parts::image_of(k, true, who, cx) {
            Some(im) => gpui::img(im).size_full().object_fit(gpui::ObjectFit::Contain).into_any_element(),
            None => div().into_any_element(),
        },
        None => div().text_color(rgb(col::PV_NOIMG)).child("画像なし").into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .border_3()
        .border_color(parts::side_color(&d.side, cx))
        .rounded(u(4.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(u(10.))
                .px(u(8.))
                .py(u(4.))
                .bg(rgb(pal::HEAD))
                .child(face_tag(&d.side, cx))
                .child(b(format!("No.{}", d.no)).text_size(u(14.)))
                .child(div().flex().gap(u(4.)).child(d.kname.clone()).child(mark_span(&d.kmark, &d.kcolor)))
                .child(div().flex().gap(u(3.)).child("幅方向OS～").child(b(fmt2(d.x))).child("mm"))
                .child(div().flex().gap(u(3.)).child("長さ方向").child(b(fmt2(Some(d.y)))).child("m"))
                .child(format!("面積 {}mm²", fmt2(d.a)))
                .child(
                    div()
                        .text_color(rgb(pal::FAINT))
                        .child(format!("{role}{}", d.img.as_ref().map(|i| format!(" / {i}")).unwrap_or_default())),
                ),
        )
        .child(div().flex().flex_1().min_h_0().items_center().justify_center().child(pic))
}

impl Render for PairViewer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.body(cx).unwrap_or_else(|| div().into_any_element())
    }
}

impl PairViewer {
    fn body(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.open {
            return None;
        }
        let pv = views(cx).pairs;
        let p = pv.read(cx);
        let (Some((gi, ci)), Some(d)) = (p.sel, p.data.clone()) else { return None };
        let g = p.plist.get(gi).cloned()?;
        let c = g.cands.get(ci).cloned()?;
        let fl = p.flat();
        let k = fl.iter().position(|x| *x == (gi, ci)).unwrap_or(0);
        let m = model(cx).read(cx);
        let eq = m.lot.as_ref().map(|l| l.eq.clone()).unwrap_or_default();
        let lotno = m.lot_pins("summary").first().map(|v| text_of(&v["value"])).unwrap_or_default();
        let base = d.defects[&g.base].clone();
        let cand = d.defects[&c.d].clone();
        let who = cx.entity_id();
        let (p1, p2, p3) = (pv.clone(), pv.clone(), cx.entity());
        let big = |t: String| div().text_size(u(16.)).text_color(rgb(pal::PANE)).font_weight(FontWeight::BOLD).child(t);
        Some(
            div()
                .id("pv")
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .bg(rgb(col::PV_BG))
                .text_color(rgb(col::PV_TXT))
                .occlude()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(u(8.))
                        .px(u(10.))
                        .py(u(6.))
                        .bg(rgb(pal::HEAD))
                        .text_color(rgb(pal::PANE))
                        .child(div().font_family(mono_font()).child(format!("転写候補比較  {eq} {lotno}  ({}/{})", k + 1, fl.len())))
                        .child(div().flex_1())
                        .child(
                            calc_btn("pvCalc".into(), base.y, cand.y)
                                .bg(rgb(col::PV_BTN))
                                .border_color(rgb(pal::HEAD_LINE))
                                .text_color(rgb(pal::PANE))
                                .text_size(u(fs::MD))
                                .px(u(10.))
                                .py(u(3.)),
                        )
                        .child(
                            pv_btn("pvPrev", "前")
                                .tooltip(tip("前の候補 (←)"))
                                .on_click(move |_, _, cx| p1.update(cx, |p, cx| p.step(-1, cx))),
                        )
                        .child(
                            pv_btn("pvNext", "次")
                                .tooltip(tip("次の候補 (→)"))
                                .on_click(move |_, _, cx| p2.update(cx, |p, cx| p.step(1, cx))),
                        )
                        .child(btn_primary("pvClose", "閉じる").on_click(move |_, _, cx| {
                            p3.update(cx, |p, cx| {
                                p.open = false;
                                cx.notify();
                            })
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .justify_center()
                        .items_baseline()
                        .gap(u(28.))
                        .p(u(6.))
                        .bg(rgb(col::PV_DELTA))
                        .font_family(mono_font())
                        .text_size(u(fs::MD))
                        .child(div().flex().items_baseline().gap(u(4.)).child("転写距離（長さ差）").child(big(sgn(c.dy, 2))).child("m"))
                        .child(div().flex().items_baseline().gap(u(4.)).child("幅差").child(big(sgn(c.dx, 2))).child("mm"))
                        .child(format!("{}No.{} の候補 {}件中 {}件目", parts::side_name(&base.side, cx), base.no, g.cands.len(), ci + 1)),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(u(6.))
                        .p(u(6.))
                        .child(pv_side(&base, "基準", who, cx))
                        .child(pv_side(&cand, "候補", who, cx)),
                )
                .into_any_element(),
        )
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        // 転写候補の最初の組で「この組で転写計算 ▸」を押した後（汚れ位置 A・B が入った計算の画面）
        Scene {
            name: "calc-from-pair",
            run: |w, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| {
                    p.img_only = false;
                    p.rebuild(cx);
                });
                let ab = first_pair_ab(cx);
                // 撮影では LotDsp に繋がないので、計算するロットは見本の画面から取り込んでおく
                crate::views::calc::import_fixture(w, cx);
                let (a, b) = ab.unwrap_or((100.0, 112.9));
                fill_calc(a, b, false, w, cx);
            },
            settle_ms: 1500,
        },
        // 別のロット（L7150C0）を計算していたところで「この組で転写計算 ▸」を押し、開いているロットを引いている間
        // （汚れ位置 A・B と「引いています」が見える）
        Scene {
            name: "calc-from-pair-busy",
            run: |w, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| {
                    p.img_only = false;
                    p.rebuild(cx);
                });
                let ab = first_pair_ab(cx).unwrap_or((100.0, 112.9));
                crate::views::calc::import_fixture(w, cx);
                // 取り込み（見本）が終わってから押す
                let h = w.window_handle();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    let _ = h.update(cx, |_, w, cx| {
                        fill_calc(ab.0, ab.1, false, w, cx);
                        let open = crate::views::calc::open_lot_no(cx).unwrap_or_else(|| "L2610-0042".into());
                        crate::views::calc::shoot_busy(&open, 2, w, cx);
                    });
                })
                .detach();
            },
            settle_ms: 1800,
        },
        // 開いているロットで組から転写計算した後、転写候補の一覧に戻った（計算に使った組に「✓ 計算に使った組・起点 No.n ▸」の札）。
        // 撮影では LotDsp に繋がないので、見本の画面を取り込んでロットNo を開いているロットの番号に替える
        Scene {
            name: "pairs-calc-used",
            run: |w, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| {
                    p.img_only = false;
                    p.rebuild(cx);
                });
                let ab = first_pair_ab(cx).unwrap_or((100.0, 112.9));
                crate::views::calc::import_fixture(w, cx);
                let h = w.window_handle();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    let _ = h.update(cx, |_, w, cx| {
                        let open = crate::views::calc::open_lot_no(cx).unwrap_or_else(|| "L2610-0042".into());
                        crate::views::calc::shoot_rename_lot(&open, cx);
                        fill_calc(ab.0, ab.1, false, w, cx);
                        model(cx).update(cx, |m, cx| m.set_mode(crate::model::Mode::Images, cx));
                    });
                })
                .detach();
            },
            settle_ms: 2000,
        },
        Scene { name: "view-pairs", run: |_, cx| model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx)), settle_ms: 800 },
        // 画像ありのみを外して候補を出し、最初の組を選ぶ
        Scene {
            name: "pairs-list",
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| {
                    p.img_only = false;
                    p.rebuild(cx);
                    p.step(1, cx);
                });
            },
            settle_ms: 1200,
        },
        Scene {
            name: "pair-viewer",
            run: |w, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| {
                    p.img_only = false;
                    p.rebuild(cx);
                    p.open_viewer(w, cx);
                });
            },
            settle_ms: 1200,
        },
    ]
}

/// 撮影の場面: 転写候補の最初の組の長さ方向位置（基準・候補）。
fn first_pair_ab(cx: &App) -> Option<(f64, f64)> {
    let p = views(cx).pairs.read(cx);
    p.plist.first().zip(p.data.as_ref()).and_then(|(g, d)| {
        let c = g.cands.first()?;
        Some((d.defects.get(&g.base)?.y, d.defects.get(&c.d)?.y))
    })
}

/// 「この組で転写計算 ▸」: 組の長さ方向位置を汚れ位置 A（基準）・B（候補）に入れ、転写・ピッチ計算へ移る（手で打ち直さない）。
fn calc_btn(id: SharedString, a: f64, b: f64) -> gpui::Stateful<Div> {
    crate::widgets::btn_mini(id, "この組で転写計算 ▸")
        .tooltip(tip(format!("汚れ位置 A {a:.2} m・B {b:.2} m を入れて「転写・ピッチ計算」へ（どの工程で転写したかを計算）")))
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            to_calc(a, b, w, cx);
        })
}

/// 「計算に使った組」の札（2 行: 札と、最有力の起点。押すと計算の画面へ）。一覧の欄の幅に入るように 2 行にする。
fn used_tag(id: SharedString, likely: Option<String>) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_end()
        .gap(u(2.))
        .cursor_pointer()
        .tooltip(tip("この組の位置（汚れ位置 A・B）で転写計算しています。押すと計算の画面へ"))
        .on_click(|_, _, cx| {
            cx.stop_propagation();
            model(cx).update(cx, |m, cx| m.set_mode(crate::model::Mode::Calc, cx));
        })
        .child(crate::widgets::flag("✓ 計算に使った組", crate::widgets::Tone::Info))
        .children(likely.map(|l| div().text_size(u(fs::SM)).text_color(rgb(pal::ACC)).child(format!("起点 {l} ▸"))))
}

/// 組の位置（m）を汚れ位置 A・B に入れて計算の画面へ。計算しているロットが開いているロットでなければ（まだ引いていなければ）、
/// 開いているロットのロットNo で引く。
pub fn to_calc(a: f64, b: f64, w: &mut Window, cx: &mut App) {
    fill_calc(a, b, true, w, cx);
}

/// to_calc の中身。search: 計算するロットが無ければ引く（撮影の場面は見本を取り込むので引かない）。
fn fill_calc(a: f64, b: f64, search: bool, w: &mut Window, cx: &mut App) {
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    let calc = views(cx).calc;
    calc.update(cx, |c, cx| {
        c.set_soil_from(Some(r(a)), Some(r(b)), Some(format!("転写候補の組 {a:.2} → {b:.2} m")), w, cx);
        // 計算しているロットが、組のロット（開いているロット）と違えば引き直す（別のロットに位置を入れない）
        let open = crate::views::calc::open_lot_no(cx);
        if search && !c.busy() && open.is_some() && c.lot_label().map(|x| x.0) != open {
            c.search_open_lot(w, cx);
        }
    });
    views(cx).pair_viewer.update(cx, |p, cx| {
        p.open = false;
        cx.notify();
    });
    model(cx).update(cx, |m, cx| m.set_mode(crate::model::Mode::Calc, cx));
}

/// 欠陥（DETECT_INFO の番号 d）の転写候補の数（画像のカードの「転写候補 n」の札。無ければ 0）。
pub fn pair_count(d: i64, cx: &App) -> usize {
    cx.try_global::<crate::views::Views>().and_then(|v| v.pairs.read(cx).pair_n.get(&d).copied()).unwrap_or(0)
}

/// カードの「転写候補 n」の札を押したとき: 転写候補の見方に替え、その欠陥の候補を選ぶ。
pub fn show_pairs_of(d: i64, _window: &mut Window, cx: &mut App) {
    views(cx).pairs.update(cx, |p, cx| p.show_of(d, cx));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data() -> PairsData {
        let def = |i: i64, side: i64, y: f64, img: bool| {
            json!({"i": i, "no": i, "side": side, "x": 10.0, "y": y, "a": 1.5, "kname": "穴", "kmark": "●", "kcolor": "red",
                   "img": if img { json!(format!("0000/{i}.bmp")) } else { json!(null) }})
        };
        PairsData::parse(&json!({"ok": true, "front": 1, "back": 2, "nf": 2, "nb": 2,
            "defects": [def(0, 1, 30.0, true), def(1, 1, 10.0, true), def(2, 2, 31.0, true), def(3, 2, 12.0, false)],
            "pairs": [[0, 2, 0.5, 1.0], [1, 2, -0.2, 21.0], [1, 3, 0.1, 2.0]],
            "scan": {"known": true, "same": false}}))
    }

    #[test]
    fn pairs_group_by_the_base_face() {
        let d = data();
        assert_eq!(d.scan, Some(false));
        let g = groups_of(&d, true, false, "y");
        // 長さ方向順: 基準 1（10m）→ 0（30m）。候補は長さ差の小さい順
        assert_eq!(g.iter().map(|g| g.base).collect::<Vec<_>>(), vec![1, 0]);
        assert_eq!(g[0].cands.iter().map(|c| c.d).collect::<Vec<_>>(), vec![3, 2]);
        // 欠陥 2 は 2 つの基準の候補
        assert_eq!(g[0].cands[1].dup, 2);
        // 画像ありのみなら、画像の無い 3 は外れる
        let g = groups_of(&d, true, true, "n");
        assert_eq!(g.iter().map(|g| g.cands.len()).collect::<Vec<_>>(), vec![1, 1]);
        // 裏基準では幅差・長さ差の向きが逆
        let g = groups_of(&d, false, false, "dy");
        let c = &g.iter().find(|g| g.base == 2).unwrap().cands;
        assert_eq!((c[0].d, c[0].dx, c[0].dy), (0, -0.5, -1.0));
    }
}
