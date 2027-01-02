//! 画像の一致率の見せ方（転写候補・比べる窓・ピッチ候補で同じ物を使う）: 数と帯（よく似ている・やや似ている・似ていない）・
//! 内訳の棒（形・大きさ・濃さ）・縮尺と向きをそろえた絵・重ねた絵。数は中身の /api/likeness（計算は dt_core::likeness）。

use crate::theme::{fs, mono_font, pal, u};
use crate::views::map::parts;
use gpui::prelude::*;
use gpui::{div, img, rgb, App, Div, EntityId, FontWeight, ObjectFit};
use serde_json::Value;

/// 組 1 つの一致率と内訳（％）。flip: いちばん合う向き（1: 左右が逆・2: 上下が逆・3: 両方）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sim {
    pub total: u8,
    pub shape: u8,
    pub size: u8,
    pub dark: u8,
    pub flip: u8,
    /// 比べた 2 枚の欠陥の番号（表・裏）。何枚にも写った欠陥では、いちばん近い 2 枚（代表とは限らない）
    pub at: (i64, i64),
}

impl Sim {
    /// 答えの [一致率, 形, 大きさ, 濃さ, 向き, 表, 裏]（比べられない組は null）。
    pub fn parse(v: &Value) -> Option<Sim> {
        let n = |i: usize| v[i].as_u64().map(|x| x.min(100) as u8);
        Some(Sim {
            total: n(0)?,
            shape: n(1)?,
            size: n(2)?,
            dark: n(3)?,
            flip: n(4)?,
            at: (v[5].as_i64().unwrap_or(-1), v[6].as_i64().unwrap_or(-1)),
        })
    }

    /// 比べた 2 枚の欠陥の番号（基準・候補。front: 表が基準か）
    pub fn pics(&self, front: bool) -> (i64, i64) {
        if front {
            self.at
        } else {
            (self.at.1, self.at.0)
        }
    }

    /// 重ねるときの向き（小さな絵の下の字）。
    pub fn way(&self) -> &'static str {
        ["候補", "候補・左右逆", "候補・上下逆", "候補・180°"][self.flip as usize & 3]
    }
}

/// 一致率の帯（試しの組で、80% 以上は同じ物の 8 割・別物の 1〜3%、65% 以上は同じ物の 9 割・別物の 1〜2 割。examples/matchbench.rs）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Band {
    Far,
    Mid,
    Near,
}

/// これより低ければ「似ていない」・これ以上なら「よく似ている」（％）。
pub const MID: u8 = 65;
pub const NEAR: u8 = 80;

impl Band {
    pub fn of(total: u8) -> Band {
        match total {
            NEAR.. => Band::Near,
            MID.. => Band::Mid,
            _ => Band::Far,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Band::Near => "よく似ている",
            Band::Mid => "やや似ている",
            Band::Far => "似ていない",
        }
    }
    /// 字の色・棒の色
    pub fn ink(self) -> u32 {
        match self {
            Band::Near => pal::OK_INK,
            Band::Mid => pal::WARN_INK,
            Band::Far => pal::SUB,
        }
    }
    pub fn fill(self) -> u32 {
        match self {
            Band::Near => pal::OK,
            Band::Mid => pal::AMBER,
            Band::Far => pal::FAINT,
        }
    }
}

/// 一致率の説明（どこでも同じ字）。
pub const ABOUT: &str = "画像の欠陥どうしの近さ（形 6・大きさ 2.5・濃さ 1.5 の重みの平均）。位置は含みません。丸い点のように形に特徴が無い欠陥は、別物でも高く出ます";

/// 数と帯（87% よく似ている）。big: 数の大きさ。
pub fn rate(total: u8, big: f32) -> Div {
    rate_on(total, big, pal::SUB)
}

/// `rate` の、地に合わせて灰色（似ていない）を替えた物。
pub fn rate_on(total: u8, big: f32, sub: u32) -> Div {
    let b = Band::of(total);
    let ink = if b == Band::Far { sub } else { b.ink() };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(5.))
        .whitespace_nowrap()
        .text_color(rgb(ink))
        .font_weight(FontWeight::BOLD)
        .child(div().font_family(mono_font()).text_size(u(big)).child(format!("{total}%")))
        .child(div().text_size(u(fs::XS)).child(b.name()))
}

/// 棒 1 本（0〜100。色は帯と同じ）。
pub fn meter(v: u8, h: f32) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .h(u(h))
        .rounded(u(h / 2.))
        .bg(rgb(pal::LINE))
        .child(div().h_full().w(gpui::relative(v as f32 / 100.)).rounded(u(h / 2.)).bg(rgb(Band::of(v).fill())))
}

/// 内訳（形・大きさ・濃さの棒と数）を縦に 3 行。ink: 名前の字の色（暗い地では明るく）。
pub fn parts_of(s: &Sim, ink: u32) -> Div {
    div().flex().flex_col().children([("形", s.shape), ("大きさ", s.size), ("濃さ", s.dark)].map(|(t, v)| {
        div()
            .flex()
            .items_center()
            .gap(u(5.))
            .text_size(u(fs::XS))
            .line_height(u(15.))
            .text_color(rgb(ink))
            .child(div().w(u(36.)).flex_none().child(t))
            .child(meter(v, 5.))
            .child(div().w(u(22.)).flex_none().text_right().font_family(mono_font()).child(v.to_string()))
    }))
}

/// 重ねた絵の色の説明（一覧の上に 1 つ）。
pub fn legend() -> Div {
    let sw = |c: u32, t: &'static str| {
        div().flex().items_center().gap(u(3.)).child(div().w(u(10.)).h(u(10.)).rounded(u(2.)).bg(rgb(c))).child(t)
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(8.))
        .whitespace_nowrap()
        .text_size(u(fs::XS))
        .text_color(rgb(crate::views::map::data::col::SUB_ON))
        .child("重ねた絵")
        .child(sw(0xc83c28, "表だけ"))
        .child(sw(0x1e5aa8, "裏だけ"))
        .child(sw(0x3b2c3c, "重なり"))
}

/// 見比べる絵の種類。
#[derive(Clone, Copy, PartialEq)]
pub enum Pic<'a> {
    /// 欠陥 i を、相手と同じ縮尺・向き flip で切り出す
    Cut(u8),
    /// 基準 i（面 "front"・"back"）の上に、相手を向き flip で重ねる
    Over(u8, &'a str),
}

/// 見比べる絵（欠陥 i と、相手 with。まだなら枠だけ）。
pub fn picture(i: i64, with: i64, pic: Pic, who: EntityId, cx: &mut App) -> Div {
    let (i, with) = (i.to_string(), with.to_string());
    let (flip, over) = match pic {
        Pic::Cut(f) => (f, None),
        Pic::Over(f, face) => (f, Some(face)),
    };
    let flip = flip.to_string();
    let mut ask = vec![("i", i.as_str()), ("with", with.as_str()), ("flip", flip.as_str())];
    ask.extend(over.map(|f| ("over", f)));
    let im = parts::picture_of("/api/likeness/img", &ask, who, cx);
    div()
        .flex()
        .flex_none()
        .overflow_hidden()
        .bg(rgb(if over.is_some() { pal::PANE } else { pal::CARD }))
        .children(im.map(|im| img(im).size_full().object_fit(ObjectFit::Contain)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_and_bands() {
        let s = Sim::parse(&json!([87, 100, 90, 57, 1, 4, 9])).unwrap();
        assert_eq!((s.total, s.shape, s.size, s.dark, s.flip, s.at), (87, 100, 90, 57, 1, (4, 9)));
        assert_eq!(Sim::parse(&Value::Null), None, "比べられない組");
        let b = |t| Band::of(t);
        assert_eq!((b(80), b(79), b(65), b(64)), (Band::Near, Band::Mid, Band::Mid, Band::Far));
    }
}
