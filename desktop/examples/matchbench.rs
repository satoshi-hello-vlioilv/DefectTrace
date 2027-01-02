//! 画像の一致率（src/likeness）の当たり具合と速さを測る（評価関数。比べ方・重みを変える前と後で同じ物差しで比べる）。
//!
//!     cargo run --release --example matchbench [種の数=6]
//!     cargo run --release --example matchbench -- --real <設定の作業場所> <ロットのフォルダ> [まとまり=img]
//!         実データで: 転写候補の組と、幅位置をわざとずらした組（同じ汚れのはずが無い組）の一致率の分かれ方を見る（読むだけ）
//!
//!     cargo run --release --example matchbench -- --sheet <出力.jpg>
//!         見本の欠陥を種類ごとに 1 行ずつ並べた絵（左から 2 枚ずつ、元の欠陥と、それが写った物）と、面積の分かれ方
//!
//! 見分け: 同じ物の組の点が、別物の組の点より高い割合（1 = 完全に分かれる・0.5 = 見分けられない）。
use dt_core::likeness::{bench::*, chain, compare, Match};
use std::time::Instant;

const N: usize = 60;
/// 1 画素の大きさ（mm）の試し: 細かい・中ほど・粗い
const FINE: [f64; 3] = [0.05, 0.1, 0.15];

fn quant(v: &[f64], p: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(((v.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(f64::NAN)
}

/// 画面の言い方の境（ui の views/alike.rs の MID・NEAR と同じ値）で、どれだけ通るか
fn bands(same: &[f64], other: &[f64]) {
    let over = |v: &[f64], t: f64| v.iter().filter(|x| **x >= t).count() as f64 / v.len().max(1) as f64 * 100.0;
    for (t, w) in [(0.8, "よく似ている（80% 以上）"), (0.65, "一覧に残す（65% 以上）")] {
        println!("  {w}: 同じ物の {:.0}%・別物の {:.1}%", over(same, t), over(other, t));
    }
}

/// 見分けと、別物の 5% を通す線を引いたときに言えた割合
fn line(name: &str, same: &[f64], other: &[f64]) {
    let t = quant(other, 0.95);
    let pc = |v: &[f64]| [0.1, 0.5, 0.9].map(|p| format!("{:.0}", quant(v, p) * 100.0)).join("・");
    println!(
        "  {name:<8} 見分け {:.3}  同じ物 {}%  別物 {}%（10・50・90 番目 %）  空振り 5% の線 {:.0}% で言えた {:.0}%",
        auc(same, other),
        pc(same),
        pc(other),
        t * 100.0,
        same.iter().filter(|v| **v > t).count() as f64 / same.len().max(1) as f64 * 100.0
    );
}

fn pairs(turned: bool, hard: bool, fine: f64, seeds: u64) {
    println!(
        "== {}{}（1 画素 {fine} mm）",
        if turned { "転写（表と裏）" } else { "ピッチ（同じ面）" },
        if hard { "・別物も同じ種類" } else { "" }
    );
    type Found = (Vec<(usize, Match)>, Vec<Match>, usize, usize);
    let one = |s: u64| -> Found {
        let (mut same, mut other, mut blind, mut top) = (vec![], vec![], 0, 0);
        let l = lot(N, turned, fine, s);
        let (front, back) = (shots(&l.front), shots(&l.back));
        for i in 0..N {
            let Some(a) = front[i].filter(|_| l.same[i]) else { continue };
            let cmp = |j: usize| -> Option<Match> { Some(compare(a, back[j]?, turned)) };
            let Some(me) = cmp(i) else {
                blind += 1;
                continue;
            };
            let rest = (1..N).map(|k| (i + k * 7) % N).filter(|&j| j != i && (!hard || l.kinds[j] == l.kinds[i]));
            let rest: Vec<Match> = rest.filter_map(cmp).take(9).collect();
            top += rest.iter().all(|m| m.total < me.total) as usize;
            same.push((l.kinds[i], me));
            other.extend(rest);
        }
        (same, other, blind, top)
    };
    let found: Vec<Found> = std::thread::scope(|sc| {
        let t: Vec<_> = (1..=seeds).map(|s| sc.spawn(move || one(s))).collect();
        t.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let (mut same, mut other, mut blind, mut top) = (vec![], vec![], 0, 0);
    for (s, o, b, t) in found {
        same.extend(s);
        other.extend(o);
        (blind, top) = (blind + b, top + t);
    }
    type Pick = fn(&Match) -> f64;
    for (n, f) in [("一致率", (|m| m.total) as Pick), ("形", |m| m.shape), ("大きさ", |m| m.size), ("濃さ", |m| m.dark)] {
        line(n, &same.iter().map(|x| f(&x.1)).collect::<Vec<_>>(), &other.iter().map(f).collect::<Vec<_>>());
    }
    let o: Vec<f64> = other.iter().map(|m| m.total).collect();
    bands(&same.iter().map(|x| x.1.total).collect::<Vec<_>>(), &o);
    let by = |k: usize| same.iter().filter(|x| x.0 == k).map(|x| x.1.total).collect::<Vec<_>>();
    println!(
        "  種類ごと: {}",
        (0..KINDS.len())
            .filter(|&k| !by(k).is_empty())
            .map(|k| format!("{} {:.2}（{}）", KINDS[k], auc(&by(k), &o), by(k).len()))
            .collect::<Vec<_>>()
            .join("・")
    );
    println!("  10 件の候補の中で本物が 1 番: {:.0}%・比べられない {blind} 件", top as f64 / same.len() as f64 * 100.0);
}

fn chains(fine: f64, seeds: u64) {
    println!("== ピッチの列（5 個・1 画素 {fine} mm）");
    let mut rnd = Lcg(5);
    let (mut same, mut mixed, mut good, mut odd) = (vec![], vec![], vec![], vec![]);
    for _ in 0..seeds * 25 {
        let rate = |v: &[Photo]| chain(&shots(v));
        let mean = |v: &[Option<f64>]| v.iter().flatten().sum::<f64>() / v.iter().flatten().count().max(1) as f64;
        same.push(mean(&rate(&roll(5, 0, fine, &mut rnd))));
        mixed.push(mean(&rate(&roll(5, 4, fine, &mut rnd))));
        let one = rate(&roll(5, 1, fine, &mut rnd));
        good.extend(one[..4].iter().flatten());
        odd.extend(one[4]);
    }
    line("列", &same, &mixed);
    line("混じった 1 つ", &good, &odd);
}

/// 大きな汚れ（画像に収まらず、切れ方が 1 枚ごとに違う）
fn big(n: usize) {
    println!("== 大きな汚れ（端で切れた画像どうし）");
    let mut rnd = Lcg(77);
    let (pa, pb) = ((0.1, 0.12), (0.12, 0.1));
    let mut seen = |s: &Spec, px, flip| dt_core::likeness::look(&s.draw(px, flip, false, &mut rnd).0);
    let mut r = Lcg(78);
    let v: Vec<_> = (0..n)
        .map(|_| {
            let s = Spec::of(5, &mut r);
            (seen(&s, pa, 0), seen(&s.copy(0.45, &mut r), pb, 1), seen(&Spec::new(&mut r), pb, 1))
        })
        .collect();
    let (mut same, mut other, mut plain) = (vec![], vec![], vec![]);
    for i in 0..n {
        let Some(a) = &v[i].0 else { continue };
        let rate = |b: &Option<dt_core::likeness::Look>| Some(compare((a, pa), (b.as_ref()?, pb), true).total);
        same.extend(rate(&v[i].1));
        other.extend((1..6).filter_map(|k| rate(&v[(i + k) % n].1)));
        plain.extend((0..5).filter_map(|k| rate(&v[(i + k) % n].2)));
    }
    line("別の大汚れ", &same, &other);
    line("ふつうの物", &same, &plain);
    println!("  比べられない {} 組 / {n}", n - same.len());
}

fn speed() {
    let mut rnd = Lcg(9);
    let pics: Vec<_> = (0..200).map(|_| Spec::new(&mut rnd).draw((0.1, 0.12), 0, false, &mut rnd).0).collect();
    let t = Instant::now();
    let looks: Vec<_> = pics.iter().filter_map(dt_core::likeness::look).collect();
    let one = t.elapsed().as_secs_f64() / pics.len() as f64;
    let (t, mut s) = (Instant::now(), 0.0);
    for i in 0..50_000 {
        s += compare((&looks[i % looks.len()], (0.1, 0.12)), (&looks[i * 7 % looks.len()], (0.1, 0.12)), true).total;
    }
    println!(
        "== 速さ: 控え 1 枚 {:.2} ms（約 120×110 px）・転写候補 50,000 組を比べる {:.0} ms（{s:.0}）",
        one * 1e3,
        t.elapsed().as_secs_f64() * 1e3
    );
}

fn real(home: &str, lot: &str, g: &str) {
    use dt_core::{app::App, config::Config};
    use serde_json::{json, Value};
    let app = App::new(Config::from_value(json!({}), std::path::Path::new(home)), None);
    let get = |mirror: &str| -> Value {
        let q = format!("lot={}&g={g}&tol=5&mirror={mirror}", dt_core::app::quote(lot));
        app.handle("GET", "/api/pairs", &q, &[]).and_then(|r| serde_json::from_slice(&r.body).ok()).unwrap_or_default()
    };
    let rate = |p: Vec<Value>| -> Vec<f64> {
        let b = json!({"lot": lot, "g": g, "pairs": p});
        let r = app.handle("POST", "/api/likeness", "", b.to_string().as_bytes());
        let v: Value = r.and_then(|r| serde_json::from_slice(&r.body).ok()).unwrap_or_default();
        v["pairs"].as_array().into_iter().flatten().filter_map(|x| x[0].as_f64()).map(|x| x / 100.0).collect()
    };
    for m in ["0", "1"] {
        let v = get(m);
        let p: Vec<Value> = v["pairs"].as_array().cloned().unwrap_or_default();
        // 裏の相手を組の並びで半分ずらす（幅位置の違う、同じ汚れのはずが無い組）
        let far: Vec<Value> = (0..p.len()).map(|i| json!([p[i][0], p[(i + p.len() / 2) % p.len()][1]])).collect();
        let (a, b) = (rate(p.iter().map(|x| json!([x[0], x[1]])).collect()), rate(far));
        println!("== 裏面の幅方向を反転 {}: 候補 {} 組（比べられた {}）", if m == "1" { "する" } else { "しない" }, p.len(), a.len());
        if !a.is_empty() && !b.is_empty() {
            line("候補", &a, &b);
        }
    }
    println!("候補の中にはたまたま同じ幅にある別物も多いので、0.5 を少しでも超えれば、本物の組が混じっている手がかりになる");
}

/// 見本の絵（種類ごとに 6 組。1 枚を SIDE 角の枠の中央に置く）と、面積の分かれ方
fn sheet(to: &str) {
    use dt_core::thumb::{jpeg, Raster};
    const SIDE: usize = 156;
    let (w, h) = (SIDE * 12, SIDE * KINDS.len());
    let mut out = Raster { w, h, ch: 1, px: vec![255; w * h] };
    let mut rnd = Lcg(11);
    for (row, name) in KINDS.iter().enumerate() {
        for k in 0..6 {
            let s = Spec::of(row, &mut rnd);
            for (j, s) in [&s, &s.copy(0.5, &mut rnd)].into_iter().enumerate() {
                let r = s.draw((0.1, 0.1), 0, false, &mut rnd).0;
                let (x0, y0) = ((k * 2 + j) * SIDE + (SIDE - r.w) / 2, row * SIDE + (SIDE - r.h) / 2);
                for y in 0..r.h {
                    out.px[(y0 + y) * w + x0..][..r.w].copy_from_slice(&r.px[y * r.w..][..r.w]);
                }
            }
        }
        let a: Vec<f64> = (0..300).map(|_| Spec::of(row, &mut rnd).area()).collect();
        println!("  {name}: 面積 {:.2}・{:.2}・{:.2} mm²（10・50・90 番目 %）", quant(&a, 0.1), quant(&a, 0.5), quant(&a, 0.9));
    }
    let a: Vec<f64> = (0..1000).map(|_| Spec::new(&mut rnd).area()).collect();
    let n = a.iter().filter(|v| (0.5..=1.2).contains(*v)).count();
    println!("  全部: 0.4 mm² 以上 {}%・0.5〜1.2 mm² {}%", a.iter().filter(|v| **v >= 0.395).count() / 10, n / 10);
    std::fs::write(to, jpeg(&out).expect("絵にできる")).expect("書ける");
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().is_some_and(|x| x == "--real") && a.len() >= 3 {
        return real(&a[1], &a[2], a.get(3).map_or("img", String::as_str));
    }
    if let [x, to, ..] = &a[..] {
        if x == "--sheet" {
            return sheet(to);
        }
    }
    let seeds = a.first().and_then(|s| s.parse().ok()).unwrap_or(6);
    for (turned, hard) in [(true, false), (true, true), (false, false), (false, true)] {
        pairs(turned, hard, FINE[1], seeds);
    }
    chains(FINE[1], seeds);
    // 1 画素が何 mm かは分かっていないので、細かい・粗いときも見る
    for fine in [FINE[0], FINE[2]] {
        pairs(true, false, fine, seeds);
        pairs(false, false, fine, seeds);
    }
    big(200);
    speed();
}
