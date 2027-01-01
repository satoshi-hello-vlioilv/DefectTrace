//! ロット表の見方「幅位置の推移」: 横に幅位置（板の中央から mm。左が OS・右が DS）・縦にロット（新しい順。表・木と同じ）、
//! 欠陥の多さを濃さで見せる。
//!
//! 「通った設備」を選んであれば、欠陥の位置を、検査したときから、その設備にかけたときの向きへ直して並べる（OS/DS と上下の面。決まりは
//! dt_core::pose）。設備のロールに原因があれば、作業順に並べて位置を直したときに、縦の筋がそろう。向きの分からないロットは、
//! 位置を出さずに、分からない理由を出す。
//!
//! 同じ幅位置に何ロットも続く欠陥（設備の側に原因があるときの出方）は縦の筋になる。筋は数でも拾い（dt_core::posmap）、
//! 図に番号の枠で示して、いつ始まり・いつ消えたかを一覧に言葉で並べる。升目に指を乗せると内訳、押すとそのロットを開く。

mod draw;
mod fake;

use self::draw::{Frame, Paint, Row, Sheet, Spotted, BADGE, RAMP, ROW_MAX, ROW_MIN, TITLE, TOP};
use super::work::Work;
use super::{LotRef, Scope};
use crate::api::api;
use crate::keys::{KeySpot, Spot};
use crate::model::{model, Lot, Mode};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::map::data::col;
use crate::views::map::draw::text;
use crate::widgets::{btn, dismiss, empty, float_below, hint, seg, seg_btn, select_box, select_field, select_opt, tip, vbar_auto};
use dt_core::pose::{Line, Pose, Why};
use dt_core::posmap::{self, Grid, Pick, Streak};
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, quad, rgb, size, AnyElement, App, BorderStyle, Bounds, ClickEvent, Context, Div, Entity, FontWeight,
    Hsla, MouseMoveEvent, Pixels, Point, ScrollHandle, SharedString, Subscription, Task, TextAlign, Window,
};
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

/// 1 度に読むロットの数（DETECT_INFO を読むので小さく。読めた分から描く）
const BATCH: usize = 20;
/// 升目の幅の選び（mm）
const STEPS: [(&str, f64); 3] = [("20", 20.0), ("50", 50.0), ("100", 100.0)];
const SIDES: [(&str, Option<i64>); 3] = [("all", None), ("0", Some(0)), ("1", Some(1))];
/// 一覧に出す筋の数
const STREAKS: usize = 12;

#[derive(Clone)]
struct PLot {
    path: String,
    name: String,
    no: String,
    /// 検査したときの位置（読めなければ None）
    v: Option<posmap::Lot>,
}

/// 行の位置を出せないわけ
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Blank {
    Unread,
    NoWidth,
    Pose(Why),
}

impl Blank {
    /// 行と、下の数に出す短い言葉
    fn short(&self) -> &'static str {
        match self {
            Blank::Pose(_) => "向き不明",
            _ => "位置なし",
        }
    }

    fn text(&self) -> String {
        match self {
            Blank::Unread => "欠陥データを読めません".into(),
            Blank::NoWidth => "検査幅が無いので、板の中央が分かりません".into(),
            Blank::Pose(w) => w.text(),
        }
    }
}

/// 続いた所 1 つ（面ごとに拾う）
#[derive(Clone)]
struct Found {
    /// 面（0 表〈上の面〉・1 裏〈下の面〉）
    side: i64,
    s: Streak,
    /// 位置をもう一方の向き（設備にかけたとき ⇔ 検査したとき）で見たときに、同じ所で続くロットの数（設備を選んでいなければ None）
    other: Option<usize>,
    /// 続いたロットのうち、仮の巻出しで向きを決めた数
    guess: usize,
}

pub struct PosView {
    scope: String,
    eq: String,
    gen: u64,
    work: Entity<Work>,
    work_ver: u64,
    /// 古い順（posmap の行の順）
    lots: Vec<PLot>,
    /// 読んだが、まだ数えていないロット（新しい順）
    more: Vec<PLot>,
    /// 行ごとの、検査したときからの向きの違い（設備を選んでいなければ、違い無し）か、分からないわけ
    poses: Vec<Result<Pose, Blank>>,
    /// 選んだ設備にかけたときの位置に直す（設備を選んでいるときだけ効く）
    turn: bool,
    /// 撮影の作り物を出している（範囲を替えるまで読まない）
    fake: bool,
    total: usize,
    err: Option<String>,
    asked: usize,
    /// 読んだときの、通った設備での絞り込みと並び
    sig: String,
    again: bool,
    side: Option<i64>,
    kind: Option<String>,
    step: f64,
    menu: bool,
    /// 図の面（1 枚か 2 枚）・行の名前と向き・続いた所（いま続いている物が先）
    sheets: Vec<Sheet>,
    rows: Vec<Row>,
    found: Vec<Found>,
    /// もう一方の向きで見たときに続く所の数
    rest: usize,
    /// 図のロットが、並べる設備から検査までに通った設備と、そのロットの数（並べる設備・検査した設備が先）
    used: Vec<(String, usize)>,
    /// 設備のかけ方の小窓を開いている
    ways: bool,
    kinds: Vec<(posmap::Kind, i64)>,
    /// 選んだ筋（図でその枠だけを濃く出す）
    sel: Option<usize>,
    hover: Option<(Spotted, Point<Pixels>)>,
    hit: Rc<RefCell<Frame>>,
    scroll: ScrollHandle,
    list: ScrollHandle,
    task: Option<Task<()>>,
    _sub: Subscription,
}

impl PosView {
    pub fn new(work: Entity<Work>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&work, |me: &mut Self, w, cx| {
            if me.work_ver != w.read(cx).ver {
                me.rebuild(cx);
                cx.notify();
            }
        });
        let step = pref::<String>(cx, "posStep").and_then(|k| STEPS.iter().find(|s| s.0 == k)).map_or(20.0, |s| s.1);
        PosView {
            scope: String::new(),
            eq: String::new(),
            gen: 0,
            work,
            work_ver: 0,
            lots: vec![],
            more: vec![],
            poses: vec![],
            turn: pref(cx, "posTurn").unwrap_or(true),
            fake: false,
            total: 0,
            err: None,
            asked: 0,
            sig: String::new(),
            again: false,
            side: None,
            kind: None,
            step,
            menu: false,
            sheets: vec![],
            rows: vec![],
            found: vec![],
            rest: 0,
            used: vec![],
            ways: false,
            kinds: vec![],
            sel: None,
            hover: None,
            hit: Rc::default(),
            scroll: ScrollHandle::new(),
            list: ScrollHandle::new(),
            task: None,
            _sub: sub,
        }
    }

    /// 読んだロットの数
    fn read(&self) -> usize {
        self.lots.len() + self.more.len()
    }

    /// 次に出すときに読み直す（表の「読み直す」）。
    pub(super) fn stale(&mut self) {
        self.asked = 0;
        self.again = true;
    }

    /// 表の範囲のロットを読む（同じ範囲を読んであれば何もしない）。
    /// lots … 新しい順（通った設備で絞っていれば、その作業の順）・sig … 絞り込みの印
    pub(super) fn show(&mut self, scope: &Scope, lots: &[LotRef], sig: &str, cx: &mut Context<Self>) {
        if self.fake && (self.scope.is_empty() || self.scope == scope.path) {
            self.scope = scope.path.clone();
            return;
        }
        self.fake = false;
        if self.scope == scope.path && self.asked == lots.len() && self.sig == sig && self.err.is_none() {
            return;
        }
        (self.scope, self.eq) = (scope.path.clone(), scope.eq.clone());
        self.asked = lots.len();
        self.sig = sig.into();
        self.gen += 1;
        let gen = self.gen;
        self.lots.clear();
        self.more.clear();
        (self.err, self.sel, self.hover) = (None, None, None);
        self.total = lots.len();
        self.rebuild(cx);
        // 新しい方から読む（開いてすぐ、いまの様子が見える）
        let mut all: Vec<(String, String)> = lots.iter().map(|l| (l.name.clone(), l.path.clone())).collect();
        if sig.is_empty() {
            all.sort_by(|a, b| b.0.cmp(&a.0));
        }
        let a = api(cx);
        let cols = json!([{"file": "@pos", "key": posmap::KEY}, super::trend::lot_no_col(cx)]);
        let again = std::mem::take(&mut self.again);
        self.task = Some(cx.spawn(async move |this, cx| {
            for chunk in all.chunks(BATCH) {
                let paths: Vec<&String> = chunk.iter().map(|x| &x.1).collect();
                let t = cx.update(|cx| a.send(cx, "POST", "/api/lotrows", json!({"paths": paths, "cols": cols, "refresh": again})));
                let r = t.await;
                let go = this.update(cx, |me, cx| {
                    if me.gen != gen {
                        return false;
                    }
                    let r = r.map_err(|e| me.err = Some(e)).unwrap_or_default();
                    for (name, p) in chunk {
                        let v = posmap::parse(r[p.as_str()][0].as_str().unwrap_or(""));
                        let no = r[p.as_str()][1].as_str().unwrap_or("").trim().to_string();
                        me.more.push(PLot { path: p.clone(), name: name.clone(), no, v });
                    }
                    // 多いときは、5% 増えるごとに数え直す（読むたびに全部を数えると、ロットの数の 2 乗で重くなる）
                    if me.read() >= me.total || me.more.len() >= me.lots.len() / 20 {
                        let more = std::mem::take(&mut me.more);
                        me.lots.splice(0..0, more.into_iter().rev());
                        me.rebuild(cx);
                    }
                    cx.notify();
                    true
                });
                if !go.unwrap_or(false) {
                    return;
                }
            }
        }));
        cx.notify();
    }

    /// 位置を、選んだ設備にかけたときの向きに直すか
    pub(super) fn set_turn(&mut self, on: bool, cx: &mut Context<Self>) {
        self.turn = on;
        self.rebuild(cx);
        cx.notify();
    }

    /// 位置を直す先の設備（直さないときは None）
    fn machine(&self, cx: &App) -> Option<String> {
        self.work.read(cx).key_name().filter(|_| self.turn)
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let eq = self.eq.clone();
        self.work.update(cx, |w, cx| w.ask_lines(&eq, cx));
        let w = self.work.read(cx);
        self.work_ver = w.ver;
        let picked = w.picked();
        // 検査したときの位置（stay）と、選んだ設備にかけたときの位置（moved）
        let stay: Vec<Result<Pose, Blank>> = self
            .lots
            .iter()
            .map(|l| match &l.v {
                None => Err(Blank::Unread),
                Some(v) if v.width.is_none() => Err(Blank::NoWidth),
                Some(_) => Ok(Pose::default()),
            })
            .collect();
        let moved: Vec<Result<Pose, Blank>> = match picked {
            true => {
                let to = |l: &PLot| w.pose(&l.path, &self.eq, &l.name).map_err(Blank::Pose);
                self.lots.iter().zip(&stay).map(|(l, s)| s.clone().and_then(|_| to(l))).collect()
            }
            false => stay.clone(),
        };
        let at = |p: &[Result<Pose, Blank>]| -> Vec<Option<posmap::Lot>> {
            self.lots.iter().zip(p).map(|(l, p)| Some(l.v.as_ref()?.at(*p.as_ref().ok()?))).collect()
        };
        let (was, now) = (at(&stay), at(&moved));
        let wide = Some(posmap::widest(&was));
        let pick = |side| Pick { side, kind: self.kind.clone(), wide };
        let sides: Vec<i64> = self.side.map_or(vec![0, 1], |s| vec![s]);
        let found = |lots: &[Option<posmap::Lot>]| -> Vec<(i64, Streak)> {
            sides
                .iter()
                .flat_map(|s| posmap::streaks(&posmap::grid(lots, &pick(Some(*s)), self.step)).into_iter().map(|t| (*s, t)))
                .collect()
        };
        let (a, b) = (found(&was), if picked { found(&now) } else { vec![] });
        let turn = self.turn && picked;
        let (mine, rest) = if turn { (&b, &a) } else { (&a, &b) };
        self.rest = rest.len().min(STREAKS);
        let rest: Vec<Streak> = rest.iter().map(|x| x.1.clone()).collect();
        let mut f: Vec<Found> = mine
            .iter()
            .map(|(side, s)| Found { side: *side, s: s.clone(), other: picked.then(|| posmap::rival(s, &rest)), guess: 0 })
            .collect();
        // いま続いている物を先に（手を打つのはこちら）。その中は長い順
        f.sort_by(|a, b| b.s.open.cmp(&a.s.open).then(b.s.lots.cmp(&a.s.lots)).then(b.s.n.cmp(&a.s.n)));
        f.truncate(STREAKS);
        let lots = if turn { &now } else { &was };
        let marks = |side: i64| -> Vec<(Option<usize>, Streak)> {
            f.iter().enumerate().filter(|(_, x)| side == x.side).map(|(i, x)| (Some(i), x.s.clone())).collect()
        };
        let sheet = |side: i64, marks| Sheet {
            name: side_name(side, turn),
            title: match (side_name(side, turn), picked) {
                (n, true) if turn => format!("{n}（{} の向き）", w.key_name().unwrap_or_default()),
                (n, true) => format!("{n}（検査の{}）", side_name(side, true)),
                (n, false) => n.to_string(),
            },
            grid: Arc::new(posmap::grid(lots, &pick(Some(side)), self.step)),
            marks,
        };
        self.sheets = sides.iter().map(|s| sheet(*s, marks(*s))).collect();
        self.used = if picked { self.used_eqs(w) } else { vec![] };
        self.rows = self
            .lots
            .iter()
            .zip(&moved)
            .map(|(l, p)| Row { at: short(&w.time_name(&l.path, &l.name)), no: l.no.clone(), pose: p.clone().map_err(|b| b.short()) })
            .collect();
        self.kinds = posmap::kinds(lots);
        if turn {
            let loose = self.loose(w);
            let by: Vec<bool> = self.lots.iter().map(|l| w.route(&l.path).iter().any(|e| loose.contains(e))).collect();
            for x in &mut f {
                let Some(g) = sides.iter().position(|s| *s == x.side).map(|i| &self.sheets[i].grid) else { continue };
                let cols = g.col(x.s.x0).round() as usize..g.col(x.s.x1).round() as usize;
                let hit = |i: &usize| g.rows[*i][cols.clone()].iter().any(|n| *n > 0);
                x.guess = (x.s.from..=x.s.to).filter(|i| by[*i]).filter(hit).count();
            }
        }
        self.found = f;
        self.poses = moved;
        self.sel = None;
        self.hover = None;
    }

    /// 図のロットが、並べる設備から検査までに通った設備と、そのロットの数
    fn used_eqs(&self, w: &Work) -> Vec<(String, usize)> {
        let mut n: HashMap<&str, usize> = HashMap::new();
        for l in &self.lots {
            let mut seen: Vec<&str> = w.route(&l.path);
            seen.push(&self.eq);
            seen.sort_unstable();
            seen.dedup();
            for e in seen {
                *n.entry(e).or_default() += 1;
            }
        }
        // 並べる設備・検査した設備を先に、あとは通ったロットの多い順
        let key = w.key_name().unwrap_or_default();
        let mut v: Vec<(String, usize)> = n.into_iter().map(|(e, n)| (e.to_string(), n)).collect();
        v.sort_by(|a, b| (a.0 != key, a.0 != self.eq, b.1, &a.0).cmp(&(b.0 != key, b.0 != self.eq, a.1, &b.0)));
        v
    }

    /// 位置を出せない行の数（わけごと。多い順）
    fn blanks(&self) -> Vec<(Blank, usize)> {
        let mut n: HashMap<&Blank, usize> = HashMap::new();
        for b in self.poses.iter().filter_map(|p| p.as_ref().err()) {
            *n.entry(b).or_default() += 1;
        }
        let mut v: Vec<(Blank, usize)> = n.into_iter().map(|(b, n)| (b.clone(), n)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    }

    /// 指している所（矢印の印の行が先〈升目は無し。内訳は図の右の端に出す〉。無ければマウス）
    fn pointed(&self) -> Option<(Spotted, Point<Pixels>)> {
        let f = self.hit.borrow();
        let key = crate::keys::pointed().and_then(|p| {
            let (row, _) = f.cell(p)?;
            Some(((row, None), point(f.b?.left() + px(f.sheet(f.sheets - 1) + f.wide()), p.y)))
        });
        key.or(self.hover)
    }

    /// 「続いている幅位置」の札に印があるか（下の案内を替える）
    pub fn on_streak(&self) -> bool {
        (0..self.found.len()).any(|i| crate::keys::marked_on(("pv-st", i)))
    }

    fn open(&self, i: usize, cx: &mut Context<Self>) {
        let Some(l) = self.lots.get(i) else { return };
        let lot = Lot::from_path(&l.path, &self.eq);
        model(cx).update(cx, |m, cx| {
            m.set_mode(Mode::Images, cx);
            m.open_lot(lot, cx);
        });
    }

    // ------------------------------------------------------------ 描く
    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lab = |t: &'static str| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(t);
        let grp = || div().flex().flex_none().items_center().gap(u(6.));
        let on = self.work.read(cx).key_name();
        let turned = self.machine(cx).is_some();
        let way = on.map(|eq| {
            let b = |id: &'static str, t: String, on: bool, v: bool, cx: &mut Context<Self>| {
                seg_btn(id, t, on).on_click(cx.listener(move |me, _, _, cx| {
                    set_pref(cx, "posTurn", v);
                    me.set_turn(v, cx);
                }))
            };
            grp()
                .child(lab("位置"))
                .child(seg().child(b("pv-at-eq", format!("{eq} にかけたとき"), self.turn, true, cx).border_l_0()).child(b(
                    "pv-at-insp",
                    "検査したとき".into(),
                    !self.turn,
                    false,
                    cx,
                )))
                .child(self.way_button(window, cx))
        });
        let side = seg().children(SIDES.iter().enumerate().map(|(i, &(k, v))| {
            let name = v.map_or("両面", |s| side_name(s, turned));
            let d = seg_btn(SharedString::from(format!("pv-side-{k}")), name, self.side == v);
            // 位置の向きを切り替えても、隣の欄が動かないように幅をそろえる
            let d = d.when(self.work.read(cx).picked() && v.is_some(), |d| d.min_w(u(59.)).justify_center());
            d.when(i == 0, |d| d.border_l_0()).on_click(cx.listener(move |me, _, _, cx| {
                me.side = v;
                me.rebuild(cx);
                cx.notify();
            }))
        }));
        let step = seg().children(STEPS.iter().enumerate().map(|(i, &(k, v))| {
            seg_btn(SharedString::from(format!("pv-step-{k}")), k, self.step == v).when(i == 0, |d| d.border_l_0()).on_click(cx.listener(
                move |me, _, _, cx| {
                    me.step = v;
                    set_pref(cx, "posStep", k);
                    me.rebuild(cx);
                    cx.notify();
                },
            ))
        }));
        let pick = |id: usize, name: String, v: Option<String>, on: bool, cx: &mut Context<Self>| {
            select_opt(("pv-kind", id), name, on).on_click(cx.listener(move |me, _, _, cx| {
                me.kind = v.clone();
                me.menu = false;
                me.rebuild(cx);
                cx.notify();
            }))
        };
        let mut opts = vec![pick(0, "全部の分類".into(), None, self.kind.is_none(), cx)];
        for (i, (k, n)) in self.kinds.iter().enumerate() {
            opts.push(pick(i + 1, format!("{} {}（{n}）", k.mark, k.name), Some(k.name.clone()), self.kind.as_ref() == Some(&k.name), cx));
        }
        let me = cx.entity();
        let kind = select_field(
            window,
            select_box("pvKind", self.kind.clone().unwrap_or_else(|| "全部の分類".into()), 106., self.menu).on_click(cx.listener(
                |me, _, _, cx| {
                    me.menu = !me.menu;
                    cx.notify();
                },
            )),
            self.menu,
            "pvKindList",
            170.,
            opts,
            move |_, cx| {
                me.update(cx, |me, cx| {
                    me.menu = false;
                    cx.notify();
                })
            },
        );
        let done = self.read();
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(u(10.))
            .gap_y(u(6.))
            .px(u(12.))
            .py(u(8.))
            .children(way)
            .child(grp().child(lab("面")).child(side))
            .child(grp().child(lab("分類")).child(kind))
            .child(grp().child(lab("升目 mm")).child(step))
            .child(div().flex_1())
            .when(done < self.total && self.err.is_none(), |d| {
                d.child(
                    div()
                        .text_color(rgb(pal::ACC))
                        .font_weight(FontWeight::BOLD)
                        .whitespace_nowrap()
                        .child(format!("読んでいます {done} / {} ロット", self.total)),
                )
            })
    }

    /// 向きの分からない・位置の無いロットの数（行の印と同じ言葉。指すと、わけごとの数）
    fn blank_note(&self) -> Option<AnyElement> {
        let why = self.blanks();
        let lines: Vec<String> = why.iter().map(|(b, n)| format!("{}（{n} ロット）", b.text())).collect();
        let sum = |w: &str| why.iter().filter(|(b, _)| b.short() == w).map(|x| x.1).sum::<usize>();
        let said: Vec<String> =
            ["向き不明", "位置なし"].iter().filter_map(|w| Some(sum(w)).filter(|n| *n > 0).map(|n| format!("{w} {n} ロット"))).collect();
        (!said.is_empty()).then(|| {
            div()
                .id("pv-blank")
                .text_color(rgb(pal::WARN_INK))
                .whitespace_nowrap()
                .tooltip(tip(lines.join("\n")))
                .child(format!("⚠ {}", said.join("・")))
                .into_any_element()
        })
    }

    /// 濃さの見本（1 件 → いちばん多い升目の件数）。
    fn ramp(&self) -> Div {
        let max = self.sheets.iter().map(|s| s.grid.max).max().unwrap_or(0);
        let end = |t: String| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(t);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(6.))
            .child(end("1 件".into()))
            .child(div().flex().children(RAMP.iter().map(|c| div().w(u(16.)).h(u(12.)).bg(rgb(*c)))))
            .child(end(format!("{} 件", max.max(1))))
    }

    fn chart(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (hit, h2, h3) = (self.hit.clone(), self.hit.clone(), self.hit.clone());
        let w = self.work.read(cx);
        let head = w.key_name().filter(|_| w.by_work).map_or("検査".to_string(), |e| format!("{e} の作業"));
        let data = Rc::new(Paint {
            sheets: self.sheets.clone(),
            rows: self.rows.clone(),
            ways: w.picked(),
            sel: self.sel,
            hover: self.pointed().map(|h| h.0),
            head,
        });
        let top = TOP + TITLE;
        let axis = data.clone();
        let min_h = self.lots.len() as f32 * ROW_MIN;
        let max_h = self.lots.len() as f32 * ROW_MAX;
        let (gutter, bar) = vbar_auto(&self.scroll);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            // 目盛りは縦に送っても残す
            // （送りの棒の空きは親の余白で取る。canvas の余白は描く幅に効かず、升目とずれる）
            .child(div().flex_none().pr(gutter).child(canvas(|_, _, _| {}, move |b, _, w, cx| axis.axis(b, w, cx)).h(px(top)).w_full()))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().id("pv-scroll").track_scroll(&self.scroll).size_full().overflow_y_scroll().child(
                            div()
                                .id("pv-chart")
                                .h_full()
                                .min_h(px(min_h))
                                .max_h(px(max_h.max(min_h)))
                                .w_full()
                                .pr(gutter)
                                .cursor_pointer()
                                .child(canvas(|_, _, _| {}, move |b, _, w, cx| *hit.borrow_mut() = data.paint(b, w, cx)).size_full())
                                .on_mouse_move(cx.listener(move |me, e: &MouseMoveEvent, _, cx| {
                                    let h = h2.borrow().cell(e.position);
                                    if h != me.hover.map(|x| x.0) {
                                        me.hover = h.map(|c| (c, e.position));
                                        cx.notify();
                                    }
                                }))
                                .on_hover(cx.listener(|me, on: &bool, _, cx| {
                                    if !*on && me.hover.take().is_some() {
                                        cx.notify();
                                    }
                                }))
                                .on_click(cx.listener(move |me, e: &ClickEvent, _, cx| {
                                    let c = h3.borrow().cell(e.position());
                                    if let Some((r, _)) = c {
                                        me.open(me.lots.len() - 1 - r, cx);
                                    }
                                })),
                        ),
                    )
                    .children(bar),
            )
    }

    /// 続いている幅位置（筋）の一覧。
    fn list(&self, cx: &mut Context<Self>) -> Div {
        let (gutter, bar) = vbar_auto(&self.list);
        let rows: Vec<AnyElement> = self.found.iter().enumerate().map(|(i, f)| self.streak(i, f, cx)).collect();
        let n = self.found.len();
        let none = div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(if self.lots.len() < 3 {
            "3 ロット以上の範囲を選ぶと、同じ幅位置に続く欠陥を拾います".to_string()
        } else {
            "3 ロット以上続いている幅位置はありません".into()
        });
        // 検査したときの位置では続かなくても、設備の向きに直せば続く（見落とさせない）
        let eq = self.work.read(cx).key_name().unwrap_or_default();
        let else_where = (n == 0 && !self.turn && self.rest > 0).then(|| {
            div().font_weight(FontWeight::BOLD).text_size(u(fs::SM)).child(format!("{eq} の向きに直すと、{} か所で続きます", self.rest))
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(300.))
            .min_h_0()
            .border_l_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::SURFACE_2))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_baseline()
                    .gap(u(8.))
                    .px(u(12.))
                    .pt(u(10.))
                    .pb(u(6.))
                    .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child("続いている幅位置"))
                    .child(div().text_color(rgb(pal::SUB)).child(format!("{n} か所"))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().id("pv-list").track_scroll(&self.list).size_full().overflow_y_scroll().child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(u(6.))
                                .pl(u(12.))
                                .pr(u(12.) + gutter)
                                .pb(u(12.))
                                .children(rows)
                                .when(n == 0, |d| d.child(none))
                                .children(else_where)
                                .when(n == STREAKS, |d| d.child(hint(format!("続いている所・ロットの多い順に {STREAKS} か所まで")))),
                        ),
                    )
                    .children(bar),
            )
    }

    /// 筋 1 つの札: 番号・面・幅位置・続いたロット・いつからいつまで（・もう一方の向きで見たときとの比べ）。
    fn streak(&self, i: usize, f: &Found, cx: &mut Context<Self>) -> AnyElement {
        let on = self.sel == Some(i);
        let s = &f.s;
        let at = |r: usize| self.rows.get(r).map(|l| l.at.clone()).unwrap_or_default();
        div()
            .id(("pv-st", i))
            .key_spot(("pv-st", i), Spot::default().on(on).follow())
            .flex()
            .flex_col()
            .gap(u(3.))
            .px(u(10.))
            .py(u(7.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(if on { col::PAIR } else { pal::LINE }))
            .bg(rgb(if on { pal::AMBER_SOFT } else { pal::PANE }))
            .cursor_pointer()
            .hover(|d| d.border_color(rgb(col::PAIR)))
            .tooltip(tip("押すと、図でこの筋だけを目立たせる（もう一度で戻す）"))
            .on_click(cx.listener(move |me, _, _, cx| {
                me.sel = if me.sel == Some(i) { None } else { Some(i) };
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(badge(i + 1))
                    .child(div().font_weight(FontWeight::BOLD).whitespace_nowrap().child(side_name(f.side, self.machine(cx).is_some())))
                    .child(div().flex_1())
                    .child(state_tag(s.open)),
            )
            .child(
                div()
                    .font_family(mono_font())
                    .font_weight(FontWeight::BOLD)
                    .text_size(u(fs::LG))
                    .whitespace_nowrap()
                    .child(posmap::across(s.x0, s.x1)),
            )
            .child(div().text_size(u(fs::SM)).child(format!("{} ロット・欠陥 {} 件", s.lots, s.n)))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(if s.open {
                format!("{} から", at(s.from))
            } else {
                format!("{} 〜 {}", at(s.from), at(s.to))
            }))
            .children(self.reading(f, cx))
            .into_any_element()
    }

    /// 札の下の 1 行: 向きを直さないとき（直しているとき）と比べた、続き方
    fn reading(&self, f: &Found, cx: &App) -> Option<Div> {
        let other = f.other?;
        let eq = self.work.read(cx).key_name().unwrap_or_default();
        let name = if self.turn { "検査したとき".to_string() } else { format!("{eq} の向きで") };
        let run = |n: usize| if n == 0 { "続かない".to_string() } else { format!("{n} ロット") };
        let better = self.turn && f.s.lots > other;
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap_x(u(8.))
                .mt(u(2.))
                .pt(u(4.))
                .border_t_1()
                .border_color(rgb(pal::LINE2))
                .text_size(u(fs::SM))
                .whitespace_nowrap()
                .child(div().text_color(rgb(pal::SUB)).child(format!("{name}は {}", run(other))))
                .when(better, |d| d.child(div().font_weight(FontWeight::BOLD).child(format!("{eq} の向きでそろう"))))
                .when(f.guess > 0, |d| {
                    d.child(div().text_color(rgb(pal::WARN_INK)).child(format!("⚠ うち {} ロットは仮の巻出しで計算", f.guess)))
                }),
        )
    }

    /// 巻出しの向きを、まだ人が確かめていない設備（仮に「上」で計算している）
    fn loose<'a>(&'a self, w: &Work) -> Vec<&'a str> {
        let guess = |e: &str| w.line(e).is_some_and(|l| !l.sure && !l.anneal && !l.still());
        self.used.iter().map(|(e, _)| e.as_str()).filter(|e| guess(e)).collect()
    }

    /// 「巻出し」のボタンと、設備のかけ方の小窓
    fn way_button(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let open = self.ways;
        let loose = self.loose(self.work.read(cx)).len();
        let word = if loose > 0 { format!("巻出し ⚠ {loose} 台は仮 ▾") } else { "巻出し 確認済 ▾".into() };
        let button = btn("pv-ways", word)
            .when(loose > 0, |d| d.text_color(rgb(pal::WARN_INK)))
            .tooltip(tip("位置の向きを直すのに使う、設備ごとの巻出し・巻取り・ライン方向"))
            .when(open, |d| d.border_color(rgb(pal::ACC)).bg(rgb(pal::ACCBG)))
            .on_click(cx.listener(|me, _, _, cx| {
                me.ways = !me.ways;
                cx.notify();
            }));
        let d = div().relative().flex_none().child(button);
        if !open {
            return d;
        }
        let me = cx.entity();
        let close = move |_: &mut Window, cx: &mut App| {
            me.update(cx, |me, cx| {
                me.ways = false;
                cx.notify();
            })
        };
        d.child(dismiss(window, close)).child(float_below(false, self.way_list(cx)))
    }

    /// 設備のかけ方: 並べる設備から検査までに通った設備の、巻出し（直せる）・巻取り・ライン方向
    fn way_list(&self, cx: &mut Context<Self>) -> Div {
        let w = self.work.read(cx);
        let key = w.key_name().unwrap_or_default();
        let lines: Vec<(String, usize, Option<Line>)> = self.used.iter().map(|(e, n)| (e.clone(), *n, w.line(e).cloned())).collect();
        let cell = |w: f32| div().flex_none().w(u(w)).whitespace_nowrap();
        let head = |w: f32, t: &'static str| cell(w).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(t);
        let rows: Vec<Div> = lines
            .into_iter()
            .enumerate()
            .map(|(i, (eq, n, line))| {
                let d = div().flex().items_center().gap(u(8.)).px(u(12.)).h(u(35.)).border_t_1().border_color(rgb(pal::LINE2));
                let d = d.child(cell(44.).font_weight(FontWeight::BOLD).child(eq.clone())).child(cell(56.).child(format!("{n} ロット")));
                match line {
                    Some(l) if l.anneal => d.child(hint("焼鈍（無い設備として数える）")),
                    Some(l) if l.still() => d.child(hint("巻き替えない（向きはそのまま次へ）")),
                    Some(l) => {
                        let pick = ["上", "下"].iter().enumerate().map(|(k, v)| {
                            let eq = eq.clone();
                            seg_btn(SharedString::from(format!("pv-uw-{i}-{k}")), *v, l.sure && l.unwind == *v)
                                .when(k == 0, |d| d.border_l_0())
                                .on_click(cx.listener(move |me, _, _, cx| me.work.update(cx, |w, cx| w.set_unwind(&eq, v, cx))))
                        });
                        // 仮の「上」は選んだ形にせず、札で示す（確かめて押すと、選んだ形になる）
                        let guess = (!l.sure).then(|| crate::widgets::flag("仮に上", crate::widgets::Tone::Warn));
                        d.child(cell(122.).flex().items_center().gap(u(6.)).child(seg().children(pick)).children(guess))
                            .child(cell(40.).child(l.rewind.clone()))
                            .child(cell(56.).child(l.line.clone()))
                    }
                    None => {
                        d.child(div().text_size(u(fs::SM)).text_color(rgb(pal::WARN_INK)).child("設備マスタにありません（向きを追えない）"))
                    }
                }
            })
            .collect();
        div()
            .occlude()
            .mt(px(2.))
            .w(u(376.))
            .flex()
            .flex_col()
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .shadow_lg()
            .child(div().px(u(12.)).pt(u(10.)).font_weight(FontWeight::BOLD).child(format!("{key} から検査までの、設備のかけ方")))
            .child(
                hint("巻出しは設備マスタに無いので、仮に「上」として計算しています。確かめて「上」か「下」を押してください（この PC に残ります）")
                    .px(u(12.))
                    .pb(u(8.)),
            )
            .child(
                div()
                    .flex()
                    .gap(u(8.))
                    .px(u(12.))
                    .pb(u(4.))
                    .child(head(44., "設備"))
                    .child(head(56., "通った"))
                    .child(head(122., "巻出し"))
                    .child(head(40., "巻取り"))
                    .child(head(56., "ライン方向")),
            )
            .children(rows)
            .child(div().h(u(8.)))
    }

    /// 指した升目の内訳。
    fn pop(&self, cx: &App) -> Option<AnyElement> {
        let ((row, c), at) = self.pointed()?;
        let i = self.lots.len().checked_sub(row + 1)?;
        let l = self.lots.get(i)?;
        // 上の方の行では下へ出す（図の上の切り替えのボタンを隠さない）
        let left = at.x > self.scroll.bounds().center().x;
        let below = at.y < self.scroll.bounds().center().y;
        let what = c.and_then(|(s, c)| Some((self.sheets.get(s)?, c))).filter(|(s, _)| s.grid.known[i]).map(|(s, c)| {
            let g = &s.grid;
            format!("{} {} に {} 件", s.name, posmap::across(g.left(c), g.left(c + 1)), g.rows[i][c])
        });
        let at_row = &self.rows.get(i)?.at;
        let name = if l.no.is_empty() { at_row.clone() } else { format!("{at_row}　{}", l.no) };
        let all: i64 = l.v.iter().flat_map(|v| v.cells.iter().map(|c| c.3)).sum();
        let sum = match self.poses.get(i)? {
            Err(b @ (Blank::Unread | Blank::NoWidth)) => b.text(),
            _ => format!("このロットの合計 {all} 件"),
        };
        // 並べる設備から検査までの道と、向きの違い
        let w = self.work.read(cx);
        let way = w.key_name().map(|eq| {
            let said = match self.poses.get(i) {
                Some(Ok(p)) => {
                    let (os, top) = (if p.turned { "入れ替わる" } else { "同じ" }, if p.flipped { "裏返る" } else { "同じ" });
                    Some(format!("{eq} と検査とで、OS/DS は{os}・上下の面は{top}"))
                }
                Some(Err(Blank::Pose(w))) => Some(format!("向き不明: {}", w.text())),
                _ => None,
            };
            let d = div().flex().flex_col().gap(u(2.)).child(format!("{} の順に通った", w.route(&l.path).join(" → ")));
            let loose = self.loose(w);
            let mut by: Vec<&str> = w.route(&l.path).into_iter().filter(|e| loose.contains(e)).collect();
            by.dedup();
            let guess = !by.is_empty() && matches!(self.poses.get(i), Some(Ok(_)));
            d.children(said.map(|t| div().child(t))).when(guess, |d| {
                d.child(div().text_color(rgb(pal::WARN_INK)).child(format!("⚠ {} の巻出しは仮に「上」で計算", by.join("・"))))
            })
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(u(3.))
            .p(u(10.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .text_size(u(fs::SM))
            .whitespace_nowrap()
            .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::MD)).child(name))
            .children(what.map(|t| div().font_weight(FontWeight::BOLD).child(t)))
            .child(sum)
            .children(way)
            .child(div().text_color(rgb(pal::SUB)).text_size(u(fs::XS)).child("押す＝このロットを開く"));
        Some(
            gpui::deferred(
                gpui::anchored()
                    .anchor(match (below, left) {
                        (true, false) => gpui::Anchor::TopLeft,
                        (true, true) => gpui::Anchor::TopRight,
                        (false, false) => gpui::Anchor::BottomLeft,
                        (false, true) => gpui::Anchor::BottomRight,
                    })
                    .snap_to_window_with_margin(px(8.))
                    .position(point(at.x + px(if left { -28. } else { 28. }), at.y + px(if below { 14. } else { -10. })))
                    .child(body),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

/// 2026_10_25_22_03_53 → 10/25 22:03
fn short(name: &str) -> String {
    let p: Vec<&str> = name.split('_').collect();
    match p[..] {
        [_, m, d, h, mi, ..] => format!("{m}/{d} {h}:{mi}"),
        _ => name.to_string(),
    }
}

/// 面の名前（0 表・1 裏。設備にかけたときの向きに直しているときは、その設備での上の面・下の面）
fn side_name(side: i64, turned: bool) -> &'static str {
    match (side, turned) {
        (0, true) => "上の面",
        (_, true) => "下の面",
        (0, false) => "表",
        _ => "裏",
    }
}

/// 筋の番号の札（図の枠の番号と同じ）。
fn badge(n: usize) -> Div {
    div()
        .flex_none()
        .size(u(18.))
        .rounded(u(9.))
        .bg(rgb(BADGE))
        .text_color(rgb(pal::PANE))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(n.to_string())
}

/// 続いている／消えた（字と色）。
fn state_tag(open: bool) -> Div {
    use crate::widgets::{flag, Tone};
    if open {
        flag("続いています", Tone::Alert)
    } else {
        flag("消えました", Tone::Plain)
    }
}

impl Render for PosView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keys = crate::keys::pane(crate::keys::CENTER);
        let root =
            div().id("posview").relative().child(keys).flex().flex_col().flex_1().min_h_0().bg(rgb(pal::PANE)).child(self.bar(window, cx));
        if self.sheets.iter().all(|s| s.grid.known.iter().all(|k| !k)) {
            return root.child(empty(match &self.err {
                Some(e) => format!("読めません: {e}"),
                None if self.read() >= self.total => match self.blanks().first() {
                    Some((b, _)) if *b != Blank::Unread => format!("位置の分かるロットがありません（{}）", b.text()),
                    _ => "この範囲に、欠陥データのあるロットがありません".into(),
                },
                None => "欠陥の位置を読んでいます…".into(),
            }));
        }
        root.child(div().flex().flex_1().min_h_0().child(self.chart(cx)).child(self.list(cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(16.))
                    .child(self.ramp())
                    .child(hint("縦の筋＝同じ幅位置に続く欠陥・升目を指すと件数、押すとそのロットを開く"))
                    .child(div().flex_1())
                    .when(self.read() >= self.total, |d| d.children(self.blank_note()))
                    .flex_none()
                    .px(u(12.))
                    .py(u(6.))
                    .border_t_1()
                    .border_color(rgb(pal::LINE)),
            )
            .children(self.pop(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_shortened_to_the_time() {
        assert_eq!(short("2026_10_25_22_03_53"), "10/25 22:03");
        assert_eq!((side_name(0, true), side_name(1, true), side_name(1, false)), ("上の面", "下の面", "裏"));
    }
}
