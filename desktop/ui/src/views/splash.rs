//! 起動画面（版 4.14 の desktop/splash/index.html を移した物）。窓（main.rs）が確かめた事実だけで進み具合を言う:
//! ① アプリの中身を探す ② 新しい版を確かめる ③ 画面を開く。
//!
//! 窓は裏の糸から `SplashState` を書き（step・fail・set_version）、画面は 100ms ごとに描き直して読む。
//! state: wait（まだ）・now（いま）・ok（済んだ）・warn（注意しつつ進む）・bad（止まった）。
//! 名乗り（アイコン・名前・版）を中央に大きく、そのすぐ下に進み具合を「流れる板と検査のカメラ」で見せる（2 回の案出しと採点で決めた:
//! program/tools/proposals/2026-10-27-splash*）。板を段ごとに 3 区間に分け、済んだ区間は検査済みの色と欠陥の印、いまの区間の上に
//! カメラが乗って光を落とし、板の上を走査線が走る。絵の下に段の名前（済んだ段に ✓・いまの段を太く）、その下に数と詳しい文。
//! 止まったら、同じ名乗りの下の白い面に「次にすること」を主に、理由は控えに（コピーできる）。地は画面の見出しと同じ藍。

use crate::theme::{mono_font, u};
use crate::views::Scene;
use gpui::prelude::*;
use gpui::{
    canvas, div, img, linear_color_stop, linear_gradient, point, px, rgb, rgba, Bounds, ClipboardItem, Context, FontWeight, Hsla, Image,
    ImageFormat, PathBuilder, Pixels, Rgba, SharedString, Task, Window,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 起動画面の色（藍の地・青緑・琥珀・珊瑚。index.html の :root。起動画面だけの色）。
mod c {
    pub const NAVY: u32 = 0x1c3550;
    pub const BLUE: u32 = 0x2b5f79;
    pub const DEEP: u32 = 0x0f1f30;
    pub const TEAL: u32 = 0x2f7d78;
    pub const MINT: u32 = 0x7fd3c9;
    pub const AMBER: u32 = 0xe6a52e;
    pub const CORAL: u32 = 0xff8a7a;
    pub const INK: u32 = 0x1b2733;
    pub const MUTED: u32 = 0x5d6b77;
    pub const LINE: u32 = 0xdbe3e9;
    pub const WARN: u32 = 0x8a5a00;
    pub const CODE: u32 = 0xf5f7f9;
    pub const CAM: u32 = 0x3b5d7a;
    pub const LAMP: u32 = 0xbff3ec;
    pub const BEAM: u32 = 0xe8fffb;
}

/// 段 1 つ。
#[derive(Clone, Debug)]
pub struct SplashStep {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: String,
    /// "wait"|"now"|"ok"|"warn"|"bad"
    pub state: &'static str,
}

/// 起動画面の状態（窓が裏の糸から書く）。
#[derive(Clone, Debug)]
pub struct SplashState {
    pub name: String,
    pub subtitle: String,
    pub version: String,
    pub steps: Vec<SplashStep>,
    /// 止まったとき（題・理由）
    pub fail: Option<(String, String)>,
    pub started: Instant,
    /// 止まった時刻（経過の秒を止める）
    pub ended: Option<Instant>,
}

pub type SplashShared = Arc<Mutex<SplashState>>;

/// いまの段に数える状態。
const CURRENT: [&str; 3] = ["now", "warn", "bad"];

/// よくある理由 → 次にすること（理由の文から見分ける。当てはまらなければ理由だけ出す）。
fn hint(text: &str) -> Option<&'static str> {
    let has = |xs: &[&str]| xs.iter().any(|x| text.contains(x));
    if has(&["program フォルダ", "index.html"]) {
        Some("配られた ZIP を展開したフォルダの exe から開いてください（exe と program フォルダが並んでいる形）。")
    } else if has(&["WebView2"]) {
        Some("Microsoft Edge WebView2 ランタイムを入れてから開き直してください（Windows 11 には入っています）。")
    } else if has(&["作業場所", "書けません"]) {
        Some("この PC の作業場所（%LOCALAPPDATA%\\DefectTrace）に書けるか確かめてから開き直してください。")
    } else if has(&["配る版", "取り込めません"]) {
        Some("配る置き場に届くか（共有フォルダ・同期の済み具合）を確かめてから開き直してください。")
    } else {
        None
    }
}

impl SplashState {
    /// 段は program・update・open（最初は program がいま）。
    pub fn new(name: &str, subtitle: &str) -> Self {
        let step = |id, title, detail: &str, state| SplashStep { id, title, detail: detail.to_string(), state };
        SplashState {
            name: name.to_string(),
            subtitle: subtitle.to_string(),
            version: String::new(),
            steps: vec![
                step("program", "アプリの中身を探す", "exe と並ぶ program フォルダ", "now"),
                step("update", "新しい版を確かめる", "配る置き場（設定の update_source）", "wait"),
                step("open", "画面を開く", "", "wait"),
            ],
            fail: None,
            started: Instant::now(),
            ended: None,
        }
    }

    /// 段の状態を替える（detail が空なら前の文のまま）。済んだら次の段を「いま」にする。
    pub fn step(&mut self, id: &str, state: &'static str, detail: &str) {
        let Some(k) = self.steps.iter().position(|s| s.id == id) else { return };
        self.steps[k].state = state;
        if !detail.is_empty() {
            self.steps[k].detail = detail.to_string();
        }
        if state == "ok" {
            if let Some(n) = self.steps.get_mut(k + 1).filter(|n| n.state == "wait") {
                n.state = "now";
            }
        }
    }

    /// 止まった（いまの段を bad に。失敗の面を出す）。
    pub fn fail(&mut self, title: &str, detail: &str) {
        for s in &mut self.steps {
            if s.state == "now" {
                s.state = "bad";
            }
        }
        self.fail = Some((title.to_string(), detail.to_string()));
        self.ended = Some(Instant::now());
    }

    pub fn set_version(&mut self, v: &str) {
        self.version = v.to_string();
    }

    /// いまの段（番号は 1 から）と、その文。
    pub fn current(&self) -> (usize, String) {
        match self.steps.iter().position(|s| CURRENT.contains(&s.state)) {
            Some(i) => (i + 1, self.steps[i].detail.clone()),
            None => (self.steps.len(), self.steps.last().map(|s| s.detail.clone()).unwrap_or_default()),
        }
    }

    fn elapsed(&self) -> f32 {
        self.ended.unwrap_or_else(Instant::now).duration_since(self.started).as_secs_f32()
    }
}

/// 起動画面。
pub struct Splash {
    state: SplashShared,
    icon: Option<Arc<Image>>,
    /// 「理由をコピー」を押した時刻（1.6 秒「コピーしました」）
    copied: Option<Instant>,
    _tick: Task<()>,
}

impl Splash {
    pub fn new(state: SplashShared, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 100ms ごとに描き直す（窓が書いた状態を読む・経過の秒・カメラの光と走査線）
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        });
        Splash { state, icon: None, copied: None, _tick: tick }
    }

    /// アイコン（xtask::icon::png(256) と同じ絵の PNG）。無ければ絵を出さない。
    pub fn set_icon(&mut self, png: Vec<u8>, cx: &mut Context<Self>) {
        self.icon = Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)));
        cx.notify();
    }
}

fn hsla(v: u32, a: f32) -> Hsla {
    let mut c: Rgba = rgb(v);
    c.a = a;
    c.into()
}

/// 欠陥の印（画面の MAP と同じ: ● 穴 赤・▲ 汚れ 青・■ キズ 緑・★ 周期 橙）。
fn mark(window: &mut Window, k: usize, o: gpui::Point<Pixels>, x: f32, y: f32, r: f32) {
    let col = [0xe0412c, 0x4c8dff, 0x2fbf71, 0xe6a52e][k];
    let p = |dx: f32, dy: f32| point(o.x + px(x + dx), o.y + px(y + dy));
    match k {
        0 => window.paint_quad(gpui::fill(Bounds::new(p(-r, -r), gpui::size(px(2. * r), px(2. * r))), rgb(col)).corner_radii(px(r))),
        2 => window.paint_quad(gpui::fill(Bounds::new(p(-r, -r), gpui::size(px(2. * r), px(2. * r))), rgb(col))),
        _ => {
            let pts: Vec<(f32, f32)> = if k == 1 {
                vec![(0., -1.), (1., 1.), (-1., 1.)]
            } else {
                (0..10)
                    .map(|i| {
                        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.;
                        let m = if i % 2 == 1 { 0.45 } else { 1. };
                        (a.cos() * m, a.sin() * m)
                    })
                    .collect()
            };
            let mut b = PathBuilder::fill();
            for (i, (dx, dy)) in pts.iter().enumerate() {
                let q = p(dx * r, dy * r);
                if i == 0 {
                    b.move_to(q)
                } else {
                    b.line_to(q)
                }
            }
            b.close();
            if let Ok(path) = b.build() {
                window.paint_path(path, rgb(col));
            }
        }
    }
}

/// 板の 3 区間とカメラ（720×140）。t: 経過の秒（光の呼吸と走査線）。
fn paint_run(bounds: Bounds<Pixels>, states: &[&'static str], t: f32, window: &mut Window) {
    let o = bounds.origin;
    let n = states.len().max(1) as f32;
    let w = 720. / n;
    const SY: f32 = 106.;
    // 印の置き場は決まった乱数で毎回同じ
    let mut seed: u64 = 7;
    let mut rnd = || {
        seed = seed * 16807 % 2147483647;
        seed as f32 / 2147483647.
    };
    let at = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
    for (i, st) in states.iter().enumerate() {
        let x = i as f32 * w;
        let cx = x + w / 2.;
        let dots: Vec<(usize, f32, f32)> =
            (0..6).map(|k| (k % 4, x + 20. + (k as f32 + 0.2 + rnd() * 0.6) * ((w - 40.) / 6.), SY + 7. + rnd() * 12.)).collect();
        let now = *st == "now";
        // 光（いまの区間だけ。息をするように明るさが変わる）
        if now {
            let breathe = 0.4 + 0.6 * (0.5 - 0.5 * (t / 1.4 * std::f32::consts::TAU).cos());
            let mut b = PathBuilder::fill();
            b.move_to(at(cx - 7., 40.));
            b.line_to(at(x + 14., SY));
            b.line_to(at(x + w - 14., SY));
            b.line_to(at(cx + 7., 40.));
            b.close();
            if let Ok(p) = b.build() {
                window.paint_path(p, hsla(c::MINT, 0.26 * breathe));
            }
        }
        let (fill, stroke) = match *st {
            "ok" => (hsla(c::MINT, 0.2), hsla(c::MINT, 1.)),
            "warn" => (hsla(c::AMBER, 0.18), hsla(c::AMBER, 1.)),
            "bad" => (hsla(c::CORAL, 0.14), hsla(c::CORAL, 1.)),
            "now" => (hsla(0xffffff, 0.06), hsla(c::LAMP, 1.)),
            _ => (hsla(0xffffff, 0.06), hsla(0xffffff, 0.2)),
        };
        window.paint_quad(
            gpui::fill(Bounds::new(at(x + 6., SY), gpui::size(px(w - 12.), px(26.))), fill)
                .corner_radii(px(2.))
                .border_widths(px(1.))
                .border_color(stroke),
        );
        if matches!(*st, "ok" | "warn") {
            for (k, dx, dy) in dots {
                mark(window, k, o, dx, dy, 4.2);
            }
        }
        if now {
            // 走査線（1.5 秒で区間を渡る）
            let sweep = (t % 1.5) / 1.5 * 200.;
            window.paint_quad(gpui::fill(Bounds::new(at(x + 8. + sweep, SY - 2.), gpui::size(px(3.), px(30.))), rgb(c::BEAM)));
            // カメラとランプ
            window.paint_quad(
                gpui::fill(Bounds::new(at(cx - 28., 10.), gpui::size(px(56.), px(30.))), rgb(c::CAM))
                    .corner_radii(px(5.))
                    .border_widths(px(1.))
                    .border_color(rgb(c::LAMP)),
            );
            window.paint_quad(gpui::fill(Bounds::new(at(cx - 6., 19.), gpui::size(px(12.), px(12.))), rgb(c::LAMP)).corner_radii(px(6.)));
        }
    }
}

impl Render for Splash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.lock().map(|s| s.clone()).unwrap_or_else(|e| e.into_inner().clone());
        let t = st.elapsed();
        let failed = st.fail.is_some();
        let states: Vec<&'static str> = st.steps.iter().map(|s| s.state).collect();
        let (count, detail) = st.current();
        let vh = f32::from(window.viewport_size().height);
        let logo = if failed { 72. } else { 112. };

        // 名乗り
        let mut hero = div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .w(u(820.))
            .max_w(gpui::relative(0.9))
            .text_color(rgb(0xffffff))
            .children(self.icon.clone().map(|i| img(i).size(u(logo))))
            .child(
                div()
                    .mt(u(if failed { 12. } else { 22. }))
                    .text_size(u(if failed { 30. } else { 44. }))
                    .font_weight(FontWeight::BOLD)
                    .line_height(gpui::relative(1.15))
                    .child(st.name.clone()),
            )
            .child(div().mt(u(4.)).text_size(u(18.)).opacity(0.82).child(st.subtitle.clone()))
            .child(
                div()
                    .mt(u(12.))
                    .min_h(u(12.))
                    .text_size(u(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .opacity(0.78)
                    .child(if st.version.is_empty() { String::new() } else { spaced(&format!("VER {}", st.version)) }),
            );
        if let Some((title, why)) = &st.fail {
            hero = hero.child(self.fail_panel(title, why, cx));
        } else {
            let legs = div().grid().grid_cols(3).mt(u(10.)).text_size(u(13.5)).children(st.steps.iter().map(|s| {
                let (col, bold, pre) = match s.state {
                    "now" => (hsla(0xffffff, 1.), true, ""),
                    "ok" => (hsla(c::MINT, 1.), false, "✓ "),
                    "warn" => (hsla(c::AMBER, 1.), false, "! "),
                    "bad" => (hsla(c::CORAL, 1.), true, ""),
                    _ => (hsla(0xffffff, 0.72), false, ""),
                };
                div()
                    .flex()
                    .justify_center()
                    .text_color(col)
                    .when(bold, |d| d.font_weight(FontWeight::BOLD))
                    .child(format!("{pre}{}", s.title))
            }));
            hero = hero.child(
                div()
                    .flex()
                    .flex_col()
                    .w(u(720.))
                    .mt(u(40.))
                    .child(canvas(|_, _, _| {}, move |b, _, window, _| paint_run(b, &states, t, window)).w(u(720.)).h(u(140.)))
                    .child(legs)
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .gap(u(10.))
                            .mt(u(12.))
                            .min_h(u(19.))
                            .text_size(u(12.5))
                            .opacity(0.78)
                            .child(div().flex_none().child(format!("{count} / {}", st.steps.len())))
                            .child(div().max_w(u(640.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(detail)),
                    ),
            );
        }

        // 下に敷く板とローラーの淡い断面（何も伝えない飾り。読む物の後ろには来ない）
        let mh = vh * 0.46;
        let vw = f32::from(window.viewport_size().width);
        let motif = div()
            .absolute()
            .left_0()
            .bottom_0()
            .w_full()
            .h(u(mh))
            .child(div().absolute().left_0().w_full().top(u(mh * 330. / 400.)).h(u(mh * 14. / 400.)).bg(hsla(c::MINT, 0.04)))
            .children([100., 420., 740., 1060., 1380.].map(|x: f32| {
                let r = 26. * mh / 400.;
                let r = r.max(10.);
                div()
                    .absolute()
                    .left(u(x / 1600. * vw - r))
                    .top(u(mh * 372. / 400. - r))
                    .size(u(2. * r))
                    .rounded_full()
                    .border_3()
                    .border_color(hsla(c::MINT, 0.08))
            }));
        div()
            .id("splash")
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .size_full()
            .overflow_hidden()
            .bg(rgb(c::NAVY))
            // 地: 上 35% で明るい青へ、下へ深い藍へ（CSS の radial-gradient の代わり。GPUI は 2 色の線形だけなので 2 枚に分ける）
            .child(div().absolute().left_0().top_0().w_full().h(gpui::relative(0.35)).bg(linear_gradient(
                180.,
                linear_color_stop(rgb(c::NAVY), 0.),
                linear_color_stop(rgb(c::BLUE), 1.),
            )))
            .child(div().absolute().left_0().bottom_0().w_full().h(gpui::relative(0.65)).bg(linear_gradient(
                180.,
                linear_color_stop(rgb(c::BLUE), 0.),
                linear_color_stop(rgb(c::DEEP), 1.),
            )))
            .font_family(crate::theme::ui_font())
            .text_size(u(15.))
            .child(motif)
            .child(hero)
            .child(
                div()
                    .absolute()
                    .right(u(24.))
                    .bottom(u(18.))
                    .font_family(mono_font())
                    .text_size(u(12.))
                    .text_color(rgba(0xffffff99))
                    .child(format!("{:.1} 秒", t)),
            )
    }
}

/// 字の間を空ける（版の字。CSS の letter-spacing の代わり）。
fn spaced(t: &str) -> String {
    t.chars().map(|c| c.to_string()).collect::<Vec<_>>().join("\u{2009}")
}

impl Splash {
    /// 止まったとき: 白い面に「次にすること」（主）と理由（控え・コピーできる）。
    fn fail_panel(&self, title: &str, why: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let next = hint(&format!("{title}\n{why}"));
        let copied = self.copied.is_some_and(|c| c.elapsed() < Duration::from_millis(1600));
        let why_s: SharedString = why.to_string().into();
        let label = |t: &'static str| div().text_color(rgb(c::WARN)).text_size(u(13.)).font_weight(FontWeight::BOLD).child(t);
        div()
            .w(u(820.))
            .max_w(gpui::relative(1.))
            .mt(u(34.))
            .px(u(28.))
            .py(u(24.))
            .rounded(u(16.))
            .bg(rgb(0xffffff))
            .text_color(rgb(c::INK))
            .shadow_lg()
            .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child(title.to_string()))
            .child(div().text_color(rgb(c::MUTED)).text_size(u(13.)).child("直したら、この窓を閉じて開き直してください。"))
            .children(next.map(|n| {
                div()
                    .mt(u(14.))
                    .px(u(16.))
                    .py(u(14.))
                    .rounded(u(10.))
                    .border_1()
                    .border_color(rgb(0xf0d9a8))
                    .relative()
                    .overflow_hidden()
                    .child(div().absolute().left_0().top_0().bottom_0().w(u(4.)).bg(rgb(c::AMBER)))
                    .child(label("次にすること"))
                    .child(div().mt(u(2.)).text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).line_height(gpui::relative(1.7)).child(n))
            }))
            .child(
                div()
                    .mt(u(14.))
                    .child(
                        div().flex().items_center().justify_between().child(label("理由")).child(
                            div()
                                .id("copy")
                                .h(u(26.))
                                .px(u(10.))
                                .flex()
                                .items_center()
                                .rounded(u(6.))
                                .border_1()
                                .border_color(rgb(c::LINE))
                                .bg(rgb(0xffffff))
                                .text_size(u(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(|s| s.border_color(rgb(c::TEAL)).text_color(rgb(c::TEAL)))
                                .on_click(cx.listener(move |me, _, _, cx| {
                                    // 問い合わせるときに写せる
                                    cx.write_to_clipboard(ClipboardItem::new_string(why_s.to_string()));
                                    me.copied = Some(Instant::now());
                                    cx.notify();
                                }))
                                .child(if copied { "コピーしました" } else { "理由をコピー" }),
                        ),
                    )
                    .child(
                        div()
                            .id("why")
                            .mt(u(6.))
                            .max_h(u(180.))
                            .overflow_y_scroll()
                            .px(u(12.))
                            .py(u(10.))
                            .rounded(u(8.))
                            .bg(rgb(c::CODE))
                            .text_color(rgb(c::MUTED))
                            .font_family(mono_font())
                            .text_size(u(12.))
                            .line_height(gpui::relative(1.6))
                            .child(why.to_string()),
                    ),
            )
    }
}

/// 撮影の場面（試しの窓の根を起動画面に替える）。アイコンは作るとき build.rs が書く desktop/splash/icon.png。
pub fn scenes() -> Vec<Scene> {
    fn show(window: &mut Window, cx: &mut gpui::App, f: fn(&mut SplashState)) {
        let mut s = SplashState::new("DefectTrace", "検査計画像ビュワー");
        s.set_version(env!("CARGO_PKG_VERSION"));
        f(&mut s);
        let shared: SplashShared = Arc::new(Mutex::new(s));
        let icon = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../splash/icon.png")).ok();
        window.replace_root(cx, move |window, cx| {
            let mut v = Splash::new(shared, window, cx);
            if let Some(png) = icon {
                v.icon = Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)));
            }
            v
        });
    }
    vec![
        Scene { name: "splash", run: |w, cx| show(w, cx, |_| {}), settle_ms: 300 },
        Scene {
            name: "splash-update",
            run: |w, cx| {
                show(w, cx, |s| {
                    s.step("program", "ok", "C:\\DefectTrace\\program");
                    s.step("update", "now", "新しい版が配られていないか確かめています…");
                })
            },
            settle_ms: 300,
        },
        Scene {
            name: "splash-fail",
            run: |w, cx| {
                show(w, cx, |s| {
                    s.step("program", "ok", "");
                    s.fail(
                        "配る版を取り込めません",
                        "\\\\server\\share\\90_Releases\\DefectTrace\\versions\\4.0.1 に届きません（アクセスが拒否されました）",
                    );
                })
            },
            settle_ms: 300,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_step_moves_the_camera_to_the_next() {
        let mut s = SplashState::new("DefectTrace", "検査計画像ビュワー");
        assert_eq!(s.current(), (1, "exe と並ぶ program フォルダ".to_string()));
        s.step("program", "ok", "C:\\app\\program");
        assert_eq!(s.steps[1].state, "now");
        assert_eq!(s.current().0, 2);
        s.step("update", "ok", "");
        s.step("open", "ok", "");
        assert_eq!(s.current().0, 3);
    }

    #[test]
    fn a_failure_marks_the_current_step_and_finds_the_next_thing_to_do() {
        let mut s = SplashState::new("DefectTrace", "");
        s.step("program", "ok", "");
        s.fail("配る版を取り込めません", "…");
        assert_eq!(s.steps[1].state, "bad");
        assert!(hint("配る版を取り込めません").is_some());
        assert!(hint("ほかの理由").is_none());
    }
}
