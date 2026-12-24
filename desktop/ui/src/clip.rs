//! 画像のコピーと保存: 選んだ画像を、ロットの 1 行・欠陥の情報・所見と一緒の絵にして、クリップボードかファイルへ
//! （絵は dt_core::report::clip が印刷と同じ作りで描く）。Excel へ値だけを渡すときは、表（タブ区切り）で写す。
//!
//! 口は 1 つ（`run`）で、画像一覧の選びの帯・拡大の窓・Ctrl+C が同じ物を呼ぶ。

use crate::api::api;
use crate::model::{key_of, model, Item, LotModel};
use crate::views::report::Pick;
use crate::views::views;
use dt_core::report::MAX_PER_PAGE;
use gpui::{App, ClipboardItem, Image, ImageFormat, PathPromptOptions, Window};
use gpui_component::notification::Notification;
use gpui_component::WindowExt;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// すること。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// 画像と情報を 1 枚の絵にしてコピー
    Copy,
    /// 検査の画像そのまま（1 枚・原寸）をコピー
    CopyPlain,
    /// 値の表（見出し付き・タブ区切り）をコピー
    CopyValues,
    /// 画像と情報の絵を PNG で保存（2 枚以上は、フォルダへ 1 枚ずつ）
    Save,
}

/// 選んでいる画像（拡大の窓が開いていればその 1 枚・無ければ一覧で選んだ物・今の画像）。
fn targets(cx: &App) -> Vec<usize> {
    if !views(cx).viewer.read(cx).open {
        let (its, sel) = views(cx).grid.read(cx).report_targets(cx);
        if sel {
            return its;
        }
    }
    model(cx).read(cx).cur.into_iter().collect()
}

fn say(ok: bool, t: String, window: &mut Window, cx: &mut App) {
    window.push_notification(if ok { Notification::success(t) } else { Notification::error(t) }, cx);
}

pub fn run(what: Do, window: &mut Window, cx: &mut App) {
    let its = targets(cx);
    let m = model(cx).read(cx);
    let Some(lot) = m.lot.clone().filter(|_| !its.is_empty()) else {
        return say(false, "画像を選んでください".into(), window, cx);
    };
    let picks: Vec<Pick> = its.iter().filter_map(|&i| m.items.get(i)).map(Pick::from).collect();
    let n = picks.len();
    let body = |p: &[Pick], info: bool| json!({"lot": lot.path, "images": p.iter().map(Pick::json).collect::<Vec<_>>(), "info": info});
    match what {
        Do::CopyValues => {
            let (id, mk) = (crate::marks::id_of(&lot), crate::marks::marks(cx).read(cx));
            let t = values(m, &its, |it| mk.note(&id, &it.g, &it.mkey()).to_string());
            cx.write_to_clipboard(ClipboardItem::new_string(t));
            say(true, format!("{n} 枚の値をコピーしました（Excel に貼ると表になります）"), window, cx);
        }
        Do::Copy if n > MAX_PER_PAGE => say(
            false,
            format!("1 度にコピーできるのは {MAX_PER_PAGE} 枚までです（いま {n} 枚。「保存」なら何枚でも書き出せます）"),
            window,
            cx,
        ),
        Do::Copy | Do::CopyPlain => {
            let p = if what == Do::Copy { &picks[..] } else { &picks[..1] };
            let t = api(cx).send_for_bytes(cx, "/api/clip", body(p, what == Do::Copy));
            let (k, h) = (p.len(), window.window_handle());
            cx.spawn(async move |cx| {
                let r = t.await;
                let _ = h.update(cx, |_, window, cx| match r {
                    Err(e) => say(false, format!("コピーできません: {e}"), window, cx),
                    Ok(png) => {
                        if !dt_core::clipboard::set_image(&png) {
                            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png)));
                        }
                        say(true, format!("{k} 枚をコピーしました（メール・Excel などに Ctrl+V で貼れます）"), window, cx);
                    }
                });
            })
            .detach();
        }
        Do::Save => {
            let jobs: Vec<(String, Value)> =
                its.iter().zip(&picks).map(|(&i, p)| (file_name(m, i), body(std::slice::from_ref(p), true))).collect();
            save(jobs, window, cx)
        }
    }
}

/// 保存の名前: 設備_日時_欠陥No（無ければ画像の名前）.png
fn file_name(m: &LotModel, i: usize) -> String {
    let (Some(l), Some(it)) = (&m.lot, m.items.get(i)) else { return "image.png".into() };
    let what = match m.imap.get(&it.mkey()).map(|d| key_of(&d["no"])).filter(|s| !s.is_empty() && s != "null") {
        Some(no) => format!("No{no}"),
        None => String::new(),
    };
    let stem = it.name.rsplit_once('.').map_or(it.name.as_str(), |x| x.0);
    clean(
        &[l.eq.as_str(), &l.name, &what, &format!("{}-{stem}", it.cab)]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("_"),
    ) + ".png"
}

/// ファイルの名前に使えない字を外す。
fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect()
}

/// 値の表: 見出し（設備・日時・欠陥No・分類・面・表示項目…・所見）と、画像ごとの行。
fn values(m: &LotModel, its: &[usize], note: impl Fn(&Item) -> String) -> String {
    let text = |v: &Value| match v {
        Value::String(s) => s.replace(['\t', '\n', '\r'], " "),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let mut head: Vec<String> = ["設備", "作業日時", "画像", "欠陥No", "分類", "面"].map(String::from).to_vec();
    head.extend(m.card.iter().map(|c| text(&c["label"])));
    head.push("所見".into());
    let mut rows = vec![head.join("\t")];
    let (eq, at) = m.lot.as_ref().map(|l| (l.eq.clone(), format!("{} {}", l.date(), l.time()))).unwrap_or_default();
    for it in its.iter().filter_map(|&i| m.items.get(i)) {
        let d = m.imap.get(&it.mkey()).cloned().unwrap_or(Value::Null);
        let mut r = vec![eq.clone(), at.clone(), it.mkey(), text(&d["no"]), text(&d["kname"]), text(&d["sname"])];
        r.extend((0..m.card.len()).map(|i| text(&d["vals"][i])));
        r.push(text(&Value::String(note(it))));
        rows.push(r.join("\t"));
    }
    rows.join("\r\n") + "\r\n"
}

/// 絵を作って書く。1 枚は名前を付けて保存、2 枚以上はフォルダを選んで 1 枚ずつ。
fn save(jobs: Vec<(String, Value)>, window: &mut Window, cx: &mut App) {
    let h = window.window_handle();
    let a = api(cx);
    if let [(name, body)] = &jobs[..] {
        let (name, t) = (name.clone(), a.send_for_bytes(cx, "/api/clip", body.clone()));
        cx.spawn(async move |cx| {
            let r = t.await;
            let _ = h.update(cx, |_, window, cx| match r {
                Ok(png) => crate::save::save_file(&name, png, window, cx),
                Err(e) => say(false, format!("保存できません: {e}"), window, cx),
            });
        })
        .detach();
        return;
    }
    let fixed = std::env::var_os("DT_SAVE_DIR").map(PathBuf::from);
    let ask = fixed.is_none().then(|| {
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("このフォルダに保存".into()),
        })
    });
    cx.spawn(async move |cx| {
        let dir = match ask {
            Some(rx) => match rx.await {
                Ok(Ok(Some(p))) => p.into_iter().next(),
                _ => None,
            },
            None => fixed,
        };
        let Some(dir) = dir else { return };
        let n = jobs.len();
        let mut last = None;
        for (i, (name, body)) in jobs.into_iter().enumerate() {
            let t = cx.update(|cx| {
                model(cx).update(cx, |m, cx| m.set_status(format!("画像を保存しています {} / {n}", i + 1), false, cx));
                a.send_for_bytes(cx, "/api/clip", body)
            });
            let r = match t.await {
                Ok(png) => write_new(&dir, &name, &png).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            match r {
                Ok(p) => last = Some(p),
                Err(e) => {
                    let t = format!("{i} / {n} 枚まで保存しました。{name} を保存できません: {e}");
                    let _ = h.update(cx, |_, window, cx| {
                        model(cx).update(cx, |m, cx| m.set_status(t.clone(), true, cx));
                        say(false, t, window, cx)
                    });
                    return;
                }
            }
        }
        let _ = h.update(cx, |_, window, cx| {
            let t = format!("{n} 枚を保存しました: {}", dir.display());
            model(cx).update(cx, |m, cx| m.set_status(t.clone(), false, cx));
            let n = Notification::success(format!("{t}（押すとフォルダを開きます）")).on_click(move |_, _, cx| {
                if let Some(p) = &last {
                    cx.reveal_path(p)
                }
            });
            window.push_notification(n, cx);
        });
    })
    .detach();
}

/// 同じ名前があれば番号を足す（前に保存した物を黙って上書きしない）。
fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let stem = name.strip_suffix(".png").unwrap_or(name);
    for i in 1..1000 {
        let p = dir.join(if i == 1 { name.to_string() } else { format!("{stem} ({i}).png") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                std::io::Write::write_all(&mut f, bytes)?;
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("同じ名前のファイルが多すぎます"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Lot;

    fn sample() -> LotModel {
        let mut m = LotModel::new();
        m.lot = Some(Lot::from_path("/x/2026_10_25_22_03_53", "LS/3"));
        m.items = (0..2).map(|i| Item { g: "img".into(), cab: "0000".into(), name: format!("{i}.bmp"), rank: 0 }).collect();
        m.card = vec![json!({"id": "a", "label": "幅"})];
        m.imap.insert("0000/0.bmp".into(), json!({"no": 12, "kname": "穴", "sname": "表面", "vals": ["1.2\t3"]}));
        m
    }

    #[test]
    fn values_make_a_table() {
        let t = values(&sample(), &[0, 1], |it| if it.name == "0.bmp" { "穴\nあり".into() } else { String::new() });
        let rows: Vec<Vec<&str>> = t.strip_suffix("\r\n").unwrap().split("\r\n").map(|r| r.split('\t').collect()).collect();
        assert_eq!(rows[0], ["設備", "作業日時", "画像", "欠陥No", "分類", "面", "幅", "所見"]);
        assert_eq!(rows[1], ["LS/3", "2026/10/25 22:03:53", "0000/0.bmp", "12", "穴", "表面", "1.2 3", "穴 あり"]);
        assert!(rows.iter().all(|r| r.len() == 8), "対応の無い画像も列をそろえる");
    }

    #[test]
    fn names_can_be_files_and_never_overwrite() {
        let m = sample();
        assert_eq!(file_name(&m, 0), "LS_3_2026_10_25_22_03_53_No12_0000-0.png");
        assert_eq!(file_name(&m, 1), "LS_3_2026_10_25_22_03_53_0000-1.png");
        let d = std::env::temp_dir().join(format!("dt-clip-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (write_new(&d, "x.png", b"1").unwrap(), write_new(&d, "x.png", b"2").unwrap());
        assert_eq!((std::fs::read(a).unwrap(), std::fs::read(b).unwrap()), (b"1".to_vec(), b"2".to_vec()));
        let _ = std::fs::remove_dir_all(&d);
    }
}
