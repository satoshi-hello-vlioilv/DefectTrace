//! MAP の中身（/api/map の答え・記号の見た目・面の選び・見えている点）。右の MAP と中央の大きな MAP が同じ物を使う。

use super::draw::Win;
use crate::api::{api, q};
use crate::model::{key_of, model, ModelEvent, Ph, View};
use crate::prefs::{pref, set_pref};
use crate::views::layout::layout_state;
use dt_core::text::text_of;
use gpui::{AppContext, Context, Entity, Task, Window};
use gpui_component::slider::{SliderEvent, SliderState};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// MAP・転写・ピッチだけが使う色（版 4.14 の app.js の canvas の色と style.css の該当部。theme の pal に無い物）。
pub mod col {
    /// MAP の地
    pub const MAP_BG: u32 = 0xfbfbfc;
    /// 帯の地（rgba(127,127,127,.08)）
    pub const LANE: u32 = 0x7f7f7f14;
    /// 画像の無い欠陥（灰）
    pub const NOIMG: u32 = 0x5f5f5f;
    /// 多量（処理落ち）の範囲（rgba(198,40,40,.28)）
    pub const BAND: u32 = 0xc6282847;
    /// 凡例の多量の見本（rgba(198,40,40,.5)）
    pub const BAND_KEY: u32 = 0xc6282880;
    /// 囲んだ範囲の地（主の色の 12%）
    pub const REGION: u32 = 0x1e5aa81f;
    /// 密度の地（rgb(30,70,140)）
    pub const DENSITY: u32 = 0x1e468c;
    /// 転写候補（橙）とその淡い線（rgba(225,120,0,.35)）
    pub const PAIR: u32 = 0xe07800;
    pub const PAIR_SOFT: u32 = 0xe1780059;
    /// ピッチ（紫）とその淡い線（rgba(123,63,181,.35)）
    pub const PITCH: u32 = 0x7b3fb5;
    pub const PITCH_SOFT: u32 = 0x7b3fb559;
    /// ピッチの間隔の線
    pub const PITCH_GAP: u32 = 0xb9a3d3;
    /// 候補の数の札（複数候補）・他でも候補
    pub const MANY_BG: u32 = 0xfde7d4;
    pub const MANY_INK: u32 = 0xa14a00;
    pub const BADGE_BG: u32 = 0xe8eef8;
    /// 縮小画像の地（暗い）と「画像なし」の字
    pub const THUMB_BG: u32 = 0x222222;
    pub const THUMB_TXT: u32 = 0xaaaaaa;
    /// 浮かせる札の線
    pub const POP_LINE: u32 = 0x9fb3cc;
    /// 一覧の行に指を乗せたとき
    pub const ROW_HOVER: u32 = 0xf3f6fa;
    /// 選んだ行（pal::ACCBG）の上の灰色の字（pal::SUB では薄い）
    pub const SUB_ON: u32 = 0x55606d;
    /// 比較の窓（暗い地・帯・字）
    pub const PV_BG: u32 = 0x111317;
    pub const PV_DELTA: u32 = 0x1b2230;
    pub const PV_TXT: u32 = 0xe6e8eb;
    pub const PV_BTN: u32 = 0x2c3a4f;
    pub const PV_NOIMG: u32 = 0x888888;
    /// 面の既定の色（面の答えに色が無いとき）
    pub const SIDE: u32 = 0x1e5aa8;
}

/// MAP の点 1 つ（/api/map の points の 1 行: [横, 縦, 面, 分類, 画像, 欠陥No, 番号]）。
#[derive(Clone, Debug, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
    /// 面の鍵（"1"・"2" など）
    pub side: String,
    /// 分類の鍵
    pub kind: String,
    /// 画像（cab/name）
    pub img: Option<String>,
    pub no: String,
    /// DETECT_INFO の番号（フィルタの答え fd・転写・ピッチの欠陥の i と同じ）
    pub i: i64,
}

/// 多量（処理落ち）の範囲 [横の左, 横の右, 縦, 長さ, 面]。
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub xa: f64,
    pub xb: f64,
    pub y: f64,
    pub len: f64,
    pub side: String,
}

/// /api/map の答え。
#[derive(Clone, Debug, Default)]
pub struct MapData {
    pub ok: bool,
    pub msg: String,
    pub points: Vec<Pt>,
    pub bands: Vec<Band>,
    /// 軸の名前（横 mapx・縦 mapy）
    pub label_x: String,
    pub label_y: String,
    /// 検査長（m）。縦軸の最大をここまで広げる
    pub len_m: f64,
    /// 番号 i → points の位置
    pub by_i: HashMap<i64, usize>,
    /// 答えの面（imgmap の面がまだ無いとき）
    pub sides: Value,
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

impl MapData {
    pub fn parse(d: &Value) -> MapData {
        let empty = vec![];
        let points: Vec<Pt> = d["points"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(|p| {
                Some(Pt {
                    x: num(&p[0])?,
                    y: num(&p[1])?,
                    side: key_of(&p[2]),
                    kind: key_of(&p[3]),
                    img: p[4].as_str().map(str::to_string),
                    no: text_of(&p[5]),
                    i: p[6].as_i64().unwrap_or(-1),
                })
            })
            .collect();
        let bands = d["bands"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(|b| {
                Some(Band { xa: num(&b[0])?, xb: num(&b[1])?, y: num(&b[2])?, len: num(&b[3]).unwrap_or(0.0), side: key_of(&b[4]) })
            })
            .collect();
        let by_i = points.iter().enumerate().map(|(k, p)| (p.i, k)).collect();
        MapData {
            ok: d["ok"] == true,
            msg: d["msg"].as_str().unwrap_or("").to_string(),
            points,
            bands,
            label_x: d["labels"]["mapx"].as_str().unwrap_or("").to_string(),
            label_y: d["labels"]["mapy"].as_str().unwrap_or("").to_string(),
            len_m: num(&d["len_m"]).unwrap_or(0.0),
            by_i,
            sides: d["sides"].clone(),
        }
    }
}

/// 記号の見た目（この PC に残す: mapMarkStyle。版 4.14 の localStorage と同じ形）。
/// 形は 2 回の案出しと別のエージェントの採点で決めた（M7: program/tools/proposals/2026-10-27-map-marks*）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// 点の数で大きさと濃さを決める
    pub auto: bool,
    /// 大きさ（px。1〜28）
    pub size: f32,
    /// 濃さ（不透明度。0.05〜1）
    pub alpha: f32,
    /// 描き方: fill（塗り）・line（輪郭）・both（両方）
    pub look: String,
    /// 形: kind（分類の形）・dot（どれも丸）
    pub shape: String,
    /// 重なりの数で地を塗る（画面の部品には無い。案を撮る道具が使う）
    pub density: bool,
    /// 覚えた形の版（0 は、既定が「自動」だった頃の物。`Mark::renew` が読み替える）
    pub form: u8,
}

/// 標準の大きさ（px）と濃さ（利用者の決め 2026-12-26: 3px・50%。前の既定は「自動」）
pub const STANDARD: (f32, f32) = (3.0, 0.5);
const MARK_FORM: u8 = 1;

impl Default for Mark {
    fn default() -> Self {
        let (size, alpha) = STANDARD;
        Mark { auto: false, size, alpha, look: "fill".into(), shape: "kind".into(), density: false, form: 0 }
    }
}

/// 自動のときの大きさと濃さ（少ないロットは大きく濃く、多いロットは小さく薄く。どちらでも点が見え、密集が分かる）。
pub fn auto_mark(n: usize) -> (f32, f32) {
    if n < 300 {
        (7.0, 0.85)
    } else if n < 2000 {
        (4.0, 0.55)
    } else if n < 8000 {
        (2.5, 0.25)
    } else {
        (1.5, 0.18)
    }
}

impl Mark {
    /// n 点を描くときの大きさ（px・倍率を掛ける前）と濃さ。
    pub fn look_of(&self, n: usize) -> (f32, f32) {
        if self.auto {
            auto_mark(n)
        } else {
            (self.size, self.alpha)
        }
    }
    /// 標準の大きさと濃さか。
    pub fn standard(&self) -> bool {
        !self.auto && (self.size, self.alpha) == STANDARD
    }
    /// 標準の大きさと濃さにする（描き方と形は変えない）。
    pub fn to_standard(&mut self) {
        self.auto = false;
        (self.size, self.alpha) = STANDARD;
    }
    /// 前の版が覚えた形を、いまの形に。前の既定の「自動」のままだった PC は、新しい標準にする（手で決めた大きさ・濃さは残す）。
    fn renew(mut self, kept: &serde_json::Value) -> Mark {
        if self.form < MARK_FORM {
            if kept.get("auto").and_then(serde_json::Value::as_bool) != Some(false) {
                self.to_standard();
            }
            self.form = MARK_FORM;
        }
        self
    }
    /// 手で決めた値を範囲に収める（版 4.14 の setMark）。
    fn clamp(&mut self) {
        self.size = if self.size.is_finite() && self.size > 0.0 { self.size.clamp(1.0, 28.0) } else { STANDARD.0 };
        self.alpha = if self.alpha.is_finite() && self.alpha > 0.0 { self.alpha.clamp(0.05, 1.0) } else { 1.0 };
    }
}

/// 分類の記号（● ▲ ■ ★ ◆）を描く形にする。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Circle,
    Tri,
    TriDown,
    Square,
    Star,
    Diamond,
}

pub fn shape_of(mark: &str) -> Shape {
    match mark {
        "▲" | "△" => Shape::Tri,
        "▼" => Shape::TriDown,
        "■" | "□" => Shape::Square,
        "★" | "☆" => Shape::Star,
        "◆" | "◇" => Shape::Diamond,
        _ => Shape::Circle,
    }
}

/// MAP の状態（右の MAP と中央の大きな MAP が共有）。
pub struct MapState {
    pub data: Option<Arc<MapData>>,
    pub mk: Mark,
    /// 面: "all"（両面）か面の鍵
    pub side: String,
    /// 描いている点（面とフィルタで絞った後の points の位置）
    pub visible: Arc<Vec<usize>>,
    /// 拡大して見せている範囲（右と中央の MAP で同じ所を見せる）
    pub zoom: Option<Win>,
    /// 囲んで絞っている範囲と、その中の欠陥の数・画像の数
    pub region: Option<(Win, usize, usize)>,
    pub size_slider: Entity<SliderState>,
    pub alpha_slider: Entity<SliderState>,
    /// 中央の MAP を出したときの、右の MAP のたたみ（見出しを押して戻したことを知るため）
    fold_seen: Option<bool>,
    task: Option<Task<()>>,
}

const MARK_KEY: &str = "mapMarkStyle";

impl MapState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kept = pref::<serde_json::Value>(cx, MARK_KEY).unwrap_or_default();
        let mk = serde_json::from_value::<Mark>(kept.clone()).unwrap_or_default().renew(&kept);
        let size_slider = cx.new(|_| SliderState::new().min(1.0).max(28.0).step(0.5).default_value(mk.size));
        let alpha_slider = cx.new(|_| SliderState::new().min(5.0).max(100.0).step(5.0).default_value(mk.alpha * 100.0));
        // つまみを動かしたら、手で決めた大きさ・濃さにする（自動を外す）
        for s in [&size_slider, &alpha_slider] {
            cx.subscribe(s, |me, _, e: &SliderEvent, cx| {
                if let SliderEvent::Change(_) = e {
                    let size = me.size_slider.read(cx).value().start();
                    let alpha = me.alpha_slider.read(cx).value().start() / 100.0;
                    me.set_mark(
                        |m| {
                            m.size = size;
                            m.alpha = alpha;
                            m.auto = false;
                        },
                        cx,
                    );
                }
            })
            .detach();
        }
        let m = model(cx);
        cx.subscribe_in(&m, window, |me, _, e: &ModelEvent, window, cx| me.on_model(e, window, cx)).detach();
        MapState {
            data: None,
            mk,
            side: "all".into(),
            visible: Arc::default(),
            zoom: None,
            region: None,
            size_slider,
            alpha_slider,
            fold_seen: None,
            task: None,
        }
    }

    fn on_model(&mut self, e: &ModelEvent, _window: &mut Window, cx: &mut Context<Self>) {
        match e {
            ModelEvent::LotOpened => {
                self.data = None;
                self.visible = Arc::default();
                self.zoom = None;
                self.region = None;
                self.task = None;
                cx.notify();
            }
            ModelEvent::LinkReady => self.load(cx),
            // 横・縦の項目を置き替えたら読み直す（版 4.14 の afterPins → loadImgMap → loadMap）
            ModelEvent::PinsChanged => {
                if model(cx).read(cx).phase.link == Ph::Done {
                    self.load(cx);
                }
            }
            ModelEvent::ShownChanged => {
                self.refilter(cx);
                cx.notify();
            }
            ModelEvent::Selected => cx.notify(),
            ModelEvent::ViewChanged => {
                let view = model(cx).read(cx).view;
                // 転写候補は表と裏を結ぶので、両面で見せる
                if view == View::Pairs && self.side != "all" {
                    self.side = "all".into();
                    self.refilter(cx);
                }
                self.lend(view == View::Map, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    /// 中央の大きな MAP を出している間は、右の MAP のブロックを貸し出し中としてたたんで見せる（利用者の配置は変えない）。
    fn lend(&mut self, on: bool, cx: &mut Context<Self>) {
        let ls = layout_state(cx);
        ls.update(cx, |l, cx| l.set_away("map", on, cx));
        self.fold_seen = on.then(|| ls.read(cx).layout.folded("map"));
    }

    /// 貸し出し中に右の MAP の見出しを押した（たたみが変わった）ら、中央の MAP をしまって右へ戻す（版 4.14 の dt:away-back）。
    pub fn on_layout(&mut self, cx: &mut Context<Self>) {
        let Some(seen) = self.fold_seen else { return };
        let ls = layout_state(cx);
        let now = ls.read(cx).layout.folded("map");
        if now != seen {
            // 押したのは「戻す」の合図。利用者のたたみは元のまま
            self.fold_seen = None;
            ls.update(cx, |l, cx| l.toggle_fold("map", cx));
            model(cx).update(cx, |m, cx| m.set_view(View::Grid, cx));
        }
    }

    /// /api/map を読む（gen が変わったら捨てる）。
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let (Some(lot), Some(g), gen) = (m.lot.clone(), m.group.clone(), m.gen) else { return };
        model(cx).update(cx, |m, cx| m.set_phase("map", Ph::Run, gen, cx));
        let t = api(cx).get(cx, "/api/map", q(&[("lot", &lot.path), ("g", &g)]));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let mm = model(cx);
                if mm.read(cx).gen != gen {
                    return;
                }
                match r {
                    Ok(d) => {
                        let d = MapData::parse(&d);
                        let same = me.data.as_ref().is_some_and(|o| (&o.label_x, &o.label_y) == (&d.label_x, &d.label_y));
                        me.data = Some(Arc::new(d));
                        me.refilter(cx);
                        // 軸の項目を替えたら、拡大と囲みは前の値の物なので外す。同じ軸なら、囲みの画像を数え直す
                        me.zoom = me.zoom.take().filter(|_| same);
                        if let Some((w, ..)) = me.region.take() {
                            me.set_region(same.then_some(w), cx);
                        }
                        mm.update(cx, |m, cx| m.set_phase("map", Ph::Done, gen, cx));
                    }
                    Err(e) => {
                        me.data = Some(Arc::new(MapData { msg: e, ..MapData::default() }));
                        me.visible = Arc::default();
                        mm.update(cx, |m, cx| m.set_phase("map", Ph::Error, gen, cx));
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 面の並び（表を先に、あとは番号順）。imgmap の面と、点にある面。
    pub fn side_list(&self, cx: &gpui::App) -> Vec<String> {
        let m = model(cx).read(cx);
        let mut vs: Vec<String> = vec![];
        let mut add = |k: &str| {
            if !k.is_empty() && !vs.iter().any(|x| x == k) {
                vs.push(k.to_string());
            }
        };
        let sides = if m.sides.as_object().is_some_and(|o| !o.is_empty()) {
            m.sides.clone()
        } else {
            self.data.as_ref().map(|d| d.sides.clone()).unwrap_or_default()
        };
        if let Some(o) = sides.as_object() {
            o.keys().for_each(|k| add(k));
        }
        if let Some(d) = self.data.as_ref().filter(|d| d.ok) {
            for p in &d.points {
                add(&p.side);
            }
        }
        let front = |k: &str| m.side_name(&Value::String(k.into())).contains('表');
        let n = |k: &str| k.parse::<f64>().unwrap_or(f64::MAX);
        vs.sort_by(|a, b| front(b).cmp(&front(a)).then(n(a).total_cmp(&n(b))));
        vs
    }

    /// 描く面（両面なら、点がある面と面の答えにある面）。
    pub fn lanes(&self, cx: &gpui::App) -> Vec<String> {
        if self.side != "all" {
            return vec![self.side.clone()];
        }
        let m = model(cx).read(cx);
        let Some(d) = &self.data else { return vec![] };
        self.side_list(cx).into_iter().filter(|s| d.points.iter().any(|p| &p.side == s) || m.sides.get(s).is_some()).collect()
    }

    /// 見えている点を数え直す（面・フィルタの答え fd）。
    pub fn refilter(&mut self, cx: &mut Context<Self>) {
        let lanes: HashSet<String> = self.lanes(cx).into_iter().collect();
        let m = model(cx).read(cx);
        let fd = m.fd.clone();
        self.visible = Arc::new(match &self.data {
            Some(d) if d.ok => (0..d.points.len())
                .filter(|&k| {
                    let p = &d.points[k];
                    lanes.contains(&p.side) && fd.as_ref().is_none_or(|f| f.contains(&p.i))
                })
                .collect(),
            _ => vec![],
        });
    }

    /// 囲んだ範囲で絞る（範囲の欠陥の画像だけを一覧に出す）。None で外す。
    pub fn set_region(&mut self, w: Option<Win>, cx: &mut Context<Self>) {
        let r = w.zip(self.data.clone()).map(|(w, d)| {
            let inside: Vec<&Pt> = d.points.iter().filter(|p| p.side == w.side && w.has(p)).collect();
            let keys: HashSet<String> = inside.iter().filter_map(|p| p.img.clone()).collect();
            (w, inside.len(), keys)
        });
        let sent = r.as_ref().map(|(w, _, keys)| (keys.clone(), self.region_name(w, cx)));
        self.region = r.map(|(w, n, keys)| (w, n, keys.len()));
        model(cx).update(cx, |m, cx| m.set_region(sent, cx));
        cx.notify();
    }

    /// 範囲の名前（表面 横 100〜300・縦 800〜1200）。
    pub fn region_name(&self, w: &Win, cx: &gpui::App) -> String {
        let side = model(cx).read(cx).side_name(&Value::String(w.side.clone()));
        let axis = |l: &str, or: &'static str| match l {
            l if l.contains('幅') => "幅",
            l if l.contains('長') => "長さ",
            _ => or,
        };
        let (x, y) = self.data.as_ref().map(|d| (axis(&d.label_x, "横"), axis(&d.label_y, "縦"))).unwrap_or(("横", "縦"));
        format!("{side}・{x} {:.0}〜{:.0}・{y} {:.0}〜{:.0}", w.x0, w.x1, w.y0, w.y1)
    }

    pub fn set_zoom(&mut self, w: Option<Win>, cx: &mut Context<Self>) {
        self.zoom = w;
        cx.notify();
    }

    pub fn set_side(&mut self, s: &str, cx: &mut Context<Self>) {
        self.side = s.to_string();
        self.refilter(cx);
        cx.notify();
    }

    /// 記号の見た目を変えて覚える（版 4.14 の setMark）。
    pub fn set_mark(&mut self, f: impl FnOnce(&mut Mark), cx: &mut Context<Self>) {
        f(&mut self.mk);
        self.mk.clamp();
        set_pref(cx, MARK_KEY, &self.mk);
        cx.notify();
    }

    /// 見出しの数（58件（画像あり 9）・絞り込み中は 12件（絞り込み中・全 58））。
    pub fn title(&self, cx: &gpui::App) -> String {
        let Some(d) = self.data.as_ref().filter(|d| d.ok) else { return String::new() };
        let all = d.points.len();
        match &model(cx).read(cx).fd {
            Some(fd) => format!("{}件（絞り込み中・全 {all}）", d.points.iter().filter(|p| fd.contains(&p.i)).count()),
            None => format!("{all}件（画像あり {}）", d.points.iter().filter(|p| p.img.is_some()).count()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_map_answer() {
        let d = MapData::parse(&json!({"ok": true, "points": [[1.5, 20, 1, 3, "0000/0.bmp", 7, 12], [2, 30, 2, 1, null, "x", 13]],
            "bands": [[1, 2, 3, 0.5, 2]], "labels": {"mapx": "幅", "mapy": "長さ"}, "len_m": 3021.5}));
        assert!(d.ok);
        assert_eq!(
            d.points[0],
            Pt { x: 1.5, y: 20.0, side: "1".into(), kind: "3".into(), img: Some("0000/0.bmp".into()), no: "7".into(), i: 12 }
        );
        assert_eq!(d.points[1].img, None);
        assert_eq!(d.by_i[&13], 1);
        assert_eq!(d.bands[0].side, "2");
        assert_eq!((d.label_x.as_str(), d.label_y.as_str(), d.len_m), ("幅", "長さ", 3021.5));
    }

    #[test]
    fn marks_follow_the_point_count_when_auto() {
        let m = Mark { auto: true, ..Mark::default() };
        assert_eq!(m.look_of(10), (7.0, 0.85));
        assert_eq!(m.look_of(5000), (2.5, 0.25));
        let mut h = Mark { auto: false, size: 50.0, alpha: 0.0, ..Mark::default() };
        h.clamp();
        assert_eq!((h.size, h.alpha), (28.0, 1.0));
        assert_eq!(h.look_of(10), (28.0, 1.0));
        // 覚えた形が欠けていても読める
        let r: Mark = serde_json::from_value(json!({"size": 9})).unwrap();
        assert!(!r.auto && r.size == 9.0 && r.look == "fill");
    }

    #[test]
    fn marks_start_at_three_px_and_half() {
        assert_eq!(Mark::default().look_of(10), (3.0, 0.5));
        assert_eq!(Mark::default().look_of(50_000), (3.0, 0.5), "点の数で変わらない");
        let read = |v: serde_json::Value| serde_json::from_value::<Mark>(v.clone()).unwrap().renew(&v);
        // 前の既定（自動）のまま、描き方だけ変えて覚えていた PC: 標準になり、描き方は残る
        let old = read(json!({"auto": true, "size": 4.0, "alpha": 0.55, "look": "line", "shape": "kind"}));
        assert!(old.standard() && old.look == "line");
        // 手で決めた大きさ・濃さは残す
        assert_eq!(read(json!({"auto": false, "size": 5.0, "alpha": 0.3})).look_of(10), (5.0, 0.3));
        // いまの版で「自動」を選んだ物は、次に開いても自動
        assert!(read(json!({"auto": true, "form": 1})).auto);
    }

    #[test]
    fn kind_marks_become_shapes() {
        assert_eq!(shape_of("▲"), Shape::Tri);
        assert_eq!(shape_of("★"), Shape::Star);
        assert_eq!(shape_of("?"), Shape::Circle);
    }
}
