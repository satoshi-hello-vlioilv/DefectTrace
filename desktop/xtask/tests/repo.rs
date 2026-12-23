//! 版の管理（program/app/version.json・配る物の要約）。版を上げずにプログラムを変えて配ることを止める。

use std::collections::HashSet;
use xtask::version::{self, read, release_digest, release_files, version_key};

const HOW: &str =
    "program/app/version.json の version を上げて changelog の先頭に 1 件足し、`cd desktop && cargo xtask release` で記録してください\
                   （まだ配っていない版を直しただけなら `cargo xtask release --amend`）。";

#[test]
fn changelog_head_is_the_app_version() {
    let v = read(&version::program()).unwrap();
    assert!(version_key(&v.version).is_some() && v.version.split('.').count() == 3, "版は 大.中.小: {}", v.version);
    assert_eq!(v.changelog[0].version, v.version, "changelog の先頭にいまの版の 1 件を足してください");
}

#[test]
fn changelog_is_newest_first_and_filled() {
    let v = read(&version::program()).unwrap();
    let keys: Vec<_> = v.changelog.iter().map(|e| version_key(&e.version).unwrap_or_else(|| panic!("版の形: {}", e.version))).collect();
    assert!(keys.windows(2).all(|w| w[0] > w[1]), "新しい版を上に・同じ版を 2 つ書かない");
    let dates: Vec<_> = v
        .changelog
        .iter()
        .map(|e| chrono::NaiveDate::parse_from_str(&e.date, "%Y-%m-%d").unwrap_or_else(|_| panic!("日付の形: {}", e.date)))
        .collect();
    assert!(dates.windows(2).all(|w| w[0] >= w[1]), "日付も新しい順");
    for e in &v.changelog {
        assert!(!e.notes.is_empty() && e.notes.iter().all(|n| !n.trim().is_empty()), "{} の notes", e.version);
    }
}

#[test]
fn program_matches_the_recorded_release() {
    let p = version::program();
    let v = read(&p).unwrap();
    assert_eq!(v.release.version, v.version, "版 {} がまだ記録されていません。{HOW}", v.version);
    assert_eq!(v.release.digest, release_digest(&p), "版 {} を記録したあとにプログラムが変わっています。{HOW}", v.version);
}

#[test]
fn digest_covers_what_is_shipped() {
    let files: HashSet<String> = release_files(&version::program()).into_keys().collect();
    assert!(!files.contains(version::VERSION_FILE), "release を書くと要約が変わってしまう");
    assert!(files.contains("app/static/index.html") && files.contains("config/config.json"));
    assert!(
        !files.iter().any(|k| k.starts_with("tests/") || k.starts_with("docs/") || k.starts_with("tools/") || k.ends_with(".md")),
        "説明・試験・道具は含めない"
    );
}

/// 窓（desktop/ の中身と desktop/ui の画面・exe）の版はアプリの版と同じ（窓の版と中身の版がずれない）。
#[test]
fn desktop_has_the_same_version() {
    let want = read(&version::program()).unwrap().version;
    let desktop = version::repo().join("desktop");
    let of = |toml: &str| {
        let text = std::fs::read_to_string(desktop.join(toml)).unwrap();
        text.lines().find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"').map(str::to_string)).unwrap()
    };
    assert_eq!(
        (of("Cargo.toml"), of("ui/Cargo.toml")),
        (want.clone(), want),
        "desktop/Cargo.toml と desktop/ui/Cargo.toml の version をアプリの版に合わせてください"
    );
}

/// 配る版が panic を巻き戻す作りであること（abort だと、1 つの仕事の異常終了を src/guard.rs で受け止められず、窓ごと落ちる）。
#[test]
fn release_build_unwinds() {
    let text = std::fs::read_to_string(version::repo().join("desktop/Cargo.toml")).unwrap();
    let on = |l: &str| l.split('#').next().unwrap().replace(' ', "").starts_with("panic=\"abort\"");
    assert!(!text.lines().any(on), "Cargo.toml の profile に panic = \"abort\" を書かない");
}
