//! 壊れにくさを測る道具（`cargo run --example faultbench`）。
//! 利用者の決めた物（表示項目 20 個のファイル）を壊し、読んで、1 つ足して保存したあと、何が残るかを守り方ごとに数える。
//!
//! - 残り: 利用者が決めた 20 個のうち、次の保存のあとも使える数（壊れ方ごと）
//! - 元: 壊れた・開けないファイルの中身が、どこかに残っているか（人が拾い直せるか）
//! - 知らせ: 何が起きたかを言えるか
//! - 置き場: 20 回保存したあとの、本体を除くファイルの数と大きさ（溜まり方）
//! - 書く: 1 回の保存にかかる時間（中央値）
//! - 落ちる: 裏の仕事 8 つのうち 1 つが異常終了したとき、残りの仕事が終わるか（受け止めない／受け止める）

use dt_core::{guard, keep};
use serde_json::{json, Value};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

static DIRS: AtomicUsize = AtomicUsize::new(0);

const N: usize = 20;
const HEAD: &str = "手で書いた印";

/// 守り方。
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// 今（5.6.0）: 読めなければ既定。次の保存で上書き
    Default,
    /// 壊れた物を別名へよけるだけ（控えは無い）
    Aside,
    /// 読めなければ保存を止め、知らせる
    Stop,
    /// 保存のたびに世代を 5 つ残し、読める新しい物へ戻る（よけない・知らせない）
    Generations,
    /// 書いた直後に読み返して確かめる（読むときの守りは無い）
    Verify,
    /// 世代を 5 つ＋壊れた物をよける＋知らせる
    GenerationsTell,
    /// 変えるたびに 1 行足す記録（追記）を持ち、本体が駄目なら最後の読める行から作り直す・知らせる
    Journal,
    /// 控えを別のフォルダ（共有など。ここでは隣のフォルダ）へ送る・知らせる
    Remote,
    /// 2 つのファイルへ交互に書き、番号の新しい読める方を使う・知らせる
    Slots,
    /// その日の初めの写しを残し、本体が駄目ならそれへ戻る・知らせる
    Daily,
    /// 控え＋よける＋知らせる に、別のフォルダへの控えも足す
    KeepRemote,
    /// 控え＋よける＋知らせる（desktop/src/keep.rs）
    Keep,
}

const WAYS: [(&str, Way); 12] = [
    ("今（5.6.0）", Way::Default),
    ("A よけるだけ", Way::Aside),
    ("B 保存を止める", Way::Stop),
    ("C 世代を 5 つ", Way::Generations),
    ("D 書いて読み返す", Way::Verify),
    ("E 控え＋よける＋知らせ", Way::Keep),
    ("F 世代 5＋よける＋知らせ", Way::GenerationsTell),
    ("G 追記の記録から作り直す", Way::Journal),
    ("H 別の場所へ控えを送る", Way::Remote),
    ("I 2 つへ交互に書く", Way::Slots),
    ("J 日ごとの写し", Way::Daily),
    ("K 控え＋別の場所にも", Way::KeepRemote),
];

/// 壊れ方。
type Fault = (&'static str, fn(&Path));
const FAULTS: [Fault; 5] = [
    ("途中で切れた", |p| {
        let b = std::fs::read(p).unwrap();
        std::fs::write(p, &b[..b.len() / 2]).unwrap();
    }),
    ("0 で埋まった", |p| {
        let n = std::fs::metadata(p).unwrap().len() as usize;
        std::fs::write(p, vec![0u8; n]).unwrap();
    }),
    ("カンマの抜け", |p| {
        let s = std::fs::read_to_string(p).unwrap();
        std::fs::write(p, s.replacen(',', "", 1)).unwrap();
    }),
    ("消えた", |p| std::fs::remove_file(p).unwrap()),
    ("中身の形が違う", |p| std::fs::write(p, format!("{{\"_\": \"{HEAD}\"}}")).unwrap()),
];

/// 別の場所（ここでは作業場所の隣のフォルダ）。
fn remote(p: &Path) -> PathBuf {
    p.parent().unwrap().join("remote").join("pins.json")
}

fn gen(p: &Path, i: usize) -> PathBuf {
    p.with_extension(format!("g{i}"))
}

/// 読む → (中身, 保存してよいか, 知らせたか)
fn load(way: Way, p: &Path) -> (Vec<Value>, bool, bool) {
    let read = |p: &Path| keep::read_json(p).and_then(|v| v.as_array().cloned());
    match way {
        Way::Keep | Way::KeepRemote => {
            let l = keep::load(p, "表示項目", keep::By::App, keep::objects);
            let told = keep::problems()
                .as_array()
                .is_some_and(|a| a.iter().any(|x| Path::new(x["look"].as_str().unwrap_or("")).starts_with(p.parent().unwrap())));
            (l.value.and_then(|v| v.as_array().cloned()).unwrap_or_default(), l.writable, told)
        }
        Way::Generations => (read(p).or_else(|| (1..=5).find_map(|i| read(&gen(p, i)))).unwrap_or_default(), true, false),
        Way::Slots => {
            // 番号つきの 2 つ（本体の名前は常に新しい方。壊れ方は本体に当てる）
            if let Some(v) = read(p) {
                return (v, true, false);
            }
            let _ = std::fs::rename(p, p.with_extension("broken"));
            (read(&gen(p, 1)).unwrap_or_default(), true, true)
        }
        Way::GenerationsTell | Way::Journal | Way::Remote | Way::Daily => {
            if let Some(v) = read(p) {
                return (v, true, false);
            }
            let _ = std::fs::rename(p, p.with_extension("broken"));
            let v = match way {
                Way::GenerationsTell => (1..=5).find_map(|i| read(&gen(p, i))),
                Way::Daily => read(&gen(p, 1)),
                Way::Remote => read(&remote(p)),
                _ => std::fs::read_to_string(p.with_extension("log"))
                    .ok()
                    .and_then(|s| s.lines().rev().find_map(|l| serde_json::from_str::<Value>(l).ok()?.as_array().cloned())),
            };
            (v.unwrap_or_default(), true, true)
        }
        _ => match read(p) {
            Some(v) => (v, true, false),
            None if way == Way::Aside => {
                let _ = std::fs::rename(p, p.with_extension("broken"));
                (vec![], true, false)
            }
            None => (vec![], way != Way::Stop, way == Way::Stop),
        },
    }
}

fn save(way: Way, p: &Path, v: &[Value]) {
    if way == Way::Slots {
        let _ = std::fs::rename(p, gen(p, 1)); // 前の本体がもう片方になる
    }
    if matches!(way, Way::Generations | Way::GenerationsTell) {
        for i in (1..5).rev() {
            let _ = std::fs::rename(gen(p, i), gen(p, i + 1));
        }
        // ほかの守り方と同じく、ディスクに届くまで待つ（書く時間を同じ条件で比べる）
        let _ = std::fs::copy(p, gen(p, 1)).and_then(|_| std::fs::File::options().write(true).open(gen(p, 1))?.sync_all());
    }
    let v = Value::Array(v.to_vec());
    match way {
        Way::Keep | Way::KeepRemote => keep::save(p, &v),
        _ => keep::write_json(p, &v),
    }
    .unwrap();
    if way == Way::Daily && !gen(p, 1).exists() {
        keep::write_json(&gen(p, 1), &v).unwrap();
    }
    if matches!(way, Way::Remote | Way::KeepRemote) {
        keep::write_json(&remote(p), &v).unwrap();
    }
    if way == Way::Journal {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p.with_extension("log")).unwrap();
        writeln!(f, "{v}").and_then(|()| f.sync_all()).unwrap();
    }
    if way == Way::Verify {
        assert_eq!(keep::read_json(p).as_ref(), Some(&v));
    }
}

/// フォルダのどこかに、この中身のファイルが残っているか。
fn somewhere(dir: &Path, body: &[u8]) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| {
        let p = e.path();
        if p.is_dir() {
            somewhere(&p, body)
        } else {
            std::fs::read(&p).is_ok_and(|b| b == body)
        }
    })
}

/// フォルダの中のファイルの数と、pins.json を除いた大きさ。
fn weigh(dir: &Path) -> (usize, u64) {
    std::fs::read_dir(dir).unwrap().flatten().fold((0, 0), |(n, b), e| {
        if e.path().is_dir() {
            let (n2, b2) = weigh(&e.path());
            // 中の pins.json は控え（数える）
            let copy = std::fs::metadata(e.path().join("pins.json")).map_or(0, |m| m.len());
            (n + n2, b + b2 + copy)
        } else {
            (n + 1, b + if e.file_name() == "pins.json" { 0 } else { e.metadata().map_or(0, |m| m.len()) })
        }
    })
}

fn main() {
    println!("{:<14}{:>8}  残り（壊れ方ごと。{N} 個中）と 元が残るか", "守り方", "書く");
    for (name, way) in WAYS {
        let mut cells = vec![];
        let mut told = 0;
        let mut extra = (0, 0);
        let mut ms = vec![];
        for (fault, f) in FAULTS {
            let dir = std::env::temp_dir().join(format!("dt-fault-{}-{}", std::process::id(), DIRS.fetch_add(1, Relaxed)));
            std::fs::create_dir_all(&dir).unwrap();
            let p = dir.join("pins.json");
            let mut mine: Vec<Value> = vec![];
            for i in 0..N {
                mine.push(json!({"id": format!("u{i}")}));
                let t = Instant::now();
                save(way, &p, &mine);
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            extra = weigh(&dir);
            f(&p); // 保存した直後（読み直す前）に壊れる
            let body = std::fs::read(&p).ok(); // 消えた物は、元も残りようがない
            let (mut v, can, t) = load(way, &p);
            told += t as usize;
            v.push(json!({"id": "new"}));
            if can {
                save(way, &p, &v);
            }
            let (after, _, _) = load(way, &p);
            let left = (0..N).filter(|i| after.iter().any(|x| x["id"] == format!("u{i}"))).count();
            cells.push(format!(
                "{fault} {left:>2}{}",
                match &body {
                    None => "",
                    Some(b) if somewhere(&dir, b) => "・元あり",
                    _ => "・元なし",
                }
            ));
            let _ = std::fs::remove_dir_all(&dir);
        }
        ms.sort_by(f64::total_cmp);
        println!(
            "{name}: 書く {:.2} ms・置き場 {} 個 {} B | {} | 知らせ {told}/{}",
            ms[ms.len() / 2],
            extra.0 - 1,
            extra.1,
            cells.join(" | "),
            FAULTS.len()
        );
    }

    std::panic::set_hook(Box::new(|_| {}));
    let job = |i: usize| if i == 3 { panic!("1 件だけ壊れた画像") } else { i };
    let raw = std::thread::spawn(move || (0..8).filter(|i| job(*i) == *i).count()).join().unwrap_or(0);
    let held = std::thread::spawn(move || (0..8).filter(|i| guard::guard("画像", || job(*i)).is_ok()).count()).join().unwrap_or(0);
    println!("異常終了 1 件・仕事 8 つ: 受け止めない {raw} つ終わる（配る版は panic=abort で窓ごと落ちる） / 受け止める {held} つ終わる");
}
