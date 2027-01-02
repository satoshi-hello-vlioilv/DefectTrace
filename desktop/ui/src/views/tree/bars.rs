//! ロットの行のデータバー: 選んだ 1 項目の値の大きさを、背景の棒の長さで見せる（木に出ているロットどうしで比べる）。
//!
//! 棒は 0 から始める（途中から始めると、わずかな差が大きく見える）。いちばん大きい値で棒がいっぱいになる。ただし突出した値があるときは、
//! それを除いた中の最大でいっぱいにし、突出した値の棒には切れ目を入れる（1 つのロットのために、ほかの棒が全部つぶれるのを防ぐ）。

use super::*;
use crate::widgets::{select_field, select_opt, Face, Ruler};

/// 棒の色（品質異常の絞り込みの、選んだ値の件数の棒と同じ）・棒の欄の地（どこまでが最大かが分かる、ごく薄い色）・字の色。
const FILL: u32 = 0x9fd3cb;
const TRACK: u32 = 0xeaf1f0;
const INK: u32 = 0x134e46;
/// 覚えの名前（棒を出す項目の id）。
const KEY: &str = "treeBar";
/// 棒を出している行の、項目の間（余りがあれば WIDE まで広げる）・札の間
pub(super) const GAP: f32 = 3.5;
const WIDE: f32 = 7.;
pub(super) const TAG_GAP: f32 = 1.5;
/// 90 番目（100 のうち）の値のこの倍を超えたら、突出した値とみなす。
const FAR: f64 = 3.0;

/// 棒の物差し（棒がいっぱいになる値）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Scale(f64);

impl Scale {
    /// 値の並びから（0 より大きい値が無ければ None。比べる物が無い）
    fn new(mut v: Vec<f64>) -> Option<Scale> {
        v.retain(|x| x.is_finite() && *x > 0.0);
        v.sort_by(f64::total_cmp);
        let common = v.get(v.len().saturating_sub(1) * 9 / 10)? * FAR;
        v.into_iter().rev().find(|x| *x <= common).map(Scale)
    }

    /// 棒の長さ（0〜1）と、突出しているか
    fn part(&self, v: f64) -> (f32, bool) {
        ((v / self.0).clamp(0.0, 1.0) as f32, v > self.0)
    }
}

/// 字の幅（半角・全角 1 つ分）
#[derive(Clone, Copy, Default)]
struct Adv(f32, f32);

impl Adv {
    fn of(r: &mut Ruler, face: Face, size: f32, w: &mut Window) -> Adv {
        Adv(r.width("0", face, size, w), r.width("無", face, size, w))
    }

    fn width(&self, s: &str) -> f32 {
        s.chars().map(|c| if c.is_ascii() { self.0 } else { self.1 }).sum::<f32>().ceil()
    }
}

/// 棒の様子（選んだ項目と、開いているか・幅のほかは、描くたびに作り直す）
#[derive(Default)]
pub(super) struct Bars {
    /// 選んだ項目の id（覚える）
    pick: Option<String>,
    /// 選ぶ並びを開いている
    pub menu: bool,
    /// いま棒を出している項目（選んだ項目が一覧に無い・数でないときは None）
    on: Option<String>,
    scale: Option<Scale>,
    /// 突出した値のロットがある（木の下の見本に、切れ目の意味を出す）
    pub far: bool,
    /// 棒の欄の幅
    cell: f32,
    /// 木の欄の幅（描いて測る）と、送りの棒の分
    pub wide: Rc<Cell<f32>>,
    pub side: f32,
    ruler: Ruler,
    /// 名前（太い等幅）・値（等幅）・札の字の幅と、札の ✓・省いた所の … の幅
    name: Adv,
    value: Adv,
    tag: Adv,
    tick: f32,
    dots: f32,
}

/// 行に並べる 1 項目の幅と、省く順（1 がいちばん先。0 は省かない）
#[derive(Clone, Copy, Debug)]
struct Part {
    w: f32,
    out: u8,
}

/// 幅 room に入るように項目を省く（同じ順なら後ろから）。→（残す項目の番号, … を置く所〈残した並びの中の番号〉, 余った幅）
fn fit(parts: &[Part], room: f32, dots: f32) -> (Vec<usize>, Option<usize>, f32) {
    let mut keep: Vec<usize> = (0..parts.len()).collect();
    let mut gone: Option<usize> = None;
    loop {
        let n = keep.len() + gone.is_some() as usize;
        let used = keep.iter().map(|&k| parts[k].w).sum::<f32>() + gone.map_or(0., |_| dots) + GAP * n.saturating_sub(1) as f32;
        let next = keep.iter().copied().filter(|&k| parts[k].out > 0).min_by_key(|&k| (parts[k].out, usize::MAX - k));
        match next.filter(|_| used > room) {
            None => return (keep.clone(), gone.map(|g| keep.iter().filter(|&&k| k < g).count()), (room - used).max(0.)),
            Some(k) => {
                keep.retain(|&x| x != k);
                gone = Some(gone.map_or(k, |g| g.min(k)));
            }
        }
    }
}

/// 短い札の「画像なし」（絵に斜めの線）。一字の「無」だと、欠陥が無いとも読める
pub(super) fn no_image_mark(n: Option<usize>) -> gpui::Div {
    let icon = gpui::canvas(
        |b, _, _| b,
        |b, _, w, _| {
            let mut p = gpui::PathBuilder::stroke(px(1.3));
            p.move_to(b.bottom_left());
            p.line_to(b.top_right());
            if let Ok(p) = p.build() {
                w.paint_path(p, rgb(pal::PLAIN_INK));
            }
        },
    )
    .size_full();
    let frame = div().flex_none().w(u(12.)).h(u(9.)).border_1().border_color(rgb(pal::PLAIN_INK)).rounded(px(1.)).child(icon);
    flag("", Tone::Plain).flex().items_center().h(u(17.)).child(frame).children(n.map(|n| div().ml(u(2.)).child(n.to_string())))
}

/// 棒の切れ目の見本（木の下の札の見本に出す）
pub(super) fn far_sample() -> gpui::Div {
    div().relative().flex_none().w(u(16.)).h(u(12.)).rounded(u(2.)).overflow_hidden().bg(rgb(FILL)).child(notch())
}

/// 突出した値の棒の切れ目（斜めの 2 本の線の間が空く）
fn notch() -> gpui::Div {
    let d = gpui::canvas(
        |b, _, _| b,
        |b, _, w, _| {
            let mut p = gpui::PathBuilder::stroke(px(2.5));
            p.move_to(gpui::point(b.left(), b.bottom() + px(1.)));
            p.line_to(gpui::point(b.right(), b.top() - px(1.)));
            if let Ok(p) = p.build() {
                w.paint_path(p, rgb(pal::PANE));
            }
        },
    )
    .size_full();
    div().absolute().left(px(1.5)).top_0().bottom_0().w(px(4.)).child(d)
}

/// 階段の形の印（値の大きさを棒で見せる、の意味）
fn steps(on: bool) -> gpui::Div {
    let c = if on { INK } else { pal::SUB };
    div().flex().flex_col().flex_none().gap(px(1.5)).children([5., 10., 7.].map(|w| div().h(px(2.)).w(u(w)).bg(rgb(c))))
}

impl TreeView {
    pub(super) fn load_bar(cx: &App) -> Bars {
        Bars { pick: pref(cx, KEY), ..Default::default() }
    }

    fn set_bar(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.bar.pick = id.clone();
        self.bar.menu = false;
        set_pref(cx, KEY, id);
        cx.notify();
    }

    /// 棒を出しているか（出している間は、行の項目の間を詰め、札を短くして、棒の欄の幅を作る。短い札の意味は木の下の見本に出す）
    pub(super) fn barred(&self) -> bool {
        self.bar.on.is_some()
    }

    /// 棒を出せる項目（一覧の項目のうち数の物。ロットNo・時刻は、数に見えても大きさではない）
    fn bar_items(&self, cx: &App) -> Vec<(String, String)> {
        let num = |id: &str| self.nodes.iter().filter_map(|n| n.sum.as_ref()).any(|s| s.items.iter().any(|x| x.0 == id && x.3.is_some()));
        pins::placed("list", cx)
            .iter()
            .filter(|p| p["file"] != "@lot" && !pins::is_lot_no_pin(p))
            .map(|p| (text_of(&p["id"]), pins::label_of(p)))
            .filter(|x| num(&x.0))
            .collect()
    }

    /// 木に出ているロットの値から物差しを作る（描くたびに）
    pub(super) fn measure_bar(&mut self, w: &mut Window, cx: &mut App) {
        let k = f32::from(u(1.));
        let b = &mut self.bar;
        b.name = Adv::of(&mut b.ruler, Face::Mono, fs::MD * k, w);
        b.value = Adv::of(&mut b.ruler, Face::Mono, fs::SM * k, w);
        b.tag = Adv::of(&mut b.ruler, Face::Ui, fs::XS * k, w);
        b.tick = b.ruler.width("✓", Face::Ui, fs::XS * k, w).ceil() + 2.;
        b.dots = b.ruler.width("…", Face::Mono, fs::SM * k, w).ceil();
        let on = self.bar.pick.clone().filter(|id| self.bar_items(cx).iter().any(|x| x.0 == *id));
        let mut vals = vec![];
        let mut widest = 0f32;
        if let Some(on) = &on {
            for r in &self.rows {
                let Row::Node(i) = r else { continue };
                let Some(x) = self.nodes[*i].sum.as_ref().and_then(|s| s.items.iter().find(|x| x.0 == *on)) else { continue };
                widest = widest.max(self.bar.value.width(&pin_text(&x.0, &x.2, x.3, cx)));
                vals.extend(x.3);
            }
        }
        let b = &mut self.bar;
        b.on = on;
        b.scale = Scale::new(vals.clone());
        b.far = b.scale.is_some_and(|s| vals.iter().any(|v| s.part(*v).1));
        b.cell = (widest + 7.).max(36.);
    }

    /// 値の欄（棒を背景に敷く。桁が行でそろうよう、字は右寄せ）
    fn bar_cell(&self, text: String, num: Option<f64>) -> gpui::Div {
        let part = self.bar.scale.zip(num.filter(|v| *v > 0.)).map(|(s, v)| s.part(v));
        div()
            .relative()
            .flex_none()
            .w(px(self.bar.cell))
            .h(u(16.))
            .rounded(u(2.))
            .overflow_hidden()
            .bg(rgb(TRACK))
            .children(part.map(|(w, _)| div().absolute().left_0().top_0().bottom_0().min_w(px(1.)).w(gpui::relative(w)).bg(rgb(FILL))))
            .when(part.is_some_and(|p| p.1), |d| d.child(notch()))
            .child(
                div()
                    .relative()
                    .px(px(3.5))
                    .text_right()
                    .font_family(mono_font())
                    .text_size(u(fs::SM))
                    .line_height(u(16.))
                    .text_color(rgb(if text == "—" { pal::SUB } else { pal::TXT }))
                    .whitespace_nowrap()
                    .child(text),
            )
    }

    /// 行の右端の棒の欄（値の無いロットは —。まだ読んでいないロットは空の欄）
    pub(super) fn row_bar(&self, s: Option<&LotSum>, cx: &App) -> Option<AnyElement> {
        let id = self.bar.on.as_ref()?;
        let it = s.and_then(|s| s.items.iter().find(|x| x.0 == *id));
        let t = it.map(|x| pin_text(&x.0, &x.2, x.3, cx)).unwrap_or_default();
        let t = if t.is_empty() && s.is_some() { "—".to_string() } else { t };
        Some(self.bar_cell(t, it.and_then(|x| x.3)).into_any_element())
    }

    /// 行の項目を、項目ごとに分けて並べる（棒を出しているとき。None: 今までの並べ方でよい）。
    /// 入りきらないときは、値を丸ごと省いて … にする（数を途中で切ると、別の値に読める）。数でない項目（材質など）を先に省く。
    /// left: 行の左の余白。tags: 右の札の字（None: 画像なしの印）
    pub(super) fn split_items(&self, s: &LotSum, left: f32, tags: &[Option<String>], cx: &App) -> Option<Vec<AnyElement>> {
        let bar = self.bar.on.as_ref()?;
        let tag = |t: &Option<String>| match t.as_deref() {
            Some("✓") => self.bar.tick,
            Some(t) => self.bar.tag.width(t) + 10.,
            None => 22.,
        };
        let tags =
            tags.iter().map(tag).sum::<f32>() + TAG_GAP * tags.len().saturating_sub(1) as f32 + if tags.is_empty() { 0. } else { GAP };
        // 枠 3・余白 4 と 4・行の右の 2
        let room = self.bar.wide.get() - self.bar.side - left - 13. - tags - self.bar.cell - GAP;
        let mut items: Vec<(String, bool)> = vec![];
        let mut parts: Vec<Part> = vec![];
        for (k, (id, file, v, num)) in s.items.iter().enumerate().filter(|(_, x)| x.0 != *bar) {
            let t = pin_text(id, v, *num, cx);
            let time = file == "@lot";
            let t = if t.is_empty() && k == 0 { "—".to_string() } else { t };
            if t.is_empty() {
                continue;
            }
            parts.push(match (k, time, num) {
                (0, ..) => Part { w: self.bar.name.width(&t).max(62.), out: 0 },
                (_, true, _) => Part { w: self.bar.value.width(&t), out: 3 },
                (_, _, Some(_)) => Part { w: self.bar.value.width(&t), out: 2 },
                _ => Part { w: self.bar.value.width(&t), out: 1 },
            });
            items.push((t, time));
        }
        let (keep, gone, spare) = fit(&parts, room, self.bar.dots);
        // 余った幅は、名前・時刻より後ろの項目の間に配る（名前・時刻の位置は、どの行でもそろえる）
        let loose = keep.iter().filter(|&&k| parts[k].out > 0 && !items[k].1).count();
        let more = if loose > 0 { (spare / loose as f32).min(WIDE - GAP) } else { 0. };
        let mono = |t: String, first: bool, sub: bool| {
            div()
                .flex_none()
                .font_family(mono_font())
                .text_size(u(if first { fs::MD } else { fs::SM }))
                .when(first, |d| d.min_w(u(62.)).font_weight(FontWeight::BOLD))
                .text_color(rgb(if sub { pal::SUB } else { pal::TXT }))
                .whitespace_nowrap()
                .child(t)
        };
        let mut out: Vec<AnyElement> = keep
            .iter()
            .map(|&k| {
                let (t, time) = items[k].clone();
                let (first, lead) = (parts[k].out == 0, if parts[k].out == 0 || time { 0. } else { more });
                mono(t, first, time).ml(px(lead)).into_any_element()
            })
            .collect();
        if let Some(k) = gone {
            out.insert(k, mono("…".into(), false, true).into_any_element());
        }
        Some(vec![div().flex().flex_none().items_center().gap(px(GAP)).children(out).into_any_element()])
    }

    /// 探す欄の右の「データバー ▾」（棒を出している間は、その項目の名前。右端の棒の欄の見出しを兼ねる）
    pub(super) fn bar_btn(&self, w: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items = self.bar_items(cx);
        if items.is_empty() && self.bar.pick.is_none() {
            return None;
        }
        let on = self.bar.on.as_ref().and_then(|id| items.iter().find(|x| x.0 == *id));
        let name = on.map_or("データバー", |x| x.1.split('(').next().unwrap_or(""));
        let on = on.is_some();
        let open = self.bar.menu;
        let btn = btn_mini(
            "barPick",
            div().flex().items_center().gap(u(4.)).child(steps(on)).child(format!("{name}{}", if open { "▴" } else { "▾" })),
        )
        .text_size(u(fs::XS))
        .map(|b| match (open, on) {
            (true, _) => b.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)).border_color(rgb(pal::ACC)),
            (_, true) => b.bg(rgb(FILL)).text_color(rgb(INK)).border_color(rgb(INK)),
            _ => b,
        })
        .tooltip(tip("ロットの行の背景に、選んだ項目の値の大きさを棒の長さで出す"))
        .on_click(cx.listener(|me, _, _, cx| {
            me.bar.menu = !me.bar.menu;
            cx.notify();
        }));
        let opt = |k: String, label: String, id: Option<String>, cx: &mut Context<Self>| {
            let on = self.bar.on == id;
            select_opt(SharedString::from(k), label, on).on_click(cx.listener(move |me, _, _, cx| me.set_bar(id.clone(), cx)))
        };
        let mut opts = vec![opt("bar-none".into(), "出さない".into(), None, cx)];
        opts.extend(items.iter().map(|(id, name)| opt(format!("bar-{id}"), name.clone(), Some(id.clone()), cx)));
        let me = cx.entity().downgrade();
        let close = move |_: &mut Window, cx: &mut App| {
            let _ = me.update(cx, |t, cx| {
                t.bar.menu = false;
                cx.notify();
            });
        };
        Some(select_field(w, btn, open, "barList", 130., opts, close).into_any_element())
    }

    /// 棒の説明（行を指したとき）
    pub(super) fn bar_tip(&self, s: &LotSum, cx: &App) -> String {
        let of = || {
            let (id, Scale(top)) = (self.bar.on.as_ref()?, self.bar.scale?);
            let v = s.items.iter().find(|x| x.0 == *id)?.3?;
            let name = pins::pin_of(id, cx).map(|p| pins::label_of(&p)).unwrap_or_default();
            let max = pin_text(id, &top.to_string(), Some(top), cx);
            Some(match v > top {
                true => format!("\n{name}の棒: 突出して大きいので、切れ目を入れています（棒は {max} でいっぱい）"),
                false => format!("\n{name}の棒: 木に出ているロットの最大 {max} の {:.0}%", v / top * 100.0),
            })
        };
        of().unwrap_or_default()
    }
}

/// 撮影: 14 ロットある日の、欠陥数と検査長をばらつかせる（1 つは突出して多い）。bar: 棒を出す項目の名前
pub(super) fn pretend(bar: &str, cx: &mut App) {
    let t = views(cx).tree;
    let Some(l) = model(cx).read(cx).lot.clone() else { return };
    let ids: Vec<(String, String)> = pins::placed("list", cx).iter().map(|p| (text_of(&p["id"]), pins::label_of(p))).collect();
    let id = |w: &str| ids.iter().find(|x| !w.is_empty() && x.1.starts_with(w)).map(|x| x.0.clone());
    let (def, len, mat) = (id("欠陥数"), id("検査長"), id("材質"));
    let on = id(bar);
    t.update(cx, |t, cx| {
        t.pretend_day(&l, cx);
        const N: [i64; 14] = [31, 12, 58, 7, 0, 1480, 0, 44, 96, 18, 0, 73, 26, 40];
        const M: [&str; 4] = ["A5182", "A1050P", "A5182", "A3004"];
        let mut lots: Vec<usize> = (0..t.nodes.len()).filter(|&i| t.nodes[i].kind == Kind::Lot).collect();
        lots.sort_by(|a, b| t.nodes[*b].name.cmp(&t.nodes[*a].name));
        for (k, i) in lots.into_iter().enumerate() {
            let Some(s) = t.nodes[i].sum.as_mut() else { continue };
            for x in &mut s.items {
                let of = Some(x.0.clone());
                let v = if of == def {
                    N[k % 14] as f64
                } else if of == len {
                    (5200 - (k * 733) % 3900) as f64
                } else {
                    if of == mat {
                        x.2 = M[k % 4].into();
                    }
                    continue;
                };
                (x.2, x.3) = (format!("{v}"), Some(v));
            }
            if k == 5 {
                s.flags = json!({"overload": 3, "overload_defined": true});
            }
        }
        t.bar.pick = on;
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_give_way_before_numbers_and_the_name_stays() {
        // 名前・時刻・材質・数・数
        let parts = [(80., 0), (36., 3), (44., 1), (30., 2), (30., 2)].map(|(w, out)| Part { w, out });
        let all = 220. + GAP * 4.;
        assert_eq!(fit(&parts, all, 8.), (vec![0, 1, 2, 3, 4], None, 0.));
        // 材質を丸ごと省き、その所に …
        let (keep, gone, _) = fit(&parts, all - 1., 8.);
        assert_eq!((keep, gone), (vec![0, 1, 3, 4], Some(2)));
        // 次は後ろの数から。… は 1 つだけ
        let (keep, gone, _) = fit(&parts, 170., 8.);
        assert_eq!((keep, gone), (vec![0, 1, 3], Some(2)));
        // どれだけ狭くても、名前は残る
        let (keep, gone, _) = fit(&parts, 10., 8.);
        assert_eq!((keep, gone), (vec![0], Some(1)));
    }

    #[test]
    fn the_longest_ordinary_value_fills_the_bar() {
        assert_eq!(Scale::new(vec![10., 40., 20.]), Some(Scale(40.)));
        // 突出した 1 つのために、ほかの棒がつぶれない
        let mut v: Vec<f64> = (1..=13).map(|k| k as f64 * 5.).collect();
        v.push(4000.);
        let s = Scale::new(v).unwrap();
        assert_eq!(s, Scale(65.));
        assert_eq!(s.part(4000.), (1., true));
        assert_eq!(s.part(32.5), (0.5, false));
        // 比べる物が無い
        assert_eq!(Scale::new(vec![0., 0.]), None);
        assert_eq!(Scale::new(vec![]), None);
    }
}
