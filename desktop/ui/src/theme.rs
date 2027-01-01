//! 色と文字の決まり（版 4.14 までの style.css・lotscope-theme.css の変数と同じ値。同じ物は同じ色）。
//!
//! 画面のどこでも `rgb(pal::ACC)` のように名前で使う（色の値を画面のコードに直書きしない）。
//! 字の大きさは `fs::MD`（13px）が本文。11px 未満は使わない（CLAUDE.md の減点）。

use gpui::{px, App, Hsla, Pixels, SharedString};

/// 色（0xRRGGBB）。
pub mod pal {
    // 地と面
    pub const BG: u32 = 0xf3f4f6;
    pub const PANE: u32 = 0xffffff;
    pub const SURFACE_2: u32 = 0xf6f9fb;
    pub const SURFACE_4: u32 = 0xf1f5f8;
    pub const LINE: u32 = 0xdcdfe4;
    pub const LINE2: u32 = 0xeef0f3;
    pub const CARD: u32 = 0xf0f0f0;
    // 字
    pub const TXT: u32 = 0x1f2328;
    pub const SUB: u32 = 0x6b7280;
    pub const FAINT: u32 = 0x8995a0;
    // 主の色（DefectTrace の青）と、その淡い地
    pub const ACC: u32 = 0x1e5aa8;
    /// 方向キーの印（枠）。Windows の印と同じ濃い線（選んでいる青・地の色のどれとも重ならずに見える）
    pub const KEY: u32 = 0x111827;
    pub const ACCBG: u32 = 0xe7effa;
    pub const FOCUS: u32 = 0x1e5aa8;
    // 良い・悪い
    pub const OK: u32 = 0x2e7d32;
    pub const OK_SOFT: u32 = 0xe3f3ea;
    pub const OK_INK: u32 = 0x1c7c4a;
    pub const NG: u32 = 0xc62828;
    pub const DANGER: u32 = 0xc0392b;
    pub const DANGER_BG: u32 = 0xfdeeec;
    pub const DANGER_LINE: u32 = 0xe6bcb6;
    // 表示項目の札（ピン）
    pub const PIN: u32 = 0x8a5a00;
    pub const PINBG: u32 = 0xfff6e0;
    pub const PIN_LINE: u32 = 0xecd9a8;
    // ドロップ先
    pub const DROP: u32 = 0xd9f0dd;
    // 見出し帯（紺）とその上の字・線
    pub const HEAD: u32 = 0x1f2a3a;
    pub const HEAD_TXT: u32 = 0xcfd6df;
    pub const HEAD_LINE: u32 = 0x3d4d66;
    // 注意（琥珀）
    pub const AMBER: u32 = 0xe8b44c;
    pub const AMBER_SOFT: u32 = 0xfff4e0;
    pub const AMBER_INK: u32 = 0x6b4a0f;
    pub const WARN_INK: u32 = 0x8a5a00;
    // 転写・ピッチの見出しの色（ロット表）
    pub const XFER: u32 = 0x2f7d78;
    pub const PITCH: u32 = 0x3f7d55;
    pub const META: u32 = 0x3c4b5c;
    /// 気づき（機械が見つけた物。人が付けた印の緑・琥珀と混ざらない、すみれ色）
    pub const HINT: u32 = 0x5b3fa0;
    pub const HINT_BG: u32 = 0xf3effc;
    pub const HINT_LINE: u32 = 0xb9a8e0;
    pub const PLAIN_SOFT: u32 = 0xeef2f6;
    pub const PLAIN_INK: u32 = 0x5a6b7c;
    // 転写・ピッチ計算（LotScope の app.css と同じ値）: 入力できる欄（暖色の面）・自動計算の欄（淡い灰青）・
    // 入力系の見出しの色（藍）・発見設備（赤）
    pub const EDIT_BG: u32 = 0xfff8ea;
    pub const EDIT_LINE: u32 = 0xecd29a;
    pub const EDIT_FOCUS: u32 = 0xe6a52e;
    pub const RO_BG: u32 = 0xf5f8fa;
    pub const RO_INK: u32 = 0x2c3a46;
    pub const H_INPUT: u32 = 0x3f6591;
    pub const FOUND: u32 = 0xc0392b;
    pub const FOUND_BG: u32 = 0xfdeee9;
    pub const MATCH_BG: u32 = 0xd8ede1;
}

/// 字の大きさ（px）。
pub mod fs {
    pub const XS: f32 = 11.5;
    pub const SM: f32 = 12.0;
    pub const MD: f32 = 13.0;
    pub const LG: f32 = 15.0;
    /// 画像のカードの項目の行・下の札（版 4.14 は 11px と 10px。読める下限の 11px にそろえ、列の数の計算〈grid の need〉も同じ大きさで測る）
    pub const CARD: f32 = 11.0;
}

/// 角の丸み・線。
pub const RADIUS: f32 = 4.0;
pub const RADIUS_LG: f32 = 10.0;

/// "rgb(220,40,40)"・"#1e5aa8" などの色の文字（中身の答え〈分類・面の色〉）を GPUI の色にする。読めなければ None。
pub fn css_color(s: &str) -> Option<Hsla> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        let v = if h.len() == 3 { ((v >> 8) & 0xf) * 0x110000 + ((v >> 4) & 0xf) * 0x1100 + (v & 0xf) * 0x11 } else { v };
        return Some(gpui::rgb(v).into());
    }
    let inner = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb("))?.strip_suffix(')')?;
    let n: Vec<f32> = inner.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if n.len() < 3 {
        return None;
    }
    let a = n.get(3).copied().unwrap_or(1.0);
    Some(gpui::Rgba { r: n[0] / 255.0, g: n[1] / 255.0, b: n[2] / 255.0, a }.into())
}

/// 画面の字体（Windows は Yu Gothic UI。ほかの OS は入っている日本語の字体）。
pub fn ui_font() -> SharedString {
    if cfg!(windows) {
        "Yu Gothic UI".into()
    } else {
        std::env::var("DT_UI_FONT").unwrap_or_else(|_| "IPAPGothic".into()).into()
    }
}

/// 数・時刻の字体（等幅。Windows は Consolas）。
pub fn mono_font() -> SharedString {
    if cfg!(windows) {
        "Consolas".into()
    } else {
        "DejaVu Sans Mono".into()
    }
}

/// 部品集（gpui-component）の色と字を、DefectTrace の決まりに合わせる。
pub fn apply(cx: &mut App) {
    use gpui_component::theme::Theme;
    let t = Theme::global_mut(cx);
    let c = |v: u32| -> Hsla { gpui::rgb(v).into() };
    t.font_family = ui_font();
    t.font_size = px(fs::MD);
    t.mono_font_family = mono_font();
    t.mono_font_size = px(fs::SM);
    t.radius = px(RADIUS);
    t.radius_lg = px(RADIUS_LG);
    t.shadow = false;
    t.colors.background = c(pal::PANE);
    t.colors.foreground = c(pal::TXT);
    t.colors.border = c(pal::LINE);
    t.colors.input = c(pal::LINE);
    t.colors.primary = c(pal::ACC);
    // つまみ（MAP の大きさ・濃さ、転写・ピッチの幅差）は主の色。部品集の既定（黒の帯）のままだと部ごとに色がばらつく
    t.colors.slider_bar = c(pal::ACC);
    t.colors.slider_thumb = c(pal::PANE);
    t.colors.primary_hover = c(0x174a8c);
    t.colors.primary_foreground = c(pal::PANE);
    t.colors.ring = c(pal::FOCUS);
    t.colors.muted = c(pal::SURFACE_4);
    t.colors.muted_foreground = c(pal::SUB);
    t.colors.accent = c(pal::ACCBG);
    t.colors.accent_foreground = c(pal::ACC);
    t.colors.selection = c(0xc9daf3);
    t.colors.list_active = c(pal::ACCBG);
    t.colors.popover = c(pal::PANE);
    t.colors.popover_foreground = c(pal::TXT);
    t.colors.secondary = c(pal::PANE);
    t.colors.secondary_foreground = c(pal::TXT);
}

/// px の短い書き方（画面のコードで `u(8.)`）。
pub fn u(v: f32) -> Pixels {
    px(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_colors_the_core_answers() {
        let a = css_color("rgb(220,40,40)").unwrap();
        let b: Hsla = gpui::rgb(0xdc2828).into();
        assert!((a.h - b.h).abs() < 1e-3 && (a.l - b.l).abs() < 1e-3);
        assert!(css_color("#1e5aa8").is_some() && css_color("#fff").is_some());
        assert!(css_color("rgba(0,0,0,.5)").is_some_and(|c| (c.a - 0.5).abs() < 1e-3));
        assert!(css_color("blue").is_none());
    }
}
