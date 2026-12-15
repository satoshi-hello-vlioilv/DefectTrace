//! ファイルに書き出す（CSV・Excel など）。版 4.14 までのブラウザの「ダウンロード」と、保存後の「保存しました・フォルダを開く」の代わり。
//!
//! 置き場所を尋ね（既定はダウンロードのフォルダ）、書いたら知らせを出す（押すとフォルダを開いてそのファイルを選ぶ）。
//! 環境変数 DT_SAVE_DIR があれば尋ねずにそこへ書く（撮影・自己診断）。書いた物は `saved()` に残る（自己診断が確かめる）。

use gpui::{App, Global, Window};
use gpui_component::notification::Notification;
use gpui_component::WindowExt;
use std::path::{Path, PathBuf};

/// 書き出した物（この窓を開いてから。自己診断が読む）。
#[derive(Default)]
pub struct Saved(pub Vec<PathBuf>);
impl Global for Saved {}

pub fn saved(cx: &App) -> Vec<PathBuf> {
    cx.try_global::<Saved>().map(|s| s.0.clone()).unwrap_or_default()
}

/// 既定の置き場所（ダウンロードのフォルダ。無ければ作業のフォルダ）。
fn downloads() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    home.map(|h| h.join("Downloads")).filter(|p| p.is_dir()).unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

/// 名前 name で bytes を書き出す（置き場所を尋ねる）。
pub fn save_file(name: &str, bytes: Vec<u8>, window: &mut Window, cx: &mut App) {
    save_file_then(name, bytes, window, cx, |_, _, _| {});
}

/// 保存の結果（書いた場所・やめた・書けない〈訳〉）。
#[derive(Clone, Debug, PartialEq)]
pub enum SaveResult {
    Saved(PathBuf),
    Cancelled,
    Failed(String),
}

/// save_file と同じ。済んだら done に結果を渡す（小窓の中に「保存しました」を出すとき）。
pub fn save_file_then(
    name: &str,
    bytes: Vec<u8>,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(SaveResult, &mut Window, &mut App) + 'static,
) {
    if let Some(dir) = std::env::var_os("DT_SAVE_DIR") {
        let p = PathBuf::from(dir).join(name);
        let r = finish(&p, std::fs::write(&p, &bytes), window, cx);
        done(r, window, cx);
        return;
    }
    let rx = cx.prompt_for_new_path(&downloads(), Some(name));
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(p))) = rx.await else {
            let _ = handle.update(cx, |_, window, cx| done(SaveResult::Cancelled, window, cx));
            return;
        };
        let r = std::fs::write(&p, &bytes);
        let _ = handle.update(cx, |_, window, cx| {
            let r = finish(&p, r, window, cx);
            done(r, window, cx)
        });
    })
    .detach();
}

fn finish(p: &Path, r: std::io::Result<()>, window: &mut Window, cx: &mut App) -> SaveResult {
    match r {
        Ok(()) => {
            if !cx.has_global::<Saved>() {
                cx.set_global(Saved::default());
            }
            cx.global_mut::<Saved>().0.push(p.to_path_buf());
            let path = p.to_path_buf();
            let n = Notification::success(format!("保存しました: {}（押すとフォルダを開きます）", p.display()))
                .on_click(move |_, _, cx| cx.reveal_path(&path));
            window.push_notification(n, cx);
            SaveResult::Saved(p.to_path_buf())
        }
        Err(e) => {
            let why = format!("保存できません（{}）: {e}", p.display());
            window.push_notification(Notification::error(why.clone()), cx);
            SaveResult::Failed(why)
        }
    }
}
