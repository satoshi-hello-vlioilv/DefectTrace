//! 転写・ピッチ計算のロット情報を、画像を見ている間に取れているか（`shoot -- <出力> --probe ahead`）。
//!
//! 作り物の LotDsp（1 回に 1.5 秒。同時に 1 つ。中止できる）で、画面を本物と同じに動かして測る。待つ時間は「切り替えてから、開いている
//! ロットの答え（起点の計算）が出るまで」の秒。1 秒待っても取り始めなければ、人が「開いているロットで引く」を押したとする（手数に数える）。
//!   切替     ロットを開き、画像を 4 秒見てから計算へ
//!   途中     開いて 1.5 秒で計算へ（取っている途中）
//!   めくり   0.4 秒ごとに 3 ロットを開き、最後のロットで計算へ（LotDsp に頼んだ回数も）
//!   戻り     前に見たロットをもう一度開いて計算へ（頼み直した回数も）
//!   手元     計算の途中（汚れ位置を入れた）で別のロットを開いて戻る: 入れた物が残るか。そこから開いているロットへ替える秒
//!   割込     先に取っている間に、別のロット番号を検索する: 引けるか
//!   失敗     ログインが要るとき: 画像の画面に騒ぎを出さず、計算の画面に訳が出るか

use super::{probe_window, pump_real};
use dt_core::app::{App as Core, Reply};
use dt_ui::model::{model, Lot, Mode};
use dt_ui::views::views;
use gpui::{AnyWindowHandle, HeadlessAppContext};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const COST: Duration = Duration::from_millis(1500);

struct Fake {
    core: Arc<Core>,
    html: String,
    /// ロットの場所 → ロット番号
    nos: Vec<(String, String)>,
    /// 試験のロットの本当の番号（作り物の番号へ置き換える）
    was: Vec<String>,
    turn: Mutex<()>,
    stop: AtomicBool,
    asked: AtomicUsize,
    login: AtomicBool,
}

impl Fake {
    fn search(&self, lot: &str) -> Value {
        let Ok(_turn) = self.turn.try_lock() else {
            return json!({"ok": false, "kind": "busy", "message": "いまほかのロットを LotDsp から読んでいます", "route": "", "login_window": false});
        };
        self.stop.store(false, Ordering::SeqCst);
        self.asked.fetch_add(1, Ordering::SeqCst);
        let t = Instant::now();
        while t.elapsed() < COST {
            if self.stop.load(Ordering::SeqCst) {
                return json!({"ok": false, "kind": "cancelled", "message": "中止しました", "route": "direct", "login_window": false});
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if self.login.load(Ordering::SeqCst) {
            return json!({"ok": false, "kind": "login", "message": "LotDsp のログインが要ります", "route": "direct", "login_window": true});
        }
        let body = json!({"html": self.html.replace("L7150C0", lot), "lot_no": lot}).to_string();
        let r = self.core.handle("POST", "/api/lotdsp/import", "", body.as_bytes()).expect("取り込み");
        let mut v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
        v["route"] = json!("api");
        v
    }
}

impl dt_ui::Backend for Fake {
    fn call(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Reply {
        match path {
            p if p.starts_with("/__desktop/") => Reply::json(&json!({})),
            "/api/lotdsp/search" => {
                let b: Value = serde_json::from_slice(body).unwrap_or_default();
                Reply::json(&self.search(b["lot_no"].as_str().unwrap_or("")))
            }
            "/api/lotdsp/cancel" => {
                self.stop.store(true, Ordering::SeqCst);
                Reply::json(&json!({"cancelled": true}))
            }
            "/api/lotdsp/status" => Reply::json(&json!({"busy": true, "stage": "search", "route": "api", "reused": false})),
            _ => {
                let mut r = self.core.handle(method, path, query, body).unwrap_or_else(|| Reply::error(404, "知らない問い合わせです"));
                if path == "/api/info" {
                    let lot = dt_core::app::parse_query(query).into_iter().find(|x| x.0 == "lot").map(|x| x.1).unwrap_or_default();
                    if let Some((_, no)) = self.nos.iter().find(|x| x.0 == lot) {
                        let mut s = String::from_utf8_lossy(&r.body).into_owned();
                        for w in &self.was {
                            s = s.replace(w, no);
                        }
                        r.body = s.into_bytes();
                    }
                }
                r
            }
        }
    }
}

struct Run<'a> {
    fake: Arc<Fake>,
    lots: &'a [(PathBuf, String)],
    home: PathBuf,
    out: PathBuf,
    font: &'a str,
}

struct Win {
    cx: HeadlessAppContext,
    win: AnyWindowHandle,
}

impl Win {
    fn open(&mut self, lot: &(PathBuf, String)) {
        let l = Lot::from_path(&lot.0.to_string_lossy(), "LS3");
        self.cx.update(|cx| model(cx).update(cx, |m, cx| m.open_lot(l, cx)));
    }
    fn wait(&mut self, secs: f32) {
        pump_real(&mut self.cx, Duration::from_secs_f32(secs), &|_| false);
    }
    fn mode(&mut self, m: Mode) {
        self.cx.update(|cx| model(cx).update(cx, |x, cx| x.set_mode(m, cx)));
    }
    fn probe(&mut self) -> (Option<String>, bool, String, Option<String>) {
        self.cx.update(|cx| views(cx).calc.read(cx).probe(cx))
    }
    fn act(
        &mut self,
        f: impl FnOnce(&mut dt_ui::views::calc::CalcView, &mut gpui::Window, &mut gpui::Context<dt_ui::views::calc::CalcView>),
    ) {
        self.cx.update_window(self.win, |_, w, cx| views(cx).calc.update(cx, |c, cx| f(c, w, cx))).expect("窓");
    }
    /// 計算の画面に no の答えが出るまで。→ (秒, 押した数)
    fn ready(&mut self, no: &str) -> (f32, usize) {
        let t = Instant::now();
        let no2 = no.to_string();
        let done = move |cx: &mut HeadlessAppContext| {
            let p = cx.update(|cx| views(cx).calc.read(cx).probe(cx));
            p.0.as_deref() == Some(no2.as_str()) && p.1
        };
        pump_real(&mut self.cx, Duration::ZERO, &|_| false);
        let mut presses = 0;
        if !pump_real(&mut self.cx, Duration::from_secs(1), &done) {
            let busy = self.cx.update(|cx| views(cx).calc.read(cx).busy());
            if !busy {
                presses = 1;
                self.act(|c, w, cx| c.search_open_lot(w, cx));
            }
            pump_real(&mut self.cx, Duration::from_secs(8), &done);
        }
        let ok = done(&mut self.cx);
        (if ok { t.elapsed().as_secs_f32() } else { f32::INFINITY }, presses)
    }
}

impl Run<'_> {
    fn window(&self, name: &str) -> Win {
        self.fake.asked.store(0, Ordering::SeqCst);
        let (cx, win) = probe_window(self.fake.clone(), self.home.join(format!("ui-prefs-ahead-{name}.json")), self.font);
        Win { cx, win }
    }
    fn asked(&self) -> usize {
        self.fake.asked.load(Ordering::SeqCst)
    }
    fn shot(&self, w: &mut Win, name: &str) {
        if let Ok(img) = w.cx.capture_screenshot(w.win) {
            let _ = img.save(self.out.join(format!("ahead-{name}.png")));
        }
    }
}

pub fn run(core: &Arc<Core>, home: &Path, work: &Path, out: &Path, font: &str) -> bool {
    let fx = work.join("ahead");
    let names = ["2026_11_02_08_00_00", "2026_11_02_09_00_00", "2026_11_02_10_00_00"];
    let lots: Vec<(PathBuf, String)> = names
        .iter()
        .zip(["L7001A0", "L7002A0", "L7003A0"])
        .map(|(n, no)| (xtask::fixture::make_ls3(&fx, n, 2, 8, 64, 48, false), no.to_string()))
        .collect();
    let was = lots
        .iter()
        .filter_map(|l| {
            let r = core.handle("GET", "/api/info", &dt_ui::api::q(&[("lot", &l.0.to_string_lossy())]), &[])?;
            dt_core::report::lot_no(&serde_json::from_slice(&r.body).ok()?)
        })
        .take(1)
        .collect();
    let html = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/lotdsp/progress_L7150C0.html"))
        .expect("見本の画面");
    let fake = Arc::new(Fake {
        core: core.clone(),
        html,
        nos: lots.iter().map(|l| (l.0.to_string_lossy().into_owned(), l.1.clone())).collect(),
        was,
        turn: Mutex::new(()),
        stop: AtomicBool::new(false),
        asked: AtomicUsize::new(0),
        login: AtomicBool::new(false),
    });
    let r = Run { fake: fake.clone(), lots: &lots, home: home.into(), out: out.into(), font };
    let mut ok = true;
    let mut say = |name: &str, good: bool, text: String| {
        ok &= good;
        println!("ahead: {name}: {text} … {}", if good { "OK" } else { "NG" });
    };
    let (a, b, c) = (&r.lots[0], &r.lots[1], &r.lots[2]);

    let mut w = r.window("switch");
    w.open(a);
    w.wait(4.0);
    r.shot(&mut w, "1-images");
    w.mode(Mode::Calc);
    let (s, n) = w.ready(&a.1);
    r.shot(&mut w, "2-calc");
    say("切替", s < 0.3 && n == 0, format!("待ち {s:.2} 秒・押した数 {n}・頼んだ回数 {}", r.asked()));

    // 手元: 続けて、汚れ位置を入れて別のロットを開き、計算へ戻る
    w.act(|c, win, cx| c.set_soil(Some(100.0), Some(112.9), win, cx));
    w.wait(0.6);
    w.mode(Mode::Images);
    w.open(b);
    w.wait(4.0);
    w.mode(Mode::Calc);
    w.wait(0.3);
    let p = w.probe();
    let kept = p.0.as_deref() == Some(a.1.as_str()) && p.2 == "100";
    r.shot(&mut w, "3-kept");
    let t = Instant::now();
    w.act(|c, win, cx| c.search_open_lot(win, cx));
    let (_, _) = w.ready(&b.1);
    say(
        "手元",
        kept && t.elapsed().as_secs_f32() < 0.3,
        format!("入れた汚れ位置が残る {kept}・開いているロットへ替える {:.2} 秒", t.elapsed().as_secs_f32()),
    );

    let mut w = r.window("mid");
    w.open(a);
    w.wait(1.5);
    w.mode(Mode::Calc);
    let (s, n) = w.ready(&a.1);
    say("途中", s < 1.5 && n == 0 && r.asked() == 1, format!("待ち {s:.2} 秒・押した数 {n}・頼んだ回数 {}", r.asked()));

    // 途中で切り替えて自動で入ったロットは、手を付けていないので、次に開いたロットへ押さずに替わる
    w.mode(Mode::Images);
    w.open(b);
    w.wait(4.0);
    w.mode(Mode::Calc);
    let (s, n) = w.ready(&b.1);
    say("途中の次", s < 0.3 && n == 0, format!("待ち {s:.2} 秒・押した数 {n}"));

    // 頼んだ直後に 別のロット → 元のロット と戻る（止めた頼みの「中止」の答えが、頼み直しを消さない）
    let mut w = r.window("back");
    w.open(a);
    w.wait(1.4);
    w.open(b);
    w.wait(0.1);
    w.open(a);
    w.wait(4.0);
    w.mode(Mode::Calc);
    let (s, n) = w.ready(&a.1);
    say("すぐ戻る", s < 0.3 && n == 0, format!("待ち {s:.2} 秒・押した数 {n}・頼んだ回数 {}", r.asked()));

    let mut w = r.window("flick");
    for l in [a, b, c] {
        w.open(l);
        w.wait(0.4);
    }
    w.wait(4.0);
    w.mode(Mode::Calc);
    let (s, n) = w.ready(&c.1);
    let asked = r.asked();
    say("めくり", s < 0.3 && n == 0 && asked == 1, format!("待ち {s:.2} 秒・押した数 {n}・頼んだ回数 {asked}（要るのは 1）"));
    w.mode(Mode::Images);
    w.open(a);
    w.wait(4.0);
    w.open(c);
    w.wait(1.0);
    let before = r.asked();
    w.mode(Mode::Calc);
    let (s, n) = w.ready(&c.1);
    say("戻り", s < 0.3 && n == 0 && before == 2, format!("待ち {s:.2} 秒・押した数 {n}・頼んだ回数 {}（要るのは 2）", r.asked()));

    // 取っている途中で計算へ行き、戻って別のロットを開く（欄に残った前の番号を、打った物と取り違えない）
    let mut w = r.window("mid-other");
    w.open(a);
    w.wait(1.5);
    w.mode(Mode::Calc);
    w.wait(0.2);
    w.mode(Mode::Images);
    w.open(b);
    w.wait(4.0);
    w.mode(Mode::Calc);
    let (s, n) = w.ready(&b.1);
    say("途中で別", s < 0.3 && n == 0, format!("待ち {s:.2} 秒・押した数 {n}"));

    let mut w = r.window("other");
    w.open(a);
    w.wait(1.5);
    w.mode(Mode::Calc);
    w.act(|c, win, cx| {
        c.set_lot_no("L9999Z9", win, cx);
        c.search(false, cx);
    });
    let t = Instant::now();
    let got = pump_real(&mut w.cx, Duration::from_secs(6), &|cx| {
        cx.update(|cx| views(cx).calc.read(cx).probe(cx)).0.as_deref() == Some("L9999Z9")
    });
    say("割込", got, format!("別のロットを引けた {got}・{:.2} 秒", t.elapsed().as_secs_f32()));

    fake.login.store(true, Ordering::SeqCst);
    let mut w = r.window("login");
    w.open(a);
    w.wait(4.0);
    let quiet = !w.cx.update(|cx| model(cx).read(cx).status_err);
    w.mode(Mode::Calc);
    w.wait(0.5);
    let kind = w.probe().3;
    r.shot(&mut w, "4-login");
    say(
        "失敗",
        quiet && kind.as_deref() == Some("login"),
        format!("画像の画面は静か {quiet}・計算の画面に出た訳 {kind:?}・頼んだ回数 {}", r.asked()),
    );

    // 読めなかった訳を見た後に別のロットを開いたら、欄の番号も開いているロットに替わる（「引く」が前のロットを引かない）
    w.mode(Mode::Images);
    w.open(b);
    w.wait(3.0);
    w.mode(Mode::Calc);
    w.wait(0.5);
    let q = w.cx.update(|cx| views(cx).calc.read(cx).query_text(cx));
    say("失敗の次", q == b.1, format!("欄の番号 {q}（開いているのは {}）", b.1));
    ok
}
