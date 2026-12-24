//! 印刷・PDF（dt_core::report）の試験。試験のロット（xtask の fixture。画像 16 枚・表裏の画像）で、
//! 紙面（ページ数・置き場が紙からはみ出さない・重ならない・字が枠に入る・画面と同じ項目）と、PDF（壊れていない・字が部分だけ埋まっている・
//! ToUnicode・画像の数）を確かめる。poppler（pdftotext・pdftoppm・pdffonts）があれば、PDF を字と絵にして確かめる（道具ごとに、無い箱では飛ばす）。
//! 環境変数 DT_REPORT_SAMPLE に場所を書くと、見本の PDF と絵（PNG）をそこへ置く（目で見て確かめる用）。

use dt_core::app::App;
use dt_core::config::Config;
use dt_core::report::{self, text_w, Item};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// 試験のロット（96×72 より大きい画像で、紙の上で見える物）を作り、開いて縮小画像まで待つ。
fn open(name: &str) -> (PathBuf, std::sync::Arc<App>, String) {
    let root = std::env::temp_dir().join(format!("dt-report-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let lot = xtask::fixture::make_ls3(&root, "2026_10_25_22_03_53", 2, 8, 320, 240, true);
    let lot = lot.display().to_string();
    let cfg = Config::from_value(
        json!({"workers": 2, "equipments": [{"name": "LS3", "path": root.join("LS3").display().to_string()}]}),
        &root.join("_home"),
    );
    let app = App::new(cfg, None);
    app.handle("POST", "/api/open", "", &serde_json::to_vec(&json!({"lot": lot})).unwrap()).unwrap();
    let job = app.images.job(Path::new(&lot), false).unwrap();
    for _ in 0..1000 {
        if job.status(false)["finished"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    (root, app, lot)
}

/// 画像の鍵（欠陥データのある物を先に、名前の順）。
fn keys(app: &App, lot: &str) -> Vec<String> {
    let r = app.handle("GET", "/api/imgmap", &format!("lot={}&g=img", enc(lot)), &[]).unwrap();
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    let mut k: Vec<String> = v["map"].as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

fn post(app: &App, path: &str, b: &Value) -> dt_core::app::Reply {
    app.handle("POST", path, "", &serde_json::to_vec(b).unwrap()).unwrap()
}

/// 字の置き場（揃えを当てた、見積もりの幅の箱）。
fn text_box(it: &Item) -> Option<(f32, f32, f32, f32, &str)> {
    match it {
        Item::Text { x, y, w, size, text, align, .. } => {
            let tw = text_w(text, *size);
            let x0 = match align {
                report::Align::Left => *x,
                report::Align::Center => x + (w - tw) / 2.0,
                report::Align::Right => x + w - tw,
            };
            Some((x0, *y, tw, *size, text))
        }
        _ => None,
    }
}

fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    const E: f32 = 0.01;
    a.0 + E < b.0 + b.2 && b.0 + E < a.0 + a.2 && a.1 + E < b.1 + b.3 && b.1 + E < a.1 + a.3
}

/// 紙面の決まり: 紙からはみ出さない（余白の内）・字が枠に入る・字どうし・画像どうし・字と画像が重ならない。
fn check_doc(doc: &report::Doc) -> Vec<String> {
    let mut bad = vec![];
    let (pw, ph) = (doc.paper.w, doc.paper.h);
    let inside = |x: f32, y: f32, w: f32, h: f32| x >= 9.99 && y >= 9.99 && x + w <= pw - 9.99 && y + h <= ph - 9.99;
    for (pi, p) in doc.pages.iter().enumerate() {
        let mut texts = vec![];
        let mut imgs = vec![];
        for it in &p.items {
            match it {
                Item::Text { x, w, text, .. } => {
                    let (tx, ty, tw, th, _) = text_box(it).unwrap();
                    if tw > w + 0.01 {
                        bad.push(format!("{}ページ: 字が枠に入らない {text:?}（{tw:.1} > {w:.1}）", pi + 1));
                    }
                    if !inside(*x, ty, *w, th) {
                        bad.push(format!("{}ページ: 字が紙からはみ出す {text:?}", pi + 1));
                    }
                    texts.push((tx, ty, tw, th, text.clone()));
                }
                Item::Image { x, y, w, h, .. } => {
                    if !inside(*x, *y, *w, *h) {
                        bad.push(format!("{}ページ: 画像が紙からはみ出す", pi + 1));
                    }
                    imgs.push((*x, *y, *w, *h));
                }
                Item::Rect { x, y, w, h, .. } if !inside(*x, *y, *w, *h) => bad.push(format!("{}ページ: 枠が紙からはみ出す", pi + 1)),
                Item::Line { x1, y1, x2, y2, .. } if !inside(x1.min(*x2), y1.min(*y2), (x2 - x1).abs(), (y2 - y1).abs()) => {
                    bad.push(format!("{}ページ: 線が紙からはみ出す", pi + 1))
                }
                _ => {}
            }
        }
        for (i, a) in texts.iter().enumerate() {
            for b in &texts[i + 1..] {
                if overlap((a.0, a.1, a.2, a.3), (b.0, b.1, b.2, b.3)) {
                    bad.push(format!("{}ページ: 字が重なる {:?} と {:?}", pi + 1, a.4, b.4));
                }
            }
            for m in &imgs {
                if overlap((a.0, a.1, a.2, a.3), *m) {
                    bad.push(format!("{}ページ: 字が画像に重なる {:?}", pi + 1, a.4));
                }
            }
        }
        for (i, a) in imgs.iter().enumerate() {
            for b in &imgs[i + 1..] {
                if overlap(*a, *b) {
                    bad.push(format!("{}ページ: 画像が重なる", pi + 1));
                }
            }
        }
    }
    bad
}

fn page_texts(doc: &report::Doc, page: usize) -> Vec<&str> {
    doc.pages[page]
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn has(cmd: &str) -> bool {
    Command::new(cmd).arg("-v").output().is_ok()
}

#[test]
fn the_paper_is_laid_out_without_overflow_or_overlap() {
    let (root, app, lot) = open("layout");
    let ks = keys(&app, &lot);
    assert!(ks.len() >= 10, "{ks:?}");
    let pick: Vec<&String> = ks.iter().take(10).collect();
    // 紙のロットは、フォルダの名前でなくロットNo（条件の XML。画面のロット情報の「ロットNo」と同じ）
    let info: Value = serde_json::from_slice(&app.handle("GET", "/api/info", &format!("lot={}", enc(&lot)), &[]).unwrap().body).unwrap();
    let lotno = report::lot_no(&info).expect("試験のロットにロットNo がある");
    let folder = Path::new(&lot).file_name().unwrap().to_string_lossy().into_owned();
    assert_ne!(lotno, folder);
    // 用紙・向き・1 枚の数・情報の行のあり／なしの組を全部
    for (paper, landscape, per, info) in [
        ("A4", false, 1, true),
        ("A4", false, 2, true),
        ("A4", false, 4, true),
        ("A4", true, 4, true),
        ("A4", false, 6, false),
        ("A4", true, 8, true),
        ("A3", false, 8, true),
        ("A3", true, 12, true),
        ("A4", false, 24, true),
    ] {
        let b = json!({"lot": lot, "images": pick, "paper": paper, "landscape": landscape, "per_page": per, "info": info,
                       "title": "外観検査 欠陥画像の記録", "note": "書き込みの 1 行目\n2 行目: 長い書き込みは折り返す。".repeat(3)});
        let r = post(&app, "/api/report/layout", &b);
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        let doc = report::layout(&report::gather(&app, &b).unwrap_or_else(|e| panic!("{e:?}")));
        let what = format!("{paper} {} {per} 枚 情報{}", if landscape { "横" } else { "縦" }, if info { "あり" } else { "なし" });
        assert_eq!(doc.pages.len(), pick.len().div_ceil(per), "{what}: ページ数");
        assert_eq!(v["pages"].as_array().unwrap().len(), doc.pages.len(), "{what}: JSON も同じ紙面");
        let bad = check_doc(&doc);
        assert!(bad.is_empty(), "{what}:\n{}", bad.join("\n"));
        let n_img: usize = doc.pages.iter().map(|p| p.items.iter().filter(|i| matches!(i, Item::Image { .. })).count()).sum();
        assert_eq!(n_img, pick.len(), "{what}: 画像の数");
        // どのページにも頭（題・ロット・基本情報）と下の帯（ページ番号）
        for pi in 0..doc.pages.len() {
            let t = page_texts(&doc, pi);
            assert!(t.contains(&"外観検査 欠陥画像の記録"), "{what}: 題 {t:?}");
            assert!(t.contains(&format!("ロット {lotno}").as_str()), "{what}: 右上のロット（ロットNo） {t:?}");
            assert!(t.iter().any(|s| s.ends_with(&format!("ロット {lotno}"))), "{what}: 下の帯のロット（ロットNo）");
            assert!(!t.iter().any(|s| s.contains(&folder)), "{what}: フォルダの名前は出さない");
            for label in ["設備", "作業日時", "ロットNo", "材質", "検査長(m)", "欠陥数", "検査開始日時"] {
                assert!(t.contains(&label), "{what}: 基本情報の {label} {t:?}");
            }
            assert!(t.contains(&"LS3"), "{what}: 設備の名前");
            assert!(t.contains(&format!("{} / {}", pi + 1, doc.pages.len()).as_str()), "{what}: ページ番号");
            assert!(t.iter().any(|s| s.starts_with("欠陥No:")), "{what}: 画像の題");
            assert_eq!(t.contains(&"面積(mm²)"), info, "{what}: 情報の行（カードの表示項目）");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn values_are_written_like_the_screen() {
    let (root, app, lot) = open("values");
    let ks = keys(&app, &lot);
    // カードの値（画面のカードと同じ /api/imgmap の vals に、表示項目の書式を当てた物）
    let imap: Value =
        serde_json::from_slice(&app.handle("GET", "/api/imgmap", &format!("lot={}&g=img", enc(&lot)), &[]).unwrap().body).unwrap();
    let card = &imap["map"][&ks[0]];
    let b = json!({"lot": lot, "images": [ks[0]], "per_page": 1});
    let inp = report::gather(&app, &b).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(inp.cells[0].title, format!("欠陥No:{}", card["no"]));
    assert_eq!(inp.cells[0].kind.as_ref().unwrap().0, card["kname"].as_str().unwrap());
    assert_eq!(inp.cells[0].side.as_ref().unwrap().0, card["sname"].as_str().unwrap());
    let labels: Vec<&str> = imap["card"].as_array().unwrap().iter().map(|c| c["label"].as_str().unwrap()).collect();
    let got: Vec<&str> = inp.cells[0].rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(got, labels, "カードと同じ項目・同じ順");
    for (i, (_, v)) in inp.cells[0].rows.iter().enumerate() {
        assert_eq!(v, card["vals"][i].as_str().unwrap_or(""), "書式の無い項目は画面の値のまま");
    }
    // 数の書式を付けると、画面の札と同じ字（dt_core::pins::value_text → numfmt）
    let id = imap["card"][0]["id"].as_str().unwrap().to_string();
    let r = app.handle("PATCH", &format!("/api/pins/{id}"), "", &serde_json::to_vec(&json!({"fmt": "0.0000"})).unwrap()).unwrap();
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let inp = report::gather(&app, &b).unwrap();
    let n = card["nums"][0].as_f64().unwrap();
    assert_eq!(inp.cells[0].rows[0].1, dt_core::numfmt::text(n, "0.0000"));
    // ロット情報の値（サマリ → ロット情報）
    let info: Value = serde_json::from_slice(&app.handle("GET", "/api/info", &format!("lot={}", enc(&lot)), &[]).unwrap().body).unwrap();
    let want: Vec<String> = info["pinned"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["place"] == "summary")
        .map(|p| p["label"].as_str().unwrap().to_string())
        .collect();
    let heads: Vec<&String> = inp.head.iter().map(|h| &h.0).collect();
    assert_eq!(heads[2..2 + want.len()].iter().map(|s| s.as_str()).collect::<Vec<_>>(), want, "設備・作業日時の次にサマリ");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bad_bodies_are_refused() {
    let (root, app, lot) = open("bad");
    assert_eq!(post(&app, "/api/report/layout", &json!({"images": []})).status, 400);
    assert_eq!(post(&app, "/api/report/layout", &json!({"lot": lot, "images": ["../x"]})).status, 400);
    assert_eq!(app.handle("GET", "/api/report/layout", "", &[]).unwrap().status, 405);
    // 画像が無くても 1 枚（頭と「画像を選んでいません」）
    let r = post(&app, "/api/report/layout", &json!({"lot": lot, "images": []}));
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(v["pages"].as_array().unwrap().len(), 1);
    // 無い画像は「画像を読めません」の枠
    let doc = report::layout(&report::gather(&app, &json!({"lot": lot, "images": ["0001/none.bmp"]})).unwrap());
    assert!(page_texts(&doc, 0).contains(&"画像を読めません"));
    #[cfg(not(windows))]
    {
        let r = post(&app, "/api/report/print", &json!({"lot": lot, "images": []}));
        assert_eq!(r.status, 501);
        assert!(String::from_utf8_lossy(&r.body).contains("PDF に保存してください"));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_pdf_embeds_a_subset_font_and_the_images() {
    if let Err(e) = report::font::search("") {
        eprintln!("日本語の字が無い箱なので飛ばす: {e}");
        return;
    }
    let (root, app, lot) = open("pdf");
    let ks = keys(&app, &lot);
    let pick: Vec<&String> = ks.iter().take(10).collect();
    let b = json!({"lot": lot, "images": pick, "per_page": 4, "title": "欠陥画像の記録", "note": "ロールの端の線状の欠陥を確かめる"});
    let r = post(&app, "/api/report/pdf", &b);
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert!(r.headers.iter().any(|(k, v)| k == "Content-Type" && v == "application/pdf"));
    let pdf = r.body;
    assert!(pdf.starts_with(b"%PDF-") && pdf.trim_ascii_end().ends_with(b"%%EOF"), "PDF の頭と終わり");
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Subtype /Image").count(), pick.len(), "画像は 1 枚ずつ");
    assert!(text.contains("/ToUnicode") && (text.contains("/FontFile2") || text.contains("/FontFile3")), "字を埋める");
    assert!(text.contains("/BaseFont /") && text.contains('+'), "部分の字（名前の頭に印）");
    assert!(pdf.len() < 2_000_000, "字は使う所だけ（{} バイト）", pdf.len());
    let out = std::env::var_os("DT_REPORT_SAMPLE").map(PathBuf::from).unwrap_or_else(|| root.join("sample"));
    std::fs::create_dir_all(&out).unwrap();
    let file = out.join("report-a4.pdf");
    std::fs::write(&file, &pdf).unwrap();
    // 画面のカードの絵（縮小画像）も置く（PDF の画像と上下の向きが同じかを目で比べる）
    let (cab, name) = ks[0].split_once('/').unwrap();
    let th = app.handle("GET", "/thumb", &format!("lot={}&g=img&cab={cab}&name={}", enc(&lot), enc(name)), &[]).unwrap();
    std::fs::write(out.join(format!("screen-{cab}-{name}.jpg")), th.body).unwrap();
    // 横の A3・1 枚 8 枚の見本も置く
    let b3 = json!({"lot": lot, "images": ks, "paper": "A3", "landscape": true, "per_page": 8});
    std::fs::write(out.join("report-a3.pdf"), post(&app, "/api/report/pdf", &b3).body).unwrap();
    // 1 枚 1 枚（大きく）と、横の A4 に 12 枚（情報の行なし・読めない画像を含む）
    let b1 = json!({"lot": lot, "images": [ks[0]], "per_page": 1, "title": "欠陥 1 件の詳細"});
    std::fs::write(out.join("report-1up.pdf"), post(&app, "/api/report/pdf", &b1).body).unwrap();
    let mut many: Vec<Value> = ks.iter().take(11).map(|k| json!(k)).collect();
    many.push(json!("0001/none.bmp"));
    let b12 = json!({"lot": lot, "images": many, "landscape": true, "per_page": 12, "info": false});
    std::fs::write(out.join("report-12up.pdf"), post(&app, "/api/report/pdf", &b12).body).unwrap();
    // poppler の道具は箱によって揃わない（Windows の箱には Git に付く pdftotext だけがある）。道具ごとに、無ければその確かめだけ飛ばす
    let missing: Vec<&str> = ["pdftotext", "pdffonts", "pdftoppm"].into_iter().filter(|c| !has(c)).collect();
    if !missing.is_empty() {
        eprintln!("{} が無い箱なので、その道具の確かめは飛ばす", missing.join("・"));
    }
    // 字を写せる（ToUnicode）・ページ数（Windows の pdftotext は既定が Latin-1 なので UTF-8 と言う）
    if has("pdftotext") {
        let t = Command::new("pdftotext").args(["-layout", "-enc", "UTF-8"]).arg(&file).arg("-").output().unwrap();
        assert!(t.status.success());
        let t = String::from_utf8_lossy(&t.stdout);
        // ロットは、フォルダの名前でなくロットNo（紙の右上と下の帯）
        let info: Value =
            serde_json::from_slice(&app.handle("GET", "/api/info", &format!("lot={}", enc(&lot)), &[]).unwrap().body).unwrap();
        let lotno = report::lot_no(&info).expect("ロットNo");
        for s in
            ["欠陥画像の記録", "ロールの端の線状の欠陥を確かめる", "ロットNo", "検査長(m)", "欠陥No:", "1 / 3", "3 / 3", lotno.as_str()]
        {
            assert!(t.contains(s), "PDF の字に {s:?} が無い:\n{t}");
        }
    }
    if has("pdffonts") {
        let f = Command::new("pdffonts").arg(&file).output().unwrap();
        let f = String::from_utf8_lossy(&f.stdout);
        let row = f.lines().find(|l| l.contains('+')).unwrap_or_else(|| panic!("{f}"));
        let cols: Vec<&str> = row.split_whitespace().collect();
        assert_eq!(cols[cols.len() - 5..cols.len() - 2], ["yes", "yes", "yes"], "埋めた・部分・ToUnicode: {f}");
    }
    // 絵にできる（壊れていない）
    if has("pdftoppm") {
        for name in ["report-a4", "report-a3", "report-1up", "report-12up"] {
            let st = Command::new("pdftoppm")
                .args(["-png", "-r", "110"])
                .arg(out.join(format!("{name}.pdf")))
                .arg(out.join(name))
                .status()
                .unwrap();
            assert!(st.success(), "{name} を絵にできない");
        }
        let pngs = std::fs::read_dir(&out).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "png")).count();
        assert!(pngs >= 7, "絵が {pngs} 枚");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// 1 枚まとめ: 用紙と向きを変えても 1 ページに収まり、数は画面と同じ。代表画像は所見のある物が先
#[test]
fn a_lot_fits_on_one_sheet() {
    let (root, app, lot) = open("summary");
    let ks = keys(&app, &lot);
    let id = dt_core::marks::id("LS3", "2026_10_25_22_03_53");
    let noted = ks.last().unwrap();
    let r = post(&app, "/api/marks/note", &json!({"id": id, "g": "img", "key": noted, "text": "ロールの跡の疑い"}));
    assert_eq!(r.status, 200);
    let info: Value = serde_json::from_slice(&app.handle("GET", "/api/info", &format!("lot={}", enc(&lot)), &[]).unwrap().body).unwrap();
    let rows = info["classes"]["rows"].as_array().unwrap_or_else(|| panic!("{info}"));
    let total: i64 = rows.iter().map(|r| r["total"].as_i64().unwrap_or(0)).sum();
    for (paper, landscape, per) in [("A4", false, 6), ("A4", true, 6), ("A3", false, 8), ("A3", true, 4), ("A4", false, 24)] {
        let b = json!({"lot": lot, "images": [], "summary": true, "paper": paper, "landscape": landscape, "per_page": per,
                       "note": "書き込み"});
        let doc = report::layout(&report::gather(&app, &b).unwrap_or_else(|e| panic!("{e:?}")));
        let what = format!("{paper} {landscape} {per}");
        assert_eq!(doc.pages.len(), 1, "{what}");
        let bad = check_doc(&doc);
        assert!(bad.is_empty(), "{what}:\n{}", bad.join("\n"));
        let t = page_texts(&doc, 0);
        for s in ["ロットの 1 枚まとめ", "欠陥 MAP", "分類別の件数", "転写・ピッチの候補", "代表画像", "転写候補"]
        {
            assert!(t.contains(&s), "{what}: {s} が無い {t:?}");
        }
        assert!(t.iter().any(|s| s.starts_with(&format!("計 {total} 件"))), "{what}: 件数は画面と同じ {t:?}");
        assert_eq!(format!("{}/{}", doc.images[0].cab, doc.images[0].name), *noted, "{what}: 所見のある画像が先");
        assert!(doc.images.len() <= per.min(8), "{what}");
        assert!(t.iter().any(|s| s.contains("ロールの跡の疑い")), "{what}: 所見");
        assert!(doc.pages[0].items.iter().any(|i| matches!(i, Item::Polys { .. })), "{what}: MAP の点");
    }
    // 選んだ画像を渡せば、それを代表にする
    let b = json!({"lot": lot, "images": [ks[2], ks[1]], "summary": true});
    let doc = report::layout(&report::gather(&app, &b).unwrap());
    assert_eq!(doc.images.iter().map(|i| format!("{}/{}", i.cab, i.name)).collect::<Vec<_>>(), [ks[2].clone(), ks[1].clone()]);
    if report::font::search("").is_ok() {
        let out = std::env::var_os("DT_REPORT_SAMPLE").map(PathBuf::from).unwrap_or_else(|| root.join("sample"));
        std::fs::create_dir_all(&out).unwrap();
        for (name, land) in [("summary-a4", false), ("summary-a4-wide", true)] {
            let r = post(&app, "/api/report/pdf", &json!({"lot": lot, "images": [], "summary": true, "landscape": land, "per_page": 6}));
            assert!(r.status == 200 && r.body.starts_with(b"%PDF-"));
            std::fs::write(out.join(format!("{name}.pdf")), r.body).unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}
