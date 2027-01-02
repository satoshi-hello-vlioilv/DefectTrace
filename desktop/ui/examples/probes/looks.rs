//! 画像の一致率の場面（match-…）の舞台: 本物らしい欠陥の画像を並べた見本のロット。

use dt_core::config::Config;
use serde_json::json;
use std::path::{Path, PathBuf};

/// 一致率の場面（match-…）が開くロット: 本物らしい欠陥の画像を並べた見本（dt_core::likeness::bench::sample）。→ (設定, 作業場所, ロット)
pub fn prepare_looks(work: &Path) -> (Config, PathBuf, PathBuf) {
    let (_, home, _) = super::stage::prepare(work);
    let spots: Vec<_> = dt_core::likeness::bench::sample()
        .into_iter()
        .map(|p| xtask::fixture::Spot {
            side: p.front as i64,
            x: p.x,
            y: p.y,
            kind: p.kind,
            size: p.size,
            px: (p.image.w, p.image.h, p.image.px),
        })
        .collect();
    let root = work.join("looks");
    let lot = xtask::fixture::make_spots(&root, "2026_10_25_22_03_53", &spots);
    (Config::from_value(json!({"equipments": [{"name": "LS3", "path": root.join("LS3")}]}), &home), home, lot)
}
