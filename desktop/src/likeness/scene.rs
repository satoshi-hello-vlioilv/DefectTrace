//! 写り具合の絵: 欠陥が画像のどこに、どう写っているか（粗い升目）。2 枚をずらして重ね、同じ物が写っているかを見る（burst.rs）。

use super::{found, gray, Look};
use crate::thumb::Raster;

/// 長い方の辺の升目の数。
const SIDE: usize = 40;
/// 当の欠陥が画像の中央からこれより離れていれば、拾えたのは別の欠陥（画像の長い方の辺に対する割合）。
const AWAY: f64 = 0.2;

/// 画像 1 枚の写り具合。
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// 画像の大きさ（px）・升目 1 つの辺（px）・升目の数
    pub size: (usize, usize),
    cell: usize,
    grid: (usize, usize),
    /// 明るさ・欠陥の濃さ（欠陥の外は 0）・この画像が撮った当の欠陥（画像の中央にいちばん近い、ひとつながりの物）だけの濃さ
    tone: Box<[f32]>,
    ink: Box<[f32]>,
    own: Box<[f32]>,
}

/// ずらして重ねた結果（どれも 0〜1）。
pub struct Lap {
    /// 欠陥の近さ・重ねた所に入った欠陥の割合（2 枚のうち少ない方）・当の欠陥どうしが重なる割合
    pub like: f64,
    pub share: f64,
    pub own: f64,
    /// 濃淡そのものの近さ（ならした明るさの差が小さすぎて比べられなければ 0）・重ねた広さの割合
    pub tone: f64,
    pub room: f64,
}

/// 画像から、見た目の控え（欠陥が周りと見分けられなければ None）と写り具合を作る。
pub fn scene(r: &Raster) -> Option<(Option<Look>, Scene)> {
    if r.w < 8 || r.h < 8 || r.px.len() < r.w * r.h * r.ch {
        return None;
    }
    let cell = r.w.max(r.h).div_ceil(SIDE);
    let (gw, gh) = (r.w.div_ceil(cell), r.h.div_ceil(cell));
    let coarse = |v: &[f64]| {
        let mut o = vec![0f32; gw * gh];
        v.iter().enumerate().for_each(|(i, v)| o[i / r.w / cell * gw + i % r.w / cell] += *v as f32);
        o
    };
    let mut tone = coarse(&gray(r));
    for (i, t) in tone.iter_mut().enumerate() {
        let span = |k: usize, n: usize| (n - k * cell).min(cell);
        *t /= (span(i % gw, r.w) * span(i / gw, r.h)) as f32;
    }
    let f = found(r);
    let ink = f.as_ref().map_or_else(|| vec![0f32; gw * gh], |f| coarse(&f.all));
    let own = f.as_ref().map_or_else(|| vec![0f32; gw * gh], |f| coarse(&middle(&f.all, r.w, r.h)));
    Some((f.map(|f| f.look), Scene { size: (r.w, r.h), cell, grid: (gw, gh), tone: tone.into(), ink: ink.into(), own: own.into() }))
}

/// 当の欠陥だけの濃さ: 中央にいちばん近い画素から、つながる画素（ななめも）をたどる。升目でたどると、すぐ隣の別の欠陥までつながる
fn middle(all: &[f64], w: usize, h: usize) -> Vec<f64> {
    let far = |i: usize| ((i % w) as f64 + 0.5 - w as f64 / 2.0).hypot((i / w) as f64 + 0.5 - h as f64 / 2.0);
    let first = (0..w * h).filter(|&i| all[i] > 0.0).min_by(|&a, &b| far(a).total_cmp(&far(b)));
    let mut own = vec![0f64; w * h];
    let mut stack: Vec<usize> = first.filter(|&i| far(i) <= AWAY * w.max(h) as f64).into_iter().collect();
    stack.iter().for_each(|&i| own[i] = all[i]);
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        for v in y.saturating_sub(1)..(y + 2).min(h) {
            for j in v * w + x.saturating_sub(1)..v * w + (x + 2).min(w) {
                if own[j] == 0.0 && all[j] > 0.0 {
                    own[j] = all[j];
                    stack.push(j);
                }
            }
        }
    }
    own
}

impl Scene {
    /// 升目 1 つの辺（px）
    pub fn step(&self) -> usize {
        self.cell
    }

    /// 相手を 1 升ずつずらして重ね、ok がずれ（px。横・縦）を見てよしとした所だけ結果を返す
    pub fn laps<'a>(&'a self, b: &'a Scene, ok: impl Fn(f64, f64) -> bool + 'a) -> impl Iterator<Item = Lap> + 'a {
        let ((aw, ah), (bw, bh)) = ((self.grid.0 as isize, self.grid.1 as isize), (b.grid.0 as isize, b.grid.1 as isize));
        let px = move |d: isize| (d * self.cell as isize) as f64;
        // 縮尺の違う画像（大きさが大きく違う）は重ねない
        let rows = if self.cell == b.cell { 1 - bh..ah } else { 0..0 };
        rows.flat_map(move |dy| (1 - bw..aw).map(move |dx| (dx, dy)))
            .filter(move |&(dx, dy)| ok(px(dx), px(dy)))
            .map(move |d| self.lap(b, d))
    }

    /// b の (x, y) を自分の (x + dx, y + dy) に重ねる
    fn lap(&self, b: &Scene, (dx, dy): (isize, isize)) -> Lap {
        let ((aw, ah), (bw, bh)) = ((self.grid.0 as isize, self.grid.1 as isize), (b.grid.0 as isize, b.grid.1 as isize));
        let (x0, x1, y0, y1) = (dx.max(0), aw.min(bw + dx), dy.max(0), ah.min(bh + dy));
        let (mut pq, mut pp, mut qq, mut both, mut oa, mut ob) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
        // 濃淡は 128 からの差で足し合わせ、後で平均を引く
        let (mut tp, mut tq, mut tpq, mut tpp, mut tqq) = (0f32, 0f32, 0f32, 0f32, 0f32);
        for y in y0..y1 {
            let (ra, rb) =
                ((y * aw + x0) as usize..(y * aw + x1) as usize, ((y - dy) * bw + x0 - dx) as usize..((y - dy) * bw + x1 - dx) as usize);
            for (p, q) in self.ink[ra.clone()].iter().zip(&b.ink[rb.clone()]) {
                pq += p * q;
                pp += p * p;
                qq += q * q;
            }
            for (p, q) in self.own[ra.clone()].iter().zip(&b.own[rb.clone()]) {
                both += p.min(*q);
                oa += p;
                ob += q;
            }
            for (p, q) in self.tone[ra].iter().zip(&b.tone[rb]) {
                let (p, q) = (p - 128.0, q - 128.0);
                tp += p;
                tq += q;
                tpq += p * q;
                tpp += p * p;
                tqq += q * q;
            }
        }
        let n = ((x1 - x0) * (y1 - y0)) as f32;
        let (va, vb, cov) = (tpp / n - (tp / n).powi(2), tqq / n - (tq / n).powi(2), tpq / n - tp / n * (tq / n));
        let all = |s: &Scene| s.ink.iter().map(|v| v * v).sum::<f32>().max(1e-9);
        Lap {
            like: (pq / (pp * qq).sqrt().max(1e-9)) as f64,
            share: (pp / all(self)).min(qq / all(b)) as f64,
            own: (both / oa.min(ob).max(1e-9)) as f64,
            tone: if va.min(vb) < 9.0 { 0.0 } else { (cov / (va * vb).sqrt()) as f64 },
            room: (n / (aw * ah).min(bw * bh) as f32) as f64,
        }
    }
}
