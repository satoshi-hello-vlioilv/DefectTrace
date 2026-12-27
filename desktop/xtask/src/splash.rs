//! 起動画面の絵を描く。作るとき ui/build.rs が呼び、画面（ui/src/views/splash.rs）が重ねて動かす。
//!
//! 絵は検査ライン（line.rs）。鋼板が検査カメラの下をくぐり、手前へ流れてくる。線を越えた所から検査済みになり、欠陥に枠が付く。
//! 板の先が、起動の段ごとに次の区切りを越える。動かすため、検査した板がまだ無い絵（ground）と、全部検査した絵の違う所（strip）の
//! 2 枚を書き出す。画面は strip を板の先の線まで見せる（線の外では 2 枚は同じ色なので、切り口は板の先だけになる）。
//! 置き場は、窓を 1728×1152（論理 px）としたときの物。

use crate::art::*;
use crate::icon::{self, WHITE};
use crate::line::{Eye, Mat, Scene, Shape, Spot, W};

/// 窓の大きさ（論理 px）と、絵の細かさ（利用者の画面 125% で等倍）
pub const FRAME: [f32; 2] = [1728.0, 1152.0];
const SHARP: f32 = 1.25;
/// 区切り（起動の段が済むと板の先が越える所）の x
const GATES: [f32; 3] = [1.16, 1.70, 2.32];
/// 起動したときの板の先の x（手前の照明に隠れない所）
const START: f32 = 0.84;
/// コイル（板の始まり）の x と、検査の線を越えた所（目盛りの 0）の x
const COIL: f32 = -4.4;
const LINE: f32 = 0.04;
/// 板の先の目盛り 1 つの幅（板の真ん中で測った論理 px）と、いちばん手前の x
const STEP: f32 = 7.0;
const NEAR: f32 = 3.6;
const EYE: Eye = Eye { from: [6.3, 2.95, 1.55], at: [0.0, 0.50, 0.0], zoom: 1.58, shift: [0.185, -0.075] };
/// カメラの z と、レンズの高さ
const CAMERAS: [f32; 4] = [-0.66, -0.22, 0.22, 0.66];
const LENS: f32 = 1.095;
/// 照明の x・y
const LAMP: [f32; 2] = [0.72, 0.17];

const SPOTS: [Spot; 8] = [
    Spot { at: [-1.30, -0.30], half: [0.050, 0.050] },
    Spot { at: [-0.62, 0.42], half: [0.22, 0.012] },
    Spot { at: [0.98, -0.30], half: [0.050, 0.050] },
    Spot { at: [1.02, 0.42], half: [0.17, 0.010] },
    Spot { at: [1.42, 0.06], half: [0.055, 0.045] },
    Spot { at: [1.42, -0.70], half: [0.20, 0.010] },
    Spot { at: [1.94, 0.52], half: [0.050, 0.050] },
    Spot { at: [2.02, -0.34], half: [0.20, 0.010] },
];

/// 絵 1 枚と、窓の中の置き場（論理 px の x・y・幅・高さ）。
pub struct Part {
    pub name: &'static str,
    pub at: [f32; 4],
    pub png: Vec<u8>,
}

/// 絵の一部（左・上・右・下。px）を書き出す。
fn part(name: &'static str, a: &Art, [x0, y0, x1, y1]: [usize; 4], dither: bool) -> Part {
    let all = a.rgba(dither);
    let cut: Vec<u8> = (y0..y1).flat_map(|y| &all[(y * a.w + x0) * 4..(y * a.w + x1) * 4]).copied().collect();
    let (w, h) = (x1 - x0, y1 - y0);
    Part { name, at: [x0, y0, w, h].map(|v| v as f32 / SHARP), png: icon::png_of(w as u32, h as u32, &cut) }
}

/// 検査機: 梁と柱・4 台のカメラ・斜めから照らす線状の照明・奥のコイル・板を送るロールと側枠。
/// 手前の 3 本のロールが区切り（lit: その明るさ。板が来るまでは暗い）
fn machine(lit: f32) -> Vec<(Shape, Mat)> {
    let glow = Mat::Lamp([0.35, 1.15, 1.2]);
    let out = W + 0.24;
    let mut v =
        vec![(Shape::Box([0.0, 1.595, 0.0], [0.15, 0.085, W + 0.34]), Mat::Body), (Shape::Cyl(2, [COIL, -1.02, 0.0], 1.02, W), Mat::Coil)];
    for z in [-out, out] {
        v.push((Shape::Box([0.0, 0.55, z], [0.10, 1.0, 0.075]), Mat::Body));
        v.push((Shape::Box([0.0, -0.42, z], [0.26, 0.05, 0.14]), Mat::Dark));
        v.push((Shape::Box([0.103, 1.05, z], [0.004, 0.24, 0.014]), glow));
    }
    for z in CAMERAS {
        v.push((Shape::Box([0.0, 1.36, z], [0.13, 0.15, 0.13]), Mat::Dark));
        v.push((Shape::Box([0.133, 1.43, z + 0.075], [0.004, 0.012, 0.022]), glow));
        v.push((Shape::Cyl(1, [0.0, 1.17, z], 0.088, 0.06), Mat::Body));
        v.push((Shape::Cyl(1, [0.0, 1.10, z], 0.072, 0.014), Mat::Lamp([0.20, 0.72, 0.78])));
    }
    // 照明は 1 本。カメラの視野（x = 0 の面）にも、板に映った像が視野に入る所にも置かず、手前の低い所から斜めに照らす
    let [x, y] = LAMP;
    let away = x.signum();
    v.push((Shape::Box([x + 0.045 * away, y + 0.012, 0.0], [0.050, 0.050, W + 0.20]), Mat::Body));
    // 光る面は検査の線の側。上の縁にも細く見える（白は検査の線だけに使う）
    v.push((Shape::Box([x - 0.012 * away, y + 0.020, 0.0], [0.010, 0.052, W + 0.13]), Mat::Lamp([0.50, 0.90, 1.05])));
    v.extend([-out, out].map(|z| (Shape::Box([x * 0.5 + 0.05 * away, y + 0.012, z], [x.abs() * 0.5 + 0.05, 0.030, 0.040]), Mat::Dark)));
    v.extend([-3.0, -1.5].map(|x| (Shape::Cyl(2, [x, -0.20, 0.0], 0.16, W + 0.12), Mat::Roll(1.0))));
    v.extend(GATES.map(|x| (Shape::Cyl(2, [x, -0.115, 0.0], 0.075, W + 0.13), Mat::Roll(lit))));
    // ロールを支える側枠と軸受け
    let rail = W + 0.19;
    for z in [-rail, rail] {
        v.push((Shape::Box([1.21, -0.150, z], [1.11, 0.030, 0.028]), Mat::Dark));
        v.extend(GATES.map(|x| (Shape::Box([x, -0.115, z], [0.060, 0.050, 0.050]), Mat::Dark)));
    }
    v
}

/// 画面の中の点（line.rs の測り方）を論理 px に。
fn px(p: [f32; 2]) -> [f32; 2] {
    [0.5 * FRAME[0] + p[0] * FRAME[1], (0.5 + p[1]) * FRAME[1]]
}

/// 板の真ん中の x を、目盛り（途中は小数）に。
fn tick(x: f32) -> f32 {
    let y = |x: f32| px(EYE.project([x, 0.0, 0.0]))[1];
    (y(x) - y(LINE)) / STEP
}

/// 名前の字「DefectTrace」（このアプリだけの字。同じ太さの線で組む）。1 単位は大文字の高さ。
/// 字ごとの線（後ろの語 Trace なら true）と、全体の幅を返す。
fn letters() -> (Vec<(bool, Path)>, f32) {
    let c = |x: f32| arc([x + 0.34, 0.66], 0.34, -48.0, -312.0, 28).collect::<Vec<_>>();
    let e = |x: f32| [vec![[x, 0.66], [x + 0.68, 0.66]], arc([x + 0.34, 0.66], 0.34, 0.0, -312.0, 32).collect()].concat();
    let bar = |x: f32| vec![[x, 0.34], [x + 0.36, 0.34]];
    // 字の幅と、次の字までの空き
    let word: [(char, f32, f32); 11] = [
        ('D', 0.76, 0.21),
        ('e', 0.68, 0.15),
        ('f', 0.36, 0.13),
        ('e', 0.68, 0.20),
        ('c', 0.60, 0.13),
        ('t', 0.36, 0.27),
        ('T', 0.70, 0.02),
        ('r', 0.34, 0.12),
        ('a', 0.68, 0.22),
        ('c', 0.60, 0.17),
        ('e', 0.68, 0.0),
    ];
    let (mut out, mut x) = (vec![], 0.0);
    for (k, (ch, w, gap)) in word.into_iter().enumerate() {
        let lines = match ch {
            'D' => {
                vec![[vec![[x, 1.0], [x, 0.0], [x + 0.26, 0.0]], arc([x + 0.26, 0.5], 0.5, -90.0, 90.0, 40).collect(), vec![[x, 1.0]]]
                    .concat()]
            }
            'e' => vec![e(x)],
            'c' => vec![c(x)],
            'f' => vec![[vec![[x + 0.15, 1.0]], arc([x + 0.35, 0.20], 0.20, 180.0, 275.0, 16).collect()].concat(), bar(x)],
            't' => vec![[vec![[x + 0.15, 0.08]], arc([x + 0.35, 0.80], 0.20, 180.0, 85.0, 16).collect()].concat(), bar(x)],
            'T' => vec![vec![[x, 0.0], [x + 0.70, 0.0]], vec![[x + 0.35, 0.0], [x + 0.35, 1.0]]],
            'r' => vec![vec![[x, 0.32], [x, 1.0]], arc([x + 0.27, 0.59], 0.27, 180.0, 285.0, 16).collect()],
            _ => vec![arc([x + 0.34, 0.66], 0.34, 0.0, 360.0, 48).collect(), vec![[x + 0.68, 0.32], [x + 0.68, 1.0]]],
        };
        out.extend(lines.into_iter().map(|p| (k >= 6, Path::new(p))));
        x += w + gap;
    }
    (out, x)
}

/// 名前の字を px（大文字の高さ）で描く。置き場は 0・0 からの大きさだけを使う。
fn word(px: f32) -> Part {
    let (lines, w) = letters();
    let (edge, half) = (0.06, 0.058);
    let mut a = Art::new(((w + 2.0 * edge) * px) as usize, ((1.0 + 2.0 * edge) * px) as usize, px);
    for (second, p) in lines {
        a.paint(|x, y| p.near(x - edge, y - edge).d - half, |_, _| (if second { hex(0x7be6ea) } else { WHITE }, 1.0));
    }
    part("word", &a, [0, 0, a.w, a.h], false)
}

/// 起動画面の絵の全部: icon・word・ground（検査した板がまだ無い絵）・strip（全部検査した絵の、ground と違う所）。
pub fn parts() -> Vec<Part> {
    let (w, h) = ((FRAME[0] * SHARP) as usize, (FRAME[1] * SHARP) as usize);
    let draw = |end, lit| {
        Scene { eye: EYE, solids: machine(lit), spots: &SPOTS, ends: [COIL, end], lens: (&CAMERAS, LENS), lamp: LAMP }.draw(w, h)
    };
    let (mut ground, mut full) = (draw(LINE, 0.4), draw(NEAR, 1.0));
    // こぼれる光は同じ物を足す（板の外で 2 枚の色が違わないように）
    let glow = ground.bloom();
    ground.shine(&glow, 0.9);
    full.shine(&glow, 0.9);
    // 縁の 1 点まで重なるよう、囲みは少し広げる（縮めたとき端の点が抜けると、下の絵がのぞく）
    let [x0, y0, x1, y1] = ground.differs(&full);
    let area = [x0.saturating_sub(4), y0.saturating_sub(4), (x1 + 4).min(w), (y1 + 4).min(h)];
    vec![
        Part { name: "icon", at: [0.0, 0.0, 84.0, 84.0], png: icon::png(168) },
        word(150.0),
        part("ground", &ground, [0, 0, w, h], true),
        part("strip", &full, area, true),
    ]
}

/// 板の先の縁（目盛りごとの、左の端の x・y と右の端の x・y。論理 px）。
pub fn edges() -> Vec<[f32; 4]> {
    // 板の真ん中が 目盛り k に当たる x を、挟んで探す
    let at = |k: usize| {
        (0..40).fold([LINE, NEAR], |[a, b], _| if tick((a + b) / 2.0) < k as f32 { [(a + b) / 2.0, b] } else { [a, (a + b) / 2.0] })[0]
    };
    (0..=tick(NEAR) as usize)
        .map(|k| {
            let [a, b] = [-W, W].map(|z| px(EYE.project([at(k), -0.012, z])));
            [a[0], a[1], b[0], b[1]]
        })
        .collect()
}

/// 起動したときの板の先（目盛り）。
pub fn start() -> f32 {
    tick(START)
}

/// 区切り: 目盛りと、灯を置く点（左の軸受けの上。論理 px）。
pub fn gates() -> [[f32; 3]; 3] {
    GATES.map(|x| {
        let [u, v] = px(EYE.project([x, -0.065, -W - 0.19]));
        [tick(x), u, v]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// カメラとその前の線の間に物があると、その物が検査画像に写る（照明の本体も）。見て「間にある」と感じる幅まで空ける。
    #[test]
    fn nothing_stands_in_the_view_of_the_cameras() {
        for (shape, _) in machine(1.0) {
            let (at, half) = match shape {
                Shape::Box(at, half) => (at, half),
                Shape::Cyl(axis, at, r, len) => (at, [0, 1, 2].map(|i| if i == axis { len } else { r })),
            };
            let meets = |i: usize, lo: f32, hi: f32| at[i] + half[i] > lo && at[i] - half[i] < hi;
            let seen = meets(0, -0.5, 0.5) && meets(1, 0.0, LENS - 0.01) && meets(2, -W, W);
            assert!(!seen, "視野に入る物: {at:?} {half:?}");
        }
    }

    #[test]
    fn the_strip_passes_the_gates_in_order() {
        let g = gates().map(|g| g[0]);
        assert!(0.0 < start() && start() < g[0] && g[0] < g[1] && g[1] < g[2] && g[2] < tick(NEAR));
    }
}
