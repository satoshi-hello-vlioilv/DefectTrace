//! 一致率の評価関数の部品（試験・測る道具 examples/matchbench.rs・画面の撮影の試しのロットが使う）。
//! 作り物の欠陥を画像にし、同じ物が写った組・たまたま同じ幅にある別物の組を作る。
//!
//! 欠陥の姿は、検査の現場で聞いた分布に合わせる（2027-01-02）:
//! - よくある物: 点状の汚れ・キズ・筋状の汚れ・線状のキズ・付着油。境界はぼやける。ごく稀に 1 枚に複数が混ざって写る
//! - しきい値を超えた面積が 0.4 mm² 以上を欠陥とし、主な大きさは 0.5〜1.2 mm²（小さすぎる物は検出の限界の下）
//! - キズも汚れも、ラインの運転方向（画像の縦）に引き伸ばされる。多くは後ろへ尾を引き、工程を重ねると前後に伸びていく
//! - 画像では、暗い側のしきい値にかかって黒っぽく写る物がほとんど（白っぽく写る傷は少ない）
//! - 大きい物は、製品への影響が少ない付着油が多い。大きな汚れは稀で、大きさのために複数の画像にまたがって写る
//!
//! 1 画素が何 mm かは分かっていないので、細かさを変えて測れるようにしてある。

use super::*;
pub use crate::classify::bench::Lcg;
use std::f64::consts::TAU;

pub const KINDS: [&str; 6] = ["点状の汚れ", "キズ", "筋状の汚れ", "線状のキズ", "付着油", "大きな汚れ"];
/// 種類ごとの出やすさ（％）と、しきい値を超えた面積（mm²: 下限・中ほど・上限）
const MIX: [(f64, [f64; 3]); 6] = [
    (36.0, [0.4, 0.75, 2.0]),
    (19.0, [0.4, 0.75, 2.0]),
    (13.0, [0.5, 1.1, 4.0]),
    (14.0, [0.4, 0.75, 1.6]),
    (15.0, [1.0, 4.0, 25.0]),
    (3.0, [40.0, 80.0, 200.0]),
];
/// 1 枚に別の欠陥が混ざって写る割合
const MIXED: f64 = 0.03;
/// キズが白っぽく写る割合（画像では、暗い側のしきい値にかかって黒っぽく写る物がほとんど）
const BRIGHT: f64 = 0.06;
/// 検査計が欠陥とみなす明るさの差（薄い物は、濃さの半分）
const LINE: f64 = 12.0;

/// 欠陥 1 つの正体（大きさは mm。中心が原点）
#[derive(Clone)]
pub struct Spec {
    pub kind: usize,
    bits: Vec<Bit>,
    pub contrast: f64,
    /// 運転方向（縦）への引き伸ばし（前・後ろ。元の長さの何倍が足されたか）と、引き伸ばす前の広がり
    pull: (f64, f64),
    core: f64,
}
/// 正体の部品: 曲がった線分のまわりの、縁がぼけた帯（長さ 0 なら点）
#[derive(Clone)]
struct Bit {
    x: f64,
    y: f64,
    /// 線分の半分の長さ・帯の半分の幅・向き・曲がり（端での反り）・縁のぼけの幅
    half: f64,
    r: f64,
    rot: f64,
    bend: f64,
    soft: f64,
    /// 濃さの割合（キズの盛り上がりは、明暗が逆なので負）と、そのむら
    gain: f64,
    fade: f64,
    wave: [(f64, f64); 4],
}

fn wave(rnd: &mut Lcg, amp: f64) -> [(f64, f64); 4] {
    std::array::from_fn(|k| (rnd.range(0.0, amp) / (k as f64 + 1.0).sqrt(), rnd.range(0.0, std::f64::consts::TAU)))
}

impl Bit {
    /// 点 (x, y) での濃さの割合（1 = いちばん濃い）
    fn at(&self, x: f64, y: f64) -> f64 {
        let (s, c) = self.rot.sin_cos();
        let (dx, dy) = (x - self.x, y - self.y);
        let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
        if u.abs() > self.half + self.r * 3.0 + self.soft * 2.0 {
            return 0.0;
        }
        // k: 線に沿った位置（端で -1・1）。帯の幅と濃さは、線に沿って（太い物は周りの向きでも）ゆるくゆらぐ
        let k = (u / (self.half + 1e-9)).clamp(-1.0, 1.0);
        let v = v - self.bend * self.half * k * k;
        let out = (u.abs() - self.half).max(0.0) * u.signum();
        let t = k * (self.half / self.r).min(3.0) * 0.8 + if self.half < self.r * 2.0 { v.atan2(u) } else { 0.0 };
        let w: f64 = self.wave.iter().enumerate().map(|(i, w)| w.0 * ((i + 2) as f64 * t + w.1).sin()).sum();
        let taper = if self.half > self.r * 2.0 { 1.0 - 0.5 * k.abs().powi(3) } else { 1.0 };
        let d = self.r * (1.0 + w) * taper - out.hypot(v);
        let e = (d / self.soft + 0.5).clamp(0.0, 1.0);
        let mut g = self.gain * e * e * (3.0 - 2.0 * e);
        if self.fade > 0.0 {
            // 濃さのむら（0〜1。大きさに比べてゆるい波）
            let (p, q) = (u / (self.half + self.r), v / self.r);
            let m =
                0.5 + 0.25 * ((p * 2.2 + self.wave[0].1).sin() * (q * 1.6 + self.wave[1].1).cos() + (p * 4.0 + q + self.wave[2].1).sin());
            g *= 1.0 - self.fade * m;
        }
        g
    }
}

impl Spec {
    pub fn new(rnd: &mut Lcg) -> Spec {
        let mut u = rnd.unit() * 100.0;
        let kind = MIX.iter().position(|m| {
            u -= m.0;
            u < 0.0
        });
        Spec::of(kind.unwrap_or(0), rnd)
    }

    /// 種類を決めて作る
    pub fn of(kind: usize, rnd: &mut Lcg) -> Spec {
        let bit = |half: f64, r: f64, rot: f64, soft: f64, fade: f64, wave| Bit {
            x: 0.0,
            y: 0.0,
            half,
            r,
            rot,
            bend: 0.0,
            soft,
            gain: 1.0,
            fade,
            wave,
        };
        // 長さ方向（縦）に近い向き
        let along = |rnd: &mut Lcg, off: f64| std::f64::consts::FRAC_PI_2 + rnd.range(-off, off);
        let (bits, c): (Vec<Bit>, f64) = match kind {
            // 点状の汚れ: 丸〜いびつ。小さな点が寄り添うこともある
            0 => {
                let n = if rnd.unit() < 0.25 { 2 + (rnd.unit() * 3.0) as usize } else { 1 };
                let b = (0..n).map(|k| {
                    let (far, a) = (if k == 0 { 0.0 } else { rnd.range(1.3, 2.6) }, rnd.range(0.0, TAU));
                    let r = if k == 0 { 1.0 } else { rnd.range(0.35, 0.8) };
                    let amp = if rnd.unit() < 0.5 { 0.08 } else { 0.35 };
                    Bit {
                        x: far * a.cos(),
                        y: far * a.sin(),
                        ..bit(r * rnd.range(0.0, 0.9), r, rnd.range(0.0, 3.1), rnd.range(0.3, 1.0), 0.2, wave(rnd, amp))
                    }
                });
                (b.collect(), rnd.range(25.0, 110.0))
            }
            // キズ: 短いえぐれ。片側が盛り上がって、少し明るく写ることがある
            1 => {
                let free = rnd.unit() < 0.2;
                let (half, rot) = (rnd.range(1.0, 3.5), if free { rnd.range(0.0, 3.1) } else { along(rnd, 0.5) });
                let b = Bit { bend: rnd.range(-0.15, 0.15), ..bit(half, 1.0, rot, rnd.range(0.3, 0.9), 0.35, wave(rnd, 0.3)) };
                let (side, lift) = (if rnd.unit() < 0.5 { 1.6 } else { -1.6 }, rnd.range(0.0, 0.4));
                let edge = Bit { x: -rot.sin() * side, y: rot.cos() * side, r: 0.6, gain: -lift, ..b.clone() };
                (vec![b, edge], rnd.range(25.0, 90.0) * if rnd.unit() < BRIGHT { -1.0 } else { 1.0 })
            }
            // 筋状の汚れ: 長さ方向に引きずられた帯。濃さにむらがあり、縁がぼける
            2 => (vec![bit(rnd.range(3.0, 9.0), 1.0, along(rnd, 0.12), rnd.range(0.6, 1.5), 0.6, wave(rnd, 0.3))], rnd.range(20.0, 70.0)),
            // 線状のキズ: 細く長い。とぎれることもある
            3 => {
                let (rot, rnd_soft) = (along(rnd, 0.3), rnd.range(0.5, 1.2));
                let (bend, n) = (rnd.range(-0.06, 0.06), if rnd.unit() < 0.3 { 2 } else { 1 });
                let b = (0..n).map(|k| {
                    let (half, far) = (rnd.range(9.0, 26.0) / n as f64, if k == 0 { 0.0 } else { rnd.range(20.0, 30.0) });
                    Bit { x: rot.cos() * far, y: rot.sin() * far, bend, ..bit(half, 1.0, rot, rnd_soft, 0.6, wave(rnd, 0.25)) }
                });
                (b.collect(), rnd.range(25.0, 80.0) * if rnd.unit() < BRIGHT { -1.0 } else { 1.0 })
            }
            // 付着油: 薄く広い。縁はなだらか
            4 => (vec![bit(rnd.range(0.0, 1.5), 1.0, rnd.range(0.0, 3.1), rnd.range(0.6, 1.4), 0.5, wave(rnd, 0.3))], rnd.range(9.0, 22.0)),
            // 大きな汚れ: いびつな形がつながる
            _ => {
                let b = (0..3).map(|k| {
                    let (far, a) = (if k == 0 { 0.0 } else { rnd.range(0.7, 1.4) }, rnd.range(0.0, TAU));
                    Bit {
                        x: far * a.cos(),
                        y: far * a.sin(),
                        ..bit(rnd.range(0.0, 1.0), rnd.range(0.6, 1.0), rnd.range(0.0, 3.1), rnd.range(0.15, 0.5), 0.4, wave(rnd, 0.4))
                    }
                });
                (b.collect(), rnd.range(30.0, 100.0))
            }
        };
        // 面積が決めた大きさになるように、全体を同じ割合で伸び縮みさせる（中ほどの大きさに集まる分布）
        let [lo, mid, hi] = MIX[kind].1;
        let t = rnd.unit() + rnd.unit() - 1.0;
        let want = if t < 0.0 { mid * (lo / mid).powf(-t) } else { mid * (hi / mid).powf(t) };
        // 通った工程の数だけ、運転方向に引き伸ばされる。初めは後ろへ、次は巻きの前後が入れ替わって前へ
        let ease = [1.0, 0.8, 0.4, 0.25, 0.4, 0.25][kind];
        let (mut pull, mut turn) = ((0.0, 0.0), true);
        while rnd.unit() < 0.65 {
            *if turn { &mut pull.1 } else { &mut pull.0 } += rnd.range(0.5, 2.5) * ease;
            turn = !turn;
        }
        let mut s = Spec { kind, bits, contrast: -c, pull, core: 0.0 };
        s.core = s.reach();
        s.scale((want / s.area()).sqrt());
        s
    }

    fn scale(&mut self, k: f64) {
        self.core *= k;
        for b in &mut self.bits {
            for v in [&mut b.x, &mut b.y, &mut b.half, &mut b.r, &mut b.soft] {
                *v *= k;
            }
        }
    }

    /// 引き伸ばす前に占める広がり（中心から端まで）
    fn reach(&self) -> f64 {
        self.bits.iter().map(|b| b.x.hypot(b.y) + b.half * 1.1 + b.r * 1.8 + b.soft).fold(0.0, f64::max)
    }

    /// 欠陥とみなす明るさの差（濃さに対する割合）
    fn line(&self) -> f64 {
        (LINE / self.contrast.abs()).min(0.5)
    }

    /// しきい値を超えた面積（mm²）
    pub fn area(&self) -> f64 {
        const M: usize = 120;
        let (r, line) = (self.reach(), self.line());
        let (dx, dy) = (2.0 * r / M as f64, r * (2.0 + self.pull.0 + self.pull.1) / M as f64);
        let top = -r * (1.0 + self.pull.0);
        let on = |i: &usize| self.at(((i % M) as f64 + 0.5) * dx - r, ((i / M) as f64 + 0.5) * dy + top) > line;
        (0..M * M).filter(on).count().max(1) as f64 * dx * dy
    }

    /// 点 (x, y) での濃さの割合（部品が重なる所は濃い方。盛り上がりは引く）
    fn at(&self, x: f64, y: f64) -> f64 {
        // 引き伸ばした所は、先へ行くほど細く・薄くなる（尾）
        let p = if y < 0.0 { self.pull.0 } else { self.pull.1 };
        let y = y / (1.0 + p);
        let far = (y.abs() / self.core).min(1.0);
        let x = x * (1.0 + 0.8 * p.min(2.0) * far * far);
        let (mut hi, mut lo) = (0f64, 0f64);
        for b in &self.bits {
            let v = b.at(x, y);
            (hi, lo) = (hi.max(v), lo.min(v));
        }
        (1.0 - 0.6 * p / (1.0 + p) * far) * (hi + if hi > 0.3 { 0.0 } else { lo })
    }

    /// 同じ汚れ・同じロールの傷が別の所に写った物（fade: 濃さが残る割合の下限。形が少し崩れ、大きさと縦の伸びがずれ、縁がぼける）
    pub fn copy(&self, fade: f64, rnd: &mut Lcg) -> Spec {
        let mut s = self.clone();
        s.contrast *= rnd.range(fade, 1.1);
        s.scale(rnd.range(0.9, 1.1));
        // 写った後に通る工程が違うと、縦の伸びが変わる（幅はあまり変わらない）
        let mut more = |p: f64| p * rnd.range(0.75, 1.3) + if rnd.unit() < 0.3 { rnd.range(0.0, 0.4) } else { 0.0 };
        s.pull = (more(s.pull.0), more(s.pull.1));
        let blur = rnd.range(1.0, 1.5);
        for b in &mut s.bits {
            b.half *= rnd.range(0.88, 1.1);
            b.r *= rnd.range(0.93, 1.07);
            b.rot += rnd.range(-0.03, 0.03);
            b.soft *= blur;
            for w in &mut b.wave {
                w.0 *= rnd.range(0.7, 1.3);
                w.1 += rnd.range(-0.2, 0.2);
            }
        }
        if s.kind == 0 && s.bits.len() > 2 && rnd.unit() < 0.3 {
            s.bits.pop();
        }
        s
    }

    /// 画像にする（px: 1 画素の mm〈横・縦〉・flip: 写る向き・band: 画像の縁の暗い帯を付けるか）。→ 画像と、検査計が測る大きさ（幅・長さ mm）
    pub fn draw(&self, px: (f64, f64), flip: Flip, band: bool, rnd: &mut Lcg) -> (Raster, (f64, f64)) {
        let (w, h) = (rnd.range(90.0, 150.0) as usize, rnd.range(90.0, 130.0) as usize);
        let (mut ox, mut oy) = (w as f64 * rnd.range(0.4, 0.6), h as f64 * rnd.range(0.42, 0.58));
        // 画像に収まらない大きさの物は、どこが写るかが画像ごとに違う
        let far = self.reach() * 0.6;
        if far > w as f64 * px.0 * 0.5 {
            ox += rnd.range(-0.5, 0.5) * far / px.0;
            oy += rnd.range(-0.5, 0.5) * far / px.1;
        }
        self.expose(px, flip, band, (w, h), (ox, oy), rnd)
    }

    /// 欠陥の中心が画像の at（px）に来るように写す
    fn expose(
        &self,
        px: (f64, f64),
        flip: Flip,
        band: bool,
        (w, h): (usize, usize),
        (ox, oy): (f64, f64),
        rnd: &mut Lcg,
    ) -> (Raster, (f64, f64)) {
        // ごく稀に、別の欠陥が同じ画像に混ざる
        let other = (rnd.unit() < MIXED).then(|| {
            let a = rnd.range(0.0, TAU);
            (Spec::of((rnd.unit() * 4.0) as usize, rnd), w as f64 * px.0 * 0.36 * a.cos(), h as f64 * px.1 * 0.36 * a.sin())
        });
        let (bg, tilt, noise) = (rnd.range(140.0, 185.0), rnd.range(-6.0, 6.0), rnd.range(4.0, 9.0));
        let (sx, sy) = (if flip & 1 != 0 { -1.0 } else { 1.0 }, if flip & 2 != 0 { -1.0 } else { 1.0 });
        let line = self.line();
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = ((x as f64 - ox) * px.0, (y as f64 - oy) * px.1);
                let v = self.at(fx * sx, fy * sy);
                if v > line {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
                let n = (rnd.unit() + rnd.unit() + rnd.unit() - 1.5) * 2.0 * noise;
                let mut g = bg + tilt * (x as f64 / w as f64 - 0.5) + self.contrast * v + n;
                if let Some((o, a, b)) = &other {
                    g += o.contrast * o.at(fx - a, fy - b);
                }
                if band && y < h / 9 {
                    g = 30.0 + n;
                }
                out.push(g.clamp(0.0, 255.0) as u8);
            }
        }
        // 検査計の大きさは、端の画素の拾い方で 1 画素ほどゆれる
        let mut mm = |a: usize, b: usize, px: f64| if b < a { 0.0 } else { ((b - a + 1) as f64 + rnd.range(-1.0, 1.0)).max(1.0) * px };
        let size = (mm(x0, x1, px.0), mm(y0, y1, px.1));
        (Raster { w, h, ch: 1, px: out }, size)
    }
}

/// 近くで続けて写した 1 枚: 検出した位置（mm）・画像・検査計が測る大きさ（mm）
pub struct Snap {
    pub at: (f64, f64),
    pub image: Raster,
    pub size: (f64, f64),
}

impl Snap {
    pub fn spot(&self) -> super::burst::Spot {
        super::burst::Spot { at: self.at, size: self.size }
    }
}

/// 1 つの大きな欠陥が、中心をずらして何枚にも写った物。検出の位置は、画像の中央が指す所から少しゆれる
pub fn burst(s: &Spec, n: usize, px: (f64, f64), flip: Flip, rnd: &mut Lcg) -> Vec<Snap> {
    let size = (rnd.range(90.0, 150.0) as usize, rnd.range(90.0, 130.0) as usize);
    let (w, h) = (size.0 as f64 * px.0, size.1 as f64 * px.1);
    // 中心は、運転方向へ、欠陥の上を少しずつ進む（欠陥の外までは行かない）
    let (top, tail) = (-s.reach() * (1.0 + s.pull.0) * 0.7, s.reach() * (1.0 + s.pull.1) * 0.7);
    let run = ((tail - top) * rnd.range(0.4, 0.9)).min((n - 1) as f64 * 0.7 * h);
    let (mid, slant) = ((top + tail) / 2.0, rnd.range(-0.25, 0.25) * s.reach());
    (0..n)
        .map(|k| {
            let t = k as f64 / (n - 1).max(1) as f64 - 0.5;
            let c = (t * slant + rnd.range(-0.03, 0.03) * w, mid + t * run + rnd.range(-0.03, 0.03) * h);
            let turn = |v: f64, on: bool| if on { -v } else { v };
            let o = (w / 2.0 - turn(c.0, flip & 1 != 0), h / 2.0 - turn(c.1, flip & 2 != 0));
            let (r, mm) = s.expose(px, flip, false, size, (o.0 / px.0, o.1 / px.1), rnd);
            Snap { at: (c.0 + rnd.range(-0.5, 0.5), c.1 + rnd.range(-1.0, 1.0)), image: r, size: mm }
        })
        .collect()
}

/// 別の欠陥とみなす、間の空き（mm）。
const APART: f64 = 0.8;

/// 近くにあるがくっついていない、2 つの別の欠陥（twin: 同じロールの傷のように見た目がそっくり）。→ 2 つと中心の差 mm（長さ方向に near の間）
pub fn neighbors(twin: bool, near: (f64, f64), rnd: &mut Lcg) -> (Spec, Spec, (f64, f64)) {
    loop {
        let a = Spec::new(rnd);
        let b = if twin { a.copy(0.75, rnd) } else { Spec::new(rnd) };
        // 大きな欠陥ほど離れた所が要るので、置き場所を何度か試してから選び直す
        for _ in 0..8 {
            let gap = (rnd.range(-1.0, 1.0) * if twin { 1.0 } else { 8.0 }, rnd.range(near.0, near.1));
            // 中心を結ぶ線の上で、どちらの濃さも無い所が続けば離れている
            let clear = |k: usize| {
                let t = k as f64 / 200.0;
                a.at(gap.0 * t, gap.1 * t).abs().max(b.at(gap.0 * (t - 1.0), gap.1 * (t - 1.0)).abs()) < 0.02
            };
            if (0..200).filter(|&k| clear(k)).count() as f64 / 200.0 * gap.0.hypot(gap.1) > APART {
                return (a, b, gap);
            }
        }
    }
}

/// 近くに並んだ 2 つの別の欠陥（gap: 中心の差 mm）。1 枚に両方が入ることもある
pub fn beside((a, b, gap): (Spec, Spec, (f64, f64)), px: (f64, f64), rnd: &mut Lcg) -> Vec<Snap> {
    let size = (rnd.range(90.0, 150.0) as usize, rnd.range(90.0, 130.0) as usize);
    [(&a, &b, 1.0), (&b, &a, -1.0)]
        .into_iter()
        .map(|(me, other, side)| {
            let o = (size.0 as f64 / 2.0, size.1 as f64 / 2.0);
            let (mut r, mm) = me.expose(px, 0, false, size, o, rnd);
            for (i, v) in r.px.iter_mut().enumerate() {
                let (x, y) = (((i % size.0) as f64 - o.0) * px.0 - gap.0 * side, ((i / size.0) as f64 - o.1) * px.1 - gap.1 * side);
                *v = (*v as f64 + other.contrast * other.at(x, y)).clamp(0.0, 255.0) as u8;
            }
            let c = if side > 0.0 { (0.0, 0.0) } else { gap };
            Snap { at: (c.0 + rnd.range(-0.5, 0.5), c.1 + rnd.range(-1.0, 1.0)), image: r, size: mm }
        })
        .collect()
}

/// 写した欠陥 1 つ（見た目の控え〈見分けられなければ None〉と、欠陥データの大きさ mm）
pub type Photo = (Option<Look>, (f64, f64));

fn shoot(s: &Spec, px: (f64, f64), flip: Flip, rnd: &mut Lcg) -> Photo {
    let band = rnd.unit() < 0.15;
    let (r, mm) = s.draw(px, flip, band, rnd);
    (look(&r), mm)
}

/// 1 ロット分の試し（転写なら表と裏・ピッチなら同じ面）。same[i] なら front[i] と back[i] は同じ物、ほかは別物。
pub struct Lot {
    pub kinds: Vec<usize>,
    pub same: Vec<bool>,
    pub front: Vec<Photo>,
    pub back: Vec<Photo>,
    pub flip: Flip,
}

/// fine: 1 画素の大きさ（mm。縦と横は少し違える）
pub fn lot(n: usize, transfer: bool, fine: f64, seed: u64) -> Lot {
    let mut rnd = Lcg(seed.wrapping_mul(7919) + 13);
    let (pa, pb) = ((fine, fine * 1.2), if transfer { (fine * 1.2, fine) } else { (fine, fine * 1.2) });
    let flip = if transfer { (rnd.unit() * 4.0) as Flip } else { 0 };
    let mut l = Lot { kinds: vec![], same: vec![], front: vec![], back: vec![], flip };
    for _ in 0..n {
        let s = Spec::new(&mut rnd);
        // 転写するのは汚れと油。キズは反対の面へ写らないので、裏には別の欠陥を置く
        let same = !transfer || ![1, 3].contains(&s.kind);
        let c = if same { s.copy(if transfer { 0.45 } else { 0.75 }, &mut rnd) } else { Spec::new(&mut rnd) };
        l.kinds.push(s.kind);
        l.same.push(same);
        l.front.push(shoot(&s, pa, 0, &mut rnd));
        l.back.push(shoot(&c, pb, flip, &mut rnd));
    }
    l
}

/// 比べる形に（物差しは、写した物どうしから推し量る）
pub fn shots(v: &[Photo]) -> Vec<Option<Shot<'_>>> {
    let ruler = Ruler::new(v.iter().filter_map(|p| Some((p.0.as_ref()?, p.1))));
    v.iter().map(|p| p.0.as_ref().map(|l| Shot::new(l, ruler.per(l, p.1)))).collect()
}

/// 列 1 つ（同じロールの傷が n 個。stray 個は、たまたま混じった別の欠陥〈後ろ側〉）
pub fn roll(n: usize, stray: usize, fine: f64, rnd: &mut Lcg) -> Vec<Photo> {
    let s = Spec::new(rnd);
    (0..n)
        .map(|k| {
            let c = if k + stray >= n { Spec::new(rnd) } else { s.copy(0.75, rnd) };
            shoot(&c, (fine, fine * 1.2), 0, rnd)
        })
        .collect()
}

/// 同じ物の点が、別物の点より高い割合（1 = 完全に分かれる・0.5 = 見分けられない）
pub fn auc(same: &[f64], other: &[f64]) -> f64 {
    let mut o = other.to_vec();
    o.sort_by(f64::total_cmp);
    let s: f64 = same.iter().map(|v| (o.partition_point(|x| x < v) + o.partition_point(|x| x <= v)) as f64 / 2.0).sum();
    s / (same.len() * o.len()).max(1) as f64
}

/// 見本のロットの欠陥 1 つ（表か・幅位置 mm・長さ位置 m・分類・写した物・画像）
pub struct Placed {
    pub front: bool,
    pub x: f64,
    pub y: f64,
    pub kind: i64,
    pub size: (f64, f64),
    pub image: Raster,
}

/// 見本のロット（画面の撮影と試験）: 表から裏へ転写した 5 組・それぞれの近くにたまたまある裏の欠陥・同じロールの傷の列（後ろの 1 つは別物）・
/// たまたま等間隔に並んだ別物の列・ほかの欠陥・表で 4 枚、裏へ転写した側で 3 枚に写った大きな汚れ 1 つ。裏の画像は左右が逆に写る
pub fn sample() -> Vec<Placed> {
    let mut rnd = Lcg(2027);
    let mut out: Vec<Placed> = vec![];
    let mut put = |s: &Spec, front: bool, x: f64, y: f64, rnd: &mut Lcg| {
        let (px, flip) = if front { ((0.1, 0.12), 0) } else { ((0.12, 0.1), 1) };
        let (image, size) = s.draw(px, flip, false, rnd);
        out.push(Placed { front, x, y, kind: [2, 3, 2, 3, 2, 2][s.kind], size, image });
    };
    for (k, &(kind, x)) in [(0, 262.0), (2, 498.0), (0, 731.0), (4, 1034.0), (0, 1310.0)].iter().enumerate() {
        let s = Spec::of(kind, &mut rnd);
        let y = 310.0 + k as f64 * 420.0;
        put(&s, true, x, y, &mut rnd);
        // たまたま同じ幅にある別物（1〜3 個）と、転写した物（12.9 m 先）
        for j in 0..1 + (k + 1) % 3 {
            let (dx, dy, other) = (rnd.range(-4.0, 4.0), rnd.range(2.0, 60.0) * if j % 2 == 0 { 1.0 } else { -1.0 }, Spec::new(&mut rnd));
            put(&other, false, x + dx, y + dy, &mut rnd);
        }
        let (c, dx) = (s.copy(0.5, &mut rnd), rnd.range(-1.5, 1.5));
        put(&c, false, x + dx, y + 12.9, &mut rnd);
    }
    let s = Spec::of(1, &mut rnd);
    for k in 0..6 {
        let c = if k == 4 { Spec::of(2, &mut rnd) } else { s.copy(0.8, &mut rnd) };
        let dx = rnd.range(-1.0, 1.0);
        put(&c, true, 612.0 + dx, 1500.0 + k as f64 * 1.571 + rnd.range(-0.008, 0.008), &mut rnd);
    }
    for k in 0..5 {
        let (s, dx) = (Spec::new(&mut rnd), rnd.range(-3.5, 3.5));
        put(&s, false, 905.0 + dx, 2210.0 + k as f64 * 2.204 + rnd.range(-0.02, 0.02), &mut rnd);
    }
    for _ in 0..12 {
        let (s, x, y) = (Spec::new(&mut rnd), rnd.range(40.0, 1600.0), rnd.range(20.0, 2990.0));
        put(&s, rnd.unit() < 0.5, x, y, &mut rnd);
    }
    // 大きな汚れと、それが裏へ転写した物。どちらも中心をずらして何枚にも写る
    let mut rnd = Lcg(77);
    let big = Spec::of(5, &mut rnd);
    for (front, x, y, n) in [(true, 1480.0, 820.0, 4), (false, 1481.2, 832.9, 3)] {
        let (px, flip, s) = if front { ((0.1, 0.12), 0, big.clone()) } else { ((0.12, 0.1), 1, big.copy(0.7, &mut rnd)) };
        for p in burst(&s, n, px, flip, &mut rnd) {
            out.push(Placed { front, x: x + p.at.0, y: y + p.at.1 / 1000.0, kind: 2, size: p.size, image: p.image });
        }
    }
    out
}
