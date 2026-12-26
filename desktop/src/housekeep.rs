//! 作業場所の片付け（自己最適化）: 縮小画像・展開した XML の置き場（設定 cache_dir。ロットごとのフォルダ）を、
//! 量と日数を見て、使っていない古いロットから消す。
//!
//! - 使った印: ロットのフォルダの `.used`（中身は「秒 回数」）。開くたびに書く（10 分に 1 度まで）。
//!   フォルダの更新時刻は中のファイルが増えても変わらない（NTFS も同じ）ので、使った時刻には使わない（印が無い古いフォルダだけの代わり）
//! - 消す順: ① 開いているロット（keep）は消さない ② max_days を過ぎて使っていない物 ③ 数が max_lots を超えた分（古く使った物）
//!   ④ 量が max_bytes を超えたら low_water（上限の割合）まで下げる（上限すれすれで毎回消して作り直すのを避ける）。
//!   このとき 1 度しか開いていないロットから消し、2 度以上開いた（使い回している）ロットは後回しにする（protect_reused）
//! - いつ: 起動の少し後・ロットを開いたとき（10 分空ける）・1 時間ごと（Images が回す）。設定の画面の「今すぐ片付ける」も
//! - 消すのは、このアプリがロットのために作ったフォルダだけ（ours）。置き場にほかの物が入っていても触らない
//! - 量は片付けのときだけ数える（ファイルの大きさの合計）。画像を出す流れは止めない
//!
//! 測る道具: `cargo run --release --example cachebench`（使い方の流れを真似て、溜まる量・作り直し・片付けの時間を比べる）

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// 使った印のファイル名
pub const MARK: &str = ".used";
/// 印を書き直す間（秒）。この間に開き直しても 1 回と数える
const TOUCH_EVERY: u64 = 600;
/// 展開に失敗して残った一時フォルダ（%TEMP%\dt-cab-*）を消すまでの秒
const TEMP_AGE: u64 = 24 * 3600;

/// 片付けの決まり（0 はその決まりを使わない）。
#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub max_bytes: u64,
    pub max_days: u64,
    pub max_lots: usize,
    /// 量で消すとき、上限のこの割合まで下げる（0.0〜1.0）
    pub low_water: f64,
    /// 量で消すとき、2 度以上開いた（使い回している）ロットを後回しにし、1 度しか開いていない物から消す
    pub protect_reused: bool,
}

impl Policy {
    /// 設定から（cache_max_mb・cache_max_days・cache_keep_lots）
    pub fn from_cfg(v: &Value) -> Policy {
        let n = |k: &str, d: u64| v[k].as_u64().unwrap_or(d);
        Policy {
            max_bytes: n("cache_max_mb", 2048) << 20,
            max_days: n("cache_max_days", 30),
            max_lots: n("cache_keep_lots", 30) as usize,
            low_water: 0.8,
            protect_reused: true,
        }
    }
}

/// 置き場の 1 つ（ロットのフォルダ）
#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub bytes: u64,
    /// 最後に使った時刻（秒）
    pub used: u64,
    /// 開いた回数（印を書き直した回数。10 分の内は 1 回）
    pub opens: u32,
}

/// 片付けた結果（設定の画面に出す）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// 片付けた時刻（秒）
    pub at: u64,
    pub before: u64,
    pub after: u64,
    pub lots: usize,
    pub removed: usize,
    /// 消そうとして消せなかった（使用中など。次の回に）
    pub failed: usize,
    pub ms: u64,
}

impl Report {
    pub fn json(&self) -> Value {
        json!({"at": self.at, "before": self.before, "after": self.after, "lots": self.lots, "removed": self.removed,
               "freed": self.before.saturating_sub(self.after), "failed": self.failed, "ms": self.ms})
    }
}

pub fn now_secs() -> u64 {
    secs(SystemTime::now())
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 使った印を書く（「秒 回数」。前に書いてから TOUCH_EVERY 秒より前なら書かない）。フォルダが無ければ作る
pub fn touch(dir: &Path, now: u64) {
    let (t, n) = read_mark(dir).unwrap_or((0, 0));
    if n > 0 && now < t + TOUCH_EVERY && t <= now {
        return;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join(MARK), format!("{now} {}", n + 1));
}

/// 印（秒・回数）。回数の無い印は 1 回
fn read_mark(dir: &Path) -> Option<(u64, u32)> {
    let s = std::fs::read_to_string(dir.join(MARK)).ok()?;
    let mut w = s.split_whitespace();
    let t = w.next()?.parse().ok()?;
    Some((t, w.next().and_then(|n| n.parse().ok()).unwrap_or(1)))
}

/// 最後に使った時刻と開いた回数: 印、無ければフォルダの更新時刻・1 回（印を書く前の版で作ったフォルダ）
pub fn used_of(dir: &Path) -> (u64, u32) {
    read_mark(dir).unwrap_or_else(|| (std::fs::metadata(dir).and_then(|m| m.modified()).map(secs).unwrap_or(0), 1))
}

/// フォルダの中の量（ファイルの大きさの合計。印も含む）
pub fn size_of(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(_) => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                Err(_) => {}
            }
        }
    }
    total
}

/// このアプリがロットのために作ったフォルダか: 使った印があるか、印を書く前の版で作った名前（`<設備>_YYYY_MM_DD_hh_mm_ss`）。
/// 置き場（設定 cache_dir）は利用者が書けるので、ほかの物が入ったフォルダを指していても、それは数えず、消さない。
fn ours(dir: &Path) -> bool {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stamp: Vec<&str> = name.rsplitn(7, '_').collect(); // 秒・分・時・日・月・年・設備
    let lot = stamp.len() == 7
        && stamp[..6].iter().enumerate().all(|(i, s)| s.len() == if i == 5 { 4 } else { 2 } && s.bytes().all(|b| b.is_ascii_digit()));
    lot || dir.join(MARK).is_file()
}

/// 置き場のロットのフォルダを数える（このアプリが作った物だけ）
pub fn scan(root: &Path) -> Vec<Item> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| ours(p))
        .map(|p| {
            let (used, opens) = used_of(&p);
            Item { bytes: size_of(&p), used, opens, path: p }
        })
        .collect()
}

/// 消す物を決める（items の添字。古く使った順）。keep は消さない物（開いているロット）
pub fn plan(items: &[Item], p: &Policy, now: u64, keep: &dyn Fn(&Path) -> bool) -> Vec<usize> {
    // 新しく使った順
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(items[i].used));
    let mut gone = vec![false; items.len()];
    let can = |i: usize| !keep(&items[i].path);
    // ② 日数
    if p.max_days > 0 {
        let limit = now.saturating_sub(p.max_days * 86_400);
        for &i in &order {
            if items[i].used < limit && can(i) {
                gone[i] = true;
            }
        }
    }
    // ③ 数（新しい方から max_lots 個を残す）
    if p.max_lots > 0 {
        let over: Vec<usize> = order.iter().copied().filter(|&i| !gone[i]).skip(p.max_lots).collect();
        for i in over {
            gone[i] = can(i);
        }
    }
    // ④ 量（超えていたら、古い方から low_water まで。使い回している物は後回し）
    let mut left: u64 = items.iter().zip(&gone).filter(|(_, g)| !**g).map(|(x, _)| x.bytes).sum();
    if p.max_bytes > 0 && left > p.max_bytes {
        let target = (p.max_bytes as f64 * p.low_water.clamp(0.0, 1.0)) as u64;
        let mut by_age: Vec<usize> = order.iter().rev().copied().collect();
        if p.protect_reused {
            by_age.sort_by_key(|&i| (items[i].opens >= 2, items[i].used));
        }
        for i in by_age {
            if left <= target {
                break;
            }
            if !gone[i] && can(i) {
                gone[i] = true;
                left -= items[i].bytes;
            }
        }
    }
    let mut out: Vec<usize> = (0..items.len()).filter(|&i| gone[i]).collect();
    out.sort_by_key(|&i| items[i].used);
    out
}

/// 片付ける（数える → 決める → 消す）
pub fn sweep(root: &Path, p: &Policy, now: u64, keep: &dyn Fn(&Path) -> bool) -> Report {
    let t0 = Instant::now();
    let items = scan(root);
    let before: u64 = items.iter().map(|x| x.bytes).sum();
    let mut after = before;
    let (mut removed, mut failed) = (0, 0);
    for i in plan(&items, p, now, keep) {
        match std::fs::remove_dir_all(&items[i].path) {
            Ok(()) => {
                removed += 1;
                after -= items[i].bytes;
            }
            // 消しかけて残った分は、次の回に数え直す
            Err(_) => failed += 1,
        }
    }
    Report { at: now, before, after, lots: items.len() - removed, removed, failed, ms: t0.elapsed().as_millis() as u64 }
}

/// 展開に失敗して残った一時フォルダ（prefix で始まる。TEMP_AGE より古い物）を消す。消した数
pub fn sweep_temp(dir: &Path, prefix: &str, now: u64) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).map(secs).is_ok_and(|t| t + TEMP_AGE < now);
        if e.file_name().to_string_lossy().starts_with(prefix) && old && std::fs::remove_dir_all(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

/// 記録のファイルが大きくなったら 1 つ前へ回す（name.1 に。前の .1 は捨てる）
pub fn rotate_log(path: &Path, max_bytes: u64) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > max_bytes) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        let _ = std::fs::rename(path, PathBuf::from(old));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    fn it(name: &str, mb: u64, used: u64) -> Item {
        Item { path: PathBuf::from(name), bytes: mb << 20, used, opens: 1 }
    }

    fn names(items: &[Item], idx: Vec<usize>) -> Vec<String> {
        idx.into_iter().map(|i| items[i].path.display().to_string()).collect()
    }

    fn pol(mb: u64, days: u64, lots: usize) -> Policy {
        Policy { max_bytes: mb << 20, max_days: days, max_lots: lots, low_water: 0.8, protect_reused: false }
    }

    #[test]
    fn size_cap_removes_oldest_down_to_low_water() {
        let now = 100 * DAY;
        let items = vec![it("a", 400, now - 1), it("b", 400, now - 3 * DAY), it("c", 400, now - 2 * DAY), it("d", 400, now - 9 * DAY)];
        // 1600MB > 1000MB → 800MB まで: 古い d・b を消す
        assert_eq!(names(&items, plan(&items, &pol(1000, 0, 0), now, &|_| false)), ["d", "b"]);
        // 上限以下なら消さない
        assert!(plan(&items, &pol(2000, 0, 0), now, &|_| false).is_empty());
    }

    #[test]
    fn size_cap_spares_reused_lots() {
        let now = 100 * DAY;
        let mut items =
            vec![it("base", 400, now - 9 * DAY), it("once1", 400, now - 3 * DAY), it("once2", 400, now - 2 * DAY), it("today", 400, now)];
        items[0].opens = 5;
        let p = Policy { protect_reused: true, ..pol(1000, 0, 0) };
        // 1 度だけの古い物から: once1・once2（いちばん古い base は使い回しなので残る）
        assert_eq!(names(&items, plan(&items, &p, now, &|_| false)), ["once1", "once2"]);
    }

    #[test]
    fn keeps_open_lots_and_honours_days_and_count() {
        let now = 100 * DAY;
        let items = vec![it("open", 900, now - 40 * DAY), it("new", 10, now), it("old", 10, now - 31 * DAY), it("mid", 10, now - 5 * DAY)];
        let keep = |p: &Path| p == Path::new("open");
        assert_eq!(names(&items, plan(&items, &pol(0, 30, 0), now, &keep)), ["old"]);
        // 数: 新しい 2 つ（new・mid）を残す。開いている物は数を超えても残す
        assert_eq!(names(&items, plan(&items, &pol(0, 0, 2), now, &keep)), ["old"]);
        // 量: 開いている 900MB は消せないので、消せる物を古い順に消しても届かなければそこまで
        assert_eq!(names(&items, plan(&items, &pol(500, 0, 0), now, &keep)), ["old", "mid", "new"]);
    }

    /// 置き場に、ほかの物が入ったフォルダを指しても消さない（2026-12 のセキュリティの確かめで見つけた）
    #[test]
    fn sweep_never_touches_folders_it_did_not_make() {
        let root = std::env::temp_dir().join(format!("dt-housekeep-ours-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for n in ["大事な書類", "2024_01", "写真_2024_1_1_0_0_0", "LS3_2026_10_25_22_03_53", "x_custom-lot"] {
            std::fs::create_dir_all(root.join(n)).unwrap();
            std::fs::write(root.join(n).join("a.txt"), "x").unwrap();
        }
        std::fs::write(root.join("x_custom-lot").join(MARK), "1 1").unwrap();
        // どれも古い（60 日後に片付ける）
        let r = sweep(&root, &pol(1, 30, 1), now_secs() + 60 * DAY, &|_| false);
        assert_eq!((r.removed, r.failed), (2, 0), "印の無い古いロットの名前と、印のある物だけ");
        for n in ["大事な書類", "2024_01", "写真_2024_1_1_0_0_0"] {
            assert!(root.join(n).join("a.txt").is_file(), "{n} は残す");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sweep_uses_the_mark_not_the_folder_time() {
        let root = std::env::temp_dir().join(format!("dt-housekeep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let now = now_secs();
        for (n, used) in [("A", now - 40 * DAY), ("B", now)] {
            let d = root.join(n).join("g").join("cab1");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("x.jpg"), vec![0u8; 5000]).unwrap();
            std::fs::write(root.join(n).join(MARK), format!("{used} 1")).unwrap();
        }
        assert_eq!(size_of(&root.join("B")), 5000 + format!("{now} 1").len() as u64);
        let r = sweep(&root, &pol(0, 30, 0), now, &|_| false);
        assert_eq!((r.removed, r.lots), (1, 1));
        assert!(!root.join("A").exists() && root.join("B").exists());
        assert!(r.after < r.before);
        // 印は 10 分に 1 度しか書き直さない（その間の開き直しは 1 回）
        touch(&root.join("B"), now + 60);
        assert_eq!(used_of(&root.join("B")), (now, 1));
        touch(&root.join("B"), now + TOUCH_EVERY);
        assert_eq!(used_of(&root.join("B")), (now + TOUCH_EVERY, 2));
        // 回数の無い古い印は 1 回と読む
        std::fs::write(root.join("B").join(MARK), "123").unwrap();
        assert_eq!(used_of(&root.join("B")), (123, 1));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rotates_big_logs() {
        let d = std::env::temp_dir().join(format!("dt-housekeep-log-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("desktop.log");
        std::fs::write(&p, vec![b'x'; 100]).unwrap();
        rotate_log(&p, 200);
        assert!(p.exists());
        rotate_log(&p, 50);
        assert!(!p.exists() && d.join("desktop.log.1").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
