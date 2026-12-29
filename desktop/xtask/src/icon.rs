//! アプリの絵（しるし・アイコン）を描く。作るとき ui/build.rs が呼ぶ（外のプログラムを起こさない）。
//!
//! しるし「光の扇」: 検査計がすることの一場面。カメラから広がる光がアルミニウムの板に当たり、白い線の下で見つけた汚れを枠で囲む。
//! 汚れは、板の進む向きに伸びた紡錘形（圧延で付いた物は伸びる）。
//! 青みの鋼・レンズの光・白い線・橙の枠は、起動画面（line.rs の検査ライン）と同じ物を同じ色で描く。
//! 地は黄色（利用者が選んだ色）。濃紺は LotScope・藍は DataRelay・青緑は PonStamp の地で、並べると取り違える。
//! 橙は欠陥だけに使い、文字は使わない（頭文字の D は、同じ PC に並ぶほかのアプリの D と取り違えた）。
//! 小さい絵ほどカメラ・光・枠を太くし、ロール目や鏡筒などの細部を減らす（16px でも「上から広がる光と、板の上の橙」が残る）。
//! 描いた物は .ico・.png にして書き出す（リポジトリには置かない。同じ絵を 2 か所に持たない）。

use crate::art::*;
use flate2::{write::ZlibEncoder, Compression, Crc};
use std::io::Write;

/// .ico に入れる大きさ（Windows が表示の倍率と置き場で選ぶ）
pub const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

pub const WHITE: Rgb = [1.0; 3];
const MINT: Rgb = hex(0x7be6ea);
const HOT: Rgb = hex(0xff6a3c);
/// 地: 左上の明るい黄から、下の濃い黄へ。光のまわりは少し濃くして、白い光の扇を浮かせる
const GROUND: [(f32, Rgb); 3] = [(0.0, hex(0xffe45c)), (0.42, hex(0xfdcb1c)), (1.0, hex(0xe09a06))];
const AROUND: Rgb = hex(0xdf9404);
/// 板が地に落とす影と、地の縁（明るい背景に溶けないように、地より濃い琥珀）
const SHADE: Rgb = hex(0x5a3600);
const RIM: [(f32, Rgb); 3] = [(0.0, hex(0xe9ae1e)), (0.45, hex(0xcf920e)), (1.0, hex(0xa06a04))];

/// 板の面（1 辺を 1 とした座標）: 奥の高さ・手前の高さと、そこでの幅の半分
const FAR: [f32; 2] = [0.552, 0.252];
const NEAR: [f32; 2] = [0.846, 0.386];
/// 光が当たる線の高さ
const LINE: f32 = 0.618;
/// 汚れと枠の中心の高さ
const MARK: f32 = 0.727;

/// 板の幅の半分（高さ y の所。奥ほど狭い）
fn width(y: f32) -> f32 {
    FAR[1] + (NEAR[1] - FAR[1]) * (y - FAR[0]) / (NEAR[0] - FAR[0])
}

/// 板の上の置き場（幅の向き・進む向き。枠の中心が 0 で、寸法は枠の中心の所にそろえる）。遠近どおり、奥の物ほど小さく短く写る
fn on_plate(x: f32, y: f32) -> [f32; 2] {
    let k = width(MARK) / width(y).max(0.05);
    [(x - 0.5) * k, (y - MARK) * k]
}

/// 枠の 4 つの角までの距離: half は外の寸法の半分・leg は角の長さ・w は太さ
fn corners(p: [f32; 2], half: [f32; 2], leg: [f32; 2], w: f32) -> f32 {
    let outer = round_rect(p[0], p[1], [0.0, 0.0], half, 0.0);
    let inner = round_rect(p[0], p[1], [0.0, 0.0], [half[0] - w, half[1] - w], 0.0);
    outer.max(-inner).max(half[0] - leg[0] - p[0].abs()).max(half[1] - leg[1] - p[1].abs())
}

/// size×size の RGBA（行ごとに並べた 1 つの列）。
pub fn rgba(size: u32) -> Vec<u8> {
    let k = if size >= 128 { 3 } else { 8 };
    let n = (size * k) as usize;
    let mut a = Art::new(n, n, n as f32);
    let s = size as f32;
    // 小さいほど 1、大きいほど 0
    let tiny = smooth(112.0, 24.0, s);
    let least = smooth(32.0, 18.0, s);
    let fine = size >= 64;
    // 地（角の丸い四角）。まわりの空きも画素の境目に合わせる
    let half = 0.5 - (s * 0.036).floor() / s;
    let ground = move |x: f32, y: f32| round_rect(x, y, [0.5, 0.5], [half, half], 0.212);

    a.paint(ground, |x, y| {
        let c = ramp(&GROUND, x * 0.22 + y * 0.86);
        (mix(c, AROUND, 0.70 * fall((x - 0.5).hypot((y - 0.47) * 0.8), 0.40)), 1.0)
    });

    // 板: 影・厚み・面
    let face = [[0.5 - FAR[1], FAR[0]], [0.5 + FAR[1], FAR[0]], [0.5 + NEAR[1], NEAR[0]], [0.5 - NEAR[1], NEAR[0]]];
    let thick = 0.040;
    let front = |x: f32, y: f32| round_rect(x, y, [0.5, NEAR[0] + thick * 0.5], [NEAR[1], thick * 0.5], 0.0);
    a.paint(ground, |x, y| (SHADE, 0.62 * fall(round_rect(x, y, [0.5, 0.90], [0.37, 0.012], 0.01), 0.075)));
    a.paint(front, |x, _| (ramp(&[(0.0, hex(0x5b7b91)), (0.4, hex(0x31495e)), (1.0, hex(0x1a2c3e))], x), 1.0));
    a.paint(
        |x, y| polygon(x, y, &face),
        |x, y| {
            let c = ramp(&[(FAR[0], hex(0x54788e)), (LINE, hex(0xcfe2eb)), (0.70, hex(0xcfe0e8)), (NEAR[0], hex(0x9db9c8))], y);
            // ロール目（進む向き＝手前へ。奥ほど詰まる）と、線状の照明がぼんやり映る明るみ
            let [u, v] = on_plate(x, y).map(|v| v / width(MARK));
            let marks = if fine { roll_marks(u, v * 1.6) } else { 0.0 };
            let c = mix(c, if marks > 0.0 { WHITE } else { hex(0x4d7186) }, 0.20 * marks.abs());
            (mix(c, WHITE, 0.32 * fall((u + 0.10).abs(), 0.62) * smooth(NEAR[0] + 0.06, LINE, y)), 1.0)
        },
    );
    // 板の縁の光（奥と両脇は白・手前の下はミント。いちばん小さい絵では地の黄色と混ざって濁るので、鋼の厚みだけにする）
    let hair = if fine { 0.0032 } else { 0.45 / s };
    if fine {
        a.paint(|x, y| (polygon(x, y, &face) + hair).abs() - hair, |_, _| (WHITE, 0.62));
    }
    if size >= 32 {
        a.paint(|x, y| round_rect(x, y, [0.5, NEAR[0] + thick], [NEAR[1], hair * 1.3], 0.0), |_, _| (MINT, 0.95));
    }

    // カメラの大きさと、レンズの口の高さ
    let big = 1.0 + 0.16 * tiny + 0.10 * least;
    let mouth = 0.352 + 0.008 * tiny;
    // 小さい絵ほど首を太く短く、箱を横に広くする（細い首と広がる胴は、三角フラスコに見える）
    let lens = [(0.070 + 0.022 * tiny) * big, 0.019 * big];
    let neck = (0.067 - 0.034 * tiny) * big;

    // 光の扇: レンズの口から、板の上の線まで
    // 板は光より広く張り出す（斜めの辺が 1 本につながらない）
    let reach = width(LINE) * (0.82 - 0.14 * tiny);
    let fan = [[0.5 - lens[0] * 0.92, mouth], [0.5 + lens[0] * 0.92, mouth], [0.5 + reach, LINE], [0.5 - reach, LINE]];
    a.paint(
        |x, y| polygon(x, y, &fan),
        |x, y| {
            let t = (y - mouth) / (LINE - mouth);
            let side = (x - 0.5).abs() / (lens[0] + (reach - lens[0]) * t).max(1e-3);
            let v = ramp(&[(0.0, [0.96; 3]), (0.24, [0.93; 3]), (1.0, [0.84; 3])], t)[0] + 0.16 * tiny;
            (WHITE, v * (0.86 + 0.14 * smooth(0.2, 0.95, side)))
        },
    );
    // 光が当たる線（にじみ・芯）
    let w = 0.0068 + 0.011 * tiny;
    let bar = |x: f32, y: f32| round_rect(x, y, [0.5, LINE], [reach + 0.010, w], w);
    a.light(hex(0x5fe6f0), |x, y| 0.95 * fall(bar(x, y), 0.040));
    a.paint(bar, |_, _| (WHITE, 1.0));

    // 汚れと、囲む枠（いちばん小さい絵は、汚れごと橙の印にする）
    let frame = [0.124 + 0.038 * tiny, 0.078 + 0.004 * tiny];
    let leg = [0.066 + 0.022 * tiny, 0.043];
    let bold = 0.0245 + 0.0195 * tiny;
    if size >= 32 {
        let spot = [0.023 + 0.020 * tiny, 0.058 + 0.008 * tiny];
        a.paint(|x, y| polygon(x, y, &face), |x, y| (hex(0x3d4b55), (0.66 + 0.20 * tiny) * stain(on_plate(x, y), spot)));
        if fine {
            a.paint(|x, y| corners(on_plate(x, y - 0.006), frame, leg, bold), |_, _| (hex(0x3a1c14), 0.30));
        }
        a.paint(
            |x, y| corners(on_plate(x, y), frame, leg, bold),
            |_, y| (mix(hex(0xff7540), hex(0xff5527), (y - MARK) / (2.0 * frame[1]) + 0.5), 1.0),
        );
    } else {
        // 画素の境目にそろえる（にじませない）
        let at = |v: f32| (v * s).round() / s;
        let (up, down) = (at(MARK - 0.051), at(MARK + 0.077));
        a.paint(|x, y| round_rect(x, y, [0.5, (up + down) * 0.5], [at(0.142), (down - up) * 0.5], 0.0), |_, _| (HOT, 1.0));
    }

    // カメラ: 鏡筒・レンズ・胴
    let top = mouth - 0.243 * big;
    let (cy, body) = ((top + mouth - neck) * 0.5, [(0.126 + 0.034 * tiny) * big, (mouth - neck - top) * 0.5]);
    let r = 0.030 * big;
    let barrel =
        |x: f32, y: f32| round_rect(x, y, [0.5, mouth - 0.045 * big], [lens[0], 0.045 * big], 0.0).min(ellipse(x, y, [0.5, mouth], lens));
    let shell = |x: f32, y: f32| round_rect(x, y, [0.5, cy], body, r);
    a.paint(barrel, |x, _| {
        (
            ramp(
                &[(0.0, hex(0x4d6a7e)), (0.22, hex(0xf2f9fc)), (0.50, hex(0xa3bccb)), (0.72, hex(0xdde9ef)), (1.0, hex(0x40596c))],
                (x - 0.5 + lens[0]) / (2.0 * lens[0]),
            ),
            1.0,
        )
    });
    if fine {
        // 鏡筒の溝
        for up in [0.026, 0.040] {
            a.paint(
                |x, y| ellipse(x, y, [0.5, mouth - up * big], lens).max(-ellipse(x, y, [0.5, mouth - (up + 0.006) * big], lens)),
                |_, _| (hex(0x2a4254), 0.85),
            );
        }
    }
    a.paint(|x, y| ellipse(x, y, [0.5, mouth], lens), |_, _| (hex(0x081724), 1.0));
    a.paint(|x, y| ellipse(x, y, [0.5, mouth + 0.001], [lens[0] * 0.80, lens[1] * 0.76]), |_, _| (hex(0xcffbfb), 1.0));
    a.paint(shell, |x, y| {
        (
            ramp(
                &[(0.0, hex(0x9dbccd)), (0.34, hex(0x64859b)), (0.70, hex(0x3d5a70)), (1.0, hex(0x294256))],
                (x - 0.5 + body[0]) / body[0] * 0.20 + (y - top) / (2.0 * body[1]) * 0.60,
            ),
            1.0,
        )
    });
    let edge = if fine { 0.0045 } else { 0.8 / s };
    a.paint(|x, y| (shell(x, y) + edge * 0.5).abs() - edge * 0.5, |_, y| (hex(0xbfe2ef), 0.92 - 0.62 * smooth(top, top + body[1], y)));
    if size >= 32 {
        let lamp = [0.024 * big + 0.006 * tiny, 0.0115 * big + 0.006 * tiny];
        let c = [0.5 + body[0] - 0.045 * big, top + 0.050 * big];
        a.light(MINT, |x, y| 0.55 * fall(round_rect(x, y, c, lamp, 0.004), 0.030));
        a.paint(|x, y| round_rect(x, y, c, lamp, 0.006), |_, _| (MINT, 1.0));
    }

    // 地の縁: 明るい背景でも暗い背景でも形が分かる線（小さい絵は 1px ぶんの太さ）
    let rim = if fine { 0.0085 } else { 1.0 / s };
    a.paint(|x, y| (ground(x, y) + rim * 0.5).abs() - rim * 0.5, |x, y| (ramp(&RIM, x * 0.15 + y * 0.85), 0.86));
    a.mask(ground);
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

    fn kind([r, g, b, a]: [u8; 4]) -> &'static str {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        match () {
            _ if a == 0 => "透明",
            _ if g > b + 80 => "地",
            _ if r > 170 && r > g.max(b) + 60 => "枠",
            _ if r.min(g).min(b) > 170 && r > b + 8 => "光",
            _ if r + g + b > 3 * 150 && b >= r => "明るい板",
            _ => "間",
        }
    }

    /// どの大きさでも: 角の外は透明・両脇は黄色の地・真ん中は光・橙は板の上（光の線の下）だけにあり、見つけられる広さがある
    #[test]
    fn the_light_falls_on_the_plate_and_only_the_defect_is_orange() {
        for size in SIZES {
            let px = rgba(size);
            let at = |x: f32, y: f32| -> &'static str {
                let i = |v: f32| (v * size as f32) as u32;
                kind(px[((i(y) * size + i(x)) * 4) as usize..][..4].try_into().unwrap())
            };
            assert_eq!(at(0.0, 0.0), "透明", "{size}px の角の外");
            assert_eq!((at(0.16, 0.42), at(0.84, 0.42)), ("地", "地"), "{size}px の両脇");
            assert_eq!(at(0.5, 0.48), "光", "{size}px の光の扇");
            assert_eq!(at(0.21, 0.76), "明るい板", "{size}px の板");
            let mut hits = 0;
            for j in 0..size {
                for i in 0..size {
                    let (x, y) = ((i as f32 + 0.5) / size as f32, (j as f32 + 0.5) / size as f32);
                    if at(x, y) == "枠" {
                        hits += 1;
                        assert!(y > LINE && y < NEAR[0] && (x - 0.5).abs() < width(y), "{size}px: 板の外に橙がある（{x:.2}, {y:.2}）");
                    }
                }
            }
            let part = hits as f32 / (size * size) as f32;
            assert!(part > 0.006, "{size}px: 橙が少なすぎる（{:.1}%）", part * 100.0);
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
