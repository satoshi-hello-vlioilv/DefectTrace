//! ロールマスタとの比較（ピッチ計算の見方）: 設備（工程）を選ぶと、その設備の登録ロールを全部並べ、入力したピッチとの差を図と数で見せる。
//! 登録した値と点検の知らせも同じ行に出す（計算と合わないとき、傷の元が違うのか登録が違うのかを、ここで見比べられる）。
//!
//! 図の軸は「登録の径 ÷ 計算の径 − 1」（%）。どの設備でも真ん中の線が入力したピッチ、緑の帯が誤差の中。径 13 mm のロールと 1,200 mm の
//! ロールを同じ物差しで見比べるため、mm でなく % にそろえる。決まり（合う・差・点検）は中身の `dt_core::rolls` が答える。

use super::{data, CalcView};
use crate::keys::{KeySpot, Spot};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_link, flag, seg, seg_btn, tip, Tone};
use dt_core::text::num_text;
use gpui::prelude::*;
use gpui::{div, relative, rgb, AnyElement, Context, Div, FontWeight, SharedString, Stateful};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

/// 点検の知らせ 1 つ（fix: 直す。違えば確かめる）。
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Issue {
    pub fix: bool,
    pub label: String,
    pub why: String,
    /// 一覧の並び（食い違いの重い順）
    pub rank: usize,
}

impl Issue {
    /// 値が入っていないだけの知らせか（径なし。ほかの直す物は、値が食い違っている）
    fn gap(&self) -> bool {
        self.label == "径なし"
    }
}

/// 登録ロール 1 本と、工程のピッチとの比較。
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Roll {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub location: String,
    pub face: String,
    pub max: String,
    pub min: String,
    pub count: String,
    pub reference: String,
    pub condition: String,
    pub material: String,
    pub hardness: String,
    pub note: String,
    pub hit: bool,
    /// 差（%。登録が大きければ正・範囲の中は 0・比べられなければ None）
    pub gap: Option<f64>,
    /// 図の範囲（%）
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// 登録の径のロールの傷が、発見の所で見えるはずのピッチ（mm）
    pub seen_low: Option<f64>,
    pub seen_high: Option<f64>,
    pub issues: Vec<Issue>,
}

/// 工程 1 つ（か、ロットに無い設備）の比較。
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Group {
    pub key: String,
    pub no: String,
    pub equipment: String,
    pub in_lot: bool,
    pub thickness: f64,
    pub pitch_in: f64,
    pub pitch_out: f64,
    pub hits: usize,
    pub near: Option<f64>,
    pub fix: usize,
    pub look: usize,
    pub rolls: Vec<Roll>,
}

/// 全部の比較（/api/calc の roll_compare・/api/calc/compare の答え）。
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Compare {
    pub source: String,
    pub pitch: f64,
    pub tolerance: f64,
    pub total: usize,
    pub fix: usize,
    pub look: usize,
    pub groups: Vec<Group>,
}

/// 選んだ物: 工程（か設備）の鍵・マスタの点検。None は、まだ選んでいない（`Compare::lead`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sel {
    Group(String),
    Check,
    /// 全部の設備の、合うロールだけ
    Hits,
}

impl Group {
    /// 合うロールのうち、いちばん差の小さい物。
    pub(super) fn best(&self) -> Option<&Roll> {
        self.rolls.iter().filter(|r| r.hit).min_by(|a, b| a.gap.unwrap_or(0.).abs().total_cmp(&b.gap.unwrap_or(0.).abs()))
    }
}

impl Compare {
    pub fn parse(v: &Value) -> Option<Arc<Compare>> {
        serde_json::from_value(v.clone()).ok().map(Arc::new)
    }

    /// 初めに見せる工程: 発見設備に合うロールがあればそこ。無ければ、発見の手前で合うロールのある、いちばん近い工程。
    /// どこにも無ければ、差のいちばん小さい工程。
    pub fn lead(&self, found: Option<i64>) -> Option<&Group> {
        let lot: Vec<&Group> = self.groups.iter().filter(|g| g.in_lot && !g.rolls.is_empty()).collect();
        let at = lot.iter().rposition(|g| found.is_some_and(|f| g.no.parse::<i64>().is_ok_and(|n| n <= f))).map_or(lot.len(), |i| i + 1);
        let nearest = |a: &&&Group, b: &&&Group| {
            let off = |g: &Group| g.near.map_or(f64::MAX, f64::abs);
            off(a).total_cmp(&off(b))
        };
        lot[..at].iter().rev().find(|g| g.hits > 0).or_else(|| lot.iter().min_by(nearest)).copied().or(self.groups.first())
    }

    /// 点検で知らせのあるロール（同じ設備を 2 度通っても 1 度だけ。食い違いの重い順）。
    pub fn suspects(&self) -> Vec<(&Group, &Roll)> {
        let mut seen = std::collections::HashSet::new();
        let mut v: Vec<_> = self
            .groups
            .iter()
            .flat_map(|g| g.rolls.iter().map(move |r| (g, r)))
            .filter(|(_, r)| !r.issues.is_empty() && seen.insert(r.index))
            .collect();
        v.sort_by_key(|(_, r)| (r.issues.iter().map(|i| i.rank).min(), r.index));
        v
    }
}

/// 差の字（+3.2%。範囲の中は 0%）。
pub fn gap_text(g: Option<f64>) -> String {
    match g {
        None => "―".into(),
        Some(g) if g.abs() < 0.05 => "0%".into(),
        Some(g) if g.abs() >= 100.0 => format!("{g:+.0}%"),
        Some(g) => format!("{g:+.1}%"),
    }
}

/// 図の片側の幅（%）。誤差の帯が真ん中の 4 分の 1 くらいに見える。
pub fn reach(tol: f64) -> f64 {
    (tol * 4.0).clamp(10.0, 100.0)
}

/// 図の中の割合（0〜1）。
fn pos(pct: f64, reach: f64) -> f32 {
    ((pct / reach + 1.0) / 2.0).clamp(0.0, 1.0) as f32
}

/// 登録の径の範囲（小さい方から。見えるピッチの範囲と同じ向き）。逆に登録された物も小さい方から。
fn range_of(max: &str, min: &str) -> String {
    match (max.parse::<f64>(), min.parse::<f64>()) {
        (Ok(a), Ok(b)) if a < b => format!("{max}〜{min}"),
        _ => format!("{min}〜{max}"),
    }
}

/// 登録の径を 1 つの字で（範囲があれば「190〜200」。空は「―」）。
fn dia_of(x: &Roll) -> String {
    match (x.max.is_empty(), x.min.is_empty()) {
        (true, true) => "―".into(),
        (_, true) => x.max.clone(),
        _ => range_of(&x.max, &x.min),
    }
}

/// 下地が白くない行（合う行の緑・選んだ行の青）の従の字は、読める濃さにする。
fn sub_on(tinted: bool) -> u32 {
    if tinted {
        pal::META
    } else {
        pal::SUB
    }
}

fn mm(v: f64) -> String {
    if v > 0. {
        data::fmt_num(Some(v), 1)
    } else {
        "―".into()
    }
}

/// 「534〜628」（同じなら 1 つ）。
fn range_text(lo: Option<f64>, hi: Option<f64>) -> String {
    match (lo, hi) {
        (Some(a), Some(b)) if (b - a).abs() < 0.05 => data::fmt_num(Some(a), 0),
        (Some(a), Some(b)) => format!("{a:.0}〜{b:.0}"),
        _ => "―".into(),
    }
}

/// 図の地: 誤差の帯と真ん中の線。
fn plot(tol: f64) -> Div {
    let r = reach(tol);
    let (a, b) = (pos(-tol, r), pos(tol, r));
    div()
        .relative()
        .bg(rgb(pal::SURFACE_2))
        .child(div().absolute().top_0().bottom_0().left(relative(a)).w(relative(b - a)).bg(rgb(pal::MATCH_BG)))
        .child(div().absolute().top_0().bottom_0().left(relative(0.5)).w(u(1.5)).ml(u(-0.75)).bg(rgb(pal::OK_INK)))
}

/// 図の印 1 本分（範囲は棒・MIN の無い物は菱形の代わりの短い縦棒・図の外は端の矢印）。
fn bar(r: &Roll, tol: f64, h: f32, top: f32) -> Option<Div> {
    let (lo, hi) = (r.low?, r.high?);
    let reach = reach(tol);
    let color = if r.hit { pal::OK } else { pal::FAINT };
    let base = div().absolute().top(u(top)).h(u(h));
    Some(if lo > reach {
        base.right_0().flex().items_center().text_size(u(fs::XS)).text_color(rgb(pal::FAINT)).child("▸")
    } else if hi < -reach {
        base.left_0().flex().items_center().text_size(u(fs::XS)).text_color(rgb(pal::FAINT)).child("◂")
    } else {
        let (a, b) = (pos(lo, reach), pos(hi, reach));
        let w = if hi - lo < 0.05 { u(5.) } else { u(0.) };
        base.left(relative(a)).w(relative(b - a)).min_w(u(5.)).ml(-w / 2.).rounded(u(2.)).bg(rgb(color))
    })
}

/// 工程の要約の図（登録ロール全部を 1 本の帯に重ねる。緑の帯の中に印があれば、合うロールがある）。
pub(super) fn strip(g: &Group, tol: f64) -> Div {
    let mut d = plot(tol).h(u(14.)).rounded(u(2.)).overflow_hidden();
    let r = reach(tol);
    for x in &g.rolls {
        // 図の外の物は描かない（矢印が重なって読めない）
        if x.low.is_some_and(|l| l <= r) && x.high.is_some_and(|h| h >= -r) {
            d = d.children(bar(x, tol, 8., 3.).map(|b| b.opacity(0.75)));
        }
    }
    d
}

/// 工程の様子の札（合う n 本・いちばん近いロールとの差・登録なし）。
pub(super) fn verdict(g: &Group) -> Div {
    if g.hits > 0 {
        flag(format!("合う {}", g.hits), Tone::Ok)
    } else if g.in_lot && g.thickness <= 0. {
        flag("未実績", Tone::Plain)
    } else if g.rolls.is_empty() {
        flag("登録なし", Tone::Plain)
    } else {
        match g.near {
            Some(n) if n.abs() >= 100.0 => flag("近い径なし", Tone::Plain),
            Some(n) => flag(format!("差 {}", gap_text(Some(n))), Tone::Plain),
            None => flag("比べられない", Tone::Plain),
        }
    }
}

/// 点検の数（直す物は赤地の「⚠ 3」・確かめる物は橙の枠の「? 1」。色だけでなく、印と形でも分ける）。
fn warn_count(g: &Group) -> Vec<Div> {
    let chip = |t: String| {
        div()
            .flex_none()
            .px(u(3.))
            .rounded(u(3.))
            .text_size(u(fs::XS))
            .line_height(u(15.))
            .font_weight(FontWeight::BOLD)
            .border_1()
            .child(t)
    };
    let fix = (g.fix > 0)
        .then(|| chip(format!("⚠{}", g.fix)).border_color(rgb(pal::DANGER_LINE)).bg(rgb(pal::DANGER_BG)).text_color(rgb(pal::DANGER)));
    let look = (g.look > 0).then(|| chip(format!("?{}", g.look)).border_color(rgb(pal::PIN_LINE)).text_color(rgb(pal::WARN_INK)));
    fix.into_iter().chain(look).collect()
}

/// 点検の欄（w の幅に名前が入らなければ印だけ。訳は行の字の説明にある）。
fn issue_cell(x: &Roll, w: f32) -> Div {
    let d = cell(w).flex();
    match x.issues.first() {
        Some(i) if w < 60. => d.child(issue_flag(i, if i.fix { "⚠" } else { "?" })),
        Some(i) => d.child(issue_flag(i, &i.label)),
        None => d,
    }
}

fn issue_flag(i: &Issue, text: &str) -> Div {
    let d = flag(text.to_string(), if i.fix { Tone::Alert } else { Tone::Warn });
    // 径の抜けは数が多いので、赤い枠だけにする（塗りは、値どうしが食い違う登録に残す）
    if i.gap() {
        d.bg(rgb(pal::DANGER_BG)).text_color(rgb(pal::DANGER)).border_color(rgb(pal::DANGER_LINE))
    } else {
        d
    }
}

/// 表の列の幅。名前は、いちばん長い名前が切れない幅を先に取り、図は残り（狭い欄では判定の列を省く。合う行は緑の地と ✓ で分かる）。
/// 広い欄では備考まで出し、狭い欄では径を 1 列にまとめて備考を字の説明に回す。
#[derive(Clone, Copy)]
struct Cols {
    judge: f32,
    name: f32,
    place: f32,
    gap: f32,
    seen: f32,
    dia: f32,
    /// 径 MAX・径 MIN の 1 列ずつ（広い欄）
    edge: f32,
    issue: f32,
    wide: bool,
    plot: f32,
}

/// 字の幅のめやす（全角 1・半角 0.52）。
fn wide_of<'a>(names: impl Iterator<Item = &'a str>) -> f32 {
    let one = |c: char| if c.is_ascii() || ('\u{ff61}'..='\u{ff9f}').contains(&c) { 0.52 } else { 1.0 };
    names.map(|n| n.chars().map(one).sum::<f32>()).fold(0., f32::max) * fs::SM
}

/// 数の列の幅: いちばん長い字が切れない幅（等幅の字。めやすは半角 0.61・全角 1）。base より狭くはしない。
fn digits_w<S: AsRef<str>>(texts: impl IntoIterator<Item = S>, base: f32) -> f32 {
    let one = |c: char| if c.is_ascii() { 0.61 } else { 1.0 };
    let most = texts.into_iter().map(|t| t.as_ref().chars().map(one).sum::<f32>()).fold(0., f32::max);
    (most * fs::SM + 14.).max(base)
}

impl Cols {
    fn of(w: f32, rolls: &[Roll]) -> Cols {
        let names = wide_of(rolls.iter().map(|x| x.name.as_str()));
        let scale = f32::from(u(1.));
        let w = w / scale;
        let (wide, tight) = (w >= 960., w < 740.);
        let pick = |a: f32, b: f32| if tight { b } else { a };
        let mut c = Cols {
            judge: pick(58., 0.),
            name: (names + 16.).clamp(96., 230.),
            place: pick(76., 68.),
            gap: pick(62., 58.),
            seen: digits_w(rolls.iter().map(|x| range_text(x.seen_low, x.seen_high)), pick(92., 88.)),
            dia: digits_w(rolls.iter().map(dia_of), pick(86., 80.)),
            edge: digits_w(rolls.iter().flat_map(|x| [&x.max, &x.min]), 58.),
            issue: if w < 660. { 34. } else { pick(110., 104.) },
            wide,
            plot: 0.,
        };
        let used = c.judge + c.name + c.place + c.gap + c.seen + c.issue + if wide { 2. * c.edge + 96. } else { c.dia };
        // 図が 90 より狭くなるなら、名前を詰める（名前は下の中身と字の説明で全部読める。数は切らない）
        let short = (used + 90. - w).clamp(0., (c.name - 96.).max(0.));
        c.name -= short;
        c.plot = (w - used + short).clamp(90., 360.);
        c
    }
}

/// 右の表: 列の見出し（送っても残る）と、行。
pub(super) struct Table {
    head: Option<Div>,
    body: Div,
}

impl Table {
    fn empty() -> Table {
        Table { head: None, body: div() }
    }

    /// 並べる物が無いときの一言。
    fn note(t: String) -> Table {
        Table { head: None, body: div().px(u(12.)).py(u(16.)).text_color(rgb(pal::SUB)).child(t) }
    }
}

/// 点検・合うロールの表の、設備の欄の幅（APC(№4CCL) が入る）
const EQ: f32 = 92.;

fn cell(w: f32) -> Div {
    div().flex_none().w(u(w)).px(u(6.)).whitespace_nowrap().overflow_hidden()
}

fn grow(basis: f32) -> Div {
    div().flex_1().min_w(u(basis)).px(u(6.)).whitespace_nowrap().overflow_hidden().text_ellipsis()
}

impl CalcView {
    /// 表に並べる順（差の順か、登録の順）。
    fn ordered<'a>(&self, g: &'a Group) -> Vec<&'a Roll> {
        let mut rolls: Vec<&Roll> = g.rolls.iter().collect();
        if !self.rolls_line {
            let off = |r: &Roll| r.gap.map_or(f64::MAX, f64::abs);
            rolls.sort_by(|a, b| off(a).total_cmp(&off(b)));
        }
        rolls
    }

    /// 点検の行から、その設備の表のそのロールへ（行に印を付け、見える所まで送る）。
    fn show_roll(&mut self, key: &str, index: usize, cx: &mut Context<Self>) {
        self.pick_roll_sel(Sel::Group(key.into()), cx);
        self.roll_mark = Some(index);
        let c = self.compare.clone();
        let g = c.as_ref().and_then(|c| c.groups.iter().find(|g| g.key == key));
        if let Some(k) = g.and_then(|g| self.ordered(g).iter().position(|r| r.index == index)) {
            self.rolls_y.set_offset(gpui::point(gpui::px(0.), u(28.) * -(k as f32 - 5.).max(0.)));
        }
    }

    /// いま見せる物（選んだ物が無くなっていれば、初めに見せる工程）。
    pub(super) fn roll_sel(&self) -> Option<Sel> {
        let c = self.compare.as_ref()?;
        match &self.roll_sel {
            Some(Sel::Check) => Some(Sel::Check),
            Some(Sel::Hits) => Some(Sel::Hits),
            // 板厚を直している途中（空・0）で比べる物が無い工程も、選んだまま動かさない
            Some(Sel::Group(k)) if c.groups.iter().any(|g| g.key == *k) || self.rows.iter().any(|r| super::pitch::key_of(r) == *k) => {
                Some(Sel::Group(k.clone()))
            }
            _ => c.lead(self.found.as_deref().and_then(data::found_no)).map(|g| Sel::Group(g.key.clone())),
        }
    }

    pub(super) fn pick_roll_sel(&mut self, s: Sel, cx: &mut Context<Self>) {
        self.roll_sel = Some(s);
        self.roll_mark = None;
        self.rolls_y.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        cx.notify();
    }

    /// 下に中身を出すロール（選んだ物。まだなら表の先頭）。
    fn shown_roll<'a>(&self, g: &'a Group) -> Option<&'a Roll> {
        let rolls = self.ordered(g);
        rolls.iter().find(|r| self.roll_mark == Some(r.index)).or(rolls.first()).copied()
    }

    /// 一覧に並べるロットの工程（表の行の順）。板厚が無くて比べられない工程も「未実績」として残す（一覧で板厚を直せるように）。
    fn lot_groups(&self, c: &Compare) -> Vec<Group> {
        let named = self.rows.iter().filter(|r| !data::text(r.get("equipment")).trim().is_empty());
        named
            .map(|r| {
                let key = super::pitch::key_of(r);
                c.groups.iter().find(|g| g.in_lot && g.key == key).cloned().unwrap_or_else(|| Group {
                    no: data::text(r.get("no")),
                    equipment: data::text(r.get("equipment")).trim().into(),
                    in_lot: true,
                    key,
                    ..Default::default()
                })
            })
            .collect()
    }

    fn is_found(&self, g: &Group) -> bool {
        g.in_lot && self.found.as_deref().and_then(data::found_no).is_some_and(|f| g.no == f.to_string())
    }

    /// 押して選ぶ札の土台（一覧でも並びでも同じ）。
    pub(super) fn pick_base(&self, g: &Group, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.roll_sel() == Some(Sel::Group(g.key.clone()));
        let id = SharedString::from(format!("calcRoll-{}", g.key));
        let sel = Sel::Group(g.key.clone());
        div()
            .id(id.clone())
            .key_spot(id, Spot::default().on(on).follow())
            .cursor_pointer()
            .border_1()
            .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
            .bg(rgb(if on { pal::ACCBG } else { pal::PANE }))
            .when(on, |d| d.mb(u(1.)))
            .hover(|s| s.border_color(rgb(pal::ACC)))
            .tooltip(tip(format!(
                "{} のロールマスタ {} 本と比べる{}",
                g.equipment,
                g.rolls.len(),
                if g.fix + g.look > 0 {
                    format!("\n登録の点検: ⚠ 直す {}・? 確かめる {}", g.fix, g.look)
                } else {
                    String::new()
                }
            )))
            .on_click(cx.listener(move |me, _, _, cx| me.pick_roll_sel(sel.clone(), cx)))
    }

    /// 工程の名前（No.6 L-2・発見の札・点検の数）。
    pub(super) fn pick_name(&self, g: &Group) -> Div {
        self.bare_name(g).children(warn_count(g))
    }

    /// 工程の名前と発見の札だけ（点検は行ごとに出る表で）。
    fn bare_name(&self, g: &Group) -> Div {
        let name = if g.no.is_empty() { g.equipment.clone() } else { format!("No.{} {}", g.no, g.equipment) };
        div()
            .flex()
            .items_center()
            .gap(u(3.))
            .whitespace_nowrap()
            .child(div().font_weight(FontWeight::BOLD).child(name))
            .when(self.is_found(g), |d| d.child(flag("発見", Tone::Alert)))
    }

    /// 工程の板厚の欄（一覧の中で直せる。工程の表を開いている間は、直す所を 1 つにするため字だけ）。
    fn thick(&self, g: &Group, w: f32, window: &mut gpui::Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let at = self.rows.iter().position(|r| super::pitch::key_of(r) == g.key).filter(|_| g.in_lot && !super::pitch::table_open(cx));
        match (at, data::col("thickness")) {
            (Some(ri), Some(c)) => {
                let fit = super::fit::Fit { step: super::fit::STEPS[1], w: vec![(c.key, f32::from(u(w)))], over: false };
                self.edit_cell(ri, c, &fit, window, cx)
            }
            _ => div()
                .flex_none()
                .w(u(w))
                .text_right()
                .font_family(mono_font())
                .text_size(u(fs::SM))
                .child(if g.in_lot && g.thickness > 0. { data::fmt_num(Some(g.thickness), 3) } else { String::new() })
                .into_any_element(),
        }
    }

    /// 工程のピッチ。入側のロールが合ったのに入と出で違う工程は、合った側を強くして 2 つとも出す（出だけだと、数と候補が結び付かない）。
    /// both: 広い欄では、入側と出側を 1 列ずつ並べ、合った側を強くする。
    fn pitches(g: &Group, w: f32, both: bool, on: bool) -> Div {
        let d = div().flex_none().w(u(w)).flex().flex_col().items_end().font_family(mono_font()).text_size(u(fs::SM)).whitespace_nowrap();
        let n = |v: f64| if v > 0. { data::fmt_num(Some(v), 0) } else { "―".into() };
        let inside = g.best().is_some_and(|r| r.location == "入側") && (g.pitch_in - g.pitch_out).abs() > 0.5;
        let first = |t: String| div().h(u(28.)).flex().items_center().child(t);
        if both {
            let apart = (g.pitch_in - g.pitch_out).abs() > 0.5;
            let col = |v: f64, hit: bool| {
                first(n(v)).flex_none().w(u(w)).justify_end().when(hit, |d| d.font_weight(FontWeight::BOLD).text_color(rgb(pal::OK_INK)))
            };
            return d
                .w(u(w * 2.))
                .flex_row()
                .child(if g.in_lot { col(g.pitch_in, inside) } else { div() })
                .child(div().flex_1())
                .child(col(g.pitch_out, g.in_lot && apart && g.hits > 0 && !inside));
        }
        if !inside {
            return d.child(first(n(g.pitch_out)));
        }
        d.child(first(format!("入 {}", n(g.pitch_in))).font_weight(FontWeight::BOLD).text_color(rgb(pal::OK_INK)))
            .child(div().line_height(u(14.)).text_color(rgb(sub_on(on))).text_size(u(fs::XS)).child(format!("出 {}", n(g.pitch_out))))
    }

    /// 工程を縦に並べた一覧（名前・板厚・ピッチ・要約の図・様子。合うロールがあれば、その名前）。下にロットに無い設備。
    pub(super) fn pick_list(&self, w: f32, window: &mut gpui::Window, cx: &mut Context<Self>) -> Div {
        let Some(c) = self.compare.clone() else { return div() };
        // 狭い欄では要約の図を省く（右の表の図を広く取る）
        let slim = w < 400.;
        let both = w >= 540.;
        let (name_w, thick_w, pitch_w) = if slim {
            (154., 44., 44.)
        } else if w < 500. {
            (156., 52., 52.)
        } else {
            (178., 56., 52.)
        };
        let line = |g: &Group, window: &mut gpui::Window, cx: &mut Context<Self>| {
            // 1 段目は、どの欄も同じ高さにそろえる。2 段目は合うロールの名前だけ
            let first = |d: Div| d.h(u(28.)).flex().items_center();
            let top = div()
                .h(u(28.))
                .flex()
                .items_center()
                .gap(u(6.))
                .child(div().w(u(name_w)).flex_none().overflow_hidden().child(self.pick_name(g)))
                .child(self.thick(g, thick_w, window, cx));
            self.pick_base(g, cx)
                .flex()
                .items_start()
                .gap(u(if slim { 4. } else { 8. }))
                .h(u(if g.hits > 0 { 46. } else { 30. }))
                .px(u(if slim { 6. } else { 8. }))
                .mt(u(-1.))
                .child(div().flex_none().w(u(name_w + thick_w + 6.)).overflow_hidden().child(top).children(g.best().map(|r| {
                    div()
                        .line_height(u(14.))
                        .text_size(u(fs::XS))
                        .text_color(rgb(pal::OK_INK))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(r.name.clone())
                })))
                .child(Self::pitches(g, pitch_w, both, self.roll_sel() == Some(Sel::Group(g.key.clone()))))
                .child(first(div().flex_1()).when(!slim, |d| d.child(strip(g, c.tolerance).flex_1())))
                .child(first(div().w(u(if slim { 66. } else { 80. })).flex_none()).justify_end().child(verdict(g)))
        };
        let head = |t: &'static str, thick: &'static str| {
            let small = |t: &'static str| div().flex_none().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).text_right().child(t);
            div()
                .flex()
                .items_baseline()
                .gap(u(if slim { 4. } else { 8. }))
                .px(u(if slim { 6. } else { 8. }))
                .pt(u(8.))
                .pb(u(4.))
                .whitespace_nowrap()
                .child(div().flex_none().w(u(name_w)).font_weight(FontWeight::BOLD).text_size(u(fs::SM)).child(t))
                .child(small(thick).w(u(thick_w)))
                .when(!both, |d| d.child(small("ピッチ").w(u(pitch_w))))
                .when(both, |d| {
                    // 工程の表の「入側ピッチ・出側ピッチ」と同じ値
                    let pair = if thick.is_empty() { ["", "ピッチ"] } else { ["入ピッチ", "出ピッチ"] };
                    d.child(div().flex().flex_none().children(pair.map(|t| small(t).w(u(pitch_w)))))
                })
                .when(!slim, |d| {
                    d.child(div().flex_1().text_center().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("登録の径との差"))
                        .child(div().w(u(80.)))
                })
        };
        let lot = self.lot_groups(&c);
        let mut out = div().flex().flex_col().w(u(w)).flex_none();
        let rest = if lot.is_empty() { "設備" } else { "ほかの設備" };
        if !lot.is_empty() {
            out = out.child(head("このロットの工程", "板厚"));
        }
        for g in &lot {
            out = out.child(line(g, window, cx));
        }
        out = out.child(head(rest, ""));
        for g in c.groups.iter().filter(|g| !g.in_lot) {
            out = out.child(line(g, window, cx));
        }
        out
    }

    /// マスタの点検の要約（直す n・確かめる n。押すと一覧）。
    pub(super) fn check_btn(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let c = self.compare.as_ref()?;
        let on = self.roll_sel() == Some(Sel::Check);
        Some(
            div()
                .id("calcRollCheck")
                .key_spot("calcRollCheck", Spot::default().on(on))
                .flex()
                .flex_none()
                .items_center()
                .gap(u(6.))
                .px(u(8.))
                .py(u(3.))
                .rounded(u(4.))
                .border_1()
                .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
                .bg(rgb(if on { pal::ACCBG } else { pal::PANE }))
                .hover(|s| s.border_color(rgb(pal::ACC)))
                .cursor_pointer()
                .whitespace_nowrap()
                .text_size(u(fs::SM))
                .tooltip(tip(format!("ロールマスタ {} 本の登録を点検した結果（{}）", c.total, c.source)))
                .on_click(cx.listener(|me, _, _, cx| me.pick_roll_sel(Sel::Check, cx)))
                .child(div().font_weight(FontWeight::BOLD).child("マスタの点検"))
                .when(c.fix > 0, |d| d.child(flag(format!("⚠ 直す {}", c.fix), Tone::Alert)))
                .when(c.look > 0, |d| d.child(flag(format!("? 確かめる {}", c.look), Tone::Warn)))
                .when(c.fix + c.look == 0, |d| d.child(flag("おかしい所なし", Tone::Ok))),
        )
    }

    /// 選んだ工程の見出し: 発見ピッチ → この工程のピッチ → 比べる径（計算の筋道を左から右へ）。
    pub(super) fn roll_head(&self, g: &Group, w: f32, cx: &mut Context<Self>) -> Div {
        let Some(c) = self.compare.clone() else { return div() };
        let step = |label: &'static str, v: String| {
            div()
                .flex()
                .items_baseline()
                .gap(u(4.))
                .whitespace_nowrap()
                .child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(label))
                .child(div().font_family(mono_font()).font_weight(FontWeight::BOLD).child(v))
        };
        let arrow = || div().text_color(rgb(pal::FAINT)).child("→");
        // 入側のロールがある工程だけ、入側のピッチも出す
        let both = g.pitch_in > 0.0 && (g.pitch_in - g.pitch_out).abs() > 0.05 && g.rolls.iter().any(|r| r.location == "入側");
        let two = |label: &'static str, a: f64, b: f64, head: &str| {
            let v = |v: f64| format!("{head}{}", mm(v));
            if both {
                let label = div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(label);
                div().flex().items_baseline().gap(u(6.)).child(label).child(step("入", v(a))).child(step("出", v(b)))
            } else {
                step(label, v(b))
            }
        };

        let pi = std::f64::consts::PI;
        let blank = c.pitch <= 0.;
        let order = seg()
            .child(
                seg_btn("calcRollNear", "差の順", !self.rolls_line).border_l_0().tooltip(tip("入力したピッチに近いロールから")).on_click(
                    cx.listener(|me, _, _, cx| {
                        me.rolls_line = false;
                        cx.notify();
                    }),
                ),
            )
            .child(seg_btn("calcRollLine", "登録の順", self.rolls_line).tooltip(tip("ロールマスタの並び（多くは板の通る順）")).on_click(
                cx.listener(|me, _, _, cx| {
                    me.rolls_line = true;
                    cx.notify();
                }),
            ));
        // 狭い欄では、左の「解析条件」で見えている発見ピッチ → 本数 の順に省く（見出しは 1 段に収める）
        let w = w / f32::from(u(1.));
        let (full, some) = (w >= if both { 940. } else { 760. }, w >= if both { 850. } else { 650. });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_x(u(8.))
            .px(u(10.))
            .py(u(6.))
            .child(self.pick_name(g).flex_none().text_size(u(fs::LG)))
            .when(full, |d| {
                d.child(
                    div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(format!("ロール {} 本", g.rolls.len())),
                )
            })
            .when(blank, |d| {
                d.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_color(rgb(pal::WARN_INK))
                        .child("左の「解析条件」に発見ピッチを入れると、径の差が出ます"),
                )
            })
            .when(!blank && (some || !g.in_lot), |d| d.child(step("発見ピッチ", mm(c.pitch))))
            .when(!blank && g.in_lot, |d| {
                d.when(some, |d| d.child(arrow())).when(some || !both, |d| {
                    d.child(two(if some { "この工程では" } else { "ピッチ" }, g.pitch_in, g.pitch_out, "")).child(arrow())
                })
            })
            .when(!blank && !g.in_lot, |d| d.child(arrow()))
            .when(!blank && !some && both && w >= 620., |d| {
                d.child(step("入", mm(g.pitch_in))).child(step("出", mm(g.pitch_out))).child(arrow())
            })
            .when(!blank, |d| d.child(two(if full { "÷π ＝ 径" } else { "径" }, g.pitch_in / pi, g.pitch_out / pi, "φ")))
            .child(div().flex_1())
            .child(order.flex_none())
    }

    /// 登録ロールの表（図つき）。
    pub(super) fn roll_table(&self, g: &Group, w: f32, cx: &mut Context<Self>) -> Table {
        let Some(c) = self.compare.clone() else { return Table::empty() };
        let shown = self.shown_roll(g).map(|x| x.index);
        let cols = Cols::of(w, &g.rolls);
        let r = reach(c.tolerance);
        if g.rolls.is_empty() {
            return Table::note(format!("ロールマスタに {} のロールはありません", g.equipment));
        }
        let row = || div().flex().items_center().text_size(u(fs::SM)).border_b_1().border_color(rgb(pal::LINE2));
        let head = row()
            .h(u(34.))
            .bg(rgb(pal::SURFACE_2))
            .border_color(rgb(pal::LINE))
            .text_color(rgb(pal::SUB))
            .when(cols.judge > 0., |d| d.child(cell(cols.judge).child("判定")))
            .child(cell(cols.name).child("ロール名"))
            .child(cell(cols.place).child("面・位置"))
            .child(
                div()
                    .flex_none()
                    .w(u(cols.plot))
                    .text_size(u(fs::XS))
                    .child(div().text_center().line_height(u(14.)).child(if cols.plot > 170. { "登録の径と計算の径の差" } else { "登録と計算の差" }))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .line_height(u(14.))
                            .child(format!("−{}%", num_text(r)))
                            .child(format!("±{}%{}", num_text(c.tolerance), if cols.plot < 150. { "" } else { " の帯" }))
                            .child(format!("＋{}%", num_text(r))),
                    ),
            )
            .child(cell(cols.gap).text_right().child("差"))
            .child(cell(cols.seen).text_right().child(div().child("見えるピッチ")).id("calcRollSeen").tooltip(tip(
                "このロールに傷があれば、発見の所で何 mm ごとに見えるか（登録の径 × π を、板厚の比で発見の所へ戻した値）。入力した発見ピッチと見比べます",
            )))
            .when(cols.wide, |d| d.child(cell(cols.edge).text_right().child("径 MAX")).child(cell(cols.edge).text_right().child("径 MIN")))
            .when(!cols.wide, |d| d.child(cell(cols.dia).text_right().child("登録の径")))
            .child(cell(cols.issue).when(cols.issue < 60., |d| d.px(u(2.))).child("点検"))
            .when(cols.wide, |d| d.child(grow(90.).child("使用条件・備考")));
        let dash = |s: &str| if s.is_empty() { "―".to_string() } else { s.to_string() };
        let body = self.ordered(g).into_iter().map(|x| {
            let (on, index) = (shown == Some(x.index), x.index);
            let id = SharedString::from(format!("calcRollRow-{}-{}", g.key, x.index));
            let place = [x.face.as_str(), x.location.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("・");
            let extra = [&x.condition, &x.note].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("・");
            let fix = x.issues.iter().any(|i| i.fix);
            let sub = sub_on(on || x.hit);
            row()
                .id(id.clone())
                .key_spot(id, Spot::default().on(on).follow())
                .relative()
                .h(u(28.))
                .cursor_pointer()
                .on_click(cx.listener(move |me, _, _, cx| {
                    me.roll_mark = Some(index);
                    cx.notify();
                }))
                .when(on, |d| {
                    // 下の中身が、どの行の物か（合う行の緑は残し、左の線と上下の線で示す）
                    d.bg(rgb(pal::ACCBG))
                        .border_t_1()
                        .border_color(rgb(pal::ACC))
                        .child(div().absolute().left_0().top_0().bottom_0().w(u(4.)).bg(rgb(pal::ACC)))
                })
                .when(x.hit, |d| d.bg(rgb(pal::OK_SOFT)))
                .when(!on, |d| d.hover(|s| s.bg(rgb(pal::ACCBG))))
                .tooltip(tip(detail(x)))
                .when(cols.judge > 0., |d| {
                    d.child(cell(cols.judge).flex().child(match (x.hit, x.gap) {
                        (true, _) => flag("合う", Tone::Ok).into_any_element(),
                        (_, None) => div().text_color(rgb(sub)).child("―").into_any_element(),
                        _ => div().text_color(rgb(sub)).child("外れる").into_any_element(),
                    }))
                })
                .child(cell(cols.name).text_ellipsis().when(x.hit, |d| d.font_weight(FontWeight::BOLD)).child(dash(&x.name)))
                .child(cell(cols.place).text_color(rgb(sub)).child(dash(&place)))
                .child(plot(c.tolerance).flex_none().w(u(cols.plot)).h_full().children(bar(x, c.tolerance, 10., 8.5)))
                .child(
                    cell(cols.gap)
                        .text_right()
                        .font_family(mono_font())
                        .when(x.hit, |d| d.font_weight(FontWeight::BOLD).text_color(rgb(pal::OK_INK)))
                        .child(if x.hit && cols.judge == 0. { format!("✓ {}", gap_text(x.gap)) } else { gap_text(x.gap) }),
                )
                .child(cell(cols.seen).text_right().font_family(mono_font()).child(range_text(x.seen_low, x.seen_high)))
                .when(cols.wide, |d| {
                    d.child(
                        cell(cols.edge)
                            .text_right()
                            .font_family(mono_font())
                            .when(fix, |d| d.text_color(rgb(pal::DANGER)))
                            .child(dash(&x.max)),
                    )
                    .child(
                        cell(cols.edge)
                            .text_right()
                            .font_family(mono_font())
                            .when(fix, |d| d.text_color(rgb(pal::DANGER)))
                            .child(dash(&x.min)),
                    )
                })
                .when(!cols.wide, |d| {
                    let t = dia_of(x);
                    d.child(cell(cols.dia).text_right().font_family(mono_font()).when(fix, |d| d.text_color(rgb(pal::DANGER))).child(t))
                })
                .child(issue_cell(x, cols.issue))
                .when(cols.wide, |d| d.child(grow(90.).text_color(rgb(sub)).child(extra)))
        });
        Table { head: Some(head), body: div().flex().flex_col().children(body) }
    }

    /// 点検の一覧（設備をまたいで、知らせのある登録だけ。訳まで字で出す）。
    pub(super) fn check_table(&self, w: f32, cx: &mut Context<Self>) -> Table {
        let Some(c) = self.compare.clone() else { return Table::empty() };
        let w = w / f32::from(u(1.));
        let (wide, slim) = (w >= 900., w < 760.);
        let names = c.suspects();
        let dash = |s: &str| if s.is_empty() { "空".to_string() } else { s.to_string() };
        let ends = |x: &Roll| format!("{}／{}", dash(&x.max), dash(&x.min));
        let ends_w = digits_w(names.iter().map(|(_, r)| ends(r)), 100.);
        let name_w = (wide_of(names.iter().map(|(_, r)| r.name.as_str())) + 16.).min(if slim { 150. } else { 230. });
        let row = || div().flex().items_center().text_size(u(fs::SM)).border_b_1().border_color(rgb(pal::LINE2));
        let head = row()
            .h(u(28.))
            .bg(rgb(pal::SURFACE_2))
            .border_color(rgb(pal::LINE))
            .text_color(rgb(pal::SUB))
            .child(cell(118.).child("知らせ"))
            .child(cell(EQ).child("設備"))
            .when(!slim, |d| d.child(cell(44.).text_right().child("番号")).child(cell(name_w).child("ロール名")))
            .when(wide, |d| d.child(cell(44.).child("面")))
            .when(!slim, |d| d.child(cell(ends_w).text_right().child("MAX／MIN")))
            .child(grow(150.).child(if slim { "ロール名と訳" } else { "訳" }));
        let body = c.suspects().into_iter().map(|(g, x)| {
            let id = SharedString::from(format!("calcCheckRow-{}", x.index));
            let (key, index) = (g.key.clone(), x.index);
            let why = x.issues.iter().map(|i| i.why.clone()).collect::<Vec<_>>().join("。");
            row()
                .id(id.clone())
                .key_spot(id, Spot::default())
                .h(u(28.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(pal::ACCBG)))
                .tooltip(tip(format!("{why}\n押すと {} の表のこのロールへ", g.equipment)))
                .on_click(cx.listener(move |me, _, _, cx| me.show_roll(&key, index, cx)))
                .child(cell(118.).flex().children(x.issues.iter().take(1).map(|i| issue_flag(i, &i.label))))
                .child(cell(EQ).font_weight(FontWeight::BOLD).child(g.equipment.clone()))
                .when(!slim, |d| {
                    d.child(cell(44.).text_right().font_family(mono_font()).text_color(rgb(pal::SUB)).child(x.id.clone()))
                        .child(cell(name_w).text_ellipsis().child(x.name.clone()))
                })
                .when(wide, |d| d.child(cell(44.).text_color(rgb(pal::SUB)).child(x.face.clone())))
                .when(!slim, |d| d.child(cell(ends_w).text_right().font_family(mono_font()).child(ends(x))))
                // 狭い欄では、名前と訳を 2 段にして切らない
                .when(slim, |d| d.h(u(42.)))
                .child(
                    grow(150.)
                        .line_height(u(17.))
                        .when(slim, |d| d.child(div().child(x.name.clone())))
                        .child(div().text_color(rgb(pal::SUB)).child(why)),
                )
        });
        Table { head: Some(head), body: div().flex().flex_col().children(body) }
    }

    /// 合うロールの見出し。
    fn hits_head(&self, cx: &mut Context<Self>) -> Div {
        let Some(c) = self.compare.clone() else { return div() };
        let (a, b) =
            c.groups.iter().filter(|g| g.hits > 0).fold((0, 0), |(a, b), g| if g.in_lot { (a + g.hits, b) } else { (a, b + g.hits) });
        let _ = cx;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .px(u(10.))
            .py(u(6.))
            .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child("合うロール"))
            .child(
                div().min_w_0().overflow_hidden().text_ellipsis().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child(
                    format!(
                        "発見ピッチ {} ±{}%・このロットの工程 {a} 本・ほかの設備 {b} 本（押すと、その設備の全部のロール）",
                        mm(c.pitch),
                        num_text(c.tolerance)
                    ),
                ),
            )
    }

    /// 全部の設備の、合うロールだけ（板の通る順。工程ごとに 1 度だけ名前を出す）。
    fn hits_table(&self, w: f32, cx: &mut Context<Self>) -> Table {
        let Some(c) = self.compare.clone() else { return Table::empty() };
        let all: Vec<(&Group, Vec<&Roll>)> = c
            .groups
            .iter()
            .filter(|g| g.hits > 0)
            .map(|g| {
                let mut v: Vec<&Roll> = g.rolls.iter().filter(|r| r.hit).collect();
                v.sort_by(|a, b| a.gap.unwrap_or(0.).abs().total_cmp(&b.gap.unwrap_or(0.).abs()));
                (g, v)
            })
            .collect();
        let w = w / f32::from(u(1.));
        let narrow = w < 760.;
        let names = (wide_of(all.iter().flat_map(|x| x.1.iter().map(|r| r.name.as_str()))) + 16.).min(if narrow { 176. } else { 230. });
        let (issue_w, eq_w, dia_w) = if narrow { (34., 118., 78.) } else { (110., 128., 86.) };
        let dia_w = digits_w(all.iter().flat_map(|x| x.1.iter().map(|r| dia_of(r))), dia_w);
        let plot_w = (w - eq_w - names - 76. - 62. - dia_w - issue_w - 10.).clamp(56., 360.);
        let row = || div().flex().items_center().text_size(u(fs::SM)).border_b_1().border_color(rgb(pal::LINE2));
        let head = row()
            .h(u(28.))
            .bg(rgb(pal::SURFACE_2))
            .text_color(rgb(pal::SUB))
            .child(cell(eq_w).child("工程・設備"))
            .child(cell(names).child("ロール名"))
            .child(cell(76.).child("面・位置"))
            .child(div().flex_none().w(u(plot_w)).text_center().text_size(u(fs::XS)).child(format!(
                "{}±{}%{}",
                if plot_w < 90. { "" } else { "差（" },
                num_text(c.tolerance),
                if plot_w < 90. { "" } else { " の帯）" }
            )))
            .child(cell(62.).text_right().child("差"))
            .child(cell(dia_w).text_right().child("登録の径"))
            .child(cell(issue_w).when(issue_w < 60., |d| d.px(u(2.))).child("点検"));
        let mut d = div().flex().flex_col();
        let mut other = false;
        for (g, rolls) in all {
            if !g.in_lot && !other {
                other = true;
                d = d.child(
                    div()
                        .px(u(8.))
                        .pt(u(10.))
                        .pb(u(3.))
                        .text_size(u(fs::SM))
                        .font_weight(FontWeight::BOLD)
                        .child("ほかの設備（このロットは通っていない）"),
                );
            }
            for (k, x) in rolls.into_iter().enumerate() {
                let id = SharedString::from(format!("calcHit-{}-{}", g.key, x.index));
                let (key, index) = (g.key.clone(), x.index);
                let place = [x.face.as_str(), x.location.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("・");
                d = d.child(
                    row()
                        .id(id.clone())
                        .key_spot(id, Spot::default())
                        .h(u(26.))
                        .cursor_pointer()
                        .when(k == 0, |d| d.border_t_1().border_color(rgb(pal::LINE)))
                        .hover(|s| s.bg(rgb(pal::ACCBG)))
                        .tooltip(tip(detail(x)))
                        .on_click(cx.listener(move |me, _, _, cx| me.show_roll(&key, index, cx)))
                        .child(cell(eq_w).when(k == 0, |d| d.child(self.bare_name(g))))
                        .child(cell(names).font_weight(FontWeight::BOLD).child(x.name.clone()))
                        .child(cell(76.).text_color(rgb(pal::SUB)).child(if place.is_empty() { "―".into() } else { place }))
                        .child(plot(c.tolerance).flex_none().w(u(plot_w)).h_full().children(bar(x, c.tolerance, 10., 7.5)))
                        .child(cell(62.).text_right().font_family(mono_font()).text_color(rgb(pal::OK_INK)).child(gap_text(x.gap)))
                        .child(cell(dia_w).text_right().font_family(mono_font()).child(dia_of(x)))
                        .child(issue_cell(x, issue_w)),
                );
            }
        }
        Table { head: Some(head), body: d }
    }

    /// 全部の設備の合うロールへ（一覧の先頭）。
    pub(super) fn hits_btn(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let c = self.compare.as_ref()?;
        let on = self.roll_sel() == Some(Sel::Hits);
        let count = |lot: bool| c.groups.iter().filter(|g| g.in_lot == lot).map(|g| g.hits).sum::<usize>();
        let (lot, other) = (count(true), count(false));
        Some(
            div()
                .id("calcRollHits")
                .key_spot("calcRollHits", Spot::default().on(on).follow())
                .flex()
                .flex_none()
                .items_center()
                .gap(u(6.))
                .px(u(8.))
                .py(u(3.))
                .mb(u(4.))
                .rounded(u(4.))
                .border_1()
                .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
                .bg(rgb(if on { pal::ACCBG } else { pal::PANE }))
                .hover(|s| s.border_color(rgb(pal::ACC)))
                .cursor_pointer()
                .text_size(u(fs::SM))
                .on_click(cx.listener(|me, _, _, cx| me.pick_roll_sel(Sel::Hits, cx)))
                .child(div().font_weight(FontWeight::BOLD).child("合うロール"))
                .when(!self.rows.is_empty(), |d| d.child(flag(format!("このロット {lot}"), Tone::Ok)))
                .child(flag(format!("{} {other}", if self.rows.is_empty() { "全部の設備" } else { "ほかの設備" }), Tone::Plain)),
        )
    }

    /// 点検の見出し（どこのマスタか・直す場所・CSV）。
    pub(super) fn check_head(&self, w: f32, cx: &mut Context<Self>) -> Div {
        let Some(c) = self.compare.clone() else { return div() };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_x(u(10.))
            .gap_y(u(4.))
            .px(u(10.))
            .py(u(6.))
            .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child("マスタの点検"))
            .child(
                div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(
                    if w / f32::from(u(1.)) < 760. {
                        format!("{} 本のうち {} 本・直すのは LotScope", c.total, c.fix + c.look)
                    } else {
                        format!("{} 本のうち {} 本に知らせ・{}（直すのは LotScope）", c.total, c.fix + c.look, c.source)
                    },
                ),
            )
            .child(div().flex_1())
            .child(btn_link("calcCheckCsv", "CSV で保存").on_click(cx.listener(|me, _, w, cx| me.save_check_csv(w, cx))))
    }

    fn save_check_csv(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(c) = self.compare.clone() else { return };
        let head = ["段", "知らせ", "設備", "登録番号", "ロール名", "接触面", "入出位置", "ロール径MAX", "ロール径MIN", "備考", "訳"];
        let mut rows: Vec<Vec<String>> = vec![head.map(String::from).to_vec()];
        for (g, x) in c.suspects() {
            for i in &x.issues {
                let step = if i.fix { "直す" } else { "確かめる" };
                rows.push(
                    [step, &i.label, &g.equipment, &x.id, &x.name, &x.face, &x.location, &x.max, &x.min, &x.note, &i.why]
                        .map(String::from)
                        .to_vec(),
                );
            }
        }
        crate::save::save_file("ロールマスタの点検.csv", dt_core::text::csv(&rows), window, cx);
    }

    /// 右の中身: 選んだ工程の見出しと表（か、点検）。
    fn roll_detail(&self, w: f32, table_w: f32, cx: &mut Context<Self>) -> (Div, Table) {
        let Some(c) = self.compare.clone() else { return (div(), Table::empty()) };
        match self.roll_sel() {
            Some(Sel::Check) => (self.check_head(w, cx), self.check_table(table_w, cx)),
            Some(Sel::Hits) => (self.hits_head(cx), self.hits_table(table_w, cx)),
            Some(Sel::Group(k)) => match c.groups.iter().find(|g| g.key == k) {
                Some(g) => (self.roll_head(g, w, cx), self.roll_table(g, table_w, cx)),
                None => (div(), Table::note("板厚を入れると、この工程のロールマスタと比べます".into())),
            },
            None => (div(), Table::empty()),
        }
    }

    /// 選んだ物の見出しと表（行だけを送る。列の見出しは残す）。
    pub(super) fn boxed_detail(&self, w: f32, window_h: f32, cx: &mut Context<Self>) -> AnyElement {
        // 表は、送る棒の分を除いた幅に並べる（端の点検の札に棒が重ならない）
        let (gut, bar) = crate::widgets::vbar_auto(&self.rolls_y);
        let (head, table) = self.roll_detail(w, w - f32::from(gut), cx);
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(head)
            .children(table.head.map(|h| div().flex_none().pr(gut).bg(rgb(pal::SURFACE_2)).child(h)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(div().id("calcRolls").size_full().pr(gut).overflow_y_scroll().track_scroll(&self.rolls_y).child(table.body))
                    .children(bar),
            )
            // 工程の表も開いている低い窓では、下の中身を省いて、ロールの行を残す（訳は行に指を乗せて読める）
            .children(if super::pitch::table_open(cx) && window_h < 900. { None } else { self.roll_card() })
            .into_any_element()
    }

    /// 選んだロール 1 本の、入力との比べと登録の中身・点検の訳（指を乗せなくても読める）。
    fn roll_card(&self) -> Option<Div> {
        let c = self.compare.clone()?;
        let Some(Sel::Group(k)) = self.roll_sel() else { return None };
        let g = c.groups.iter().find(|g| g.key == k)?;
        let x = self.shown_roll(g)?;
        let part = |label: &'static str, v: String| {
            div()
                .flex()
                .items_baseline()
                .gap(u(5.))
                .whitespace_nowrap()
                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(label))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(v))
        };
        let inside = x.location == "入側";
        let pitch = if inside { g.pitch_in } else { g.pitch_out };
        let dia = format!("φ{}", dia_of(x));
        let dia_w = digits_w([&dia], 100.);
        let fields = [
            ("面", &x.face),
            ("位置", &x.location),
            ("本数", &x.count),
            ("材質", &x.material),
            ("硬度", &x.hardness),
            ("使用条件", &x.condition),
            ("基準番号", &x.reference),
            ("備考", &x.note),
        ];
        // 発見の所と板厚が違う工程だけ、この工程に戻したピッチも並べる
        let both = (pitch - c.pitch).abs() > 0.05;
        let num = |t: String, w: f32, ink: u32| {
            div().w(u(w)).flex_none().text_right().font_family(mono_font()).font_weight(FontWeight::BOLD).text_color(rgb(ink)).child(t)
        };
        let small =
            |t: &'static str, w: f32| div().w(u(w)).flex_none().text_right().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(t);
        let two = |label: &'static str, seen: String, here: String, d: String, ink: u32| {
            div()
                .flex()
                .items_baseline()
                .whitespace_nowrap()
                .child(div().w(u(36.)).flex_none().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(label))
                .child(num(seen, 96., ink))
                .when(both, |r| r.child(num(here, 110., ink)))
                .child(num(d, dia_w, ink))
        };
        let ink = if x.hit { pal::OK_INK } else { pal::TXT };
        Some(
            div()
                .flex()
                .flex_none()
                .gap(u(18.))
                .px(u(12.))
                .py(u(10.))
                .border_t_2()
                .border_color(rgb(if x.hit { pal::OK } else { pal::LINE }))
                .bg(rgb(pal::SURFACE_2))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap(u(5.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child(x.name.clone()))
                                .child(if x.hit {
                                    flag("合う", Tone::Ok)
                                } else {
                                    flag(format!("差 {}", gap_text(x.gap)), Tone::Plain)
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .child(small("", 36.))
                                .child(small("見えるピッチ", 96.))
                                .when(both, |r| r.child(small("この工程のピッチ", 110.)))
                                .child(small("径", dia_w)),
                        )
                        .child(two("入力", mm(c.pitch), mm(pitch), format!("φ{}", mm(pitch / std::f64::consts::PI)), pal::TXT))
                        .child(two(
                            "登録",
                            range_text(x.seen_low, x.seen_high),
                            range_text(x.low.map(|l| pitch * (1. + l / 100.)), x.high.map(|h| pitch * (1. + h / 100.))),
                            dia.clone(),
                            ink,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(u(5.))
                        .pt(u(3.))
                        .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!("マスタの登録（番号 {}）", x.id)))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(u(14.))
                                .gap_y(u(3.))
                                .children(fields.into_iter().filter(|f| !f.1.is_empty()).map(|(k, v)| part(k, v.clone()))),
                        )
                        .child(if x.issues.is_empty() {
                            div().text_size(u(fs::SM)).text_color(rgb(pal::OK_INK)).child("✓ 登録におかしい所はありません")
                        } else {
                            div().flex().flex_col().gap(u(3.)).children(x.issues.iter().map(|i| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(6.))
                                    .text_size(u(fs::SM))
                                    .child(issue_flag(i, &i.label))
                                    .child(div().min_w_0().child(i.why.clone()))
                            }))
                        }),
                ),
        )
    }
}

/// 行の字の説明（登録の全部の欄と、点検の訳）。
fn detail(x: &Roll) -> String {
    let mut v = vec![format!("{}（登録番号 {}）", x.name, x.id)];
    for (k, t) in [
        ("径 MAX", &x.max),
        ("径 MIN", &x.min),
        ("接触面", &x.face),
        ("入出位置", &x.location),
        ("本数", &x.count),
        ("材質", &x.material),
        ("硬度", &x.hardness),
        ("使用条件", &x.condition),
        ("基準番号", &x.reference),
        ("備考", &x.note),
    ] {
        if !t.is_empty() {
            v.push(format!("{k}: {t}"));
        }
    }
    v.extend(x.issues.iter().map(|i| format!("⚠ {}: {}", if i.fix { "直す" } else { "確かめる" }, i.why)));
    v.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(no: &str, hits: usize, near: f64) -> Group {
        Group { key: no.into(), no: no.into(), in_lot: true, hits, near: Some(near), rolls: vec![Roll::default()], ..Default::default() }
    }

    #[test]
    fn starts_at_the_nearest_process_with_a_fitting_roll() {
        let lead = |gs: Vec<Group>, f| Compare { groups: gs, ..Default::default() }.lead(f).map(|g| g.no.clone());
        assert_eq!(lead(vec![g("1", 1, 0.), g("2", 0, 9.), g("3", 2, 0.)], Some(3)).as_deref(), Some("3"), "発見設備に合うロールがある");
        assert_eq!(lead(vec![g("1", 1, 0.), g("2", 0, 9.), g("3", 2, 0.)], Some(2)).as_deref(), Some("1"), "発見の手前へ遡る");
        assert_eq!(lead(vec![g("1", 0, 40.), g("2", 0, -9.)], Some(2)).as_deref(), Some("2"), "どこにも無ければ差の小さい工程");
        assert_eq!(lead(vec![], None), None);
    }

    #[test]
    fn gaps_read_the_same_everywhere() {
        assert_eq!([None, Some(0.0), Some(3.21), Some(-64.0), Some(260.4)].map(gap_text), ["―", "0%", "+3.2%", "-64.0%", "+260%"]);
        assert_eq!((pos(0.0, 20.0), pos(-20.0, 20.0), pos(99.0, 20.0)), (0.5, 0.0, 1.0));
        assert_eq!(range_text(Some(534.07), Some(628.3)), "534〜628");
    }
}
