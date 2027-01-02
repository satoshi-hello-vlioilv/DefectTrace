use super::bench::*;
use super::*;

/// 1 枚の上の四角（濃さ v・地は 160 前後）
fn spot(at: (usize, usize), size: (usize, usize), v: u8) -> Raster {
    crate::classify::bench::raster(100, 80, |x, y| {
        if (at.0..at.0 + size.0).contains(&x) && (at.1..at.1 + size.1).contains(&y) {
            v
        } else {
            156 + ((x * 7 + y * 13) % 9) as u8
        }
    })
}

fn of(r: &Raster) -> Look {
    look(r).expect("欠陥が見つかる")
}

const NO_MM: (f64, f64) = (0.0, 0.0);

#[test]
fn the_same_spot_elsewhere_in_the_picture_matches_fully() {
    let (a, b) = (of(&spot((20, 20), (12, 8), 60)), of(&spot((61, 47), (12, 8), 60)));
    let m = compare((&a, NO_MM), (&b, NO_MM), false);
    assert!(m.total > 0.97, "場所が違うだけの同じ物: {m:?}");
}

#[test]
fn size_and_darkness_each_lower_their_own_part() {
    let a = of(&spot((20, 20), (12, 12), 60));
    let big = of(&spot((20, 20), (24, 24), 60));
    let pale = of(&spot((20, 20), (12, 12), 110));
    let bright = of(&spot((20, 20), (12, 12), 250));
    let c = |b: &Look| compare((&a, NO_MM), (b, NO_MM), false);
    assert!(c(&big).size < 0.6 && c(&big).shape > 0.85, "倍の大きさ: {:?}", c(&big));
    assert!((0.4..0.6).contains(&c(&pale).dark) && c(&pale).size > 0.95, "半分の濃さ: {:?}", c(&pale));
    assert_eq!(c(&bright).dark, 0.0, "明と暗が逆");
}

#[test]
fn a_mirrored_shape_matches_only_when_it_may_be_turned() {
    // かぎ形（左右が逆だと重ならない）
    let hook = |flip: bool| {
        crate::classify::bench::raster(90, 90, move |x, y| {
            let x = if flip { 89 - x } else { x };
            let on = ((30..36).contains(&x) && (25..65).contains(&y)) || ((30..60).contains(&x) && (59..65).contains(&y));
            if on {
                50
            } else {
                158 + ((x * 5 + y * 11) % 7) as u8
            }
        })
    };
    let (a, b) = (of(&hook(false)), of(&hook(true)));
    let (kept, turned) = (compare((&a, NO_MM), (&b, NO_MM), false), compare((&a, NO_MM), (&b, NO_MM), true));
    assert!(kept.shape < 0.6 && turned.shape > 0.95 && turned.flip == 1, "{kept:?} {turned:?}");
}

#[test]
fn the_ruler_of_each_side_evens_out_the_cameras() {
    let (a, b) = (of(&spot((20, 20), (12, 8), 60)), of(&spot((20, 20), (6, 8), 60)));
    let m = compare((&a, (0.1, 0.1)), (&b, (0.2, 0.1)), false);
    assert!(m.size > 0.9 && m.shape > 0.9, "横の倍率が倍違うカメラで写した同じ物: {m:?}");
    assert!(compare((&a, (0.1, 0.1)), (&b, NO_MM), false).size < 0.8, "片方に物差しが無ければ px で比べる");
}

#[test]
fn the_ruler_is_the_median_unless_the_picture_clearly_differs() {
    let (small, long) = (of(&spot((20, 20), (6, 6), 60)), of(&spot((20, 10), (6, 50), 60)));
    // 1 画素ぶん大きく拾われた欠陥が混じっても、物差しは 0.1 mm/px のまま
    let mm = |l: &Look, more: f64| ((l.w + more) * 0.1, l.h * 0.1);
    let r = Ruler::new([0.0, 0.0, 1.0].into_iter().map(|m| (&small, mm(&small, m))));
    let even = |p: (f64, f64)| (p.0 - 0.1).abs() < 1e-9 && (p.1 - 0.1).abs() < 1e-9;
    assert!(even(r.per(&small, mm(&small, 1.0))));
    let slow = r.per(&long, (long.w * 0.1, long.h * 0.2));
    assert!((slow.0 - 0.1).abs() < 1e-9 && (slow.1 - 0.2).abs() < 1e-9, "走査の速さが違う画像は、その欠陥の値: {slow:?}");
    assert!(even(r.per(&small, NO_MM)), "大きさの無い欠陥にも当てる");
    assert_eq!(Ruler::new(std::iter::empty()).per(&small, NO_MM), NO_MM);
}

#[test]
fn a_dot_and_a_line_do_not_share_a_shape() {
    let (dot, line) = (of(&spot((30, 30), (9, 9), 60)), of(&spot((30, 10), (4, 50), 60)));
    assert!(compare((&dot, NO_MM), (&line, NO_MM), false).shape < 0.3);
}

#[test]
fn a_stain_that_fills_half_the_picture_is_still_found() {
    let l = of(&spot((0, 10), (60, 70), 90));
    assert!(l.dark < -50.0 && l.cut && l.w > 55.0 && l.w < 65.0, "汚れを地と取り違えない: {l:?}");
    assert!(!of(&spot((20, 20), (12, 8), 60)).cut);
}

#[test]
fn another_defect_in_the_same_picture_is_left_out() {
    let (one, mut two) = (spot((20, 20), (12, 10), 60), spot((20, 20), (12, 10), 60));
    for y in 60..68 {
        two.px[y * 100 + 80..y * 100 + 88].fill(70);
    }
    assert!(compare((&of(&one), NO_MM), (&of(&two), NO_MM), false).total > 0.97);
}

#[test]
fn a_dark_edge_of_the_picture_is_not_the_defect() {
    let r = spot((40, 40), (10, 10), 70);
    let mut band = spot((40, 40), (10, 10), 70);
    band.px[..100 * 9].fill(20);
    let (a, b) = (of(&r), of(&band));
    assert!(compare((&a, NO_MM), (&b, NO_MM), false).total > 0.95, "縁の帯を欠陥と取り違えない");
    let mut only = spot((0, 0), (0, 0), 0);
    only.px[..100 * 9].fill(20);
    assert!(look(&only).is_none(), "帯しか無い画像は、比べる物が無い");
}

#[test]
fn a_blank_picture_has_no_look() {
    assert!(look(&crate::classify::bench::raster(60, 60, |x, y| 150 + ((x * 3 + y * 5) % 6) as u8)).is_none());
    assert!(look(&Raster { w: 4, h: 4, ch: 1, px: vec![0; 16] }).is_none(), "小さすぎる画像");
    assert!(look(&Raster { w: 50, h: 50, ch: 3, px: vec![0; 50] }).is_none(), "途中で切れた画像");
}

#[test]
fn the_odd_one_in_a_chain_stands_out() {
    let a = of(&spot((20, 20), (12, 8), 60));
    let odd = of(&spot((20, 20), (4, 40), 120));
    let v = chain(&[Some((&a, NO_MM)), Some((&a, NO_MM)), None, Some((&a, NO_MM)), Some((&odd, NO_MM))]);
    assert!(v[2].is_none() && v[0].unwrap() > 0.97 && v[4].unwrap() < 0.6, "{v:?}");
    assert_eq!(chain(&[Some((&a, NO_MM)), None]), vec![None, None], "比べる相手が無い");
}

/// 評価関数: 同じ物が写った組と、たまたま同じ幅にある別物の組を見分けられる（0.5 = 見分けられない・1 = 完全）
#[test]
fn true_pairs_score_higher_than_chance_pairs() {
    for (turned, least) in [(true, 0.95), (false, 0.96)] {
        let (mut same, mut other) = (vec![], vec![]);
        for l in (1..=6).map(|seed| lot(30, turned, 0.1, seed)) {
            let (a, b) = (shots(&l.front), shots(&l.back));
            for (i, k) in (0..30).flat_map(|i| [0, 5, 11, 17].map(|k| (i, k))).filter(|&(i, k)| k > 0 || l.same[i]) {
                let (Some(a), Some(b)) = (a[i], b[(i + k) % 30]) else { continue };
                if k == 0 { &mut same } else { &mut other }.push(compare(a, b, turned).total);
            }
        }
        let s = auc(&same, &other);
        assert!(s >= least, "見分け {s:.3}（{}）", if turned { "転写" } else { "ピッチ" });
    }
}

/// 見本の大きさが、現場で聞いた分布に合っている（0.4 mm² 以上・0.5〜1.2 mm² が主）
#[test]
fn the_samples_have_the_sizes_seen_on_the_line() {
    let mut rnd = Lcg(3);
    let mut a: Vec<f64> = (0..300).map(|_| Spec::new(&mut rnd).area()).collect();
    a.sort_by(f64::total_cmp);
    assert!(a[0] > 0.38, "検出の限界より小さい物は無い: {}", a[0]);
    let main = a.iter().filter(|v| (0.5..=1.2).contains(*v)).count();
    assert!(main > 150, "主な大きさが半分より多い: {main}/300");
}
