//! 転写候補（中央の見方「転写候補」）と、組を並べて比べる窓。版 4.14 の app.js の transfer candidates・pair viewer の部。
//!
//! 表と裏で幅方向位置が近い欠陥の組（/api/pairs）を、基準の面（表基準・裏基準）の欠陥ごとにまとめて並べる。
//! 条件（幅差・長さ差・裏面の反転）を変えたら読み直し（打つたびに読まないよう 250ms 待つ）、画像ありのみ・並びは手元で並べ直す。
//! 候補を押すと MAP にその組の線を出し、ダブルクリック・Enter で並べて比べる窓を開く。← → ↑ ↓ で候補を送る。

use crate::api::{api, q};
use crate::model::{model, ModelEvent, Ph, View};
use crate::prefs::set_pref;
use crate::theme::{fs, mono_font, pal, u};
use crate::views::alike::{self, Band, Pic, Sim};
use crate::views::map::data::col;
use crate::views::map::parts::{
    self, face_tag, fld, fmt2, input_el, input_text, mark_span, num_input, pbar, psum, remembered, sgn, thumb_box,
};
use crate::views::{once, views, Scene};
use crate::widgets::{btn, btn_primary, check_label, empty, measure, seg, seg_btn, tip};
use dt_core::text::{num_text, text_of};
use gpui::prelude::*;
use gpui::{
    div, px, rgb, AnyElement, App, AppContext, Context, Div, Entity, EntityId, FocusHandle, FontWeight, ScrollHandle, SharedString, Task,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::slider::{SliderEvent, SliderState};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// 表と裏の欠陥の番号の組。
pub type Pair = (i64, i64);
/// 組ごとの画像の一致率（None: 欠陥が周りと見分けられず、比べられない組。まだ聞いていない組は入っていない）。
pub type Sims = HashMap<Pair, Option<Sim>>;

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
    /// 続けて写った枚数（重複検出を 1 件と数えているとき。ふつうは 1）
    pub shots: usize,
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
            shots: v["shots"].as_u64().unwrap_or(1) as usize,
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
    /// 画像の一致率（None: まだ。Some(None): 比べられない）
    pub sim: Option<Option<Sim>>,
}

impl Cand {
    pub fn rate(&self) -> Option<u8> {
        Some(self.sim??.total)
    }
    /// 一致率の帯（None: まだ・比べられない）
    fn band(&self) -> Option<Band> {
        self.rate().map(Band::of)
    }
    /// 似ていないと分かった候補か（比べられない候補は、似ていないとは見なさず「やや似ている」と同じに扱う）
    fn far(&self) -> bool {
        self.band() == Some(Band::Far)
    }
    /// 一覧に並べる順の点（似ている順。比べられない候補は、似ていない候補の前）。
    fn rank(&self) -> f32 {
        self.rate().map_or(alike::MID as f32 - 0.5, f32::from)
    }
}

/// 基準の欠陥 1 つと、その候補。
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub base: i64,
    pub cands: Vec<Cand>,
    pub mdx: f64,
    pub mdy: f64,
}

/// 組の画像の一致率を聞く（両方に画像があり、known にまだ無い組だけ。聞く物が無ければ None）。
pub fn sims_of(d: &PairsData, lot: &str, g: &str, known: &Sims, cx: &App) -> Option<Task<Result<Sims, String>>> {
    let has = |i: &i64| d.defects.get(i).is_some_and(|x| x.img.is_some());
    let ask: Vec<Pair> = d.pairs.iter().map(|p| (p.0, p.1)).filter(|p| has(&p.0) && has(&p.1) && !known.contains_key(p)).collect();
    if ask.is_empty() {
        return None;
    }
    let t = api(cx).send_long(
        cx,
        "POST",
        "/api/likeness",
        serde_json::json!({"lot": lot, "g": g, "pairs": ask, "one": model(cx).read(cx).once.on}),
    );
    Some(cx.background_spawn(async move {
        let v = t.await?;
        Ok(ask.iter().enumerate().map(|(i, p)| (*p, Sim::parse(&v["pairs"][i]))).collect())
    }))
}

/// 並び（長さ方向順・一致率の高い順・候補数の多い順・幅差の小さい順・長さ差の小さい順）。
pub const SORTS: [(&str, &str); 5] =
    [("y", "長さ方向順"), ("sim", "一致率の高い順"), ("n", "候補数の多い順"), ("dx", "幅差の小さい順"), ("dy", "長さ差の小さい順")];

/// 組を基準の欠陥ごとにまとめる（版 4.14 の groupsOf）。front: 表基準・img_only: 画像のある欠陥だけ。
/// 候補は一致率の高い順（まだ分からない間は長さ差の小さい順）
pub fn groups_of(d: &PairsData, sims: &Sims, front: bool, img_only: bool, sort: &str) -> Vec<Group> {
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
        g.cands.push(Cand {
            d: cand.i,
            dx: if front { dx } else { -dx },
            dy: if front { dy } else { -dy },
            f,
            b,
            dup: 0,
            sim: if fd.img.is_some() && bd.img.is_some() { sims.get(&(f, b)).copied() } else { Some(None) },
        });
    }
    let mut cnt: HashMap<i64, usize> = HashMap::new();
    for g in map.values() {
        for c in &g.cands {
            *cnt.entry(c.d).or_default() += 1;
        }
    }
    let mut arr: Vec<Group> = order.into_iter().filter_map(|k| map.remove(&k)).collect();
    for g in &mut arr {
        g.cands.sort_by(|a, b| b.rank().total_cmp(&a.rank()).then(a.dy.abs().total_cmp(&b.dy.abs())));
        for c in &mut g.cands {
            c.dup = cnt[&c.d];
        }
        g.mdx = g.cands.iter().map(|c| c.dx.abs()).fold(f64::INFINITY, f64::min);
        g.mdy = g.cands.iter().map(|c| c.dy.abs()).fold(f64::INFINITY, f64::min);
    }
    let by = |g: &Group| d.defects[&g.base].y;
    match sort {
        "n" => arr.sort_by(|a, b| b.cands.len().cmp(&a.cands.len()).then(by(a).total_cmp(&by(b)))),
        "sim" => {
            let best = |g: &Group| g.cands.iter().map(Cand::rank).fold(0.0, f32::max);
            arr.sort_by(|a, b| best(b).total_cmp(&best(a)).then(by(a).total_cmp(&by(b))))
        }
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
    /// 組ごとの画像の一致率（開いているロットで聞いた物）
    sims: Sims,
    sims_task: Option<Task<()>>,
    /// sims を聞いた画像のまとまり（替わったら聞き直す。組は欠陥の番号だけで覚えているため）
    sims_of: String,
    /// 一致率を聞けなかった理由（次に読み直すときに聞き直す）
    sims_err: Option<String>,
    /// 比べる窓で、向きと縮尺をそろえるか
    align: bool,
    /// どこまで似た候補を出すか（LEVELS の番号。残りは基準ごとに 1 行へたたむ）
    level: u8,
    /// たたんだ候補を開いた基準（欠陥の番号）
    opened: HashSet<i64>,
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
        let tol0 = remembered("pTol", "5", cx);
        let tol = num_input(&tol0, "", window, cx);
        let tol_r = cx.new(|_| SliderState::new().min(0.0).max(30.0).step(0.5).default_value(tol0.parse::<f32>().unwrap_or(5.0)));
        let maxdy = num_input(&remembered("pMaxDy", "", cx), "制限なし", window, cx);
        let sort = SORTS.iter().map(|s| s.0).find(|k| *k == remembered("pSort", "sim", cx)).unwrap_or("sim");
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
                let t = num_text(v.start() as f64);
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
                me.sims.clear();
                me.sims_task = None;
                me.sims_err = None;
                me.opened.clear();
                me.plist.clear();
                me.sel = None;
                me.task = None;
                me.reload = None;
                cx.notify();
            }
            ModelEvent::LinkReady => me.load(cx),
            ModelEvent::OnceChanged => {
                // 比べる画像の選び方が変わるので、一致率も聞き直す
                me.sims.clear();
                me.load(cx);
            }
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
            sims: HashMap::new(),
            sims_task: None,
            sims_of: String::new(),
            sims_err: None,
            align: remembered("pvAlign", "1", cx) != "0",
            level: remembered("pLevel", "1", cx).parse().unwrap_or(1),
            opened: HashSet::new(),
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
        q(&[
            ("tol", &num_text(tol)),
            ("maxdy", &input_text(&self.maxdy, cx)),
            ("mirror", if self.mirror { "1" } else { "0" }),
            once_arg(cx),
        ])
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
                        me.ask_sims(cx);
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

    /// まだ一致率を聞いていない組を聞く（条件を動かしても、聞いた組は聞き直さない）。
    fn ask_sims(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let (Some(d), Some(lot), g, gen) = (self.data.clone(), m.lot.clone(), m.group.clone().unwrap_or_else(|| "img".into()), m.gen)
        else {
            return;
        };
        if self.sims_of != g {
            (self.sims, self.sims_of) = (Sims::new(), g.clone());
        }
        // 前の問いが途中なら捨てる（まだ答えの無い組は、ここでまとめて聞き直す）
        (self.sims_task, self.sims_err) = (None, None);
        let Some(t) = sims_of(&d, &lot.path, &g, &self.sims, cx) else { return };
        self.sims_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if model(cx).read(cx).gen != gen {
                    return;
                }
                me.sims_task = None;
                match r {
                    Ok(v) => me.sims.extend(v),
                    Err(e) => me.sims_err = Some(e),
                }
                me.rebuild(cx);
            });
        }));
    }

    /// 基準・画像ありのみ・並び・一致率が変わった: まとめ直す（選んだ組は選んだまま）。
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let was = self.cur().map(|(_, c)| (c.f, c.b));
        self.plist = self.data.as_ref().map(|d| groups_of(d, &self.sims, self.front, self.img_only, self.sort)).unwrap_or_default();
        self.sel =
            was.and_then(|w| self.plist.iter().enumerate().find_map(|(gi, g)| Some((gi, g.cands.iter().position(|c| (c.f, c.b) == w)?))));
        if let Some((gi, ci)) = self.sel {
            self.open_to(gi, ci);
        }
        crate::views::map::redraw(cx);
        cx.notify();
    }

    /// 一覧に出す候補か（どこまで似た候補を出すかの選び。比べられない候補は「やや似ている」の仲間に入れる）。
    fn passes(&self, c: &Cand) -> bool {
        c.band().unwrap_or(Band::Mid) as u8 + self.level >= Band::Near as u8
    }

    /// 基準の候補のうち、一覧に出している数（似ている順に並ぶので、出さない候補は後ろにまとまる）。
    fn shown(&self, g: &Group) -> usize {
        if self.sims.is_empty() || self.opened.contains(&g.base) {
            return g.cands.len();
        }
        g.cands.iter().filter(|c| self.passes(c)).count()
    }

    /// 候補 (gi, ci) がたたまれていたら開く。
    fn open_to(&mut self, gi: usize, ci: usize) {
        if let Some(g) = self.plist.get(gi) {
            if ci >= self.shown(g) {
                self.opened.insert(g.base);
            }
        }
    }

    /// MAP に描く線: (読めたか, 一覧の組〈表・裏の番号〉, 選んだ組)。
    pub fn map_lines(&self) -> (bool, Vec<Pair>, Option<Pair>) {
        let ok = self.data.as_ref().is_some_and(|d| d.ok);
        let all = self.plist.iter().flat_map(|g| g.cands.iter().take(self.shown(g)).map(|c| (c.f, c.b))).collect();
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
        self.open_to(gi, ci);
        let Some(g) = self.plist.get(gi) else { return };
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
        self.plist.iter().enumerate().flat_map(|(gi, g)| (0..self.shown(g)).map(move |ci| (gi, ci))).collect()
    }

    /// 選べる候補が無いか
    pub fn is_empty(&self) -> bool {
        self.plist.iter().all(|g| g.cands.is_empty())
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
        let i = model(cx).read(cx).once.lead(i);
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
        let d = model(cx).read(cx).once.lead(d);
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
            "一致率(%)",
            "形(%)",
            "大きさ(%)",
            "濃さ(%)",
            "基準の候補数",
            "候補の重複数",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()];
        let n = |v: Option<f64>| v.map(num_text).unwrap_or_default();
        for g in &self.plist {
            let b = &d.defects[&g.base];
            for c in &g.cands {
                let e = &d.defects[&c.d];
                let sim = c.sim.flatten();
                let pc = |f: fn(&Sim) -> u8| sim.as_ref().map(|s| f(s).to_string()).unwrap_or_default();
                rows.push(vec![
                    parts::side_name(&b.side, cx),
                    b.no.clone(),
                    b.kname.clone(),
                    n(b.x),
                    num_text(b.y),
                    n(b.a),
                    b.img.clone().unwrap_or_default(),
                    parts::side_name(&e.side, cx),
                    e.no.clone(),
                    e.kname.clone(),
                    n(e.x),
                    num_text(e.y),
                    n(e.a),
                    e.img.clone().unwrap_or_default(),
                    num_text(c.dx),
                    num_text(c.dy),
                    pc(|s| s.total),
                    pc(|s| s.shape),
                    pc(|s| s.size),
                    pc(|s| s.dark),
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
        crate::save::save_file(&name, dt_core::text::csv(&rows), window, cx);
    }

    // ------------------------------------------------------------ 描く

    fn bar(&self, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let base_btn = |id: &'static str, t: &'static str, front: bool, on: bool| {
            let me = me.clone();
            seg_btn(id, t, on).on_click(move |_, _, cx| me.update(cx, |v, cx| v.set_base(front, cx)))
        };
        let (m1, m2) = (me.clone(), me.clone());
        // スキャン方向（検査条件）と反転の選びが食い違うときは、選ぶ所のすぐ横に印を出す
        let (advice, mirror_tip) = match self.data.as_ref().and_then(|d| d.scan.filter(|same| *same == d.mirror)) {
            Some(true) => (Some("不要"), "スキャン方向が表裏同一なので、反転は不要です"),
            Some(false) => (Some("推奨"), "スキャン方向が表裏逆なので、反転を推奨します"),
            None => (None, "裏面の幅方向が表面と逆向きに記録されている場合にON"),
        };
        let advice = advice.map(|t| {
            div()
                .px(u(6.))
                .rounded(u(9.))
                .text_size(u(fs::XS))
                .font_weight(FontWeight::BOLD)
                .bg(rgb(col::MANY_BG))
                .text_color(rgb(col::MANY_INK))
                .child(t)
        });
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
            .child(
                fld()
                    .id("f-pMirror")
                    .tooltip(tip(mirror_tip))
                    .child(check_label("pMirror", self.mirror, "裏面の幅方向を反転").on_click(move |_, _, cx| {
                        m1.update(cx, |me, cx| {
                            me.mirror = !me.mirror;
                            set_pref(cx, "pMirror", if me.mirror { "1" } else { "0" });
                            me.reload(cx);
                            cx.notify();
                        })
                    }))
                    .children(advice),
            )
            .child(
                fld().child(
                    check_label("pImgOnly", self.img_only, "画像ありのみ")
                        .on_click(move |_, _, cx| m2.update(cx, |me, cx| me.set_img_only(!me.img_only, cx))),
                ),
            )
    }

    /// 並びの選び。
    fn sort_pick(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        fld()
            .child("並び")
            .child({
                let (e1, e2, e3) = (cx.entity(), cx.entity(), cx.entity());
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
            })
            .id("f-pSort")
    }

    /// まとめの行（数）と、一覧の出し方（一致率でたたむ・並び・CSV）。
    fn result_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let sum = self.summary(cx)?.border_b_0().flex_1().min_w_0();
        let me = cx.entity();
        let level = (!self.sims.is_empty()).then(|| self.level_pick(cx));
        let sort = self.sort_pick(window, cx);
        let csv = btn("pCsv", "CSV")
            .tooltip(tip("表示中の候補をCSVで保存（たたんだ候補も入る）"))
            .on_click(move |_, w, cx| me.update(cx, |me, cx| me.csv(w, cx)));
        let row = || div().flex().flex_none().items_center().gap_x(u(12.)).pr(u(10.));
        let all = div().flex().flex_none().flex_col().bg(rgb(pal::PANE)).border_b_1().border_color(rgb(pal::LINE2));
        Some(if Fit::of(self.list_w.get()) == Fit::Wide {
            all.child(row().py(u(3.)).child(sum).children(level).child(sort).child(csv))
        } else {
            all.child(row().pt(u(4.)).child(sum).child(csv))
                .child(row().flex_wrap().gap_y(u(4.)).pl(u(10.)).pb(u(5.)).children(level).child(sort))
        })
    }

    /// 一覧に出す候補を、一致率の帯で選ぶ（帯ごとの組の数つき。出さない候補は、基準ごとに 1 行へたたむ）。
    fn level_pick(&self, cx: &mut Context<Self>) -> Div {
        let n = |b: Band| self.plist.iter().flat_map(|g| &g.cands).filter(|c| c.band().unwrap_or(Band::Mid) >= b).count();
        let b = [
            (format!("{}%以上", alike::NEAR), Band::Near, "よく似ている"),
            (format!("{}%以上", alike::MID), Band::Mid, "やや似ている物まで"),
            ("全部".into(), Band::Far, "似ていない物まで"),
        ];
        let btns = b.into_iter().zip(0u8..).map(|((t, b, name), lv)| {
            let me = cx.entity();
            seg_btn(SharedString::from(format!("pLv{lv}")), format!("{t} {}組", n(b)), self.level == lv)
                .when(lv == 0, |d| d.border_l_0())
                .px(u(8.))
                .py(u(3.))
                .text_size(u(fs::SM))
                .whitespace_nowrap()
                .tooltip(tip(format!("{name}候補だけを出す。ほかは基準ごとに 1 行にたたむ。{}", alike::ABOUT)))
                .on_click(move |_, _, cx| {
                    me.update(cx, |me, cx| {
                        me.level = lv;
                        me.opened.clear();
                        set_pref(cx, "pLevel", lv.to_string());
                        me.rebuild(cx);
                    })
                })
        });
        fld().child("一致率").child(seg().children(btns.collect::<Vec<_>>()))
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
        let groups = self.data.as_ref().map(|d| groups_of(d, &self.sims, self.front, self.img_only, "y")).unwrap_or_default();
        let npair: usize = groups.iter().map(|g| g.cands.len()).sum();
        let multi = groups.iter().filter(|g| g.cands.len() > 1).count();
        let mut cond = String::from("件");
        if !d.fin {
            cond += "（画像展開中）";
        }
        let t = |s: &str| (s.to_string(), false);
        let b = |s: String| (s, true);
        Some(psum(vec![
            t(&format!("{bname} ")),
            b(nbase.to_string()),
            t("件中 "),
            b(groups.len().to_string()),
            t("件に候補 ／ ペア "),
            b(npair.to_string()),
            t("組 ／ 複数候補 "),
            b(multi.to_string()),
            t(&cond),
        ]))
    }
}

/// 転写距離が「同じ」とみなす差（m）。
const SAME_DY: f64 = 0.1;

/// 一覧の行を作る間の材料。
struct Ctx {
    d: Arc<PairsData>,
    tol: f64,
    fit: Fit,
    /// 計算に使った組（汚れ位置 A・B）と、最有力の起点
    used: Option<(f64, f64)>,
    likely: Option<String>,
    /// 似ていない物を除いた候補の転写距離（m）
    dys: Vec<f64>,
    /// 基準の面（名前・絵の問い合わせの字）
    bname: String,
    face: &'static str,
    who: EntityId,
}

/// 名前・値・単位の 1 行（転写距離・幅差）。ink: 名前と単位の字の色。
fn gap_line(t: &'static str, v: String, unit: &'static str, ink: u32) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(u(3.))
        .whitespace_nowrap()
        .text_size(u(fs::SM))
        .text_color(rgb(ink))
        .child(div().w(u(50.)).child(t))
        .child(div().font_family(mono_font()).font_weight(FontWeight::BOLD).text_size(u(fs::MD)).text_color(rgb(pal::TXT)).child(v))
        .child(unit)
}

/// 選んだ行（水色の地）では、灰色の字を濃くする。
fn sub_ink(on: bool) -> u32 {
    if on {
        col::SUB_ON
    } else {
        pal::SUB
    }
}

/// No.・分類・記号（1 行）。
fn name_of(d: &Defect) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(5.))
        .whitespace_nowrap()
        .text_size(u(fs::SM))
        .font_weight(FontWeight::BOLD)
        .child(div().font_family(mono_font()).child(format!("No.{}", d.no)))
        .child(d.kname.clone())
        .child(mark_span(&d.kmark, &d.kcolor))
}

/// 幅位置・長さ位置・面積（1 行。縦に積むときは flex_col を足す）。
fn place_of(d: &Defect, ink: u32) -> Div {
    let n = |t: &'static str, v: String, unit: &'static str| {
        let v = div().font_family(mono_font()).text_color(rgb(pal::TXT)).child(v);
        div().flex().gap(u(3.)).whitespace_nowrap().child(t).child(v).child(unit)
    };
    div().flex().gap_x(u(12.)).text_color(rgb(ink)).child(n("OS～", fmt2(d.x), "mm")).child(n("長さ", fmt2(Some(d.y)), "m")).child(n(
        "面積",
        fmt2(d.a),
        "mm²",
    ))
}

impl PairsView {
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
        let k = {
            let c = views(cx).calc.read(cx);
            Ctx {
                tol: input_text(&self.tol, cx).parse::<f64>().unwrap_or(0.5).max(0.5),
                fit: Fit::of(self.list_w.get()),
                // 開いているロットを計算していて、汚れ位置 A・B がこの組の基準・候補の位置と同じ組に札を付ける
                used: c.used_soil(cx),
                likely: c.likely_text(),
                dys: {
                    let all = self.plist.iter().flat_map(|g| &g.cands);
                    all.filter(|c| !c.far()).map(|c| c.dy).collect()
                },
                bname: if self.front { parts::side_name(&d.front, cx) } else { parts::side_name(&d.back, cx) },
                face: if self.front { "front" } else { "back" },
                who: cx.entity_id(),
                d,
            }
        };
        let show = self.pshow.min(self.plist.len());
        let by_sim = self.sort == "sim" && !self.sims.is_empty();
        let mut rows: Vec<AnyElement> = Vec::with_capacity(show + 1);
        for (gi, g) in self.plist[..show].iter().enumerate() {
            let first = gi == 0;
            let head = first || (by_sim && self.plist[gi - 1].cands[0].band() != g.cands[0].band());
            let head = head.then(|| self.section(by_sim.then(|| g.cands[0].band()), first));
            let row = self.group_rows(&k, gi, g, cx);
            // 見出しは、その下の初めの組と 1 つの子に（送るときの番号〈scroll_to_item〉が組の番号と合い、初めの組へ送ると見出しも見える）
            let row = match head {
                Some(h) => div().flex().flex_none().flex_col().gap(u(8.)).child(h).child(row).into_any_element(),
                None => row,
            };
            rows.push(row);
        }
        if self.plist.len() > show {
            let m = cx.entity();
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
            .children(rows)
            .child(measure(self.list_w.clone(), true, k.who))
            .into_any_element()
    }

    /// 一致率の帯の見出し（組のいちばん似た候補の帯。似ている順に並べていないときは None で、数だけ）。初めの見出しの右に、重ねた絵の色の説明。
    fn section(&self, b: Option<Option<Band>>, first: bool) -> Div {
        let (ink, t) = match b {
            None => (pal::TXT, "候補がある"),
            Some(None) => (col::SUB_ON, "一致率を出せない候補だけ"),
            Some(Some(Band::Far)) => (col::SUB_ON, "似た候補が無い"),
            Some(Some(Band::Mid)) => (Band::Mid.ink(), "やや似ている候補がある"),
            Some(Some(Band::Near)) => (Band::Near.ink(), "よく似ている候補がある"),
        };
        let n = self.plist.iter().filter(|g| b.is_none_or(|b| g.cands[0].band() == b)).count();
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_x(u(6.))
            .px(u(4.))
            .whitespace_nowrap()
            .children(b.flatten().map(|b| div().w(u(10.)).h(u(10.)).rounded(u(2.)).bg(rgb(b.fill()))))
            .child(div().font_weight(FontWeight::BOLD).text_color(rgb(ink)).child(t))
            .child(div().text_size(u(fs::SM)).text_color(rgb(col::SUB_ON)).child(format!("基準 {n} 件")))
            .child(div().flex_1().h(px(1.)).bg(rgb(pal::LINE)))
            .children((first && !self.sims.is_empty()).then(alike::legend))
    }

    /// 一致率の欄（数と帯）。まだ・比べられないときは字で。
    fn rate_of(&self, c: &Cand, ink: u32) -> Div {
        let word = |t: &'static str| div().text_size(u(fs::SM)).text_color(rgb(ink)).child(t);
        match c.sim {
            None if self.sims_err.is_some() => word("一致率を出せませんでした"),
            None => word("一致率を計算中…"),
            Some(None) => word("一致率 —（比べられない）"),
            Some(Some(s)) => alike::rate_on(s.total, 19., ink),
        }
    }

    /// 計算へのボタン（計算に使った組なら、その札）。
    fn calc_of(&self, k: &Ctx, id: &str, on: bool, a: f64, b: f64) -> gpui::Stateful<Div> {
        match k.used.filter(|&u| crate::views::calc::same_pair(u, a, b)) {
            Some(_) => used_tag(SharedString::from(format!("pcUsed-{id}")), k.likely.clone()),
            None => calc_btn(SharedString::from(format!("pcCalc-{id}")), on, a, b),
        }
    }

    /// 基準 1 つの枠（押すと、いちばん似た候補を選ぶ）。
    fn frame(&self, gi: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let (m, on) = (cx.entity(), self.sel.is_some_and(|s| s.0 == gi));
        div()
            .id(SharedString::from(format!("pg-{gi}")))
            .flex()
            .flex_none()
            .bg(rgb(pal::PANE))
            .border_1()
            .rounded(u(6.))
            .cursor_pointer()
            .map(|d| if on { d.border_color(rgb(pal::ACC)).shadow_xs() } else { d.border_color(rgb(pal::LINE)) })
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
    }

    /// 基準の 1 行（縮小画像・面・No.・位置・面積・候補の数・たたんだ候補）。
    fn base_line(&self, k: &Ctx, gi: usize, g: &Group, cx: &mut Context<Self>) -> Div {
        let base = &k.d.defects[&g.base];
        let (shown, low) = (self.shown(g), k.fit.below());
        let fold = self.fold_line(gi, g, shown, low, cx);
        let n = || div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(format!("候補 {}", g.cands.len())).into_any_element();
        div()
            .flex()
            .items_center()
            .gap(u(8.))
            .px(u(8.))
            .py(u(4.))
            // 候補の行に基準の絵が並ぶときは、縮小画像を重ねて出さない
            .children((shown == 0).then(|| thumb_box(base.img.as_deref(), 40., 30., false, k.who, cx)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_x(u(if low { 8. } else { 12. }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(face_tag(&base.side, cx))
                            .child(name_of(base))
                            .children(once::row_tag(&format!("b{gi}"), base, cx)),
                    )
                    .child(place_of(base, pal::SUB).flex_wrap().gap_x(u(if low { 8. } else { 12. })).text_size(u(fs::SM))),
            )
            .child(fold.unwrap_or_else(n))
    }

    /// 基準・重ね・候補の 3 枚（同じ縮尺・同じ向きに切り出す。まだ比べていなければ縮小画像）。下に役と向き。
    fn trio(&self, k: &Ctx, g: &Group, c: &Cand, side: f32, ink: u32, cx: &mut Context<Self>) -> Div {
        let (base, e, sim) = (&k.d.defects[&g.base], &k.d.defects[&c.d], c.sim.flatten());
        let (ca, cb) = (parts::side_color(&base.side, cx), parts::side_color(&e.side, cx));
        // どちらにも画像が無ければ、枠だけ低く（行を縮める）
        let tall = if base.img.is_none() && e.img.is_none() { side * 0.62 } else { side };
        let cell = |pic: Div, line: gpui::Hsla, t: &'static str| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .w(u(side))
                .child(pic.w(u(side)).h(u(tall)).border_t_2().border_color(line))
                .child(div().text_size(u(fs::XS)).line_height(u(15.)).whitespace_nowrap().text_color(rgb(ink)).child(t))
        };
        let (pa, pm, pb) = match sim {
            Some(s) => {
                let (a, b) = s.pics(self.front);
                (
                    alike::picture(a, b, Pic::Cut(0), k.who, cx),
                    Some(alike::picture(a, b, Pic::Over(s.flip, k.face), k.who, cx)),
                    alike::picture(b, a, Pic::Cut(s.flip), k.who, cx),
                )
            }
            None => (
                thumb_box(base.img.as_deref(), side, side, false, k.who, cx),
                None,
                thumb_box(e.img.as_deref(), side, side, false, k.who, cx),
            ),
        };
        div()
            .flex()
            .flex_none()
            .gap(u(3.))
            .child(cell(pa, ca, "基準"))
            .children(pm.map(|p| cell(p, rgb(0x3b2c3c).into(), "重ね")))
            .child(cell(pb, cb, sim.map_or("候補", |s| s.way())))
    }

    /// 転写距離と幅差（値と、許容の中での位置）。
    fn gaps(&self, k: &Ctx, id: &str, c: &Cand, ink: u32) -> Div {
        let pos = (50.0 + (c.dx / k.tol) * 50.0).clamp(0.0, 100.0) as f32;
        div()
            .flex()
            .flex_col()
            .gap(u(1.))
            .child(gap_line("転写距離", sgn(c.dy, 2), "m", ink).flex_wrap().children(self.same_dy(k, id, c)))
            .child(gap_line("幅差", sgn(c.dx, 2), "mm", ink))
            .child(dxbar(pos, k.tol, SharedString::from(format!("dx-{id}"))))
    }

    /// 転写距離がそろう組の数（2 組から。同じ設備の同じ所で転写した物は、同じ距離で続く）。
    fn same_dy(&self, k: &Ctx, id: &str, c: &Cand) -> Option<gpui::Stateful<Div>> {
        let n = k.dys.iter().filter(|d| (*d - c.dy).abs() <= SAME_DY).count();
        (!c.far() && n > 1).then(|| {
            crate::widgets::flag(format!("同じ距離 {n}組"), crate::widgets::Tone::Plain)
                // 押せない札なので、押せる札（白地に青い枠）と見分けられるように淡い地だけにする
                .bg(rgb(pal::ACCBG))
                .border_color(rgb(pal::ACCBG))
                .text_color(rgb(pal::ACC))
                .id(SharedString::from(format!("same-{id}")))
                .tooltip(tip(format!(
                    "転写距離がこの組と ±{SAME_DY} m でそろう組の数（似ていない候補は除く）。多いほど、同じ所で続けて転写した疑いが強い"
                )))
        })
    }

    /// 同じ欠陥がほかの基準の候補にもなっている印。
    fn dup_of(&self, k: &Ctx, id: &str, c: &Cand) -> Option<AnyElement> {
        (c.dup > 1).then(|| {
            div()
                .id(SharedString::from(format!("dup-{id}")))
                .text_size(u(fs::XS))
                .font_weight(FontWeight::BOLD)
                .whitespace_nowrap()
                .text_color(rgb(col::MANY_INK))
                .tooltip(tip(format!("この欠陥は{}件の{}欠陥の候補になっています", c.dup, k.bname)))
                .child(format!("他でも候補 ×{}", c.dup))
                .into_any_element()
        })
    }

    /// 候補の名前・位置・面積（縦に積む）。
    fn about(&self, k: &Ctx, id: &str, c: &Cand, ink: u32, cx: &mut Context<Self>) -> Div {
        let e = &k.d.defects[&c.d];
        div()
            .flex()
            .flex_col()
            .gap(u(1.))
            .child(div().flex().items_center().gap(u(5.)).child(face_tag(&e.side, cx)).child(name_of(e)))
            .child(place_of(e, ink).flex_col().gap(u(0.)).text_size(u(fs::XS)).line_height(u(15.)))
            .children(once::row_tag(id, e, cx).map(|t| div().flex().mt(u(2.)).child(t)))
            .children(self.dup_of(k, id, c))
    }

    /// 基準 1 つ: 見出しの 1 行と、候補 1 組ごとの行。
    fn group_rows(&self, k: &Ctx, gi: usize, g: &Group, cx: &mut Context<Self>) -> AnyElement {
        let head = self.base_line(k, gi, g, cx);
        // 一致率で比べた 2 枚（基準の続きには、いちばん上の候補と比べた 1 枚を書く）
        let used = |ci: usize| g.cands[ci].sim.flatten().map(|s| s.pics(self.front));
        let more = once::row_shots(&format!("sb{gi}"), &k.d.defects[&g.base], used(0).map(|p| p.0), k.who, cx);
        let rows: Vec<AnyElement> = (0..self.shown(g))
            .flat_map(|ci| {
                let shots = once::row_shots(&format!("sc{gi}-{ci}"), &k.d.defects[&g.cands[ci].d], used(ci).map(|p| p.1), k.who, cx);
                [Some(self.row(k, gi, g, ci, cx)), shots.map(|s| s.into_any_element())].into_iter().flatten()
            })
            .collect();
        self.frame(gi, cx)
            .flex_col()
            .child(head.when(!rows.is_empty(), |d| d.border_b_1().border_color(rgb(pal::LINE2))))
            .children(more)
            .children(rows)
            .into_any_element()
    }

    /// 候補 1 組の行: 基準・重ね・候補の絵 → 候補の名前と位置 → 一致率と内訳 → 転写距離・幅差 → 計算へ（ボタンはいつも右端）。
    fn row(&self, k: &Ctx, gi: usize, g: &Group, ci: usize, cx: &mut Context<Self>) -> AnyElement {
        let (c, id, on) = (&g.cands[ci], format!("{gi}-{ci}"), self.sel == Some((gi, ci)));
        let ink = sub_ink(on);
        let side = match k.fit {
            Fit::Wide => 84.,
            Fit::Stack => 66.,
            _ => 58.,
        };
        let trio = self.trio(k, g, c, side, ink, cx);
        let about = self.about(k, &id, c, ink, cx).flex_none();
        let rate = self.rate_of(c, ink);
        let parts = c.sim.flatten().map(|s| alike::parts_of(&s, ink));
        let gaps = self.gaps(k, &id, c, ink);
        let calc = div().flex().flex_none().justify_end().child(self.calc_of(k, &id, on, k.d.defects[&g.base].y, k.d.defects[&c.d].y));
        let col = || div().flex().flex_col().min_w_0();
        let row = self.pick_row(SharedString::from(format!("pc-{id}")), gi, ci, cx).items_start().gap(u(14.)).px(u(8.)).py(u(6.));
        let rated = |w: f32| col().w(u(w)).flex_none().gap(u(2.));
        match k.fit {
            Fit::Wide => row
                .child(trio)
                .child(about.w(u(138.)))
                .child(rated(150.).child(rate).children(parts))
                .child(gaps.flex_1().min_w(u(140.)).max_w(u(230.)))
                .child(calc.ml_auto().self_center()),
            Fit::Stack => row
                .child(trio)
                .child(about.w(u(138.)))
                .child(rated(150.).child(rate).children(parts))
                .child(col().flex_1().gap(u(8.)).child(gaps).child(calc)),
            // 狭い欄では、内訳を絵の下に
            Fit::Below => row
                .child(col().flex_none().gap(u(2.)).child(trio).children(parts))
                .child(about.w(u(122.)))
                .child(col().flex_1().gap(u(3.)).child(rate).child(gaps).child(calc.mt(u(5.)))),
            Fit::Column => row
                .flex_col()
                .items_stretch()
                .gap(u(6.))
                .child(div().flex().gap(u(14.)).child(trio).child(about))
                .child(div().flex().gap(u(14.)).child(rated(150.).child(rate).children(parts)).child(gaps.flex_1().min_w_0()))
                .child(calc),
        }
        .into_any_element()
    }

    /// 押すと候補 (gi, ci) を選び、2 度押すと並べて比べる行。
    fn pick_row(&self, id: SharedString, gi: usize, ci: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let (m, on) = (cx.entity(), self.sel == Some((gi, ci)));
        div()
            .id(id)
            .flex()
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
    }

    /// たたんだ候補の 1 行（「ほかに似ていない候補 2（47〜52%） ▾」。押すと開く・もう一度でたたむ）。
    fn fold_line(&self, gi: usize, g: &Group, shown: usize, short: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let keep = g.cands.iter().filter(|c| self.passes(c)).count();
        let rest: Vec<u8> = g.cands[keep..].iter().filter_map(Cand::rate).collect();
        if self.sims.is_empty() || rest.is_empty() {
            return None;
        }
        let (hi, lo) = (rest[0], rest[rest.len() - 1]);
        let span = if hi == lo { format!("{hi}%") } else { format!("{lo}〜{hi}%") };
        let kind = if Band::of(hi) == Band::Far { "似ていない候補" } else { "ほかの候補" };
        let n = rest.len();
        let t = match (shown > keep, keep, short) {
            (true, _, true) => "▴ たたむ".into(),
            (true, ..) => format!("▴ {kind}をたたむ"),
            (_, _, true) => format!("▾ {} {n}件", if Band::of(hi) == Band::Far { "似ていない" } else { "ほか" }),
            (_, 0, _) => format!("▾ 似た候補なし（{n}件・{span}）"),
            _ => format!("▾ {kind} {n}件（{span}）"),
        };
        let (me, base) = (cx.entity(), g.base);
        let line = crate::widgets::btn_link(SharedString::from(format!("pcFold-{gi}")), t)
            .text_size(u(fs::SM))
            .tooltip(tip(format!("幅方向の位置は近いが、見た目が違う候補 {n}件（一致率 {span}）。押すと出す・たたむ")))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                me.update(cx, |me, cx| {
                    if !me.opened.remove(&base) {
                        me.opened.insert(base);
                    }
                    cx.notify();
                })
            });
        Some(div().flex().flex_none().py(u(3.)).child(line).into_any_element())
    }
}

/// 候補の行の置き方（一覧の欄の幅で決める。窓の幅では決めない: 欄の幅は左右の欄の開き方で変わる）。
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    /// 絵・名前・一致率・転写距離・ボタンを横 1 列
    Wide,
    /// ボタンを転写距離の下へ
    Stack,
    /// 一致率の内訳を絵の下へ・一致率と転写距離を縦に積む
    Below,
    /// さらに狭い: 絵と名前の下に、一致率と転写距離
    Column,
}

impl Fit {
    /// 欄の幅 w（測る前は 0）から。境は、横に並べる物の幅の合計。
    fn of(w: f32) -> Fit {
        match w {
            w if w <= 0.0 || w >= 880.0 => Fit::Wide,
            w if w >= 730.0 => Fit::Stack,
            w if w >= 520.0 => Fit::Below,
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
        .bg(rgb(pal::LINE))
        .tooltip(tip(format!("許容 ±{}mm 内の位置", num_text(tol))))
        .child(div().absolute().left(gpui::relative(0.5)).top(px(-2.)).bottom(px(-2.)).w(px(1.)).bg(rgb(pal::SUB)))
        .child(
            div().absolute().top_0().bottom_0().left(gpui::relative(pos / 100.0)).ml(px(-1.5)).w(px(3.)).rounded(px(2.)).bg(rgb(pal::ACC)),
        )
}

impl Render for PairsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.bar(cx);
        let sum = self.result_bar(window, cx);
        let list = self.list(cx);
        div().id("pairView").track_focus(&self.focus).flex().flex_col().size_full().min_h_0().child(bar).children(sum).child(list)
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

/// 欄 1 つ（面・No.・位置の見出しと画像）。aligned: 向きと縮尺をそろえた絵（無ければ検査計の画像のまま）。
fn pv_side(d: &Defect, role: &str, aligned: Option<Div>, who: EntityId, cx: &mut App) -> Div {
    let b = |t: String| div().font_weight(FontWeight::BOLD).child(t);
    let pic = match (aligned, &d.img) {
        (Some(a), _) => a.size_full().bg(gpui::transparent_black()).into_any_element(),
        (None, Some(k)) => match parts::image_of(k, true, who, cx) {
            Some(im) => gpui::img(im).size_full().object_fit(gpui::ObjectFit::Contain).into_any_element(),
            None => div().into_any_element(),
        },
        (None, None) => div().text_color(rgb(col::PV_NOIMG)).child("画像なし").into_any_element(),
    };
    let name = div()
        .flex()
        .items_baseline()
        .gap(u(10.))
        .whitespace_nowrap()
        .child(face_tag(&d.side, cx))
        .child(b(format!("No.{}", d.no)).text_size(u(14.)))
        .child(div().flex().gap(u(4.)).child(d.kname.clone()).child(mark_span(&d.kmark, &d.kcolor)))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .text_color(rgb(pal::FAINT))
                .child(format!("{role}{}", d.img.as_ref().map(|i| format!(" / {i}")).unwrap_or_default())),
        );
    let place = div()
        .flex()
        .gap(u(10.))
        .whitespace_nowrap()
        .overflow_hidden()
        .child(div().flex().gap(u(3.)).child("幅方向OS～").child(b(fmt2(d.x))).child("mm"))
        .child(div().flex().gap(u(3.)).child("長さ方向").child(b(fmt2(Some(d.y)))).child("m"))
        .child(format!("面積 {}mm²", fmt2(d.a)));
    pv_pane(parts::side_color(&d.side, cx), name, place, pic)
}

/// 欄の枠（見出しは 2 段。並べた画像の高さがそろう）。
fn pv_pane(line: gpui::Hsla, top: Div, sub: Div, pic: AnyElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .border_3()
        .border_color(line)
        .rounded(u(4.))
        .child(div().flex().flex_col().flex_none().px(u(8.)).py(u(4.)).bg(rgb(pal::HEAD)).text_size(u(fs::SM)).child(top).child(sub))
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
        // 一覧でたたんだ組は送らない（数を出す）
        let skip = match p.plist.iter().map(|g| g.cands.len()).sum::<usize>() - fl.len() {
            0 => String::new(),
            n => format!("（似ていない {n} 組は飛ばす）"),
        };
        let m = model(cx).read(cx);
        let eq = m.lot.as_ref().map(|l| l.eq.clone()).unwrap_or_default();
        let lotno = m.lot_pins("summary").first().map(|v| text_of(&v["value"])).unwrap_or_default();
        let base = d.defects[&g.base].clone();
        let cand = d.defects[&c.d].clone();
        let who = cx.entity_id();
        let (p1, p2, p3) = (pv.clone(), pv.clone(), cx.entity());
        let sim = c.sim.flatten();
        let has_sim = sim.is_some();
        let (pa, pb) = sim.map_or((base.i, cand.i), |s| s.pics(p.front));
        let align = has_sim && p.align;
        let face = if p.front { "front" } else { "back" };
        let pane = |d: &Defect, role: &'static str, cut: Option<(i64, i64, u8)>, cx: &mut App| {
            let pic = cut.map(|(i, with, flip)| alike::picture(i, with, Pic::Cut(flip), who, cx));
            pv_side(d, role, pic, who, cx)
        };
        let flip = sim.map_or(0, |s| s.flip);
        let left = pane(&base, "基準", align.then_some((pa, pb, 0)), cx);
        let turned = ["候補", "候補・左右を逆に表示", "候補・上下を逆に表示", "候補・上下左右を逆に表示"][flip as usize & 3];
        let right = pane(&cand, if align { turned } else { "候補" }, align.then_some((pb, pa, flip)), cx);
        let mid = sim.filter(|_| align).map(|s| {
            let pic = alike::picture(pa, pb, Pic::Over(s.flip, face), who, cx).size_full().bg(gpui::transparent_black());
            pv_pane(
                rgb(pal::HEAD_LINE).into(),
                div().text_size(u(14.)).font_weight(FontWeight::BOLD).child("重ねた絵"),
                div().text_color(rgb(pal::HEAD_TXT)).whitespace_nowrap().child("赤: 表だけ・青: 裏だけ・濃い紫: 重なり"),
                pic.into_any_element(),
            )
        });
        let pv2 = pv.clone();
        let toggle = has_sim.then(|| {
            let b = |id: &'static str, t: &'static str, on: bool| {
                let pv = pv2.clone();
                seg_btn(id, t, align == on)
                    .when(align != on, |d| d.bg(rgb(col::PV_BTN)).text_color(rgb(pal::PANE)))
                    .border_color(rgb(pal::HEAD_LINE))
                    .on_click(move |_, _, cx| {
                        pv.update(cx, |p, cx| {
                            p.align = on;
                            set_pref(cx, "pvAlign", if on { "1" } else { "0" });
                            views(cx).pair_viewer.update(cx, |_, cx| cx.notify());
                            cx.notify();
                        })
                    })
            };
            div()
                .id("pvAlign")
                .tooltip(tip("そろえて比べる: 2 つの欠陥を同じ縮尺・同じ向きに切り出す／検査計の画像: 撮ったままの画像"))
                .child(seg().border_color(rgb(pal::HEAD_LINE)).child(b("pvAlignOn", "そろえて比べる", true).border_l_0()).child(b(
                    "pvAlignOff",
                    "検査計の画像",
                    false,
                )))
        });
        // 一致率と内訳
        let rate = sim.map(|s| {
            let b = Band::of(s.total);
            let part = |t: &'static str, v: u8| {
                div()
                    .flex()
                    .items_center()
                    .gap(u(5.))
                    .child(t)
                    .child(div().w(u(64.)).flex().child(alike::meter(v, 6.).bg(rgb(pal::HEAD_LINE))))
                    .child(div().child(v.to_string()))
            };
            div()
                .id("pvRate")
                .tooltip(tip(alike::ABOUT))
                .flex()
                .items_center()
                .gap(u(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child("一致率")
                        .child(
                            div().text_size(u(16.)).text_color(rgb(pal::PANE)).font_weight(FontWeight::BOLD).child(format!("{}%", s.total)),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(match b {
                                    Band::Near => 0x8fd6a0,
                                    Band::Mid => pal::AMBER,
                                    Band::Far => pal::HEAD_TXT,
                                }))
                                .child(b.name()),
                        ),
                )
                .child(part("形", s.shape))
                .child(part("大きさ", s.size))
                .child(part("濃さ", s.dark))
        });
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
                .child(crate::keys::front())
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
                        .child(div().font_family(mono_font()).child(format!("転写候補比較  {eq} {lotno}")))
                        .child(div().text_size(u(fs::MD)).child(format!("{} 組中 {} 組目{skip}", fl.len(), k + 1)))
                        .child(div().flex_1())
                        .children(toggle)
                        .child(
                            calc_btn("pvCalc".into(), false, base.y, cand.y)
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
                        .items_center()
                        .gap_x(u(18.))
                        .gap_y(u(2.))
                        .p(u(6.))
                        .bg(rgb(col::PV_DELTA))
                        .font_family(mono_font())
                        .text_size(u(fs::MD))
                        .children(rate)
                        .child(div().flex().items_center().gap(u(4.)).child("転写距離").child(big(sgn(c.dy, 2))).child("m"))
                        .child(div().flex().items_center().gap(u(4.)).child("幅差").child(big(sgn(c.dx, 2))).child("mm"))
                        .child(format!("候補 {}件中 似ている順 {}番", g.cands.len(), ci + 1))
                        .child(div().text_size(u(fs::SM)).child("↑↓←→＝前後の候補・Esc＝閉じる")),
                )
                .child(div().flex().flex_1().min_h_0().gap(u(6.)).p(u(6.)).child(left).children(mid).child(right))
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
        // 本物らしい画像のロット（画像の一致率）
        Scene {
            name: "match-pairs",
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| p.step(1, cx));
            },
            settle_ms: 1500,
        },
        // 裏基準で、似ていない候補まで全部を出した
        Scene {
            name: "match-pairs-all",
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| {
                    p.set_base(false, cx);
                    p.level = Band::Near as u8;
                    p.step(1, cx);
                });
            },
            settle_ms: 1600,
        },
        Scene {
            name: "match-viewer",
            run: |w, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| p.open_viewer(w, cx));
            },
            settle_ms: 1500,
        },
        Scene {
            name: "match-viewer-far",
            run: |w, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pairs, cx));
                views(cx).pairs.update(cx, |p, cx| {
                    if let Some((gi, _)) = p.plist.iter().enumerate().find(|(_, g)| g.cands.len() > 2) {
                        p.select(gi, 2, cx);
                    }
                    p.open_viewer(w, cx);
                });
            },
            settle_ms: 1500,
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
fn calc_btn(id: SharedString, main: bool, a: f64, b: f64) -> gpui::Stateful<Div> {
    let t = "この組で転写計算 ▸";
    if main { btn_primary(id, t).px(u(6.)).py(u(1.)).text_size(u(fs::SM)) } else { crate::widgets::btn_mini(id, t) }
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

/// 重複検出を 1 件と数えるか（転写候補・ピッチ候補の問い合わせの字）。
pub fn once_arg(cx: &App) -> (&'static str, &'static str) {
    ("one", if model(cx).read(cx).once.on { "1" } else { "0" })
}

/// 欠陥（DETECT_INFO の番号 d）の転写候補の数（画像のカードの「転写候補 n」の札。無ければ 0）。
pub fn pair_count(d: i64, cx: &App) -> usize {
    let d = model(cx).read(cx).once.lead(d);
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
        let g = groups_of(&d, &Sims::new(), true, false, "y");
        // 長さ方向順: 基準 1（10m）→ 0（30m）。候補は長さ差の小さい順
        assert_eq!(g.iter().map(|g| g.base).collect::<Vec<_>>(), vec![1, 0]);
        assert_eq!(g[0].cands.iter().map(|c| c.d).collect::<Vec<_>>(), vec![3, 2]);
        // 欠陥 2 は 2 つの基準の候補
        assert_eq!(g[0].cands[1].dup, 2);
        // 画像ありのみなら、画像の無い 3 は外れる
        let g = groups_of(&d, &Sims::new(), true, true, "n");
        assert_eq!(g.iter().map(|g| g.cands.len()).collect::<Vec<_>>(), vec![1, 1]);
        // 裏基準では幅差・長さ差の向きが逆
        let g = groups_of(&d, &Sims::new(), false, false, "dy");
        let c = &g.iter().find(|g| g.base == 2).unwrap().cands;
        assert_eq!((c[0].d, c[0].dx, c[0].dy), (0, -0.5, -1.0));
    }

    #[test]
    fn the_likest_candidate_comes_first() {
        let mut d = data();
        let sim = |total| Some(Sim { total, shape: total, size: total, dark: total, flip: 0, at: (0, 0) });
        // 基準 1 の候補: 2（長さ差 21・よく似ている）と 3（長さ差 2・画像なし＝比べられない）
        let sims = Sims::from([((0, 2), sim(40)), ((1, 2), sim(90))]);
        let g = groups_of(&d, &sims, true, false, "sim");
        assert_eq!(g.iter().map(|g| g.base).collect::<Vec<_>>(), vec![1, 0], "似た候補のある基準が先");
        assert_eq!(g[0].cands.iter().map(|c| (c.d, c.rate())).collect::<Vec<_>>(), vec![(2, Some(90)), (3, None)]);
        assert!(g[1].cands[0].far() && !g[0].cands[1].far(), "比べられない候補は、似ていないとは見なさない");
        // 似ていない候補は、比べられない候補より後ろ（一覧では後ろだけをたたむ）
        d.defects.get_mut(&3).unwrap().img = Some("0000/3.bmp".into());
        let sims = Sims::from([((1, 2), sim(64)), ((1, 3), None)]);
        let g = groups_of(&d, &sims, true, false, "y");
        assert_eq!(g[0].cands.iter().map(|c| c.d).collect::<Vec<_>>(), vec![3, 2]);
        // まだ聞いていない組は、分からないまま（長さ差の小さい順）
        assert_eq!(groups_of(&d, &Sims::new(), true, false, "y")[0].cands[0].sim, None);
    }
}
