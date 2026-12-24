//! 共有の置き場の一覧 1 つ（{schema, <key>: [{…}, …]}）。だれでも読み書きし、共有から消えてもこの PC の写しで続ける。
//! 共有のフィルタ（filters.rs）と共有の仕分けグループ（app.rs の classes）が使う。
//!
//! 書くときは、書く直前に読み直して 1 つだけ入れ替える（ほかの人が同じ時に保存した物を消さない）。書くのは一時ファイルからの置き換え。

use crate::keep;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// ほかの PC の鍵を待つ長さ
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// 置いた鍵（放すと消す）
pub struct Lock(Option<PathBuf>);

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub struct Shelf<'a> {
    pub file: PathBuf,
    /// 一覧の鍵（"filters"・"groups"）
    pub key: &'a str,
    /// 呼び名（「共有のフィルタ」）と、無くなったときの戻し方
    pub what: &'static str,
    pub fix: &'a str,
    /// この PC の写し
    pub copy: PathBuf,
}

impl Shelf<'_> {
    fn list(&self, v: &Value) -> Vec<Value> {
        v[self.key].as_array().cloned().unwrap_or_default()
    }

    /// 読む。無くなっていたら、この PC の写しで続け、次の保存で共有へ戻す（消すときもファイルは残るので、無いのは事故）。
    pub fn read(&self) -> Result<Vec<Value>, String> {
        let f = &self.file;
        match std::fs::read(f) {
            Ok(b) => {
                let v = keep::parse(&b)
                    .map_err(|e| e.to_string())
                    .and_then(|v| keep::objects(&v[self.key]).map(|()| v))
                    .map_err(|e| format!("{}: 形が違います（{e}）", f.display()))?;
                keep::back(f);
                // at: 写した元（置き場を変えたら、前の置き場の物を持ち込まない）
                let mut mine = json!({"at": f});
                mine[self.key] = v[self.key].clone();
                if keep::read_json(&self.copy).as_ref() != Some(&mine) {
                    let _ = keep::write_json(&self.copy, &mine);
                }
                Ok(self.list(&v))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let had = keep::read_json(&self.copy).filter(|v| v["at"] == json!(f)).map(|v| self.list(&v)).unwrap_or_default();
                if !had.is_empty() && f.parent().is_some_and(keep::reachable) {
                    keep::gone(self.what, f, &self.copy, self.fix);
                }
                Ok(had)
            }
            Err(e) => Err(format!("{}: 読めません（{e}）", f.display())),
        }
    }

    /// 読んで直して書く間、ほかの PC に待ってもらう（隣に置く鍵のファイル。放すと消える）。
    /// 直しは 1 秒もかからないので、LOCK_WAIT 待っても消えない鍵は、途中で止まった PC の忘れ物として破る。
    pub fn lock(&self) -> Lock {
        let p = self.file.with_extension("lock");
        let end = Instant::now() + LOCK_WAIT;
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
                Ok(_) => return Lock(Some(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if Instant::now() >= end {
                        let _ = std::fs::remove_file(&p);
                        return Lock(None);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                // 鍵を置けない（フォルダが無い・書けない）: 書くときに分かる
                Err(_) => return Lock(None),
            }
        }
    }

    pub fn write(&self, list: &[Value]) -> Result<(), String> {
        let mut v = json!({"schema": 1});
        v[self.key] = json!(list);
        keep::write_json(&self.file, &v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_makes_others_wait_and_is_gone_when_done() {
        let d = std::env::temp_dir().join(format!("dt-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let shelf = || Shelf { file: d.join("a.json"), key: "groups", what: "試し", fix: "", copy: d.join("copy.json") };
        // 読んで 1 つ足して書くのを、8 本が同時に（PC ごとに別の Shelf）
        std::thread::scope(|s| {
            for i in 0..8 {
                let sh = shelf();
                s.spawn(move || {
                    let _l = sh.lock();
                    let mut v = sh.read().unwrap();
                    v.push(json!({"id": i}));
                    std::thread::sleep(Duration::from_millis(5));
                    sh.write(&v).unwrap();
                });
            }
        });
        assert_eq!(shelf().read().unwrap().len(), 8);
        assert!(!d.join("a.lock").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
