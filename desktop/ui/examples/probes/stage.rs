//! 撮影と測りの道具が共に使う舞台: 試験のロット・データ元・使用状況の見本と、窓だけが答えること（更新・配布・ショートカット）の作り物の答え。

use dt_core::app::{App as Core, Reply};
use dt_core::config::Config;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 撮るときの窓の答え（ui-harness.mjs の FAKE と同じ）。
pub const FAKE: &str = include_str!("../fake.json");
/// 撮るときに開くロット（試験のロットの中の場所）。
pub const LOT: &str = "LS3/2026/2026_10/2026_10_25/2026_10_25_22_03_53";

pub struct ShootBackend {
    pub core: Arc<Core>,
    pub fake: Value,
    pub version: String,
}

impl dt_ui::Backend for ShootBackend {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        let f = &self.fake;
        match (method, path) {
            ("GET", "/__desktop/info") => {
                let mut o = json!({"version": self.version, "shell_version": self.version, "installed": false});
                if let (Some(a), Some(b)) = (o.as_object_mut(), f["info"].as_object()) {
                    a.extend(b.clone());
                }
                Reply::json(&o)
            }
            ("GET", "/__desktop/update") => Reply::json(&f["update"]),
            ("GET", "/__desktop/install") => Reply::json(&f["install"]),
            ("GET", "/__desktop/release") => Reply::json(&f["release"]),
            (_, p) if p.starts_with("/__desktop/") => Reply::json(&json!({"ok": true})),
            _ => self.core.handle(method, path, query, body).unwrap_or_else(|| Reply::error(404, "知らない問い合わせです")),
        }
    }
}

/// 試験のロットと設定・使用状況の見本を作る。→ (設定, 作業場所, ロット)
pub fn prepare(work: &Path) -> (Config, PathBuf, PathBuf) {
    let fx = work.join("fx");
    if !fx.join("LS3").exists() {
        xtask::fixture::golden_tree(&fx);
    }
    let home = work.join("home");
    let shared = work.join("shared");
    seed_presence(&shared.join("presence"));
    // 品質異常の見本（共有の品質データに当たる .sqlite3。手元へ写して引く流れも本物と同じ）
    let quality = shared.join("quality.sqlite3");
    if !quality.exists() {
        let _ = std::fs::create_dir_all(&shared);
        dt_core::quality::sample::write(&quality, 320, chrono::Local::now().date_naive()).expect("品質データの見本");
    }
    // 作業実績の見本（設備ごとの Parquet 38 ファイル）と、工程のまとまり（全 PC の初期値として共有に置く）
    let works = shared.join("実績");
    if !works.exists() {
        dt_core::quality::sample::write_work(&works).expect("作業実績の見本");
        let groups: Vec<Value> =
            dt_core::quality::sample::PLANT.iter().map(|(n, es)| json!({"name": n, "equips": es.join("、")})).collect();
        let list = json!({"sources": [
            {"key": "quality", "name": "品質データ", "role": "quality", "place": quality},
            {"key": "work", "name": "作業実績", "role": "work", "place": works, "pattern": "実績_*", "groups": groups},
        ]});
        std::fs::write(shared.join("sources.json"), list.to_string()).expect("データ元の見本");
    }
    let cfg = json!({
        "quality": {"source": quality, "work_folder": works},
        "equipments": [{"name": "LS3", "path": fx.join("LS3")}, {"name": "DL2", "path": fx.join("DL2")}],
        "filters_shared_dir": shared,
    });
    (Config::from_value(cfg, &home), home, fx.join(LOT))
}

/// 使用状況の見本: 6 台の PC（要更新 2・開発者 1・使っていない PC を含む）の記録（形は dt_core::presence。ui-harness.mjs の seedPresence と同じ）。
fn seed_presence(dir: &Path) {
    let now = chrono::Local::now();
    let at = |min_ago: i64| (now - chrono::Duration::minutes(min_ago)).format("%Y-%m-%dT%H:%M:%S").to_string();
    let w = |f: PathBuf, v: Value| {
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, v.to_string()).unwrap();
    };
    let pcs = [
        ("検査PC-03", "tanaka", "4.5.0", 2880, false),
        ("仕上PC-11", "suzuki", "4.5.0", 0, false),
        ("開発PC", "maint", "4.7.0", 0, true),
        ("検査PC-01", "ito", "4.6.0", 0, false),
        ("事務PC-02", "kato", "4.6.0", 180, false),
        ("検査PC-05", "yamada", "4.6.0", 7200, false),
    ];
    for (i, (pc, login, version, min_ago, developer)) in pcs.into_iter().enumerate() {
        let key = format!("{pc}@{login}");
        let last = at(min_ago);
        if min_ago == 0 {
            w(
                dir.join("now").join(format!("{key}.json")),
                json!({"key": key, "login": login, "pc": pc, "version": version, "developer": developer, "since": at(40), "at": last, "left": false}),
            );
        }
        w(
            dir.join("history").join(format!("{key}.json")),
            json!({"key": key, "login": login, "pc": pc, "firstAt": at(60 * 24 * 20), "lastAt": last, "sessions": 5 + i * 4, "totalSec": 3600 * (2 + i * 5),
                   "version": version, "versions": {version: last}, "developer": developer}),
        );
        let ss: Vec<Value> = (0..6)
            .map(|d| {
                let st = now - chrono::Duration::minutes(min_ago + d * 1440 + 50);
                let v = if d > 2 && !developer { "4.4.1" } else { version };
                json!({"start": st.format("%Y-%m-%dT%H:%M:%S").to_string(), "end": (st + chrono::Duration::seconds(2400)).format("%Y-%m-%dT%H:%M:%S").to_string(),
                       "sec": 2400 + d * 300, "version": v})
            })
            .collect();
        let m = ss[0]["start"].as_str().unwrap()[..7].to_string();
        let mine: Vec<Value> = ss.into_iter().filter(|s| s["start"].as_str().unwrap().starts_with(&m)).collect();
        w(dir.join("sessions").join(&key).join(format!("{m}.json")), json!({"key": key, "login": login, "pc": pc, "sessions": mine}));
    }
    w(dir.join("nudge").join("検査PC-03@tanaka.json"), json!({"key": "検査PC-03@tanaka", "version": "4.6.0", "by": "maint", "at": at(30)}));
}
