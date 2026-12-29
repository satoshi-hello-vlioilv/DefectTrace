//! 絵を描く仕組み（アイコンと起動画面の地が使う）。形は「中心からの距離」（SDF）、塗りは場所の関数で書き、
//! 塗り重ね（paint）・足す光（light）・切り抜き（mask）の 3 つを重ねる。どの大きさでも同じ式で描け、縮めても潰れない。
//! 色は sRGB の 0〜1、透け具合を掛けた形で持つ。書き出すとき、暗い濃淡が段に見えないよう 1 段より小さい粒を足す。

pub type Rgb = [f32; 3];

pub const fn hex(h: u32) -> Rgb {
    [((h >> 16) & 255) as f32 / 255.0, ((h >> 8) & 255) as f32 / 255.0, (h & 255) as f32 / 255.0]
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// 色の並び（0〜1 の置き場と色）から t の色。
pub fn ramp(stops: &[(f32, Rgb)], t: f32) -> Rgb {
    let k = stops.iter().position(|s| s.0 >= t).unwrap_or(stops.len() - 1);
    if k == 0 {
        return stops[0].1;
    }
    let (a, b) = (stops[k - 1], stops[k]);
    mix(a.1, b.1, (t - a.0) / (b.0 - a.0).max(1e-6))
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 光や影の広がり（距離 0 以下で 1、r 離れると 1/e²）。
pub fn fall(d: f32, r: f32) -> f32 {
    let t = d.max(0.0) / r;
    (-2.0 * t * t).exp()
}

pub fn round_rect(x: f32, y: f32, c: [f32; 2], h: [f32; 2], r: f32) -> f32 {
    let (qx, qy) = ((x - c[0]).abs() - h[0] + r, (y - c[1]).abs() - h[1] + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

pub fn circle(x: f32, y: f32, c: [f32; 2], r: f32) -> f32 {
    (x - c[0]).hypot(y - c[1]) - r
}

/// 楕円（縁の近くで正しい距離に近い）。
pub fn ellipse(x: f32, y: f32, c: [f32; 2], r: [f32; 2]) -> f32 {
    ((x - c[0]) / r[0]).hypot((y - c[1]) / r[1]) * r[0].min(r[1]) - r[0].min(r[1])
}

/// へこみの無い多角形（右回り）。
pub fn polygon(x: f32, y: f32, p: &[[f32; 2]]) -> f32 {
    let side = |k: usize| {
        let (a, b) = (p[k], p[(k + 1) % p.len()]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        ((y - a[1]) * -dx + (x - a[0]) * dy) / dx.hypot(dy)
    };
    (0..p.len()).map(side).fold(f32::MIN, f32::max)
}

/// 線分までの距離。
fn to_segment(x: f32, y: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let h = (((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0.0, 1.0);
    (x - a[0] - dx * h).hypot(y - a[1] - dy * h)
}

/// 円弧の点（度。0 が右・90 が下。n 本の線分に分ける）。
pub fn arc(c: [f32; 2], r: f32, from: f32, to: f32, n: usize) -> impl Iterator<Item = [f32; 2]> {
    (0..=n).map(move |i| {
        let t = (from + (to - from) * i as f32 / n as f32).to_radians();
        [c[0] + r * t.cos(), c[1] + r * t.sin()]
    })
}

/// 折れ線（曲線は細かく分けた物）。
pub struct Path(pub Vec<[f32; 2]>);

impl Path {
    /// いちばん近い所までの距離。
    pub fn dist(&self, x: f32, y: f32) -> f32 {
        self.0.windows(2).map(|w| to_segment(x, y, w[0], w[1])).fold(f32::MAX, f32::min)
    }
}

/// 決まった乱数（場所ごとに同じ値。0〜1）。
pub fn noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) & 0xffff) as f32 / 65535.0
}

/// 滑らかな 1 次元のむら（圧延の筋。0〜1）。
pub fn grain(v: f32, seed: i32) -> f32 {
    let i = v.floor();
    let f = smooth(0.0, 1.0, v - i);
    noise(i as i32, seed) * (1.0 - f) + noise(i as i32 + 1, seed) * f
}

/// アルミニウム板のロール目（-1〜1。0 が平ら）。圧延の油がつぶれて残した細かなくぼみ（オイルピット）が、進む向きに伸びて並ぶ。
/// 鋼板のヘアラインのように端から端まで通る筋ではなく、短く途切れる。使う所で、ごく薄く掛ける。
/// across: 板の幅の向き・along: 進む向き（どちらも板の幅の半分を 1 とする）
pub fn roll_marks(across: f32, along: f32) -> f32 {
    let layer = |wide: f32, long: f32, seed: i32| {
        let u = across * wide + 500.0;
        let col = |i: f32| grain(along * long + 60.0 * noise(i as i32, seed), seed * 4096 + i as i32);
        col(u.floor()) + (col(u.floor() + 1.0) - col(u.floor())) * smooth(0.0, 1.0, u.fract())
    };
    (layer(26.0, 1.3, 1) * 0.40 + layer(62.0, 2.6, 2) * 0.35 + layer(130.0, 5.0, 3) * 0.25) * 2.0 - 1.0
}

/// 汚れの濃さ（0〜1）: 板の進む向きに伸びた紡錘形（圧延で付いた物は伸びる）。真ん中が濃く、両脇はやわらかく、先端と後端は板へ溶けて消える。
/// p・half は幅の向き・進む向きの順
pub fn stain(p: [f32; 2], half: [f32; 2]) -> f32 {
    let t = (p[1] / half[1]).clamp(-1.0, 1.0);
    let body = 1.0 - t * t;
    let cloud = 0.80 + 0.20 * grain(p[1] / half[1] * 3.0 + 9.0, 4);
    fall(p[0].abs(), half[0] * (0.35 + 0.65 * body)) * body * body * cloud
}

/// 汚れ（stain）の濃さが同じ所をつないだ輪 N 枚（薄い方から。幅の向き・進む向きを、それぞれの半分の長さを 1 として）。
/// 同じ濃さで重ねると、縁と両端のぼけた汚れになる。動く汚れを、絵を作り直さずに描くため
pub fn stain_rings<const N: usize>() -> [Vec<[f32; 2]>; N] {
    const SIDE: usize = 12;
    let at = |u: f32, t: f32| stain([u, t], [1.0, 1.0]);
    let top = (-100..=100).map(|i| at(0.0, i as f32 / 100.0)).fold(0.0, f32::max);
    std::array::from_fn(|k| {
        let level = top * (k as f32 + 0.5) / N as f32;
        // 濃さが level を切る所を、内（濃い）と外（薄い）で挟んで探す
        let cut = |f: &dyn Fn(f32) -> f32, inner: f32, outer: f32| {
            (0..30).fold([inner, outer], |[a, b], _| if f((a + b) / 2.0) > level { [(a + b) / 2.0, b] } else { [a, (a + b) / 2.0] })[0]
        };
        let mid = (-100..=100).map(|i| i as f32 / 100.0).max_by(|a, b| at(0.0, *a).total_cmp(&at(0.0, *b))).expect("点がある");
        let [from, to] = [-1.0, 1.0].map(|end| cut(&|t| at(0.0, t), mid, end));
        let right = (0..=SIDE).map(|i| {
            // 両端ほど細かく
            let t = from + (to - from) * (0.5 - 0.5 * (i as f32 / SIDE as f32 * std::f32::consts::PI).cos());
            [cut(&|u| at(u, t), 0.0, 2.0), t]
        });
        let right: Vec<_> = right.collect();
        right.iter().copied().chain(right.iter().rev().map(|[u, t]| [-u, *t])).collect()
    })
}

pub struct Art {
    pub w: usize,
    pub h: usize,
    /// 1 単位あたりの px
    pub s: f32,
    px: Vec<[f32; 4]>,
}

/// 全部の点に f(x, y, 点) を当てる（行を分けて同時に）。
fn rows<T: Send>(px: &mut [T], w: usize, s: f32, f: impl Fn(f32, f32, &mut T) + Sync) {
    let each = (px.len() / w).div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get())).max(1);
    std::thread::scope(|sc| {
        for (k, part) in px.chunks_mut(each * w).enumerate() {
            let f = &f;
            sc.spawn(move || {
                for (i, p) in part.iter_mut().enumerate() {
                    f(((i % w) as f32 + 0.5) / s, ((i / w + k * each) as f32 + 0.5) / s, p);
                }
            });
        }
    });
}

/// こぼれる光（Art::bloom）
pub struct Bloom {
    w: usize,
    h: usize,
    k: f32,
    px: Vec<Rgb>,
}

impl Art {
    pub fn new(w: usize, h: usize, s: f32) -> Art {
        Art { w, h, s, px: vec![[0.0; 4]; w * h] }
    }

    fn each(&mut self, f: impl Fn(f32, f32, &mut [f32; 4]) + Sync) {
        rows(&mut self.px, self.w, self.s, f);
    }

    /// 形 dist（単位）の内側を、col（色と濃さ）で塗り重ねる。
    pub fn paint(&mut self, dist: impl Fn(f32, f32) -> f32 + Sync, col: impl Fn(f32, f32) -> (Rgb, f32) + Sync) {
        let s = self.s;
        self.each(|x, y, p| {
            let cov = (0.5 - dist(x, y) * s).clamp(0.0, 1.0);
            if cov > 0.0 {
                let (c, a) = col(x, y);
                let a = (a * cov).clamp(0.0, 1.0);
                for i in 0..3 {
                    p[i] = c[i] * a + p[i] * (1.0 - a);
                }
                p[3] = a + p[3] * (1.0 - a);
            }
        });
    }

    /// 光を足す（塗ってある所だけが明るくなる。白く飛びきらない）。
    pub fn light(&mut self, c: Rgb, amount: impl Fn(f32, f32) -> f32 + Sync) {
        self.each(|x, y, p| {
            let v = amount(x, y);
            if v > 0.0 && p[3] > 0.0 {
                for i in 0..3 {
                    p[i] += (p[3] - p[i]).max(0.0) * (c[i] * v).min(1.0);
                }
            }
        });
    }

    /// 透け具合に amount を掛ける。
    pub fn fade(&mut self, amount: impl Fn(f32, f32) -> f32 + Sync) {
        self.each(|x, y, p| {
            let k = amount(x, y);
            p.iter_mut().for_each(|v| *v *= k);
        });
    }

    /// 形の外を消す。
    pub fn mask(&mut self, dist: impl Fn(f32, f32) -> f32 + Sync) {
        let s = self.s;
        self.fade(|x, y| (0.5 - dist(x, y) * s).clamp(0.0, 1.0));
    }

    /// k×k を 1 つにまとめる（細かい絵を縮めてなめらかにする）。
    pub fn shrink(&self, k: usize) -> Art {
        let (w, h) = (self.w / k, self.h / k);
        let mut out = Art::new(w, h, self.s / k as f32);
        for j in 0..h * k {
            for i in 0..w * k {
                let (a, b) = (self.px[j * self.w + i], &mut out.px[j / k * w + i / k]);
                for c in 0..4 {
                    b[c] += a[c] / (k * k) as f32;
                }
            }
        }
        out
    }

    /// 明るい所のまわりへこぼれる光（1/8 に縮めてぼかした物）。shine で足す。
    pub fn bloom(&self) -> Bloom {
        const Q: usize = 8;
        const R: i64 = 6;
        let (w, h) = (self.w / Q, self.h / Q);
        let mut b: Vec<Rgb> = (0..w * h)
            .map(|n| {
                let mut sum = [0.0; 3];
                for k in 0..Q * Q {
                    let p = self.px[(n / w * Q + k / Q) * self.w + n % w * Q + k % Q];
                    sum = [0, 1, 2].map(|c: usize| sum[c] + (p[c] - 0.72).max(0.0));
                }
                sum.map(|v| v / (Q * Q) as f32)
            })
            .collect();
        for step in [[1, 0], [0, 1]].repeat(3) {
            let src = b.clone();
            for (n, p) in b.iter_mut().enumerate() {
                let (x, y) = ((n % w) as i64, (n / w) as i64);
                let mut sum = [0.0; 3];
                for r in -R..=R {
                    let q = src[(y + r * step[1]).clamp(0, h as i64 - 1) as usize * w + (x + r * step[0]).clamp(0, w as i64 - 1) as usize];
                    sum = [0, 1, 2].map(|c: usize| sum[c] + q[c]);
                }
                *p = sum.map(|v| v / (2 * R + 1) as f32);
            }
        }
        Bloom { w, h, k: 1.0 / Q as f32, px: b }
    }

    /// こぼれた光を足す。
    pub fn shine(&mut self, b: &Bloom, amount: f32) {
        let at = |x: usize, y: usize| b.px[y.min(b.h - 1) * b.w + x.min(b.w - 1)];
        let k = b.k;
        rows(&mut self.px, self.w, 1.0, |x, y, p| {
            let (fx, fy) = ((x * k - 0.5).max(0.0), (y * k - 0.5).max(0.0));
            let (ix, iy, tx, ty) = (fx as usize, fy as usize, fx.fract(), fy.fract());
            let v = mix(mix(at(ix, iy), at(ix + 1, iy), tx), mix(at(ix, iy + 1), at(ix + 1, iy + 1), tx), ty);
            for c in 0..3 {
                p[c] = (p[c] + v[c] * amount).min(1.0);
            }
        });
    }

    /// 同じ大きさの 2 枚で、色が違う所の囲み（左・上・右・下。px）。
    pub fn differs(&self, other: &Art) -> [usize; 4] {
        let mut a = [self.w, self.h, 0, 0];
        for (i, _) in self.px.iter().zip(&other.px).enumerate().filter(|(_, (p, q))| (0..3).any(|c| (p[c] - q[c]).abs() > 1.0 / 510.0)) {
            let (x, y) = (i % self.w, i / self.w);
            a = [a[0].min(x), a[1].min(y), a[2].max(x + 1), a[3].max(y + 1)];
        }
        a
    }

    /// RGBA（8 ビット・透け具合を掛けない形）。
    pub fn rgba(&self, dither: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len() * 4);
        for (n, p) in self.px.iter().enumerate() {
            let a = p[3];
            let g = if dither { noise((n % self.w) as i32, (n / self.w) as i32) - 0.5 } else { 0.0 };
            for v in &p[..3] {
                out.push(if a > 0.0 { ((v / a).clamp(0.0, 1.0) * 255.0 + g).round().clamp(0.0, 255.0) as u8 } else { 0 });
            }
            out.push((a.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        out
    }
}
