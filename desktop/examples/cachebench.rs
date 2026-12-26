//! 作業場所の片付けの案を、同じ使い方の流れで測り比べる（評価関数）。本物の片付け（dt_core::housekeep）を、
//! 作業場所を真似たフォルダ（ファイルは中身の無い大きさだけの物）に当てる。
//!
//!     cargo run --release --example cachebench -- [--days 120] [--seed 7] [--files 60000]
//!
//! 使い方の流れ（乱数は seed で決まる。どの案にも同じ流れを当てる）:
//!   平日 8 時に窓を開き 17 時に閉じる。1 日に新しいロットを 4〜9 個開く（1 ロットの縮小画像は 40〜260MB）。
//!   前の 14 日のロットを 1〜3 個開き直す。いつも見比べる基準のロット（3 つ）を 2 日に 1 度開く。
//! 測る物:
//!   peak_gb    作業場所がいちばん大きくなった量
//!   end_gb     最後の日の量
//!   p95_gb     毎時の量の 95%
//!   regen      開き直したのに消えていて、縮小画像を作り直した回数（作り直した量 GB）
//!   recent_hit 14 日以内に使ったロットを消してしまい、作り直した回数（使っている物を消す誤り）
//!   sweep_ms   1 回の片付けの時間（ファイル数 files の本物の木で測る）
use dt_core::housekeep::{self, Policy};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const MB: u64 = 1 << 20;
const GB: f64 = (1u64 << 30) as f64;
const HOUR: u64 = 3600;
const DAY: u64 = 86_400;

/// 線形合同の乱数（道具の中だけ。同じ seed で同じ流れ）
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

/// いつ片付けるか
#[derive(Clone, Copy)]
struct When {
    on_open: bool,
    /// 開いたときの片付けの間（秒）。0 は毎回
    open_gap: u64,
    startup: bool,
    hourly: bool,
}

struct Variant {
    key: &'static str,
    what: &'static str,
    policy: Policy,
    /// 開くたびに使った印を書く（false は今の作り: 作ったときの時刻のまま）
    touch: bool,
    when: When,
    /// 縮小画像の量の倍率（小さく作る案）
    size: f64,
    /// 閉じたら全部消す（溜めない案）
    wipe_on_close: bool,
}

#[derive(Default)]
struct Out {
    peak: u64,
    end: u64,
    hourly: Vec<u64>,
    regen: usize,
    regen_bytes: u64,
    recent_hit: usize,
    sweeps: usize,
}

/// 1 日の開く物（時刻・ロット名）
fn day_plan(rng: &mut Rng, day: u64, made: &[(String, u64)], t0: u64) -> Vec<(u64, String)> {
    let mut out = vec![];
    let start = t0 + day * DAY + 8 * HOUR;
    for k in 0..rng.range(4, 9) {
        out.push((start + rng.range(0, 8 * HOUR), format!("d{day:03}_{k}")));
    }
    let recent: Vec<&String> = made.iter().filter(|(_, d)| *d + 14 >= day && *d < day).map(|(n, _)| n).collect();
    if !recent.is_empty() {
        for _ in 0..rng.range(1, 3) {
            let n = recent[(rng.next() as usize) % recent.len()].clone();
            out.push((start + rng.range(0, 8 * HOUR), n));
        }
    }
    if day.is_multiple_of(2) {
        out.push((start + rng.range(0, HOUR), format!("base_{}", rng.range(0, 2))));
    }
    out.sort();
    out
}

fn lot_size(name: &str, seed: u64) -> u64 {
    let mut r = Rng(seed ^ name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)));
    r.range(40, 260) * MB
}

fn make_lot(root: &Path, name: &str, bytes: u64) {
    let d = root.join(name).join("g").join("cab");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::File::create(d.join("thumbs.bin")).unwrap().set_len(bytes).unwrap();
}

fn total(root: &Path) -> u64 {
    housekeep::scan(root).iter().map(|x| x.bytes).sum()
}

fn run(v: &Variant, days: u64, seed: u64, root: &Path) -> Out {
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(root).unwrap();
    let mut rng = Rng(seed);
    let mut out = Out::default();
    let t0 = 1_800_000_000 - (1_800_000_000 % DAY);
    let mut made: Vec<(String, u64)> = vec![];
    let mut last_used: HashMap<String, u64> = HashMap::new();
    let mut last_sweep = 0u64;
    let sweep = |now: u64, keep: &HashSet<String>, out: &mut Out| {
        let k = |p: &Path| keep.contains(&p.file_name().unwrap().to_string_lossy().to_string());
        housekeep::sweep(root, &v.policy, now, &k);
        out.sweeps += 1;
    };
    for day in 0..days {
        if day % 7 >= 5 {
            continue;
        }
        let opens = day_plan(&mut rng, day, &made, t0);
        let mut today: HashSet<String> = HashSet::new();
        let start = t0 + day * DAY + 8 * HOUR;
        if v.when.startup {
            sweep(start, &today, &mut out);
        }
        let mut next_hour = start + HOUR;
        for (now, name) in opens {
            while v.when.hourly && next_hour <= now {
                sweep(next_hour, &today, &mut out);
                out.hourly.push(total(root));
                next_hour += HOUR;
            }
            today.insert(name.clone());
            let dir = root.join(&name);
            let bytes = (lot_size(&name, seed) as f64 * v.size) as u64;
            if !dir.exists() {
                if let Some(&t) = last_used.get(&name) {
                    out.regen += 1;
                    out.regen_bytes += bytes;
                    if t + 14 * DAY >= now {
                        out.recent_hit += 1;
                    }
                } else {
                    made.push((name.clone(), day));
                }
                make_lot(root, &name, bytes);
                housekeep::touch(&dir, now);
            } else if v.touch {
                housekeep::touch(&dir, now);
            }
            last_used.insert(name.clone(), now);
            if v.when.on_open && (v.when.open_gap == 0 || now >= last_sweep + v.when.open_gap) {
                sweep(now, &today, &mut out);
                last_sweep = now;
            }
            out.peak = out.peak.max(total(root));
        }
        out.hourly.push(total(root));
        if v.wipe_on_close {
            let _ = std::fs::remove_dir_all(root);
            std::fs::create_dir_all(root).unwrap();
        }
    }
    out.end = total(root);
    let _ = std::fs::remove_dir_all(root);
    out
}

/// 本物に近い木（ロット 30・合わせて files 個の小さなファイル）で、片付け 1 回（数えて、消す物が無い）の時間
fn sweep_ms(root: &Path, files: usize) -> (f64, f64) {
    let _ = std::fs::remove_dir_all(root);
    let per = files / 30;
    for l in 0..30 {
        housekeep::touch(&root.join(format!("lot{l}")), housekeep::now_secs()); // 印のあるフォルダだけを数える（housekeep::scan）
        for c in 0..(per / 100).max(1) {
            let d = root.join(format!("lot{l}")).join("g").join(format!("cab{c}"));
            std::fs::create_dir_all(&d).unwrap();
            for i in 0..100 {
                std::fs::write(d.join(format!("{i}.r.jpg")), b"x").unwrap();
            }
        }
    }
    let p = Policy { max_bytes: 0, max_days: 0, max_lots: 0, low_water: 0.8, protect_reused: false };
    let mut ts = vec![];
    for _ in 0..5 {
        let t = Instant::now();
        housekeep::sweep(root, &p, housekeep::now_secs(), &|_| false);
        ts.push(t.elapsed().as_secs_f64() * 1000.);
    }
    let _ = std::fs::remove_dir_all(root);
    ts.sort_by(f64::total_cmp);
    (ts[0], ts[ts.len() / 2])
}

fn arg(name: &str, d: u64) -> u64 {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(d)
}

fn main() {
    let (days, seed, files) = (arg("--days", 120), arg("--seed", 7), arg("--files", 60000) as usize);
    let only: Option<String> = std::env::args().skip_while(|a| a != "--variant").nth(1);
    let pol = |gb: u64, days: u64, lots: usize| Policy {
        max_bytes: gb << 30,
        max_days: days,
        max_lots: lots,
        low_water: 0.8,
        protect_reused: false,
    };
    let open = When { on_open: true, open_gap: 0, startup: false, hourly: false };
    let all = When { on_open: true, open_gap: 600, startup: true, hourly: true };
    let variants = vec![
        Variant {
            key: "now",
            what: "今: 新しい 30 ロットを残す（作った時刻で並べる・開いたときだけ）",
            policy: pol(0, 0, 30),
            touch: false,
            when: open,
            size: 1.0,
            wipe_on_close: false,
        },
        Variant {
            key: "A",
            what: "量だけ: 2GB を超えたら古く使った物から（印・開いたとき）",
            policy: pol(2, 0, 0),
            touch: true,
            when: open,
            size: 1.0,
            wipe_on_close: false,
        },
        Variant {
            key: "B",
            what: "日数だけ: 14 日使っていない物（印・起動のとき）",
            policy: pol(0, 14, 0),
            touch: true,
            when: When { on_open: false, open_gap: 0, startup: true, hourly: false },
            size: 1.0,
            wipe_on_close: false,
        },
        Variant {
            key: "C",
            what: "量 2GB＋30 日＋30 ロット＋印・起動・開く（10 分空ける）・毎時",
            policy: pol(2, 30, 30),
            touch: true,
            when: all,
            size: 1.0,
            wipe_on_close: false,
        },
        Variant {
            key: "D",
            what: "C と同じ決まりで、縮小画像を小さく作る（量 0.6 倍）",
            policy: pol(2, 30, 30),
            touch: true,
            when: all,
            size: 0.6,
            wipe_on_close: false,
        },
        Variant {
            key: "E",
            what: "溜めない: 窓を閉じたら全部消す",
            policy: pol(0, 0, 0),
            touch: true,
            when: open,
            size: 1.0,
            wipe_on_close: true,
        },
        Variant {
            key: "G",
            what: "C に足して、2 度以上開いたロットを後回し（1 度だけの物から消す）",
            policy: Policy { protect_reused: true, ..pol(2, 30, 30) },
            touch: true,
            when: all,
            size: 1.0,
            wipe_on_close: false,
        },
        Variant {
            key: "H",
            what: "G で、上限 3GB・数の上限なし（使い回しを多く残す）",
            policy: Policy { protect_reused: true, ..pol(3, 30, 0) },
            touch: true,
            when: all,
            size: 1.0,
            wipe_on_close: false,
        },
        Variant {
            key: "F",
            what: "今の数 30 だけ、ただし印で並べる（並べ方の誤りだけ直す）",
            policy: pol(0, 0, 30),
            touch: true,
            when: open,
            size: 1.0,
            wipe_on_close: false,
        },
    ];
    let root = std::env::temp_dir().join(format!("dt-cachebench-{}", std::process::id()));
    println!("{days} 日（平日だけ使う）・seed {seed}");
    println!("{:<4} {:>7} {:>7} {:>7} {:>13} {:>10} {:>7}  案", "案", "peak_gb", "end_gb", "p95_gb", "regen(GB)", "recent_hit", "sweeps");
    for v in variants.iter().filter(|v| only.as_deref().is_none_or(|o| o.split(',').any(|k| k == v.key))) {
        let mut o = run(v, days, seed, &root);
        o.hourly.sort();
        let p95 = o.hourly.get(o.hourly.len() * 95 / 100).copied().unwrap_or(0);
        println!(
            "{:<4} {:>7.2} {:>7.2} {:>7.2} {:>6} ({:>4.1}) {:>10} {:>7}  {}",
            v.key,
            o.peak as f64 / GB,
            o.end as f64 / GB,
            p95 as f64 / GB,
            o.regen,
            o.regen_bytes as f64 / GB,
            o.recent_hit,
            o.sweeps,
            v.what
        );
    }
    let (best, mid) = sweep_ms(&root, files);
    println!("片付け 1 回（ロット 30・ファイル {files}）: 最速 {best:.0}ms・中央 {mid:.0}ms");
    let _: PathBuf = root;
}
