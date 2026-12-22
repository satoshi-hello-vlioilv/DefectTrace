//! 画像の多いロットの送り（`shoot -- <出力> --probe scroll`）。
//!
//! 約 2,400 枚（30 CAB・CAB ごとに 60〜100 枚。DT_PROBE_CABS で替える。375 で約 3 万枚）のロットを、読み込みの途中（3 分の 1 の CAB だけ名前が分かった所）で止め、
//! 本物のマウスで送りの棒を下まで引く。
//! 続きを読ませても見ていた所に留まるか、全部の名前が分かった後（縮小画像はまだ）に何回引けば最後の画像に着くかも測る。
//!   伸び     送りの棒が言う長さ ÷ 本当の長さ（1 なら、最後の画像までの長さを棒が知っている）
//!   着いた所 棒を下まで 1 回引いて見えた最後の画像の番号
//!   回数     最後の画像が見えるまでに棒を下まで引いた回数（上限 12）
//!   長さの変わり 名前が分かり始めてから全部済むまで、送りながら読んだ棒の長さの (最大 − 最小) ÷ 最大（0 なら変わらない）
//!   画像まで 最後の画像へ着いてから、見えているカードの縮小画像が全部出るまでの秒
//!   1 こま   ホイール 1 回で描き直す時間（中央の値・最大。ms）
//!   留まる   見ていた画像が、続きが読めた後も見えているか

use super::{mv, press, probe_window, pump, pump_real, release, send};
use dt_core::app::{App as Core, Reply};
use dt_ui::model::{model, Lot};
use dt_ui::views::grid::{row_height_probe, scroll_probe, scroll_to_row_probe};
use gpui::{point, px, AnyWindowHandle, HeadlessAppContext};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 作るロットの 1 つの CAB の画像の数と、画面に出す数（CAB ごとに 60〜100 枚でばらつかせる。
/// 数がそろっていると、見込みの外れ〈＝棒の長さの変わり〉に気づけない）
const PER: usize = 100;
fn per(cab: usize) -> usize {
    PER - (cab * 37) % 41
}
fn upto(cabs: usize) -> usize {
    (0..cabs).map(per).sum()
}
/// 棒を下まで引く回数の上限
const PULLS: usize = 12;

/// 中身の答えのうち、読み込みの様子（/api/status）だけを「先頭 shown 個の CAB まで名前が分かった」所で止める。
struct Slow {
    core: Arc<Core>,
    shown: AtomicUsize,
    cabs: usize,
}

impl dt_ui::Backend for Slow {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        if path.starts_with("/__desktop/") {
            return Reply::json(&json!({}));
        }
        let r = self.core.handle(method, path, query, body).unwrap_or_else(|| Reply::error(404, "知らない問い合わせです"));
        let shown = self.shown.load(Ordering::SeqCst);
        if path != "/api/status" {
            return r;
        }
        let Ok(mut v) = serde_json::from_slice::<Value>(&r.body) else { return r };
        for (i, c) in v["cabs"].as_array_mut().into_iter().flatten().enumerate() {
            if let Some(a) = c["images"].as_array_mut() {
                a.truncate(per(i));
            }
            if c["n"].is_u64() {
                c["n"] = json!(per(i));
            }
            if i < shown {
                continue;
            }
            c["state"] = json!("pending");
            c["images"] = json!([]);
            c["thumbs"] = json!(0);
        }
        if shown >= self.cabs {
            return Reply::json(&v);
        }
        v["named"] = json!(false);
        v["finished"] = json!(false);
        v["done"] = json!(shown);
        v["thumbs_total"] = json!(upto(shown));
        Reply::json(&v)
    }
}

/// 棒のつまみをつかみ、下の端まで引いて離す。
fn drag_to_end(cx: &mut HeadlessAppContext, win: AnyWindowHandle) {
    let p = cx.update(|cx| scroll_probe(cx));
    let (x, thumb) = (p.right - 6., (p.view * p.view / p.content.max(1.)).max(24.));
    let y = p.top + (p.view - thumb) * (p.offset / (p.content - p.view).max(1.)).clamp(0., 1.) + thumb / 2.;
    let end = p.top + p.view + 40.;
    send(cx, win, mv(point(px(x), px(y)), false));
    send(cx, win, press(point(px(x), px(y))));
    for k in 1..=4 {
        send(cx, win, mv(point(px(x), px(y + (end - y) * k as f32 / 4.)), true));
    }
    send(cx, win, release(point(px(x), px(end))));
}

/// ふつうに開いたとき（名前を遅らせない）: 出てから全部済むまでの棒の長さの変わりと、棒が出るまでの秒
/// （撮影の窓は裏の仕事も 1 本の糸で順に走らせるので、秒は本物の窓より長い。名前を読む速さは `openbench` の names で見る）。
fn usual(core: &Arc<Core>, home: &Path, lot: &Path, cabs: usize, font: &str) -> bool {
    let back = Arc::new(Slow { core: core.clone(), shown: AtomicUsize::new(cabs), cabs });
    let (mut cx, win) = probe_window(back, home.join("ui-prefs-probe-usual.json"), font);
    let l = Lot::from_path(&lot.to_string_lossy(), "LS3");
    let t = Instant::now();
    cx.update(|cx| model(cx).update(cx, |m, cx| m.open_lot(l, cx)));
    let bar = |cx: &mut HeadlessAppContext| cx.update(|cx| scroll_probe(cx).bar && scroll_probe(cx).rows > 0);
    pump_real(&mut cx, Duration::from_secs(60), &bar);
    let shown = t.elapsed().as_secs_f32();
    // 棒が出たら、すぐ下まで引く（読み込みの帯の出し入れで一覧の上端が動いている間は、つまみの場所が読めないので待つ）
    let mut top = 0.;
    for _ in 0..50 {
        pump(&mut cx, Duration::from_millis(100), &|_| false);
        let now = cx.update(|cx| scroll_probe(cx)).top;
        if now == top {
            break;
        }
        top = now;
    }
    drag_to_end(&mut cx, win);
    let end = cx.update(|cx| scroll_probe(cx));
    let (mut lo, mut hi) = (end.content, end.content);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(40) {
        let done = pump_real(&mut cx, Duration::from_millis(50), &|cx| cx.update(|cx| model(cx).read(cx).load().all));
        let c = cx.update(|cx| scroll_probe(cx)).content;
        (lo, hi) = (lo.min(c), hi.max(c));
        if done {
            break;
        }
    }
    let ok = end.last == Some(upto(cabs) - 1) && lo == hi;
    println!(
        "scroll: ふつうに開いた: 棒が出るまで {shown:.2} 秒・すぐ下まで引いて見えた最後の画像 {:?}/{}・済むまでの長さの変わり {:.2}% … {}",
        end.last.map(|x| x + 1),
        upto(cabs),
        (hi - lo) / hi * 100.,
        if ok { "OK" } else { "NG" }
    );
    ok
}

pub fn run(core: &Arc<Core>, home: &Path, work: &Path, out: &Path, font: &str) -> bool {
    let cabs: usize = std::env::var("DT_PROBE_CABS").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
    let half_cabs = cabs / 3;
    let lot = xtask::fixture::bench_lot(&work.join("many").join("LS3"), cabs, 48, 36);
    let usual = usual(core, home, &lot, cabs, font);
    let back = Arc::new(Slow { core: core.clone(), shown: AtomicUsize::new(half_cabs), cabs });
    let (mut cx, win) = probe_window(back.clone(), home.join("ui-prefs-probe-scroll.json"), font);
    let shot = |cx: &mut HeadlessAppContext, name: &str| {
        if let Ok(img) = cx.capture_screenshot(win) {
            let _ = img.save(out.join(format!("scroll-{name}.png")));
        }
    };
    let l = Lot::from_path(&lot.to_string_lossy(), "LS3");
    cx.update(|cx| model(cx).update(cx, |m, cx| m.open_lot(l, cx)));
    let items = |n: usize| move |cx: &mut HeadlessAppContext| cx.update(|cx| model(cx).read(cx).items.len() >= n);
    pump(&mut cx, Duration::from_secs(20), &items(upto(half_cabs)));
    // 名前の読み取りが長引いたとき（枚数を見込んで棒を出す）
    pump_real(&mut cx, Duration::from_secs(2), &|_| false);
    let half = cx.update(|cx| scroll_probe(cx));
    let mut lens = vec![half.content];
    shot(&mut cx, "1-half");
    drag_to_end(&mut cx, win);
    let half_end = cx.update(|cx| scroll_probe(cx));
    shot(&mut cx, "2-half-end");
    lens.push(half_end.content);

    // ホイールで送りながら、棒の長さと 1 こまの時間を読む
    cx.update(|cx| scroll_to_row_probe(0, cx));
    pump(&mut cx, Duration::from_millis(200), &|_| false);
    let mut frames = vec![];
    let mut wheel = |cx: &mut HeadlessAppContext, lens: &mut Vec<f32>| {
        let p = cx.update(|cx| scroll_probe(cx));
        let e = gpui::PlatformInput::Scroll(gpui::ScrollEvent {
            position: point(px(p.right - 200.), px(p.top + p.view / 2.)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-240.))),
            ..Default::default()
        });
        let t = Instant::now();
        cx.update_window(win, |_, w, cx| {
            w.dispatch_event(e, cx);
        })
        .expect("窓");
        cx.run_until_parked();
        frames.push(t.elapsed().as_secs_f32() * 1000.);
        lens.push(cx.update(|cx| scroll_probe(cx)).content);
    };
    for _ in 0..30 {
        wheel(&mut cx, &mut lens);
    }

    // 途中の画像（いちばん下まで引いた所か、着いた所）を見ている間に、残りの名前が分かる
    let mid = cx.update(|cx| scroll_probe(cx)).rows * 6 / 10;
    cx.update(|cx| scroll_to_row_probe(mid, cx));
    pump(&mut cx, Duration::from_millis(300), &|_| false);
    let before = cx.update(|cx| scroll_probe(cx));
    back.shown.store(cabs, Ordering::SeqCst);
    let t = Instant::now();
    while !pump(&mut cx, Duration::from_millis(100), &items(upto(cabs))) && t.elapsed() < Duration::from_secs(60) {
        lens.push(cx.update(|cx| scroll_probe(cx)).content);
    }
    let named = t.elapsed();
    pump(&mut cx, Duration::from_millis(600), &|_| false);
    for _ in 0..30 {
        lens.push(cx.update(|cx| scroll_probe(cx)).content);
        pump(&mut cx, Duration::from_millis(30), &|_| false);
    }
    let after = cx.update(|cx| scroll_probe(cx));
    // 送る前の所がまだ枠（画像なし）だったら、同じ CAB を見ていることで確かめる
    let stay = match before.first {
        Some(_) => before.first == after.first,
        None => before.band == after.band,
    };

    // 全部の名前が分かった所で、先頭から棒を下まで引く
    cx.update(|cx| scroll_to_row_probe(0, cx));
    pump(&mut cx, Duration::from_millis(300), &|_| false);
    let full = cx.update(|cx| scroll_probe(cx));
    let thumbs = cx.update(|cx| {
        let m = model(cx).read(cx);
        format!("{}/{}", m.st["thumbs"], m.st["thumbs_total"])
    });
    let mut pulls = 0;
    let mut first_pull = None;
    while pulls < PULLS {
        pulls += 1;
        drag_to_end(&mut cx, win);
        let last = cx.update(|cx| scroll_probe(cx)).last;
        first_pull = first_pull.or(last);
        if last == Some(upto(cabs) - 1) {
            break;
        }
    }
    let end = cx.update(|cx| scroll_probe(cx));
    let t = Instant::now();
    pump(&mut cx, Duration::from_secs(30), &|cx| cx.update(|cx| scroll_probe(cx)).waiting == 0);
    let seen = t.elapsed().as_secs_f32();
    shot(&mut cx, "3-full-end");
    // 対応付け・転写候補まで済ませる
    pump(&mut cx, Duration::from_secs(30), &|cx| cx.update(|cx| model(cx).read(cx).load().all));
    lens.push(cx.update(|cx| scroll_probe(cx)).content);
    for _ in 0..30 {
        wheel(&mut cx, &mut lens);
    }
    frames.sort_by(f32::total_cmp);
    let (lo, hi) = (lens.iter().copied().fold(f32::MAX, f32::min), lens.iter().copied().fold(0., f32::max));
    let drift = (hi - lo) / hi;

    // 本当の長さ: 見出しの行とカードの行を描いて測る（どの CAB も、見出し 1 行と同じ高さのカードの行）
    let mut h = [0f32; 2];
    for (ix, h) in h.iter_mut().enumerate() {
        cx.update(|cx| scroll_to_row_probe(ix, cx));
        pump(&mut cx, Duration::ZERO, &|_| false);
        *h = cx.update(|cx| row_height_probe(ix, cx)).unwrap_or(0.);
    }
    let real = h[0] * cabs as f32 + h[1] * (end.rows - cabs) as f32;
    let ratio = |p: &dt_ui::views::grid::ScrollProbe| p.content / real;
    let total = upto(cabs);
    println!("scroll: 本当の長さ {real:.0}px（{total} 枚・{} 行）・見えている高さ {:.0}px", end.rows, end.view);
    println!(
        "scroll: 途中（{half_cabs}/{cabs} CAB）伸び {:.3}・棒を下まで 1 回 → 位置 {:.3}・見えた最後の画像 {:?}",
        ratio(&half),
        (half_end.offset + half_end.view) / real,
        half_end.last
    );
    println!(
        "scroll: 続きが読めた後も留まる {}（CAB {} → {}・画像 {:?} → {:?}）・読めるまで {:.2} 秒",
        if stay { "OK" } else { "NG" },
        before.band,
        after.band,
        before.first,
        after.first,
        named.as_secs_f32()
    );
    println!(
        "scroll: 名前が全部分かった直後（縮小画像 {thumbs}）伸び {:.3}・1 回で着いた所 {:?}/{total}・最後の画像まで {pulls} 回{}",
        ratio(&full),
        first_pull.map(|x| x + 1),
        if end.last == Some(total - 1) { "" } else { "（着かない）" }
    );
    println!("scroll: 棒の長さの変わり {:.2}%（{lo:.0}〜{hi:.0}px・{} 回読んだ）・着いてから画像まで {seen:.2} 秒・1 こま {:.1}ms（最大 {:.1}ms）", drift * 100., lens.len(), frames[frames.len() / 2], frames[frames.len() - 1]);
    // ふつうに開いたときは 0% を求める（usual）。名前の読み取りが長引いた条件では枚数を見込むので、ばらつきの分（2% まで）を許す
    let ok = usual && drift < 0.02 && stay && pulls == 1 && end.last == Some(total - 1) && ratio(&full) > 0.95 && ratio(&half) > 0.95;
    println!("scroll: {}", if ok { "OK" } else { "NG" });
    ok
}
