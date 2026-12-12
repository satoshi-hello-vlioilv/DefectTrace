//! 拡大画像の計測の読み（版 4.14 の measure-view.js の value・物差しの言葉）。画面に依らない計算だけ（試験できるように）。
//!
//! 物差し（mm/px）は横（幅方向）と縦（長さ方向）の 2 つ（ラインセンサの画像は 1 画素の大きさが縦と横で違う）。出どころは
//! 合わせた値（この設備で、長さの分かる所を測って入れた値。作業場所の scales.json）→ 推定（欠陥データの幅・長さ ÷ 画像の上の欠陥の大きさ。
//! ロットの画像の中央値）の順。どちらも無ければ px だけを出し、mm を作らない。

use serde_json::Value;

/// 1 枚に引ける数（番号 ①〜⑨）。
pub const MAX: usize = 9;
/// 番号（右の欄の一覧と、画像の上の印を結ぶ）。
pub const NUM: [&str; MAX] = ["①", "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨"];
/// 線の内訳・比べに出す向きの下限（px）。横に引いた線に「長さ 0.00」を出さない。
pub const MIN_SPAN: f32 = 3.0;

/// 計測 1 つ（原寸の画素の位置。rect: 枠〈Shift＋ドラッグ〉）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub a: (f32, f32),
    pub b: (f32, f32),
    pub rect: bool,
}

impl Mark {
    pub fn dx(&self) -> f32 {
        (self.b.0 - self.a.0).abs()
    }
    pub fn dy(&self) -> f32 {
        (self.b.1 - self.a.1).abs()
    }
}

/// 物差し（mm/px）と出どころ（/api/scale の答え）。
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub x: f32,
    pub y: f32,
    /// calib（合わせた値）・estimate（推定）
    pub from: String,
    pub at: String,
    pub n: u64,
    pub spread_x: f32,
    pub spread_y: f32,
}

impl Scale {
    /// /api/scale の答えを読む（x・y が正でなければ物差しなし）。
    pub fn from_json(v: &Value) -> Option<Scale> {
        let f = |k: &str| v[k].as_f64().unwrap_or(0.0) as f32;
        let (x, y) = (f("x"), f("y"));
        (x > 0.0 && y > 0.0).then(|| Scale {
            x,
            y,
            from: v["from"].as_str().unwrap_or("").into(),
            at: v["at"].as_str().unwrap_or("").into(),
            n: v["n"].as_u64().unwrap_or(0),
            spread_x: f("spread_x"),
            spread_y: f("spread_y"),
        })
    }

    /// 帯の出どころの言葉。
    pub fn source(s: Option<&Scale>) -> String {
        match s {
            None => "物差しなし（px だけ）".into(),
            Some(s) if s.from == "calib" => format!("合わせた値（{}）", s.at),
            Some(s) => format!("推定・{} 件", s.n),
        }
    }

    /// 出どころに指を乗せたときの説明。
    pub fn help(s: Option<&Scale>) -> String {
        match s {
            Some(s) if s.from == "estimate" => format!(
                "欠陥データの幅・長さと、画像の上の欠陥の大きさから割り出した値（このロットの {} 件の中央値。ばらつき 幅 ±{}%・長さ ±{}%）。確かな値は「合わせる…」で",
                s.n,
                (s.spread_x * 50.0).round(),
                (s.spread_y * 50.0).round()
            ),
            Some(s) if s.from == "calib" => "この設備で、長さの分かる所を測って入れた値".into(),
            _ => "欠陥データに幅・長さが無いか、画像の上に欠陥が見つからないため、物差しを決められません。「合わせる…」で入れられます".into(),
        }
    }
}

/// 小数 2 桁（100 以上は 1 桁）。
pub fn f2(v: f32) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// 物差しの値（0.1 以上は小数 3 桁、それより小さければ有効数字 3 桁）。
pub fn fmt_scale(v: f32) -> String {
    if v >= 0.1 {
        format!("{v:.3}")
    } else if v > 0.0 {
        let digits = (2 - v.log10().floor() as i32).max(0) as usize;
        format!("{v:.digits$}")
    } else {
        "0".into()
    }
}

/// 1 つの計測の読み（帯の大きな字・内訳・一覧の短い字・px・物差しがあれば幅と長さの mm）。
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub main: String,
    pub parts: String,
    pub short: String,
    pub px: String,
    pub w: Option<f32>,
    pub l: Option<f32>,
}

pub fn value(m: &Mark, s: Option<&Scale>) -> Reading {
    let (dx, dy) = (m.dx(), m.dy());
    let px = dx.hypot(dy);
    if m.rect {
        let pxs = format!("{dx:.0} × {dy:.0}");
        return match s {
            Some(s) => Reading {
                main: format!("幅 {} × 長さ {} mm", f2(dx * s.x), f2(dy * s.y)),
                parts: format!("面積 {} mm² ・ {dx:.1} × {dy:.1} px", f2(dx * s.x * dy * s.y)),
                short: format!("{} × {} mm", f2(dx * s.x), f2(dy * s.y)),
                px: pxs,
                w: Some(dx * s.x),
                l: Some(dy * s.y),
            },
            None => Reading {
                main: format!("幅 {dx:.1} × 長さ {dy:.1} px"),
                parts: "物差しが無いので px だけ".into(),
                short: format!("{pxs} px"),
                px: pxs,
                w: None,
                l: None,
            },
        };
    }
    // 線の内訳は 3 px 以上ある向きだけ（横に引いた線に「長さ 0.00」を出さない。右の欄の比べと同じ基準）
    let axes = |fw: String, fl: String, unit: &str| {
        let parts: Vec<String> =
            [(dx >= MIN_SPAN).then(|| format!("幅 {fw}")), (dy >= MIN_SPAN).then(|| format!("長さ {fl}"))].into_iter().flatten().collect();
        if parts.is_empty() {
            String::new()
        } else {
            format!("{} {unit} ・ ", parts.join(" × "))
        }
    };
    match s {
        Some(s) => {
            let mm = f2((dx * s.x).hypot(dy * s.y));
            Reading {
                main: format!("{mm} mm"),
                parts: format!("{}{px:.1} px", axes(f2(dx * s.x), f2(dy * s.y), "mm")),
                short: format!("{mm} mm"),
                px: format!("{px:.1}"),
                w: Some(dx * s.x),
                l: Some(dy * s.y),
            }
        }
        None => Reading {
            main: format!("{px:.1} px"),
            parts: format!("{}物差しが無いので px だけ", axes(format!("{dx:.1}"), format!("{dy:.1}"), "px")),
            short: format!("{px:.1} px"),
            px: format!("{px:.1}"),
            w: None,
            l: None,
        },
    }
}

/// 欠陥データの幅・長さと比べる計測（枠があれば最後の枠、無ければ最後の線）の番号。
pub fn compare_index(list: &[Mark]) -> Option<usize> {
    list.iter().rposition(|m| m.rect).or_else(|| list.len().checked_sub(1))
}

/// 校正: 測った px と入れた実際の長さ（mm）から物差しを作る。片方だけ入れたときは、もう片方は今の物差しのまま（無ければ同じ値）。
pub fn calibrate(m: &Mark, w_mm: Option<f32>, l_mm: Option<f32>, now: Option<&Scale>) -> Option<(f32, f32)> {
    let x = w_mm.filter(|w| *w > 0.0 && m.dx() >= MIN_SPAN).map(|w| w / m.dx());
    let y = l_mm.filter(|l| *l > 0.0 && m.dy() >= MIN_SPAN).map(|l| l / m.dy());
    match (x, y) {
        (None, None) => None,
        (Some(x), Some(y)) => Some((x, y)),
        (Some(x), None) => Some((x, now.map(|s| s.y).unwrap_or(x))),
        (None, Some(y)) => Some((now.map(|s| s.x).unwrap_or(y), y)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sc() -> Scale {
        Scale::from_json(&json!({"x": 0.05, "y": 0.2, "from": "estimate", "n": 7, "spread_x": 0.1, "spread_y": 0.2})).unwrap()
    }

    #[test]
    fn a_horizontal_line_reads_only_its_width() {
        let m = Mark { a: (10.0, 10.0), b: (110.0, 11.0), rect: false };
        let v = value(&m, Some(&sc()));
        assert_eq!(v.parts, "幅 5.00 mm ・ 100.0 px");
        assert_eq!(v.main, "5.00 mm");
        let v = value(&m, None);
        assert_eq!((v.main.as_str(), v.parts.as_str()), ("100.0 px", "幅 100.0 px ・ 物差しが無いので px だけ"));
    }

    #[test]
    fn a_box_reads_width_length_and_area() {
        let m = Mark { a: (0.0, 0.0), b: (20.0, 10.0), rect: true };
        let v = value(&m, Some(&sc()));
        assert_eq!(v.main, "幅 1.00 × 長さ 2.00 mm");
        assert_eq!(v.parts, "面積 2.00 mm² ・ 20.0 × 10.0 px");
        assert_eq!(value(&m, None).short, "20 × 10 px");
    }

    #[test]
    fn the_last_box_is_compared_before_the_last_line() {
        let l = Mark { a: (0.0, 0.0), b: (5.0, 5.0), rect: false };
        let r = Mark { rect: true, ..l };
        assert_eq!(compare_index(&[l, r, l]), Some(1));
        assert_eq!(compare_index(&[l, l]), Some(1));
        assert_eq!(compare_index(&[]), None);
    }

    #[test]
    fn calibrating_one_axis_keeps_the_other() {
        let m = Mark { a: (0.0, 0.0), b: (100.0, 1.0), rect: false };
        assert_eq!(calibrate(&m, Some(10.0), Some(3.0), None), Some((0.1, 0.1)));
        assert_eq!(calibrate(&m, Some(10.0), None, Some(&sc())), Some((0.1, 0.2)));
        assert_eq!(calibrate(&m, None, Some(3.0), None), None);
    }

    #[test]
    fn scale_numbers_and_words() {
        assert_eq!(fmt_scale(0.25), "0.250");
        assert_eq!(fmt_scale(0.0123), "0.0123");
        assert_eq!(f2(123.456), "123.5");
        assert_eq!(Scale::source(None), "物差しなし（px だけ）");
        assert_eq!(Scale::source(Some(&sc())), "推定・7 件");
        assert!(Scale::help(Some(&sc())).contains("幅 ±5%・長さ ±10%"));
        assert!(Scale::from_json(&serde_json::Value::Null).is_none());
    }
}
