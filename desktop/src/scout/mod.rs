//! 新しいロットの下見: 人が開く前に、気をつけて見た方がよいロットと、その理由を拾う（画面では「気づき」）。
//!
//! 拾う物は 3 つ。どれも、押せば元の画面（ロット比較・ピッチ候補・MAP）で確かめられる:
//! - 続き（Lane）: 同じ面・同じ幅位置（板の中央から）に、このロットまで 3 ロット以上続く欠陥。拾い方は「幅位置の推移」の筋（posmap::streaks）と同じで、
//!   そこから、たまたまでも起きる弱い筋を落とす（`Bars::lane`）
//! - ピッチ（Pitch）: 等間隔に並ぶ欠陥の列。「ピッチ候補」（analysis::find_pitches）の既定の条件で見つかる列のうち、
//!   たまたま並ぶ見込みがごく小さい物（`Bars::pitch`）
//! - 多い（Many）: 検査長 1 km あたりの数が、同じ設備の前のロットのふだん（真ん中の値）よりずっと多い
//!
//! 決めたこと:
//! - 空振りを少なくする。札が多いと、だれも見なくなる。基準（`Bars`）は、作り物のロットで空振りと見落としを数えて決めた
//!   （`bench.rs`・`examples/scoutbench.rs`。実データのフォルダと、この PC の「要注意」の印でも同じ物差しで測れる）
//! - 前からずっとある筋（見ている範囲の始めから続く物。検査計の癖・端のこすれ など）は出さない。始まりが見えた物だけを出す
//! - 原因は言わない。数で言えること（どこに・いくつ・ふだんの何倍）だけを言う
//! - 多量・上限（記録落ち）のロットは前から赤い札があるので、ここでは重ねて言わない
//!
//! 読むのは、同じ設備の前の `BACK` ロットまで。ロット表と同じ覚え（lotstore）を使うので、1 度読んだロットは読み直さない。
//! 答えも同じ覚えに残す（ロットのファイルが変われば作り直す）。共有フォルダをふさがないよう、`AT_ONCE` ロットずつ読む。

pub mod bench;

use crate::analysis::{find_pitches, Defect, PitchCond};
use crate::app::App;
use crate::lot::name_of;
use crate::place::At;
use crate::posmap::{self, Pick};
use crate::pyfmt::round_to;
use crate::{lotlist, lotstore};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 比べる前のロットの数（多くても）と、さかのぼる日数。
pub const BACK: usize = 30;
const DAYS: u64 = 45;
/// 共有から 1 度に読むロットの数（画面の読みの邪魔をしない）。
const AT_ONCE: usize = 4;
/// 筋を見る升目の幅（mm。「幅位置の推移」の既定と同じ）。
const STEP: f64 = 20.0;
/// 1 ロットに出す続きの数。
const LANES: usize = 2;
/// 探すピッチの上限（m。圧延で伸びた後のロールの周期まで。これより長い等間隔は、ロールの周期とは見ない）。
const PITCH_MAX: f64 = 30.0;

/// 札を出す基準。
#[derive(Clone, Copy, Debug)]
pub struct Bars {
    /// 続き: 「ふだんの密度で、たまたまこれだけ集まる見込み」の桁の合計（1 ロット分は `LOT_CAP` 桁まで・`LOT_COST` 桁を引く）
    pub lane: f64,
    /// ピッチ: たまたま同じ列ができる見込みの数の上限（10 の何乗か）
    pub pitch: f64,
    /// 多い: ふだんの何倍か（全体・分類ごと）
    pub ratio: f64,
    pub kind_ratio: f64,
    /// 多い: 前のロットのうち、これより多かった割合の上限
    pub rank: f64,
    /// 多い: 少なくともこの件数
    pub least: i64,
    /// 多い: 比べるのに要る前のロットの数
    pub base: usize,
}

pub const BARS: Bars = Bars { lane: 8.0, pitch: -4.0, ratio: 4.0, kind_ratio: 5.0, rank: 0.05, least: 20, base: 8 };
const LOT_CAP: f64 = 4.0;
const LOT_COST: f64 = 1.0;

/// 1 つのロットの、見るのに要る物。
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub path: String,
    pub pos: Option<posmap::Lot>,
    /// 検査長（m）
    pub len_m: Option<f64>,
}

impl Look {
    fn count(&self, kind: Option<&str>) -> Option<i64> {
        let p = self.pos.as_ref()?;
        Some(p.cells.iter().filter(|c| kind.is_none_or(|k| p.kinds.get(c.1).is_some_and(|x| x.name == k))).map(|c| c.3).sum())
    }
    /// 1 km あたりの数（検査長が無い・短すぎるロットは比べない）
    fn per_km(&self, n: f64) -> Option<f64> {
        self.len_m.filter(|m| *m >= 50.0).map(|len| n * 1000.0 / len)
    }
    /// 広く出ている分の 1 km あたりの数: 面と幅 100 mm で区切り、いちばん多い 1 か所を除いて数える
    /// （1 か所に固まった欠陥はどのロットにもときどきあり、それだけで「ふだんより多い」と言わない）
    fn spread(&self, kind: Option<&str>) -> Option<f64> {
        let p = self.pos.as_ref()?;
        let mut by: BTreeMap<(i64, i64), i64> = BTreeMap::new();
        for c in p.cells.iter().filter(|c| kind.is_none_or(|k| p.kinds.get(c.1).is_some_and(|x| x.name == k))) {
            *by.entry((c.0, (c.2 as f64 * posmap::FINE / 100.0).floor() as i64)).or_default() += c.3;
        }
        self.per_km((by.values().sum::<i64>() - by.values().max().unwrap_or(&0)) as f64)
    }
}

/// 気づき 1 つ。
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// 続き: 面（0 表・1 裏）・幅位置（板の中央から mm。負は OS の側）・続いたロットの数・主な分類・前のロット（比べる相手）・始まったロット・始まる前の（ロットの数, 件数）
    Lane { side: i64, x0: f64, x1: f64, lots: usize, kind: Option<String>, prev: String, first: String, before: (usize, i64) },
    /// ピッチ: 面・幅位置（OS から mm。MAP・ピッチ候補と同じ）・間隔（m）・個数・始まりの長さ位置（m）
    Pitch { side: i64, x: f64, pitch: f64, n: usize, y0: f64 },
    /// 多い: 分類（None は全体）・件数・1 km あたり・ふだん・比べたロットの数
    Many { kind: Option<String>, n: i64, rate: f64, usual: f64, base: usize },
}

fn face(side: i64) -> &'static str {
    ["表", "裏"][(side == 1) as usize]
}

/// 倍率の言葉（10 倍までは小数を付けず、ふだんがほぼ 0 のときは倍で言わない）。
fn times(rate: f64, usual: f64) -> Option<String> {
    let t = rate / usual;
    (usual > 0.0 && t < 100.0).then(|| format!("{} 倍", t.round()))
}

fn per_km(v: f64) -> String {
    if v >= 10.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

impl Found {
    /// 短い言葉（木の行の札）。
    pub fn short(&self) -> String {
        match self {
            Found::Lane { lots, .. } => format!("{lots} ロット続く"),
            Found::Pitch { pitch, .. } => format!("ピッチ {pitch:.2}m"),
            Found::Many { kind, rate, usual, .. } => {
                let k = kind.as_deref().unwrap_or("欠陥");
                times(*rate, *usual).map_or_else(|| format!("{k} 急増"), |t| format!("{k} {t}"))
            }
        }
    }

    /// 1 行の文（どこに・何が・いくつ）。
    pub fn text(&self) -> String {
        match self {
            Found::Lane { side, x0, x1, lots, kind, .. } => {
                format!("{} {} {}が {lots} ロット続く", face(*side), posmap::across(*x0, *x1), kind.as_deref().unwrap_or("欠陥"))
            }
            Found::Pitch { side, x, pitch, n, .. } => format!("{} {x:.0}mm に {pitch:.3}m 間隔で {n} 個", face(*side)),
            Found::Many { kind, rate, usual, .. } => {
                let k = kind.as_deref().unwrap_or("欠陥");
                match times(*rate, *usual) {
                    Some(t) => format!("{k}がふだんの {t}（1km に {} 件）", per_km(*rate)),
                    None => format!("ふだんほぼ無い{k}が 1km に {} 件", per_km(*rate)),
                }
            }
        }
    }

    /// なぜ出したか（指したときの説明）。
    pub fn why(&self) -> String {
        match self {
            Found::Lane { first, lots, before: (k, n), .. } => {
                let (d, t) = crate::lot::lot_dt(&name_of(Path::new(first)));
                let held = if *n == 0 { "出ていません".to_string() } else { format!("合わせて {n} 件だけです") };
                format!(
                    "同じ面・同じ幅位置に、{d} {} のロットから {lots} ロットに出ています（その前の {k} ロットには{held}）",
                    t.get(..5).unwrap_or("")
                )
            }
            Found::Pitch { y0, .. } => {
                format!("長さ {y0:.1}m から等間隔に並んでいます（たまたま並んだとは考えにくい列だけを出しています）")
            }
            Found::Many { n, rate, usual, base, .. } => format!(
                "このロットは {n} 件・1km あたり {} 件。同じ設備の前の {base} ロットの真ん中は {} 件",
                per_km(*rate),
                per_km(*usual)
            ),
        }
    }

    pub fn json(&self) -> Value {
        let mut v = match self {
            Found::Lane { side, x0, x1, lots, prev, first, .. } => {
                json!({"what": "lane", "side": side, "x0": x0, "x1": x1, "lots": lots, "prev": prev, "first": first})
            }
            Found::Pitch { side, x, pitch, n, y0 } => json!({"what": "pitch", "side": side, "x": x, "pitch": pitch, "n": n, "y0": y0}),
            Found::Many { n, rate, usual, base, .. } => json!({"what": "many", "n": n, "rate": rate, "usual": usual, "base": base}),
        };
        (v["short"], v["text"], v["why"]) = (json!(self.short()), json!(self.text()), json!(self.why()));
        v
    }
}

/// 平均 mean のポアソン分布で n 件以上になる見込みの、桁（−log10）。
fn rarity(n: i64, mean: f64) -> f64 {
    if n <= 0 || n as f64 <= mean {
        return 0.0;
    }
    let ln_first = -mean + n as f64 * mean.ln() - (1..=n).map(|k| (k as f64).ln()).sum::<f64>();
    // 残りの項は前の項の mean/(k+1) 倍ずつ
    let (mut sum, mut term, mut k) = (1.0, 1.0, n);
    while term > 1e-9 {
        k += 1;
        term *= mean / k as f64;
        sum += term;
    }
    -(ln_first + sum.ln()) / std::f64::consts::LN_10
}

/// 前のロット（古い順）と、見るロット。
pub fn look(prior: &[Look], me: &Look, spots: &[At], bars: &Bars) -> Vec<Found> {
    let mut out = lanes(prior, me, bars);
    out.extend(pitch(me, spots, bars));
    out.extend(many(prior, me, bars));
    out
}

fn lanes(prior: &[Look], me: &Look, bars: &Bars) -> Vec<Found> {
    let Some(mine) = &me.pos else { return vec![] };
    let all: Vec<Option<posmap::Lot>> = prior.iter().chain([me]).map(|l| l.pos.clone()).collect();
    let path = |r: usize| prior.get(r).map_or(&me.path, |l| &l.path).clone();
    let mut got: Vec<(f64, Found)> = vec![];
    for side in [0, 1] {
        // 全部の分類をまとめてと、分類ごと（ほかの分類に埋もれた筋も拾う）
        for kind in std::iter::once(None).chain(mine.kinds.iter().map(|k| Some(k.name.clone()))) {
            let g = posmap::grid(&all, &Pick { side: Some(side), kind: kind.clone(), wide: None }, STEP);
            for s in posmap::streaks(&g).into_iter().filter(|s| s.open) {
                // 見ている範囲の始めから続く物は、いつ始まったか分からない（ふだんからある物）
                if s.from <= 1 {
                    continue;
                }
                let (c0, c1) = (g.col(s.x0).round() as usize, (g.col(s.x1).round() as usize).min(g.cols));
                let wide = (c1 - c0) as f64;
                let inside = |r: usize| g.rows[r][c0..c1].iter().sum::<i64>();
                let total = |r: usize| g.rows[r].iter().sum::<i64>() as f64;
                // 始まる前の、この幅位置のふだん: 数と、そのロットの全部に占める割合（端のように、いつも多い所を割り引く。
                // 欠陥の多いロットでは、そういう所の数も一緒に増えるので、割合でも見る）
                let held = (0..s.from).map(inside).sum::<i64>() as f64;
                let (before, share) = (held / s.from as f64, (held + 1.0) / ((0..s.from).map(total).sum::<f64>() + g.cols as f64 / wide));
                let sure: f64 = (s.from..=s.to)
                    .map(|r| {
                        let n = inside(r);
                        let rest = (total(r) - n as f64) / (g.cols as f64 - wide).max(1.0) * wide;
                        // たまたまでも 1 ロットに 0.4 桁ほどは付くので、`LOT_COST` 桁を引く（弱い筋が長いだけで基準を越えない）
                        rarity(n, rest.max(before).max(share * total(r)).max(0.02)).min(LOT_CAP) - LOT_COST
                    })
                    .sum();
                if sure < bars.lane {
                    continue;
                }
                let prev = (s.from..s.to).rev().find(|&r| inside(r) > 0).unwrap_or(s.from);
                let name = kind.clone().or_else(|| main_kind(mine, side, s.x0, s.x1));
                let before = (all[..s.from].iter().flatten().count(), held as i64);
                let f = Found::Lane { side, x0: s.x0, x1: s.x1, lots: s.lots, kind: name, prev: path(prev), first: path(s.from), before };
                // 同じ所（隣の升目を含む）は、確からしい方だけ
                let same = |o: &Found| matches!(o, Found::Lane { side: a, x0, x1, .. } if *a == side && *x0 <= s.x1 && s.x0 <= *x1);
                match got.iter_mut().find(|(_, o)| same(o)) {
                    Some(o) if o.0 >= sure => {}
                    Some(o) => *o = (sure, f),
                    None => got.push((sure, f)),
                }
            }
        }
    }
    got.sort_by(|a, b| b.0.total_cmp(&a.0));
    got.into_iter().take(LANES).map(|x| x.1).collect()
}

/// その幅位置の欠陥の 6 割以上を占める分類。
fn main_kind(l: &posmap::Lot, side: i64, x0: f64, x1: f64) -> Option<String> {
    let mut by: BTreeMap<usize, i64> = BTreeMap::new();
    for c in l.cells.iter().filter(|c| c.0 == side && (x0..x1).contains(&(c.2 as f64 * posmap::FINE))) {
        *by.entry(c.1).or_default() += c.3;
    }
    let all: i64 = by.values().sum();
    let (k, n) = by.into_iter().max_by_key(|x| x.1)?;
    (n * 10 >= all * 6).then(|| l.kinds.get(k).map(|k| k.name.clone())).flatten()
}

fn pitch(me: &Look, spots: &[At], bars: &Bars) -> Option<Found> {
    // 条件は画面の「ピッチ候補」の既定と同じ（押して開いたとき、同じ列がある）
    let c = PitchCond { tol: 5.0, ytol: 0.03, min_n: 3, pmin: 0.1, pmax: Some(PITCH_MAX), skip: 0 };
    let items: Vec<Defect> = spots
        .iter()
        .map(|s| Defect {
            i: s.i,
            side: s.side.to_string(),
            group: Some(s.side),
            x: round_to(s.x, 2),
            y: round_to(s.y, 4),
            w: None,
            json: Value::Null,
        })
        .collect();
    let width = me.pos.as_ref().and_then(|p| p.width).unwrap_or(1500.0).max(100.0);
    let len = me.len_m.unwrap_or_else(|| items.iter().map(|d| d.y).fold(1.0, f64::max)).max(1.0);
    let mut best: Option<(f64, Found)> = None;
    for ch in find_pitches(&items, c, 3000) {
        let m = ch.members.len();
        let (y0, y1) = (ch.members[0].y, ch.members[m - 1].y);
        let x = ch.members.iter().map(|d| d.x).sum::<f64>() / m as f64;
        let near = items.iter().filter(|d| d.side == ch.side && (d.x - x).abs() <= c.tol * 2.0);
        // この列の辺りの混み具合（列の物を除く。同じ所に固まった欠陥・長い線傷は、どんな間隔にも並んで見える）
        let crowd = near.filter(|d| (y0 - ch.pitch..=y1 + ch.pitch).contains(&d.y)).count() - m + 1;
        // ほかの欠陥の方が多い所（連続した線傷・固まり）の等間隔は、数の多さが作った見かけ
        if crowd > m {
            continue;
        }
        let hit = (crowd as f64 / (y1 - y0 + 2.0 * ch.pitch) * 2.0 * c.ytol).min(1.0);
        // 間隔を決める 2 個の選び方の数 × 残りの m−2 個が、その間隔の所に居る見込み
        let all = items.iter().filter(|d| d.side == ch.side).count() as f64;
        let pairs = (all * all / 2.0 * (2.0 * c.tol / width).min(1.0) * (PITCH_MAX / len).min(1.0)).max((crowd * crowd) as f64).max(1.0);
        let chance = pairs.log10() + (m as f64 - 2.0) * hit.log10();
        if chance <= bars.pitch && best.as_ref().is_none_or(|b| chance < b.0) {
            let side = ch.members[0].group.unwrap_or(0);
            best = Some((chance, Found::Pitch { side, x: round_to(x, 2), pitch: round_to(ch.pitch, 4), n: m, y0 }));
        }
    }
    best.map(|b| b.1)
}

fn many(prior: &[Look], me: &Look, bars: &Bars) -> Option<Found> {
    let mine = me.pos.as_ref()?;
    // ふだんがほぼ 0 件の分類は、1 ロットに 1 件を「ふだん」とみて比べる（0 の何倍とは言えない）
    let floor = me.per_km(1.0)?;
    let middle = |f: &dyn Fn(&Look) -> Option<f64>| -> (f64, Vec<f64>) {
        let mut v: Vec<f64> = prior.iter().filter_map(f).collect();
        v.sort_by(f64::total_cmp);
        let m = if v.is_empty() { 0.0 } else { (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.0 };
        (m, v)
    };
    let judge = |kind: Option<&str>, ratio: f64| -> Option<(f64, Found)> {
        let n = me.count(kind)?;
        let whole = |l: &Look| l.count(kind).and_then(|n| l.per_km(n as f64));
        let (rate, wide) = (whole(me)?, me.spread(kind)?);
        let ((usual, _), (held, base)) = (middle(&whole), middle(&|l| l.spread(kind)));
        if n < bars.least || base.len() < bars.base {
            return None;
        }
        // 全部の数でも、広く出ている分だけでも、ふだんよりずっと多いとき
        let t = (rate / usual.max(floor)).min(wide / held.max(floor));
        let over = base.iter().filter(|r| **r >= wide).count() as f64 / base.len() as f64;
        (t >= ratio && over <= bars.rank)
            .then(|| (t / ratio, Found::Many { kind: kind.map(String::from), n, rate, usual, base: base.len() }))
    };
    let kinds: Vec<(f64, Found)> = mine.kinds.iter().filter_map(|k| judge(Some(&k.name), bars.kind_ratio)).collect();
    let all = judge(None, bars.ratio);
    // 分類で言えるときは分類で（何を見ればよいかが分かる）
    kinds.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).or(all).map(|x| x.1)
}

// ---------------------------------------------------------------- 問い合わせ

/// 読む列: 幅位置の升目ごとの数・検査長（m）
fn cols() -> [Value; 2] {
    [json!({"file": "@pos", "key": posmap::KEY}), json!({"file": "dat:INSP_INFO", "key": "insp_end_y", "scale": 0.001})]
}

/// 答えの覚えの鍵（作り方を変えたら番号を上げる。アプリの版が変わっても作り直す）。
const KEY: &str = "@scout|1||";

/// `POST /api/scout {paths}` → `{path: {found: [気づき], base: 比べたロットの数} | {error}}`
pub fn api(app: &App, paths: &[String]) -> Value {
    let keys = [KEY.to_string()];
    let mut out = serde_json::Map::new();
    let mut todo: Vec<(String, String)> = vec![];
    for p in paths {
        let sig = lotstore::lot_sig(Path::new(p));
        match app.lotstore.get(p, &sig, &keys).pop().flatten().and_then(|s| serde_json::from_str(&s).ok()) {
            Some(v) => {
                out.insert(p.clone(), v);
            }
            None => todo.push((p.clone(), sig)),
        }
    }
    for (p, sig) in todo {
        let v = one(app, &p);
        if v["part"] != true && v["error"].is_null() {
            app.lotstore.put(&p, &sig, [(KEY.to_string(), v.to_string())]);
        }
        out.insert(p, v);
    }
    Value::Object(out)
}

fn one(app: &App, path: &str) -> Value {
    let lot = PathBuf::from(path);
    let mut paths: Vec<String> = app.before(&lot, BACK, DAYS).iter().map(|p| p.display().to_string()).collect();
    paths.reverse();
    paths.push(path.to_string());
    let cols = cols();
    let mut looks: Vec<Look> = vec![];
    for chunk in paths.chunks(AT_ONCE) {
        let v = lotlist::values(app, chunk, &cols, false, false, &|| false);
        looks.extend(chunk.iter().map(|p| Look {
            path: p.clone(),
            pos: v[p][0].as_str().and_then(posmap::parse),
            len_m: v[p][1].as_str().and_then(|s| s.replace(',', "").parse().ok()),
        }));
    }
    let me = looks.pop().unwrap_or_default();
    if me.pos.is_none() {
        return json!({"error": "欠陥データを読めません"});
    }
    let spots: Vec<At> = match app.lots.get(path, &app.cfg, app.program.as_ref()) {
        Ok(res) => crate::place::defects(&res, &res.dat_cols("DETECT_INFO", &crate::place::COLS)).collect(),
        Err(e) => return json!({"error": e}),
    };
    let unread = looks.iter().filter(|l| l.pos.is_none()).count();
    let found: Vec<Value> = look(&looks, &me, &spots, &BARS).iter().map(Found::json).collect();
    // part: 前のロットに読めない物があった（覚えず、次にまた見る）
    json!({"found": found, "base": looks.len() - unread, "part": unread > 0})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rarity_counts_the_digits_of_a_poisson_tail() {
        // 平均 1 で 1 件以上 = 1 − e^−1 = 0.632、平均 0.5 で 3 件以上 = 0.01439
        assert!((rarity(2, 1.0) + (1.0f64 - 2.0 * (-1.0f64).exp()).log10()).abs() < 1e-9);
        assert!((rarity(3, 0.5) + 0.014387677966970713f64.log10()).abs() < 1e-9);
        assert_eq!((rarity(0, 1.0), rarity(2, 5.0)), (0.0, 0.0));
    }

    fn lot(i: usize, cells: &[(i64, usize, i64, i64)]) -> Look {
        let k = |n: &str| posmap::Kind { name: n.into(), ..Default::default() };
        let pos = posmap::Lot { width: Some(1600.0), kinds: vec![k("汚れ"), k("キズ")], cells: cells.to_vec() };
        Look { path: format!("/r/2026_10_{:02}_08_00_00", i + 1), pos: Some(pos), len_m: Some(2000.0) }
    }
    /// ばらけた 12 件（升目 1 つに 1 件ずつ、ロットごとに場所が違う）
    fn plain(i: usize) -> Vec<(i64, usize, i64, i64)> {
        (0..12).map(|j| (0, 0, ((i * 37 + j * 53) % 160) as i64 - 80, 1)).collect()
    }

    #[test]
    fn a_lane_is_told_only_when_its_start_is_seen() {
        let with = |from: usize, n: usize| -> Vec<Look> {
            (0..n)
                .map(|i| {
                    let mut c = plain(i);
                    if i >= from {
                        c.push((1, 1, 2, 6));
                    }
                    lot(i, &c)
                })
                .collect()
        };
        let v = with(8, 12);
        let (me, prior) = v.split_last().unwrap();
        let f = look(prior, me, &[], &BARS);
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].text(), "裏 DS側 20〜40mm キズが 4 ロット続く");
        assert!(
            f[0].why().ends_with("2026/10/09 08:00 のロットから 4 ロットに出ています（その前の 8 ロットには出ていません）"),
            "{}",
            f[0].why()
        );
        // 前に 1 件だけあったロットがあれば、「出ていません」とは言わない
        let mut v = with(8, 12);
        v[3].pos.as_mut().unwrap().cells.push((1, 1, 2, 1));
        let (me, prior) = v.split_last().unwrap();
        let f = look(prior, me, &[], &BARS);
        assert!(f[0].why().ends_with("（その前の 8 ロットには合わせて 1 件だけです）"), "{f:?}");
        assert!(matches!(&f[0], Found::Lane { prev, .. } if prev == "/r/2026_10_11_08_00_00"));
        let v = with(0, 12);
        let (me, prior) = v.split_last().unwrap();
        assert!(look(prior, me, &[], &BARS).is_empty(), "前からずっとある筋は出さない");
        let v = with(8, 10);
        let (me, prior) = v.split_last().unwrap();
        assert!(look(prior, me, &[], &BARS).is_empty(), "2 ロットでは、まだ言わない");
    }

    #[test]
    fn many_is_told_by_the_kind_that_grew() {
        let prior: Vec<Look> = (0..12).map(|i| lot(i, &plain(i))).collect();
        let mut c = plain(20);
        c.extend((0..40).map(|j| (0, 1, j * 4 - 80, 1)));
        let f = look(&prior, &lot(20, &c), &[], &BARS);
        assert_eq!(f.iter().map(Found::short).collect::<Vec<_>>(), ["キズ 急増"]);
        assert_eq!(f[0].text(), "ふだんほぼ無いキズが 1km に 20 件");
        let more: Vec<_> = (0..60).map(|j| (0, 0, j * 2 - 80, 1)).collect();
        assert_eq!(look(&prior, &lot(20, &more), &[], &BARS)[0].short(), "汚れ 5 倍");
        assert!(look(&prior[..5], &lot(20, &more), &[], &BARS).is_empty(), "比べるロットが少ないうちは言わない");
    }

    #[test]
    fn equal_spacing_is_told_but_a_crowd_is_not() {
        let at = |i: usize, x: f64, y: f64| At { i, x, y, side: 1, kind: 0 };
        let chain: Vec<At> = (0..6).map(|j| at(j, 812.0, 1200.0 + j as f64 * 1.571)).collect();
        let me = lot(0, &[(1, 0, 1, 6)]);
        let f = look(&[], &me, &chain, &BARS);
        assert_eq!(f.iter().map(Found::text).collect::<Vec<_>>(), ["裏 812mm に 1.571m 間隔で 6 個"]);
        // 同じ所に固まった欠陥（18 m の中にばらばらに 60 個）は、どんな間隔にも並んで見える。200 通りのうち、言うのは 1 割まで
        let mut seed = 7u64;
        let mut told = 0;
        for _ in 0..200 {
            let crowd: Vec<At> = (0..60)
                .map(|j| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    at(j, 812.0, 1200.0 + (seed >> 33) as f64 / (1u64 << 31) as f64 * 18.0)
                })
                .collect();
            told += !look(&[], &me, &crowd, &BARS).is_empty() as usize;
        }
        assert!(told <= 20, "{told} / 200");
    }
}
