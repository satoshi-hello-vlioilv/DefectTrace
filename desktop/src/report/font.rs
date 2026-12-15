//! 印刷・PDF の日本語の字のファイルを探す。
//!
//! 探す順: 設定 report_font → 環境変数 DT_PDF_FONT（どちらも字のファイルの場所。.ttc の中の何番目かは「場所#番号」）→
//! Windows の %WINDIR%\Fonts（游ゴシック Medium・游ゴシック・メイリオ・MS ゴシック。.ttc の中は名前で選ぶ）→
//! Linux の IPA フォント（fonts-ipafont）→ fc-match（日本語の字）。
//! 使えるのは「あ」の字がある TrueType・CFF の物（CFF2 は subsetter が部分を作れない）。印刷（GDI）は同じ字を名前（family）で選ぶ。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 読んだ字のファイル。
pub struct FontFile {
    pub path: PathBuf,
    /// .ttc の中の番号
    pub index: u32,
    /// 字の名前（GDI の CreateFontW に渡す名前と同じ。英語の名前）
    pub family: String,
    pub data: Vec<u8>,
}

/// Windows の字（ファイル・中の字の名前）。上から順に探す。
const WINDOWS: [(&str, &str); 4] =
    [("YuGothM.ttc", "Yu Gothic Medium"), ("YuGothR.ttc", "Yu Gothic"), ("meiryo.ttc", "Meiryo"), ("msgothic.ttc", "MS Gothic")];
/// Linux の IPA フォント（fonts-ipafont-gothic）
const LINUX: [&str; 2] = ["/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf", "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf"];

/// 字の名前（name の 1 番〈family〉の英語、無ければどれか）。
fn family_of(face: &ttf_parser::Face) -> String {
    let names: Vec<ttf_parser::name::Name> = face.names().into_iter().filter(|n| n.name_id == ttf_parser::name_id::FAMILY).collect();
    let english = names.iter().find(|n| n.language() == ttf_parser::Language::English_UnitedStates).and_then(|n| n.to_string());
    english.or_else(|| names.iter().find_map(|n| n.to_string())).unwrap_or_default()
}

/// 使える字か（読める・「あ」がある・CFF2 でない）。
fn usable(face: &ttf_parser::Face) -> bool {
    face.glyph_index('あ').is_some() && face.tables().cff2.is_none()
}

/// ファイルを読み、中の字を選ぶ（want: 名前が合う物。無ければ index か、使える最初の物）。
fn open(path: &Path, index: Option<u32>, want: Option<&str>) -> Option<FontFile> {
    let data = std::fs::read(path).ok()?;
    let n = ttf_parser::fonts_in_collection(&data).unwrap_or(1);
    let faces: Vec<(u32, String)> = (0..n)
        .filter(|i| index.is_none_or(|x| x == *i))
        .filter_map(|i| ttf_parser::Face::parse(&data, i).ok().filter(usable).map(|f| (i, family_of(&f))))
        .collect();
    let (i, family) = want.and_then(|w| faces.iter().find(|(_, f)| f.eq_ignore_ascii_case(w))).or(faces.first()).cloned()?;
    Some(FontFile { path: path.to_path_buf(), index: i, family, data })
}

/// 「場所#番号」を分ける。
fn split_index(s: &str) -> (PathBuf, Option<u32>) {
    match s.rsplit_once('#') {
        Some((p, i)) if i.parse::<u32>().is_ok() => (PathBuf::from(p), i.parse().ok()),
        _ => (PathBuf::from(s), None),
    }
}

/// fc-match が答える日本語の字（ファイルと番号）。
fn fc_match() -> Option<(PathBuf, u32)> {
    let out = std::process::Command::new("fc-match").args(["-f", "%{file}\n%{index}", ":lang=ja"]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut l = s.lines();
    Some((PathBuf::from(l.next()?), l.next().and_then(|i| i.trim().parse().ok()).unwrap_or(0)))
}

/// 探す（setting: 設定 report_font。空なら飛ばす）。見つからなければ、直し方を書いた言葉。
pub fn search(setting: &str) -> Result<FontFile, String> {
    let given: Vec<String> = [setting.trim().to_string(), std::env::var("DT_PDF_FONT").unwrap_or_default().trim().to_string()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    for g in &given {
        let (p, i) = split_index(g);
        if let Some(f) = open(&p, i, None) {
            return Ok(f);
        }
    }
    if let Some(dir) = std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Fonts")) {
        for (file, family) in WINDOWS {
            if let Some(f) = open(&dir.join(file), None, Some(family)) {
                return Ok(f);
            }
        }
    }
    for p in LINUX {
        if let Some(f) = open(Path::new(p), None, None) {
            return Ok(f);
        }
    }
    if let Some(f) = fc_match().and_then(|(p, i)| open(&p, Some(i), None)) {
        return Ok(f);
    }
    let tried = if given.is_empty() { String::new() } else { format!("（{} は使えません）", given.join("・")) };
    Err(format!(
        "日本語の字が見つかりません{tried}。設定の report_font か環境変数 DT_PDF_FONT に、字のファイル（.ttf・.ttc）の場所を書いてください"
    ))
}

/// 探す（1 度見つけた字は覚えておく。数十 MB の字を PDF ごとに読み直さない）。
pub fn find(setting: &str) -> Result<Arc<FontFile>, String> {
    static FOUND: Mutex<Option<(String, Arc<FontFile>)>> = Mutex::new(None);
    let key = format!("{setting}|{}", std::env::var("DT_PDF_FONT").unwrap_or_default());
    let mut m = FOUND.lock().unwrap();
    if let Some((k, f)) = m.as_ref() {
        if *k == key {
            return Ok(f.clone());
        }
    }
    let f = Arc::new(search(setting)?);
    *m = Some((key, f.clone()));
    Ok(f)
}
