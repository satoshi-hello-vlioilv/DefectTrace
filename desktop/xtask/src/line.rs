//! 検査ライン（流れる鋼板・検査カメラ・照明）を、光線をたどって立体で描く。起動画面の絵（splash.rs）が使う。
//!
//! 座標は x が板の進む向き・y が上・z が板の幅の向き。板は y = 0、幅は z = -W〜W（1 単位は板の幅の半分）。検査カメラが見る線は x = 0。
//! 描けるのは箱と円柱と板だけ（検査機はこれで足りる）。映り込みは 1 回だけたどる。

use crate::art::*;

type V = [f32; 3];

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V, k: f32) -> V {
    a.map(|v| v * k)
}
fn sub(a: V, b: V) -> V {
    add(a, mul(b, -1.0))
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V) -> V {
    mul(a, 1.0 / dot(a, a).sqrt().max(1e-9))
}
/// 光を足す
fn lit(a: Rgb, light: Rgb, k: f32) -> Rgb {
    add(a, mul(light, k))
}

/// 板の幅の半分・板の厚み・床の高さ
pub const W: f32 = 1.0;
const THICK: f32 = 0.032;
const FLOOR: f32 = -1.0;
/// 照明の光の色・検査済みの色・欠陥の枠の色
pub const LIGHT: Rgb = [0.72, 0.97, 1.0];
const DONE: Rgb = hex(0x4fe0e6);
const FOUND: Rgb = [1.25, 0.46, 0.26];

#[derive(Clone, Copy)]
pub enum Shape {
    /// 中心・半分の大きさ
    Box(V, V),
    /// 軸（1: 上下・2: 板の幅の向き）・中心・半径・長さの半分
    Cyl(usize, V, f32, f32),
}

/// 材質
#[derive(Clone, Copy)]
pub enum Mat {
    /// 明るい金属の外箱
    Body,
    /// 暗い外箱
    Dark,
    /// 板を送るロール（板が来るまでは暗い。0〜1）
    Roll(f32),
    /// 巻いた板（コイル）
    Coil,
    /// 光る印（色）
    Lamp(Rgb),
}

/// 光線が当たった所
struct Hit {
    t: f32,
    p: V,
    n: V,
    /// 稜までの距離（稜の照りに使う）
    edge: f32,
}

impl Shape {
    fn hit(&self, o: V, d: V) -> Option<Hit> {
        match *self {
            Shape::Box(c, h) => {
                let (mut near, mut far, mut ax) = (f32::MIN, f32::MAX, 0);
                for i in 0..3 {
                    let inv = 1.0 / if d[i].abs() < 1e-9 { 1e-9 } else { d[i] };
                    let (a, b) = ((c[i] - h[i] - o[i]) * inv, (c[i] + h[i] - o[i]) * inv);
                    if a.min(b) > near {
                        (near, ax) = (a.min(b), i);
                    }
                    far = far.min(a.max(b));
                }
                if near > far || near < 1e-3 {
                    return None;
                }
                let p = add(o, mul(d, near));
                let mut n = [0.0; 3];
                n[ax] = -d[ax].signum();
                let edge = (0..3).filter(|i| *i != ax).map(|i| h[i] - (p[i] - c[i]).abs()).fold(f32::MAX, f32::min);
                Some(Hit { t: near, p, n, edge })
            }
            Shape::Cyl(ax, c, r, half) => {
                let (i, j) = ((ax + 1) % 3, (ax + 2) % 3);
                let q = sub(o, c);
                // 側面
                let (a, b, k) = (d[i] * d[i] + d[j] * d[j], q[i] * d[i] + q[j] * d[j], q[i] * q[i] + q[j] * q[j] - r * r);
                let disc = b * b - a * k;
                let side = (disc > 0.0 && a > 1e-9).then(|| (-b - disc.sqrt()) / a).filter(|t| *t > 1e-3).and_then(|t| {
                    let p = add(o, mul(d, t));
                    let edge = half - (p[ax] - c[ax]).abs();
                    let mut n = [0.0; 3];
                    (n[i], n[j]) = ((p[i] - c[i]) / r, (p[j] - c[j]) / r);
                    (edge > 0.0).then_some(Hit { t, p, n, edge })
                });
                // 手前の端の面
                let cap =
                    (d[ax].abs() > 1e-6).then(|| (c[ax] - half * d[ax].signum() - o[ax]) / d[ax]).filter(|t| *t > 1e-3).and_then(|t| {
                        let p = add(o, mul(d, t));
                        let edge = r - (p[i] - c[i]).hypot(p[j] - c[j]);
                        let mut n = [0.0; 3];
                        n[ax] = -d[ax].signum();
                        (edge > 0.0).then_some(Hit { t, p, n, edge })
                    });
                match (side, cap) {
                    (Some(a), Some(b)) => Some(if a.t < b.t { a } else { b }),
                    (a, b) => a.or(b),
                }
            }
        }
    }
}

/// 板の上の欠陥（x・z・x の半分の長さ・z の半分の幅）。幅が狭い物はキズ、同じくらいの物は穴
#[derive(Clone, Copy)]
pub struct Spot {
    pub at: [f32; 2],
    pub half: [f32; 2],
}

/// 見る所。画面の中の点は、高さを 1・真ん中を 0 とし、x は右・y は下が正。
#[derive(Clone, Copy)]
pub struct Eye {
    pub from: V,
    pub at: V,
    pub zoom: f32,
    /// 見つめる点を画面の真ん中からずらす量（右・下）
    pub shift: [f32; 2],
}

impl Eye {
    /// 右・上・前と、見つめる点までの距離
    fn frame(&self) -> (V, V, V, f32) {
        let v = sub(self.at, self.from);
        let f = unit(v);
        let r = unit(cross([0.0, 1.0, 0.0], f));
        (r, cross(f, r), f, dot(v, v).sqrt())
    }

    fn ray(&self, x: f32, y: f32) -> V {
        let (r, up, f, _) = self.frame();
        unit(add(mul(f, self.zoom), add(mul(r, x - self.shift[0]), mul(up, self.shift[1] - y))))
    }

    /// 点の、画面の中の置き場
    pub fn project(&self, p: V) -> [f32; 2] {
        let (r, up, f, _) = self.frame();
        let q = sub(p, self.from);
        let k = self.zoom / dot(q, f);
        [dot(q, r) * k + self.shift[0], self.shift[1] - dot(q, up) * k]
    }

    /// こちらを向いた板の横の縁の z
    fn side(&self) -> f32 {
        W.copysign(self.from[2])
    }
}

pub struct Scene<'a> {
    pub eye: Eye,
    pub solids: Vec<(Shape, Mat)>,
    pub spots: &'a [Spot],
    /// 板の始まりと先の x
    pub ends: [f32; 2],
    /// カメラのレンズの z と高さ（見ている扇の形）
    pub lens: (&'a [f32], f32),
    /// 線状の照明の x・y（検査の線を斜めから照らす）
    pub lamp: [f32; 2],
}

/// 地（奥の藍の霧）。v は画面の上から下へ 0〜1
fn haze(v: f32) -> Rgb {
    ramp(&[(0.0, hex(0x0b2036)), (0.45, hex(0x0a1a2d)), (1.0, hex(0x050c16))], v)
}

/// まわりの明るさ（金属に映る。天井に長い照明）
fn sky(d: V) -> Rgb {
    let c = ramp(&[(0.0, hex(0x03080f)), (0.5, hex(0x0a1c30)), (0.75, hex(0x17405f)), (1.0, hex(0x0f2c46))], d[1] * 0.5 + 0.5);
    lit(c, [0.40, 0.56, 0.66], smooth(0.80, 0.97, dot(d, unit([-0.5, 0.75, -0.35]))))
}

impl Scene<'_> {
    fn nearest(&self, o: V, d: V) -> Option<(Hit, Mat)> {
        self.solids.iter().filter_map(|(s, m)| s.hit(o, d).map(|h| (h, *m))).min_by(|a, b| a.0.t.total_cmp(&b.0.t))
    }

    fn solid(&self, h: &Hit, m: Mat, d: V) -> Rgb {
        let mirror = sub(d, mul(h.n, 2.0 * dot(d, h.n)));
        let key = dot(h.n, unit([0.13, 0.87, -0.45])).max(0.0);
        let rim = 1.0 - smooth(0.0, 0.011, h.edge);
        let graze = (1.0 - dot(d, h.n).abs()).powi(4);
        // 照明が板で跳ね返って、まわりの物の下側へこぼれる
        let near = h.p[0].hypot(h.p[1] - 0.1);
        let spill = 0.16 * fall(near, 1.3) * (0.4 - 0.6 * h.n[1] - 0.3 * h.n[0] * h.p[0].signum()).max(0.0);
        let (paint, base, bounce, glass, edge) = match m {
            Mat::Lamp(c) => return c,
            Mat::Coil => (hex(0x8ba7bc), 0.10 + 0.42 * key + 0.10 * grain(h.p[2] * 34.0, 3), 0.8, 0.60, 0.10),
            Mat::Body => (hex(0x86a3ba), 0.24 + 0.46 * key, 0.9, 0.34 + 0.5 * graze, 0.20 + 0.45 * key),
            Mat::Dark => (hex(0x31475c), 0.33 + 0.42 * key, 0.5, 0.18 + 0.4 * graze, 0.10 + 0.20 * key),
            Mat::Roll(k) => (hex(0x8ea6b8), k * (0.12 + 0.40 * key + 0.05 * grain(h.p[2] * 60.0, 2)), 0.8, 0.55 * k, 0.10),
        };
        lit(lit(lit(mul(paint, base), sky(mirror), glass), LIGHT, spill * bounce), hex(0xd8f0ff), rim * edge)
    }

    /// 板の面。圧延の筋・映り込み・照明・欠陥・検査済みの印
    fn strip(&self, p: V, d: V) -> Rgb {
        let (x, z) = (p[0], p[2]);
        let cell = |a: f32, b: f32| noise((x * a).floor() as i32, (z * b).floor() as i32);
        let g = grain(z * 46.0 + 300.0, 1) * 0.5 + grain(z * 140.0 + 700.0, 2) * 0.3 + cell(150.0, 420.0) * 0.2;
        let mirror = [d[0], -d[1], d[2]];
        let mut c = lit(mul(hex(0x9db8ca), 0.18 + 0.22 * g), sky(mirror), 0.42 + 0.30 * g);
        // 物の映り込み（筋の向きにぼける: 少しずつ向きを変えて混ぜる）
        let jitter = cell(913.0, 877.0);
        for n in 0..6 {
            let j = ((n as f32 + jitter) / 6.0 - 0.5) * 0.17;
            let r = unit([mirror[0] + j * 0.4, (mirror[1] + j).max(0.01), mirror[2]]);
            if let Some((h, m)) = self.nearest(p, r) {
                // 照明そのものの像は弱く（板の上に 2 本目の線があるように見えない）
                let k = if matches!(m, Mat::Lamp(_)) { 0.05 } else { 0.17 };
                c = mix(c, self.solid(&h, m, r), k * fall(h.t, 2.6));
            }
        }
        // 照明のあたる帯と、カメラが見ている 1 本の線
        let wide = if x * self.lamp[0] > 0.0 { 0.34 } else { 0.20 };
        c = lit(c, LIGHT, 0.52 * (-(x / wide).powi(2)).exp() * (0.6 + 0.6 * g));
        c = lit(c, [1.0; 3], 1.25 * (-(x / 0.016).powi(2)).exp());
        let done = smooth(-0.01, 0.01, x);
        for s in self.spots {
            let (dx, dz) = (x - s.at[0], z - s.at[1]);
            let hole = s.half[1] > s.half[0] * 0.5;
            let q = if hole {
                (dx / s.half[0]).hypot(dz / s.half[1])
            } else {
                (dx / s.half[0]).abs().max(((dz - 0.02 * (dx * 9.0).sin()) / s.half[1]).abs())
            };
            c = mix(c, hex(0x0b1a26), 0.80 * smooth(1.25, 0.65, q));
            if hole {
                c = lit(c, [0.8, 0.9, 1.0], 0.25 * smooth(0.45, 0.0, (q - 1.15).abs()));
            }
            if x > 0.0 {
                // 見つけた欠陥の枠（四隅のかぎ）
                let (hx, hz) = (s.half[0] + 0.10, s.half[1].max(0.05) + 0.09);
                let (ax, az) = (dx.abs(), dz.abs());
                let on = |v: f32, h: f32| (v - h).abs() < 0.011;
                if ax < hx + 0.011 && az < hz + 0.011 {
                    c = lit(c, hex(0xff5b3a), 0.16);
                    if (on(ax, hx) || on(az, hz)) && ax > hx - 0.075 && az > hz - 0.062 {
                        c = FOUND;
                    }
                }
            }
        }
        if x > 0.0 {
            // 位置を測ってある印の升目
            let line = |v: f32| 1.0 - smooth(0.0, 0.012, ((v * 4.0 + 200.0).fract() - 0.5).abs() / 4.0);
            c = lit(c, DONE, done * (0.035 + 0.10 * line(x).max(line(z))));
        }
        c
    }

    fn color(&self, o: V, d: V, v: f32, far: f32) -> Rgb {
        let bg = haze(v);
        let on = |t: f32| add(o, mul(d, t));
        let first = self.nearest(o, d);
        let mut best: Option<(f32, Rgb)> = first.as_ref().map(|(h, m)| (h.t, self.solid(h, *m, d)));
        let mut put = |t: f32, c: &dyn Fn() -> Rgb| {
            if t > 0.0 && best.is_none_or(|b| t < b.0) {
                best = Some((t, c()));
            }
        };
        // こちらを向いた板の横の縁
        let t = (self.eye.side() - o[2]) / d[2];
        if (-THICK..0.0).contains(&on(t)[1]) && (self.ends[0]..self.ends[1]).contains(&on(t)[0]) {
            put(t, &|| if on(t)[0] > 0.0 { hex(0x7be6ea) } else { hex(0x9fc0d4) });
        }
        if d[1] < -1e-5 {
            let t = -o[1] / d[1];
            if on(t)[2].abs() < W && (self.ends[0]..self.ends[1]).contains(&on(t)[0]) {
                put(t, &|| self.strip(on(t), d));
            }
            let t = (FLOOR - o[1]) / d[1];
            put(t, &|| {
                let p = on(t);
                let glow = 0.20 * fall(p[0].hypot((p[2].abs() - W) * 0.8), 2.2);
                mul(lit(mul(bg, 0.9), hex(0x1a5874), glow), 1.0 - 0.45 * smooth(W + 1.2, 0.2, p[2].abs()))
            });
        }
        let solid = first.is_some_and(|(h, _)| best.is_some_and(|b| b.0 >= h.t));
        let (t, mut c) = best.map_or((f32::MAX, bg), |(t, c)| (t, mix(c, bg, 1.0 - (-(t - far + 1.6).max(0.0) * 0.085).exp())));
        // 照明から検査の線へ、斜めに落ちる光の面（板の幅だけ。端は溶かす）
        let [lx, ly] = self.lamp;
        let tp = (ly * o[0] - lx * o[1]) / (lx * d[1] - ly * d[0]);
        let p = on(tp);
        if tp > 0.0 && tp < t && (0.0..ly).contains(&p[1]) && p[2].abs() < W {
            c = lit(c, LIGHT, (0.10 + 0.22 * p[1] / ly) * smooth(W, W - 0.12, p[2].abs()));
        }
        // カメラが見ている扇（x = 0 の面）。後ろの物には薄くかける
        let tp = -o[0] / d[0];
        let p = on(tp);
        let (lenses, top) = self.lens;
        if tp < t && (0.0..top).contains(&p[1]) {
            let q = p[1] / top;
            let wide = 0.03 + W / lenses.len() as f32 * 1.02 * (1.0 - q);
            let over = if solid { 0.25 } else { 1.0 };
            for z in lenses {
                let e = (p[2] - z).abs() / wide;
                c = lit(c, [0.45, 0.95, 1.0], over * smooth(1.0, 0.93, e) * (0.11 + 0.12 * smooth(0.6, 1.0, e)) * (0.55 + 0.45 * q));
            }
        }
        c
    }

    /// w×h の絵（1 点を 2×2 に分けてならす）。
    pub fn draw(&self, w: usize, h: usize) -> Art {
        let far = self.eye.frame().3;
        let mut a = Art::new(w, h, h as f32);
        let half = 0.25 / h as f32;
        a.paint(
            |_, _| -1e4,
            |x, y| {
                let mut sum = [0.0; 3];
                for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let (x, y) = (x + i * half, y + j * half);
                    let d = self.eye.ray(x - 0.5 * w as f32 / h as f32, y - 0.5);
                    // 明るすぎる所をなだらかに抑える
                    let soft = |v: f32| if v < 0.7 { v } else { 1.0 - 0.3 * (-(v - 0.7) / 0.3).exp() };
                    sum = add(sum, self.color(self.eye.from, d, y, far).map(soft));
                }
                (mul(sum, 0.25), 1.0)
            },
        );
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_meets_the_front_of_a_box_and_the_side_of_a_roll() {
        let h = Shape::Box([0.0, 0.0, 5.0], [1.0, 1.0, 1.0]).hit([0.0; 3], [0.0, 0.0, 1.0]).unwrap();
        assert!((h.t - 4.0).abs() < 1e-5 && h.n == [0.0, 0.0, -1.0]);
        let h = Shape::Cyl(1, [0.0, 0.0, 5.0], 2.0, 1.0).hit([0.0; 3], [0.0, 0.0, 1.0]).unwrap();
        assert!((h.t - 3.0).abs() < 1e-5 && h.n[2] < -0.99);
        assert!(Shape::Box([3.0, 0.0, 5.0], [1.0; 3]).hit([0.0; 3], [0.0, 0.0, 1.0]).is_none(), "横を通る");
    }
}
