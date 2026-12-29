//! 起動画面（版 4.14 の desktop/splash/index.html を移した物）。窓（main.rs）が確かめた事実だけで進み具合を言う:
//! ① アプリの中身を探す ② 新しい版を確かめる ③ 画面を開く。
//!
//! 窓は裏の糸から `SplashState` を書き（step・fail・set_version）、画面は描き直すたび（33ms ごと）に読む。
//! state: wait（まだ）・now（いま）・ok（済んだ）・warn（注意しつつ進む）・bad（止まった）。
//! 絵は検査ライン（決め方の記録: program/tools/proposals/2026-12-27-splash.json）。アルミニウム板が、
//! ロールに沿った頂点を検査カメラに撮られながら手前へ流れ、線を越えた所から検査済みになって欠陥に枠が付く。板の先が、段が済むごとに次の区切りを越え、区切りの灯が
//! 左の列の段と同じ印になる（済 ✓・いま ●・まだ ○・止まった ✕）。絵は作るとき xtask/src/splash.rs が描き、ここは重ねて動かすだけ。
//! 止まったら、左の列はそのまま（どの段で止まったかが分かる）、右の白い面に「次にすること」を主に、理由は控えに（コピーできる）。

use crate::theme::{mono_font, u};
use crate::views::Scene;
use gpui::prelude::*;
use gpui::{
    canvas, div, img, point, px, rgb, size, Bounds, ClipboardItem, Context, FontWeight, Hsla, ImageSource, PathBuilder, Pixels,
    RenderImage, Rgba, SharedString, Task, Window,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/splash_art.rs"));

/// 起動画面の色（藍の地・青緑・琥珀。起動画面だけの色。橙は絵の中の欠陥の枠と、止まった段だけに使う）。
mod c {
    pub const NAVY: u32 = 0x0a1b30;
    pub const VEIL: u32 = 0x071322;
    pub const MINT: u32 = 0x7be6ea;
    pub const WAIT: u32 = 0xb3c2cf;
    pub const WARNED: u32 = 0xffc066;
    pub const CORAL: u32 = 0xff9a80;
    pub const TEAL: u32 = 0x2f7d78;
    pub const AMBER: u32 = 0xe6a52e;
    pub const INK: u32 = 0x1b2733;
    pub const MUTED: u32 = 0x5d6b77;
    pub const LINE: u32 = 0xdbe3e9;
    /// 板の汚れ・見つけた印の枠・枠の中の照り
    pub const STAIN: u32 = 0x0b1a26;
    pub const FOUND: u32 = 0xf37542;
    pub const GLOW: u32 = 0xffd9e6;
    pub const WARN: u32 = 0x8a5a00;
    pub const CODE: u32 = 0xf5f7f9;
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

    /// 済んだ段の数（頭から続けて）
    fn done(&self) -> usize {
        self.steps.iter().take_while(|s| s.state == "ok").count()
    }

    fn elapsed(&self) -> f32 {
        self.ended.unwrap_or_else(Instant::now).duration_since(self.started).as_secs_f32()
    }
}

/// 板の先の動き（板の x で測る）。段が済むと次の区切りを越え、いまの段では次の区切りの手前まで、だんだんゆっくり進む
/// （区切りを越えるのは、窓が確かめた後だけ）。
struct Motion {
    head: f32,
    done: usize,
    /// いまの段に入ってからの秒
    since: f32,
}

impl Motion {
    fn new() -> Self {
        Motion { head: TRAVEL[0], done: 0, since: 0. }
    }

    fn advance(&mut self, done: usize, dt: f32) {
        self.since = if done == self.done { self.since + dt } else { 0. };
        self.done = done;
        let gate = |k: usize| GATES.get(k).map_or(TRAVEL[1], |g| g[0]);
        let from = if done == 0 { TRAVEL[0] } else { gate(done - 1) + 0.03 };
        let goal = if done >= GATES.len() { gate(done) } else { from + (gate(done) - from) * (0.88 - 0.55 * (-self.since / 2.5).exp()) };
        self.head += (goal - self.head).max(0.) * (1. - (-dt / 0.16).exp());
    }
}

/// 板に付いた汚れ。板の先からの長さで置くので、板が進めば同じだけ進む（板の上を滑らない）。
struct Stain {
    /// 板の先からの長さ・幅の向きの置き場（板の幅の半分を 1 とする）・長さの半分
    behind: f32,
    z: f32,
    long: f32,
}

/// z 0.45 の列は、同じ間隔でくり返す（ロールの傷や汚れは、ロールの 1 回りごとに付く。このアプリが見つける物）
const STAINS: [Stain; 11] = {
    const fn stain(behind: f32, z: f32, long: f32) -> Stain {
        Stain { behind, z, long }
    }
    [
        stain(0.40, 0.45, 0.16),
        stain(0.95, -0.62, 0.20),
        stain(1.65, 0.45, 0.16),
        stain(2.25, -0.12, 0.19),
        stain(2.90, 0.45, 0.16),
        stain(3.55, -0.70, 0.20),
        stain(4.15, 0.45, 0.16),
        stain(4.80, 0.00, 0.18),
        stain(5.40, 0.45, 0.16),
        stain(6.10, -0.52, 0.20),
        stain(6.65, 0.45, 0.16),
    ]
};

/// 見えている汚れ 1 つ: 板の x と、枠の濃さ（撮る線を越えると付く）。
/// 撮る線のすぐ奥（板が山の陰に入る所）と、板の始まりより奥は None。
fn seen(stain: &Stain, head: f32) -> Option<(f32, f32)> {
    let x = head - stain.behind;
    let hidden = x < FROM + 2. * stain.long || (-APART..-stain.long).contains(&x);
    (!hidden).then(|| (x, ((x - 0.14) / 0.22).clamp(0., 1.)))
}

/// 地に重ねる絵の名前（下から）と、窓の大きさに合わせた物
const LAYERS: [&str; 2] = ["strip", "over"];
type Layers = [Arc<RenderImage>; 2];

/// 起動画面。
pub struct Splash {
    state: SplashShared,
    icon: Arc<RenderImage>,
    word: Arc<RenderImage>,
    ground: Arc<RenderImage>,
    /// 地に重ねる絵（元の絵。検査した板・板の手前の物）と、窓の大きさに合わせた物（合わせた大きさ・絵）
    layers: [image::RgbaImage; 2],
    fitted: Option<(Fit, Layers)>,
    motion: Motion,
    drawn: Instant,
    /// 「理由をコピー」を押した時刻（1.6 秒「コピーしました」）
    copied: Option<Instant>,
    _tick: Task<()>,
}

/// 描き直しの間（板の動きがなめらかに見える間）
const FRAME_TIME: Duration = Duration::from_millis(33);

impl Splash {
    pub fn new(state: SplashShared, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 描き直し続ける（窓が書いた状態を読む・経過の秒・板の動き）
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(FRAME_TIME).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        });
        Splash {
            state,
            icon: picture(open("icon")),
            word: picture(open("word")),
            ground: picture(open("ground")),
            layers: LAYERS.map(open),
            fitted: None,
            motion: Motion::new(),
            drawn: Instant::now(),
            copied: None,
            _tick: tick,
        }
    }

    /// 窓の大きさに合わせた、地に重ねる絵（窓の大きさが変わったときだけ作り直す）。
    fn layers_for(&mut self, fit: Fit, window: &mut Window, cx: &mut Context<Self>) -> Layers {
        if self.fitted.as_ref().is_none_or(|(f, _)| *f != fit) {
            let new = [0, 1].map(|i| picture(fit.sample(&self.layers[i], seat(LAYERS[i]))));
            for old in self.fitted.replace((fit, new)).into_iter().flat_map(|(_, old)| old) {
                cx.drop_image(old, Some(window));
            }
        }
        self.fitted.as_ref().expect("いま入れた").1.clone()
    }
}

fn part(name: &str) -> &'static (&'static str, [f32; 4], &'static [u8]) {
    PARTS.iter().find(|p| p.0 == name).expect("作るとき描いた絵")
}

fn seat(name: &str) -> [f32; 4] {
    part(name).1
}

fn open(name: &str) -> image::RgbaImage {
    image::load_from_memory(part(name).2).expect("作るとき描いた絵").into_rgba8()
}

/// GPUI の絵にする（色の並びは BGRA）。
fn picture(mut im: image::RgbaImage) -> Arc<RenderImage> {
    for p in im.pixels_mut() {
        p.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(im)]))
}

/// 絵 name を、幅 w で出す。
fn sized(im: &Arc<RenderImage>, name: &str, w: f32) -> gpui::Img {
    let [_, _, pw, ph] = seat(name);
    img(ImageSource::Render(im.clone())).flex_none().w(u(w)).h(u(w * ph / pw))
}

fn hsla(v: u32, a: f32) -> Hsla {
    let mut c: Rgba = rgb(v);
    c.a = a;
    c.into()
}

/// 段の色
fn tone(state: &str) -> Hsla {
    match state {
        "ok" => hsla(c::MINT, 1.),
        "now" => hsla(0xffffff, 1.),
        "warn" => hsla(c::WARNED, 1.),
        "bad" => hsla(c::CORAL, 1.),
        _ => hsla(c::WAIT, 1.),
    }
}

/// 段の印の中の形（印の大きさを 1 とした折れ線）。字ではなく線で描く（小さくても太さが揃い、字体に左右されない）。
fn sign(state: &str) -> &'static [&'static [[f32; 2]]] {
    match state {
        "ok" => &[&[[0.26, 0.52], [0.43, 0.69], [0.74, 0.34]]],
        "warn" => &[&[[0.5, 0.22], [0.5, 0.56]], &[[0.5, 0.70], [0.5, 0.80]]],
        "bad" => &[&[[0.31, 0.31], [0.69, 0.69]], &[[0.69, 0.31], [0.31, 0.69]]],
        _ => &[],
    }
}

/// 段の印（済 ✓・いま ●・まだ ○・注意 !・止まった ✕）。左の列と、絵の中の区切りの灯の両方に使う。
fn bead(state: &str, size: f32) -> gpui::Div {
    let col = tone(state);
    let d = div().flex_none().relative().flex().items_center().justify_center().size(u(size)).rounded_full();
    let lines = sign(state);
    match state {
        "now" => d.border_2().border_color(col).bg(rgb(c::VEIL)).child(div().size(u(size * 0.42)).rounded_full().bg(col)),
        _ if lines.is_empty() => d.border_2().border_color(col).bg(rgb(c::VEIL)),
        _ => d.bg(col).child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    for line in lines {
                        let mut p = PathBuilder::stroke(b.size.width * 0.13);
                        for (i, [x, y]) in line.iter().enumerate() {
                            let at = b.origin + point(b.size.width * *x, b.size.height * *y);
                            if i == 0 {
                                p.move_to(at)
                            } else {
                                p.line_to(at)
                            }
                        }
                        if let Ok(p) = p.build() {
                            window.paint_path(p, rgb(c::VEIL));
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        ),
    }
}

/// 絵を窓いっぱいに広げる置き方（画面の画素で測る。余りは切る。検査機の梁と、いちばん手前の区切りの両方が残るよう、上を多めに切る）。
#[derive(Clone, Copy, PartialEq, Debug)]
struct Fit {
    /// 論理 px → 画素
    scale: f32,
    /// 絵の全体の左上と大きさ（画素。整数）
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Fit {
    fn new(vw: f32, vh: f32, scale: f32) -> Fit {
        let (vw, vh) = (vw * scale, vh * scale);
        let k = (vw / FRAME[0]).max(vh / FRAME[1]);
        let (w, h) = ((FRAME[0] * k).round(), (FRAME[1] * k).round());
        Fit { scale, x: ((vw - w) * 0.8).round(), y: ((vh - h) * 0.75).round(), w, h }
    }

    /// 絵の中の点（FRAME の測り方）→ 画素
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        [self.x + x / FRAME[0] * self.w, self.y + y / FRAME[1] * self.h]
    }

    /// 絵の 1（FRAME の測り方）が、画面では何論理 px か
    fn unit(&self) -> f32 {
        self.h / FRAME[1] / self.scale
    }

    /// 囲み（FRAME の測り方）が占める画素（左・上・幅・高さ。端の画素まで絵がある所）
    fn cover(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let ([x0, y0], [x1, y1]) = (self.at(x, y), self.at(x + w, y + h));
        // 画素ちょうどの端を、小数の誤差で 1 画素内側へ寄せない
        const NEAR: f32 = 0.01;
        let ([x0, y0], [x1, y1]) = ([x0, y0].map(|v| (v - NEAR).ceil()), [x1, y1].map(|v| (v + NEAR).floor()));
        [x0, y0, x1 - x0, y1 - y0]
    }

    fn bounds(&self, [x, y, w, h]: [f32; 4]) -> Bounds<Pixels> {
        let v = |v: f32| px(v / self.scale);
        Bounds::new(point(v(x), v(y)), size(v(w), v(h)))
    }

    /// 囲み at に置く絵を、画面の画素ちょうどの大きさにする（となりの 4 点をならす。画面が ground を縮めるのと同じならし方なので、重ねてもずれない）。
    fn sample(&self, im: &image::RgbaImage, at: [f32; 4]) -> image::RgbaImage {
        let [left, top, w, h] = self.cover(at);
        let sharp = im.width() as f32 / at[2];
        // 画素の番号 → 元の絵の 2 点と、後ろの点の重さ（1/256）
        let axis = |n: f32, from: f32, all: f32, frame: f32, start: f32, len: u32| -> Vec<(u32, u32, u32)> {
            (0..n as u32)
                .map(|i| {
                    let v = (((from + i as f32 + 0.5) / all * frame - start) * sharp - 0.5).clamp(0., (len - 1) as f32);
                    (v as u32, (v as u32 + 1).min(len - 1), (v.fract() * 256.) as u32)
                })
                .collect()
        };
        let (xs, ys) =
            (axis(w, left - self.x, self.w, FRAME[0], at[0], im.width()), axis(h, top - self.y, self.h, FRAME[1], at[1], im.height()));
        let (src, stride) = (im.as_raw(), im.width() as usize * 4);
        let mut out = Vec::with_capacity(xs.len() * ys.len() * 4);
        for (y0, y1, ty) in ys {
            let (a, b) = (&src[y0 as usize * stride..][..stride], &src[y1 as usize * stride..][..stride]);
            for (x0, x1, tx) in &xs {
                // 色は透け具合の重みでならす（透けた所の色を縁へ混ぜない）
                let four = [(a, x0, 256 - ty, 256 - tx), (a, x1, 256 - ty, *tx), (b, x0, ty, 256 - tx), (b, x1, ty, *tx)].map(
                    |(row, x, ky, kx)| {
                        let p = &row[*x as usize * 4..][..4];
                        (p, (ky * kx) as u64 * p[3] as u64)
                    },
                );
                let all: u64 = four.iter().map(|(_, k)| k).sum();
                for c in 0..3 {
                    out.push(((four.iter().map(|(p, k)| p[c] as u64 * k).sum::<u64>() + all / 2) / all.max(1)) as u8);
                }
                out.push(((all + (1 << 15)) >> 16) as u8);
            }
        }
        image::RgbaImage::from_raw(w as u32, h as u32, out).expect("大きさどおりに詰めた")
    }
}

/// 板の上の点（板の x・幅の向き〈板の幅の半分を 1〉・面からの高さ）の、絵の中の置き場（FRAME の測り方）。
fn on_strip(x: f32, z: f32, up: f32) -> [f32; 2] {
    let v = ((x - FROM) / STEP).clamp(0., (ROWS.len() - 1) as f32 - 0.001);
    let (a, b) = (ROWS[v as usize], ROWS[v as usize + 1]);
    let [x, y, deep] = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * v.fract() + ACROSS[i] * z + UP[i] * up);
    [x / deep, y / deep]
}

/// 汚れと、見つけた印の枠を、板の面に沿って描く（どちらも板と一緒に動く）。
fn paint_stains(head: f32, mut fill: impl FnMut(&[[f32; 2]], Hsla)) {
    for stain in &STAINS {
        let Some((x, found)) = seen(stain, head) else { continue };
        // 山の陰に入る所で切る
        let at = |dx: f32, dz: f32| on_strip(if x < 0. { (x + dx).min(-APART) } else { (x + dx).max(0.) }, stain.z + dz, 0.);
        const WIDE: f32 = 0.042;
        let [hx, hz] = [stain.long + 0.10, WIDE + 0.098];
        if found > 0. {
            let side = |z: f32| (0..=6).map(move |i| (hx * (i as f32 / 3. - 1.), z));
            let area: Vec<_> = side(-hz).chain(side(hz).collect::<Vec<_>>().into_iter().rev()).map(|(x, z)| at(x, z)).collect();
            fill(&area, hsla(c::GLOW, 0.17 * found));
        }
        // 薄い輪を重ねて、縁と両端をぼかす
        for ring in RINGS {
            let ring: Vec<_> = ring.iter().map(|[u, t]| at(t * stain.long, u * WIDE)).collect();
            fill(&ring, hsla(c::STAIN, 1. - 0.38_f32.powf(1. / RINGS.len() as f32)));
        }
        if found > 0. {
            const LEG: [f32; 2] = [0.086, 0.073];
            const THIN: f32 = 0.022;
            for (sx, sz) in [(-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
                let hook = [(0., 0.), (LEG[0], 0.), (LEG[0], THIN), (THIN, THIN), (THIN, LEG[1]), (0., LEG[1])];
                fill(&hook.map(|(dx, dz)| at(sx * (hx - dx), sz * (hz - dz))), hsla(c::FOUND, found));
            }
        }
    }
}

/// 検査ライン: 地に、検査した板（板の先まで）・汚れと枠・板の手前の物を順に重ね、先の縁と検査の線の光を引く
/// （layers: 重ねる絵と、板の先の x。t: 経過の秒。線は息をするように明るさが変わる）。板が無いとき（止まった画面）は地だけ。
fn paint_line(fit: Fit, ground: Arc<RenderImage>, layers: Option<(Layers, f32)>, t: f32, window: &mut Window) {
    let whole = fit.bounds([fit.x, fit.y, fit.w, fit.h]);
    let show = |part: Bounds<Pixels>, all: Bounds<Pixels>, im: &Arc<RenderImage>, window: &mut Window| {
        if let Err(e) = window.paint_image(part, all, Default::default(), im.clone(), 0, false) {
            eprintln!("起動画面の絵を描けません: {e}");
        }
    };
    show(whole, whole, &ground, window);
    let Some(([strip, over], head)) = layers else { return };
    let place = |[x, y]: [f32; 2]| fit.at(x, y);
    // 板の先の縁（線の太さの角が左へはみ出さず、右はこちらを向いた横の縁の厚みまで届く）
    let front = [-0.996, 1.008].map(|z| place(on_strip(head, z, -0.012)));
    // 板の先は斜めなので、細い柱に分けて柱ごとの高さまで見せる（段は先の縁の線に隠れる）
    const COLUMN: f32 = 6.;
    let [x, y, w, h] = fit.cover(seat("strip"));
    let [[x0, y0], [x1, y1]] = front;
    for i in 0..(w / COLUMN).ceil() as usize {
        let left = i as f32 * COLUMN;
        let col = COLUMN.min(w - left);
        let down = y0 + (x + left + col / 2. - x0) * (y1 - y0) / (x1 - x0) - y;
        show(fit.bounds([x + left, y, col, down.round().clamp(0., h)]), fit.bounds([x, y, w, h]), &strip, window);
    }
    let pen = |[x, y]: [f32; 2]| point(px(x / fit.scale), px(y / fit.scale));
    paint_stains(head, |points, col| {
        let mut p = PathBuilder::fill();
        p.add_polygon(&points.iter().map(|v| pen(place(*v))).collect::<Vec<_>>(), true);
        if let Ok(p) = p.build() {
            window.paint_path(p, col);
        }
    });
    let all = fit.bounds(fit.cover(seat("over")));
    show(all, all, &over, window);
    let mut line = |[a, b]: [[f32; 2]; 2], wide: f32, col: Hsla| {
        let mut p = PathBuilder::stroke(px(wide * fit.unit()));
        p.move_to(pen(a));
        p.line_to(pen(b));
        if let Ok(p) = p.build() {
            window.paint_path(p, col);
        }
    };
    let breath = 0.5 - 0.5 * (t / 1.6 * std::f32::consts::TAU).cos();
    for w in [4., 10., 18.] {
        line([-1., 1.].map(|z| place(on_strip(0., z, 0.))), w, hsla(0xe8fdff, 0.16 * breath));
    }
    for (w, a) in [(20., 0.08), (12., 0.14), (5., 1.)] {
        line(front, w, hsla(c::MINT, a));
    }
}

impl Render for Splash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.lock().map(|s| s.clone()).unwrap_or_else(|e| e.into_inner().clone());
        let t = st.elapsed();
        if st.fail.is_none() {
            // 止まっていた間（窓を隠した など）の分は 1 コマに詰めない
            self.motion.advance(st.done(), self.drawn.elapsed().as_secs_f32().min(0.1));
        }
        self.drawn = Instant::now();
        let view = window.viewport_size();
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        let fit = Fit::new(vw, vh, window.scale_factor());

        // 止まったときは、検査した板と灯を出さない（沈めた絵の中では読めず、白い面の下から切れ端がのぞく。段は左の列にある）
        let ground = self.ground.clone();
        let layers = st.fail.is_none().then(|| (self.layers_for(fit, window, cx), self.motion.head));
        let lamps = st.steps.iter().zip(GATES).filter(|_| st.fail.is_none()).map(|(s, [_, x, y])| {
            let ([x, y], r) = (fit.at(x, y).map(|v| v / fit.scale), 9. * fit.unit().min(1.));
            div().absolute().left(u(x - r)).top(u(y - r)).child(bead(s.state, 2. * r))
        });
        let line = div()
            .absolute()
            .inset_0()
            .child(canvas(|_, _, _| {}, move |_, _, window, _| paint_line(fit, ground, layers, t, window)).absolute().size_full())
            .children(lamps);

        // 左の列: 名乗りと段
        let (_, detail) = st.current();
        let last = st.steps.len();
        let steps = st.steps.iter().enumerate().map(|(i, s)| {
            let current = CURRENT.contains(&s.state);
            let rail = div().w(u(2.)).flex_1().bg(if s.state == "ok" { hsla(c::MINT, 0.8) } else { hsla(c::WAIT, 0.35) });
            let text = div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(u(18.))
                        .line_height(u(22.))
                        .text_color(tone(s.state))
                        .when(current, |d| d.font_weight(FontWeight::BOLD))
                        .child(s.title),
                )
                .when(current && st.fail.is_none(), |d| {
                    d.child(
                        div()
                            .mt(u(5.))
                            .text_size(u(14.))
                            .text_color(hsla(0xffffff, 0.84))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(detail.clone()),
                    )
                });
            div()
                .flex()
                .gap(u(16.))
                .h(u(if i + 1 < last { 68. } else { 46. }))
                .child(div().flex().flex_col().items_center().child(bead(s.state, 22.)).when(i + 1 < last, |d| d.child(rail)))
                .child(text)
        });
        let version = if st.version.is_empty() { String::new() } else { format!("版 {}", st.version) };
        let width = (vw * 0.29).min(500.);
        let column = div()
            .absolute()
            .left(u(vw * 0.065))
            .top_0()
            .h_full()
            .w(u(width))
            .flex()
            .flex_col()
            .justify_center()
            // 絵の角丸の外の空き（3px）の分だけ左へ出し、名前の左の端に揃える
            .child(sized(&self.icon, "icon", 84.).ml(u(-3.)))
            .child(sized(&self.word, "word", width).mt(u(18.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .mt(u(14.))
                    .text_size(u(18.))
                    .text_color(hsla(0xffffff, 0.9))
                    .child(st.subtitle.clone())
                    .when(!version.is_empty(), |d| d.child(div().w(u(1.)).h(u(15.)).bg(hsla(0xffffff, 0.4))))
                    .child(div().text_size(u(15.)).text_color(hsla(0xffffff, 0.8)).child(version)),
            )
            // 右の空きは、狭い窓で説明の字が絵の中の灯に触れないため
            .child(div().mt(u(44.)).pr(u(20.)).flex().flex_col().children(steps));

        div()
            .id("splash")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(c::NAVY))
            .font_family(crate::theme::ui_font())
            .text_size(u(15.))
            .text_color(rgb(0xffffff))
            .child(line)
            .when_some(st.fail.as_ref(), |d, (title, why)| {
                let left = vw * 0.065 + width + 48.;
                d.child(div().absolute().inset_0().bg(hsla(c::VEIL, 0.74))).child(
                    div()
                        .absolute()
                        .left(u(left))
                        .top_0()
                        .h_full()
                        .w(u((vw - left - 48.).min(820.)))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .child(self.fail_panel(title, why, cx)),
                )
            })
            .child(column)
            .child(
                div()
                    .absolute()
                    .right(u(24.))
                    .bottom(u(18.))
                    .text_size(u(12.5))
                    .text_color(hsla(0xffffff, 0.8))
                    .child(format!("{t:.1} 秒")),
            )
    }
}

impl Splash {
    /// 止まったとき: 白い面に「次にすること」（主）と理由（控え・コピーできる）。
    fn fail_panel(&self, title: &str, why: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let next = hint(&format!("{title}\n{why}"));
        let copied = self.copied.is_some_and(|c| c.elapsed() < Duration::from_millis(1600));
        let why_s: SharedString = why.to_string().into();
        let label = |t: &'static str| div().text_color(rgb(c::WARN)).text_size(u(13.)).font_weight(FontWeight::BOLD).child(t);
        div()
            .w_full()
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
                    .child(div().absolute().left_0().top_0().bottom_0().w(u(5.)).rounded_l(u(9.)).bg(rgb(c::AMBER)))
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

/// 撮影の場面（試しの窓の根を起動画面に替える）。
pub fn scenes() -> Vec<Scene> {
    fn show(window: &mut Window, cx: &mut gpui::App, f: fn(&mut SplashState)) {
        let mut s = SplashState::new("DefectTrace", "検査計画像ビュワー");
        s.set_version(env!("CARGO_PKG_VERSION"));
        f(&mut s);
        let shared: SplashShared = Arc::new(Mutex::new(s));
        window.replace_root(cx, move |window, cx| Splash::new(shared, window, cx));
    }
    vec![
        Scene { name: "splash", run: |w, cx| show(w, cx, |_| {}), settle_ms: 1500 },
        Scene {
            name: "splash-update",
            run: |w, cx| {
                show(w, cx, |s| {
                    s.step("program", "ok", "C:\\DefectTrace\\program");
                    s.step("update", "now", "新しい版が配られていないか確かめています…");
                })
            },
            settle_ms: 1500,
        },
        // 段が済むほど板が進む（汚れと枠が、板の先と同じだけ動くことを、並べて確かめる）
        Scene {
            name: "splash-open",
            run: |w, cx| {
                show(w, cx, |s| {
                    s.step("program", "ok", "");
                    s.step("update", "ok", "");
                    s.step("open", "now", "画面を開いています…");
                })
            },
            settle_ms: 1500,
        },
        Scene {
            name: "splash-done",
            run: |w, cx| show(w, cx, |s| ["program", "update", "open"].iter().for_each(|k| s.step(k, "ok", ""))),
            settle_ms: 1500,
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
            settle_ms: 1500,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_step_moves_on_to_the_next() {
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
    fn the_strip_crosses_a_gate_only_after_the_step_is_confirmed() {
        let mut m = Motion::new();
        for (done, gate) in GATES.iter().enumerate() {
            let before = m.head;
            for _ in 0..600 {
                m.advance(done, 0.033);
            }
            assert!(m.head > before, "待つ間も進む");
            assert!(m.head < gate[0], "確かめる前に区切り {done} を越えない");
        }
        for _ in 0..100 {
            m.advance(GATES.len(), 0.033);
        }
        assert!(m.head > GATES[2][0] && m.head <= TRAVEL[1], "全部済んだら最後の区切りを越える");
    }

    /// 汚れは板に付いているので、板の先と同じだけ進む。枠は撮る線を越えるまで付かず、越えたら付いたまま。
    #[test]
    fn the_stains_ride_on_the_strip() {
        let mut framed = 0;
        for stain in &STAINS {
            let steps: Vec<_> = (0..=500).map(|i| TRAVEL[0] + (TRAVEL[1] - TRAVEL[0]) * i as f32 / 500.).collect();
            for w in steps.windows(2) {
                let (Some(a), Some(b)) = (seen(stain, w[0]), seen(stain, w[1])) else { continue };
                assert!((b.0 - a.0 - (w[1] - w[0])).abs() < 1e-4, "板の先と違う速さで進む");
                assert!(b.1 >= a.1, "付いた枠が消える");
                assert!(b.0 > 0. || b.1 == 0., "撮る線の手前で枠が付く");
            }
            framed += seen(stain, TRAVEL[1]).is_some_and(|s| s.1 == 1.) as usize;
        }
        assert!(framed >= 3, "動く間に見つかる汚れが少ない: {framed}");
    }

    #[test]
    fn at_the_drawn_size_the_strip_is_used_as_it_is() {
        let im = open("strip");
        let sharp = im.width() as f32 / seat("strip")[2];
        let same = Fit::new(FRAME[0], FRAME[1], sharp).sample(&im, seat("strip"));
        assert_eq!(same.dimensions(), im.dimensions());
        let off = same.iter().zip(im.iter()).filter(|(a, b)| a.abs_diff(**b) > 1).count();
        assert_eq!(off, 0);
    }

    #[test]
    fn the_picture_fills_any_window() {
        for (w, h) in [(1728., 1152.), (1536., 864.), (1280., 720.), (3440., 1440.), (900., 1000.)] {
            let f = Fit::new(w, h, 1.5);
            assert!(f.x <= 0. && f.y <= 0. && f.x + f.w >= (w * 1.5_f32).floor() && f.y + f.h >= (h * 1.5_f32).floor(), "{w}x{h}: {f:?}");
        }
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
