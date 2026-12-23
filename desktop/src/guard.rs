//! 異常終了（panic）を 1 つの仕事の中に留める。1 枚の画像・1 回の問い合わせの失敗で、窓全体を道連れにしない。
//!
//! - `guard`: 仕事を包み、途中で止まったら Err（利用者に見せる言葉）にする。問い合わせ（app.rs の handle）・裏の仕事（pool.rs・images.rs）・
//!   回し続ける糸（更新の確かめ・片付け）が使う。配る版（Cargo.toml の profile.release）が panic を巻き戻す作りであることが前提
//!   （xtask/tests/repo.rs が見張る）
//! - `Hold::hold`: 鍵（Mutex）を取る。鍵を持った仕事が途中で止まっても、次の人は中身をそのまま使う（`lock().unwrap()` だと、
//!   1 度の失敗の後、同じ鍵を使う仕事が全部止まる）
//! - `install_hook`・`log`: 止まった所を記録（logs\desktop.log）に残す。記録の書き方は窓が渡す（渡さなければ標準エラー）

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

static SINK: OnceLock<fn(&str)> = OnceLock::new();

/// 記録に 1 行書く。
pub fn log(line: &str) {
    match SINK.get() {
        Some(f) => f(line),
        None => eprintln!("{line}"),
    }
}

/// 記録の書き方を決め、止まった所（糸・場所・理由）を必ず記録に残すようにする（窓が起動の最初に 1 度）。
pub fn install_hook(sink: fn(&str)) {
    let _ = SINK.set(sink);
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_else(|| "?".into());
        let th = std::thread::current().name().unwrap_or("(名前なし)").to_string();
        log(&format!("PANIC 糸 {th}・{at}: {}", info.payload_as_str().unwrap_or("(理由なし)").replace('\n', " / ")));
        prev(info);
    }));
}

/// 仕事 f を包む。途中で止まったら Err（what: 何をしていたか。利用者に見せる）。
pub fn guard<T>(what: &str, f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f))
        .map_err(|_| format!("{what}が途中で止まりました（ほかの操作は続けられます。詳しくは記録 desktop.log）"))
}

/// 鍵・待ち（Condvar）の答えを、前の人が途中で止まっていても受け取る。
pub fn rest<T>(r: std::sync::LockResult<T>) -> T {
    r.unwrap_or_else(PoisonError::into_inner)
}

/// 鍵を取る（前の人が途中で止まっていても、中身を使い続ける）。
pub trait Hold<T> {
    fn hold(&self) -> MutexGuard<'_, T>;
}

impl<T> Hold<T> for Mutex<T> {
    fn hold(&self) -> MutexGuard<'_, T> {
        rest(self.lock())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_job_is_an_error_and_the_lock_stays_usable() {
        let m = Mutex::new(1);
        let r = guard("画像の縮小", || {
            let mut g = m.hold();
            *g = 2;
            panic!("試験");
        });
        assert!(r.unwrap_err().starts_with("画像の縮小が途中で止まりました"));
        assert_eq!(*m.hold(), 2, "鍵は次の仕事でも使える");
        assert_eq!(guard("x", || 5), Ok(5));
    }
}
