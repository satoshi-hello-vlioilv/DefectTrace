//! ピッチ候補（中央の見方「ピッチ候補」）。版 4.14 の app.js の pitch detection の部。
//!
//! 同一面・同一幅位置で等間隔に並ぶ欠陥（ロールの傷の転写など。/api/pitch）を、候補ごとに 1 行で並べる: 見出し（ピッチ・個数・幅・長さ・
//! ばらつき・推定ロール径）と、欠陥の縮小画像を間隔つきで横に並べた帯。条件を変えたら読み直す（250ms 待つ）。
//! ← → で候補の中の欠陥、↑ ↓ で候補を送り、Enter・ダブルクリックでその画像を拡大する。

use crate::api::{api, q};
use crate::model::{model, ModelEvent, Ph, View};
use crate::prefs::set_pref;
use crate::theme::{fs, mono_font, pal, u};
use crate::views::alike::{self, Band};
use crate::views::map::data::col;
use crate::views::map::parts::{
    self, face_tag, fld, fmt2, input_el, input_text, mark_span, num_input, pbar, psum, remembered, sgn, thumb_box,
};
use crate::views::pairs::Defect;
use crate::views::{views, Scene};
use crate::widgets::{btn, check_label, empty, measure, tip};
use dt_core::text::{num_text, text_of};
use gpui::prelude::*;
use gpui::{
    div, rgb, AnyElement, App, AppContext, Context, Div, Entity, FocusHandle, FontWeight, ScrollHandle, SharedString, Task, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::slider::{SliderEvent, SliderState};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

/// 選んだ候補の欠陥の番号の列と、その中で選んだ欠陥。
pub type SelChain = (Vec<i64>, Option<i64>);

/// ピッチ候補 1 つ（同じ面で等間隔に並ぶ欠陥の列）。
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub side: String,
    pub pitch: f64,
    pub n: usize,
    /// 隣どうしの間隔（m）と、その間にピッチがいくつ入るか（欠けがあれば 2 以上）
    pub intervals: Vec<f64>,
    pub gaps: Vec<u32>,
    pub dev: f64,
    pub x: f64,
    pub xr: f64,
    pub y0: f64,
    pub y1: f64,
    pub dia: f64,
    pub members: Vec<Defect>,
}

/// 面の番号 side が裏面か（中身の place::defects と同じ見分け方）。
fn is_back(side: &str, cx: &App) -> bool {
    parts::side_name(side, cx).contains('裏')
}

/// /api/pitch の答え。
#[derive(Clone, Debug, Default)]
pub struct PitchData {
    pub ok: bool,
    pub msg: String,
    pub chains: Vec<Chain>,
    /// 条件（答えが使った値）
    pub cond: Value,
    pub fin: bool,
}

impl PitchData {
    pub fn parse(d: &Value) -> PitchData {
        let empty = vec![];
        let f = |v: &Value| v.as_f64().unwrap_or(0.0);
        PitchData {
            ok: d["ok"] == true,
            msg: text_of(&d["msg"]),
            chains: d["chains"]
                .as_array()
                .unwrap_or(&empty)
                .iter()
                .map(|c| Chain {
                    side: crate::model::key_of(&c["side"]),
                    pitch: f(&c["pitch"]),
                    n: c["n"].as_u64().unwrap_or(0) as usize,
                    intervals: c["intervals"].as_array().unwrap_or(&empty).iter().map(f).collect(),
                    gaps: c["gaps"].as_array().unwrap_or(&empty).iter().map(|g| g.as_u64().unwrap_or(1) as u32).collect(),
                    dev: f(&c["dev"]),
                    x: f(&c["x"]),
                    xr: f(&c["xr"]),
                    y0: f(&c["y0"]),
                    y1: f(&c["y1"]),
                    dia: f(&c["dia"]),
                    members: c["members"].as_array().unwrap_or(&empty).iter().map(Defect::parse).collect(),
                })
                .collect(),
            cond: d["cond"].clone(),
            fin: d["final"] == true,
        }
    }
}

/// 径の近いロール（/api/calc/rolls の答え）。
#[derive(Clone, Debug, PartialEq)]
struct Roll {
    equipment: String,
    /// 検査した設備のロール
    here: bool,
    name: String,
    location: String,
    max: f64,
    min: f64,
    /// 推定径との差（mm。範囲の中なら 0）
    off: f64,
}

impl Roll {
    /// 推定径が登録の径の範囲に入るか、どれだけ外か。
    fn gap(&self) -> String {
        if self.off > 0.0 {
            format!("範囲から {:.0} mm 外", self.off.max(1.0))
        } else {
            "✓ 範囲の中".into()
        }
    }
    fn parse(v: &Value) -> Roll {
        let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
        let t = |k: &str| text_of(&v[k]);
        Roll {
            equipment: t("equipment"),
            here: v["here"] == true,
            name: t("name"),
            location: t("location"),
            max: f("max"),
            // 使い始めの径だけの登録は、その径 1 つ
            min: if f("min") > 0.0 { f("min") } else { f("max") },
            off: f("off"),
        }
    }
}

/// 候補の行に初めから並べるロールの数
const ROLLS: usize = 3;

/// 並び（個数の多い順・長さ方向順・ピッチ順・ばらつきの小さい順）。
pub const SORTS: [(&str, &str); 5] =
    [("n", "個数の多い順"), ("sim", "一致率の高い順"), ("y", "長さ方向順"), ("p", "ピッチ順"), ("dev", "ばらつきの小さい順")];
/// 欠け許容（途中の欠陥が検出されていない間隔を、連続とみなす回数）。
const SKIPS: [(&str, &str); 4] = [("0", "なし"), ("1", "1"), ("2", "2"), ("3", "3")];

/// 列の画像の一致率（％。None: 比べられない）: 列全体と、欠陥ごとの仲間との近さ（低い物は、たまたま混じった別の欠陥かもしれない）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChainSim {
    pub total: Option<u8>,
    pub members: Vec<Option<u8>>,
}

impl ChainSim {
    fn parse(v: &Value) -> ChainSim {
        let n = |v: &Value| v.as_u64().map(|x| x.min(100) as u8);
        ChainSim { total: n(&v["total"]), members: v["members"].as_array().into_iter().flatten().map(n).collect() }
    }
}

/// 出す候補（chains の位置）の並び（版 4.14 の pitchRows）。
pub fn rows_of(d: &PitchData, sims: &[ChainSim], img_only: bool, sort: &str) -> Vec<usize> {
    if !d.ok {
        return vec![];
    }
    let mut rows: Vec<usize> = (0..d.chains.len()).filter(|&i| !img_only || d.chains[i].members.iter().all(|m| m.img.is_some())).collect();
    let c = |i: &usize| &d.chains[*i];
    let rate = |i: &usize| sims.get(*i).and_then(|s| s.total);
    match sort {
        "sim" => rows.sort_by(|a, b| rate(b).cmp(&rate(a)).then(c(a).y0.total_cmp(&c(b).y0))),
        "y" => rows.sort_by(|a, b| c(a).y0.total_cmp(&c(b).y0)),
        "p" => rows.sort_by(|a, b| c(a).pitch.total_cmp(&c(b).pitch)),
        "dev" => rows.sort_by(|a, b| c(a).dev.total_cmp(&c(b).dev)),
        _ => rows.sort_by(|a, b| c(b).n.cmp(&c(a).n).then(c(a).y0.total_cmp(&c(b).y0))),
    }
    rows
}

/// ピッチ候補（中央）。
pub struct PitchView {
    data: Option<Arc<PitchData>>,
    /// 候補ごとの画像の一致率（data.chains と同じ順。まだなら空）
    sims: Vec<ChainSim>,
    sims_task: Option<Task<()>>,
    /// 一致率を聞けなかった（次に読み直すときに聞き直す）
    sims_err: bool,
    /// 候補ごとの、径の近いロール（data.chains と同じ順。まだなら空）と、径の許容（%）
    rolls: Vec<Vec<Roll>>,
    roll_tol: f64,
    rolls_task: Option<Task<()>>,
    /// 径の近いロールを全部出している候補
    more: Option<usize>,
    /// 一覧の欄の幅（測った値。鎖を縮めて 1 段に収めるかを決める）
    list_w: std::rc::Rc<std::cell::Cell<f32>>,
    err: Option<String>,
    tol: Entity<InputState>,
    tol_r: Entity<SliderState>,
    ytol: Entity<InputState>,
    n: Entity<InputState>,
    pmin: Entity<InputState>,
    pmax: Entity<InputState>,
    skip: &'static str,
    img_only: bool,
    sort: &'static str,
    /// 開いている選ぶ欄（"skip"・"sort"）
    menu: Option<&'static str>,
    rows: Vec<usize>,
    /// 選んだ候補（chains の位置）と、その中の欠陥の位置
    sel: Option<(usize, usize)>,
    /// 読めたら選ぶ候補（ロットの場所・裏面か・幅位置・間隔。気づきから開いたとき）
    want: Option<(String, bool, f64, f64)>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    reload: Option<Task<()>>,
    task: Option<Task<()>>,
}

impl PitchView {
    /// 見方の切り替え・タブの横に出す数（まだ無ければ None）。
    pub fn count(&self) -> Option<usize> {
        self.data.as_ref().filter(|d| d.ok).map(|d| d.chains.len())
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tol0 = remembered("ptTol", "5", cx);
        let tol = num_input(&tol0, "", window, cx);
        let tol_r = cx.new(|_| SliderState::new().min(0.0).max(30.0).step(0.5).default_value(tol0.parse::<f32>().unwrap_or(5.0)));
        let ytol = num_input(&remembered("ptYtol", "0.03", cx), "", window, cx);
        let n = num_input(&remembered("ptN", "3", cx), "", window, cx);
        let pmin = num_input(&remembered("ptPmin", "0.1", cx), "", window, cx);
        let pmax = num_input(&remembered("ptPmax", "", cx), "上限なし", window, cx);
        let skip = SKIPS.iter().map(|s| s.0).find(|k| *k == remembered("ptSkip", "0", cx)).unwrap_or("0");
        let sort = SORTS.iter().map(|s| s.0).find(|k| *k == remembered("ptSort", "n", cx)).unwrap_or("n");
        for (e, key) in [(&tol, "ptTol"), (&ytol, "ptYtol"), (&n, "ptN"), (&pmin, "ptPmin"), (&pmax, "ptPmax")] {
            cx.subscribe_in(e, window, move |me, e, ev: &InputEvent, window, cx| {
                if let InputEvent::Change = ev {
                    let t = input_text(e, cx);
                    set_pref(cx, key, &t);
                    if key == "ptTol" {
                        if let Ok(v) = t.parse::<f32>() {
                            me.tol_r.update(cx, |s, cx| s.set_value(v, window, cx));
                        }
                    }
                    me.reload(cx);
                }
            })
            .detach();
        }
        cx.subscribe_in(&tol_r, window, |me, _, ev: &SliderEvent, window, cx| {
            if let SliderEvent::Change(v) = ev {
                let t = num_text(v.start() as f64);
                me.tol.update(cx, |i, cx| i.set_value(t.clone(), window, cx));
                set_pref(cx, "ptTol", &t);
                me.reload(cx);
            }
        })
        .detach();
        let m = model(cx);
        cx.subscribe_in(&m, window, |me, _, e: &ModelEvent, window, cx| match e {
            ModelEvent::LotOpened => {
                me.data = None;
                me.err = None;
                me.rows.clear();
                me.sel = None;
                me.task = None;
                me.reload = None;
                cx.notify();
            }
            ModelEvent::LinkReady | ModelEvent::OnceChanged => me.load(cx),
            ModelEvent::ViewChanged => {
                if model(cx).read(cx).view == View::Pitch {
                    window.focus(&me.focus, cx);
                }
                cx.notify();
            }
            _ => {}
        })
        .detach();
        PitchView {
            data: None,
            sims: vec![],
            sims_task: None,
            sims_err: false,
            rolls: vec![],
            roll_tol: 0.0,
            rolls_task: None,
            more: None,
            err: None,
            tol,
            tol_r,
            ytol,
            n,
            pmin,
            pmax,
            skip,
            img_only: remembered("ptImgOnly", "0", cx) == "1",
            sort,
            menu: None,
            rows: vec![],
            sel: None,
            want: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            reload: None,
            list_w: Default::default(),
            task: None,
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update(cx, |me, cx| me.load(cx));
        }));
    }

    /// 探す条件（問い合わせの字。1 枚まとめも同じ条件で数える）。
    pub fn conditions(&self, cx: &App) -> String {
        let v = |e: &Entity<InputState>| input_text(e, cx);
        q(&[
            ("tol", &v(&self.tol)),
            ("ytol", &v(&self.ytol)),
            ("n", &v(&self.n)),
            ("pmin", &v(&self.pmin)),
            ("pmax", &v(&self.pmax)),
            ("skip", self.skip),
            crate::views::pairs::once_arg(cx),
        ])
    }

    /// /api/pitch を読む。
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let (Some(lot), g, gen) = (m.lot.clone(), m.group.clone().unwrap_or_else(|| "img".into()), m.gen) else { return };
        let query = format!("{}&{}", q(&[("lot", &lot.path), ("g", &g)]), self.conditions(cx));
        if self.data.is_none() {
            model(cx).update(cx, |m, cx| m.set_phase("pitch", Ph::Run, gen, cx));
        }
        let t = api(cx).get(cx, "/api/pitch", query);
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let mm = model(cx);
                if mm.read(cx).gen != gen {
                    return;
                }
                match r {
                    Ok(d) => {
                        me.data = Some(Arc::new(PitchData::parse(&d)));
                        me.err = None;
                        me.load_rolls(cx);
                        me.load_sims(cx);
                        me.sel = None;
                        me.rebuild(cx);
                        me.pick_wanted(cx);
                        mm.update(cx, |m, cx| m.set_phase("pitch", Ph::Done, gen, cx));
                    }
                    Err(e) => {
                        me.err = Some(e);
                        mm.update(cx, |m, cx| m.set_phase("pitch", Ph::Error, gen, cx));
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 候補の推定径に合うロールを引く（径の許容は転写・ピッチ計算の設定と同じ）。
    fn load_rolls(&mut self, cx: &mut Context<Self>) {
        (self.rolls, self.more) = (vec![], None);
        let Some(d) = self.data.clone().filter(|d| !d.chains.is_empty()) else { return };
        let eq = model(cx).read(cx).lot.as_ref().map(|l| l.eq.clone()).unwrap_or_default();
        let body = serde_json::json!({"dias": d.chains.iter().map(|c| c.dia).collect::<Vec<_>>(), "eq": eq});
        let t = api(cx).send(cx, "POST", "/api/calc/rolls", body);
        self.rolls_task = Some(cx.spawn(async move |this, cx| {
            let Ok(v) = t.await else { return };
            let _ = this.update(cx, |me, cx| {
                me.roll_tol = v["tol"].as_f64().unwrap_or(0.0);
                let list = |v: &Value| v.as_array().into_iter().flatten().map(Roll::parse).collect();
                me.rolls = v["rolls"].as_array().into_iter().flatten().map(list).collect();
                cx.notify();
            });
        }));
    }

    /// 候補ごとの画像の一致率を聞く。
    fn load_sims(&mut self, cx: &mut Context<Self>) {
        (self.sims, self.sims_task, self.sims_err) = (vec![], None, false);
        let m = model(cx).read(cx);
        let (Some(d), Some(lot), g) = (self.data.clone(), m.lot.clone(), m.group.clone().unwrap_or_else(|| "img".into())) else { return };
        if d.chains.is_empty() {
            return;
        }
        let chains: Vec<Vec<i64>> = d.chains.iter().map(|c| c.members.iter().map(|m| m.i).collect()).collect();
        let t = api(cx).send_long(cx, "POST", "/api/likeness", serde_json::json!({"lot": lot.path, "g": g, "chains": chains}));
        self.sims_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                (me.sims_task, me.sims_err) = (None, r.is_err());
                let v = r.unwrap_or_default();
                me.sims = v["chains"].as_array().into_iter().flatten().map(ChainSim::parse).collect();
                me.rebuild(cx);
            });
        }));
    }

    /// 径の近いロール: 検査した設備の物を先に、初めは少しだけ（「ほか n」で全部）。
    fn roll_line(&self, ci: usize, cx: &mut Context<Self>) -> Option<Div> {
        let rs = self.rolls.get(ci)?;
        let all = self.more == Some(ci);
        let rest = rs.len().saturating_sub(ROLLS);
        let line =
            div().flex().flex_wrap().items_center().gap_x(u(6.)).gap_y(u(4.)).mb(u(6.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB));
        let label = div()
            .id(("ptr-lab", ci))
            .mr(u(4.))
            .tooltip(tip("推定ロール径（ピッチ ÷ π）が、登録した径の範囲（前後の許容つき）に入るロール。板厚の変化は見ていないので、上流の工程ほど実際のピッチとずれます。確かめるには「ロールを探す」へ"))
            .child(format!("径の近いロール（±{}%）", num_text(self.roll_tol)));
        if rs.is_empty() {
            return Some(line.child(label).child("登録の中にありません"));
        }
        let more = (rest > 0).then(|| {
            crate::widgets::btn_link(("ptr-more", ci), if all { "減らす".to_string() } else { format!("ほか {rest}") }).on_click(
                cx.listener(move |me, _, _, cx| {
                    cx.stop_propagation();
                    me.more = if me.more == Some(ci) { None } else { Some(ci) };
                    cx.notify();
                }),
            )
        });
        // 表で（1 行に 1 本。差を縦に見比べる）
        let cell = |w: f32| div().w(u(w)).flex_none().whitespace_nowrap();
        let head = div()
            .flex()
            .gap(u(10.))
            .child(cell(190.).child(label))
            .child(cell(110.).child("径 mm"))
            .child(cell(130.).child("推定径との差"));
        let rows = rs.iter().take(if all { rs.len() } else { ROLLS }).map(|r| {
            let size = if r.min < r.max { format!("φ{:.0}〜{:.0}", r.min, r.max) } else { format!("φ{:.0}", r.max) };
            div()
                .flex()
                .gap(u(10.))
                .border_t_1()
                .border_color(rgb(pal::LINE))
                .text_color(rgb(pal::TXT))
                .when(r.here, |d| d.font_weight(FontWeight::BOLD))
                .child(cell(190.).overflow_hidden().text_ellipsis().child(format!("{} {}", r.equipment, r.name)))
                .child(cell(110.).font_family(mono_font()).child(size))
                .child(cell(130.).when(r.off <= 0.0, |d| d.text_color(rgb(pal::OK)).font_weight(FontWeight::BOLD)).child(r.gap()))
        });
        Some(line.child(div().flex().flex_col().child(head).children(rows).children(more)))
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.rows = self.data.as_ref().map(|d| rows_of(d, &self.sims, self.img_only, self.sort)).unwrap_or_default();
        crate::views::map::redraw(cx);
        cx.notify();
    }

    /// MAP に描く線: (候補ごとの欠陥の番号の列, 選んだ候補の列と選んだ欠陥)。
    pub fn map_lines(&self) -> (Vec<Vec<i64>>, Option<SelChain>) {
        let Some(d) = &self.data else { return (vec![], None) };
        let ids = |c: &Chain| c.members.iter().map(|m| m.i).collect::<Vec<_>>();
        let all = d.chains.iter().map(ids).collect();
        let sel = self.sel.and_then(|(ci, k)| d.chains.get(ci).map(|c| (ids(c), c.members.get(k).map(|m| m.i))));
        (all, sel)
    }

    /// ロット lot の、面（back: 裏）・幅位置 x・間隔 pitch の候補を選ぶ（気づきから。まだ読めていなければ、読めたときに）。
    pub fn show_chain(&mut self, lot: String, back: bool, x: f64, pitch: f64, cx: &mut Context<Self>) {
        self.want = Some((lot, back, x, pitch));
        // 開いたばかりのロットでは、手元の候補はまだ前のロットの物
        if model(cx).read(cx).phase.pitch == Ph::Done {
            self.pick_wanted(cx);
        }
    }

    fn pick_wanted(&mut self, cx: &mut Context<Self>) {
        let Some((lot, back, x, pitch)) = self.want.take() else { return };
        let Some(d) = self.data.clone().filter(|_| model(cx).read(cx).lot.as_ref().is_some_and(|l| l.path == lot)) else { return };
        // 候補の面は検査計の番号のまま（設備ごとに違う）なので、表か裏かは名前で見る
        let near = |c: &Chain| is_back(&c.side, cx) == back && (c.x - x).abs() <= 10.0 && (c.pitch - pitch).abs() <= 0.02;
        match d.chains.iter().position(near).filter(|ci| self.rows.contains(ci)) {
            Some(ci) => self.select(ci, 0, cx),
            None => model(cx).update(cx, |m, cx| {
                m.set_status(
                    format!("いまのピッチの条件では、幅位置 {x:.0}mm・間隔 {pitch:.3}m の列は出ません（条件は上の欄で変えられます）"),
                    true,
                    cx,
                )
            }),
        }
    }

    /// 撮影: 初めの候補の（裏面か・幅位置・間隔・個数）。
    pub fn first_chain(&self, cx: &App) -> Option<(bool, f64, f64, usize)> {
        let d = self.data.as_ref()?;
        let c = d.chains.get(*self.rows.first()?)?;
        Some((is_back(&c.side, cx), c.x, c.pitch, c.n))
    }

    /// 候補 ci の k 番目の欠陥を選ぶ（その画像の画像情報・MAP の枠）。
    pub fn select(&mut self, ci: usize, k: usize, cx: &mut Context<Self>) {
        let Some(c) = self.data.as_ref().and_then(|d| d.chains.get(ci)).cloned() else { return };
        let k = k.min(c.members.len().saturating_sub(1));
        self.sel = Some((ci, k));
        if let Some(r) = self.rows.iter().position(|&x| x == ci) {
            self.scroll.scroll_to_item(r);
        }
        if let Some(key) = &c.members[k].img {
            let m = model(cx);
            let i = m.read(cx).items.iter().position(|it| &it.mkey() == key);
            if let Some(i) = i {
                m.update(cx, |m, cx| m.select(i, cx));
            }
        }
        crate::views::map::redraw(cx);
        cx.notify();
    }

    /// 選べる候補が無いか
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// 送る（dr: 候補を上下・dc: 候補の中の欠陥を左右）。
    pub fn step(&mut self, dr: isize, dc: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let cur = self.sel.and_then(|(ci, k)| self.rows.iter().position(|&x| x == ci).map(|r| (r, k)));
        let (r, k) = match cur {
            None => (0, 0),
            Some((r, _)) if dr != 0 => ((r as isize + dr).clamp(0, self.rows.len() as isize - 1) as usize, 0),
            Some((r, k)) => (r, (k as isize + dc).max(0) as usize),
        };
        self.select(self.rows[r], k, cx);
    }

    /// 選んだ欠陥の画像を拡大する。
    pub fn open_member(&mut self, cx: &mut Context<Self>) {
        let Some((ci, k)) = self.sel else { return };
        let Some(key) = self.data.as_ref().and_then(|d| d.chains.get(ci)?.members.get(k)?.img.clone()) else { return };
        let m = model(cx);
        let i = m.read(cx).items.iter().position(|it| it.mkey() == key);
        if let Some(i) = i {
            m.update(cx, |m, cx| m.select(i, cx));
            views(cx).viewer.update(cx, |v, cx| {
                v.open = true;
                cx.notify();
            });
        }
    }

    /// MAP で押した欠陥を含む候補を選ぶ。
    pub fn pick_defect(&mut self, i: i64, cx: &mut Context<Self>) {
        let i = model(cx).read(cx).once.lead(i);
        let hit = self
            .data
            .as_ref()
            .and_then(|d| d.chains.iter().enumerate().find_map(|(ci, c)| c.members.iter().position(|m| m.i == i).map(|k| (ci, k))));
        if let Some((ci, k)) = hit {
            self.select(ci, k, cx);
        }
    }

    fn csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone().filter(|_| !self.rows.is_empty()) else {
            model(cx).update(cx, |m, cx| m.set_status("出力するピッチ候補がありません", true, cx));
            return;
        };
        let mut out: Vec<Vec<String>> = vec![[
            "候補No",
            "面",
            "ピッチ(m)",
            "個数",
            "ばらつき最大(m)",
            "平均幅方向OS(mm)",
            "推定ロール径(mm)",
            "順",
            "欠陥No",
            "分類",
            "幅方向OS(mm)",
            "長さ方向(m)",
            "面積(mm2)",
            "前との間隔(m)",
            "仲間との一致率(%)",
            "列の一致率(%)",
            "画像",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()];
        let n = |v: Option<f64>| v.map(num_text).unwrap_or_default();
        for (ri, &ci) in self.rows.iter().enumerate() {
            let c = &d.chains[ci];
            for (k, m) in c.members.iter().enumerate() {
                let sim = |f: &dyn Fn(&ChainSim) -> Option<u8>| self.sims.get(ci).and_then(f).map(|v| v.to_string()).unwrap_or_default();
                out.push(vec![
                    (ri + 1).to_string(),
                    parts::side_name(&c.side, cx),
                    num_text(c.pitch),
                    c.n.to_string(),
                    num_text(c.dev),
                    num_text(c.x),
                    num_text(c.dia),
                    (k + 1).to_string(),
                    m.no.clone(),
                    m.kname.clone(),
                    n(m.x),
                    num_text(m.y),
                    n(m.a),
                    if k > 0 { c.intervals.get(k - 1).map(|v| num_text(*v)).unwrap_or_default() } else { String::new() },
                    sim(&|s| s.members.get(k).copied().flatten()),
                    sim(&|s| s.total),
                    m.img.clone().unwrap_or_default(),
                ]);
            }
        }
        let lot = model(cx).read(cx).lot.clone();
        let name = format!(
            "ピッチ候補_{}_{}.csv",
            lot.as_ref().map(|l| l.eq.as_str()).unwrap_or(""),
            lot.as_ref().map(|l| l.name.as_str()).unwrap_or("")
        );
        crate::save::save_file(&name, dt_core::text::csv(&out), window, cx);
    }

    // ------------------------------------------------------------ 描く

    /// 選ぶ欄（欠け許容・並び）。
    fn pick(&self, id: &'static str, w: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let (items, cur): (&'static [(&str, &str)], &str) = if id == "skip" { (&SKIPS, self.skip) } else { (&SORTS, self.sort) };
        let (e1, e2, e3) = (cx.entity(), cx.entity(), cx.entity());
        parts::pick_field(
            window,
            if id == "skip" { "ptSkip" } else { "ptSort" },
            items,
            cur,
            w,
            self.menu == Some(id),
            move |_, cx| {
                e1.update(cx, |me, cx| {
                    me.menu = if me.menu == Some(id) { None } else { Some(id) };
                    cx.notify();
                })
            },
            move |v, _, cx| {
                e2.update(cx, |me, cx| {
                    me.menu = None;
                    if id == "skip" {
                        me.skip = v;
                        set_pref(cx, "ptSkip", v);
                        me.reload(cx);
                    } else {
                        me.sort = v;
                        set_pref(cx, "ptSort", v);
                        me.rebuild(cx);
                    }
                    cx.notify();
                })
            },
            move |_, cx| {
                e3.update(cx, |me, cx| {
                    me.menu = None;
                    cx.notify();
                })
            },
        )
    }

    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (m1, m2) = (cx.entity(), cx.entity());
        pbar()
            .child(
                fld()
                    .id("f-ptTol")
                    .tooltip(tip("同一面で幅方向位置(OS～)の許容範囲（候補列の平均位置から）"))
                    .child("幅差 ±")
                    .child(input_el(&self.tol, 64.))
                    .child("mm")
                    .child(div().w(u(90.)).child(super::map::parts::slider(&self.tol_r))),
            )
            .child(
                fld()
                    .id("f-ptYtol")
                    .tooltip(tip("各間隔とピッチの差の許容範囲"))
                    .child("ピッチ差 ±")
                    .child(input_el(&self.ytol, 64.))
                    .child("m"),
            )
            .child(
                fld()
                    .id("f-ptN")
                    .tooltip(tip("連続するピッチ（間隔）の数の下限。3 = 欠陥4個以上"))
                    .child("最小ピッチ数")
                    .child(input_el(&self.n, 64.)),
            )
            .child(
                fld()
                    .id("f-ptP")
                    .tooltip(tip("同じ欠陥の重複検出を除くための下限"))
                    .child("ピッチ範囲")
                    .child(input_el(&self.pmin, 64.))
                    .child("〜")
                    .child(input_el(&self.pmax, 64.))
                    .child("m"),
            )
            .child(
                fld()
                    .id("f-ptSkip")
                    .tooltip(tip("途中の欠陥が検出されていない（ピッチの2倍・3倍の間隔）場合も連続とみなす回数"))
                    .child("欠け許容")
                    .child(self.pick("skip", 72., window, cx)),
            )
            .child(fld().child(check_label("ptImgOnly", self.img_only, "全て画像ありのみ").on_click(move |_, _, cx| {
                m1.update(cx, |me, cx| {
                    me.img_only = !me.img_only;
                    set_pref(cx, "ptImgOnly", if me.img_only { "1" } else { "0" });
                    me.rebuild(cx);
                })
            })))
            .child(fld().child("並び").child(self.pick("sort", 170., window, cx)))
            .child(div().flex_1())
            .child(
                btn("ptCsv", "CSV")
                    .tooltip(tip("表示中のピッチ候補をCSVで保存"))
                    .on_click(move |_, w, cx| m2.update(cx, |me, cx| me.csv(w, cx))),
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
        let mut by: Vec<(String, usize)> = vec![];
        for &r in &self.rows {
            let s = &d.chains[r].side;
            match by.iter_mut().find(|x| &x.0 == s) {
                Some(x) => x.1 += 1,
                None => by.push((s.clone(), 1)),
            }
        }
        let nk = |k: &str| k.parse::<f64>().unwrap_or(f64::MAX);
        by.sort_by(|a, b| nk(&a.0).total_cmp(&nk(&b.0)));
        let sides = if by.is_empty() {
            "—".to_string()
        } else {
            by.iter().map(|(s, n)| format!("{} {n}", parts::side_name(s, cx))).collect::<Vec<_>>().join("・")
        };
        // 条件は上の欄に出ているので繰り返さない。欄から読み取りにくい「何個並べば候補か」だけを言う
        let n = d.cond["n"].as_u64().unwrap_or(0);
        let cond = format!("件（{sides}） ／ 同じ面に {} 個以上並ぶ物{}", n + 1, if d.fin { "" } else { "（画像展開中）" });
        Some(psum(vec![("ピッチ候補 ".into(), false), (self.rows.len().to_string(), true), (cond, false)]))
    }

    fn list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.data.clone() else {
            return empty(if self.err.is_some() { "" } else { "ロットを選択してください" }).into_any_element();
        };
        if !d.ok {
            return empty(d.msg.clone()).into_any_element();
        }
        if self.rows.is_empty() {
            return empty("条件に合うピッチ候補はありません。幅差・ピッチ差の許容を広げるか、最小ピッチ数を減らすと候補が増えます。")
                .into_any_element();
        }
        let who = cx.entity_id();
        let me = cx.entity();
        let mut out: Vec<AnyElement> = vec![];
        for &ci in &self.rows {
            let c = &d.chains[ci];
            let sims = self.sims.get(ci);
            // 位置は合うのに、仲間と見た目が違う物（列がまるごと似ていないときは、仲間が無いので 1 つずつは疑わない）
            let mates = sims.filter(|s| s.total.is_some_and(|t| Band::of(t) != Band::Far));
            let odd_of = |k: usize| mates.and_then(|s| s.members.get(k).copied().flatten()).filter(|t| Band::of(*t) == Band::Far);
            let odd_n = (0..c.members.len()).filter(|k| odd_of(*k).is_some()).count();
            let gsel = self.sel.is_some_and(|s| s.0 == ci);
            // 鎖が欄に入りきらないときは、欠陥のカードと間隔を縮めて 1 段に収める（それでも入らなければ次の段へ折り返す）
            let small = Strip::fit(c.members.len(), self.list_w.get());
            let mut strip: Vec<AnyElement> = vec![];
            for (k, m) in c.members.iter().enumerate() {
                let on = self.sel == Some((ci, k));
                let near = sims.and_then(|s| s.members.get(k).copied().flatten());
                let odd = odd_of(k).is_some();
                let me2 = me.clone();
                strip.push(
                    div()
                        .id(SharedString::from(format!("ptm-{ci}-{k}")))
                        .flex()
                        .flex_col()
                        .flex_none()
                        .items_center()
                        .w(u(small.card))
                        .p(u(3.))
                        .border_2()
                        .border_color(if on {
                            rgb(col::PAIR).into()
                        } else if odd {
                            rgb(pal::AMBER).into()
                        } else {
                            gpui::transparent_black()
                        })
                        .when(odd && !on, |d| d.border_dashed())
                        .rounded(u(4.))
                        .bg(rgb(pal::CARD))
                        .tooltip(tip(format!("No.{} {}  幅 {}mm  長さ {:.3}m", m.no, m.kname, fmt2(m.x), m.y)))
                        .on_click(move |e, w, cx| {
                            cx.stop_propagation();
                            let dbl = e.click_count() >= 2;
                            me2.update(cx, |me, cx| {
                                w.focus(&me.focus, cx);
                                me.select(ci, k, cx);
                                if dbl {
                                    me.open_member(cx);
                                }
                            });
                        })
                        .child(thumb_box(m.img.as_deref(), small.card - 8., small.card - 8., false, who, cx))
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .gap(u(4.))
                                .font_family(mono_font())
                                .text_size(u(fs::XS))
                                .line_height(u(14.))
                                .child(format!("No.{}", m.no))
                                .child(mark_span(&m.kmark, &m.kcolor)),
                        )
                        .child(
                            div()
                                .font_family(mono_font())
                                .text_size(u(fs::XS))
                                .line_height(u(14.))
                                .text_color(rgb(super::map::data::col::SUB_ON))
                                .whitespace_nowrap()
                                .child(format!("{:.2} m", m.y)),
                        )
                        .child(
                            div()
                                .font_family(mono_font())
                                .text_size(u(fs::XS))
                                .line_height(u(14.))
                                .text_color(rgb(super::map::data::col::SUB_ON))
                                .whitespace_nowrap()
                                .child(format!("{} mm", fmt2(m.x))),
                        )
                        .children((m.shots > 1).then(|| {
                            div()
                                .text_size(u(fs::XS))
                                .line_height(u(15.))
                                .text_color(rgb(super::map::data::col::SUB_ON))
                                .child(format!("⧉ {}枚", m.shots))
                        }))
                        .children(near.map(|t| {
                            div()
                                .text_size(u(fs::XS))
                                .line_height(u(15.))
                                .font_weight(FontWeight::BOLD)
                                .whitespace_nowrap()
                                .text_color(rgb(match Band::of(t) {
                                    _ if odd => pal::WARN_INK,
                                    Band::Far => col::SUB_ON,
                                    b => b.ink(),
                                }))
                                .child(if odd { format!("⚠ 別物？ {t}%") } else { format!("一致 {t}%") })
                        }))
                        .into_any_element(),
                );
                if k < c.intervals.len() {
                    let gap = c.gaps.get(k).copied().unwrap_or(1);
                    let diff = c.intervals[k] - c.pitch * gap as f64;
                    let dv = (diff.abs() / c.dev.max(1e-6) * 100.0).min(100.0) as f32;
                    strip.push(
                        div()
                            .id(SharedString::from(format!("ptgap-{ci}-{k}")))
                            .flex()
                            .flex_col()
                            .flex_none()
                            .items_center()
                            .w(u(small.gap))
                            .px(u(if small.gap < 78. { 2. } else { 4. }))
                            .font_family(mono_font())
                            .text_size(u(fs::XS))
                            .text_color(rgb(pal::SUB))
                            .tooltip(tip(format!("ピッチとの差 {} m", sgn(diff, 3))))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .justify_center()
                                    .whitespace_nowrap()
                                    .pb(u(2.))
                                    .border_b_2()
                                    .border_color(rgb(col::PITCH_GAP))
                                    .child(format!(
                                        "{}{:.3} m ▸",
                                        if gap > 1 { format!("×{gap} ") } else { String::new() },
                                        c.intervals[k]
                                    )),
                            )
                            .child(
                                div().h(u(3.)).mt(u(3.)).w(u((small.gap - 8.) * dv / 100.)).rounded(u(2.)).bg(rgb(col::PAIR)).opacity(0.7),
                            )
                            .into_any_element(),
                    );
                }
            }
            let b = |t: String| div().text_color(rgb(pal::TXT)).font_family(mono_font()).font_weight(FontWeight::BOLD).child(t);
            let item = || div().flex().items_center().gap(u(3.)).whitespace_nowrap();
            let skipped = c.gaps.iter().any(|g| *g > 1);
            let me3 = me.clone();
            let pitch_m = c.pitch;
            // 転写・ピッチ計算へ（このピッチを発見ピッチ〈mm〉に入れ、どの工程のどのロールかを計算する）
            let to_calc = crate::widgets::btn_mini(SharedString::from(format!("ptCalc-{ci}")), "ロールを探す ▸ ピッチ計算")
                .tooltip(tip("このピッチを発見ピッチ（mm）として「転写・ピッチ計算」に入れ、工程ごとの候補ロールを出します"))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    let calc = views(cx).calc;
                    calc.update(cx, |c, cx| c.set_found_pitch(pitch_m * 1000.0, w, cx));
                    model(cx).update(cx, |m, cx| m.set_mode(crate::model::Mode::Calc, cx));
                });
            let head = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(u(16.))
                .gap_y(u(4.))
                .mb(u(6.))
                .text_size(u(fs::SM))
                .text_color(rgb(pal::SUB))
                .child(face_tag(&c.side, cx))
                .child(
                    item()
                        .text_size(u(fs::MD))
                        .child("ピッチ")
                        .child(b(format!("{:.3}", c.pitch)).text_size(u(fs::LG)).text_color(rgb(col::PITCH)))
                        .child("m"),
                )
                .when(self.sims_task.is_some(), |d| d.child(item().child("一致率を計算中…")))
                .when(self.sims_err, |d| d.child(item().child("一致率を出せませんでした")))
                .children(sims.and_then(|s| s.total).map(|t| {
                    item()
                        .id(SharedString::from(format!("ptSim-{ci}")))
                        .tooltip(tip(format!("列の欠陥どうしの近さの平均。{}", alike::ABOUT)))
                        .child("一致率")
                        .child(alike::rate(t, fs::LG))
                }))
                .children(Some(odd_n).filter(|n| *n > 0).map(|n| {
                    item()
                        .id(SharedString::from(format!("ptOdd-{ci}")))
                        .tooltip(tip("位置は並ぶが、ほかの欠陥と見た目が違う物の数（破線の枠）。たまたま混じった別の欠陥かもしれません"))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(pal::WARN_INK))
                        .child(format!("⚠ 別物？ {n} 個"))
                }))
                .child(item().child("個数").child(b(c.n.to_string())).child(format!(
                    "（{}ピッチ{}）",
                    c.n.saturating_sub(1),
                    if skipped { "・欠けあり" } else { "" }
                )))
                .child(item().child("幅方向OS～").child(b(fmt2(Some(c.x)))).child(format!("mm（幅 {}）", fmt2(Some(c.xr)))))
                .child(item().child(format!("長さ方向 {:.2} 〜 {:.2} m", c.y0, c.y1)))
                .child(item().child(format!("ピッチばらつき 最大 ±{:.3} m", c.dev)))
                .child(
                    item()
                        .id(SharedString::from(format!("dia-{ci}")))
                        .tooltip(tip("ピッチ ÷ π（ロール外周がピッチの場合の直径）"))
                        .child(format!("推定ロール径 φ{:.1} mm", c.dia)),
                )
                .child(to_calc);
            out.push(
                div()
                    .id(SharedString::from(format!("ptg-{ci}")))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .pl(u(13.))
                    .pr(u(8.))
                    .py(u(6.))
                    .bg(rgb(pal::PANE))
                    .border_1()
                    .border_color(if gsel { rgb(col::PITCH) } else { rgb(pal::LINE) })
                    .rounded(u(6.))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| {
                        me3.update(cx, |me, cx| {
                            w.focus(&me.focus, cx);
                            me.select(ci, 0, cx);
                        })
                    })
                    .relative()
                    .overflow_hidden()
                    // 左の線は面の色（枠の色は選んだときだけ紫）
                    .child(div().absolute().left_0().top_0().bottom_0().w(u(5.)).bg(parts::side_color(&c.side, cx)))
                    .child(head)
                    .children(self.roll_line(ci, cx))
                    .child({
                        // 入りきらない鎖は次の段へ折り返す（間隔と次の欠陥はひとまとまりで送る。横に送らせない）
                        let mut it = strip.into_iter();
                        let mut units: Vec<AnyElement> = it.next().into_iter().collect();
                        while let (Some(gap), Some(card)) = (it.next(), it.next()) {
                            units.push(div().flex().flex_none().items_center().child(gap).child(card).into_any_element());
                        }
                        div().flex().flex_wrap().items_center().gap_y(u(6.)).children(units)
                    })
                    .into_any_element(),
            );
        }
        div()
            .id("pitchList")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(u(8.))
            .p(u(8.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .relative()
            // 測る物は後ろに（送るときの番号〈scroll_to_item〉が、鎖の番号と合うように）
            .children(out)
            .child(measure(self.list_w.clone(), true, who))
            .into_any_element()
    }
}

/// 鎖のカードと間隔の幅（版 4.14 の .ptstrip: カード 88・間隔 78）。
#[derive(Clone, Copy)]
struct Strip {
    card: f32,
    gap: f32,
}

impl Strip {
    const FULL: Strip = Strip { card: 88., gap: 78. };
    const SMALL: Strip = Strip { card: 76., gap: 68. };
    /// 一覧の余白（左右 8）と候補の枠（左 13・右 8・枠 2）。
    const EDGE: f32 = 16. + 21. + 2.;

    fn need(self, n: usize) -> f32 {
        n as f32 * self.card + n.saturating_sub(1) as f32 * self.gap + Self::EDGE
    }

    /// n 個の鎖を幅 w の欄に置くときの大きさ（測る前〈0〉はそのまま）。
    fn fit(n: usize, w: f32) -> Strip {
        if w <= 0.0 || Self::FULL.need(n) <= w || Self::SMALL.need(n) > w {
            Self::FULL
        } else {
            Self::SMALL
        }
    }
}

impl Render for PitchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.bar(window, cx);
        let sum = self.summary(cx);
        let list = self.list(cx);
        div().id("pitchView").track_focus(&self.focus).flex().flex_col().size_full().min_h_0().child(bar).children(sum).child(list)
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene { name: "view-pitch", run: |_, cx| model(cx).update(cx, |m, cx| m.set_view(View::Pitch, cx)), settle_ms: 800 },
        Scene {
            name: "pitch-select",
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pitch, cx));
                views(cx).pitch.update(cx, |p, cx| {
                    p.step(0, 0, cx);
                    p.step(0, 1, cx);
                });
            },
            settle_ms: 800,
        },
        // 本物らしい画像のロット（画像の一致率）
        Scene {
            name: "match-pitch",
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Pitch, cx));
                views(cx).pitch.update(cx, |p, cx| p.step(0, 0, cx));
            },
            settle_ms: 1500,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chains_sort_and_filter_like_before() {
        let m = |i: i64, img: bool| json!({"i": i, "no": i, "side": 1, "x": 1.0, "y": i as f64, "a": 1, "img": if img { json!("a/b") } else { json!(null) }});
        let d = PitchData::parse(&json!({"ok": true, "cond": {"tol": 5, "n": 3, "pmax": null}, "chains": [
            {"side": 1, "pitch": 3.1, "n": 4, "dev": 0.01, "y0": 50.0, "intervals": [3.1, 3.1, 6.2], "gaps": [1, 1, 2], "members": [m(1, true), m(2, true), m(3, true), m(4, false)]},
            {"side": 2, "pitch": 1.0, "n": 5, "dev": 0.002, "y0": 10.0, "intervals": [], "gaps": [], "members": [m(5, true)]},
        ]}));
        assert_eq!(d.chains[0].gaps, vec![1, 1, 2]);
        assert_eq!(rows_of(&d, &[], false, "n"), vec![1, 0]);
        assert_eq!(rows_of(&d, &[], false, "y"), vec![1, 0]);
        assert_eq!(rows_of(&d, &[], false, "dev"), vec![1, 0]);
        assert_eq!(rows_of(&d, &[], false, "p"), vec![1, 0]);
        assert_eq!(rows_of(&d, &[], true, "n"), vec![1]);
        // 一致率の高い順（比べられない列は後ろ）
        let sim = |v: Value| ChainSim::parse(&v);
        let sims = [sim(json!({"total": 88, "members": [94, 61, null]})), sim(json!({"total": null, "members": []}))];
        assert_eq!(sims[0].members, vec![Some(94), Some(61), None]);
        assert_eq!(rows_of(&d, &sims, false, "sim"), vec![0, 1]);
    }
}
