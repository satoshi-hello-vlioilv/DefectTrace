//! 形の近さ（一致率の主役）。欠陥の濃淡を細かい升目（`FINE`×`FINE`。横と縦を別々に広がりでそろえた物）に写した控えから、
//! 4 つの見方で比べて掛け合わせる。1 つでも大きく違えば「形が違う」になる:
//! - 輪郭と濃淡の重なり: 横と縦をそれぞれ広がりでそろえて重ねる（引き伸ばされ方の違いに強い）
//! - 姿の重なり: 縦横の比をそのままに、全体の大きさだけをそろえて重ねる（人が見て重ねたときの見え方に近い）
//! - 細長さ: 縦横の比の近さ
//! - 姿勢と偏り: 傾き・尾がどちらへ伸びるか・真ん中への集まり方・濃淡のむらの近さ

use super::{smooth, Flip, Look};

/// 細かい升目の数（1 辺）と、それが覆う広がり（標準偏差の何倍まで。一様な円は 2 倍で縁）。
pub const FINE: usize = 48;
pub const SPAN: f64 = 2.4;
/// 重ねるときの升目の数（1 辺）と、姿の絵が覆う広がり。
const N: usize = 24;
const WIDE: f64 = 4.0;
const CELLS: usize = N * N;

/// 比べる欠陥 1 つ: 見た目の控えと、1 画素の大きさ（幅・長さ mm。分からなければ 0）。重ねる 2 枚の絵は、作ったときに 1 度だけ用意する。
pub struct Shot<'a> {
    pub look: &'a Look,
    pub per: (f64, f64),
    /// 輪郭と濃淡の絵（横と縦を別々にそろえた）・姿の絵（縦横の比のまま）
    map: [u8; CELLS],
    body: [u8; CELLS],
    lean: Lean,
}

/// 姿勢と偏り（広がりを 1 とした座標での、濃さの重みつきの平均）。
#[derive(Clone, Copy, Default)]
struct Lean {
    /// 傾き（左右か上下が逆になると符号が変わる）・横の偏り・縦の偏り（尾の伸びる側）
    tilt: f64,
    tail: (f64, f64),
    /// 横・縦の真ん中への集まり方・濃淡のむら
    peak: (f64, f64),
    mottle: f64,
}

impl Lean {
    fn of(fine: &[u8]) -> Lean {
        let at = |k: usize| ((k as f64 + 0.5) / FINE as f64 * 2.0 - 1.0) * SPAN;
        let (mut m, mut l) = (0.0, Lean::default());
        for (i, v) in fine.iter().enumerate().filter(|(_, v)| **v > 0) {
            let (v, x, y) = (*v as f64 / 128.0, at(i % FINE), at(i / FINE));
            m += v;
            l.tilt += v * x * y;
            l.tail = (l.tail.0 + v * x.powi(3), l.tail.1 + v * y.powi(3));
            l.peak = (l.peak.0 + v * x.powi(4), l.peak.1 + v * y.powi(4));
            l.mottle += v * v;
        }
        for v in [&mut l.tilt, &mut l.tail.0, &mut l.tail.1, &mut l.peak.0, &mut l.peak.1, &mut l.mottle] {
            *v /= f64::max(m, 1e-9);
        }
        l
    }

    /// 違い（0 = 同じ）。相手 b を向き f に直してから比べる
    fn gap(&self, b: &Lean, f: Flip) -> f64 {
        let (sx, sy) = (if f & 1 != 0 { -1.0 } else { 1.0 }, if f & 2 != 0 { -1.0 } else { 1.0 });
        let d = [
            2.0 * (self.tilt - b.tilt * sx * sy),
            self.tail.0 - b.tail.0 * sx,
            self.tail.1 - b.tail.1 * sy,
            0.5 * (self.peak.0 - b.peak.0),
            0.5 * (self.peak.1 - b.peak.1),
            0.5 * (self.mottle - b.mottle),
        ];
        d.iter().map(|v| v * v).sum::<f64>().sqrt()
    }
}

impl<'a> Shot<'a> {
    pub fn new(look: &'a Look, per: (f64, f64)) -> Shot<'a> {
        let fine: Vec<f64> = look.fine.iter().map(|v| *v as f64).collect();
        // 隣の升目とならす（小さな欠陥・細い線は、1 画素のずれや傾きの違いだけで重ならなくなる）
        let even = |v: Vec<f64>| -> [u8; CELLS] {
            let s = smooth(&v, N, N, 1);
            std::array::from_fn(|i| s[i].round() as u8)
        };
        let half = (0..CELLS).map(|i| {
            let (x, y) = (i % N * 2, i / N * 2);
            (fine[y * FINE + x] + fine[y * FINE + x + 1] + fine[(y + 1) * FINE + x] + fine[(y + 1) * FINE + x + 1]) / 4.0
        });
        // 姿の絵: 横と縦の広がりの比を戻し、全体の大きさ（広がりの積の平方根）だけをそろえて読む
        let (w, h) = spread(look, per);
        let s = (w * h).sqrt();
        let soft = smooth(&fine, FINE, FINE, 1);
        let at = |k: usize, r: f64| (((k as f64 + 0.5) / N as f64 * 2.0 - 1.0) * WIDE * r / SPAN + 1.0) / 2.0 * FINE as f64 - 0.5;
        let last = (FINE - 1) as f64 - 1e-6;
        let body = (0..CELLS).map(|i| {
            let (x, y) = (at(i % N, s / w), at(i / N, s / h));
            if !(0.0..=last).contains(&x) || !(0.0..=last).contains(&y) {
                return 0.0;
            }
            let (x0, y0) = (x as usize, y as usize);
            let (fx, fy) = (x - x0 as f64, y - y0 as f64);
            let row = |y: usize| soft[y * FINE + x0] * (1.0 - fx) + soft[y * FINE + x0 + 1] * fx;
            row(y0) * (1.0 - fy) + row(y0 + 1) * fy
        });
        Shot { look, per, map: even(half.collect()), body: even(body.collect()), lean: Lean::of(&look.fine) }
    }

    /// 広がり（mm。物差しが無ければ px）。
    pub(super) fn spread(&self, mm: bool) -> (f64, f64) {
        spread(self.look, if mm { self.per } else { (0.0, 0.0) })
    }
}

fn spread(l: &Look, per: (f64, f64)) -> (f64, f64) {
    let p = if per.0 > 0.0 && per.1 > 0.0 { per } else { (1.0, 1.0) };
    (l.dev.0 * p.0, l.dev.1 * p.1)
}

/// 重なりの割合（同じ升目の小さい方の合計 ÷ 大きい方の合計）。b は向き f に直して重ねる。
fn overlap(a: &[u8; CELLS], b: &[u8; CELLS], f: Flip) -> f64 {
    let (mut lo, mut hi) = (0u32, 0u32);
    for y in 0..N {
        let yb = if f & 2 != 0 { N - 1 - y } else { y };
        let (ra, rb) = (&a[y * N..(y + 1) * N], &b[yb * N..(yb + 1) * N]);
        let mut add = |p: u8, q: u8| {
            lo += p.min(q) as u32;
            hi += p.max(q) as u32;
        };
        if f & 1 != 0 {
            ra.iter().zip(rb.iter().rev()).for_each(|(p, q)| add(*p, *q));
        } else {
            ra.iter().zip(rb).for_each(|(p, q)| add(*p, *q));
        }
    }
    lo as f64 / hi.max(1) as f64
}

/// 形の近さ（0〜1）と、いちばん合う向き。slim: 細長さの近さ（縦横の比の、小さい方 ÷ 大きい方）
pub fn form(a: &Shot, b: &Shot, slim: f64, flips: &[Flip]) -> (f64, Flip) {
    // 別物どうしでも重心をそろえれば半分ほどは重なるので、そこを 0 に近くする
    let over = |o: f64, lo: f64, room: f64| ((o - lo) / room).clamp(0.0, 1.0);
    let one = |f: Flip| {
        let (m, s) = (over(overlap(&a.map, &b.map, f), 0.35, 0.55), over(overlap(&a.body, &b.body, f), 0.25, 0.6));
        (m * s).sqrt() * (-0.6 * a.lean.gap(&b.lean, f)).exp()
    };
    let (v, f) = flips.iter().map(|&f| (one(f), f)).fold((-1.0, 0), |m, x| if x.0 > m.0 { x } else { m });
    // 見た目の言い方（80% 以上で「よく似ている」）に合う目盛りへ
    ((v.max(0.0) * slim).sqrt(), f)
}
