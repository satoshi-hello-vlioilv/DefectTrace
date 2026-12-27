//! アプリの絵（しるし・アイコン）を描く。作るとき ui/build.rs が呼ぶ（外のプログラムを起こさない）。
//!
//! しるし「軌跡の D」: 巻いたコイル（鋼板の帯）がそのまま頭文字の D になる。帯の端から渦を内へたどる（Trace）と、中心の欠陥（Defect）に着く。
//! 帯は進むほど明るくなり、橙は欠陥だけに使う（起動画面 splash.rs の絵でも、橙は欠陥の枠だけ）。
//! 32px までは 1 周の閉じた D と欠陥だけにする（縮めても潰れず、P に見えない）。40px からが 2 周の渦。
//! 描いた物は .ico・.png にして書き出す（リポジトリには置かない。同じ絵を 2 か所に持たない）。

use crate::art::*;
use flate2::{write::ZlibEncoder, Compression, Crc};
use std::io::Write;

/// .ico に入れる大きさ（Windows が表示の倍率と置き場で選ぶ）
pub const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

/// 色
const INK0: Rgb = hex(0x071322);
const INK1: Rgb = hex(0x0f2c4c);
const INK2: Rgb = hex(0x1f5681);
const CYAN: Rgb = hex(0x4fe0e6);
pub const WHITE: Rgb = [1.0; 3];
const CORAL: Rgb = hex(0xff5b3a);

/// しるし（座標は、中心が 0・アイコンの 1 辺が 1）
struct Mark {
    path: Path,
    /// 帯の幅の半分
    w: f32,
    /// 欠陥の中心（x）と半径
    dot: [f32; 2],
}

/// 弧の半径の外・渦の間かく・弧の中心から左の辺まで
const R: f32 = 0.294;
const GAP: f32 = 0.122;
const LEFT: f32 = 0.236;

/// 2 周の渦（40px から）。
fn mark() -> Mark {
    let mut p = vec![[-LEFT, R]];
    for k in 0..2 {
        let (r, x) = (R - GAP * k as f32, -LEFT + GAP * k as f32);
        let e = if k == 0 { 0.095 } else { 0.060 };
        p.extend(arc([x + e, -r + e], e, 180.0, 270.0, 14));
        p.extend(arc([0.0, 0.0], r, -90.0, 90.0, 64));
        if k == 0 {
            // 内へ 1 つ移って、また上る（角は小さく: 左下が大きく開くと P に見える）
            let e = 0.050;
            p.extend(arc([x + GAP + e, r - e], e, 90.0, 180.0, 10));
        } else {
            p.push([-0.010, r]);
        }
    }
    Mark { path: Path::new(p), w: 0.039, dot: [0.031, 0.062] }
}

/// 1 周の閉じた D（小さい絵）と、その弧の中心。線の太さ・左の辺・上下の辺を画素の境目に合わせる（またがると、線が 2 列に薄まる）。
fn small_mark(size: u32) -> (Mark, [f32; 2]) {
    let s = size as f32;
    let (w, half, wide) = ((0.104 * s).round().max(2.0), (0.352 * s).round(), (0.62 * s).round());
    let left = ((s - wide) / 2.0).ceil();
    let (r, x) = (half - w / 2.0, left + w / 2.0);
    let (cx, e) = (left + wide - w / 2.0 - r, 0.080 * s);
    let l = cx - x;
    let mut p = vec![[-l, r]];
    p.extend(arc([-l + e, -r + e], e, 180.0, 270.0, 10));
    p.extend(arc([0.0, 0.0], r, -90.0, 90.0, 48));
    p.push([-l, r]);
    let px = |v: f32| v / s;
    let path = Path::new(p.into_iter().map(|q| q.map(px)).collect());
    let dot = [px(left + wide / 2.0 - cx), 0.108];
    (Mark { path, w: px(w / 2.0), dot }, [px(cx), 0.5])
}

/// 帯の色（t: 道のり 0〜1）
pub fn band(t: f32) -> Rgb {
    ramp(&[(0.0, hex(0x1f6f9f)), (0.30, hex(0x2fa9cf)), (0.62, hex(0x7be6ea)), (1.0, WHITE)], t)
}

/// 帯を塗る。at は場所ごとの折れ線への近さ、keep は塗る道のり（0〜1）の範囲。
/// steel: 鋼板の筋の強さ（小さい絵は 0）。
pub fn ribbon(a: &mut Art, at: &Field<Near>, w: f32, keep: [f32; 2], steel: f32) {
    let inside = |x: f32, y: f32| {
        let n = at.at(x, y);
        if n.t < keep[0] || n.t > keep[1] {
            9.0
        } else {
            n.d - w
        }
    };
    a.paint(inside, |x, y| {
        let n = at.at(x, y);
        let u = n.side / w;
        let g = (grain(u * 13.0 + 40.0, 3) - 0.5) * 0.60 + (grain(u * 34.0 + 90.0, 4) - 0.5) * 0.40;
        let c = mix(band(n.t), hex(0x0d3a5c), 0.20 * (0.5 - g) * steel);
        // 光は左上から: 上の縁は照り、下の縁はわずかに陰る
        let edge = |dx: f32, dy: f32| smooth(-0.16, 0.10, (at.at(x + dx * w, y + dy * w).d - w) / w);
        let lit = edge(-0.14, -0.19);
        let shade = edge(0.16, 0.22);
        (mix(mix(c, hex(0x0b2f4d), 0.34 * shade), WHITE, 0.62 * lit), 1.0)
    });
}

/// 欠陥の玉（左上から光）。
pub fn defect(a: &mut Art, c: [f32; 2], r: f32) {
    let col = move |x: f32, y: f32| {
        ramp(&[(0.0, hex(0xffe0b8)), (0.45, hex(0xff8a4a)), (1.0, CORAL)], (x - c[0] + r * 0.35).hypot(y - c[1] + r * 0.4) / (r * 1.5))
    };
    a.paint(move |x, y| circle(x, y, c, r), move |x, y| (col(x, y), 1.0));
}

/// size×size の RGBA（行ごとに並べた 1 つの列）。
pub fn rgba(size: u32) -> Vec<u8> {
    let (fine, k) = (size >= 40, if size >= 128 { 2 } else { 8 });
    let n = (size * k) as usize;
    let mut a = Art::new(n, n, n as f32);
    // 弧の中心（D は左の辺から弧の中心までが弧の半径より短いので、見た目の真ん中に合わせて右へずらす）
    let (m, c) = if fine { (mark(), [0.530, 0.5]) } else { small_mark(size) };
    // 地（角の丸い四角）。まわりの空きも画素の境目に合わせる
    let half = 0.5 - (size as f32 * 0.036).floor() / size as f32;
    let plate = move |x: f32, y: f32| round_rect(x, y, [0.5, 0.5], [half, half], 0.212);
    let near = Field::new(&a, Near { d: 9.0, t: 0.0, side: 9.0 }, |x, y| m.path.near(x - c[0], y - c[1]));
    let dot = [c[0] + m.dot[0], c[1]];

    a.paint(plate, |x, y| (ramp(&[(0.0, INK0), (0.55, INK1), (1.0, INK2)], 0.35 * x + 0.65 * (1.0 - y)), 1.0));
    a.light(hex(0x2f7fb0), |x, y| 0.30 * fall((x - 0.55).hypot(y - 0.5), 0.40));
    a.paint(|_, _| -1.0, |x, y| (hex(0x02070f), 0.60 * fall(near.at(x - 0.004, y - 0.018).d - m.w, 0.030)));
    a.light(CYAN, |x, y| {
        let n = near.at(x, y);
        0.40 * n.t * n.t * fall(n.d - m.w, 0.045)
    });
    ribbon(&mut a, &near, m.w, [0.0, 1.0], if size >= 96 { 1.0 } else { 0.0 });
    a.light(CORAL, |x, y| 0.95 * fall(circle(x, y, dot, m.dot[1]), if fine { 0.070 } else { 0.045 }));
    defect(&mut a, dot, m.dot[1]);
    // 地の縁の明るい線（暗いタスクバーでも形が溶けない。小さい絵は 1px ぶんの太さで濃く）
    let (w, all) = if fine { (0.010, 0.16) } else { (1.0 / size as f32, 0.34) };
    a.light(hex(0xa8dcff), |x, y| {
        let on = 1.0 - ((plate(x, y) + w * 0.5).abs() / (w * 0.5)).min(1.0).powi(4);
        on * (all + 0.40 * (1.0 - y).powi(2))
    });
    a.mask(plate);
    a.shrink(k as usize).rgba(false)
}

/// アイコンの PNG。
pub fn png(size: u32) -> Vec<u8> {
    png_of(size, size, &rgba(size))
}

/// PNG（RGBA・8 ビット）。
pub fn png_of(w: u32, h: u32, rows: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rows.len() + h as usize);
    for row in rows.chunks((w * 4) as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
    z.write_all(&raw).expect("圧縮");
    let mut ihdr = vec![];
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(&b"IHDR"[..], ihdr), (b"IDAT", z.finish().expect("圧縮")), (b"IEND", vec![])] {
        out.extend((data.len() as u32).to_be_bytes());
        let mut crc = Crc::new();
        crc.update(kind);
        crc.update(&data);
        out.extend(kind);
        out.extend(data);
        out.extend(crc.sum().to_be_bytes());
    }
    out
}

/// .ico（中身は大きさごとの PNG。Windows Vista 以降が読む形）。
pub fn ico() -> Vec<u8> {
    let images: Vec<Vec<u8>> = SIZES.iter().map(|&s| png(s)).collect();
    let mut out = vec![];
    for v in [0u16, 1, images.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    let mut offset = 6 + 16 * images.len() as u32;
    for (s, data) in SIZES.iter().zip(&images) {
        out.extend([(s % 256) as u8, (s % 256) as u8, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in images {
        out.extend(data);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 塗りの色（帯は青緑か白・欠陥は橙・地は藍）
    fn kind([r, g, b, a]: [u8; 4]) -> &'static str {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        match () {
            _ if a == 0 => "透明",
            _ if r > 180 && r > b + 60 => "欠陥",
            _ if g > 110 && b > 120 => "帯",
            _ if b > r && g < 110 => "地",
            _ => "?",
        }
    }

    /// どの大きさでも: 角の外は透明・左の辺は帯・D の中に欠陥・角の内は地
    #[test]
    fn draws_a_d_with_the_defect_inside_at_every_size() {
        for size in SIZES {
            let px = rgba(size);
            let at = |i: u32, j: u32| -> [u8; 4] { px[((j * size + i) * 4) as usize..][..4].try_into().unwrap() };
            let row = |j: u32| (0..size).map(|i| kind(at(i, j))).collect::<Vec<_>>();
            assert_eq!(kind(at(0, 0)), "透明", "{size}px の角の外");
            assert_eq!(kind(at(size / 2, size / 12)), "地", "{size}px の上の縁の内");
            let lines: Vec<Vec<&str>> = (size / 3..size * 2 / 3).map(row).collect();
            assert!(
                lines.iter().any(|l| {
                    let dot = l.iter().position(|k| *k == "欠陥");
                    dot.is_some_and(|d| l[..d].contains(&"帯") && l[d..].contains(&"帯"))
                }),
                "{size}px: 欠陥の左と右に帯がある"
            );
        }
    }

    #[test]
    fn every_size_goes_into_the_ico() {
        let ico = ico();
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]) as usize, SIZES.len());
        for (k, size) in SIZES.iter().enumerate() {
            let offset = u32::from_le_bytes(ico[6 + 16 * k + 12..][..4].try_into().unwrap()) as usize;
            assert_eq!(&ico[offset..][..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(u32::from_be_bytes(ico[offset + 16..][..4].try_into().unwrap()), *size);
        }
    }
}
