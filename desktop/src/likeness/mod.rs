//! 画像の一致率: 2 つの欠陥の見た目（形・大きさ・濃さ）が、どれだけ同じか。
//!
//! 転写候補（表と裏の組）とピッチ候補（等間隔の列）は位置だけで決めているので、たまたま同じ所にある別の欠陥も入る。
//! 同じ汚れが写った・同じロールの傷が付いたのなら、見た目も似るはずなので、それを 0〜100% の数にして確からしさを足す。
//! 合否や原因を決める物ではなく、見比べる順を決める手がかり。
//!
//! 画像 1 枚から「見た目の控え」（Look）を作り、控えどうしを比べる（画像を何度も読まない）:
//! - 形: 重なり・細長さ・傾き・尾の偏りなど（form.rs）。一致率の主役
//! - 大きさ: 幅と長さの広がり（標準偏差）の積の比の平方根。画素の数を、同じ面の中央値の物差し（mm/px）で mm に直す
//! - 濃さ: 周りとの明るさの差の比。明と暗が逆なら 0
//!
//! 一致率は、この 3 つの重みつきの平均（形 6・大きさ 2.5・濃さ 1.5。形を主役にする。転写は巻くたびに薄くなるので、濃さは軽く見る）。
//! 見た人が内訳から確かめられる。比べ方と重みは examples/matchbench.rs で測って決めた。
//!
//! 主な欠陥は 0.5〜1.2 mm² と小さく、縁がぼけているので（bench.rs の頭）、次の 3 つで端の 1 画素・濃さの違いに強くしてある:
//! 欠陥の範囲を「その欠陥の濃さの何割か」で切る・大きさを端から端でなく広がりで見る・升目を隣とならす。
//!
//! 転写では、表と裏のカメラで左右・上下が逆に写ることがある。4 つの向きのうち、いちばん重なる向きで比べる
//! （向きを 1 つに決めて比べても、見分けはほとんど変わらない）。同じ面のピッチでは向きを変えない。

pub mod bench;
pub mod burst;
mod form;
mod scene;
mod serve;
#[cfg(test)]
mod tests;
mod view;

pub use form::Shot;
use form::{form, FINE, SPAN};
pub use scene::{scene, Lap, Scene};
pub(crate) use serve::picture;
pub use serve::{api, bursts, Joined, Looks};

use crate::thumb::Raster;

/// 「地からはっきり分かれた」とみなす濃さ（地のばらつきの何倍か）。
const CLEAR: f64 = 4.0;

/// 欠陥 1 つの見た目の控え。
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// 濃淡（横と縦をそれぞれ広がりでそろえた FINE×FINE。欠陥の中の濃さの平均が 128）
    fine: Box<[u8]>,
    /// 画像の上の幅・長さ（px）
    pub w: f64,
    pub h: f64,
    /// 広がり（濃さで重みを付けた標準偏差 px。端の 1 画素の拾い方に左右されない）
    dev: (f64, f64),
    /// 画像の端で切れている（大きな欠陥が隣の画像にまたがる）
    pub cut: bool,
    /// 周りとの明るさの差（暗い欠陥は負）
    pub dark: f64,
    /// 欠陥の重心（画像の px）と、地の明るさ（見比べる絵を切り出すのに使う）
    at: (f64, f64),
    ground: f64,
    /// 拾ったときのならしの広さ（px）
    blur: usize,
}

/// 2 つの見た目の近さ（どれも 0〜1）と、比べた向き。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match {
    pub total: f64,
    pub shape: f64,
    pub size: f64,
    pub dark: f64,
    pub flip: Flip,
}

/// 向き（0: そのまま・1: 左右が逆・2: 上下が逆・3: 両方）。
pub type Flip = u8;

fn gray(r: &Raster) -> Vec<f64> {
    r.px.chunks(r.ch).take(r.w * r.h).map(|p| p.iter().take(3).map(|v| *v as f64).sum::<f64>() / r.ch.min(3) as f64).collect()
}

/// 周り（縦横 2k+1 画素）の平均でならす（端は端の値をくり返す）。
fn smooth(g: &[f64], w: usize, h: usize, k: usize) -> Vec<f64> {
    // 1 列ぶんの走る合計。n 個おきに step 離れた値を読む
    let run = |src: &[f64], dst: &mut [f64], start: usize, n: usize, step: usize| {
        let at = |i: isize| src[start + i.clamp(0, n as isize - 1) as usize * step];
        let k = k as isize;
        let mut s: f64 = (-k..=k).map(at).sum();
        for i in 0..n as isize {
            dst[start + i as usize * step] = s / (2 * k + 1) as f64;
            s += at(i + k + 1) - at(i - k);
        }
    };
    let (mut a, mut b) = (vec![0f64; w * h], vec![0f64; w * h]);
    (0..h).for_each(|y| run(g, &mut a, y * w, w, 1));
    (0..w).for_each(|x| run(&a, &mut b, x, h, w));
    b
}

/// まとまり 1 つ（番号・画素の数・濃さの合計・縁に触れた画素の数〈上下・左右〉・広がり〈横・縦の端から端〉）。
struct Part {
    id: u32,
    area: usize,
    mass: f64,
    touch: (usize, usize),
    x: (usize, usize),
    y: (usize, usize),
    sign: f64,
}

/// 画像から見た目の控えを作る。欠陥が周りと見分けられなければ None。
pub fn look(r: &Raster) -> Option<Look> {
    found(r).map(|p| p.look)
}

/// 画像から拾った欠陥: 主な物の控え・画像に写っている同じ明暗の欠陥ぜんぶの画素ごとの濃さ（外は 0）・濃さが地のばらつきの何倍か。
struct Found {
    look: Look,
    all: Vec<f64>,
    clear: f64,
}

fn found(r: &Raster) -> Option<Found> {
    if r.w < 8 || r.h < 8 || r.px.len() < r.w * r.h * r.ch {
        return None;
    }
    const WIDE: usize = 4;
    // ざらつきをならしてから拾う。細かくならして地からはっきり分かれなければ（薄いしみは切れ切れに拾われる）、広くならして拾い直す
    let g = gray(r);
    let fine = pick(&smooth(&g, r.w, r.h, 1), r.w, r.h, 1);
    if fine.as_ref().is_some_and(|f| f.clear >= CLEAR) {
        return fine;
    }
    pick(&smooth(&g, r.w, r.h, WIDE), r.w, r.h, WIDE).or(fine)
}

/// 地 bg から thr より離れた画素のまとまり（上下左右につながる、同じ明暗の物）。→ まとまりと、画素ごとの番号（0: 地）
fn parts_of(g: &[f64], w: usize, h: usize, bg: f64, thr: f64) -> (Vec<Part>, Vec<u32>) {
    let sign = |i: usize| match g[i] - bg {
        d if d < -thr => -1i8,
        d if d > thr => 1,
        _ => 0,
    };
    let mut label = vec![0u32; w * h];
    let (mut parts, mut stack) = (Vec::<Part>::new(), vec![]);
    for s in 0..w * h {
        let sg = sign(s);
        if sg == 0 || label[s] != 0 {
            continue;
        }
        let mut p = Part { id: parts.len() as u32 + 1, area: 0, mass: 0.0, touch: (0, 0), x: (w, 0), y: (h, 0), sign: sg as f64 };
        label[s] = p.id;
        stack.push(s);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            p.area += 1;
            p.mass += (g[i] - bg).abs();
            p.touch.0 += (y == 0 || y + 1 == h) as usize;
            p.touch.1 += (x == 0 || x + 1 == w) as usize;
            (p.x, p.y) = ((p.x.0.min(x), p.x.1.max(x)), (p.y.0.min(y), p.y.1.max(y)));
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                if ok && label[j] == 0 && sign(j) == sg {
                    label[j] = p.id;
                    stack.push(j);
                }
            }
        }
        parts.push(p);
    }
    (parts, label)
}

/// 明るさの度数（1/4 刻み）。
struct Hist([u32; 1024]);

impl Hist {
    fn new(v: impl Iterator<Item = f64>) -> Hist {
        let mut h = [0; 1024];
        v.for_each(|v| h[((v * 4.0) as usize).min(1023)] += 1);
        Hist(h)
    }

    /// 下から p（0〜1）の所の値
    fn at(&self, p: f64) -> f64 {
        let (t, mut acc) = ((p * self.0.iter().sum::<u32>() as f64) as u32, 0);
        let k = self.0.iter().position(|c| {
            acc += c;
            acc > t
        });
        k.unwrap_or(1023) as f64 / 4.0
    }

    /// 2 つの山に分ける境（山の間の離れ方がいちばん大きくなる所）
    fn split(&self) -> f64 {
        let (n, sum) = self.0.iter().enumerate().fold((0.0, 0.0), |a, (k, c)| (a.0 + *c as f64, a.1 + k as f64 * *c as f64));
        let (mut n0, mut s0, mut best) = (0.0, 0.0, (0.0, 0));
        for (k, c) in self.0.iter().enumerate() {
            n0 += *c as f64;
            s0 += k as f64 * *c as f64;
            if n0 > 0.0 && n0 < n {
                let gap = s0 / n0 - (sum - s0) / (n - n0);
                let v = n0 * (n - n0) * gap * gap;
                best = if v > best.0 { (v, k) } else { best };
            }
        }
        (best.1 + 1) as f64 / 4.0
    }
}

/// 地の明るさと、地のざらつき（標準偏差）。lag: ならしで互いに似なくなる離れ方（画素）。
/// 大きな汚れが画像の半分ほどを占めると、真ん中の値も散らばりも汚れに引きずられる。散らばりが隣どうしの差から見た
/// ざらつきよりずっと大きければ、明るさを 2 つに分け、画像の縁を長く占める方を地とする
fn ground(g: &[f64], w: usize, h: usize, lag: usize) -> (f64, f64) {
    let all = Hist::new(g.iter().copied());
    let wide = |h: &Hist| (h.at(0.75) - h.at(0.25)) / 1.35;
    let fine =
        Hist::new((0..h).flat_map(|y| (lag..w).map(move |x| (y * w + x, lag))).map(|(i, l)| (g[i] - g[i - l]).abs())).at(0.5) / 0.954;
    let (bg, sigma) = (all.at(0.5), wide(&all));
    if sigma <= (fine * 2.5).max(3.0) {
        return (bg, sigma.max(1.0));
    }
    let t = all.split();
    let rim = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1]));
    let (up, n) = rim.fold((0, 0), |(up, n), i| (up + (g[i] >= t) as usize, n + 1));
    let one = Hist::new(g.iter().copied().filter(|v| (*v >= t) == (up * 2 >= n)));
    (one.at(0.5), wide(&one).max(1.0))
}

/// ならした濃淡 g（縦横 2k+1 画素の平均）から欠陥を拾う。
fn pick(g: &[f64], w: usize, h: usize, k: usize) -> Option<Found> {
    let (bg, sigma) = ground(g, w, h, 2 * k + 2);
    // 1 度目: 地からはっきり離れた所を拾い、いちばん目立つまとまり（濃さの合計が大きい物）を決める
    let min = ((w * h) as f64 * 0.0005).max(4.0) as usize;
    let first = parts_of(g, w, h, bg, (3.5 * sigma).max(5.0));
    // 画像の縁に沿う帯（板の外・継ぎ目）は欠陥ではない: 1 辺の 6 割より長く縁に触れ、画像の 1/3 までの物（広いしみは残す）。
    // 帯しか無い画像は「見分けられない」とする（帯どうしを比べると、別物が「よく似ている」になる）
    let band = |p: &Part| (p.touch.0 * 10 > w * 6 || p.touch.1 * 10 > h * 6) && p.area * 3 < w * h;
    let lead = first.0.iter().filter(|p| p.area >= min && !band(p)).max_by(|a, b| a.mass.total_cmp(&b.mass))?;
    // 2 度目: その濃さの何割かまでを欠陥とみなして拾い直す（ぼけた縁のどこまでが欠陥かが、濃さと地のざらつきに左右されない）
    let mut deep: Vec<f64> = (0..w * h).filter(|&i| first.1[i] == lead.id).map(|i| (g[i] - bg).abs()).collect();
    let top = (deep.len() - 1) * 9 / 10;
    let peak = *deep.select_nth_unstable_by(top, f64::total_cmp).1;
    let (parts, label) = parts_of(g, w, h, bg, (0.45 * peak).max(2.0 * sigma));
    let inside = |p: &Part| p.sign == lead.sign && !band(p) && p.area >= min;
    let main = parts.iter().filter(|p| inside(p)).max_by(|a, b| a.mass.total_cmp(&b.mass))?;
    // 散った汚れは、主なまとまりの近くにある、同じ明暗の、ある程度の大きさの物を合わせて 1 つの形と見る（離れた物は、混ざって写った別の欠陥）
    let near = |p: &Part| {
        let gap = |a: (usize, usize), b: (usize, usize)| b.0.saturating_sub(a.1).max(a.0.saturating_sub(b.1)) as f64;
        let room = ((main.x.1 - main.x.0).max(main.y.1 - main.y.0) as f64).max(6.0);
        gap(main.x, p.x).hypot(gap(main.y, p.y)) <= room
    };
    let used: Vec<bool> = std::iter::once(false)
        .chain(parts.iter().map(|p| p.id == main.id || (inside(p) && p.mass >= main.mass * 0.12 && near(p))))
        .collect();
    let depth: Vec<f64> = (0..w * h).map(|i| if used[label[i] as usize] { (g[i] - bg).abs() } else { 0.0 }).collect();
    let (mut m, mut sx, mut sy, mut sxx, mut syy, mut area) = (0f64, 0f64, 0f64, 0f64, 0f64, 0usize);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            let v = depth[y * w + x];
            if v > 0.0 {
                let (fx, fy) = (x as f64, y as f64);
                m += v;
                sx += v * fx;
                sy += v * fy;
                sxx += v * fx * fx;
                syy += v * fy * fy;
                area += 1;
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    // 端に 3 画素以上触れていれば、続きが隣の画像にある
    let cut = parts.iter().any(|p| used[p.id as usize] && p.touch.0 + p.touch.1 > 3);
    let (cx, cy, mean) = (sx / m, sy / m, m / area as f64);
    let dev = |s2: f64, c: f64| (s2 / m - c * c + 1.0 / 12.0).max(1.0 / 12.0).sqrt();
    let (dx, dy) = (dev(sxx, cx), dev(syy, cy));
    let at = |x: f64, y: f64| -> f64 {
        let (fx, fy) = (x.floor(), y.floor());
        let p = |x: f64, y: f64| {
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                0.0
            } else {
                depth[y as usize * w + x as usize]
            }
        };
        let (ax, ay) = (x - fx, y - fy);
        (p(fx, fy) * (1.0 - ax) + p(fx + 1.0, fy) * ax) * (1.0 - ay) + (p(fx, fy + 1.0) * (1.0 - ax) + p(fx + 1.0, fy + 1.0) * ax) * ay
    };
    // 升目 1 つを 2×2 の点の平均で埋める（升目が画素より大きいときに、細い所を飛ばさない）
    let step = |k: usize, d: f64, c: f64| c + ((k as f64 + 0.5) / (FINE * 2) as f64 * 2.0 - 1.0) * SPAN * d;
    let fine = (0..FINE * FINE)
        .map(|k| {
            let (gx, gy) = (k % FINE * 2, k / FINE * 2);
            let s: f64 = (0..4).map(|q| at(step(gx + q % 2, dx, cx), step(gy + q / 2, dy, cy))).sum();
            (s / 4.0 / mean * 128.0).round().min(255.0) as u8
        })
        .collect();
    let look = Look {
        fine,
        w: (x1 - x0 + 1) as f64,
        h: (y1 - y0 + 1) as f64,
        dev: (dx, dy),
        cut,
        dark: main.sign * mean,
        at: (cx, cy),
        ground: bg,
        blur: k,
    };
    let shown: Vec<bool> = std::iter::once(false).chain(parts.iter().map(inside)).collect();
    let all = (0..w * h).map(|i| if shown[label[i] as usize] { (g[i] - bg).abs() } else { 0.0 }).collect();
    Some(Found { look, all, clear: mean / sigma })
}

/// 小さい方 ÷ 大きい方（どちらかが 0 以下なら 0）。
fn ratio(a: f64, b: f64) -> f64 {
    if a > 0.0 && b > 0.0 {
        a.min(b) / a.max(b)
    } else {
        0.0
    }
}

/// 1 画素の大きさ（mm。幅・長さ）。欠陥データの大きさを画像の上の大きさで割った値の、同じ面の中央値。
/// 小さな欠陥は端の 1 画素の拾い方で大きさが 1 割以上ゆれるので、欠陥ごとの mm を比べるより、中央値の物差しを当てる方が確か。
pub struct Ruler((f64, f64));

impl Ruler {
    /// items: 同じ面の欠陥の控えと、欠陥データの大きさ（mm。無ければ 0）
    pub fn new<'a>(items: impl Iterator<Item = (&'a Look, (f64, f64))>) -> Ruler {
        let (mut x, mut y): (Vec<f64>, Vec<f64>) =
            items.filter(|(l, m)| m.0 > 0.0 && m.1 > 0.0 && !l.cut).map(|(l, m)| (m.0 / l.w, m.1 / l.h)).unzip();
        let mid = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            if v.len() < 3 {
                0.0
            } else {
                v[v.len() / 2]
            }
        };
        Ruler((mid(&mut x), mid(&mut y)))
    }

    /// 1 画素の大きさの中央値（幅・長さ mm。測れる欠陥が足りなければ (0, 0)）
    pub fn mid(&self) -> (f64, f64) {
        if self.0 .0 > 0.0 && self.0 .1 > 0.0 {
            self.0
        } else {
            (0.0, 0.0)
        }
    }

    /// この欠陥の画像の 1 画素の大きさ。中央値から、画素の拾い方では言えないほど離れているときは、その欠陥の値を使う
    /// （走査の速さが変わって縦の縮尺が違う画像）。mm が無ければ (0, 0)
    pub fn per(&self, l: &Look, mm: (f64, f64)) -> (f64, f64) {
        let one = |mid: f64, mm: f64, px: f64| {
            let own = if mm > 0.0 { mm / px } else { 0.0 };
            let near = own == 0.0 || l.cut || (own - mid).abs() * px <= mid * (3.0 + px * 0.25);
            if mid > 0.0 && near {
                mid
            } else {
                own
            }
        };
        let p = (one(self.0 .0, mm.0, l.w), one(self.0 .1, mm.1, l.h));
        if p.0 > 0.0 && p.1 > 0.0 {
            p
        } else {
            (0.0, 0.0)
        }
    }
}

/// 見た目の近さ。turned: 左右・上下が逆に写っているかもしれない（転写の表と裏）。
pub fn compare(a: &Shot, b: &Shot, turned: bool) -> Match {
    let mm = a.per.0 > 0.0 && b.per.0 > 0.0;
    let ((aw, ah), (bw, bh)) = (a.spread(mm), b.spread(mm));
    let (shape, flip) = form(a, b, ratio(aw * bh, ah * bw), if turned { &[0, 1, 2, 3] } else { &[0] });
    let size = ratio(aw * ah, bw * bh).sqrt();
    let (da, db) = (a.look.dark, b.look.dark);
    let dark = if da * db > 0.0 { ratio(da.abs(), db.abs()) } else { 0.0 };
    Match { total: 0.6 * shape + 0.25 * size + 0.15 * dark, shape, size, dark, flip }
}

/// 列の中で見比べる相手の数の上限（長い列でも、かかる時間が個数の 2 乗にならないように）。
const PEERS: usize = 24;

/// 同じ面に並ぶ欠陥の列: 1 つずつ、仲間との一致率の中央値（1 つだけ別の欠陥が混じると、その 1 つが低く出る）。
/// 画像の無い・見分けられない欠陥は None。比べられる物が 2 つ未満なら全部 None
pub fn chain(items: &[Option<&Shot>]) -> Vec<Option<f64>> {
    let at: Vec<usize> = (0..items.len()).filter(|&i| items[i].is_some()).collect();
    let step = at.len().div_ceil(PEERS).max(1);
    let peers: Vec<usize> = at.iter().copied().step_by(step).collect();
    (0..items.len())
        .map(|i| {
            let me = items[i]?;
            let mut v: Vec<f64> = peers.iter().filter(|&&j| j != i).filter_map(|&j| Some(compare(me, items[j]?, false).total)).collect();
            v.sort_by(f64::total_cmp);
            (!v.is_empty()).then(|| (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.0)
        })
        .collect()
}
