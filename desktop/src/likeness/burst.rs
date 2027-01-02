//! 連写: 大きな欠陥は 1 つの物が何枚にも写る。検出のたびに中心がずれ、画像の中の位置だけが違う、ほぼ同じ絵が並ぶ。
//! そのまま数えると、1 つの欠陥が何件にもなり、見た目がそっくりなので転写候補・ピッチ候補の一致率も高く出てしまう。
//! ここで 1 つの欠陥にまとめ、中央に写った 1 枚を代表にする。
//!
//! 同じ物とみなすのは、次の 3 つがそろう組だけ（近くに並んだ別の欠陥・短い間隔で付いた同じ傷は、まとめない）:
//! - 2 枚をずらして重ねると、写っている物が重なる
//! - そのずらし量が、検出した位置の差と食い違わない（別の欠陥なら、どちらも自分の画像の中央に写るので、ずらさずに重なってしまう）
//! - 重ねたとき、2 枚それぞれの当の欠陥（中央の物）が、同じ所にある（1 枚に 2 つの欠陥が並んで写っていると、当の欠陥は別）

use super::{Look, Scene};

/// 位置の差がこれより大きい組は見ない（mm。ロールのピッチより十分に短い）。
pub const REACH: f64 = 80.0;
/// 同じ物とみなす条件（重ねた絵の近さ・重ねた所に入る欠陥の割合・当の欠陥どうしの重なり）。
const LIKE: f64 = 0.7;
const SHARE: f64 = 0.2;
const OWN: f64 = 0.6;
/// 検出の位置のゆれ（mm）。欠陥が大きいほど、どこを中心と見るかがゆれるので、大きさの ROOM 倍まで足す。
const SLIP: f64 = 1.0;
const ROOM: f64 = 0.35;

/// 1 つの欠陥につき、写し直しかどうかを調べる相手の数の上限。
const PEERS: usize = 24;

/// 調べる欠陥 1 つ: 位置（幅・長さ mm）・控えと絵（画像が無ければ None。控えは、欠陥が周りと見分けられなければ None）・1 画素の大きさ（mm。分からなければ 0）。
pub struct Frame<'a> {
    pub at: (f64, f64),
    pub seen: Option<&'a (Option<Look>, Scene)>,
    pub per: (f64, f64),
}

impl Frame<'_> {
    /// 中央からの外れ（端で切れていれば大きくする）。小さいほど代表に向く
    fn off(&self) -> f64 {
        let Some((Some(l), s)) = self.seen else { return f64::MAX };
        (l.at.0 / s.size.0 as f64 - 0.5).hypot(l.at.1 / s.size.1 as f64 - 0.5) + if l.cut { 1.0 } else { 0.0 }
    }

    /// 画像に写っている広さ（mm。分からなければ 0）
    fn view(&self) -> (f64, f64) {
        self.seen.map_or((0.0, 0.0), |(_, s)| (s.size.0 as f64 * self.per.0, s.size.1 as f64 * self.per.1))
    }
}

/// 2 枚が、1 つの欠陥の写し直しか。
pub fn same(a: &Frame, b: &Frame) -> bool {
    let (Some((la, sa)), Some((lb, sb))) = (a.seen, b.seen) else { return false };
    let d = ((a.at.0 - b.at.0).abs(), (a.at.1 - b.at.1).abs());
    let (known, va, vb) = (a.per.0 > 0.0 && b.per.0 > 0.0, a.view(), b.view());
    // 大きさの物差しが無ければ、位置の差とずらした量を突き合わせられない（言わない）
    if !known || d.0 > REACH || d.1 > REACH {
        return false;
    }
    // 画像の広さより離れていれば、同じ所は写らない
    if d.0 > va.0.max(vb.0) + SLIP || d.1 > va.1.max(vb.1) + SLIP {
        return false;
    }
    // 画像の向き（左右・上下がどちらへ進むか）は分からないので、ずれの大きさだけを比べる。見分けられない物は、画像いっぱいの欠陥とみなす
    let span = |l: &Option<Look>, s: &Scene| l.as_ref().map_or((s.size.0 as f64, s.size.1 as f64), |l| (l.w, l.h));
    let ((wa, ha), (wb, hb), per) = (span(la, sa), span(lb, sb), a.per);
    let slip = (SLIP + wa.max(wb) * per.0 * ROOM, SLIP + ha.max(hb) * per.1 * ROOM);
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
pub fn near<'a, T, F: Fn(&T) -> (f64, f64) + Copy + 'a>(items: &'a [T], i: usize, at: F) -> impl Iterator<Item = usize> + 'a {
    let me = at(&items[i]);
    (i + 1..items.len())
        .take_while(move |&j| at(&items[j]).1 - me.1 <= REACH)
        .filter(move |&j| (at(&items[j]).0 - me.0).abs() <= REACH)
        .take(PEERS)
}

/// 同じ面の欠陥を、写し直しどうしにまとめる（長さ方向の順に並べて渡す）。→ 組（代表が先頭。1 つだけの物は出さない）
pub fn groups(items: &[Frame]) -> Vec<Vec<usize>> {
    let mut root: Vec<usize> = (0..items.len()).collect();
    fn top(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for i in 0..items.len() {
        for j in near(items, i, |f| f.at) {
            let (p, q) = (top(&mut root, i), top(&mut root, j));
            if p != q && same(&items[i], &items[j]) {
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
