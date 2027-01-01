//! 気づき（新しいロットの下見）: 人が開く前に中身（dt_core::scout）が見つけた「気をつけて見た方がよい理由」を、順に頼んで覚える。
//!
//! 頼む物: 木の見張り（tree/watch.rs）が読んだ、設備ごとの新しい 2 日のロットと、開いたロット。新しい方から 1 ロットずつ、裏で。
//! 出す所: ロットの木の行・開いているロットの札。どこでも同じ言葉・同じ色（すみれ色。人が付けた印〈済・注〉と混ざらない）。
//! 押すと、理由を確かめられる画面が開く（続き → 比較・ピッチ → ピッチ候補・多い → MAP）。確認済にしたロットの気づきは出さない。

use crate::api::api;
use crate::keys::{KeySpot, Spot};
use crate::marks::{id_of, marks};
use crate::model::{model, Lot, Mode, ModelEvent, View};
use crate::theme::{fs, pal, u};
use crate::views::{views, Scene};
use crate::widgets::tip;
use dt_core::text::text_of;
use gpui::prelude::*;
use gpui::{div, rgb, App, Context, Div, ElementId, Entity, Global, Stateful, Task};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

/// 頼むまでの間（開いたロットの読み込み・木の読み直しを先に）。
const WAIT: Duration = Duration::from_millis(1500);

/// 気づき 1 つ（中身の答えのまま）。
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    /// 札の短い言葉・1 行の文・出したわけ
    pub short: String,
    pub text: String,
    pub why: String,
    at: At,
}

/// 理由を確かめる所。
#[derive(Clone, Debug, PartialEq)]
enum At {
    /// 続き: 前のロット・面・幅位置
    Lane {
        prev: String,
        first: String,
        side: String,
        x: f64,
        lots: usize,
    },
    Pitch {
        back: bool,
        x: f64,
        pitch: f64,
    },
    Many,
}

impl Hint {
    fn parse(v: &Value) -> Hint {
        let n = |k: &str| v[k].as_f64().unwrap_or(0.0);
        let side = v["side"].to_string();
        let at = match v["what"].as_str() {
            Some("lane") => At::Lane {
                prev: text_of(&v["prev"]),
                first: text_of(&v["first"]),
                side,
                x: (n("x0") + n("x1")) / 2.0,
                lots: n("lots") as usize,
            },
            Some("pitch") => At::Pitch { back: side == "1", x: n("x"), pitch: n("pitch") },
            _ => At::Many,
        };
        Hint { short: text_of(&v["short"]), text: text_of(&v["text"]), why: text_of(&v["why"]), at }
    }

    /// 押すと開く画面の名前。
    fn place(&self) -> &'static str {
        match self.at {
            At::Lane { .. } => "比較",
            At::Pitch { .. } => "ピッチ候補",
            At::Many => "MAP",
        }
    }

    fn tip(&self) -> String {
        format!("{}\n{}\n押すと「{}」で確かめられます", self.text, self.why, self.place())
    }
}

/// 続きの筋 1 本（始まったロットの名前 first から、いちばん新しいロットの名前 last まで）。
pub struct Span {
    pub eq: String,
    side: String,
    x: f64,
    lots: usize,
    pub first: String,
    pub last: String,
}

impl Span {
    fn of(l: &Lot, h: &Hint) -> Option<Span> {
        let At::Lane { first, side, x, lots, .. } = &h.at else { return None };
        let first = dt_core::lot::name_of(std::path::Path::new(first));
        Some(Span { eq: l.eq.clone(), side: side.clone(), x: *x, lots: *lots, first, last: l.name.clone() })
    }
    /// 日・月の節 dir（名前 2026_10_25 など）の行が、筋の途中に挟まるか（新しいロットは上の日、始まりはこの日かそれより前）
    pub fn crosses(&self, eq: &str, dir: &str) -> bool {
        let cut = |s: &str| s.get(..dir.len()).unwrap_or(s).to_string();
        self.eq == eq && dir.starts_with(|c: char| c.is_ascii_digit()) && *cut(&self.first) <= *dir && *dir < *cut(&self.last)
    }
    pub fn covers(&self, eq: &str, name: &str) -> bool {
        self.eq == eq && self.first.as_str() <= name && name <= self.last.as_str()
    }
    fn holds(&self, h: &Hint) -> bool {
        matches!(&h.at, At::Lane { side, x, .. } if *side == self.side && (x - self.x).abs() <= 20.0)
    }
    /// ロット name の気づき h が、この筋の、いちばん新しくない所か（文は新しいロットに 1 度だけ出す）
    pub fn older(&self, eq: &str, name: &str, h: &Hint) -> bool {
        self.covers(eq, name) && self.holds(h) && name < self.last.as_str()
    }
}

#[derive(Default)]
pub struct Scout {
    /// ロットの場所 → (ロット, 気づき)
    got: HashMap<String, (Lot, Vec<Hint>)>,
    /// 頼む順番を待つロット（後ろから頼む。新しい物が後ろ）
    wait: Vec<Lot>,
    task: Option<Task<()>>,
    /// 今の続きで済んだ数（待ちが無くなれば 0 に戻る）
    done: usize,
    /// 撮影: 作り物の気づきを、本物の答えで上書きしない
    demo: bool,
}

#[derive(Clone)]
struct Handle(Entity<Scout>);
impl Global for Handle {}

pub fn install(cx: &mut App) {
    let e = cx.new(|cx| {
        cx.subscribe(&model(cx), |me: &mut Scout, _, e: &ModelEvent, cx| {
            if matches!(e, ModelEvent::LotOpened) {
                let lot = model(cx).read(cx).lot.clone();
                me.ask(lot.into_iter().collect(), &[], cx);
            }
        })
        .detach();
        Scout::default()
    });
    cx.set_global(Handle(e));
}

pub fn scout(cx: &App) -> Entity<Scout> {
    cx.global::<Handle>().0.clone()
}

impl Scout {
    /// 下見を頼む。まだ見ていないロットだけ。again: 検査の途中かもしれないロット（見ていても、もう 1 度）。
    pub fn ask(&mut self, lots: Vec<Lot>, again: &[String], cx: &mut Context<Self>) {
        let m = marks(cx);
        for l in lots {
            let seen = self.got.contains_key(&l.path) && !again.contains(&l.path);
            if !seen && !self.wait.iter().any(|w| w.path == l.path) && m.read(cx).state(&id_of(&l)) != "ok" {
                self.wait.push(l);
            }
        }
        self.wait.sort_by(|a, b| a.name.cmp(&b.name));
        if self.task.is_none() && !self.wait.is_empty() {
            self.task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(WAIT).await;
                while let Ok(Some(lot)) = this.update(cx, |me, _| me.wait.last().cloned()) {
                    let t = cx.update(|cx| api(cx).send(cx, "POST", "/api/scout", json!({"paths": [lot.path]})));
                    let r = t.await;
                    let _ = this.update(cx, |me, cx| me.take(lot, r.ok(), cx));
                }
                let _ = this.update(cx, |me, cx| {
                    (me.task, me.done) = (None, 0);
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    /// 答えを覚える（読めなかったロットは覚えず、次に頼まれたときにまた見る）。
    fn take(&mut self, lot: Lot, v: Option<Value>, cx: &mut Context<Self>) {
        if self.demo {
            return self.wait.clear();
        }
        self.wait.retain(|w| w.path != lot.path);
        self.done += 1;
        if let Some(a) = v.as_ref().and_then(|v| v[&lot.path]["found"].as_array()) {
            self.got.insert(lot.path.clone(), (lot, a.iter().map(Hint::parse).collect()));
        }
        cx.notify();
    }

    /// 下見の進み（済んだ数, 全部の数）。待ちが無い・開いた 1 ロットだけを見ている間は None。
    pub fn busy(&self) -> Option<(usize, usize)> {
        let all = self.done + self.wait.len();
        (!self.wait.is_empty() && all > 1).then_some((self.done, all))
    }

    /// ロットの気づき（確認済にしたロットは出さない）。
    pub fn of(&self, path: &str, cx: &App) -> &[Hint] {
        let Some((lot, h)) = self.got.get(path) else { return &[] };
        if marks(cx).read(cx).state(&id_of(lot)) == "ok" {
            return &[];
        }
        h
    }

    /// 節 path の下の、気づきのあるロット（新しい順）。
    pub fn under(&self, path: &str, cx: &App) -> Vec<(&Lot, &[Hint])> {
        let inside = |p: &str| p.strip_prefix(path).is_some_and(|r| r.is_empty() || r.starts_with(['/', '\\']) || path.is_empty());
        let mut v: Vec<(&Lot, &[Hint])> = self
            .got
            .values()
            .filter(|(l, _)| inside(&l.path))
            .map(|(l, _)| (l, self.of(&l.path, cx)))
            .filter(|x| !x.1.is_empty())
            .collect();
        v.sort_by(|a, b| b.0.name.cmp(&a.0.name));
        v
    }

    /// 線でつなぐ続きの筋。同じ設備の、面と幅位置が同じ物は、いちばん新しいロットの 1 本に。時期の重なる別の筋はつながない
    /// （線は 1 本しか引けない。つながない筋は、どのロットにも文を出す）。
    pub fn spans(&self, cx: &App) -> Vec<Span> {
        let mut out: Vec<Span> = vec![];
        for (l, h) in self.under("", cx) {
            for s in h.iter().filter_map(|h| Span::of(l, h)) {
                if !out.iter().any(|o| o.eq == s.eq && o.first <= s.last && s.first <= o.last) {
                    out.push(s);
                }
            }
        }
        out
    }

    /// 続きの気づき h（ロット l の物）が、もっと新しいロットまで続いていれば、いまのロットの数。
    fn grown(&self, l: &Lot, h: &Hint, cx: &App) -> Option<usize> {
        let newer = self.under("", cx).into_iter().flat_map(|(l, h)| h.iter().filter_map(move |h| Span::of(l, h)));
        newer.filter(|s| s.older(&l.eq, &l.name, h)).map(|s| s.lots).max()
    }

    /// 撮影・試験: 気づきがあることにする。
    pub fn pretend(&mut self, lot: Lot, found: &[Value], cx: &mut Context<Self>) {
        self.demo = true;
        self.wait.clear();
        self.got.insert(lot.path.clone(), (lot, found.iter().map(Hint::parse).collect()));
        cx.notify();
    }

    pub fn pretend_busy(&mut self, done: usize, wait: Vec<Lot>, cx: &mut Context<Self>) {
        (self.demo, self.done, self.wait, self.task) = (true, done, wait, Some(Task::ready(())));
        cx.notify();
    }
}

/// 気づきの根拠を開く（まだ開いていないロットなら、開いてから）。
pub fn show(lot: &Lot, h: &Hint, cx: &mut App) {
    let m = model(cx);
    m.update(cx, |m, cx| {
        m.set_mode(Mode::Images, cx);
        if m.lot.as_ref() != Some(lot) {
            m.open_lot(lot.clone(), cx);
        }
    });
    let v = views(cx);
    match &h.at {
        At::Lane { prev, side, x, .. } => {
            let b = Lot::from_path(prev, &lot.eq);
            v.compare.update(cx, |c, cx| c.show_lane(b, side.clone(), *x, h.why.clone(), cx));
            m.update(cx, |m, cx| m.set_view(View::Compare, cx));
        }
        At::Pitch { back, x, pitch } => {
            m.update(cx, |m, cx| m.set_view(View::Pitch, cx));
            v.pitch.update(cx, |p, cx| p.show_chain(lot.path.clone(), *back, *x, *pitch, cx));
        }
        At::Many => m.update(cx, |m, cx| m.set_view(View::Map, cx)),
    }
}

// ---------------------------------------------------------------- 見せ方

/// 気づきの札（すみれ色の塗り。新着の青・多量の赤と同じ強さで、見落とさない）。
pub fn tag(text: impl Into<gpui::SharedString>) -> Div {
    crate::widgets::flag(text, crate::widgets::Tone::Hint)
}

/// 気づきの判の幅（木の行の前の余白・理由の行の頭。済・注・新 の判と同じ大きさ）。
pub const STAMP_W: f32 = 16.5;

/// 気づきの判「気」（済・注・新 と同じ 1 字の判。理由の行の頭と、木の行の前で同じ形）。
pub fn stamp() -> Div {
    tag("気").px(u(2.))
}

/// ロットの気づきの判（指すと理由の全部、押すと 1 つ目の根拠の画面）。
pub fn lot_stamp(id: impl Into<ElementId>, lot: &Lot, h: &[Hint]) -> Stateful<Div> {
    let all: Vec<String> = h.iter().map(|h| format!("・{}", h.text)).collect();
    let (l, first) = (lot.clone(), h[0].clone());
    div()
        .id(id.into())
        .flex_none()
        .cursor_pointer()
        .tooltip(tip(format!("気づき（押すと「{}」で確かめられます）\n{}", first.place(), all.join("\n"))))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            show(&l, &first, cx)
        })
        .child(stamp())
}

/// 気づき 1 つの行（理由の文と ›。押すと根拠の画面）。mark: 頭に判を付ける（木の行の下では、行の判と重ねない）。
pub fn line(id: impl Into<ElementId>, lot: &Lot, h: &Hint, mark: bool, cx: &App) -> Stateful<Div> {
    let id = id.into();
    let (l, h2) = (lot.clone(), h.clone());
    let grown = scout(cx).read(cx).grown(lot, h, cx);
    div()
        .id(id.clone())
        .key_spot(id, Spot::default())
        .w_full()
        .min_w_0()
        .h(u(20.))
        .flex()
        .items_center()
        .gap(u(5.))
        .px(u(4.))
        .rounded(u(3.))
        .text_size(u(fs::SM))
        .text_color(rgb(pal::HINT))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal::HINT_BG)))
        .tooltip(tip(h.tip()))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            show(&l, &h2, cx)
        })
        .when(mark, |d| d.child(stamp()))
        .child(div().min_w_0().overflow_hidden().text_ellipsis().child(h.text.clone()))
        // 同じ続きを、木のいちばん新しいロットの行では「5 ロット続く」と言う。数が食い違って見えないように
        .children(grown.map(|n| div().flex_none().child(format!("→ いま {n} ロット"))))
        .child(div().flex_none().font_weight(gpui::FontWeight::BOLD).child("›"))
}

/// 下見の進みの字（無ければ None）。
pub fn busy_text(cx: &App) -> Option<String> {
    scout(cx).read(cx).busy().map(|(a, b)| format!("下見中 {a}/{b}"))
}

/// 開いているロットの気づきの判（ロットの札を中央に置いているとき）。
pub fn open_stamp(cx: &App) -> Option<Stateful<Div>> {
    let lot = model(cx).read(cx).lot.as_ref()?;
    let h = scout(cx).read(cx).of(&lot.path, cx);
    (!h.is_empty()).then(|| lot_stamp("hc-stamp", lot, h).key_spot("hc-stamp", Spot::default()))
}

/// 開いているロットの気づき（ロットの札の中）。
pub fn card_lines(cx: &App) -> Vec<gpui::AnyElement> {
    let Some(lot) = model(cx).read(cx).lot.clone() else { return vec![] };
    let h = scout(cx).read(cx).of(&lot.path, cx);
    h.iter().enumerate().map(|(k, h)| line(ElementId::Name(format!("hc-{k}").into()), &lot, h, true, cx).into_any_element()).collect()
}

/// 撮影の場面: 1 日に 14 ロットある木で、気づきのあるロットが混じる様子。
pub fn scenes() -> Vec<Scene> {
    fn setup(cx: &mut App) {
        let Some(open) = model(cx).read(cx).lot.clone() else { return };
        let known = views(cx).tree.read(cx).known_lots(&open.eq);
        let other = known.into_iter().map(|x| x.0).find(|l| l.name < open.name);
        let day = views(cx).tree.update(cx, |t, cx| t.pretend_day(&open, cx));
        let prev = other.map(|l| l.path).unwrap_or_default();
        let chain = views(cx).pitch.read(cx).first_chain(cx).unwrap_or((true, 812.0, 1.571, 6));
        let pitch = json!({"what": "pitch", "side": chain.0 as i64, "x": chain.1, "pitch": chain.2, "short": format!("ピッチ {:.2}m", chain.2),
            "text": format!("{} {:.0}mm に {:.3}m 間隔で {} 個", ["表", "裏"][chain.0 as usize], chain.1, chain.2, chain.3),
            "why": "長さ 120.4m から等間隔に並んでいます（たまたま並んだとは考えにくい列だけを出しています）"});
        let first = day.get(4).map(|l| l.path.clone()).unwrap_or_default();
        let lane = |n: usize| {
            json!({"what": "lane", "side": 1, "lots": n, "x0": 840, "x1": 860, "prev": prev, "first": first, "short": format!("{n} ロット続く"),
            "text": format!("裏 840〜860mm 汚れが {n} ロット続く"),
            "why": format!("同じ面・同じ幅位置に、2026/10/25 18:02 のロットから {n} ロットに出ています（その前の 26 ロットには出ていません）")})
        };
        let many = json!({"what": "many", "short": "汚れ 5 倍", "text": "汚れがふだんの 5 倍（1km に 62 件）",
            "why": "このロットは 148 件・1km あたり 62 件。同じ設備の前の 30 ロットの真ん中は 12 件"});
        scout(cx).update(cx, |s, cx| {
            s.pretend(open.clone(), &[lane(3), pitch.clone()], cx);
            for (i, f) in [(0, vec![lane(5)]), (1, vec![lane(4)]), (5, vec![many]), (9, vec![pitch])] {
                if let Some(l) = day.get(i) {
                    s.pretend(l.clone(), &f, cx);
                }
            }
        });
        views(cx).tree.update(cx, |t, cx| t.pretend_fresh(day.iter().take(2).cloned().collect(), cx));
        marks(cx).update(cx, |m, cx| {
            m.set_state(id_of(&open), "", cx);
            for l in day.iter().skip(7) {
                m.set_state(id_of(l), if l == &day[9] { "warn" } else { "ok" }, cx);
            }
        });
    }
    fn press(k: usize, cx: &mut App) {
        let Some(lot) = model(cx).read(cx).lot.clone() else { return };
        let h = scout(cx).read(cx).of(&lot.path, cx).get(k).cloned();
        if let Some(h) = h {
            show(&lot, &h, cx);
        }
    }
    vec![
        Scene { name: "scout", run: |_, cx| setup(cx), settle_ms: 1200 },
        // 下見の途中（まだ 1 つも見つかっていない）
        Scene {
            name: "scout-busy",
            run: |_, cx| {
                let Some(open) = model(cx).read(cx).lot.clone() else { return };
                let day = views(cx).tree.update(cx, |t, cx| t.pretend_day(&open, cx));
                scout(cx).update(cx, |s, cx| s.pretend_busy(3, day[3..].to_vec(), cx));
            },
            settle_ms: 1200,
        },
        // 開いているロットの気づきを押した所（ピッチ・続き）
        Scene {
            name: "scout-pitch",
            run: |_, cx| {
                setup(cx);
                press(1, cx)
            },
            settle_ms: 1500,
        },
        Scene {
            name: "scout-lane",
            run: |_, cx| {
                setup(cx);
                press(0, cx)
            },
            settle_ms: 2500,
        },
        // 下見の途中に、新着が来ている（見出しに進みと知らせが並ぶ）
        Scene {
            name: "scout-both",
            run: |_, cx| {
                setup(cx);
                let wait: Vec<Lot> = scout(cx).read(cx).under("", cx).into_iter().map(|x| x.0.clone()).collect();
                scout(cx).update(cx, |s, cx| s.pretend_busy(9, wait, cx));
            },
            settle_ms: 1200,
        },
        // 日の行の「気づき」を押した所（絞ったところ）
        Scene {
            name: "scout-open",
            run: |w, cx| {
                setup(cx);
                views(cx).tree.update(cx, |t, cx| t.pretend_word("気づき", w, cx));
            },
            settle_ms: 1200,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_joins_the_lots_and_the_days_between() {
        let lot = |d: &str| Lot::from_path(&format!("/r/{d}"), "LS3");
        let lane = |first: &str, side: i64, x0: f64| {
            Hint::parse(&json!({"what": "lane", "side": side, "x0": x0, "x1": x0 + 20.0, "first": format!("/r/{first}"), "prev": "/r/p"}))
        };
        let (a, b, c) = ("2026_10_24_09_00_00", "2026_10_24_21_00_00", "2026_10_25_06_00_00");
        let s = Span::of(&lot(c), &lane(a, 1, 840.0)).unwrap();
        assert!(s.covers("LS3", a) && s.covers("LS3", b) && s.covers("LS3", c) && !s.covers("DL2", b));
        // 2 日にまたがる筋は、間の日の行にも線が通る（新しい日の行の上・別の設備には引かない）
        assert!(s.crosses("LS3", "2026_10_24") && !s.crosses("LS3", "2026_10_25") && !s.crosses("DL2", "2026_10_24"));
        assert!(!s.crosses("LS3", "2026_10") && !s.crosses("LS3", "work"), "同じ月の中の筋・日付でない節");
        // 文は、いちばん新しいロットにだけ。別の面・別の幅位置の続きは、どのロットでも出す
        assert!(s.older("LS3", b, &lane(a, 1, 845.0)) && !s.older("LS3", c, &lane(a, 1, 840.0)));
        assert!(
            !s.older("LS3", b, &lane(a, 0, 840.0))
                && !s.older("LS3", b, &lane(a, 1, 1200.0))
                && !s.older("LS3", b, &Hint::parse(&json!({})))
        );
        assert!(Span::of(&lot(c), &Hint::parse(&json!({"what": "many"}))).is_none());
    }

    #[test]
    fn reads_the_answer_of_the_core() {
        let h = Hint::parse(
            &json!({"what": "lane", "side": 1, "lots": 4, "x0": 820.0, "x1": 840.0, "prev": "/r/a", "first": "/r/0", "short": "4 ロット続く", "text": "t", "why": "w"}),
        );
        assert_eq!(h.at, At::Lane { prev: "/r/a".into(), first: "/r/0".into(), side: "1".into(), x: 830.0, lots: 4 });
        assert!(h.tip().ends_with("「比較」で確かめられます"));
        assert_eq!(Hint::parse(&json!({"what": "many"})).place(), "MAP");
    }
}
