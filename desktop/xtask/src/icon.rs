//! アプリの絵（しるし・アイコン）を描く。作るとき ui/build.rs が呼ぶ（外のプログラムを起こさない）。
//!
//! しるし「光の線」: アルミニウムの板の面そのもの。カメラが撮る線（起動画面 splash.rs の、ロールの頂の線と同じ）が通った所から、
//! 板が明るくなって傷が橙に浮かぶ。線の向こうの暗がりには、同じ傷が 1 ピッチ先でうっすら待つ（ロールの傷は同じ間隔でくり返す）。
//! 文字は使わない（頭文字の D は、同じ PC に並ぶほかのアプリの D と取り違えた）。橙は欠陥だけに使う。
//! 小さい絵ほど線と傷を太くし、暗がりの傷と板の筋は 48px からにする（縮めても「斜めの光と橙の一筋」が残る）。
//! 描いた物は .ico・.png にして書き出す（リポジトリには置かない。同じ絵を 2 か所に持たない）。

use crate::art::*;
use flate2::{write::ZlibEncoder, Compression, Crc};
use std::io::Write;

/// .ico に入れる大きさ（Windows が表示の倍率と置き場で選ぶ）
pub const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

pub const WHITE: Rgb = [1.0; 3];

/// 板の流れる向き（撮る線に直角。1 辺を 1 とした座標で、線はこの向きに LINE を通る）と、同じ傷がくり返す間隔
const FLOW: [f32; 2] = [0.2588, 0.9659];
const LINE: [f32; 2] = [0.5, 0.40];
const PITCH: f32 = 0.50;
/// 傷（両端と、太さの割合）: 主の 1 本と、添う短い 1 本（引っかいた跡は、たいてい 1 本では終わらない。64px からで、小さい絵では主の傷とくっつく）
const CUTS: [([[f32; 2]; 2], f32); 2] = [([[0.250, 0.815], [0.790, 0.560]], 1.0), ([[0.590, 0.745], [0.800, 0.646]], 0.55)];

/// 傷までの距離（内側が負）と、太さの向きの置き場（上の縁が -1・下の縁が 1）。fat は主の傷の太さの半分。
fn cut(x: f32, y: f32, fat: f32, cuts: &[([[f32; 2]; 2], f32)]) -> [f32; 2] {
    let one = |&([a, b], part): &([[f32; 2]; 2], f32)| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        let along = ((x - a[0]) * dx + (y - a[1]) * dy) / l;
        let t = (along / l).clamp(0.0, 1.0);
        let off = ((y - a[1]) * dx - (x - a[0]) * dy) / l;
        // 入りは鋭く、抜けは長く細い（3.53 は、いちばん太い所を 1 にする係数）。わずかなむらで、引っかいた跡に見せる
        let wide = fat * part * 3.53 * t.powf(0.72) * (1.0 - t).powf(1.18) * (0.90 + 0.20 * grain(t * 7.0, 11));
        [(off.abs() - wide).max((along - l / 2.0).abs() - l / 2.0), off / wide.max(1e-4)]
    };
    cuts.iter().map(one).fold([f32::MAX, 0.0], |a, b| if b[0] < a[0] { b } else { a })
}

/// size×size の RGBA（行ごとに並べた 1 つの列）。
pub fn rgba(size: u32) -> Vec<u8> {
    let k = if size >= 128 { 3 } else { 8 };
    let n = (size * k) as usize;
    let mut a = Art::new(n, n, n as f32);
    let s = size as f32;
    // 小さいほど 1、大きいほど 0
    let tiny = smooth(128.0, 24.0, s);
    let fine = size >= 48;
    let cuts = &CUTS[..if size >= 64 { 2 } else { 1 }];
    // 傷の太さの半分
    let fat = 0.021 + 0.030 * tiny + 0.020 * smooth(24.0, 16.0, s);
    // 地（角の丸い四角）。まわりの空きも画素の境目に合わせる
    let half = 0.5 - (s * 0.036).floor() / s;
    let plate = move |x: f32, y: f32| round_rect(x, y, [0.5, 0.5], [half, half], 0.212);
    // 撮る線から板の流れる向きへの距離と、線に沿った置き場
    let flow = |x: f32, y: f32| (x - LINE[0]) * FLOW[0] + (y - LINE[1]) * FLOW[1];
    let across = |x: f32, y: f32| (x - LINE[0]) * FLOW[1] - (y - LINE[1]) * FLOW[0];

    // 板: ロールの頂から両側へ曲がり、線の先は暗がり
    a.paint(plate, |x, y| {
        let d = flow(x, y);
        let c = if d > 0.0 {
            ramp(&[(0.0, hex(0xf8fcfe)), (0.52, hex(0xe6f0f5)), (0.78, hex(0xbdd0db)), (1.0, hex(0x86a3b4))], d / 0.68)
        } else {
            ramp(&[(0.0, hex(0x1d6c8b)), (0.35, hex(0x0f3f5c)), (1.0, hex(0x05182a))], -d / 0.50)
        };
        // 圧延の筋: 幅をそろえ、濃さだけをゆるく変える
        let u = across(x, y);
        let g = if fine {
            (0.5 + 0.5 * (u * 17.0 * std::f32::consts::TAU).cos()).powi(2) * smooth(0.30, 0.95, grain(u * 6.0 + 60.0, 5))
        } else {
            0.0
        };
        (mix(c, if d > 0.0 { hex(0x7d9cae) } else { hex(0x3f86a4) }, g * 0.30), 1.0)
    });
    // 暗がりで待つ、1 ピッチ先の同じ傷
    if fine {
        let next = |x: f32, y: f32| cut(x + FLOW[0] * PITCH, y + FLOW[1] * PITCH, fat, cuts);
        a.paint(|x, y| next(x, y)[0], |x, y| (mix(hex(0x03101c), hex(0x4aa3c0), smooth(-0.6, 0.9, next(x, y)[1])), 0.58 + 0.34 * tiny));
    }
    // 光の線
    let w = 0.019 + 0.022 * tiny;
    a.light(hex(0x35dff0), |x, y| {
        let d = flow(x, y);
        if d < 0.0 {
            0.95 * fall(-d - w, 0.105)
        } else {
            0.0
        }
    });
    a.paint(|x, y| flow(x, y).abs() - w, |_, _| (hex(0x35dbea), 1.0));
    a.paint(|x, y| flow(x, y).abs() - w * 0.50, |_, _| (WHITE, 1.0));
    // 光が当たって浮かんだ傷: 彫れた跡なので、上の縁の外は暗く、下の縁の外は照る（どちらも両端へ向けて細く消える）
    if fine {
        let edge = |x: f32, y: f32, grow: f32, side: f32| {
            let [d, v] = cut(x, y, fat * grow, cuts);
            if v * side > 0.0 {
                d
            } else {
                9.0
            }
        };
        a.paint(|x, y| edge(x, y, 1.45, 1.0), |_, _| (WHITE, 0.95));
        a.paint(|x, y| edge(x, y, 1.24, -1.0), |_, _| (hex(0x5c3a34), 0.60));
    }
    a.paint(
        |x, y| cut(x, y, fat, cuts)[0],
        |x, y| (ramp(&[(0.0, hex(0xb93206)), (0.38, hex(0xf04a12)), (1.0, hex(0xff6f2e))], cut(x, y, fat, cuts)[1] * 0.5 + 0.5), 1.0),
    );
    // 地の縁: 暗い側は明るい線、明るい側は暗い線（どちらの色の背景でも形が溶けない。小さい絵は 1px ぶんの太さで濃く）
    let rim = if fine { 0.008 } else { 1.0 / s };
    a.paint(
        |x, y| (plate(x, y) + rim * 0.5).abs() - rim * 0.5,
        |x, y| {
            let t = smooth(-0.10, 0.10, flow(x, y));
            (mix(hex(0x8fd0ea), hex(0x4a697c), t), 0.34 + 0.46 * t)
        },
    );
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

    fn kind([r, g, b, a]: [u8; 4]) -> &'static str {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        match () {
            _ if a == 0 => "透明",
            _ if r > 180 && r > b + 60 => "傷",
            _ if r + g + b > 3 * 180 => "明るい板",
            _ if r + g + b < 3 * 110 => "暗がり",
            _ => "間",
        }
    }

    /// どの大きさでも: 角の外は透明・線の上は暗がり・線の下は明るい板・傷は線の下だけにあり、見つけられる広さがある
    #[test]
    fn the_defect_shows_only_where_the_line_has_passed() {
        for size in SIZES {
            let px = rgba(size);
            let at = |x: f32, y: f32| -> &'static str {
                let i = |v: f32| (v * size as f32) as u32;
                kind(px[((i(y) * size + i(x)) * 4) as usize..][..4].try_into().unwrap())
            };
            assert_eq!(at(0.0, 0.0), "透明", "{size}px の角の外");
            assert_eq!(at(0.72, 0.13), "暗がり", "{size}px の線の上");
            assert_eq!(at(0.30, 0.62), "明るい板", "{size}px の線の下");
            let mut hits = 0;
            for j in 0..size {
                for i in 0..size {
                    let (x, y) = ((i as f32 + 0.5) / size as f32, (j as f32 + 0.5) / size as f32);
                    if at(x, y) == "傷" {
                        hits += 1;
                        assert!((x - LINE[0]) * FLOW[0] + (y - LINE[1]) * FLOW[1] > 0.0, "{size}px: 線の上に橙がある（{x:.2}, {y:.2}）");
                    }
                }
            }
            let part = hits as f32 / (size * size) as f32;
            assert!(part > 0.018, "{size}px: 傷が細すぎる（{:.1}%）", part * 100.0);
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
