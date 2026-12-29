//! 起動画面の絵を描く。作るとき ui/build.rs が呼び、画面（ui/src/views/splash.rs）が重ねて動かす。
//!
//! 絵は検査ライン（line.rs）。アルミニウム板が 3 本のロールに挟まれ、真ん中のロールに沿った頂点を、4 台のカメラが正反射で撮る。
//! 板は手前へ流れ、撮る線を越えた所から検査済みになり、欠陥に枠が付く。
//! 板の先が、起動の段ごとに次の区切りを越える。動かすため、検査した板がまだ無い絵（ground）と、全部検査した絵の違う所（strip）と、
//! 板の手前にある物だけの絵（over）を書き出す。画面は strip を板の先の線まで見せ（線の外では ground と同じ色なので、切り口は板の先だけになる）、
//! 板と一緒に動く汚れと枠を重ね、over で隠す。板の上の点の置き場は表（rows）で渡す。
//! 置き場は、窓を 1728×1152（論理 px）としたときの物。

use crate::art::*;
use crate::icon::{self, WHITE};
use crate::line::{turn, Eye, Mat, Rig, Scene, Shape, Wrap, THICK, W};

/// 窓の大きさ（論理 px）と、絵の細かさ（利用者の画面 125% で等倍）
pub const FRAME: [f32; 2] = [1728.0, 1152.0];
const SHARP: f32 = 1.25;
/// 区切り（起動の段が済むと板の先が越える所）の x
const GATES: [f32; 3] = [1.32, 1.76, 2.24];
/// 起動したときの板の先の x（手前の照明に隠れない所）
const START: f32 = 1.02;
/// コイル（板の始まり）の x と、検査の線を越えた所の x
const COIL: f32 = -4.0;
const LINE: f32 = 0.04;
/// 板の先が進む、いちばん手前の x
const NEAR: f32 = 3.6;
const EYE: Eye = Eye { from: EYE_FROM, at: [0.0, 0.30, 0.0], zoom: 1.35, shift: [0.245, -0.080] };
const EYE_FROM: [f32; 3] = [5.8, 3.2, 2.7];
/// 板を挟む 3 本のロール
const WRAP: Wrap = Wrap { middle: 0.26, side: 0.13, apart: 0.62, drop: 0.25 };
/// カメラを、撮る線の真上から倒す角度（度。負は板の来る側）。照明は反対の側へ同じだけ倒す（正反射）
const ANGLE: f32 = -35.0;
/// カメラの z と、レンズの高さ
const CAMERAS: [f32; 4] = [-0.66, -0.22, 0.22, 0.66];
const LENS: f32 = 0.98;
/// カメラを吊る梁の、撮る線からの遠さ
const HEAD: f32 = LENS + 0.49;
/// 照明の、撮る線からの遠さ
const LAMP: f32 = 0.56;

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

/// 検査機: カメラ・照明（どちらも撮る線の真上に立てて組み、反対の側へ同じだけ倒す）と、倒さない物
/// （板を挟む 3 本のロール・柱・奥のコイル・板を送るロールと側枠）。手前の 3 本のロールが区切り（lit: その明るさ。板が来るまでは暗い）
fn machine(lit: f32) -> [Rig; 3] {
    let glow = Mat::Lamp([0.35, 1.15, 1.2]);
    let tilt = ANGLE.to_radians();
    let flat = -WRAP.drop;
    let out = W + 0.24;

    let mut cameras = vec![(Shape::Box([0.0, HEAD, 0.0], [0.15, 0.085, W + 0.34]), Mat::Body)];
    for z in CAMERAS {
        cameras.push((Shape::Box([0.0, LENS + 0.265, z], [0.13, 0.15, 0.13]), Mat::Dark));
        cameras.push((Shape::Box([0.133, LENS + 0.335, z + 0.075], [0.004, 0.012, 0.022]), glow));
        cameras.push((Shape::Cyl(1, [0.0, LENS + 0.075, z], 0.088, 0.06), Mat::Body));
        cameras.push((Shape::Cyl(1, [0.0, LENS + 0.005, z], 0.072, 0.014), Mat::Lamp([0.20, 0.72, 0.78])));
    }
    let light = vec![
        (Shape::Box([0.0, LAMP + 0.050, 0.0], [0.040, 0.030, W + 0.22]), Mat::Body),
        (Shape::Box([0.0, LAMP + 0.010, 0.0], [0.042, 0.011, W + 0.17]), Mat::Lamp([0.62, 1.0, 1.12])),
    ];

    // 真ん中のロールは板の幅の内に収め、板の陰に隠す
    let press = flat + WRAP.side;
    let mut frame = vec![
        (Shape::Cyl(2, [0.0, -WRAP.middle, 0.0], WRAP.middle - THICK, W - 0.02), Mat::Roll(1.0)),
        (Shape::Cyl(2, [0.0, -WRAP.middle, 0.0], 0.05, W + 0.15), Mat::Dark),
        (Shape::Cyl(2, [-WRAP.apart, press, 0.0], WRAP.side, W + 0.13), Mat::Roll(1.0)),
        (Shape::Cyl(2, [WRAP.apart, press, 0.0], WRAP.side, W + 0.13), Mat::Roll(1.0)),
        (Shape::Cyl(2, [COIL, flat - 1.02, 0.0], 1.02, W), Mat::Coil),
    ];
    frame.extend([-3.0, -1.7].map(|x| (Shape::Cyl(2, [x, flat - THICK - 0.16, 0.0], 0.16, W + 0.12), Mat::Roll(1.0))));
    frame.extend(GATES.map(|x| (Shape::Cyl(2, [x, flat - 0.115, 0.0], 0.075, W + 0.13), Mat::Roll(lit))));
    let up = |x: f32, z: f32, low: f32, top: f32, wide: f32, mat| {
        (Shape::Box([x, (low + top) / 2.0, z], [wide, (top - low) / 2.0, wide * 0.8]), mat)
    };
    let rail = W + 0.19;
    let base = flat - 0.27;
    for side in [-1.0, 1.0] {
        let z = side * rail;
        // カメラの柱
        frame.push(up(HEAD * tilt.sin(), side * out, base, HEAD * tilt.cos(), 0.075, Mat::Body));
        // 照明は、カメラの柱から伸ばした腕で支える（撮る線と真ん中のロールの前に、柱を立てない）
        let ([lx, ly, _], back) = (turn([0.0, LAMP + 0.050, 0.0], -tilt), HEAD * tilt.sin());
        frame.push((Shape::Box([(lx + back) / 2.0, ly, side * out], [(lx - back) / 2.0, 0.028, 0.026]), Mat::Dark));
        // ロールの軸受けと、それを載せる側枠
        frame.push((Shape::Box([0.66, base - 0.03, z], [1.66, 0.045, 0.035]), Mat::Dark));
        for (x, y, r) in [(0.0, -WRAP.middle, 0.075), (-WRAP.apart, press, 0.075), (WRAP.apart, press, 0.075)]
            .into_iter()
            .chain(GATES.map(|x| (x, flat - 0.115, 0.055)))
        {
            frame.push((Shape::Box([x, y, z], [r, r, 0.05]), Mat::Dark));
            frame.push(up(x, z, base, y, 0.03, Mat::Dark));
        }
    }
    [Rig { tilt, parts: cameras }, Rig { tilt: -tilt, parts: light }, Rig { tilt: 0.0, parts: frame }]
}

/// 点の、画面の中の置き場（奥行きで割る前の論理 px の x・y と、奥行き）
fn lens(p: [f32; 3]) -> [f32; 3] {
    let [x, y, k] = EYE.lens(p);
    [0.5 * FRAME[0] * k + x * FRAME[1], 0.5 * FRAME[1] * k + y * FRAME[1], k]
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
        out.extend(lines.into_iter().map(|p| (k >= 6, Path(p))));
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
        a.paint(|x, y| p.dist(x - edge, y - edge) - half, |_, _| (if second { hex(0x7be6ea) } else { WHITE }, 1.0));
    }
    part("word", &a, [0, 0, a.w, a.h], false)
}

/// 起動画面の絵の全部: icon・word・ground（検査した板がまだ無い絵）・strip（全部検査した絵の、ground と違う所）。
pub fn parts() -> Vec<Part> {
    let (w, h) = ((FRAME[0] * SHARP) as usize, (FRAME[1] * SHARP) as usize);
    let scene = |end, lit| Scene {
        eye: EYE,
        rigs: machine(lit),
        wrap: WRAP,
        ends: [COIL, end],
        angle: ANGLE.to_radians(),
        lens: (&CAMERAS, LENS),
        lamp: LAMP,
    };
    let (mut ground, mut full) = (scene(LINE, 0.4).draw(w, h), scene(NEAR, 1.0).draw(w, h));
    // こぼれる光は同じ物を足す（板の外で 2 枚の色が違わないように）
    let glow = ground.bloom();
    ground.shine(&glow, 0.9);
    full.shine(&glow, 0.9);
    // 縁の 1 点まで重なるよう、囲みは少し広げる（縮めたとき端の点が抜けると、下の絵がのぞく）
    let area = |a: &Art, b: &Art| {
        let [x0, y0, x1, y1] = a.differs(b);
        [x0.saturating_sub(4), y0.saturating_sub(4), (x1 + 4).min(w), (y1 + 4).min(h)]
    };
    let strip = part("strip", &full, area(&ground, &full), true);
    let over = scene(NEAR, 1.0).over(full);
    vec![
        Part { name: "icon", at: [0.0, 0.0, 84.0, 84.0], png: icon::png(168) },
        word(150.0),
        part("ground", &ground, [0, 0, w, h], true),
        strip,
        part("over", &over, area(&over, &Art::new(w, h, over.s)), true),
    ]
}

/// 板の上の点を画面に置くための表: 始まりの x・間・間ごとの、板の真ん中の置き場（奥行きで割る前の x・y と、奥行き。ロールに沿って曲がる所も入る）と、
/// 幅の向き・上の向きに 1 進んだときの増え方。
pub struct Rows {
    pub from: f32,
    pub step: f32,
    pub rows: Vec<[f32; 3]>,
    pub across: [f32; 3],
    pub up: [f32; 3],
}

pub fn rows() -> Rows {
    const STEP: f32 = 0.04;
    let rows = (0..=((NEAR - COIL) / STEP).ceil() as usize).map(|i| COIL + i as f32 * STEP);
    let grow = |p: [f32; 3]| [0, 1, 2].map(|i: usize| lens(p)[i] - lens([0.0; 3])[i]);
    Rows {
        from: COIL,
        step: STEP,
        rows: rows.map(|x| lens([x, WRAP.at(x).0, 0.0])).collect(),
        across: grow([0.0, 0.0, W]),
        up: grow([0.0, 1.0, 0.0]),
    }
}

/// 板の先の x（起動したとき・いちばん手前）と、両脇のロールまでの x（板がロールに沿って曲がる所）
pub const TRAVEL: [f32; 2] = [START, NEAR];
pub const APART: f32 = WRAP.apart;

/// 区切り: 板の x と、灯を置く点（左の軸受けの上。論理 px）。
pub fn gates() -> [[f32; 3]; 3] {
    GATES.map(|x| {
        let [u, v, k] = lens([x, -WRAP.drop - 0.065, -W - 0.19]);
        [x, u / k, v / k]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::view;

    /// カメラから撮る線まで・撮る線から照明までの道すじ（どちらも板の幅いっぱい）に物があると、その物が検査画像に写る。
    /// 板を挟むロールも例外ではない。見て「間にある」と感じる幅まで空ける。
    #[test]
    fn nothing_but_the_strip_is_seen_by_the_cameras() {
        let rigs = machine(1.0);
        for (angle, far) in [(ANGLE.to_radians(), LENS), (-ANGLE.to_radians(), LAMP)] {
            for z in [-1.0, -0.5, 0.0, 0.5, 1.0].map(|k| k * W) {
                for lean in [-0.12, -0.06, 0.0, 0.06, 0.12] {
                    let d = turn([0.0, 1.0, 0.0], angle + lean);
                    let hit = rigs.iter().filter_map(|r| r.nearest([0.0, 0.001, z], d)).map(|(h, _)| h.t).fold(f32::MAX, f32::min);
                    assert!(hit > far - 0.02, "角度 {angle}・ずれ {lean}・z {z}: {hit} の所に物がある（{far} まで空ける）");
                }
            }
        }
    }

    /// 真ん中のロールは板の陰に隠れ、カメラの視野は板の幅を越えない（越えると、板の脇のロールが写る）。
    #[test]
    fn the_cameras_see_no_further_than_the_strip() {
        let wide = view(CAMERAS.len(), 0.0);
        assert!(CAMERAS.iter().all(|z| z.abs() + wide <= W), "視野の端が板の外に出る");
    }

    /// 板は両脇のロールの下で平らになり、頂点は撮る線に来る。
    #[test]
    fn the_strip_hugs_the_middle_roll() {
        let y = |x: f32| WRAP.at(x).0;
        assert!(y(0.0).abs() < 1e-6 && y(0.1) < 0.0 && y(-0.1) == y(0.1));
        assert!((y(WRAP.apart) + WRAP.drop).abs() < 1e-3 && y(2.0) == -WRAP.drop);
        let steps = (0..700).map(|i| (y((i + 1) as f32 * 1e-3) - y(i as f32 * 1e-3)).abs()).fold(0.0, f32::max);
        assert!(steps < 1.5e-3 * WRAP.hug().tan().max(0.7), "つなぎ目で段にならない: {steps}");
    }

    #[test]
    fn the_strip_passes_the_gates_in_order() {
        let g = gates().map(|g| g[0]);
        assert!(LINE < TRAVEL[0] && TRAVEL[0] < g[0] && g[0] < g[1] && g[1] < g[2] && g[2] < TRAVEL[1]);
    }

    /// 表から出す置き場は、板の面の点の置き場と同じ（ロールに沿って曲がる所も）。
    #[test]
    fn the_rows_follow_the_strip() {
        let r = rows();
        for x in [-3.9, -1.3, -0.3, 0.0, 0.13, 0.41, 0.62, 1.5, 3.59] {
            for z in [-1.0, 0.2, 1.0] {
                let v = (x - r.from) / r.step;
                let (a, b) = (r.rows[v as usize], r.rows[v as usize + 1]);
                let p = [0, 1, 2].map(|i: usize| a[i] + (b[i] - a[i]) * v.fract() + r.across[i] * z);
                let q = lens([x, WRAP.at(x).0, z * W]);
                let off = (p[0] / p[2] - q[0] / q[2]).hypot(p[1] / p[2] - q[1] / q[2]);
                assert!(off < 0.6, "x {x}・z {z}: {off} px ずれる");
            }
        }
    }
}
