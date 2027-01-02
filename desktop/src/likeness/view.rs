//! 見比べるための絵: 2 つの欠陥を、同じ縮尺・同じ向きに切り出す（検査計の画像は、カメラごとに倍率と向きが違う）。
//! 重ねた絵では、片方だけの所が面の色（表: 赤・裏: 青）、重なった所が濃い紫になる。

use super::{gray, smooth, Flip, Shot};
use crate::thumb::Raster;

/// 絵の 1 辺（px）。
const SIDE: usize = 320;
/// 欠陥の大きい方の辺に対する、絵の 1 辺（まわりの地も見える広さ）。
const ROOM: f64 = 1.7;

/// 切り出す欠陥 1 つ: 画像・控えと大きさ・向き。
pub struct Cut<'a> {
    pub image: &'a Raster,
    pub shot: &'a Shot<'a>,
    pub flip: Flip,
}

impl Cut<'_> {
    /// 1 px の大きさ（mm。分からなければ 1）。
    fn per(&self) -> (f64, f64) {
        let p = self.shot.per;
        if p.0 > 0.0 && p.1 > 0.0 {
            p
        } else {
            (1.0, 1.0)
        }
    }

    /// 欠陥の大きい方の辺（mm）。
    fn reach(&self) -> f64 {
        let (p, l) = (self.per(), self.shot.look);
        (l.w * p.0).max(l.h * p.1)
    }

    /// 欠陥の重心を真ん中に、1 辺 span mm の四角を SIDE×SIDE で読む（v: 画像と同じ並びの値・画像の外は out）。
    fn sample(&self, v: &[f64], span: f64, out: f64) -> Vec<f64> {
        let ((px, py), l, r) = (self.per(), self.shot.look, self.image);
        let step = span / SIDE as f64;
        let at = |k: usize, turn: bool| (k as f64 + 0.5 - SIDE as f64 / 2.0) * step * if turn { -1.0 } else { 1.0 };
        let mut o = Vec::with_capacity(SIDE * SIDE);
        for j in 0..SIDE {
            let y = l.at.1 + at(j, self.flip & 2 != 0) / py;
            for i in 0..SIDE {
                let x = l.at.0 + at(i, self.flip & 1 != 0) / px;
                if x < 0.0 || y < 0.0 || x > (r.w - 1) as f64 || y > (r.h - 1) as f64 {
                    o.push(out);
                    continue;
                }
                let (x0, y0) = (x as usize, y as usize);
                let (x1, y1) = ((x0 + 1).min(r.w - 1), (y0 + 1).min(r.h - 1));
                let (fx, fy) = (x - x0 as f64, y - y0 as f64);
                let row = |y: usize| v[y * r.w + x0] * (1.0 - fx) + v[y * r.w + x1] * fx;
                o.push(row(y0) * (1.0 - fy) + row(y1) * fy);
            }
        }
        o
    }
}

/// 切り出した絵（濃淡のまま。span は 2 つの大きい方に合わせるので、並べると大きさの違いも見える）。
pub fn cut(me: &Cut, other: &Cut) -> Raster {
    let px = me.sample(&gray(me.image), me.reach().max(other.reach()) * ROOM, me.shot.look.ground);
    Raster { w: SIDE, h: SIDE, ch: 1, px: px.into_iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect() }
}

/// 重ねた絵（ink: a・b の色）。
pub fn laid(a: &Cut, b: &Cut, ink: [[u8; 3]; 2]) -> Raster {
    let span = a.reach().max(b.reach()) * ROOM;
    // 濃さを自分の濃さで割って 0〜1 に（片方が薄くても形を見比べられる）
    let soak = |c: &Cut| -> Vec<f64> {
        let l = c.shot.look;
        let v = smooth(&gray(c.image), c.image.w, c.image.h, l.blur);
        // 欠陥の範囲から外れた所（地のざらつき・隣の別の欠陥）は塗らない
        let (step, per) = (span / SIDE as f64, c.per());
        let out = |k: usize, reach: f64| ((k as f64 + 0.5 - SIDE as f64 / 2.0) * step).abs() > reach * 0.8;
        let inked = |(k, g): (usize, f64)| match out(k % SIDE, l.w * per.0) || out(k / SIDE, l.h * per.1) {
            true => 0.0,
            false => ((g - l.ground) / l.dark * 2.0 - 0.6).clamp(0.0, 1.0),
        };
        c.sample(&v, span, l.ground).into_iter().enumerate().map(inked).collect()
    };
    let (sa, sb) = (soak(a), soak(b));
    let mut px = Vec::with_capacity(SIDE * SIDE * 3);
    for (p, q) in sa.into_iter().zip(sb) {
        for (x, y) in ink[0].into_iter().zip(ink[1]) {
            let wash = |ink: u8, s: f64| 1.0 - s * (1.0 - ink as f64 / 255.0) * 0.8;
            px.push((255.0 * wash(x, p) * wash(y, q)) as u8);
        }
    }
    Raster { w: SIDE, h: SIDE, ch: 3, px }
}
