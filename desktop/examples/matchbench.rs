//! 画像の一致率（src/likeness）の当たり具合と速さを測る（評価関数。比べ方・重みを変える前と後で同じ物差しで比べる）。
//!
//!     cargo run --release --example matchbench [種の数=6]
//!     cargo run --release --example matchbench -- --real <設定の作業場所> <ロットのフォルダ> [まとまり=img]
//!         実データで: 転写候補の組と、幅位置をわざとずらした組（同じ汚れのはずが無い組）の一致率の分かれ方を見る（読むだけ）
//!
//!     cargo run --release --example matchbench -- --sheet <出力.jpg>
//!         見本の欠陥を種類ごとに 1 行ずつ並べた絵（左から 2 枚ずつ、元の欠陥と、それが写った物）と、面積の分かれ方
//!
//!     cargo run --release --example matchbench -- --burst
//!         連写（1 つの大きな欠陥が、中心をずらして何枚にも写る）を 1 つにまとめる判定だけを測る（欠陥の大きさごとに、別の欠陥をまとめてしまう割合も）
//!
//!     cargo run --release --example matchbench -- --lot
//!         連写の混じったロット（正解つき）で、転写候補・ピッチ候補を、連写を 1 件にまとめる前と後で比べる
//!
//! 見分け: 同じ物の組の点が、別物の組の点より高い割合（1 = 完全に分かれる・0.5 = 見分けられない）。
use dt_core::likeness::{bench::*, chain, compare, Match, Shot};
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
            let Some(a) = front[i].as_ref().filter(|_| l.same[i]) else { continue };
            let cmp = |j: usize| -> Option<Match> { Some(compare(a, back[j].as_ref()?, turned)) };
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
        let rate = |v: &[Photo]| chain(&shots(v).iter().map(Option::as_ref).collect::<Vec<_>>());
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
        let rate = |b: &Option<dt_core::likeness::Look>| Some(compare(&Shot::new(a, pa), &Shot::new(b.as_ref()?, pb), true).total);
        same.extend(rate(&v[i].1));
        other.extend((1..6).filter_map(|k| rate(&v[(i + k) % n].1)));
        plain.extend((0..5).filter_map(|k| rate(&v[(i + k) % n].2)));
    }
    line("別の大汚れ", &same, &other);
    line("ふつうの物", &same, &plain);
    println!("  比べられない {} 組 / {n}", n - same.len());
}

/// 連写（1 つの大きな欠陥が、中心をずらして何枚にも写る）を 1 つにまとめられるか・近くの別物をまとめてしまわないか
fn bursts(n: usize) {
    use dt_core::likeness::{burst as joint, scene};
    type Case = (&'static str, fn(&mut Lcg, (f64, f64)) -> Vec<Snap>);
    const CASES: [Case; 7] = [
        ("大きな汚れ 2〜5 枚", |r, px| burst(&Spec::of(5, r), 2 + (r.unit() * 4.0) as usize, px, 0, r)),
        ("付着油 2〜4 枚", |r, px| burst(&Spec::of(4, r), 2 + (r.unit() * 3.0) as usize, px, 0, r)),
        ("筋状の汚れ 2〜4 枚", |r, px| burst(&Spec::of(2, r), 2 + (r.unit() * 3.0) as usize, px, 0, r)),
        ("別物（3〜12 mm 先）", |r, px| beside(neighbors(false, (3.0, 12.0), r), px, r)),
        ("別物（12〜60 mm 先）", |r, px| beside(neighbors(false, (12.0, 60.0), r), px, r)),
        ("同じ傷（3〜12 mm 先）", |r, px| beside(neighbors(true, (3.0, 12.0), r), px, r)),
        ("同じ傷（12〜60 mm 先）", |r, px| beside(neighbors(true, (12.0, 60.0), r), px, r)),
    ];
    let one = |(name, make): Case, fine: f64| {
        let (px, mut rnd) = ((fine, fine * 1.2), Lcg(501));
        let (mut whole, mut left, mut all, mut blind, mut ms) = (0, 0, 0, 0, 0.0);
        for _ in 0..n {
            let mut snaps = make(&mut rnd, px);
            snaps.sort_by(|a, b| a.at.1.total_cmp(&b.at.1));
            let t = Instant::now();
            let seen: Vec<_> = snaps.iter().map(|s| scene(&s.image)).collect();
            let f: Vec<_> = snaps.iter().zip(&seen).map(|(s, v)| joint::Frame { spot: s.spot(), seen: v.as_ref(), per: px }).collect();
            let g = joint::groups(&f, &Default::default());
            ms += t.elapsed().as_secs_f64() * 1e3;
            let rest = f.len() - g.iter().map(|v| v.len() - 1).sum::<usize>();
            whole += (rest == 1) as usize;
            (left, all) = (left + rest, all + f.len());
            blind += seen.iter().filter(|s| !matches!(s, Some((Some(_), _)))).count();
        }
        format!(
            "  {name:<20} 1 つになった {:>3.0}%・{:.2} 枚 → {:.2} 件・見分けられない {blind} 枚・{:.1} ms",
            whole as f64 / n as f64 * 100.0,
            all as f64 / n as f64,
            left as f64 / n as f64,
            ms / n as f64
        )
    };
    for fine in FINE {
        println!("== 連写をまとめる（1 画素 {fine} mm）");
        let lines: Vec<String> = std::thread::scope(|sc| {
            let t: Vec<_> = CASES.iter().map(|&c| sc.spawn(move || one(c, fine))).collect();
            t.into_iter().map(|t| t.join().unwrap()).collect()
        });
        println!("{}", lines.join("\n"));
    }
}

/// 1 件にまとめる判定を、欠陥の大きさ（幅と長さの相乗平均 mm）ごとに: 写し直しをまとめた割合と、近くの別の欠陥をまとめてしまった割合
fn sizes(n: usize) {
    use dt_core::likeness::{burst as joint, scene};
    const EDGES: [f64; 5] = [1.0, 1.5, 2.5, 5.0, f64::MAX];
    type Case = (&'static str, fn(&mut Lcg, (f64, f64)) -> Vec<Snap>);
    fn again(r: &mut Lcg, px: (f64, f64)) -> Vec<Snap> {
        burst(&Spec::of((r.unit() * 6.0) as usize, r), 2, px, 0, r)
    }
    // 検出した位置が大きくゆれるとき（2 枚の差が、幅 2・丈 20 mm まで）
    fn shaky(r: &mut Lcg, px: (f64, f64)) -> Vec<Snap> {
        let mut v = again(r, px);
        v.iter_mut().for_each(|s| s.at = (s.at.0 + r.range(-0.5, 0.5), s.at.1 + r.range(-9.0, 9.0)));
        v
    }
    const CASES: [Case; 6] = [
        ("写し直し（2 枚）", again),
        ("写し直し（位置が大きくゆれる）", shaky),
        ("別物 1〜4 mm 先", |r, px| beside(neighbors(false, (1.0, 4.0), r), px, r)),
        ("同じ傷 1〜4 mm 先", |r, px| beside(neighbors(true, (1.0, 4.0), r), px, r)),
        ("別物 4〜30 mm 先", |r, px| beside(neighbors(false, (4.0, 30.0), r), px, r)),
        ("同じ傷 4〜30 mm 先", |r, px| beside(neighbors(true, (4.0, 30.0), r), px, r)),
    ];
    let one = |(name, make): Case, fine: f64| {
        let (px, mut rnd, mut hit) = ((fine, fine * 1.2), Lcg(77), [(0, 0); EDGES.len()]);
        for _ in 0..n {
            let mut snaps = make(&mut rnd, px);
            snaps.sort_by(|a, b| a.at.1.total_cmp(&b.at.1));
            let seen: Vec<_> = snaps.iter().map(|s| scene(&s.image)).collect();
            let f: Vec<_> = snaps.iter().zip(&seen).map(|(s, v)| joint::Frame { spot: s.spot(), seen: v.as_ref(), per: px }).collect();
            let big = snaps.iter().map(|s| (s.size.0 * s.size.1).sqrt()).fold(f64::MAX, f64::min);
            let h = &mut hit[EDGES.iter().position(|e| big < *e).unwrap_or(0)];
            *h = (h.0 + !joint::groups(&f, &Default::default()).is_empty() as usize, h.1 + 1);
        }
        let cell = |(k, n): (usize, usize)| if n < 20 { "—".into() } else { format!("{:.1}%（{n}）", k as f64 / n as f64 * 100.0) };
        format!("| {name} | {} |", hit.map(cell).join(" | "))
    };
    for fine in FINE {
        println!("== 欠陥の大きさごとに、1 件にまとめた割合（1 画素 {fine} mm。かっこは試した数）");
        println!("| | 1 mm まで | 1.5 mm まで | 2.5 mm まで | 5 mm まで | それより大きい |\n|---|---|---|---|---|---|");
        let lines: Vec<String> = std::thread::scope(|sc| {
            let t: Vec<_> = CASES.iter().map(|&c| sc.spawn(move || one(c, fine))).collect();
            t.into_iter().map(|t| t.join().unwrap()).collect()
        });
        println!("{}", lines.join("\n"));
    }
}

/// 正解つきのロットで: 転写候補・ピッチ候補の数と当たり具合を、連写をまとめる前と後で比べる（画面と同じ問い合わせで）
fn lots(seed: u64) -> [[f64; 9]; 2] {
    use dt_core::{app::App, config::Config};
    use serde_json::{json, Value};
    use xtask::fixture::{make_spots, Spot};
    const LAG: f64 = 12.9;
    let mut rnd = Lcg(900 + seed);
    // (正体の番号, 見本)。正体が同じ物が、本物の転写・同じロールの傷
    let mut all: Vec<(usize, Spot)> = vec![];
    let mut put = |id: usize, s: &Spec, n: usize, front: bool, x: f64, y: f64, rnd: &mut Lcg| {
        let (px, flip) = if front { ((0.1, 0.12), 0) } else { ((0.12, 0.1), 1) };
        let v = if n > 1 {
            burst(s, n, px, flip, rnd)
        } else {
            let (image, size) = s.draw(px, flip, false, rnd);
            vec![Snap { at: (0.0, 0.0), image, size }]
        };
        for p in v {
            let px = (p.image.w, p.image.h, p.image.px);
            all.push((id, Spot { side: front as i64, x: x + p.at.0, y: y + p.at.1 / 1000.0, kind: 2, size: p.size, px }));
        }
    };
    let many = |rnd: &mut Lcg| {
        if rnd.unit() < 0.3 {
            (4 + (rnd.unit() < 0.6) as usize, 2 + (rnd.unit() * 4.0) as usize)
        } else {
            ((rnd.unit() * 4.0) as usize, 1)
        }
    };
    let mut id = 0;
    for k in 0..90 {
        // 3 つに 1 つは裏へ転写し、残りは表か裏だけ
        let ((kind, n), x, y) = (many(&mut rnd), rnd.range(300.0, 800.0), rnd.range(50.0, 2900.0));
        let (s, front) = (Spec::of(kind, &mut rnd), k % 3 == 0 || rnd.unit() < 0.5);
        put(id, &s, n, front, x, y, &mut rnd);
        if k % 3 == 0 {
            let (c, dx) = (s.copy(0.6, &mut rnd), rnd.range(-2.0, 2.0));
            let n = if n > 1 { 2 + (rnd.unit() * 4.0) as usize } else { 1 };
            put(id, &c, n, false, x + dx, y + LAG, &mut rnd);
        }
        id += 1;
    }
    for _ in 0..4 {
        // 同じロールの傷（6 個の列）。うち 1 本は、大きくて何枚にも写る
        let ((kind, n), x, y, pitch) = (many(&mut rnd), rnd.range(300.0, 800.0), rnd.range(50.0, 2900.0), rnd.range(0.8, 2.4));
        let s = Spec::of(kind, &mut rnd);
        for j in 0..6 {
            let (c, dx, dy) = (s.copy(0.8, &mut rnd), rnd.range(-1.0, 1.0), rnd.range(-0.008, 0.008));
            put(id, &c, n, true, x + dx, y + j as f64 * pitch + dy, &mut rnd);
        }
        id += 1;
    }
    let (ids, spots): (Vec<usize>, Vec<Spot>) = all.into_iter().unzip();
    let dir = std::env::temp_dir().join(format!("dt-lots-{}-{seed}", std::process::id()));
    let lot = make_spots(&dir, "2026_10_25_22_03_53", &spots).display().to_string();
    let app = App::new(Config::from_value(json!({}), &dir.join("home")), None);
    let ask = |m: &str, path: &str, q: &str, b: Value| -> Value {
        let b = if b.is_null() { vec![] } else { b.to_string().into_bytes() };
        app.handle(m, path, q, &b).and_then(|r| serde_json::from_slice(&r.body).ok()).unwrap_or_default()
    };
    let q = format!("lot={}&g=img", dt_core::app::quote(&lot));
    let t = Instant::now();
    ask("GET", "/api/bursts", &q, Value::Null);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    let out = ["0", "1"].map(|one| {
        let n = |v: &Value| v.as_u64().unwrap_or(0) as usize;
        let v = ask("GET", "/api/pairs", &format!("{q}&tol=5&one={one}"), Value::Null);
        let p: Vec<[usize; 2]> = v["pairs"].as_array().into_iter().flatten().map(|x| [n(&x[0]), n(&x[1])]).collect();
        let a = ask("POST", "/api/likeness", "", json!({"lot": lot, "g": "img", "pairs": p, "one": one == "1"}));
        let near: Vec<&[usize; 2]> =
            p.iter().enumerate().filter(|(i, _)| a["pairs"][*i][0].as_u64().unwrap_or(0) >= 80).map(|x| x.1).collect();
        let hit: std::collections::BTreeSet<usize> = near.iter().filter(|x| ids[x[0]] == ids[x[1]]).map(|x| ids[x[0]]).collect();
        let right = near.iter().filter(|x| ids[x[0]] == ids[x[1]]).count();
        let c = ask("GET", "/api/pitch", &format!("{q}&tol=5&ytol=0.03&n=3&pmin=0.1&skip=0&one={one}"), Value::Null);
        let chains: Vec<Vec<usize>> = c["chains"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| c["members"].as_array().into_iter().flatten().map(|m| ids[n(&m["i"])]).collect())
            .collect();
        let pure: Vec<usize> = chains.iter().filter(|c| c.iter().all(|i| *i == c[0] && *i >= 90)).map(|c| c[0]).collect();
        let found: std::collections::BTreeSet<usize> = pure.iter().copied().collect();
        [
            ids.len() as f64,
            p.len() as f64,
            near.len() as f64,
            right as f64,
            hit.len() as f64,
            chains.len() as f64,
            pure.len() as f64,
            found.len() as f64,
            ms,
        ]
    });
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn lot_table() {
    const SEEDS: u64 = 12;
    let all: Vec<_> = std::thread::scope(|sc| {
        let t: Vec<_> = (0..4u64).map(|k| sc.spawn(move || (0..SEEDS).filter(|s| s % 4 == k).map(lots).collect::<Vec<_>>())).collect();
        t.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let sum = |one: usize, k: usize| all.iter().map(|v| v[one][k]).sum::<f64>() / SEEDS as f64;
    println!(
        "== 連写の混じったロット（1 ロット {:.0} 枚・転写 30 組・同じロールの傷の列 4 本。{SEEDS} ロットの平均。組を調べる時間 {:.0} ms）",
        sum(0, 0),
        sum(0, 8)
    );
    for (one, name) in [(0, "まとめない"), (1, "まとめる")] {
        let v = |k| sum(one, k);
        println!(
            "  {name:<5} 転写候補 {:>4.0} 組・80% 以上 {:>4.0} 組（うち本物 {:>3.0}%）・見つけた転写 {:>4.1}/30 ｜ ピッチ候補 {:>5.1} 列（本物の列だけの物 {:>4.1}）・見つけた列 {:.1}/4",
            v(1), v(2), v(3) / v(2) * 100.0, v(4), v(5), v(6), v(7)
        );
    }
}

/// 密に出たロットで、連写の組を調べる速さ（画像を読むところから。n 枚を len m の中に）
fn dense(n: usize, len: f64) {
    use dt_core::{app::App, config::Config};
    use xtask::fixture::{make_spots, Spot};
    let mut rnd = Lcg(7);
    let spots: Vec<Spot> = (0..n)
        .map(|_| {
            let (image, size) = Spec::new(&mut rnd).draw((0.1, 0.12), 0, false, &mut rnd);
            Spot { side: 1, x: rnd.range(0.0, 1500.0), y: rnd.range(0.0, len), kind: 2, size, px: (image.w, image.h, image.px) }
        })
        .collect();
    let dir = std::env::temp_dir().join(format!("dt-dense-{}", std::process::id()));
    let lot = make_spots(&dir, "2026_10_25_22_03_53", &spots).display().to_string();
    let app = App::new(Config::from_value(serde_json::json!({}), &dir.join("home")), None);
    let q = format!("lot={}&g=img", dt_core::app::quote(&lot));
    app.handle("GET", "/api/imgmap", &q, &[]).expect("答えが返る");
    let t = Instant::now();
    app.handle("GET", "/api/bursts", &q, &[]).expect("答えが返る");
    println!("== 速さ: {n} 枚が {len} m に並ぶロットで、連写の組を調べる {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let _ = std::fs::remove_dir_all(&dir);
}

fn speed() {
    let mut rnd = Lcg(9);
    let pics: Vec<_> = (0..200).map(|_| Spec::new(&mut rnd).draw((0.1, 0.12), 0, false, &mut rnd).0).collect();
    let t = Instant::now();
    let looks: Vec<_> = pics.iter().filter_map(dt_core::likeness::look).collect();
    let one = t.elapsed().as_secs_f64() / pics.len() as f64;
    let (t, mut s) = (Instant::now(), 0.0);
    let seen: Vec<_> = looks.iter().map(|l| Shot::new(l, (0.1, 0.12))).collect();
    for i in 0..50_000 {
        s += compare(&seen[i % seen.len()], &seen[i * 7 % seen.len()], true).total;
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
    if a.first().is_some_and(|x| x == "--burst") {
        bursts(200);
        return sizes(600);
    }
    if a.first().is_some_and(|x| x == "--lot") {
        lot_table();
        return [(1000, 3000.0), (4000, 300.0)].into_iter().for_each(|(n, len)| dense(n, len));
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
    bursts(200);
    sizes(600);
    lot_table();
    speed();
}
