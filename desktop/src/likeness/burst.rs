//! 連写: 大きな欠陥は 1 つの物が何枚にも写る。検出のたびに中心がずれ、画像の中の位置だけが違う、ほぼ同じ絵が並ぶ。
//! そのまま数えると、1 つの欠陥が何件にもなり、見た目がそっくりなので転写候補・ピッチ候補の一致率も高く出てしまう。
//! ここで 1 つの欠陥にまとめ、中央に写った 1 枚を代表にする。
//!
//! 同じ物とみなすのは、次の 5 つがそろう組だけ（近くに並んだ別の欠陥・短い間隔で付いた同じ傷は、まとめない）:
//! - 検出した位置が近い（中心は欠陥の上にあるはずなので、欠陥の大きさまで。小さい欠陥でも、検出の揺れの分は許す: Rule::reach）
//! - 検査計が測った大きさがそろう（端で切れた物は問わない）
//! - 2 枚をずらして重ねると、写っている物が重なる
//! - そのずらし量が、検出した位置の差と、カメラとラインの検出精度の分しか食い違わない（Rule::slip。同じ物なので、欠陥の大きさには依らない。
//!   別の欠陥なら、どちらも自分の画像の中央に写るので、ずらさずに重なってしまう）
//! - 重ねたとき、2 枚それぞれの当の欠陥（中央の物）が、同じ所にある（1 枚に 2 つの欠陥が並んで写っていると、当の欠陥は別）

use super::{Look, Scene};

/// 位置の差がこれより大きい組は見ない（mm。ロールのピッチより十分に短い）。
const MOST: f64 = 80.0;
/// 切れていない 2 枚の大きさ（検査計の値）が、これよりそろっていなければ別の物（小さい方 ÷ 大きい方）。
const AGREE: f64 = 0.7;
/// 同じ物とみなす条件（重ねた絵の近さ・重ねた所に入る欠陥の割合・当の欠陥どうしの重なり）。
const LIKE: f64 = 0.7;
const SHARE: f64 = 0.2;
const OWN: f64 = 0.6;

/// 位置の許し方（mm。幅・長さ）。設定 duplicate_shots で替えられる（実データで見直すため）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    /// 同じ欠陥の、検出した位置どうしの離れ（欠陥の大きさと合わせて使う: near_by）
    pub reach: (f64, f64),
    /// 画像の中のずれと、検出した位置の差の食い違い（カメラとラインの検出精度）
    pub slip: (f64, f64),
}

impl Default for Rule {
    fn default() -> Rule {
        Rule { reach: (2.0, 20.0), slip: (1.0, 2.0) }
    }
}

impl Rule {
    /// 設定から（無い鍵・0 より小さい値は既定のまま）
    pub fn new(v: &serde_json::Value) -> Rule {
        let d = Rule::default();
        let mm = |k: &str, d: f64| v[k].as_f64().filter(|x| *x >= 0.0).unwrap_or(d);
        Rule {
            reach: (mm("reach_width_mm", d.reach.0), mm("reach_length_mm", d.reach.1)),
            slip: (mm("slip_width_mm", d.slip.0), mm("slip_length_mm", d.slip.1)),
        }
    }

    /// 1 つの欠陥の写し直しでありうる近さか。大きい欠陥では大きさの 100% に寄り、小さい欠陥でも reach の分は残る（なめらかにつなぐ）
    fn near_by(&self, a: Spot, b: Spot) -> bool {
        let ok = |d: f64, size: f64, reach: f64| d.abs() <= size.hypot(reach).min(MOST);
        ok(a.at.0 - b.at.0, a.size.0.max(b.size.0), self.reach.0) && ok(a.at.1 - b.at.1, a.size.1.max(b.size.1), self.reach.1)
    }
}

/// 検査計が記録した位置と大きさ（幅・長さ mm。大きさは分からなければ 0）。
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    pub at: (f64, f64),
    pub size: (f64, f64),
}

/// 1 つの欠陥につき、写し直しかどうかを調べる相手の数の上限。
const PEERS: usize = 24;

/// 調べる欠陥 1 つ: 位置と大きさ・控えと絵（画像が無ければ None。控えは、欠陥が周りと見分けられなければ None）・1 画素の大きさ（mm。分からなければ 0）。
pub struct Frame<'a> {
    pub spot: Spot,
    pub seen: Option<&'a (Option<Look>, Scene)>,
    pub per: (f64, f64),
}

impl Frame<'_> {
    /// 中央からの外れ（端で切れていれば大きくする）。小さいほど代表に向く
    fn off(&self) -> f64 {
        let Some((Some(l), s)) = self.seen else { return f64::MAX };
        (l.at.0 / s.size.0 as f64 - 0.5).hypot(l.at.1 / s.size.1 as f64 - 0.5) + if l.cut { 1.0 } else { 0.0 }
    }
}

/// 2 枚が、1 つの欠陥の写し直しか。
pub fn same(a: &Frame, b: &Frame, rule: &Rule) -> bool {
    let (Some((la, sa)), Some((lb, sb))) = (a.seen, b.seen) else { return false };
    let (per, p, q) = (a.per, a.spot, b.spot);
    // 大きさの物差しが無ければ、位置の差とずらした量を突き合わせられない（言わない）
    if per.0 <= 0.0 || b.per.0 <= 0.0 || !rule.near_by(p, q) {
        return false;
    }
    // 検査計の大きさは端の画素の拾い方でゆれるので、2 画素の違いは問わない
    let alike = |p: f64, q: f64, px: f64| p <= 0.0 || q <= 0.0 || p.min(q) + 2.0 * px >= AGREE * p.max(q);
    let whole = [la, lb].into_iter().flatten().all(|l| !l.cut);
    if whole && !(alike(p.size.0, q.size.0, per.0) && alike(p.size.1, q.size.1, per.1)) {
        return false;
    }
    // 画像の向き（左右・上下がどちらへ進むか）は分からないので、ずれの大きさだけを比べる。重ねるのは升目ごとなので、半升より細かくは問わない
    let half = sa.step() as f64 / 2.0;
    let slip = (rule.slip.0.max(half * per.0), rule.slip.1.max(half * per.1));
    let d = ((p.at.0 - q.at.0).abs(), (p.at.1 - q.at.1).abs());
    let ok = move |x: f64, y: f64| (x.abs() * per.0 - d.0).abs() <= slip.0 && (y.abs() * per.1 - d.1).abs() <= slip.1;
    // 2 枚とも欠陥を地から見分けられたか。画像の端まで続く大きな欠陥では、どちらが地かも取り違えるので、濃淡そのものも見る
    let clear = matches!((la, lb), (Some(p), Some(q)) if p.dark * q.dark > 0.0);
    let big = !clear || [la, lb].into_iter().flatten().any(|l| l.cut);
    let hit = sa.laps(sb, ok).any(|l| {
        let lines_up = (clear && l.like >= LIKE && l.share >= SHARE) || (big && l.tone >= LIKE && l.room >= SHARE);
        lines_up && (!clear || l.own >= OWN)
    });
    hit
}

/// i より後ろで、写し直しかもしれないほど近い物（長さ方向の順の並び。密に並んだ所でも、調べる数は PEERS まで）
pub fn near<'a, T>(items: &'a [T], i: usize, rule: &'a Rule, spot: fn(&T) -> Spot) -> impl Iterator<Item = usize> + 'a {
    let me = spot(&items[i]);
    (i + 1..items.len())
        .take_while(move |&j| spot(&items[j]).at.1 - me.at.1 <= MOST)
        .filter(move |&j| rule.near_by(me, spot(&items[j])))
        .take(PEERS)
}

/// 同じ面の欠陥を、写し直しどうしにまとめる（長さ方向の順に並べて渡す）。→ 組（代表が先頭。1 つだけの物は出さない）
pub fn groups(items: &[Frame], rule: &Rule) -> Vec<Vec<usize>> {
    let mut root: Vec<usize> = (0..items.len()).collect();
    fn top(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for i in 0..items.len() {
        for j in near(items, i, rule, |f| f.spot) {
            let (p, q) = (top(&mut root, i), top(&mut root, j));
            if p != q && same(&items[i], &items[j], rule) {
                root[q] = p;
            }
        }
    }
    let mut by = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for i in 0..items.len() {
        by.entry(top(&mut root, i)).or_default().push(i);
    }
    let mut out: Vec<Vec<usize>> = by.into_values().filter(|v| v.len() > 1).collect();
    for v in &mut out {
        let lead = (0..v.len()).min_by(|&p, &q| items[v[p]].off().total_cmp(&items[v[q]].off())).unwrap_or(0);
        v[..=lead].rotate_right(1);
    }
    out
}
