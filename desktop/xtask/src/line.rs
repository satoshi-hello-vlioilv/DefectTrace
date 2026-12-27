//! 検査ライン（流れるアルミニウム板・検査カメラ・照明）を、光線をたどって立体で描く。起動画面の絵（splash.rs）が使う。
//!
//! 座標は x が板の進む向き・y が上・z が板の幅の向き（-W〜W。1 単位は板の幅の半分）。検査カメラが撮る線は x = 0・y = 0。
//! 板はたわむので、3 本のロールで挟み、真ん中のロールに沿わせた頂点を撮る（Wrap）。見方は正反射: 撮る線に立てた垂線から、
//! カメラと照明を反対の側へ同じ角度だけ倒す（Scene::angle。どちらも撮る線の真上に立てて組み、Rig::tilt で倒す）。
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

/// 撮る線（z の軸）を中心に、板の進む向きへ a（ラジアン）だけ倒す
pub fn turn([x, y, z]: V, a: f32) -> V {
    let (s, c) = a.sin_cos();
    [x * c + y * s, y * c - x * s, z]
}

/// 板の幅の半分・板の厚み・床の高さ
pub const W: f32 = 1.0;
pub const THICK: f32 = 0.032;
const FLOOR: f32 = -1.15;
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

/// 検査機の部品のまとまり。撮る線を中心に tilt だけ倒して置く（0 なら倒さない）
pub struct Rig {
    pub tilt: f32,
    pub parts: Vec<(Shape, Mat)>,
}

/// 3 本のロールで挟んだ板の形。真ん中のロール（下）が板を持ち上げ、両脇のロール（上）が押さえる。板の上の面の高さを答える。
#[derive(Clone, Copy)]
pub struct Wrap {
    /// 板の上の面で測った、真ん中と両脇のロールの半径
    pub middle: f32,
    pub side: f32,
    /// 両脇のロールまでの x と、そこで板が下がる深さ
    pub apart: f32,
    pub drop: f32,
}

impl Wrap {
    /// 板がロールに沿う角度（ラジアン）。両方のロールに接する線の傾き
    pub fn hug(&self) -> f32 {
        let r = self.middle + self.side;
        let rise = r - self.drop;
        self.apart.atan2(rise) - (r / self.apart.hypot(rise)).acos()
    }

    /// 板の上の面の高さと、傾き
    pub fn at(&self, x: f32) -> (f32, f32) {
        let (v, a) = (x.abs(), self.hug());
        let near = self.apart - v;
        let (y, k) = if v < self.middle * a.sin() {
            let c = (self.middle * self.middle - v * v).sqrt();
            (c - self.middle, -v / c)
        } else if near <= 0.0 {
            (-self.drop, 0.0)
        } else if near < self.side * a.sin() {
            let c = (self.side * self.side - near * near).sqrt();
            (self.side - c - self.drop, -near / c)
        } else {
            (self.middle * (a.cos() - 1.0) - (v - self.middle * a.sin()) * a.tan(), -a.tan())
        };
        (y, k * x.signum())
    }
}

/// 光線が当たった所
pub struct Hit {
    pub t: f32,
    p: V,
    n: V,
    /// 稜までの距離（稜の照りに使う）
    edge: f32,
}

impl Rig {
    pub fn nearest(&self, o: V, d: V) -> Option<(Hit, Mat)> {
        let (lo, ld) = if self.tilt == 0.0 { (o, d) } else { (turn(o, -self.tilt), turn(d, -self.tilt)) };
        let (h, m) = self.parts.iter().filter_map(|(s, m)| s.hit(lo, ld).map(|h| (h, *m))).min_by(|a, b| a.0.t.total_cmp(&b.0.t))?;
        Some((Hit { p: add(o, mul(d, h.t)), n: turn(h.n, self.tilt), ..h }, m))
    }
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
    pub rigs: [Rig; 3],
    pub wrap: Wrap,
    pub spots: &'a [Spot],
    /// 板の始まりと先の x
    pub ends: [f32; 2],
    /// カメラを倒す角度（ラジアン）。照明は反対の側へ同じだけ倒れている（正反射）
    pub angle: f32,
    /// カメラのレンズの z と、撮る線からの遠さ（見ている扇の形）
    pub lens: (&'a [f32], f32),
    /// 線状の照明の、撮る線からの遠さ
    pub lamp: f32,
}

/// n 台で板の幅を分けて撮るときの、1 台の視野の幅の半分（q: 撮る線 0 〜 レンズ 1）
pub fn view(n: usize, q: f32) -> f32 {
    0.03 + W / n as f32 * 1.02 * (1.0 - q)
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
        self.rigs.iter().filter_map(|r| r.nearest(o, d)).min_by(|a, b| a.0.t.total_cmp(&b.0.t))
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
            Mat::Roll(k) => (
                hex(0x8ea6b8),
                k * (0.09 + 0.30 * key + 0.05 * grain(h.p[2] * 60.0, 2) + 0.24 * h.n[2].abs()),
                0.25,
                0.36 * k,
                0.10 + 0.30 * h.n[2].abs(),
            ),
        };
        lit(lit(lit(mul(paint, base), sky(mirror), glass), LIGHT, spill * bounce), hex(0xd8f0ff), rim * edge)
    }

    /// 下を向く光線が、板の面に当たる所（t）
    fn on_strip(&self, o: V, d: V) -> Option<f32> {
        let level = |y: f32| (y - o[1]) / d[1];
        let (from, to) = (level(0.0).max(0.0), level(-self.wrap.drop));
        let on = |t: f32| add(o, mul(d, t));
        let seen = |t: f32| on(t)[2].abs() < W && (self.ends[0]..self.ends[1]).contains(&on(t)[0]);
        let (a, b) = (on(from)[0], on(to)[0]);
        if a.min(b) < self.wrap.apart && a.max(b) > -self.wrap.apart {
            // 山の所: 細かく進み、面をまたいだ所を挟んで探す
            let above = |t: f32| on(t)[1] > self.wrap.at(on(t)[0]).0;
            const N: usize = 40;
            let mut last = (from, true);
            for i in 1..N {
                let t = from + (to - from) * i as f32 / N as f32;
                let now = above(t);
                if now != last.1 {
                    let hit =
                        (0..14).fold(
                            [last.0, t],
                            |[a, b], _| if above((a + b) / 2.0) == last.1 { [(a + b) / 2.0, b] } else { [a, (a + b) / 2.0] },
                        )[1];
                    if seen(hit) {
                        return Some(hit);
                    }
                }
                last = (t, now);
            }
        }
        // 平らな所（山の下には板が無い）
        (to > 0.0 && seen(to) && on(to)[0].abs() >= self.wrap.apart).then_some(to)
    }

    /// 板の面。圧延の筋・映り込み・照明・欠陥・検査済みの印
    fn strip(&self, p: V, d: V) -> Rgb {
        let (x, z) = (p[0], p[2]);
        let cell = |a: f32, b: f32| noise((x * a).floor() as i32, (z * b).floor() as i32);
        let g = grain(z * 46.0 + 300.0, 1) * 0.5 + grain(z * 140.0 + 700.0, 2) * 0.3 + cell(150.0, 420.0) * 0.2;
        let n = unit([-self.wrap.at(x).1, 1.0, 0.0]);
        let facing = dot(d, n);
        if facing > 0.0 {
            return mul(hex(0x31475c), 0.35);
        }
        let mirror = sub(d, mul(n, 2.0 * facing));
        let mut c = lit(mul(hex(0xb4c4cf), 0.18 + 0.22 * g), sky(mirror), 0.42 + 0.30 * g);
        // 物の映り込み（筋の向きにぼける: 少しずつ向きを変えて混ぜる）
        let jitter = cell(913.0, 877.0);
        for n in 0..6 {
            let j = ((n as f32 + jitter) / 6.0 - 0.5) * 0.17;
            let r = unit([mirror[0] + j * 0.4, (mirror[1] + j).max(0.01), mirror[2]]);
            // 映すのは外箱と照明だけ（板を挟むロールは、撮る所に映らない置き方をしている）。照明の像は弱く（2 本目の線に見えない）
            if let Some((h, m)) = self.nearest(p, r).filter(|(_, m)| matches!(m, Mat::Body | Mat::Lamp(_))) {
                let k = if matches!(m, Mat::Lamp(_)) { 0.05 } else { 0.17 };
                c = mix(c, self.solid(&h, m, r), k * fall(h.t, 2.6));
            }
        }
        // 両脇のロールが触れる所の影
        c = mul(c, 1.0 - 0.45 * fall((x.abs() - self.wrap.apart).abs() - 0.01, 0.13));
        // 照明のあたる帯と、カメラが見ている 1 本の線
        c = lit(c, LIGHT, 0.36 * (-(x / 0.17).powi(2)).exp() * (0.6 + 0.6 * g));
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
        let top = self.wrap.at(on(t)[0]).0;
        if (top - THICK..top).contains(&on(t)[1]) && (self.ends[0]..self.ends[1]).contains(&on(t)[0]) {
            put(t, &|| match on(t)[0] {
                x if x > self.wrap.apart => hex(0x7be6ea),
                // 奥のロールの下へ入るほど暗い
                x => mix(hex(0x9fc0d4), hex(0x142433), -x / 0.5),
            });
        }
        if d[1] < -1e-5 {
            if let Some(t) = self.on_strip(o, d) {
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
        // 撮る線から a だけ倒した面と光線が交わる所（面の上の遠さ・幅の向きの置き場）
        let cross = |a: f32| {
            let (o, d) = (turn(o, -a), turn(d, -a));
            let tp = -o[0] / d[0];
            (tp > 0.0 && tp < t).then(|| add(o, mul(d, tp)))
        };
        // 照明から撮る線へ落ちる光の面（板の幅だけ。端は溶かす）
        if let Some([_, r, z]) = cross(-self.angle).filter(|p| (0.0..self.lamp).contains(&p[1]) && p[2].abs() < W) {
            c = lit(c, LIGHT, if solid { 0.4 } else { 1.0 } * (0.05 + 0.13 * r / self.lamp) * smooth(W, W - 0.12, z.abs()));
        }
        // カメラが見ている扇（撮る線まで）。後ろの物には少し薄くかける
        let (lenses, top) = self.lens;
        if let Some([_, r, at]) = cross(self.angle).filter(|p| (0.0..top).contains(&p[1])) {
            let q = r / top;
            let wide = view(lenses.len(), q);
            let over = if solid { 0.40 } else { 1.0 };
            // となりの扇と重なる所を 2 度明るくしない
            let beam = |z: &f32| {
                let e = (at - z).abs() / wide;
                smooth(1.0, 0.93, e) * (0.11 + 0.14 * smooth(0.6, 1.0, e)) * (0.75 + 0.25 * q)
            };
            c = lit(c, [0.45, 0.95, 1.0], over * lenses.iter().map(beam).fold(0.0, f32::max));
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
