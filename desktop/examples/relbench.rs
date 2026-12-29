//! 配布の置き場の速さを測る: 版の一覧をたどる・配る版を選ぶ。
//!
//!     cargo build --example relbench && target/debug/examples/relbench make <フォルダ>
//!     strace -f -qq -o /dev/null -e trace=openat,statx,rename -e inject=openat,statx,rename:delay_enter=15000 \
//!       target/debug/examples/relbench run <フォルダ>
//!
//! make は、置き場に似せた物（ほかのアプリ 5 つと合わせて 6 つ・版は 12 ずつ・この アプリの ZIP は 24 MB）を作る。
//! run は時間を出す。共有フォルダの遅さは、ファイルの往復 1 回ごとの待ち（strace の delay_enter。上は 15 ms）で作る。

use dt_core::distribute::{set_distributed, view, Who};
use dt_core::release::{self, MARKER};
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

const ID: &str = "bench.app";
const APPS: usize = 6;
const VERSIONS: usize = 12;
const EXE_BYTES: usize = 24 << 20;

fn make(root: &Path) {
    // 圧縮の効かない中身（配る exe と同じくらいの大きさ）
    let mut x = 1u32;
    let exe: Vec<u8> = (0..EXE_BYTES).map(|_| (x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223), (x >> 24) as u8).1).collect();
    let zip = root.join("a.zip");
    std::fs::create_dir_all(root).unwrap();
    let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in [("D/program/app/static/index.html", &b"x"[..]), ("D/App.exe", &exe)] {
        z.start_file(name, opt).unwrap();
        z.write_all(body).unwrap();
    }
    z.finish().unwrap();
    let sha = dt_core::update::sha256_file(&zip).unwrap();
    for app in 0..APPS {
        for v in 0..VERSIONS {
            let (id, ver) = (if app == 0 { ID.to_string() } else { format!("other.{app}") }, format!("1.{v}.0"));
            let dir = root.join("Releases").join(format!("App{app}")).join("versions").join(&ver);
            std::fs::create_dir_all(&dir).unwrap();
            let rel = json!({"schema": 1, "app_id": id, "name": format!("App{app}"), "version": ver, "zip": "a.zip", "sha256": sha, "exe": "App.exe", "bytes": 1});
            std::fs::write(dir.join(MARKER), rel.to_string()).unwrap();
            if app == 0 {
                std::fs::hard_link(&zip, dir.join("a.zip")).unwrap();
            }
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (what, root) = (a.get(1).expect("make か run"), Path::new(a.get(2).expect("フォルダ")));
    if what == "make" {
        return make(root);
    }
    let rels = root.join("Releases");
    let time = |label: &str, f: &dyn Fn()| {
        let t = Instant::now();
        f();
        println!("{label}\t{} ms", t.elapsed().as_millis());
    };
    time("一覧をたどる", &|| {
        let v = view(&rels, false, "", ID, "App0", json!({}));
        assert_eq!(v["versions"].as_array().unwrap().len(), VERSIONS);
    });
    time("配る版を選ぶ", &|| {
        set_distributed(&rels, "1.3.0", ID, &Who::default(), &|_, _, _| {}).unwrap();
    });
    assert_eq!(release::scan(&rels, ID).distribute.unwrap().version, "1.3.0");
}
