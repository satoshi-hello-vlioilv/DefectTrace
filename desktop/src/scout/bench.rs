//! 下見の空振りと見落としを数える物差し（評価関数）。基準（`Bars`）はこれで決め、試験（下）が前より悪くならないことを見張る。
//!
//! 作り物の設備を時間の順に並べ、実物にある「異常ではないのに目立つ物」を入れる:
//! 幅の端に多い欠陥・1 つのロットの中で固まって出る欠陥・前からずっとある筋・材質と日による多い少ない・長さの違うロット・連続した線傷。
//! そこへ異常（続く筋・等間隔・急に増えた分類）を植え、植えた物を言えたか（見落とし）と、植えていないロットで言ったか（空振り）を数える。

use super::{look, Bars, Found, Look, BACK};
use crate::place::At;
use crate::posmap;
use std::collections::BTreeMap;

const WIDTH: f64 = 1600.0;
const KINDS: [&str; 5] = ["汚れ", "キズ", "押込", "穴", "その他"];

/// 決まった順の乱数（xorshift）。
struct Rnd(u64);

impl Rnd {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
    fn int(&mut self, a: i64, b: i64) -> i64 {
        a + (self.f() * (b - a + 1) as f64) as i64
    }
    fn normal(&mut self) -> f64 {
        (-2.0 * self.f().max(1e-12).ln()).sqrt() * (std::f64::consts::TAU * self.f()).cos()
    }
}

/// 設備の様子: 名前・1 km あたりの欠陥の数・ロットごとのばらつき（対数の標準偏差）・固まりの出やすさ
#[derive(Clone, Copy, Debug)]
pub struct Plant {
    pub name: &'static str,
    pub per_km: f64,
    pub spread: f64,
    pub bursts: f64,
}

pub const PLANTS: [Plant; 4] = [
    Plant { name: "少ない", per_km: 4.0, spread: 0.4, bursts: 0.2 },
    Plant { name: "ふつう", per_km: 25.0, spread: 0.5, bursts: 0.6 },
    Plant { name: "ばらつく", per_km: 25.0, spread: 0.9, bursts: 1.2 },
    Plant { name: "多い", per_km: 800.0, spread: 0.6, bursts: 2.0 },
];

/// 異常ごとの (言えた数, 植えた数) と、空振り（言ったロット, 何も植えていないロット）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    pub lane: (usize, usize),
    pub pitch: (usize, usize),
    pub many: (usize, usize),
    /// 空振り（続き・ピッチ・多い の順）
    pub noise: [usize; 3],
    pub quiet: usize,
    /// 何か 1 つでも空振りしたロット
    pub noisy: usize,
}

impl Score {
    pub fn add(&mut self, o: &Score) {
        for (a, b) in [(&mut self.lane, o.lane), (&mut self.pitch, o.pitch), (&mut self.many, o.many)] {
            a.0 += b.0;
            a.1 += b.1;
        }
        for (a, b) in self.noise.iter_mut().zip(o.noise) {
            *a += b;
        }
        self.quiet += o.quiet;
        self.noisy += o.noisy;
    }
    pub fn rate(x: (usize, usize)) -> f64 {
        x.0 as f64 / x.1.max(1) as f64
    }
    pub fn false_alarm(&self) -> f64 {
        self.noisy as f64 / self.quiet.max(1) as f64
    }
}

struct Made {
    look: Look,
    spots: Vec<At>,
    /// 植えた物: 続き (面, 幅位置, 何ロット目か)・ピッチ (面, 幅位置, 間隔)・増えた分類
    lane: Option<(i64, f64, usize)>,
    pitch: Option<(i64, f64, f64)>,
    many: Option<&'static str>,
}

/// 設備 1 つの n ロット（時刻の順）。
fn plant(p: &Plant, n: usize, seed: u64) -> Vec<Made> {
    let mut r = Rnd(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    for _ in 0..8 {
        r.f();
    }
    let chronic = (r.int(0, 1), r.range(200.0, 1400.0));
    let mut lane: Option<(i64, f64, usize, usize, usize, f64)> = None;
    (0..n)
        .map(|i| {
            let len = r.range(800.0, 6000.0);
            let steel = [0.6, 1.0, 1.0, 1.8][r.int(0, 3) as usize];
            let rate = p.per_km * steel * (p.spread * r.normal()).exp();
            let mut raw: Vec<(i64, f64, f64, usize)> = vec![];
            for _ in 0..(rate * len / 1000.0).round() as usize {
                // 2 割は両端の 40 mm に出る
                let x = match r.f() {
                    f if f < 0.1 => r.range(0.0, 40.0),
                    f if f < 0.2 => r.range(WIDTH - 40.0, WIDTH),
                    _ => r.range(0.0, WIDTH),
                };
                let k = [0, 0, 0, 1, 1, 2, 2, 4][r.int(0, 7) as usize];
                raw.push((r.int(0, 1), x, r.range(0.0, len), k));
            }
            // 固まり（1 つのロットの中だけ）と、ときどき連続した線傷
            let mut m = p.bursts;
            while r.f() < m {
                let (s, x, y, k) = (r.int(0, 1), r.range(50.0, 1550.0), r.range(0.0, len), r.int(0, 2) as usize);
                let line = r.f() < 0.3;
                for j in 0..r.int(4, 25) {
                    let dy = if line { j as f64 * 0.4 + r.range(-0.15, 0.15) } else { r.range(0.0, 30.0) };
                    raw.push((s, x + r.normal() * if line { 1.0 } else { 15.0 }, y + dy, k));
                }
                m -= 1.0;
            }
            // 前からずっとある筋
            for _ in 0..r.int(2, 6) {
                raw.push((chronic.0, chronic.1 + r.normal() * 4.0, r.range(0.0, len), 0));
            }
            // ここから異常
            // 20 mm の升目 1 つの、まわりの数（これに埋もれる弱い筋は、人が図で見ても分からないので植えない）
            let around = raw.len() as f64 / 2.0 / (WIDTH / 20.0);
            if lane.is_none() && i >= BACK && r.f() < 0.03 {
                lane = Some((
                    r.int(0, 1),
                    r.range(60.0, 1540.0),
                    r.int(4, 12) as usize,
                    0,
                    r.int(0, 3) as usize,
                    r.range(4.0, 12.0) + 3.0 * around,
                ));
            }
            let mut put = None;
            if let Some((s, x, left, done, k, mean)) = lane {
                let c = (mean * r.range(0.6, 1.4)).round().max(1.0) as usize;
                for _ in 0..c {
                    raw.push((s, x + r.normal() * 3.0, r.range(0.0, len), k));
                }
                put = Some((s, x, done + 1));
                lane = (left > 1).then_some((s, x, left - 1, done + 1, k, mean));
            }
            let pitch = (i >= BACK && put.is_none() && r.f() < 0.05).then(|| {
                let (s, x, step) = (r.int(0, 1), r.range(60.0, 1540.0), r.range(0.25, 3.0));
                let y = r.range(0.0, len - 60.0);
                for j in 0..r.int(5, 12) {
                    raw.push((s, x + r.normal(), y + j as f64 * step + r.normal() * 0.005, 3));
                }
                (s, x, step)
            });
            let many = (i >= BACK && put.is_none() && pitch.is_none() && r.f() < 0.05).then(|| {
                // 穴は、ふだんほとんど出ない分類。ふだんの分類は 6〜12 倍に
                let k = r.int(0, 3) as usize;
                let share = [3.0, 2.0, 2.0, 0.4][k] / 8.0;
                for _ in 0..(p.per_km * steel * share * r.range(6.0, 12.0) * len / 1000.0).round().max(25.0) as usize {
                    raw.push((r.int(0, 1), r.range(0.0, WIDTH), r.range(0.0, len), k));
                }
                KINDS[k]
            });
            let mut cells: BTreeMap<(i64, usize, i64), i64> = BTreeMap::new();
            for (s, x, _, k) in &raw {
                *cells.entry((*s, *k, posmap::bin(*x, WIDTH))).or_default() += 1;
            }
            let pos = posmap::Lot {
                width: Some(WIDTH),
                kinds: KINDS.iter().map(|k| posmap::Kind { name: (*k).into(), ..Default::default() }).collect(),
                cells: cells.into_iter().map(|((s, k, b), n)| (s, k, b, n)).collect(),
            };
            let spots = raw.iter().enumerate().map(|(i, (s, x, y, k))| At { i, x: *x, y: *y, side: *s, kind: *k as i64 }).collect();
            Made { look: Look { path: i.to_string(), pos: Some(pos), len_m: Some(len) }, spots, lane: put, pitch, many }
        })
        .collect()
}

/// 1 つの設備で数える（初めの BACK ロットは、比べる相手にだけ使う）。
pub fn evaluate(p: &Plant, lots: usize, seed: u64, bars: &Bars) -> Score {
    let made = plant(p, BACK + lots, seed);
    let looks: Vec<Look> = made.iter().map(|m| m.look.clone()).collect();
    let mut s = Score::default();
    for (i, m) in made.iter().enumerate().skip(BACK) {
        let found = look(&looks[i - BACK..i], &m.look, &m.spots, bars);
        let near = |a: f64, b: f64, d: f64| (a - b).abs() <= d;
        // 続き: 3 ロット目から言えるはず
        if let Some((side, x, _)) = m.lane.filter(|l| l.2 >= 3) {
            let hit = found.iter().any(
                |f| matches!(f, Found::Lane { side: a, x0, x1, .. } if *a == side && (x0 - 10.0..x1 + 10.0).contains(&(x - WIDTH / 2.0))),
            );
            s.lane = (s.lane.0 + hit as usize, s.lane.1 + 1);
        }
        if let Some((side, x, step)) = m.pitch {
            let hit = found.iter().any(
                |f| matches!(f, Found::Pitch { side: a, x: b, pitch, .. } if *a == side && near(*b, x, 10.0) && near(*pitch, step, 0.02)),
            );
            s.pitch = (s.pitch.0 + hit as usize, s.pitch.1 + 1);
        }
        if m.many.is_some() {
            s.many = (s.many.0 + found.iter().any(|f| matches!(f, Found::Many { .. })) as usize, s.many.1 + 1);
        }
        // 空振り: 何も植えていないロット（植えた筋の終わったすぐ後の 1 ロットは、続きとみなしてよいので除く）
        if m.lane.is_none() && m.pitch.is_none() && m.many.is_none() && made[i - 1].lane.is_none() {
            s.quiet += 1;
            s.noisy += !found.is_empty() as usize;
            for f in &found {
                s.noise[match f {
                    Found::Lane { .. } => 0,
                    Found::Pitch { .. } => 1,
                    Found::Many { .. } => 2,
                }] += 1;
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scout::BARS;

    /// 基準を変えたときに、空振りが増える・見落としが増えるのを止める
    #[test]
    fn false_alarms_and_misses_stay_low() {
        let mut all = Score::default();
        for p in &PLANTS[..3] {
            for seed in 1..=3 {
                all.add(&evaluate(p, 200, seed, &BARS));
            }
        }
        assert!(all.false_alarm() <= 0.05, "空振り {all:?}");
        for (what, x) in [("続き", all.lane), ("ピッチ", all.pitch), ("多い", all.many)] {
            assert!(Score::rate(x) >= 0.85, "見落とし {what} {all:?}");
        }
    }
}
