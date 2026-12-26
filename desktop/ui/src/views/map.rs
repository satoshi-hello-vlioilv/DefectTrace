//! MAP（右の欄のブロックと、中央の大きな MAP）。版 4.14 の app.js の map の部（loadMap・drawMap・mapPop・mapHit・mapPick・記号の部品）。
//!
//! 欠陥を面の帯（表面・裏面）に、分類の形と色で描く。画像の無い欠陥は分類の形のまま灰色。多量（処理落ち）の範囲は赤い帯。
//! 転写候補を見ているときは組の線（橙）、ピッチ候補を見ているときは並びの線（紫）を重ねる。
//! 記号: 大きさ・濃さ（自動なら点の数で決める）・描き方（塗り・輪郭・両方）・形（分類・点）。形は 2 回の案出しと別のエージェントの採点で
//! 決めた（M7: program/tools/proposals/2026-10-27-map-marks*）。
//! 中央の大きな MAP（見方「MAP」）は、描き方・指した欠陥の引き方・浮かせる札を右の MAP と同じ物で行う。右の MAP の操作（面・記号・軸）は
//! 1 か所にだけ置く: 出している間は中央の MAP の上へ移し、右の MAP のブロックは貸し出し中としてたたんで見せる
//! （形は案出しと別のエージェントの採点で決めた: program/tools/proposals/2026-11-05-big-map*）。

pub mod data;
pub mod draw;
pub mod parts;

use crate::keys::Dir;
use crate::model::{model, View};
use crate::theme::{fs, pal, u};
use crate::views::layout::{block, layout_state};
use crate::views::{views, Scene};
use crate::widgets::{btn_mini, measure, seg, seg_btn, tip, DragEnd, Squeeze};
use data::{col, shape_of, MapState, Mark, Shape};
use draw::{HitIndex, Win};
use dt_core::text::{num_text, text_of};
use gpui::prelude::*;
use gpui::{
    anchored, canvas, deferred, div, point, px, rgb, AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, FontWeight, Global,
    Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, Window,
};

use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
struct MapHandle(Entity<MapState>);
impl Global for MapHandle {}

/// MAP の状態（右の MAP と中央の MAP が共有）。
pub fn map_state(cx: &App) -> Entity<MapState> {
    cx.global::<MapHandle>().0.clone()
}

/// 描き直す（転写・ピッチの選びが変わったとき）。
pub fn redraw(cx: &mut App) {
    if let Some(h) = cx.try_global::<MapHandle>() {
        let e = h.0.clone();
        e.update(cx, |_, cx| cx.notify());
    }
}

/// 描く先 1 つ（右の MAP・中央の MAP）: 描いた位置と、指している欠陥。
#[derive(Default)]
struct Target {
    hit: Rc<RefCell<HitIndex>>,
    /// 指している欠陥（points の位置）と、その窓の上の位置
    hover: Option<(usize, Point<Pixels>)>,
    drag: Option<Drag>,
    /// 引き終えた所（続けて来る「押した」で欠陥を選ばない）
    dragged: bool,
}

/// 図の上を引いている間の様子。
struct Drag {
    from: Point<Pixels>,
    now: Point<Pixels>,
    /// 動かす前の、見せている範囲（動かすとき）。囲むときは None
    pan: Option<Win>,
}

impl Drag {
    /// 押しただけ（手のぶれ）ではなく、引いたとみなす動き（px）
    const LEAST: f32 = 5.0;

    fn moved(&self) -> bool {
        let d = self.now - self.from;
        f32::from(d.x).abs() >= Self::LEAST || f32::from(d.y).abs() >= Self::LEAST
    }
    /// 囲んだ範囲（囲み始めた面の帯の中だけ）。
    fn region(&self, hit: &HitIndex) -> Option<Win> {
        if self.pan.is_some() || !self.moved() {
            return None;
        }
        let (g, x, y) = hit.inside(self.from)?;
        let (side, xa, ya) = g.back(x, y, None)?;
        let (_, x, y) = hit.inside(self.now)?;
        let (_, xb, yb) = g.back(x, y, Some(&side))?;
        Some(Win { side, x0: xa.min(xb), x1: xa.max(xb), y0: ya.min(yb), y1: ya.max(yb) })
    }
}

trait HasTarget: 'static + Sized {
    fn target(&mut self) -> &mut Target;
}

/// 浮かせる札の縮小画像の高さ（px）。MAP の枠が低いときは、札が枠に収まるまで画像を縮める（下限 72px）。
const IMG_H: f32 = 168.0;
const IMG_MIN: f32 = 72.0;
/// 札を MAP の面の見出し（表面・裏面）より下に止める
const MAP_HEAD: f32 = 18.0;
const POP_W: f32 = 240.0;

/// 描く物を集める（状態は canvas の外で読む）。
fn scene(st: &MapState, hover: Option<usize>, drawing: Option<Win>, cx: &App) -> Option<draw::Scene> {
    let d = st.data.clone().filter(|d| d.ok && !d.points.is_empty())?;
    let m = model(cx).read(cx);
    let view = m.view;
    let sides = st.lanes(cx);
    let side_style = sides.iter().map(|s| (s.clone(), (parts::side_name(s, cx), parts::side_color(s, cx)))).collect();
    let mut kinds: HashMap<String, (Hsla, String)> = HashMap::new();
    for &k in st.visible.iter() {
        let kk = &d.points[k].kind;
        if !kinds.contains_key(kk) {
            let v = m.kind_of(&Value::String(kk.clone()));
            let c = crate::theme::css_color(v["color"].as_str().unwrap_or("")).unwrap_or_else(|| rgb(0x333333).into());
            kinds.insert(kk.clone(), (c, v["mark"].as_str().unwrap_or("●").to_string()));
        }
    }
    let v = views(cx);
    let (pairs_ok, soft, sel_line) = v.pairs.read(cx).map_lines();
    let (chains, sel_chain) = v.pitch.read(cx).map_lines();
    let box_blue = if matches!(view, View::Grid | View::Map) { current_point(&d.points, m) } else { None };
    Some(draw::Scene {
        data: d,
        visible: st.visible.clone(),
        sides,
        mark: st.mk.clone(),
        side_style,
        kinds,
        soft_lines: if pairs_ok && view == View::Pairs { soft } else { vec![] },
        sel_line: if pairs_ok { sel_line } else { None },
        chains: if view == View::Pitch { chains } else { vec![] },
        sel_chain: if view == View::Pitch { sel_chain } else { None },
        box_blue,
        box_orange: if view == View::Pairs { sel_line.map(|(a, b)| vec![a, b]).unwrap_or_default() } else { vec![] },
        hover,
        zoom: st.zoom.clone(),
        region: drawing.or(st.region.as_ref().filter(|_| matches!(view, View::Grid | View::Map)).map(|r| r.0.clone())),
    })
}

/// 描く先（canvas）と、押す（選ぶ）・ダブルクリック（拡大の窓）・指を乗せる（浮かせる札）・ホイール（図の拡大）・引く（囲んで絞る。
/// 転写・ピッチの見方と、右・中ボタンでは、拡大した図を動かす）。
fn map_canvas<V: HasTarget + Render>(id: &'static str, st: &Entity<MapState>, t: &Target, cx: &mut Context<V>) -> impl IntoElement {
    let hit = t.hit.clone();
    let drawing = t.drag.as_ref().and_then(|d| d.region(&hit.borrow()));
    let panning = t.drag.as_ref().is_some_and(|d| d.pan.is_some());
    let sc = scene(st.read(cx), t.hover.map(|h| h.0), drawing, cx);
    let hit2 = hit.clone();
    let down = |b: MouseButton| {
        cx.listener(move |me: &mut V, e: &MouseDownEvent, _, cx| {
            let zoom = map_state(cx).read(cx).zoom.clone();
            let pan = zoom.filter(|_| b != MouseButton::Left);
            let t = me.target();
            t.dragged = false;
            if pan.is_some() || b == MouseButton::Left {
                t.drag = Some(Drag { from: e.position, now: e.position, pan });
            }
        })
    };
    let (left, middle, right) = (down(MouseButton::Left), down(MouseButton::Middle), down(MouseButton::Right));
    let c = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let idx = match &sc {
                Some(s) => draw::paint(bounds, s, window, cx),
                None => {
                    draw::paint_empty(bounds, window);
                    HitIndex::default()
                }
            };
            *hit2.borrow_mut() = idx;
        },
    )
    .size_full();
    div()
        .id(id)
        .flex_1()
        .min_h(px(CANVAS_MIN))
        .w_full()
        .map(|d| if panning { d.cursor_grabbing() } else { d.cursor_crosshair() })
        .child(c)
        .on_mouse_down(MouseButton::Left, left)
        .on_mouse_down(MouseButton::Middle, middle)
        .on_mouse_down(MouseButton::Right, right)
        .on_scroll(cx.listener(|me: &mut V, e: &ScrollEvent, _, cx| {
            let k = match e.delta {
                ScrollDelta::Lines(p) if p.y != 0.0 => ZOOM_STEP.powf(p.y.signum() as f64),
                ScrollDelta::Pixels(p) if p.y != px(0.) => (f32::from(p.y) as f64 / 200.0).exp(),
                _ => return,
            };
            cx.stop_propagation();
            zoom_at(me.target(), Some(e.position), k, cx);
        }))
        .on_drag_end(cx.listener(|me: &mut V, _, _, cx| {
            let t = me.target();
            let Some(d) = t.drag.take().filter(Drag::moved) else { return };
            t.dragged = true;
            let w = d.region(&t.hit.borrow());
            if w.is_some() {
                // 画像の見方では絞り、転写・ピッチの見方（自分の絞り方を持つ）では囲んだ所を拡大する
                let narrow = matches!(model(cx).read(cx).view, View::Grid | View::Map);
                map_state(cx).update(cx, |s, cx| if narrow { s.set_region(w, cx) } else { s.set_zoom(w, cx) });
            }
            cx.notify();
        }))
        .on_mouse_move(cx.listener(move |me: &mut V, e: &MouseMoveEvent, _, cx| {
            // 引いている間: 囲む四角を伸ばす・拡大した図を動かす
            // （窓の外で離して届かなかったときは、戻ってきたところで終える）
            if e.pressed_button.is_none() {
                me.target().drag = None;
            }
            if me.target().drag.is_some() {
                let t = me.target();
                t.hover = None;
                let Some(d) = &mut t.drag else { return };
                d.now = e.position;
                if let Some(from) = d.pan.clone() {
                    let by = d.now - d.from;
                    let w = t.hit.borrow().geom.as_ref().map(|g| g.pan(&from, by.x.into(), by.y.into()));
                    map_state(cx).update(cx, |s, cx| s.set_zoom(w, cx));
                }
                cx.notify();
                return;
            }
            // 点が変わったときだけ描き直す（指を動かすたびに札を作り直さない）
            let h = hit.borrow().hit(e.position);
            let t = me.target();
            if t.hover.map(|x| x.0) != h.map(|x| x.0) {
                t.hover = h;
                cx.notify();
            }
        }))
        .on_hover(cx.listener(|me: &mut V, on: &bool, _, cx| {
            if !*on && me.target().hover.take().is_some() {
                cx.notify();
            }
        }))
        .on_click(cx.listener(|me: &mut V, e: &ClickEvent, window, cx| {
            if std::mem::take(&mut me.target().dragged) {
                return;
            }
            let pos = e.position();
            let h = me.target().hit.borrow().hit(pos).map(|h| h.0);
            on_click(h, e.click_count() >= 2, window, cx);
        }))
}

/// ホイール 1 目盛り・「＋」「−」1 回の倍率
const ZOOM_STEP: f64 = 1.25;

/// 図を k 倍に拡大する（at: 動かさない所。None なら真ん中）。
fn zoom_at(t: &Target, at: Option<Point<Pixels>>, k: f64, cx: &mut App) {
    let hit = t.hit.borrow();
    let Some(b) = hit.bounds else { return };
    let Some((g, x, y)) = hit.inside(at.unwrap_or_else(|| b.center())) else { return };
    let w = g.zoom(x, y, k);
    map_state(cx).update(cx, |s, cx| s.set_zoom(w, cx));
}

/// 拡大の操作（＋・−・全体へ戻す）。
fn zoom_bar<V: HasTarget + Render>(st: &Entity<MapState>, cx: &mut Context<V>) -> Div {
    let zoomed = st.read(cx).zoom.is_some();
    let b = |id: &'static str, t: &'static str, k: f64, help: &'static str, cx: &mut Context<V>| {
        seg_btn(id, t, false)
            .px(u(9.))
            .tooltip(tip(help))
            .on_click(cx.listener(move |me: &mut V, _, _, cx| zoom_at(me.target(), None, k, cx)))
    };
    let st2 = st.clone();
    let whole = seg_btn("mapZoom0", if zoomed { "⤡ 全体" } else { "全体" }, false)
        // 拡大しても並びがずれないよう、幅は決めておく
        .w(u(66.))
        .justify_center()
        .px(u(4.))
        .text_color(rgb(if zoomed { pal::ACC } else { pal::SUB }))
        .tooltip(tip("全体を出す"))
        .on_click(move |_, _, cx| st2.update(cx, |s, cx| s.set_zoom(None, cx)));
    seg()
        .child(b("mapZoomIn", "＋", ZOOM_STEP * ZOOM_STEP, HOW, cx).border_l_0())
        .child(b("mapZoomOut", "−", 1.0 / ZOOM_STEP / ZOOM_STEP, "縮小", cx))
        .child(whole)
}

/// 図の下の 1 行: 囲んでいれば、範囲の中の数と次の操作（外すのは、帯の札の ×）。大きい MAP では、囲んでいないとき使い方を出す
/// （小さい MAP では図の高さを取らないよう、使い方は「＋」の説明に出す）。
fn region_line(st: &Entity<MapState>, big: bool, cx: &App) -> Option<Div> {
    let line = div().flex().flex_none().items_center().gap(u(8.)).h(u(22.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB));
    if !matches!(model(cx).read(cx).view, View::Grid | View::Map) {
        return None;
    }
    let Some((w, n, imgs)) = st.read(cx).region.clone() else {
        return big.then(|| line.child(HOW));
    };
    let zoomed = st.read(cx).zoom.as_ref() == Some(&w);
    let st = st.clone();
    Some(
        line.child(
            div()
                .squeeze_text()
                .text_color(rgb(pal::TXT))
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("囲みの中: 欠陥 {n}・画像 {imgs} 枚")),
        )
        .child(div().flex_1())
        .when(big && imgs > 0, |d| {
            d.child(
                crate::widgets::btn_primary("mapRegionList", "一覧で見る")
                    .py(px(0.))
                    .on_click(|_, _, cx| model(cx).update(cx, |m, cx| m.set_view(View::Grid, cx))),
            )
        })
        // もう囲みいっぱいに拡大していれば出さない
        .when(!zoomed, move |d| {
            d.child(btn_mini("mapRegionZoom", "⤢ 囲みを拡大").text_color(rgb(pal::ACC)).on_click(move |_, _, cx| {
                let w = w.clone();
                st.update(cx, |s, cx| s.set_zoom(Some(w), cx))
            }))
        }),
    )
}

/// MAP の動かし方（図の下の 1 行・「＋」の説明）
const HOW: &str = "ホイールで拡大・ドラッグで囲むと、その範囲の画像に絞る（右ボタンのドラッグで図を動かす）";

/// 画像の上の段に出す、囲んだ範囲の札（絞っているときだけ。× で外す）。
pub fn region_chip(cx: &App) -> Option<AnyElement> {
    let name = model(cx).read(cx).rk.as_ref().map(|_| model(cx).read(cx).rn.clone())?;
    Some(
        div()
            .id("map-chip")
            .flex()
            .squeeze_box()
            .items_center()
            .gap(u(4.))
            .pl(u(6.))
            .pr(u(2.))
            .py(px(1.))
            .rounded(u(14.))
            .border_1()
            .border_color(rgb(pal::ACC))
            .bg(rgb(pal::ACCBG))
            .text_size(u(12.5))
            .whitespace_nowrap()
            .tooltip(tip(format!("MAP で囲んだ範囲で絞っています（{name}）")))
            .child(div().keep().text_color(rgb(pal::ACC)).child("◫"))
            .child(div().squeeze_text().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
            .child(
                div()
                    .id("map-chip-x")
                    .keep()
                    .px(u(5.))
                    .text_size(u(fs::MD))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(pal::NG)))
                    .tooltip(tip("囲みを外す"))
                    .on_click(|_, _, cx| clear_region(cx))
                    .child("×"),
            )
            .into_any_element(),
    )
}

/// 囲みの絞り込みを外す（「全部外す」・札の ×）。
pub fn clear_region(cx: &mut App) {
    if model(cx).read(cx).rk.is_some() {
        map_state(cx).update(cx, |s, cx| s.set_region(None, cx));
    }
}

/// 方向キー: 選んでいる欠陥から、向きの先でいちばん近い（画像のある）欠陥へ。big: 中央の MAP（false = 右の MAP）。
/// 図が描けていない・選びが図に無いときは、並びの前後へ送る。
pub fn go(dir: Dir, big: bool, window: &mut Window, cx: &mut App) {
    let v = views(cx);
    let hit = if big { v.big_map.read(cx).t.hit.clone() } else { v.map.read(cx).t.hit.clone() };
    let st = map_state(cx);
    let data = st.read(cx).data.clone();
    let picked = model(cx).read(cx).current().is_some();
    let to = data.as_ref().and_then(|d| {
        let pts: Vec<(usize, f32, f32)> = hit.borrow().spots().filter(|p| d.points.get(p.0).is_some_and(|p| p.img.is_some())).collect();
        let cur = current_point(&d.points, model(cx).read(cx));
        match pts.iter().find(|p| Some(p.0) == cur) {
            Some(from) => ahead(&pts, *from, dir),
            // 選んでいる画像が図に無い: 図のいちばん上の欠陥から
            None => pts.iter().min_by(|a, b| a.2.total_cmp(&b.2)).map(|p| p.0),
        }
        .map(|k| d.points[k].clone())
    });
    match (to, dir) {
        (Some(p), _) => pick(&p, window, cx),
        (None, Dir::Home | Dir::End) => model(cx).update(cx, |m, cx| m.step(dir.sign() * m.items.len() as isize, cx)),
        (None, _) if !picked => model(cx).update(cx, |m, cx| m.step(1, cx)),
        _ => {}
    }
}

/// 選んでいる画像の欠陥（points の位置）。1 つの欠陥に画像が何枚もあると、MAP の点が持つのは 1 枚だけなので、
/// 画像の名前で見つからなければ、欠陥の番号と面で探す。
fn current_point(points: &[data::Pt], m: &crate::model::LotModel) -> Option<usize> {
    let key = m.current()?.mkey();
    points.iter().position(|p| p.img.as_deref() == Some(key.as_str())).or_else(|| {
        let it = m.imap.get(&key)?;
        let (no, side) = (dt_core::text::text_of(&it["no"]), crate::model::key_of(&it["side"]));
        points.iter().position(|p| p.img.is_some() && p.no == no && p.side == side)
    })
}

/// from から向き dir の先（前へ 45 度ずつの範囲を先に、無ければ前の半分）で、いちばん近い点。
fn ahead(pts: &[(usize, f32, f32)], from: (usize, f32, f32), dir: Dir) -> Option<usize> {
    let near = |wide: bool| {
        pts.iter()
            .filter(|p| p.0 != from.0)
            .filter_map(|&(k, x, y)| {
                let (dx, dy) = (x - from.1, y - from.2);
                let (a, c) = match dir {
                    Dir::Up => (-dy, dx),
                    Dir::Down => (dy, dx),
                    Dir::Left => (-dx, dy),
                    Dir::Right => (dx, dy),
                    _ => return None,
                };
                (a > 0.5 && (wide || c.abs() <= a)).then_some((k, a + 2.0 * c.abs()))
            })
            .min_by(|p, q| p.1.total_cmp(&q.1))
            .map(|p| p.0)
    };
    near(false).or_else(|| near(true))
}

/// 押した・ダブルクリックした（版 4.14 の bindMap）。押す・ダブルクリックは、浮かせる札と同じ点を使う（札で見た欠陥と選ばれる欠陥をずらさない）。
fn on_click(h: Option<usize>, dbl: bool, window: &mut Window, cx: &mut App) {
    let st = map_state(cx);
    let view = model(cx).read(cx).view;
    let image_view = matches!(view, View::Grid | View::Map);
    // 画像の見方では、画像の無い点は選ばない
    let p = h.and_then(|k| st.read(cx).data.as_ref().map(|d| d.points[k].clone())).filter(|p| p.img.is_some() || !image_view);
    if dbl {
        if view == View::Pairs {
            views(cx).pairs.update(cx, |pv, cx| pv.open_viewer(window, cx));
            return;
        }
        if let Some(p) = p.filter(|_| image_view) {
            pick(&p, window, cx);
        }
        if model(cx).read(cx).cur.is_some() {
            views(cx).viewer.update(cx, |v, cx| {
                v.open = true;
                cx.notify();
            });
        }
        return;
    }
    if let Some(p) = p {
        pick(&p, window, cx);
    }
}

/// 欠陥を選ぶ（ピッチ・転写候補を見ているときは、その欠陥を含む候補を選ぶ）。
fn pick(p: &data::Pt, window: &mut Window, cx: &mut App) {
    match model(cx).read(cx).view {
        View::Pitch => views(cx).pitch.update(cx, |v, cx| v.pick_defect(p.i, cx)),
        View::Pairs => views(cx).pairs.update(cx, |v, cx| v.pick_defect(p.i, window, cx)),
        _ => {
            let Some(key) = &p.img else { return };
            let m = model(cx);
            let i = m.read(cx).items.iter().position(|it| &it.mkey() == key);
            if let Some(i) = i {
                m.update(cx, |m, cx| m.select(i, cx));
            }
        }
    }
}

// ------------------------------------------------------------ 操作（面・記号・軸）

/// 面の切り替え（両面・表面・裏面。面の色の点を添える）。
fn side_seg(st: &Entity<MapState>, cx: &App) -> Div {
    let s = st.read(cx);
    let mut list: Vec<(String, String, Option<Hsla>)> = vec![("all".into(), "両面".into(), None)];
    for v in s.side_list(cx) {
        list.push((v.clone(), parts::side_name(&v, cx), Some(parts::side_color(&v, cx))));
    }
    let mut d = seg();
    for (i, (v, name, color)) in list.into_iter().enumerate() {
        let on = s.side == v;
        let st = st.clone();
        let vv = v.clone();
        let label = div()
            .flex()
            .items_center()
            .gap(u(4.))
            .children(color.map(|c| div().size(u(9.)).rounded(u(5.)).border_1().border_color(rgb(pal::PANE)).bg(c)))
            .child(name);
        let mut b = seg_btn(SharedString::from(format!("mapSide-{v}")), label, on)
            .on_click(move |_, _, cx| st.update(cx, |s, cx| s.set_side(&vv, cx)));
        if i == 0 {
            b = b.border_l_0();
        }
        d = d.child(b);
    }
    d
}

/// 記号の部品（大きさ・濃さのつまみと数・自動・描き方・形）。inline: 中央の MAP の上で 1 段に並べる。
fn mark_bar(st: &Entity<MapState>, inline: bool, window: &mut Window, cx: &mut App) -> Div {
    let (mk, n, ss, sa) = {
        let s = st.read(cx);
        (s.mk.clone(), s.visible.len(), s.size_slider.clone(), s.alpha_slider.clone())
    };
    // 描いた大きさ・濃さ（自動なら点の数で決めた値）を、つまみと数に出す
    let (size, alpha) = mk.look_of(n);
    if (ss.read(cx).value().start() - size).abs() > 1e-3 {
        ss.update(cx, |s, cx| s.set_value(size, window, cx));
    }
    if (sa.read(cx).value().start() - alpha * 100.0).abs() > 1e-3 {
        sa.update(cx, |s, cx| s.set_value((alpha * 100.0).round(), window, cx));
    }
    let lab = |t: &'static str| div().flex_none().min_w(u(40.)).text_color(rgb(pal::SUB)).child(t);
    let val = |t: String| div().flex_none().min_w(u(if inline { 34. } else { 40. })).font_weight(FontWeight::SEMIBOLD).child(t);
    let sw = if inline { 56. } else { 84. };
    let size_row = div()
        .id("mk-size")
        .flex()
        .items_center()
        .gap(u(6.))
        .tooltip(tip("記号の大きさ（1〜28px。極小 1〜2・小 3〜5・中 6〜10・大 11〜）"))
        .child(lab("大きさ"))
        .child(div().w(u(sw)).child(parts::slider(&ss)))
        .child(val(format!("{}px", trim(size))));
    let alpha_row = div()
        .id("mk-alpha")
        .flex()
        .items_center()
        .gap(u(6.))
        .tooltip(tip("記号の濃さ（半透明にすると、重なるほど濃く見え、欠陥の集まりが分かります）"))
        .child(lab("濃さ"))
        .child(div().w(u(sw)).child(parts::slider(&sa)))
        .child(val(format!("{}%", (alpha * 100.0).round())));
    // 大きさ・濃さの決め方（つまみを動かして手で決めた間は、どちらも選ばれていない）
    let pick = |id: &'static str, name: &'static str, on: bool, why: String, f: fn(&mut Mark)| {
        let st = st.clone();
        seg_btn(id, name, on).px(u(8.)).py(u(1.)).text_size(u(fs::SM)).tooltip(tip(why)).on_click(move |_, _, cx| {
            st.update(cx, |s, cx| s.set_mark(f, cx));
        })
    };
    let (px3, half) = data::STANDARD;
    let by = seg()
        .child(
            pick(
                "markStd",
                "標準",
                mk.standard(),
                format!("大きさ {}px・濃さ {}%（既定）に戻します。つまみを動かすと手で決められます", trim(px3), half * 100.0),
                Mark::to_standard,
            )
            .border_l_0(),
        )
        .child(pick(
            "markAuto",
            "自動",
            mk.auto,
            "点の数に合わせて大きさと濃さを決めます（少ないと大きく濃く、多いと小さく薄く）".into(),
            |m| m.auto = true,
        ));
    let choice = |id: &'static str, items: &[(&'static str, &'static str, Option<&'static str>)], cur: &str, is_look: bool| {
        let mut d = seg();
        for (i, (v, t, tp)) in items.iter().enumerate() {
            let st = st.clone();
            let v = *v;
            let mut b = seg_btn(SharedString::from(format!("{id}-{v}")), *t, cur == v).px(u(8.)).py(u(1.)).text_size(u(fs::SM)).on_click(
                move |_, _, cx| {
                    st.update(cx, |s, cx| {
                        s.set_mark(
                            |m| {
                                if is_look {
                                    m.look = v.into()
                                } else {
                                    m.shape = v.into()
                                }
                            },
                            cx,
                        )
                    })
                },
            );
            if i == 0 {
                b = b.border_l_0();
            }
            if let Some(tp) = tp {
                b = b.tooltip(tip(*tp));
            }
            d = d.child(b);
        }
        d
    };
    let look = div().flex().items_center().gap(u(6.)).child(lab("描き方")).child(choice(
        "markLook",
        &[("fill", "塗り", None), ("line", "輪郭", None), ("both", "両方", Some("塗り＋輪郭"))],
        &mk.look,
        true,
    ));
    let shape = div().flex().items_center().gap(u(6.)).child(div().text_color(rgb(pal::SUB)).child("形")).child(choice(
        "markShape",
        &[("kind", "分類", Some("分類の形（● ▲ ■ ★ ◆）")), ("dot", "点", Some("どの分類も丸（色で見分ける）"))],
        &mk.shape,
        false,
    ));
    let base = div().text_size(u(fs::SM)).text_color(rgb(pal::TXT));
    if inline {
        return base
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(u(12.))
            .gap_y(u(6.))
            .child(size_row)
            .child(alpha_row)
            .child(by)
            .child(look)
            .child(shape);
    }
    base.flex()
        .flex_col()
        .gap(u(5.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(4.))
                        .pr(u(10.))
                        .border_r_2()
                        .border_color(rgb(pal::LINE2))
                        .child(size_row)
                        .child(alpha_row),
                )
                .child(by),
        )
        .child(div().flex().flex_wrap().items_center().gap(u(12.)).child(look).child(shape))
}

/// 数の字（7 → "7"・2.5 → "2.5"）。
fn trim(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 凡例（分類ごとの見本と数・灰＝画像なし・多量・転写候補／ピッチの線・軸の名前）。
fn legend(st: &Entity<MapState>, big: bool, cx: &App) -> Div {
    let s = st.read(cx);
    let base = div()
        .flex()
        .flex_wrap()
        .gap_x(u(if big { 14. } else { 10. }))
        .gap_y(u(2.))
        .text_size(u(if big { 12.5 } else { fs::XS }))
        .text_color(rgb(pal::SUB));
    let Some(d) = s.data.as_ref().filter(|d| d.ok && !d.points.is_empty()) else { return base };
    let m = model(cx).read(cx);
    let mut used: Vec<(String, usize)> = vec![];
    let mut noimg = false;
    for &k in s.visible.iter() {
        let p = &d.points[k];
        noimg |= p.img.is_none();
        match used.iter_mut().find(|u| u.0 == p.kind) {
            Some(u) => u.1 += 1,
            None => used.push((p.kind.clone(), 1)),
        }
    }
    let n = |k: &str| k.parse::<f64>().unwrap_or(f64::MAX);
    used.sort_by(|a, b| n(&a.0).total_cmp(&n(&b.0)));
    let dot = s.mk.shape == "dot";
    let icon = move |shape: Shape, c: Hsla| {
        let shape = if dot { Shape::Circle } else { shape };
        canvas(|_, _, _| {}, move |b, _, w, _| draw::paint_icon(b, shape, c, w)).size(u(11.)).flex_none()
    };
    let item = || div().flex().items_center().gap(u(3.)).whitespace_nowrap();
    let mut out = base;
    for (k, cnt) in used {
        let v = m.kind_of(&Value::String(k));
        let c = crate::theme::css_color(v["color"].as_str().unwrap_or("")).unwrap_or_else(|| rgb(0x333333).into());
        let name = v["name"].as_str().unwrap_or("").to_string();
        out = out.child(item().child(icon(shape_of(v["mark"].as_str().unwrap_or("●")), c)).child(format!("{name} {cnt}")));
    }
    if noimg {
        out = out.child(
            item()
                .id("lg-noimg")
                .tooltip(tip("画像の無い欠陥は、分類の形のまま灰色で描きます"))
                .child(icon(Shape::Circle, rgb(col::NOIMG).into()))
                .child("灰＝画像なし"),
        );
    }
    if !d.bands.is_empty() {
        out = out.child(
            item()
                .id("lg-band")
                .tooltip(tip("多量（処理落ち）の範囲"))
                .child(div().w(u(12.)).h(u(9.)).bg(gpui::rgba(col::BAND_KEY)))
                .child(format!("多量 {}", d.bands.len())),
        );
    }
    match m.view {
        View::Pairs => out = out.child(item().text_color(rgb(col::PAIR)).child("― 転写候補")),
        View::Pitch => out = out.child(item().text_color(rgb(col::PITCH)).child("― ピッチ")),
        _ => {}
    }
    // 小さい MAP では、すぐ下の「横・縦」の欄が軸を言うので、その場所に囲めることを出す（行を増やさない）
    let hint = !big && matches!(m.view, View::Grid | View::Map);
    if hint {
        return out.when(s.region.is_none(), |d| d.child(item().text_color(rgb(pal::ACC)).child("⬚ ドラッグで囲んで絞る・ホイールで拡大")));
    }
    out.child(item().child(format!("縦:{} 横:{}", d.label_y, d.label_x)))
}

/// 横・縦の項目の欄（表示項目の札を置く。中身は表示項目の担当: pins::place_zone）。
fn slots(row: bool, cx: &mut App) -> Div {
    let x = crate::views::pins::place_zone("mapx", cx);
    let y = crate::views::pins::place_zone("mapy", cx);
    if row {
        let cell = |e: AnyElement| div().flex_1().min_w(u(120.)).child(e);
        div().flex().gap(u(6.)).child(cell(x)).child(cell(y)).flex_1().min_w(u(220.))
    } else {
        // 右の欄では横・縦を縦に並べる（欄の幅いっぱいを 1 つずつ使い、札が名前の横に 1 段で入る。半分の幅だと札が 2 段目に落ちる）
        div().flex().flex_col().gap(u(4.)).child(x).child(y)
    }
}

/// MAP を描けないときの言葉（MAP X/Y に DETECT_INFO の項目を設定してください など）。
fn msg(st: &Entity<MapState>, cx: &App) -> Option<Div> {
    let d = st.read(cx).data.clone()?;
    (!d.ok && !d.msg.is_empty()).then(|| crate::widgets::hint(d.msg.clone()))
}

// ------------------------------------------------------------ 浮かせる札

/// 浮かせる札（MAP の欠陥に指を乗せると、その欠陥の縮小画像・番号・分類・面・位置を、点の横に出す）。
/// 中身は一覧のカードと同じ物（画像表示の項目と値・欠陥No・分類）。画像の無い欠陥は、MAP の横・縦の値を出す。
fn popup<V: HasTarget + Render>(me: &mut V, window: &mut Window, cx: &mut Context<V>) -> Option<AnyElement> {
    let (k, at) = me.target().hover?;
    let frame = me.target().hit.borrow().bounds?;
    let st = map_state(cx);
    let d = st.read(cx).data.clone()?;
    let p = d.points.get(k)?.clone();
    let m = model(cx).read(cx);
    let im = p.img.as_ref().and_then(|key| m.imap.get(key)).cloned();
    let kind = m.kind_of(&Value::String(p.kind.clone()));
    let rows: Vec<(String, String)> = match &im {
        Some(im) => {
            m.card.iter().enumerate().map(|(i, c)| (c["label"].as_str().unwrap_or("").to_string(), text_of(&im["vals"][i]))).collect()
        }
        None => vec![
            (if d.label_x.is_empty() { "横".into() } else { d.label_x.clone() }, num_text(p.x)),
            (if d.label_y.is_empty() { "縦".into() } else { d.label_y.clone() }, num_text(p.y)),
        ],
    };
    let view = m.view;
    let hint = if p.img.is_some() && matches!(view, View::Grid | View::Map) {
        if view == View::Map {
            "押す＝画像情報へ・ダブルクリック＝拡大"
        } else {
            "押す＝一覧で選ぶ・ダブルクリック＝拡大"
        }
    } else if matches!(view, View::Pairs | View::Pitch) {
        "押す＝候補を選ぶ"
    } else {
        "画像の無い欠陥です"
    };
    let no = match &im {
        Some(im) => text_of(&im["no"]),
        None => p.no.clone(),
    };
    let no = if no.is_empty() { "—".to_string() } else { no };
    let (kname, kmark, kcolor) = match &im {
        Some(im) => (text_of(&im["kname"]), text_of(&im["kmark"]), text_of(&im["kcolor"])),
        None => (text_of(&kind["name"]), text_of(&kind["mark"]), text_of(&kind["color"])),
    };
    // 札の大きさ（字の行はおよそ 17px・間 5px）。枠が低いときは画像を縮める
    let gap = 14.0;
    let (fw, fh) = (f32::from(frame.size.width), f32::from(frame.size.height));
    let fit_w = fw >= POP_W * 2.0 + gap * 2.0;
    let room = fh - MAP_HEAD - 4.0;
    let other = 16.0 + 18.0 + 5.0 + 5.0 + rows.len() as f32 * 22.0 + 24.0;
    let mut ih = IMG_H;
    if fit_w && ih + other > room {
        ih = (IMG_H - (ih + other - room)).max(IMG_MIN);
    }
    let ph = ih + other;
    let fit_h = room >= ph;
    let vp = window.viewport_size();
    let (fl, fr, ft, fb) = (f32::from(frame.origin.x), f32::from(frame.right()), f32::from(frame.origin.y), f32::from(frame.bottom()));
    let (l, r) = if fit_w { (fl + 4.0, fr - 4.0) } else { (8.0, f32::from(vp.width) - 8.0) };
    let (t, b) = if fit_h { (ft + MAP_HEAD, fb - 4.0) } else { (8.0, f32::from(vp.height) - 8.0) };
    let (hx, hy) = (f32::from(at.x), f32::from(at.y));
    let mut x = hx + gap;
    let y = hy - ph / 2.0;
    if !fit_w {
        // 枠が狭ければ、MAP を覆わないよう枠の外（左を先に）へ
        x = if fl - gap - POP_W >= l { fl - gap - POP_W } else { fr + gap };
    } else if x + POP_W > r {
        // 右に入らなければ点の左へ
        x = hx - gap - POP_W;
    }
    let x = x.min(r - POP_W).max(l);
    let y = y.min(b - ph).max(t);
    let who = cx.entity_id();
    let pic = parts::thumb_box(p.img.as_deref(), ih * 4.0 / 3.0, ih, false, who, cx).rounded(u(4.)).map(|d| {
        if p.img.is_none() {
            d.bg(rgb(pal::CARD)).text_color(rgb(pal::SUB))
        } else {
            d
        }
    });
    let body = div()
        .w(px(POP_W))
        .flex()
        .flex_col()
        .gap(u(5.))
        .p(u(8.))
        .bg(rgb(pal::PANE))
        .border_1()
        .border_color(rgb(col::POP_LINE))
        .rounded(u(8.))
        .shadow_lg()
        .text_size(u(12.5))
        .text_color(rgb(pal::TXT))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .font_weight(FontWeight::BOLD)
                .whitespace_nowrap()
                .child(format!("欠陥No:{no} {kname}"))
                .child(parts::mark_span(&kmark, &kcolor))
                .child(div().flex_1())
                .child(parts::face_tag(&p.side, cx)),
        )
        .child(div().flex().justify_center().child(pic))
        .children(rows.into_iter().map(|(a, b)| {
            div()
                .flex()
                .justify_between()
                .gap(u(12.))
                .child(div().text_color(rgb(pal::SUB)).overflow_hidden().whitespace_nowrap().child(a))
                .child(div().font_family(crate::theme::mono_font()).text_size(u(fs::SM)).whitespace_nowrap().child(b))
        }))
        .child(div().text_color(rgb(pal::SUB)).text_size(u(fs::XS)).border_t_1().border_color(rgb(pal::LINE2)).pt(u(5.)).child(hint));
    Some(
        deferred(anchored().position_mode(gpui::AnchoredPositionMode::Window).position(point(px(x), px(y))).child(body))
            .with_priority(2)
            .into_any_element(),
    )
}

// ------------------------------------------------------------ 右の MAP

/// MAP（右の欄のブロック）。
pub struct MapBlock {
    st: Entity<MapState>,
    t: Target,
    /// 図の上（面・印の操作）と下（凡例・横と縦の札）の高さ（測った値。欄の最小の高さに使う）
    top_h: Rc<std::cell::Cell<f32>>,
    bot_h: Rc<std::cell::Cell<f32>>,
}

/// 右の欄の MAP の図の最小の高さ（map_canvas の min_h と同じ）。
const CANVAS_MIN: f32 = 90.0;

impl HasTarget for MapBlock {
    fn target(&mut self) -> &mut Target {
        &mut self.t
    }
}

impl MapBlock {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let st = cx.new(|cx| MapState::new(window, cx));
        cx.set_global(MapHandle(st.clone()));
        cx.observe(&st, |_, _, cx| cx.notify()).detach();
        let ls = layout_state(cx);
        let st2 = st.clone();
        cx.observe(&ls, move |_, _, cx| st2.update(cx, |s, cx| s.on_layout(cx))).detach();
        MapBlock { st, t: Target::default(), top_h: Rc::default(), bot_h: Rc::default() }
    }
}

/// 見出しの右（数と「⤢ 中央で大きく」／「⤡ 右へ戻す」）。
fn head_bn(st: &Entity<MapState>, cx: &App) -> Vec<AnyElement> {
    let big = model(cx).read(cx).view == View::Map;
    let go = div()
        .id("mapBigBtn")
        .flex_none()
        .ml(u(6.))
        .px(u(8.))
        .rounded(u(5.))
        .border_1()
        .border_color(rgb(0xb7cbe6))
        .bg(rgb(pal::PANE))
        .text_color(rgb(pal::ACC))
        .text_size(u(fs::SM))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal::ACCBG)))
        .tooltip(tip(if big { "中央の MAP をしまい、画像一覧に戻す" } else { "MAP を中央に大きく出す" }))
        .on_click(move |_, _, cx| {
            let m = model(cx);
            m.update(cx, |m, cx| m.set_view(if big { View::Grid } else { View::Map }, cx));
        })
        .child(if big { "⤡ 右へ戻す" } else { "⤢ 中央で大きく" });
    // 狭い欄では、数（58件〈画像あり 9〉）の方を … で省き、ボタンは切らない
    vec![div().squeeze_text().child(st.read(cx).title(cx)).into_any_element(), go.into_any_element()]
}

impl MapBlock {
    /// 欄の最小の高さ（見出し・操作・図の最小・凡例・横と縦の札が切れずに入る高さ。shell.rs が欄に取る）。
    /// 中央に大きく出している間は見出しだけなので 0。
    pub fn min_height(&self, cx: &App) -> f32 {
        let (t, b) = (self.top_h.get(), self.bot_h.get());
        if model(cx).read(cx).view == View::Map || t <= 0.0 {
            return 0.0;
        }
        // 見出し 32・上下の余白 4+4・間 6×2
        32.0 + 8.0 + 12.0 + t + CANVAS_MIN + b
    }
}

impl Render for MapBlock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.st.clone();
        let who = cx.entity_id();
        let bn = head_bn(&st, cx);
        // 中央の MAP を出している間は、操作も描く先もあちら（ここは見出しだけ）
        if model(cx).read(cx).view == View::Map {
            return block("map", bn, div(), cx);
        }
        // 欄が低すぎて入りきらないとき（shell.rs が最小の高さを減らしたとき）は、ブロックの枠（layout::block）が中を縦に送る
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .px(u(8.))
            .py(u(4.))
            .gap(u(6.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(u(6.))
                    .relative()
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_between()
                            .gap(u(6.))
                            .child(side_seg(&st, cx))
                            .child(zoom_bar(&st, cx)),
                    )
                    .child(mark_bar(&st, false, window, cx).flex_none())
                    .child(measure(self.top_h.clone(), false, who)),
            )
            .child(map_canvas("map", &st, &self.t, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(u(6.))
                    .relative()
                    .children(region_line(&st, false, cx))
                    .child(legend(&st, false, cx).flex_none())
                    .child(slots(false, cx).flex_none())
                    .children(msg(&st, cx))
                    .child(measure(self.bot_h.clone(), false, who)),
            );
        let pop = popup(self, window, cx);
        div().size_full().child(block("map", bn, body, cx)).children(pop).into_any_element()
    }
}

// ------------------------------------------------------------ 中央の大きな MAP

/// 中央の大きな MAP（見方「MAP」）。
pub struct BigMap {
    st: Entity<MapState>,
    t: Target,
}

impl HasTarget for BigMap {
    fn target(&mut self) -> &mut Target {
        &mut self.t
    }
}

impl BigMap {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let st = map_state(cx);
        cx.observe(&st, |_, _, cx| cx.notify()).detach();
        BigMap { st, t: Target::default() }
    }
}

impl Render for BigMap {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.st.clone();
        let ctl = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(u(12.))
            .gap_y(u(6.))
            .child(side_seg(&st, cx))
            .child(zoom_bar(&st, cx))
            .child(mark_bar(&st, true, window, cx))
            .child(slots(true, cx))
            .children(msg(&st, cx));
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(u(6.))
            .mt(u(6.))
            .mx(u(10.))
            .mb(u(8.))
            .px(u(10.))
            .py(u(8.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .child(ctl)
            .child(map_canvas("mapBig", &st, &self.t, cx))
            .children(region_line(&st, true, cx))
            .child(legend(&st, true, cx).flex_none());
        let pop = popup(self, window, cx);
        div().flex().flex_col().size_full().child(body).children(pop)
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    /// 表面の幅 500〜1100・長さ 0〜1600 を囲む。
    fn enclose(cx: &mut App) {
        let st = map_state(cx);
        let side = st.read(cx).side_list(cx).first().cloned().unwrap_or_default();
        st.update(cx, |s, cx| s.set_region(Some(Win { side, x0: 400.0, x1: 1500.0, y0: 0.0, y1: 1700.0 }), cx));
    }
    vec![
        // 右の MAP で囲んで一覧を絞った所・中央の MAP で囲んだ所・囲みを拡大した所
        Scene { name: "map-region", run: |_, cx| enclose(cx), settle_ms: 800 },
        Scene {
            name: "map-region-big",
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Map, cx));
                enclose(cx)
            },
            settle_ms: 800,
        },
        Scene {
            name: "map-zoom",
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_view(View::Map, cx));
                enclose(cx);
                map_state(cx).update(cx, |s, cx| {
                    let w = s.region.as_ref().map(|r| r.0.clone());
                    s.set_zoom(w, cx)
                });
            },
            settle_ms: 800,
        },
        Scene { name: "view-map", run: |_, cx| model(cx).update(cx, |m, cx| m.set_view(View::Map, cx)), settle_ms: 600 },
        Scene {
            name: "map-hover",
            run: |_, cx| {
                // 右の MAP の、画像のある最初の欠陥に指を乗せた形（浮かせる札）
                let v = views(cx);
                let st = map_state(cx);
                let k = st.read(cx).data.as_ref().and_then(|d| st.read(cx).visible.iter().copied().find(|&k| d.points[k].img.is_some()));
                let Some(k) = k else { return };
                v.map.update(cx, |me, cx| {
                    let pos = me.t.hit.borrow().pos_of(k);
                    if let Some(pos) = pos {
                        me.t.hover = Some((k, pos));
                    }
                    cx.notify();
                });
            },
            settle_ms: 600,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_pick_the_defect_ahead() {
        let pts = [(0, 100., 100.), (1, 110., 200.), (2, 300., 130.), (3, 100., 400.), (4, 20., 90.), (5, 250., 110.)];
        let go = |k: usize, d| ahead(&pts, pts[k], d);
        assert_eq!(go(0, Dir::Down), Some(1), "まっすぐ下に近い物");
        assert_eq!(go(1, Dir::Down), Some(3));
        assert_eq!(go(3, Dir::Up), Some(1));
        assert_eq!(go(0, Dir::Right), Some(5));
        assert_eq!(go(0, Dir::Left), Some(4));
        assert_eq!(go(3, Dir::Down), None, "先に無ければ動かない");
        assert_eq!(go(2, Dir::Up), Some(5), "斜めでも、その向きにあれば選ぶ");
    }
}
