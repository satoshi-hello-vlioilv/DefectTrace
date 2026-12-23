//! JSON の読み書き（どのファイルも同じ書き方・同じ壊れ方の扱い）。
//!
//! - `write_json`: 一時ファイル → 名前の付け替え。途中で止まっても、前か後のどちらかが残る
//! - `load`: 利用者の決めた物（設定・表示項目・画面の覚え・仕分けのグループ など）を読む。読めたら控えを作業場所の `backup\<名前>` に置き、
//!   壊れていたら控えで続ける。壊れた物は消さずに残し（機械が書く物は `backup\<名前>.broken-<日時>` へ移す。人が直す config.json は
//!   その場に置いたまま）、何が起きたかを `problems` に出す（画面の見出しの下の帯。ui/src/views/desktop.rs）
//!
//! 「読めない」を「無い」と取り違えて既定で上書きしない（版 5.6.0 までは config.json・pins.json などがそうなっていた）。

use crate::guard::{log, Hold};
use serde_json::{json, Value};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// 控えと壊れた物の置き場（ファイルの隣のフォルダ）。
pub const BACKUP: &str = "backup";
/// 残す壊れた物の数（ファイルごと。古い物から消す）。
const KEEP_BROKEN: usize = 5;
/// 使用中（ウイルス対策の検査・同期・終わる途中のプロセス）で断られた名前の付け替えを待つ長さ。
const BUSY_WAIT: Duration = Duration::from_millis(3000);
const BUSY_STEP: Duration = Duration::from_millis(150);

fn parse(b: &[u8]) -> serde_json::Result<Value> {
    serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b))
}

/// 読めた JSON（無い・読めないは None。失って困らない物・アプリが配る物に使う。利用者の決めた物は `load`）。
pub fn read_json(p: &Path) -> Option<Value> {
    parse(&std::fs::read(p).ok()?).ok()
}

/// 名前の付け替え。「使用中」（Windows の 5・32・33）だけは BUSY_WAIT まで待ってやり直す。
pub fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut waited = Duration::ZERO;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)) && waited < BUSY_WAIT => {
                std::thread::sleep(BUSY_STEP);
                waited += BUSY_STEP;
            }
            r => return r,
        }
    }
}

/// 読む。「使用中」（Windows の 32・33）だけは BUSY_WAIT まで待ってやり直す。
fn read_patiently(p: &Path) -> std::io::Result<Vec<u8>> {
    let mut waited = Duration::ZERO;
    loop {
        match std::fs::read(p) {
            Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) && waited < BUSY_WAIT => {
                std::thread::sleep(BUSY_STEP);
                waited += BUSY_STEP;
            }
            r => return r,
        }
    }
}

/// JSON を書く（一時ファイル → ディスクに書けてから名前の付け替え）。
pub fn write_json(p: &Path, v: &Value) -> Result<(), String> {
    write(p, v, true)
}

/// `write_json` と同じ。ディスクに届くのは待たない（画面の糸から何度も書く物。壊れても控えに戻れる）。
pub fn write_json_quick(p: &Path, v: &Value) -> Result<(), String> {
    write(p, v, false)
}

fn write(p: &Path, v: &Value, sync: bool) -> Result<(), String> {
    static N: AtomicU64 = AtomicU64::new(0);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{} を作れません: {e}", d.display()))?;
    }
    // 共有には何台も同時に書くので、一時ファイルの名前は PC をまたいでも重ならないように（プロセスの番号・時刻・通し番号）
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let tmp = p.with_extension(format!("tmp-{}-{nanos}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let body = serde_json::to_vec_pretty(v).map_err(|e| format!("{} に書く中身を作れません: {e}", p.display()))?;
    let done = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&body)?;
        if sync {
            f.sync_all()?;
        }
        drop(f);
        rename_patiently(&tmp, p)
    })();
    done.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} を書けません: {e}", p.display())
    })
}

// ------------------------------------------------------------------ 利用者の決めた物を読む

/// 読めなかった物の知らせ。
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// 何の（「この PC の設定」）
    pub what: &'static str,
    pub path: PathBuf,
    /// なぜ（「12 行目の 3 文字目あたりで読めません」）
    pub why: String,
    /// どうしたか（「前に読めた設定で動いています」）
    pub now: String,
    /// 利用者が見に行く所（直すファイル・残した壊れた物）
    pub look: PathBuf,
}

static PROBLEMS: Mutex<Vec<Problem>> = Mutex::new(Vec::new());

/// いまの知らせ（画面へ）。
pub fn problems() -> Value {
    let all = PROBLEMS.hold();
    Value::Array(
        all.iter()
            .map(|p| json!({"what": p.what, "file": p.path.file_name().map(|n| n.to_string_lossy()), "why": p.why, "now": p.now, "look": p.look}))
            .collect(),
    )
}

fn report(p: Problem) {
    let mut all = PROBLEMS.hold();
    if all.contains(&p) {
        return;
    }
    all.retain(|x| x.path != p.path);
    log(&format!("KEEP {}（{}）: {}。{}", p.what, p.path.display(), p.why, p.now));
    all.push(p);
}

fn clear(path: &Path) {
    PROBLEMS.hold().retain(|x| x.path != path);
}

/// 読んだ結果。
#[derive(Debug, PartialEq)]
pub struct Loaded {
    /// 中身（壊れていれば控え。ファイルも控えも無ければ None）
    pub value: Option<Value>,
    /// ファイルが無かった（初めて）。壊れていて控えも無いとき（false）と分ける
    pub missing: bool,
    /// 書いてよいか（壊れた物をよけられなかったときは false。上書きして失わない）
    pub writable: bool,
}

/// だれが書くファイルか。
#[derive(Clone, Copy, PartialEq)]
pub enum By {
    /// アプリが書く（壊れたら backup へ移し、控えで書き直せる）
    App,
    /// 人が直す（書きかけ・書き間違いをその場に残す）
    Hand,
}

/// 利用者の決めた物を読む。ok: 中身の形（{…}・[…]）が合うか。
pub fn load(p: &Path, what: &'static str, by: By, ok: fn(&Value) -> bool) -> Loaded {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = p.parent().unwrap_or(Path::new(".")).join(BACKUP);
    let good = dir.join(&name);
    // broken: 中身が壊れている（よけてよい）。開けないだけ（使用中・権限）の物は、壊れていないかもしれないので触らない
    let (why, broken) = match read_patiently(p) {
        Ok(b) => match parse(&b) {
            Ok(v) if ok(&v) => {
                if read_json(&good).as_ref() != Some(&v) {
                    let _ = write_json(&good, &v);
                }
                if by == By::Hand {
                    clear(p); // 人が直した
                }
                return Loaded { value: Some(v), missing: false, writable: true };
            }
            Ok(_) => ("中身の形が違います".to_string(), true),
            Err(_) if b.iter().all(|c| c.is_ascii_whitespace() || *c == 0) => ("中身が空です".to_string(), true),
            Err(e) => (format!("{} 行目の {} 文字目あたりで読めなくなっています", e.line(), e.column()), true),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if by == By::Hand {
                clear(p);
            }
            return Loaded { value: None, missing: true, writable: true };
        }
        Err(e) => (format!("開けません（{e}）"), false),
    };
    let value = read_json(&good).filter(ok);
    let (look, writable) = match by {
        By::Hand => (p.to_path_buf(), false),
        By::App if !broken => (p.to_path_buf(), false),
        By::App => {
            let to = dir.join(format!("{name}.broken-{}", chrono::Local::now().format("%Y%m%d-%H%M%S%3f")));
            let moved = std::fs::create_dir_all(&dir).is_ok() && rename_patiently(p, &to).is_ok();
            trim_broken(&dir, &name);
            if let (true, Some(v)) = (moved, &value) {
                let _ = write_json(p, v); // 次に読むときも同じ中身で続ける
            }
            (if moved { to } else { p.to_path_buf() }, moved)
        }
    };
    let now = format!(
        "{}で動いています{}",
        if value.is_some() { "前に読めたときの控え" } else { "初期値" },
        match (by, writable) {
            (By::Hand, _) => "。直して開き直すと元に戻ります",
            (By::App, true) => "。壊れた物は消さずに残しました",
            (By::App, false) => "。元のファイルを守るため、この間の変更は残りません",
        }
    );
    report(Problem { what, path: p.to_path_buf(), why, now, look });
    Loaded { value, missing: false, writable }
}

/// 壊れた物は新しい KEEP_BROKEN 個だけ残す。
fn trim_broken(dir: &Path, name: &str) {
    let head = format!("{name}.broken-");
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&head))
        .map(|e| e.path())
        .collect();
    all.sort();
    for p in all.iter().rev().skip(KEEP_BROKEN) {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dt-keep-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn reported(p: &Path) -> Option<Problem> {
        PROBLEMS.hold().iter().find(|x| x.path == p).cloned()
    }

    #[test]
    fn a_broken_file_comes_back_from_the_copy_and_is_kept() {
        let d = tmp("app");
        let p = d.join("a.json");
        let read = || load(&p, "試し", By::App, Value::is_object);
        assert_eq!(read(), Loaded { value: None, missing: true, writable: true });
        write_json(&p, &json!({"a": 1})).unwrap();
        assert_eq!(read().value, Some(json!({"a": 1})));
        std::fs::write(&p, "{\"a\": 2,\n").unwrap();
        let l = read();
        assert_eq!((l.value, l.missing, l.writable), (Some(json!({"a": 1})), false, true), "控えで続ける");
        let pr = reported(&p).unwrap();
        assert!(pr.why.contains("行目"), "{}", pr.why);
        assert_eq!(std::fs::read_to_string(&pr.look).unwrap(), "{\"a\": 2,\n", "壊れた物は残す");
        assert_eq!(read().value, Some(json!({"a": 1})), "読み直しても同じ中身");
        assert!(reported(&p).is_some(), "気づくまで知らせは残る");
        write_json(&p, &json!({"a": 3})).unwrap();
        assert_eq!(read().value, Some(json!({"a": 3})));
        // 形が違う・空（電源断で 0 で埋まった物）も壊れた物
        for bad in ["[1]", "", "\0\0\0"] {
            std::fs::write(&p, bad).unwrap();
            assert_eq!(read().value, Some(json!({"a": 3})), "{bad:?}");
        }
        for _ in 0..8 {
            std::fs::write(&p, "x").unwrap();
            read();
        }
        let n = std::fs::read_dir(d.join(BACKUP)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("broken")).count();
        assert_eq!(n, KEEP_BROKEN, "溜め続けない");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_hand_written_file_stays_where_it_is() {
        let d = tmp("hand");
        let p = d.join("c.json");
        std::fs::write(&p, "{\n \"a\": 1,\n}").unwrap();
        let l = load(&p, "設定", By::Hand, Value::is_object);
        assert_eq!((l.value, l.writable), (None, false));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\n \"a\": 1,\n}");
        assert!(reported(&p).unwrap().why.starts_with("3 行目"));
        std::fs::write(&p, "{}").unwrap();
        assert_eq!(load(&p, "設定", By::Hand, Value::is_object).value, Some(json!({})));
        assert!(reported(&p).is_none(), "直れば知らせも消える");
        let _ = std::fs::remove_dir_all(d);
    }
}
