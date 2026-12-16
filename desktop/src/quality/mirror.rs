//! 共有上の品質データ（SQLite）を手元へ写してから読む係（LotScope の desktop/src/mirror.rs と同じ作法を、1 つの元に絞って写した物）。
//!
//! - 写し方: 書き手（DataRelay）と干渉しない。書き手の作業中の印（.incoming・-journal・-wal）があれば写さない →
//!   SQLite として開かず、ファイルを丸ごと写す → 写す前後の (大きさ, 更新時刻) が同じか → quick_check。どれかで見送れば前の写しを使う
//! - 世代名: 毎回 `quality.g<世代>.sqlite3` で作り、台帳 `quality.json` が今の世代を指す（読んでいるファイルを上書きしない）
//! - いつ: 問い合わせのたびに、前に確かめてから間（refresh_seconds）が過ぎていれば元の (大きさ, 更新時刻) を見る。変わっていれば写す。
//!   「再読込」（force）は今すぐ確かめる（元が変わっていなければ写さない）
//! - 共有に届かないときは、前の写しを出す（何時の写しかを答えに書く。画面が「元データ」の札で知らせる）
//!
//! 移していない物: 背景の糸での周回・作業実績とデータ元の写し・写す進みの数（大きな元の最初の写しは、写し終えるまで答えを待つ）。

use super::sql::sql_err;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LEDGER: &str = "quality.json";
const STEM: &str = "quality.g";

/// 元の (大きさ, 更新時刻 ns)
type Stat = (u64, u128);

#[derive(Default)]
struct St {
    remote: String,
    checked: Option<Instant>,
    /// 写した元の (大きさ, 更新時刻)・写し・写した時刻（台帳から読み直す）
    stat: Option<Stat>,
    file: Option<PathBuf>,
    copied: Option<u64>,
    /// 直近の確かめで写せなかった・届かなかった理由（前の写しを出しているとき）
    note: String,
}

pub struct Mirror {
    dir: PathBuf,
    st: Mutex<St>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn stat_of(p: &str) -> std::io::Result<Stat> {
    let m = std::fs::metadata(p)?;
    let ns = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    Ok((m.len(), ns))
}

fn os_text(e: &std::io::Error) -> String {
    let s = e.to_string();
    s.find(" (os error").map(|i| s[..i].to_string()).unwrap_or(s)
}

/// 書き手が作業中の印（元と同じフォルダ。小文字で比べる）
pub fn writer_marks(remote: &str) -> Vec<String> {
    let p = Path::new(remote);
    let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return vec![] };
    let Ok(rd) = std::fs::read_dir(p.parent().unwrap_or(Path::new("."))) else { return vec![] };
    let (head, journal, wal) = (format!(".{name}."), format!("{name}-journal"), format!("{name}-wal"));
    let mut v: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            let l = n.to_lowercase();
            (l.starts_with(&head) && l.ends_with(".incoming")) || l == journal || l == wal
        })
        .collect();
    v.sort();
    v
}

/// 元をファイルとして丸ごと写す（Windows では、写している間も書き手が置き換えられる開き方）
fn copy_shared(remote: &str, to: &Path) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(0x1 | 0x2 | 0x4).custom_flags(0x0800_0000);
    }
    let mut src = o.open(remote)?;
    let mut dst = std::fs::File::create(to)?;
    std::io::copy(&mut src, &mut dst)?;
    Ok(())
}

/// 写しが SQLite として読めるか（読めなければ理由）
fn verify(p: &Path) -> Option<String> {
    let c = match Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
        Ok(c) => c,
        Err(e) => return Some(format!("開けません: {}", sql_err(e))),
    };
    match c.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, Option<String>>(0)) {
        Ok(Some(v)) if v.eq_ignore_ascii_case("ok") => {}
        Ok(v) => return Some(format!("整合性検査に通りません: {}", v.unwrap_or_default())),
        Err(e) => return Some(format!("読めません: {}", sql_err(e))),
    }
    match c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table'", [], |r| r.get::<_, i64>(0)) {
        Ok(0) => Some("テーブルが1つもありません（まだ書き込み中の可能性）".into()),
        Ok(_) => None,
        Err(e) => Some(format!("読めません: {}", sql_err(e))),
    }
}

impl Mirror {
    pub fn new(dir: PathBuf) -> Mirror {
        let m = Mirror { dir, st: Mutex::default() };
        m.load_ledger();
        m
    }

    /// 台帳（前に写した物）を読む。写しが消えていれば読まない
    fn load_ledger(&self) {
        let Ok(b) = std::fs::read(self.dir.join(LEDGER)) else { return };
        let Ok(v) = serde_json::from_slice::<Value>(&b) else { return };
        let file = self.dir.join(v["file"].as_str().unwrap_or(""));
        if !file.is_file() {
            return;
        }
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        st.remote = v["source"].as_str().unwrap_or("").into();
        st.stat = Some((v["size"].as_u64().unwrap_or(0), v["mtime_ns"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0)));
        st.copied = v["copied"].as_u64();
        st.file = Some(file);
    }

    fn save_ledger(&self, st: &St) {
        let (size, ns) = st.stat.unwrap_or((0, 0));
        let v = json!({
            "source": st.remote, "size": size, "mtime_ns": ns.to_string(), "copied": st.copied,
            "file": st.file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()),
        });
        let tmp = self.dir.join(format!(".{LEDGER}.tmp"));
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&v).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, self.dir.join(LEDGER));
        }
    }

    /// 次の世代の番号（今ある世代の最大 + 1）
    fn next_gen(&self) -> u64 {
        std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.strip_prefix(STEM)?.strip_suffix(".sqlite3")?.parse::<u64>().ok()
            })
            .max()
            .unwrap_or(0)
            + 1
    }

    /// 今の写し以外の世代を消す（読んでいる最中で消せない物は次の回）
    fn sweep(&self, keep: &Path) {
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(STEM) && Some(e.file_name().as_os_str()) != keep.file_name() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// 読む写し（要れば写し直す）と、元の様子。remote … 設定の元ファイル。interval … 確かめる間。force … 今すぐ確かめる
    pub fn ensure(&self, remote: &str, interval: Duration, force: bool) -> Result<PathBuf, String> {
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        let same_remote = st.remote == remote;
        if same_remote && !force && st.file.as_ref().is_some_and(|f| f.is_file()) && st.checked.is_some_and(|t| t.elapsed() < interval) {
            return Ok(st.file.clone().unwrap_or_default());
        }
        st.checked = Some(Instant::now());
        let have = same_remote && st.file.as_ref().is_some_and(|f| f.is_file());
        let keep_or = |st: &mut St, why: String| -> Result<PathBuf, String> {
            if have {
                st.note = why;
                Ok(st.file.clone().unwrap_or_default())
            } else {
                Err(why)
            }
        };
        let s = match stat_of(remote) {
            Ok(s) => s,
            Err(e) => return keep_or(&mut st, format!("品質データの元ファイルに届きません: {remote}（{}）", os_text(&e))),
        };
        if have && st.stat == Some(s) {
            st.note.clear();
            return Ok(st.file.clone().unwrap_or_default());
        }
        let marks = writer_marks(remote);
        if !marks.is_empty() {
            return keep_or(
                &mut st,
                format!("元ファイルを書き手が書いている最中です（{}）。少し待って「再読込」を押してください", marks.join("・")),
            );
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("写しの置き場を作れません: {}（{}）", self.dir.display(), os_text(&e)))?;
        let file = self.dir.join(format!("{STEM}{}.sqlite3", self.next_gen()));
        let tmp = file.with_extension("tmp");
        let r = copy_shared(remote, &tmp);
        let after = stat_of(remote).ok();
        let why = match r {
            Err(e) => Some(format!("元ファイルを写せません（{}）", os_text(&e))),
            Ok(()) if after != Some(s) || !writer_marks(remote).is_empty() => {
                Some("写している間に元ファイルが変わりました。少し待って「再読込」を押してください".into())
            }
            Ok(()) => verify(&tmp).map(|w| format!("写した品質データが読めません: {w}")),
        };
        if let Some(w) = why {
            let _ = std::fs::remove_file(&tmp);
            return keep_or(&mut st, w);
        }
        std::fs::rename(&tmp, &file).map_err(|e| format!("写しを置けません（{}）", os_text(&e)))?;
        st.remote = remote.into();
        st.stat = Some(s);
        st.file = Some(file.clone());
        st.copied = Some(now_secs());
        st.note.clear();
        self.save_ledger(&st);
        self.sweep(&file);
        Ok(file)
    }

    /// 元の様子（画面の「元データ」の札）: 元ファイル・元の更新時刻（秒）・写した時刻（秒）・写せなかった理由
    pub fn info(&self) -> Value {
        let st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "source": st.remote,
            "modified": st.stat.map(|s| (s.1 / 1_000_000_000) as u64),
            "copied": st.copied,
            "note": st.note,
        })
    }
}
