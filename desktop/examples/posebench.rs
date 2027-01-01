//! 幅位置の換算（src/pose.rs・src/posmap.rs）の効き目を測る: 設備のロールに付いた傷が、作業順に並べたときに 1 本の筋として見えるか。
//!
//!     cargo run --release --example posebench [回の数=300] [ロットの数=40]
//!
//! 作り物のロットが、ばらばらの順路（設備マスタの設備・途中の焼鈍・両端の切り落とし・板幅の違い）を通る。選んだ設備で作業した順の 12 本に、
//! その設備で同じ所（中央から同じ位置・同じ上下の面）に付く傷を植え、次の 3 つの持ち方で、植えた筋を拾えた割合と、ほかの所を筋と言った数を比べる:
//!   端から   … 検査したときの OS の端から（版 5.15 まで）
//!   中央から … 検査したときの板の中央から
//!   設備で   … 選んだ設備にかけたときの向きに直した、板の中央から
//! 植える向きも pose::between で決める（決まりそのものの正しさは、立体で追う tests/lotscope_calc.rs が確かめる）。
use dt_core::masters::Masters;
use dt_core::pose::{between, lines, Line, Pose};
use dt_core::posmap::{bin, grid, streaks, Kind, Lot, Pick};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;

struct Rnd(u64);
impl Rnd {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn of<'a, T: ?Sized>(&mut self, v: &[&'a T]) -> &'a T {
        v[(self.f() * v.len() as f64) as usize]
    }
}

const KEY: &str = "L-2";
const HITS: usize = 12;

/// 検査したときの中央からの位置 c・面と、検査幅 → 端からの数え方（中央からの升目に見せるため、いちばん広い幅の半分を引く）
fn from_edge(c: f64, width: f64, wide: f64) -> f64 {
    c + width / 2.0 - wide / 2.0
}

fn main() {
    let a: Vec<usize> = std::env::args().skip(1).filter_map(|x| x.parse().ok()).collect();
    let (rounds, n) = (a.first().copied().unwrap_or(300), a.get(1).copied().unwrap_or(40));
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../program/config/masters");
    let m = Masters::load_from(dir.to_str().unwrap(), &[], None);
    let all = lines(["HOT", "L-1", "L-2", "L-3", "CAL", "ANF", "TLV", "LS3", "LS4", "NS1"], &m, &json!({}));
    let mut got = [(0usize, 0usize); 3];
    let mut kinds: BTreeMap<Pose2, usize> = BTreeMap::new();
    for round in 0..rounds {
        let mut r = Rnd(0x9E37_79B9_7F4A_7C15u64.wrapping_mul(round as u64 + 1) | 1);
        for _ in 0..8 {
            r.f();
        }
        // 傷の位置: 選んだ設備での、中央から・上の面か
        let (x, top) = ((r.f() - 0.5) * 900.0, r.f() < 0.5);
        let from = (r.f() * (n - HITS) as f64) as usize;
        let mut forms: [Vec<Option<Lot>>; 3] = Default::default();
        for i in 0..n {
            let route = [
                Some("HOT"),
                Some(r.of(&["L-1", "L-3"])),
                Some(KEY),
                [None, Some("CAL"), Some("ANF"), Some("L-3")][(r.f() * 4.0) as usize],
                [None, Some("TLV")][(r.f() * 2.0) as usize],
                Some(r.of(&["LS3", "LS4", "NS1"])),
            ];
            let ops: Vec<(&str, Option<&Line>)> = route.into_iter().flatten().map(|e| (e, all.get(e))).collect();
            let key = ops.iter().position(|o| o.0 == KEY).unwrap();
            let p = between(&ops, key, ops.len() - 1).expect("設備マスタの設備だけの順路");
            *kinds.entry(Pose2(p.turned, p.flipped)).or_default() += 1;
            // 圧延の幅と、両端の切り落とし（片側 5〜40 mm）
            let width = 1000.0 + (r.f() * 6.0).floor() * 100.0 - 2.0 * (5.0 + r.f() * 35.0);
            let mut spots: Vec<(i64, f64)> = (0..30).map(|_| ((r.f() < 0.5) as i64, (r.f() - 0.5) * width)).collect();
            if (from..from + HITS).contains(&i) {
                for _ in 0..4 + (r.f() * 5.0) as usize {
                    let c = x + (r.f() - 0.5) * 6.0;
                    spots.push(((top == p.flipped) as i64, if p.turned { -c } else { c }));
                }
            }
            let lot = |f: &dyn Fn(f64) -> f64| {
                let cells = spots.iter().map(|&(s, c)| (s, 0, bin(f(c), 0.0), 1)).collect();
                Lot { width: Some(1500.0), kinds: vec![Kind::default()], cells }
            };
            forms[0].push(Some(lot(&|c| from_edge(c, width, 1500.0))));
            forms[1].push(Some(lot(&|c| c)));
            forms[2].push(Some(lot(&|c| c).at(p)));
        }
        for (k, lots) in forms.iter().enumerate() {
            let (mut hit, mut other) = (false, 0);
            for side in [0, 1] {
                for s in streaks(&grid(lots, &Pick { side: Some(side), ..Default::default() }, 20.0)) {
                    // 植えた 12 本のうち 10 本以上が、1 本の筋に入っているか
                    let mine = k == 2 && side == (!top) as i64 && s.x0 - 20.0 <= x && x <= s.x1 + 20.0;
                    let whole = s.lots >= HITS - 2 && s.from + 2 >= from && s.to <= from + HITS + 1;
                    if whole && (k != 2 || mine) {
                        hit = true;
                    } else if k != 2 || !mine {
                        other += 1;
                    }
                }
            }
            got[k].0 += hit as usize;
            got[k].1 += other;
        }
    }
    println!("{rounds} 回 × {n} ロット。{KEY} で作業した順の {HITS} 本に、同じ所の傷を植えた");
    println!("  検査までの向きの変わり方: {}", kinds.iter().map(|(k, n)| format!("{} {n}", k.name())).collect::<Vec<_>>().join("・"));
    for (name, (hit, other)) in ["端から", "中央から", "設備で"].iter().zip(got) {
        println!("  {name:<5} 1 本の筋に見えた {:>5.1}%（{hit}/{rounds}）・途切れた筋など {other} 本", hit as f64 * 100.0 / rounds as f64);
    }
    // 画面が位置を数え直す 1 度分: 向きを直し、2 つの面を、直す前と後で数えて筋を拾う（読んだ分だけ繰り返すので、軽くなければならない）
    for n in [200usize, 2000, 10000] {
        let mut r = Rnd(7);
        let cells = |r: &mut Rnd| (0..120).map(|_| ((r.f() < 0.5) as i64, 0, (r.f() * 160.0) as i64 - 80, 1)).collect();
        let lots: Vec<Option<Lot>> =
            (0..n).map(|_| Some(Lot { width: Some(1600.0), kinds: vec![Kind::default()], cells: cells(&mut r) })).collect();
        let t = std::time::Instant::now();
        let now: Vec<Option<Lot>> = lots.iter().flatten().map(|l| Some(l.at(Pose { turned: true, flipped: true }))).collect();
        let found: usize = [&lots, &now]
            .iter()
            .flat_map(|v| [0, 1].map(|s| streaks(&grid(v, &Pick { side: Some(s), ..Default::default() }, 20.0)).len()))
            .sum();
        println!("  数え直し {n:>5} ロット {:>7.1} ms（筋 {found}）", t.elapsed().as_secs_f64() * 1000.0);
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Pose2(bool, bool);
impl Pose2 {
    fn name(&self) -> &'static str {
        match (self.0, self.1) {
            (false, false) => "同じ",
            (true, false) => "OS/DS だけ逆",
            (false, true) => "上下だけ逆",
            (true, true) => "両方逆",
        }
    }
}
