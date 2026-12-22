//! 工程の表の列の幅: 中の字と見出しを測って、横に送らずに全部の列が見える幅に詰める。
//!
//! 欄に入る幅に合わせて、ゆったり（余白 6px・日時は秒まで）から順に試し、入った所で止める（`STEPS`）。字を小さくはしない。
//! 詰めるのは、余白・日時の書き方（秒 → 年の順に省く。全部の字は指すと出る）・長い見出し（「作業後」を下の段へ など）・自動の印だけ。
//! 余りは列の幅に応じて配る（`ROOMY` 倍まで。広い窓で値どうしが離れて行を追いにくくならないように）。
//! 候補ロールの列は、いちばん長い名前が入る幅を先に取り、残りも全部使う。
//! 利用者が列を足して、いちばん詰めても入らないときだけ横に送る。

use super::data::{self, Col, Kind, Row};
use super::{CalcMode, CalcView};
use crate::theme::fs;
use crate::widgets::{Face, Ruler};
use gpui::Window;

/// 書き方の段（後ろほど詰める）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// 欄の左右の余白
    pub pad: f32,
    pub date: DateForm,
    /// 長い見出しを縮める（「作業後」は下の段へ・「入側」「出側」は「入」「出」）
    pub brief_head: bool,
    /// 自動の値の印
    pub auto_mark: &'static str,
}

/// 作業日の書き方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateForm {
    /// 26/09/17 17:16:31
    Full,
    /// 26/09/17 17:16
    Minutes,
    /// 09/17 17:16
    NoYear,
}

pub const STEPS: [Step; 6] = [
    Step { pad: 6., date: DateForm::Full, brief_head: false, auto_mark: "自動" },
    Step { pad: 4., date: DateForm::Full, brief_head: false, auto_mark: "自動" },
    Step { pad: 4., date: DateForm::Minutes, brief_head: false, auto_mark: "自動" },
    Step { pad: 3., date: DateForm::NoYear, brief_head: true, auto_mark: "自動" },
    Step { pad: 3., date: DateForm::NoYear, brief_head: true, auto_mark: "自" },
    Step { pad: 2., date: DateForm::NoYear, brief_head: true, auto_mark: "自" },
];

/// 余りを配る上限（要る幅の何倍まで）。
const ROOMY: f32 = 1.3;
/// 欄の中の物どうしの間・札の左右（枠を含む）・列の境の線と端数。
pub const GAP: f32 = 3.;
const FLAG: f32 = 10.;
const EDGE: f32 = 2.;
/// 作業日の左右に足す余白（地の色が違う欄の数と隣り合うため）。
pub const DATE_PAD: f32 = 2.;
/// 候補ロールの札の左右（枠を含む）・札と「ほか n 本」の間。
const CHIP: f32 = 12.;
pub const CHIP_GAP: f32 = 4.;
/// 直す欄がいちばん狭くても要る幅・候補ロールの列をいちばん詰めたときの幅（名前は「…」。全部は指すと出る）。
const EDIT_MIN: f32 = 40.;
const CANDS_MIN: f32 = 150.;

/// 列の幅と書き方。
#[derive(Clone, Debug)]
pub struct Fit {
    pub step: Step,
    /// 列の幅（列の並びの順）
    pub w: Vec<(&'static str, f32)>,
    /// いちばん詰めても入らない（横に送る）
    pub over: bool,
}

impl Fit {
    pub fn w(&self, key: &str) -> f32 {
        self.w.iter().find(|x| x.0 == key).map_or(60., |x| x.1)
    }

    pub fn sum(&self, cols: &[&'static Col]) -> f32 {
        cols.iter().map(|c| self.w(c.key)).sum()
    }
}

/// 見出しの 2 段（名前・単位）。
pub fn head_text(c: &Col, step: &Step) -> (String, String) {
    if step.brief_head {
        if let Some(rest) = c.name.strip_prefix("作業後") {
            return (rest.into(), format!("作業後 {}", c.unit));
        }
        // 入側・出側は「入」「出」（下の流れの図と同じ書き方）
        return (c.name.replacen("入側", "入", 1).replacen("出側", "出", 1), c.unit.into());
    }
    (c.name.into(), c.unit.into())
}

/// 作業日を書き方に合わせて縮める（形が違う字はそのまま）。
pub fn date_text(s: &str, form: DateForm) -> String {
    let shape =
        |t: &str, sep: char| t.split(sep).count() == 3 && t.split(sep).all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    let Some((d, t)) = s.split_once(' ').filter(|(d, t)| shape(d, '/') && shape(t, ':')) else { return s.into() };
    let hm = t.rsplit_once(':').map_or(t, |x| x.0);
    match form {
        DateForm::Full => s.into(),
        DateForm::Minutes => format!("{d} {hm}"),
        DateForm::NoYear => format!("{} {hm}", d.split_once('/').map_or(d, |x| x.1)),
    }
}

/// 余りを配る: 幅に応じて `ROOMY` 倍まで。伸びる列（stretch）があれば、残りは全部そこへ。
fn spread(needs: &[f32], stretch: Option<usize>, avail: f32) -> Vec<f32> {
    let sum: f32 = needs.iter().sum();
    let grow = (avail / sum.max(1.)).clamp(1., ROOMY);
    // 端数は次の列へ送る（列の境が px に載り、右の端もそろう）
    let (mut at, mut edge) = (0., 0.);
    let mut w: Vec<f32> = needs
        .iter()
        .map(|n| {
            at += n * grow;
            let w = (at - edge + 0.01_f32).floor();
            edge += w;
            w
        })
        .collect();
    if let Some(i) = stretch {
        w[i] += (avail - w.iter().sum::<f32>()).max(0.).floor();
    }
    w
}

/// 段を順に試し、入った段と幅を返す（入らなければ、いちばん詰めた段で、横に送る）。
fn settle(needs: &dyn Fn(usize) -> Vec<f32>, stretch: Option<usize>, stretch_min: f32, avail: f32) -> (usize, Vec<f32>, bool) {
    let mut last = vec![];
    for i in 0..STEPS.len() {
        last = needs(i);
        if last.iter().sum::<f32>() <= avail {
            return (i, spread(&last, stretch, avail), false);
        }
    }
    // 候補ロールの名前を「…」で省けば入るなら、そうする（横に送るより、答えが見えたままの方がよい）
    if let Some(i) = stretch {
        let rest: f32 = last.iter().sum::<f32>() - last[i];
        if avail - rest >= stretch_min {
            last[i] = (avail - rest).floor();
            return (STEPS.len() - 1, last, false);
        }
    }
    (STEPS.len() - 1, last, true)
}

impl CalcView {
    /// いまの列・行・欄の幅 avail で、列の幅と書き方を決める。
    pub(super) fn fit(&mut self, cols: &[&'static Col], found_no: Option<i64>, avail: f32, window: &mut Window) -> Fit {
        let mut ruler = std::mem::take(&mut self.ruler);
        let rows: Vec<(&Row, Option<serde_json::Value>)> = self.rows.iter().map(|r| (r, self.result_of(r))).collect();
        // 段で変わらない中身の幅は 1 度だけ測る（段で変わるのは、余白・日時・見出し・自動の印）
        // 幅は画面の画素にそろえる（拡大 125% などで列ごとに端数が丸められると、固定した列の手前に白い筋が残る）
        let dot = window.scale_factor();
        let table: Vec<Vec<f32>> = STEPS
            .iter()
            .map(|s| cols.iter().map(|c| (need(c, s, &rows, found_no, self.mode, &mut ruler, window) * dot).ceil()).collect())
            .collect();
        self.ruler = ruler;
        let stretch = cols.iter().position(|c| c.kind == Kind::Cands);
        let (i, w, over) = settle(&|i| table[i].clone(), stretch, CANDS_MIN * dot, (avail * dot).floor());
        Fit { step: STEPS[i], w: cols.iter().map(|c| c.key).zip(w.into_iter().map(|w| w / dot)).collect(), over }
    }
}

/// 列に要る幅（見出しと、いちばん長い中身）。
fn need(
    c: &Col,
    s: &Step,
    rows: &[(&Row, Option<serde_json::Value>)],
    found_no: Option<i64>,
    mode: CalcMode,
    ruler: &mut Ruler,
    window: &mut Window,
) -> f32 {
    let (name, unit) = head_text(c, s);
    let mut most = ruler.width(&name, Face::Bold, fs::SM, window).max(ruler.width(&unit, Face::Ui, fs::XS, window));
    for (row, p) in rows {
        let p = p.as_ref();
        let auto = data::auto_col(c.key).and_then(|a| data::auto_value(a, row, p).map(|v| data::auto_text(a, &v)));
        let mark = if auto.is_some() { ruler.width(s.auto_mark, Face::Bold, fs::XS, window) + GAP } else { 0. };
        let own = || data::text(row.get(c.key));
        let w = match c.kind {
            Kind::No | Kind::Num => mark + ruler.width(&auto.unwrap_or_else(own), Face::Mono, fs::SM, window),
            Kind::ReadOnly => ruler.width(&date_text(&own(), s.date), Face::Mono, fs::SM, window) + DATE_PAD * 2.,
            Kind::Text => {
                let tag = row_tag(row, found_no).map_or(0., |t| GAP * 2. + ruler.width(t, Face::Bold, fs::XS, window) + FLAG);
                ruler.width(&own(), Face::Bold, fs::SM, window) + tag
            }
            Kind::Select(_, blank) => {
                let v = auto.unwrap_or_else(own);
                let v = if v.is_empty() { blank.to_string() } else { v };
                mark + ruler.width(&v, Face::Ui, fs::SM, window) + GAP + ruler.width("▾", Face::Ui, fs::XS, window)
            }
            Kind::Match => p.and_then(data::match_of).map_or(0., |m| ruler.width(m.0, Face::Bold, fs::XS, window) + FLAG),
            Kind::Cands => {
                let cs = p.map(data::cand_texts).unwrap_or_default();
                let more = cs.len().saturating_sub(1);
                let more = if more > 0 { CHIP_GAP + ruler.width(&more_text(more, s), Face::Ui, fs::XS, window) } else { 0. };
                cs.first().map_or(0., |c| ruler.width(c, Face::Ui, fs::XS, window) + CHIP + more)
            }
            Kind::HeadTail | Kind::Calc(None) => p.map_or(0., |p| ruler.width(&data::calc_text(c, p), Face::Bold, fs::SM, window)),
            Kind::Calc(Some(_)) => p.map_or(0., |p| ruler.width(&data::calc_text(c, p), Face::Mono, fs::SM, window)),
        };
        most = most.max(w);
    }
    debug_assert!(data::groups(mode).iter().any(|g| g.keys.contains(&c.key)));
    let w = (most + s.pad * 2. + EDGE).ceil();
    if c.kind == Kind::Num {
        w.max(EDIT_MIN)
    } else {
        w
    }
}

/// 候補ロールの、札に出さない残りの本数。
pub fn more_text(n: usize, step: &Step) -> String {
    if step.brief_head {
        format!("+{n}")
    } else {
        format!("ほか {n} 本")
    }
}

/// 設備の欄に添える札（発見設備・未実績）。
pub fn row_tag(row: &Row, found_no: Option<i64>) -> Option<&'static str> {
    if found_no.is_some_and(|n| data::text(row.get("no")) == n.to_string()) && data::has_result(row) {
        return Some("発見");
    }
    (!data::has_result(row) && !data::text(row.get("equipment")).trim().is_empty()).then_some("未実績")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_shorten_only_when_the_form_is_known() {
        let s = "26/09/17 17:16:31";
        assert_eq!(date_text(s, DateForm::Full), s);
        assert_eq!(date_text(s, DateForm::Minutes), "26/09/17 17:16");
        assert_eq!(date_text(s, DateForm::NoYear), "09/17 17:16");
        for odd in ["", "2026/09/17", "予定 09/17", "26/09/17 17:16"] {
            assert_eq!(date_text(odd, DateForm::NoYear), odd);
        }
    }

    #[test]
    fn long_heads_shorten_when_tight() {
        let head = |k: &str, i: usize| head_text(data::col(k).unwrap(), &STEPS[i]);
        assert_eq!(head("weight", 0), ("作業後重量".into(), "kg".into()));
        assert_eq!(head("weight", 4), ("重量".into(), "作業後 kg".into()));
        assert_eq!(head("pitch_in_mm", 4), ("入ピッチ".into(), "mm".into()));
        assert_eq!(head("diameter_in_mm", 4), ("入径".into(), "mm".into()));
        assert_eq!(head("thickness", 4), ("板厚".into(), "mm".into()));
    }

    #[test]
    fn the_first_step_that_fits_is_used_and_never_overflows() {
        let needs = |i: usize| vec![[120., 100., 90., 80., 70., 60.][i]; 10];
        for avail in [600., 700., 899., 900., 1000., 1200., 1500., 4000.] {
            let (i, w, over) = settle(&needs, None, 0., avail);
            assert!(!over && w.iter().sum::<f32>() <= avail, "{avail}: 段 {i}");
            assert!(w.iter().all(|x| *x >= needs(i)[0]), "要る幅より狭くしない");
            assert!(w.iter().all(|x| *x <= needs(i)[0] * ROOMY + 1.), "広げすぎない");
        }
        assert_eq!(settle(&needs, None, 0., 1200.).0, 0);
        assert_eq!(settle(&needs, None, 0., 1199.).0, 1);
        assert!(settle(&needs, None, 0., 599.).2, "いちばん詰めても入らなければ横に送る");
        // 候補ロールの列は残りを全部使う
        let (_, w, _) = settle(&needs, Some(9), 0., 4000.);
        assert_eq!(w.iter().sum::<f32>(), 4000.);
        // 入らないときは、候補ロールの列だけを縮めて横送りを避ける（下限まで）
        let wide = |i: usize| [needs(i), vec![400.]].concat();
        let (_, w, over) = settle(&wide, Some(10), CANDS_MIN, 800.);
        assert!(!over && w[10] == 200. && w[..10].iter().all(|x| *x == 60.));
        assert!(settle(&wide, Some(10), CANDS_MIN, 740.).2);
    }
}
