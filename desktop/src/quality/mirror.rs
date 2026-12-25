//! 共有上のデータ（Parquet・SQLite）を手元へ写してから読む係（LotScope の desktop/src/mirror.rs と同じ作法を、1 つのファイルに絞って写した物）。
//! 係は元のファイル 1 つにつき 1 つ（束ねるのは mod.rs）。
//!
//! - 写し方: 書き手（DataRelay）と干渉しない。書き手の作業中の印（.incoming・-journal・-wal）があれば写さない →
//!   中を開かず、ファイルを丸ごと写す → 写す前後の (大きさ, 更新時刻) が同じか → 読めるか（SQLite は quick_check・Parquet は末尾の情報）。
//!   どれかで見送れば前の写しを使う
//! - 世代名: 毎回 `<幹>.g<世代>.sqlite3`（か .parquet）で作り、台帳 `<幹>.json` が今の世代を指す（読んでいるファイルを上書きしない）
//! - Parquet は写したまま持ち、一覧に出すときに初めて SQLite へ変える（db）。横断履歴だけに使う設備は変えない
//! - いつ: 問い合わせのたびに、前に確かめてから間（refresh_seconds）が過ぎていれば元の (大きさ, 更新時刻) を見る。変わっていれば写す。
//!   「再読込」（force）は今すぐ確かめる（元が変わっていなければ写さない）
//! - 共有に届かないときは、前の写しを出す（何時の写しかを答えに書く。画面が「元データ」の札で知らせる）
//!
//! 移していない物: 写す進みの数（大きな元の最初の写しは、写し終えるまで答えを待つ）。

use super::parquet;
use super::sql::sql_err;
use crate::guard::Hold;
use crate::housekeep::now_secs;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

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
    /// 前の世代が残っていないか（true: もう片付けた）
    tidy: bool,
    /// 直近の確かめで写せなかった・届かなかった理由（前の写しを出しているとき）
    note: String,
}

pub struct Mirror {
    dir: PathBuf,
    /// 写しと台帳の名前の幹
    stem: String,
    st: Mutex<St>,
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

/// 写すときに 1 度に読む大きさ
const CHUNK: usize = 1 << 20;

/// 測る道具（ui/examples/tablebench.rs）が、写す塊（バイト）ごとに共有の遅さを足す所。ふだんは空
pub static DRAG: OnceLock<fn(usize)> = OnceLock::new();

/// 元をファイルとして丸ごと写す（Windows では、写している間も書き手が置き換えられる開き方）
/// rest … 1 塊ごとに呼ぶ（画面が待っている読みがあれば、済むまでそこで待つ）
fn copy_shared(remote: &str, to: &Path, rest: &dyn Fn()) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(0x1 | 0x2 | 0x4).custom_flags(0x0800_0000);
    }
    let mut src = o.open(remote)?;
    let mut dst = std::fs::File::create(to)?;
    // 大きい塊で読む（既定の 8 KB では、共有との行き来が何百倍にもなる）
    let mut buf = vec![0; CHUNK];
    loop {
        rest();
        let n = src.read(&mut buf)?;
        if n == 0 {
            return dst.flush();
        }
        if let Some(f) = DRAG.get() {
            f(n);
        }
        dst.write_all(&buf[..n])?;
    }
}

/// 写しが SQLite として読めるか（読めなければ理由）
fn verify(p: &Path) -> Option<String> {
    if parquet::is_parquet(p) {
        return parquet::check(p);
    }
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

/// 前の版の写し（幹 from。元が remote の物）を、この版の名前 to で引き継ぐ（更新の直後に共有へ届かなくても、前の写しを出せる）
pub fn adopt(dir: &Path, from: &str, to: &str, remote: &str) {
    let (old, new) = (dir.join(format!("{from}.json")), dir.join(format!("{to}.json")));
    if new.exists() {
        return;
    }
    let Some(mut v) = crate::keep::read_json(&old).filter(|v| v["source"] == remote) else { return };
    let Some(name) = v["file"].as_str().and_then(|f| f.strip_prefix(from)).map(|t| format!("{to}{t}")) else { return };
    if std::fs::rename(dir.join(v["file"].as_str().unwrap_or("")), dir.join(&name)).is_ok() {
        v["file"] = json!(name);
        if crate::keep::write_json(&new, &v).is_ok() {
            let _ = std::fs::remove_file(old);
        }
    }
}

impl Mirror {
    pub fn new(dir: PathBuf, stem: &str) -> Mirror {
        let m = Mirror { dir, stem: stem.into(), st: Mutex::default() };
        m.load_ledger();
        m
    }

    fn ledger(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.stem))
    }

    /// 名前が、この係の世代のファイルなら (世代, 世代の後ろ〈拡張子〉)
    fn gen_of<'a>(&self, name: &'a str) -> Option<(u64, &'a str)> {
        let (n, ext) = name.strip_prefix(self.stem.as_str())?.strip_prefix(".g")?.split_once('.')?;
        Some((n.parse().ok()?, ext))
    }

    /// 台帳（前に写した物）を読む。写しが消えていれば読まない
    fn load_ledger(&self) {
        let Ok(b) = std::fs::read(self.ledger()) else { return };
        let Ok(v) = serde_json::from_slice::<Value>(&b) else { return };
        let file = self.dir.join(v["file"].as_str().unwrap_or(""));
        if !file.is_file() {
            return;
        }
        let mut st = self.st.hold();
        st.remote = v["source"].as_str().unwrap_or("").into();
        st.stat = Some((v["size"].as_u64().unwrap_or(0), v["mtime_ns"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0)));
        st.copied = v["copied"].as_u64();
        st.file = Some(file);
    }

    /// いま手元にある写し（共有は見に行かない）
    pub fn local(&self) -> Option<PathBuf> {
        self.st.hold().file.clone().filter(|f| f.is_file())
    }

    fn save_ledger(&self, st: &St) {
        let (size, ns) = st.stat.unwrap_or((0, 0));
        let v = json!({
            "source": st.remote, "size": size, "mtime_ns": ns.to_string(), "copied": st.copied,
            "file": st.file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()),
        });
        let tmp = self.dir.join(format!(".{}.json.tmp", self.stem));
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&v).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, self.ledger());
        }
    }

    /// 次の世代の番号（今ある世代の最大 + 1）
    fn next_gen(&self) -> u64 {
        std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| self.gen_of(&e.file_name().to_string_lossy()).map(|g| g.0))
            .max()
            .unwrap_or(0)
            + 1
    }

    /// 今の写しと used（履歴の索引が指している写し）以外の世代を消す。読んでいる最中で消せない物は次の回
    pub fn tidy(&self, used: &Path) {
        let mut st = self.st.hold();
        if st.tidy {
            return;
        }
        let gen = |p: &Path| p.file_name().and_then(|n| self.gen_of(&n.to_string_lossy()).map(|g| g.0));
        let keep = [gen(used), st.file.as_deref().and_then(gen)];
        let mut clean = keep[0] == keep[1];
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if self.gen_of(&n).is_some_and(|g| !keep.contains(&Some(g.0))) {
                clean &= std::fs::remove_file(e.path()).is_ok();
            }
        }
        st.tidy = clean;
    }

    /// 読む写し（要れば写し直す）と、元の様子。remote … 設定の元ファイル。interval … 確かめる間。force … 今すぐ確かめる。
    /// rest … 写す途中で何度も呼ぶ（裏の仕事が、画面の待っている読みに譲る所）
    pub fn ensure(&self, remote: &str, interval: Duration, force: bool, rest: &dyn Fn()) -> Result<PathBuf, String> {
        let mut st = self.st.hold();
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
            Err(e) => return keep_or(&mut st, format!("元ファイルに届きません: {remote}（{}）", os_text(&e))),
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
        let ext = if parquet::is_parquet(Path::new(remote)) { "parquet" } else { "sqlite3" };
        let gen = self.next_gen();
        let file = self.dir.join(format!("{}.g{gen}.{ext}", self.stem));
        let tmp = self.dir.join(format!("{}.g{gen}.tmp.{ext}", self.stem));
        let r = copy_shared(remote, &tmp, rest);
        let after = stat_of(remote).ok();
        let why = match r {
            Err(e) => Some(format!("元ファイルを写せません（{}）", os_text(&e))),
            Ok(()) if after != Some(s) || !writer_marks(remote).is_empty() => {
                Some("写している間に元ファイルが変わりました。少し待って「再読込」を押してください".into())
            }
            Ok(()) => verify(&tmp).map(|w| format!("写したデータが読めません: {w}")),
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
        st.tidy = false;
        self.save_ledger(&st);
        Ok(file)
    }

    /// SQL で引く写し（ensure の写しが Parquet なら、SQLite に変えた物。初めて引くときに 1 度だけ変える）。table … 変えた物の表の名前
    pub fn db(&self, copy: &Path, table: &str) -> Result<PathBuf, String> {
        if !parquet::is_parquet(copy) {
            return Ok(copy.to_path_buf());
        }
        let _one = self.st.hold();
        let file = copy.with_extension("sqlite3");
        if !file.is_file() {
            let tmp = copy.with_extension("tmp.sqlite3");
            let made = parquet::to_sqlite(copy, &tmp, table)
                .and_then(|_| std::fs::rename(&tmp, &file).map_err(|e| format!("写しを置けません（{}）", os_text(&e))));
            if let Err(e) = made {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("Parquet を一覧の形に変えられません: {e}"));
            }
        }
        Ok(file)
    }

    /// 元の様子（画面の「元データ」の札）: 元ファイル・元の更新時刻（秒）・写した時刻（秒）・写せなかった理由
    pub fn info(&self) -> Value {
        let st = self.st.hold();
        json!({
            "source": st.remote,
            "modified": st.stat.map(|s| (s.1 / 1_000_000_000) as u64),
            "copied": st.copied,
            "note": st.note,
        })
    }
}
