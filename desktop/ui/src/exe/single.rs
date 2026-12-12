//! 1 つだけ起動する。2 つ目に開かれた窓は、先に開いている窓を前に出すよう頼んで、すぐに閉じる。
//!
//! 作業場所（この PC の %LOCALAPPDATA%\DefectTrace。試しは DT_LOCAL_ROOT）の run\instance.lock を、開いている間だけ排他で握る。
//! 握れなければ 2 つ目。頼みは run\wake に書き（中身は頼んだ時刻）、1 つ目は窓の見回りでその更新に気づいて窓を前に出す。
//! ポートも名前付きの管も使わない（プロキシ・権限・古いサーバーの残りに左右されない）。握りは窓が終われば OS が外す（落ちても残らない）。

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// この窓が握っている印（終わる前に手放す。終わり際の後始末が長引いても、次に開く窓を止めない）。
static HELD: Mutex<Option<Instance>> = Mutex::new(None);

/// 1 つ目の窓が握っている印と、頼みの見張り。
pub struct Instance {
    _lock: File,
    wake: PathBuf,
    seen: Option<SystemTime>,
}

fn run_dir(root: &Path) -> PathBuf {
    root.join("run")
}

fn stamp(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// 握る。→ Some: 1 つ目（握った）・None: ほかの窓が開いている
pub fn acquire(root: &Path) -> Result<Option<Instance>, String> {
    let dir = run_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")).map_err(|e| e.to_string())?;
    match f.try_lock() {
        Ok(()) => {
            let wake = dir.join("wake");
            let seen = stamp(&wake);
            Ok(Some(Instance { _lock: f, wake, seen }))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.to_string()),
    }
}

/// 握る。ほかの窓が握っていれば、`patience` の間は待って取り直す（前の窓から渡されて開いたとき。前の窓が終わりきる前でも取りこぼさない）。
pub fn acquire_within(root: &Path, patience: Duration) -> Result<Option<Instance>, String> {
    let end = Instant::now() + patience;
    loop {
        let got = acquire(root)?;
        if got.is_some() || Instant::now() >= end {
            return Ok(got);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 握った印をこの窓の終わりまで持つ。
pub fn hold(i: Instance) {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(i);
}

/// 前の見回りの後に、2 つ目の窓から頼まれたか。
pub fn woken() -> bool {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).as_mut().is_some_and(Instance::woken)
}

/// 印を手放す（終わる直前に呼ぶ。2 度目は何もしない）。
pub fn release() {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// 2 つ目の窓が、1 つ目に「前に出て」と頼む。
pub fn wake(root: &Path) {
    let dir = run_dir(root);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("wake"), chrono::Local::now().to_rfc3339());
}

impl Instance {
    /// 前の見回りの後に頼まれたか。
    pub fn woken(&mut self) -> bool {
        let now = stamp(&self.wake);
        if now.is_some() && now != self.seen {
            self.seen = now;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_asks_the_first() {
        let root = std::env::temp_dir().join(format!("dt-single-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut first = acquire(&root).unwrap().expect("1 つ目は握れる");
        assert!(acquire(&root).unwrap().is_none(), "握っている間は 2 つ目");
        assert!(!first.woken());
        wake(&root);
        assert!(first.woken(), "頼みに気づく");
        assert!(!first.woken(), "同じ頼みは 1 回だけ");
        hold(first);
        assert!(acquire(&root).unwrap().is_none(), "持っている間は握れない");
        release();
        // 同じ試験の中で別の試験が子プロセスを作ると、作る瞬間だけ握りの印が子へ受け継がれる（exec で閉じる）。少し待てば外れる
        let t0 = std::time::Instant::now();
        let next = acquire_within(&root, Duration::from_secs(5)).unwrap();
        assert!(next.is_some(), "手放したら次の窓が握れる");
        assert!(t0.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&root);
    }
}
