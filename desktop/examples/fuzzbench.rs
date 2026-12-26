//! 外から来るファイルの読み手に、壊したファイルを大量に読ませる道具（`cargo run --example fuzzbench [種類ごとの秒数〈既定 20〉]`）。
//! 検査計の共有・配布の置き場のファイルは、壊れていることも、細工されていることもある。どれを読んでも窓が落ちないことを数で確かめる。
//!
//! - 落ちた: 種類ごとに別のプロセスで読ませ、プロセスごと終わったか（メモリの取り過ぎ・スタックあふれ。guard では受け止められない）。0 であること
//! - 止まった: 途中の異常終了（panic。guard が受け止めるので窓は残る）の数
//! - 最長: 1 つを読むのに掛かった、いちばん長い時間
//!
//! メモリの取り過ぎを見つけるには、上限を付けて流す: `(ulimit -v 6000000; target/debug/examples/fuzzbench)`

use dt_core::{cab::Cab, dat, keep, thumb, xml};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

const KINDS: [&str; 5] = ["bmp", "cab", "dat", "xml", "json"];

/// 乱数（xorshift。同じ種から同じ並び）
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn files(d: &Path) -> Vec<PathBuf> {
    let list = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
    list.flat_map(|p| if p.is_dir() { files(&p) } else { vec![p] }).collect()
}

/// 壊す前の、正しいファイル（名前・中身）
fn seeds(kind: &str, tmp: &Path) -> Vec<(String, Vec<u8>)> {
    let bmp = xtask::fixture::bmp(16, 16, 1);
    let one = |b: Vec<u8>| vec![(String::new(), b)];
    match kind {
        "bmp" => one(bmp),
        "cab" => one(xtask::fixture::cab(&[("1.bmp".into(), bmp), ("1.xml".into(), b"<a><b>1</b></a>".to_vec())])),
        "xml" => one(xtask::fixture::defs_xml().into_bytes()),
        "json" => one(br#"{"schema":1,"app_id":"x","version":"3.9.0","list":[1,-2.5e3,"\u3042",null,true,{"a":[]}]}"#.to_vec()),
        _ => {
            let lots = xtask::fixture::golden_tree(tmp);
            let dats = lots.iter().flat_map(|l| files(l)).filter(|p| p.extension().is_some_and(|x| x == "dat"));
            dats.map(|p| {
                let mut b = std::fs::read(&p).unwrap();
                b.truncate(4000);
                (p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), b)
            })
            .collect()
        }
    }
}

fn read(kind: &str, name: &str, b: &[u8], defs: &dat::Defs) {
    match kind {
        "bmp" => drop(thumb::decode(b)),
        "cab" => drop(Cab::parse(b).and_then(|c| c.extract(b, &mut |_, _| Ok(())))),
        "xml" => drop((xml::parse_pairs(b, 100_000), dat::Defs::parse(b))),
        "json" => drop(keep::parse(b)),
        _ => drop(dat::parse_dat(b, defs, name, usize::MAX, None, chrono::Duration::hours(9))),
    }
}

/// 1 種類を secs 秒（子のプロセス）
fn one(kind: &str, secs: f64) {
    std::panic::set_hook(Box::new(|_| {}));
    let tmp = std::env::temp_dir().join(format!("dt-fuzz-{}", std::process::id()));
    let (seeds, mut r) = (seeds(kind, &tmp), Rng(0x1234_5678_9abc_def0));
    let _ = std::fs::remove_dir_all(&tmp);
    let defs = dat::Defs::parse(xtask::fixture::defs_xml().as_bytes()).unwrap();
    let (t0, mut n, mut worst, mut stops) = (Instant::now(), 0u64, 0f64, BTreeMap::<String, u64>::new());
    while t0.elapsed().as_secs_f64() < secs {
        let (name, mut b) = seeds[r.below(seeds.len())].clone();
        // 半分は頭だけを壊す（大きさ・数・位置が書いてある所）
        let part = if r.below(2) == 0 { b.len().min(80) } else { b.len() };
        for _ in 0..1 + r.below(6) {
            let i = r.below(part);
            b[i] = [0, 0xff, b[i] ^ (1 << r.below(8)), r.below(256) as u8][r.below(4)];
        }
        if r.below(10) == 0 {
            b.truncate(r.below(b.len()));
        }
        let t = Instant::now();
        if let Err(e) = std::panic::catch_unwind(|| read(kind, &name, &b, &defs)) {
            let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            *stops.entry(why.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect()).or_default() += 1;
        }
        worst = worst.max(t.elapsed().as_secs_f64());
        n += 1;
    }
    println!("{kind:5} 読んだ {n:7}・止まった {}・最長 {:.1} ms {stops:?}", stops.values().sum::<u64>(), worst * 1000.);
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if let [kind, secs] = a.as_slice() {
        return one(kind, secs.parse().unwrap_or(20.));
    }
    let secs = a.first().cloned().unwrap_or("20".into());
    let me = std::env::current_exe().unwrap();
    // 種類ごとに並べて流す
    let kids: Vec<_> = KINDS.iter().map(|k| (k, std::process::Command::new(&me).args([*k, &secs]).spawn().unwrap())).collect();
    let down: Vec<_> = kids.into_iter().filter_map(|(k, mut c)| (!c.wait().unwrap().success()).then_some(*k)).collect();
    println!("落ちた {} {down:?}", down.len());
    std::process::exit(i32::from(!down.is_empty()));
}
