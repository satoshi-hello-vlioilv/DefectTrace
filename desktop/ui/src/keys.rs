//! 方向キーの共通の仕組み。
//!
//! どの画面でも同じ決まりで動くように、「押せる物・並びの行」は描くときに自分の場所を届け出て（[`KeySpot::key_spot`]）、
//! 「欄・窓」は自分の枠を届け出る（[`pane`]・[`modal`]）。矢印はその届けの中から、向きの先でいちばん近い物へ印（青い枠）を移す。
//! 並びの続きが隠れていれば、その分だけ送る。Enter・Space は印の付いた物を押す。画面ごとの作り込みは要らず、
//! 新しいボタンや小窓も、共通の部品（widgets.rs）で作れば矢印が効く。
//!
//! 受ける所の順: いちばん上の窓・小窓（重ねた物の後ろは動かさない）→ 押した欄 → 中央。
//! 自分の選びを持つ画面（画像一覧・MAP・転写・ピッチ）は、shell が向きを渡す。

use crate::theme::pal;
use gpui::prelude::*;
use gpui::{
    canvas, div, point, px, quad, rgb, Action, App, Bounds, ElementId, FocusHandle, Focusable, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollHandle, SharedString, TouchPhase, Window,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// 動く向き。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

impl Dir {
    /// 並びを 1 本とみたときの進み（前へ −1・次へ 1）。
    pub fn sign(self) -> isize {
        match self {
            Dir::Up | Dir::Left | Dir::PageUp | Dir::Home => -1,
            _ => 1,
        }
    }
    pub fn sideways(self) -> bool {
        matches!(self, Dir::Left | Dir::Right)
    }
    /// 1 画面分・端まで一度に動くキー
    fn jumps(self) -> bool {
        matches!(self, Dir::PageUp | Dir::PageDown | Dir::Home | Dir::End)
    }
}

/// 方向キーを押した（extend: Shift を押しながら＝選びを広げる）。
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = dt, no_json)]
pub struct Go {
    pub dir: Dir,
    pub extend: bool,
}

/// 入力欄に字を打っている間の ↑ ↓（欄から並びへ移る）。
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = dt, no_json)]
pub struct Leave {
    pub dir: Dir,
}

type Run = Rc<dyn Fn(&mut Window, &mut App)>;
type Side = Rc<dyn Fn(bool, &mut Window, &mut App) -> bool>;

/// 印を置ける物の性質。
#[derive(Clone, Default)]
pub struct Spot {
    /// 今の値・選んでいる物（初めはここから動く）
    on: bool,
    /// 初めに印を置く物
    first: bool,
    /// 印が来たら押す（頁の並び・一覧の選び。選びが印に付いてくる）
    follow: bool,
    /// 字を打つ欄（押したときは、打つ所の線だけを見せる）
    typed: bool,
    /// 押す代わりにすること（表の行を開く など）
    run: Option<Run>,
    /// 並びの見える枠（行が自分で切る一覧は、描く切り取りからは枠が分からないので渡す）
    within: Option<Bounds<Pixels>>,
    /// 横に並ぶ図の棒（Home・End は左右の端、PageUp・PageDown は 1 画面分の横へ）
    across: bool,
    /// ← → のときにすること（木をたたむ・開く。true = 済んだ）
    side: Option<Side>,
}

impl Spot {
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    pub fn typed(mut self) -> Self {
        self.typed = true;
        self
    }
    pub fn first(mut self, first: bool) -> Self {
        self.first = first;
        self
    }
    /// 自分で字を切る行（overflow_hidden）に: その並びの見える枠
    pub fn within(mut self, list: &gpui::UniformListScrollHandle) -> Self {
        let view = list.0.try_borrow().ok().map(|l| l.base_handle.bounds());
        self.within = view.filter(|v| v.size.height > px(0.));
        self
    }
    /// 縦軸の字などに隠れる所を除いた、図の見える枠
    pub fn within_box(mut self, view: Bounds<Pixels>) -> Self {
        self.within = Some(view);
        self
    }
    pub fn follow(mut self) -> Self {
        self.follow = true;
        self
    }
    pub fn across(mut self) -> Self {
        self.across = true;
        self
    }
    /// 印が来ただけでは押さない（探した字が消える など、押すと失う物があるときは Enter で）
    pub fn follow_if(mut self, yes: bool) -> Self {
        self.follow = yes;
        self
    }
    pub fn run(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.run = Some(Rc::new(f));
        self
    }
    pub fn side(mut self, f: impl Fn(bool, &mut Window, &mut App) -> bool + 'static) -> Self {
        self.side = Some(Rc::new(f));
        self
    }
}

struct Item {
    key: u64,
    b: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    /// 入っている枠（regions の位置）
    region: usize,
    spot: Spot,
}

impl Item {
    /// 半分より多く見えている（横に長い表の行は、縦だけで見る）
    fn seen(&self) -> bool {
        let y = self.b.center().y;
        overlap(&self.mask, &self.b) && self.mask.top() <= y && y <= self.mask.bottom()
    }
}

struct Region {
    id: SharedString,
    b: Bounds<Pixels>,
    modal: bool,
    /// 欄の中身の送り（行の無い欄は、矢印でこれを送る）
    scroll: Option<ScrollHandle>,
    /// Esc で閉じるとき
    close: Option<Run>,
}

impl Region {
    /// 送る中身があるか
    fn scrolls(&self) -> bool {
        self.scroll.as_ref().is_some_and(|h| h.max_offset().y > px(0.5) || h.max_offset().x > px(0.5))
    }
}

/// 字を打っている欄の種類。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Typing {
    /// 1 行の欄
    Line,
    /// 複数行の欄（↑ ↓ は行の間の動き）
    Lines,
}

impl Typing {
    fn read(w: &Window) -> Option<Typing> {
        let on = w.context_stack();
        let has = |k: &str| on.iter().any(|c| c.contains(k));
        has("Input").then(|| if has("DtKeep") { Typing::Lines } else { Typing::Line })
    }
}

/// いま字を打っている欄の種類（打っていなければ None）。
pub fn typing_now() -> Option<Typing> {
    with(|s| s.kind)
}

#[derive(Default)]
struct State {
    items: Vec<Item>,
    regions: Vec<Region>,
    /// 枠（受ける所）ごとの、印の付いた物
    cur: HashMap<SharedString, u64>,
    /// 前のこまで受けていた枠。印を描く所は 1 つだけにする（描く途中では、後から重なる小窓がまだ届いていない）
    top: Option<SharedString>,

    /// 押した欄（None = 中央）
    zone: Option<SharedString>,
    /// 印を見せる（キーで動かしている間。マウスを押すと消す）
    show: bool,
    /// 最後に押した所と、その枠
    at: Option<(Point<Pixels>, SharedString)>,
    /// 字を打っている欄のある枠（下の案内と、欄の青い線がついていく）
    typing: Option<SharedString>,
    /// その欄の鍵
    typed: u64,
    /// 出ている字を打つ欄（枠・場所・焦点。Tab はこの中だけを回る）
    inputs: Vec<(usize, Bounds<Pixels>, FocusHandle)>,
    /// 打っている欄の種類（描き終えた画面から読む）
    kind: Option<Typing>,
    /// 最後に使ったのはマウス（false: キー）
    mouse: bool,
    /// 選べる物の無い所を送っている（枠・送る所・見える枠）
    reading: Option<(SharedString, Point<Pixels>, Bounds<Pixels>)>,
    /// 自分で流したマウスの出来事（人が押したとみなさない）
    synth: bool,
}

thread_local!(static ST: RefCell<State> = RefCell::default());

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

impl State {
    /// 欄を離れたら、打っていた欄から動き始める（矢印で止まれる欄だけ。表の中の欄は、表が自分で決める〈aim〉）。
    fn start_at_typed(&mut self) {
        let is_spot = self.items.iter().any(|i| i.key == self.typed);
        if let Some(id) = self.typing.clone().filter(|_| is_spot && self.kind.is_some()) {
            self.cur.insert(id, self.typed);
        }
    }

    /// 届けを捨てる（描き始め・後ろを隠す窓）。
    fn forget(&mut self) {
        self.regions.clear();
        self.items.clear();
        self.inputs.clear();
    }
}

/// 中央の枠の名前。
pub const CENTER: &str = "center";

// ------------------------------------------------------------ 届け出（描くとき）

fn cover(paint: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static) -> impl IntoElement {
    canvas(|_, _, _| {}, move |b, _, w, cx| paint(b, w, cx)).absolute().top_0().left_0().size_full()
}

/// 描き始め（画面のいちばん初めに置く）: 前のこまの届けを捨てる。無くなった小窓の印も忘れる。
pub fn begin() -> impl IntoElement {
    cover(|_, w, cx| {
        // 欄を開いたまま、ほかの物を押してから打ち直したら、また欄から動き始める
        w.on_key_event(|e: &gpui::KeyDownEvent, phase, _, _| {
            if phase == gpui::DispatchPhase::Capture && e.keystroke.key_char.is_some() {
                with(State::start_at_typed);
            }
        });
        // 押した所を覚える。画面の要素で受けると、重ねた窓の中で押した事が届かないので、窓から直に受ける
        w.on_mouse_event(|e: &MouseDownEvent, phase, w, _| {
            if phase == gpui::DispatchPhase::Capture && pressed(e.position) {
                w.refresh();
            }
        });
        // 窓・小窓が開いた・閉じた・打つ欄が替わったら、下の案内と欄の線を描き直す（枠の届けは、描き終えてそろう）
        let top = with(|s| {
            s.top = active_id(s);
            s.top.clone()
        });
        let was = (top, with(|s| s.typing.take()), typing_now(), with(|s| s.typed), wide());
        w.defer(cx, move |w, _| {
            let kind = Typing::read(w);
            let now = (with(|s| active_id(s)), with(|s| s.typing.clone()), kind, with(|s| s.typed), wide());
            with(|s| {
                s.kind = kind;
                if was.1 != s.typing || kind != was.2 || s.typed != was.3 {
                    s.start_at_typed();
                }
            });
            if was == now {
                return;
            }
            // Tab や Enter で打つ欄へ移ったときも、その欄が受けている物として見せる
            if let (Some(at), false) = (&now.1, modal_open()) {
                with(|s| s.zone = Some(at.clone()).filter(|z| z != CENTER));
            }
            // 打ち始めたら、黒い枠は消す（打つ欄は、その欄の青い枠で示す）
            if kind.is_some() && was.2.is_none() {
                with(|s| s.show = false);
            }
            w.refresh();
        });
        with(|s| {
            let State { regions, cur, .. } = s;
            cur.retain(|id, _| regions.iter().any(|r| r.id == *id));
            s.forget();
        })
    })
}

fn region(id: impl Into<SharedString>, modal: bool, scroll: Option<ScrollHandle>, close: Option<Run>) -> impl IntoElement {
    let id = id.into();
    cover(move |b, _, _| with(|s| s.regions.push(Region { id, b, modal, scroll, close })))
}

/// 字を打つ欄の目印（欄を包む入れ物の子に置く）: 打っている間、この欄のある枠がキーを受けている物とする。
pub fn typing<T: Focusable + 'static>(st: &gpui::Entity<T>) -> impl IntoElement {
    let (key, focus) = (hash(&field_id(st)), st.clone());
    cover(move |b, w, cx| {
        let focus = focus.read(cx).focus_handle(cx);
        with(|s| {
            let r = s.regions.iter().rposition(|r| r.b.contains(&b.center())).map(|r| root_of(s, r));
            if focus.is_focused(w) {
                s.typing = r.map(|r| s.regions[r].id.clone());
                s.typed = key;
            }
            s.inputs.push((r.unwrap_or(usize::MAX), b, focus));
        })
    })
}

/// 字を打つ欄の鍵（矢印で止まる物・離れるときの始まり）。
pub fn field_id<T: 'static>(st: &gpui::Entity<T>) -> ElementId {
    ("field", st.entity_id()).into()
}

/// 画面いっぱいに重ねる窓（拡大・並べて見る）の、いちばん初めの子に置く: 後ろの欄・物・字を打つ欄は受けない。
pub fn front() -> impl IntoElement {
    cover(|_, _, _| with(State::forget))
}

/// Tab: 受けている所の、次（前）の字を打つ欄へ。無ければ動かない（重ねた窓の後ろへは行かない）。
pub fn next_input(back: bool, w: &mut Window, cx: &mut App) {
    let to = with(|s| {
        // 重ねた窓が開いていれば、その中だけ
        let top = s.regions.iter().rposition(|r| r.modal);
        let mut own: Vec<_> = s.inputs.iter().filter(|i| top.is_none_or(|t| i.0 == t)).collect();
        own.sort_by(|a, b| a.1.top().partial_cmp(&b.1.top()).unwrap().then(a.1.left().partial_cmp(&b.1.left()).unwrap()));
        let now = own.iter().position(|i| i.2.is_focused(w));
        let n = own.len();
        let to = match (now, back) {
            _ if n == 0 => return None,
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
            (None, true) => n - 1,
            (None, false) => 0,
        };
        Some(own[to].2.clone())
    });
    if let Some(f) = to {
        w.focus(&f, cx);
        w.refresh();
    }
}

/// 欄の枠（送らない入れ物の、いちばん初めの子に置く）。
pub fn pane(id: impl Into<SharedString>) -> impl IntoElement {
    region(id, false, None, None)
}

/// 中身を送る欄の枠（行が無い欄は、矢印で中身を送る）。
pub fn scroll_pane(id: impl Into<SharedString>, scroll: ScrollHandle) -> impl IntoElement {
    region(id, false, Some(scroll), None)
}

/// 重ねた窓・小窓の枠（開いている間、後ろの画面はキーを受けない）。
pub fn modal(id: impl Into<SharedString>) -> impl IntoElement {
    region(id, true, None, None)
}

/// 重ねた小窓の枠（Esc で close を呼ぶ）。
pub fn modal_closing(id: impl Into<SharedString>, close: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    region(id, true, None, Some(Rc::new(close)))
}

/// 幕（`widgets::dismiss`）を持たない小窓を、枠ごと包む（中を送る小窓でも、枠は動かない）。
pub fn popup(id: impl Into<SharedString>, close: impl Fn(&mut Window, &mut App) + 'static, body: impl IntoElement) -> gpui::Div {
    div().relative().child(modal_closing(id, close)).child(body)
}

fn hash(id: &ElementId) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    h.finish()
}

/// 矢印で印を移せる物（ボタン・選ぶ行・チェック など）。
pub trait KeySpot: ParentElement + Sized {
    fn key_spot(self, id: impl Into<ElementId>, spot: Spot) -> Self {
        let key = hash(&id.into());
        self.child(cover(move |b, w, _| place_key(key, b, spot, w)))
    }
}

/// 自分で描く図の中の物（棒・升目の行 など）を、描いた所 b に置く（描く中で呼ぶ）。
pub fn place(id: impl Into<ElementId>, b: Bounds<Pixels>, spot: Spot, w: &mut Window) {
    place_key(hash(&id.into()), b, spot, w);
}

fn place_key(key: u64, b: Bounds<Pixels>, spot: Spot, w: &mut Window) {
    let clip = w.content_mask().bounds;
    let mask = spot.within.unwrap_or(clip);
    let ring = with(|s| {
        let c = b.center();
        let region = s.regions.iter().rposition(|r| r.b.contains(&c) || overlap(&r.b, &b))?;
        let root = root_of(s, region);
        let id = &s.regions[root].id;
        let ring = s.show && root == active(s) && s.top.as_ref().is_none_or(|t| t == id) && s.cur.get(id) == Some(&key);
        s.items.push(Item { key, b, mask, region, spot });
        Some(ring)
    });
    if ring == Some(true) {
        // 小さい物（チェック・色の見本）は、枠を外へ離す（物の色と紛れない）
        let edge = b.dilate(px(if b.size.height < px(20.) { 4. } else { 1. })).intersect(&clip);
        // 淡い青を重ねる（枠のある札やボタンの中でも、印の付いた 1 つが面で見分けられる）
        w.paint_quad(gpui::fill(edge, gpui::rgba((pal::ACC << 8) | 0x20)).corner_radii(px(4.)));
        // 濃い線の内に白い線（青いボタンの上でも、濃い線が地に沈まない。Windows の印と同じ形）
        let line = |b, r: f32, t: f32, c| quad(b, px(r), gpui::transparent_black(), px(t), rgb(c), gpui::BorderStyle::Solid);
        w.paint_quad(line(edge.dilate(px(-2.)), 2., 1., pal::PANE));
        w.paint_quad(line(edge, 4., 2., pal::KEY));
    }
}

impl<T: ParentElement + Sized> KeySpot for T {}

// ------------------------------------------------------------ 受ける所

fn overlap(a: &Bounds<Pixels>, b: &Bounds<Pixels>) -> bool {
    let i = a.intersect(b);
    i.size.width > px(0.) && i.size.height > px(0.)
}

/// 物が、見える枠の横からはみ出している（線の太さ・端数の分は数えない）
fn spills(b: &Bounds<Pixels>, mask: &Bounds<Pixels>) -> bool {
    b.left() < mask.left() - px(2.) || b.right() > mask.right() + px(2.)
}

/// 中央の並び（表）が、横に送れるほど広いか（下の案内に「横に送る」を出すか）。
pub fn wide() -> bool {
    with(|s| {
        let at = |i: &Item| s.regions.get(root_of(s, i.region)).is_some_and(|r| !r.modal && r.id == CENTER);
        s.items.iter().any(|i| at(i) && overlap(&i.mask, &i.b) && spills(&i.b, &i.mask))
    })
}

/// 印の付き方のおかしい所（測る道具が、キーを押すたびに見る）。
pub fn fault() -> Option<String> {
    with(|s| {
        let a = active(s);
        let own: Vec<&Item> = s.items.iter().filter(|i| root_of(s, i.region) == a).collect();
        let pos = |i: &Item| format!("{:.0},{:.0}", f32::from(i.b.center().x), f32::from(i.b.center().y));
        let mut names = std::collections::HashMap::new();
        if let Some((x, y)) = own.iter().find_map(|i| names.insert(i.key, *i).map(|x| (x, i))) {
            return Some(format!("同じ名前の物が 2 つある（{} と {}）", pos(x), pos(y)));
        }
        let cur = s.regions.get(a).filter(|_| s.show).and_then(|r| s.cur.get(&r.id))?;
        match own.iter().find(|i| i.key == *cur) {
            Some(i) if i.seen() => None,
            Some(i) => Some(format!("印の付いた物が隠れている（{}）", pos(i))),
            None => Some("印の付いた物が消えた".into()),
        }
    })
}

/// いま受ける枠（いちばん上の窓 → 押した欄 → 中央）。
fn active(s: &State) -> usize {
    let find = |id: &str| s.regions.iter().position(|r| !r.modal && r.id == id);
    s.regions.iter().rposition(|r| r.modal).or_else(|| s.zone.as_ref().and_then(|z| find(z))).or_else(|| find(CENTER)).unwrap_or(usize::MAX)
}

/// その枠の名前。
fn active_id(s: &State) -> Option<SharedString> {
    s.regions.get(active(s)).map(|r| r.id.clone())
}

/// 枠 i を受け持つ所（窓の中の枠は、その窓。欄は自分）。
fn root_of(s: &State, i: usize) -> usize {
    s.regions[..=i].iter().rposition(|r| r.modal).unwrap_or(i)
}

/// 窓・小窓が開いているか。
pub fn modal_open() -> bool {
    with(|s| s.regions.iter().any(|r| r.modal))
}

/// 押した欄（中央なら None）。
pub fn zone() -> Option<SharedString> {
    with(|s| s.zone.clone().filter(|z| s.regions.iter().any(|r| !r.modal && r.id == *z)))
}

/// 押した欄が、送るだけの欄か（選ぶ物が無い。← → は中央が受ける）。
pub fn zone_only_scrolls() -> bool {
    with(|s| s.zone.is_some() && !s.items.iter().any(|i| root_of(s, i.region) == active(s)))
}

/// キーを受ける欄を替える（None = 中央）。替わったら true。
pub fn set_zone(z: Option<SharedString>) -> bool {
    with(|s| {
        s.show &= z.is_some();
        std::mem::replace(&mut s.zone, z.clone()) != z
    })
}

/// 印を見せているか（Enter を印の物に使うか）。
pub fn marked() -> bool {
    with(|s| {
        let a = active(s);
        s.show && s.regions.get(a).and_then(|r| s.cur.get(&r.id)).is_some_and(|k| s.items.iter().any(|i| i.key == *k))
    })
}

/// マウスを押した: 押した欄がキーを受ける。押した物から動き始める。描き直しが要るなら true。
pub fn pressed(at: Point<Pixels>) -> bool {
    let changed = with(|s| {
        if s.synth {
            return false;
        }
        s.reading = None;
        s.mouse = true;
        s.at = s.regions.iter().rev().find(|r| r.b.contains(&at)).map(|r| (at, r.id.clone()));
        let was = (std::mem::take(&mut s.show), s.zone.clone());
        let Some(i) = s.regions.iter().rposition(|r| r.b.contains(&at)) else {
            if !s.regions.iter().any(|r| r.modal) {
                s.zone = None;
            }
            return was != (false, s.zone.clone());
        };
        let root = root_of(s, i);
        let hit = s.items.iter().rev().find(|x| x.region >= root && x.b.contains(&at) && x.mask.contains(&at)).map(|x| x.key);
        let id = s.regions[root].id.clone();
        if !s.regions[root].modal {
            // 動く物も送る物も無い欄は受けない（中央が受け続ける）
            let takes = s.items.iter().any(|x| root_of(s, x.region) == root) || s.regions[root].scrolls();
            s.zone = Some(id.clone()).filter(|z| z != CENTER && takes);
        }
        match hit {
            Some(k) => s.cur.insert(id, k),
            None => s.cur.remove(&id),
        };
        // 左右の欄は、押した所に印を出す（Enter・← → が、すぐその物に効く）。字を打つ欄と MAP（印でなく欠陥を選ぶ）は出さない
        // 窓の中では、押した物が動き始めになるだけ（選んだ事は、その物の色で見える）
        s.show = !s.regions[root].modal
            && s.zone.as_deref().is_some_and(|z| z != "map")
            && !hit.is_some_and(|k| s.items.iter().any(|i| i.key == k && i.spot.typed));
        was != (s.show, s.zone.clone())
    });
    arrive();
    changed
}

/// 欄に着いた: まだ印が無ければ、初めの物（選んでいる物・押した所のすぐ下）に印を置く。
fn arrive() {
    if zone().is_none() || modal_open() || !with(|s| s.show) {
        return;
    }
    if let Some(Look { root, items, cur: None, start: Some((i, _)), .. }) = look() {
        with(|s| s.cur.insert(root, items[i].0));
    }
}

// ------------------------------------------------------------ 動く

/// 向きの先の、いちばん近い物。上下は横の位置が重なる物を先に、無ければ同じ枠の中の次の段。
fn next_of(items: &[(u64, Bounds<Pixels>, usize)], from: usize, dir: Dir) -> Option<usize> {
    let (_, f, fr) = items[from];
    let v = |p: Pixels| f32::from(p);
    let score = |b: &Bounds<Pixels>| -> Option<(f32, f32)> {
        // along: 向きの先への隔たり・gap: 横へのずれ（重なっていれば 0）・off: 真ん中どうしのずれ
        let (c, k) = (b.center(), f.center());
        let (along, gap, off, ahead) = match dir {
            Dir::Down => (v(b.top() - f.bottom()), v((b.left() - f.right()).max(f.left() - b.right())), v(b.left() - f.left()), c.y > k.y),
            Dir::Up => (v(f.top() - b.bottom()), v((b.left() - f.right()).max(f.left() - b.right())), v(b.left() - f.left()), c.y < k.y),
            Dir::Right => (v(b.left() - f.right()), v((b.top() - f.bottom()).max(f.top() - b.bottom())), v(c.y - k.y), c.x > k.x),
            _ => (v(f.left() - b.right()), v((b.top() - f.bottom()).max(f.top() - b.bottom())), v(c.y - k.y), c.x < k.x),
        };
        (ahead && along > -4.0).then_some((along.max(0.0) + off.abs() * 0.05, gap.max(0.0)))
    };
    let all: Vec<(usize, f32, f32, bool)> = items
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != from)
        .filter_map(|(i, (_, b, r))| score(b).map(|(a, g)| (i, a, g, *r == fr)))
        .collect();
    let best = |it: &mut dyn Iterator<Item = &(usize, f32, f32, bool)>, cross: f32| {
        it.min_by(|x, y| (x.1 + x.2 * cross).total_cmp(&(y.1 + y.2 * cross))).map(|x| x.0)
    };
    // まっすぐ先（同じ枠 → ほかの枠）→ 同じ枠の、ずれた所
    best(&mut all.iter().filter(|x| x.2 <= 0.0 && x.3), 0.0)
        .or_else(|| best(&mut all.iter().filter(|x| x.2 <= 0.0 && dir.sideways()), 0.0))
        .or_else(|| best(&mut all.iter().filter(|x| x.3 && !dir.sideways()), 0.2))
        .or_else(|| best(&mut all.iter().filter(|x| dir.sideways() && x.1 < 60.0), 3.0))
}

/// いま受ける枠の中の物（鍵・場所・入っている枠）と、印の位置。
struct Look {
    root: SharedString,
    b: Bounds<Pixels>,
    items: Vec<(u64, Bounds<Pixels>, usize)>,
    cur: Option<usize>,
    /// 印が無いとき、初めに置く物（on の物は「そこから動く」）
    start: Option<(usize, bool)>,
    scroll: Option<ScrollHandle>,
}

fn look() -> Option<Look> {
    with(|s| {
        let a = active(s);
        let r = s.regions.get(a)?;
        let own: Vec<&Item> = s.items.iter().filter(|i| root_of(s, i.region) == a).collect();
        let items: Vec<_> = own.iter().map(|i| (i.key, i.b, i.region)).collect();
        let cur = s.cur.get(&r.id).and_then(|k| own.iter().position(|i| i.key == *k));
        // 押した所（この窓・欄の中で押したときだけ。窓を開いたボタンの位置は使わない）
        let at = s.at.as_ref().filter(|(_, id)| own.iter().any(|i| s.regions[i.region].id == *id));
        let near = |i: &Item| at.is_some_and(|(_, id)| s.regions[i.region].id == *id);
        let at = at.map(|a| a.0);
        // 初めの印: 選んでいる物（押した枠の中を先に） → 決めてある物 → 押した所のすぐ下 → 見えている初めの物
        let start = own
            .iter()
            .position(|i| i.spot.on && near(i))
            .or_else(|| own.iter().position(|i| i.spot.on))
            .map(|i| (i, true))
            .or_else(|| own.iter().position(|i| i.spot.first && i.seen()).map(|i| (i, false)))
            .or_else(|| {
                let below = |i: &&Item| at.is_none_or(|p| i.b.bottom() > p.y);
                let pick = |f: &dyn Fn(&&Item) -> bool| {
                    own.iter()
                        .enumerate()
                        .filter(|(_, i)| i.seen() && f(i))
                        // 左上から（見出しの右の小さな切り替えより、下の左にある中身を先に）
                        .min_by(|(_, x), (_, y)| corner(&x.b).total_cmp(&corner(&y.b)))
                        .map(|(i, _)| (i, false))
                };
                pick(&below).or_else(|| pick(&|_| true))
            });
        Some(Look { root: r.id.clone(), b: r.b, items, cur, start, scroll: r.scroll.clone() })
    })
}

/// 左上への近さ（上を重く見る）。
fn corner(b: &Bounds<Pixels>) -> f32 {
    f32::from(b.top()) + f32::from(b.left()) * 0.25
}

/// 印の付いた物の真ん中（小窓を添える所）。
pub fn marked_at() -> Option<Point<Pixels>> {
    look().and_then(|l| l.cur.map(|c| l.items[c].1.center()))
}

/// 印を見せている物の真ん中（図の棒・行の内訳を、マウスで指したときと同じに出す所）。
pub fn pointed() -> Option<Point<Pixels>> {
    marked().then(marked_at).flatten()
}

/// キーを押した（どのキーも、受ける物より先に知らせる）。
pub fn keyed() {
    with(|s| s.mouse = false);
}

/// 物 id に印を見せているか。
pub fn marked_on(id: impl Into<ElementId>) -> bool {
    let key = hash(&id.into());
    marked() && with(|s| s.regions.get(active(s)).and_then(|r| s.cur.get(&r.id)) == Some(&key))
}

/// 最後の操作はマウスか。
pub fn by_mouse() -> bool {
    with(|s| s.mouse)
}

fn spot_of(key: u64) -> Option<(Bounds<Pixels>, Bounds<Pixels>, Spot)> {
    with(|s| s.items.iter().rev().find(|i| i.key == key).map(|i| (i.b, i.mask, i.spot.clone())))
}

/// 自分でマウスの出来事を流す（人が押したとはみなさない）。終わったら、窓の外を指す
/// （止まったままのマウスの下の物が、吹き出しや指した色を出して印の行を隠さない。マウスを動かせば元どおり）。
fn send(w: &mut Window, cx: &mut App, evs: Vec<PlatformInput>) {
    let back = point(px(-1.), px(-1.));
    with(|s| s.synth = true);
    for e in evs {
        w.dispatch_event(e, cx);
    }
    w.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent { position: back, pressed_button: None, modifiers: Modifiers::default() }),
        cx,
    );
    with(|s| s.synth = false);
}

/// 押す（クリックと同じ道を通す）。
fn click(w: &mut Window, cx: &mut App, at: Point<Pixels>) {
    let (button, modifiers, click_count) = (MouseButton::Left, Modifiers::default(), 1);
    send(
        w,
        cx,
        vec![
            PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }),
            PlatformInput::MouseDown(MouseDownEvent { button, position: at, modifiers, click_count, first_mouse: false }),
            PlatformInput::MouseUp(MouseUpEvent { button, position: at, modifiers, click_count }),
        ],
    );
}

/// 送る（ホイールと同じ道を通し、描き直して新しい場所を届けさせる）。
fn wheel(w: &mut Window, cx: &mut App, at: Point<Pixels>, dx: f32, dy: f32) {
    let delta = ScrollDelta::Pixels(point(px(-dx), px(-dy)));
    send(
        w,
        cx,
        vec![PlatformInput::Scroll(ScrollEvent {
            position: at,
            delta,
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        })],
    );
    w.draw(cx).clear(cx);
}

/// 送るときに指す所: 同じ枠の中で見えている、b にいちばん近い物の上（枠の真ん中は、小窓では後ろの画面のことがある）。
fn grip(b: Bounds<Pixels>, reg: usize) -> Option<Point<Pixels>> {
    with(|s| {
        let c = b.center();
        let far = |p: Point<Pixels>| f32::from((p.x - c.x).abs()) + f32::from((p.y - c.y).abs());
        let seen = s.items.iter().filter(|i| i.region == reg && overlap(&i.mask, &i.b));
        seen.map(|i| i.b.intersect(&i.mask).center()).min_by(|p, q| far(*p).total_cmp(&far(*q)))
    })
}

/// 物が隠れていれば、見える所まで送る。
fn show_all(key: u64, view: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
    let Some((b, mask, sp)) = spot_of(key) else { return };
    // 見える枠（隠れきった物は、渡された枠が無ければ分からないので、欄の枠で測る）
    let m = if sp.within.is_some() || overlap(&mask, &b) { mask.intersect(&view) } else { view };
    let over = |lo: Pixels, hi: Pixels, a: Pixels, z: Pixels| {
        // 枠より大きい物は、頭をそろえる
        if lo < a || hi - lo > z - a {
            f32::from(lo - a)
        } else {
            f32::from(hi - z).max(0.0)
        }
    };
    let dy = over(b.top(), b.bottom(), m.top(), m.bottom());
    // 横は、枠より広い物（表の行）では動かさない
    let dx = if b.size.width > m.size.width { 0.0 } else { over(b.left(), b.right(), m.left(), m.right()) };
    if dy.abs() > 1.0 || dx.abs() > 1.0 {
        let reg = with(|s| s.items.iter().rev().find(|i| i.key == key).map(|i| i.region));
        if let Some(at) = reg.and_then(|r| grip(b, r)) {
            wheel(w, cx, at, dx, dy);
        }
    }
}

fn put(root: &SharedString, key: u64, view: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
    with(|s| {
        s.cur.insert(root.clone(), key);
        s.show = true;
    });
    show_all(key, view, w, cx);
    if let Some((b, mask, sp)) = spot_of(key) {
        match sp.run {
            Some(f) if sp.follow && !sp.on => f(w, cx),
            None if sp.follow && !sp.on => click(w, cx, b.intersect(&mask).center()),
            _ => {}
        }
    }
    w.refresh();
}

/// 送った後（was → now）に、送りの先で見えた物へ印を置く（下へなら上の物・End なら下の端）。選べる物が無い所なら、印を消して
/// 送る所だけ覚える（読むだけの表）。送っても動かなかった物（窓の左の頁の並びなど）は、送りの外の物なので選ばない。
fn land(was: &Look, now: Look, at: Point<Pixels>, mask: Bounds<Pixels>, dir: Dir, w: &mut Window, cx: &mut App) {
    let moved = |i: &&(u64, Bounds<Pixels>, usize)| was.items.iter().find(|o| o.0 == i.0).is_none_or(|o| o.1.top() != i.1.top());
    let side = if matches!(dir, Dir::Home | Dir::End) { -dir.sign() } else { dir.sign() } as f32;
    let seen = now.items.iter().filter(moved).filter(|i| mask.contains(&i.1.center()));
    let to = seen.min_by(|x, y| (f32::from(x.1.top()) * side).total_cmp(&(f32::from(y.1.top()) * side)));
    match to {
        Some(t) => put(&now.root, t.0, now.b, w, cx),
        None => {
            with(|s| {
                s.show = false;
                s.reading = Some((now.root, at, mask));
            });
            w.refresh();
        }
    }
}

/// 向きへ動く。動いた・送ったら true（何も無ければ false。呼ぶ側が次の受け手へ渡す）。
pub fn go(dir: Dir, w: &mut Window, cx: &mut App) -> bool {
    let Some(l) = look() else { return false };
    if l.items.is_empty() {
        return scroll_by(&l, dir, w);
    }
    // 印のある物が自分で受ける（木の開閉）
    if let (true, Some(c)) = (dir.sideways(), l.cur) {
        if let Some((_, _, Spot { side: Some(f), .. })) = spot_of(l.items[c].0) {
            return f(dir == Dir::Right, w, cx);
        }
    }
    // 読むだけの表を送っている間は、選べる物が見えるまで、↑ ↓ も送りに使う
    if let Some((_, at, mask)) = with(|s| s.reading.take()).filter(|r| r.0 == l.root && !dir.sideways()) {
        let page = f32::from(mask.size.height) * 0.9;
        let d = match dir {
            Dir::Home | Dir::End => 1e6,
            Dir::PageUp | Dir::PageDown => page,
            _ => page * 0.15,
        };
        wheel(w, cx, at, 0.0, d * dir.sign() as f32);
        if let Some(n) = look() {
            land(&l, n, at, mask, dir, w, cx);
        }
        return true;
    }
    let from = match (l.cur, l.start) {
        (Some(c), _) => c,
        (None, Some((i, true))) => i,
        (None, Some((i, false))) if !matches!(dir, Dir::Home | Dir::End) => {
            put(&l.root, l.items[i].0, l.b, w, cx);
            return true;
        }
        (None, Some((i, _))) => i,
        (None, None) => return false,
    };
    let (key, b, reg) = l.items[from];
    let mask = spot_of(key).map_or(l.b, |x| if overlap(&x.1, &x.0) { x.1.intersect(&l.b) } else { l.b });
    let Some(at) = grip(b, reg) else { return false };
    if let (true, Some((_, _, Spot { across: true, .. }))) = (dir.jumps(), spot_of(key)) {
        // 棒の並び: 右（下）へ動く量を x で比べ、行き先にいちばん近い棒へ
        let page = f32::from(mask.size.width) - f32::from(b.size.width);
        let to = f32::from(b.left()) + dir.sign() as f32 * if matches!(dir, Dir::Home | Dir::End) { 1e6 } else { page };
        let line = l.items.iter().filter(|i| i.2 == reg && i.1.top() == b.top() && i.1.bottom() == b.bottom());
        let off = |i: &(u64, Bounds<Pixels>, usize)| (f32::from(i.1.left()) - to).abs();
        if let Some(t) = line.min_by(|x, y| off(x).total_cmp(&off(y))) {
            put(&l.root, t.0, l.b, w, cx);
        }
        return true;
    }
    match dir {
        Dir::PageUp | Dir::PageDown | Dir::Home | Dir::End => {
            let page = f32::from(mask.size.height) - f32::from(b.size.height);
            let d = if matches!(dir, Dir::Home | Dir::End) { 1e6 } else { page.max(24.0) };
            wheel(w, cx, at, 0.0, d * dir.sign() as f32);
            let Some(n) = look() else { return false };
            // 同じ枠・同じ縦の並びの中で、送りきった先の端か、画面の上の同じ高さの物。
            // 幅のそろった並び（木・表の行）では、その並びの中だけ（上のボタンや札へは行かない）
            // （選んだ行だけ線が太い表では、場所が線の分ずれる）
            let same = |i: &&(u64, Bounds<Pixels>, usize)| {
                i.2 == reg && (i.1.left() - b.left()).abs() < px(4.) && (i.1.right() - b.right()).abs() < px(4.)
            };
            let rows = n.items.iter().filter(same).count() > 1;
            let line =
                n.items.iter().filter(|i| if rows { same(i) } else { i.2 == reg && i.1.left() < b.right() && b.left() < i.1.right() });
            let moved = n.items.iter().find(|i| i.0 == key).is_none_or(|i| i.1 != b);
            let end = matches!(dir, Dir::Home | Dir::End) || !moved;
            // 並びの端（End・送りきった）か、送った後に画面の上の同じ高さにある物。真下・真上に無ければ land へ
            let score = |i: &(u64, Bounds<Pixels>, usize)| {
                if end {
                    -f32::from(i.1.top()) * dir.sign() as f32
                } else {
                    f32::from((i.1.top() - b.top()).abs())
                }
            };
            let near = |x: &&(u64, Bounds<Pixels>, usize), y: &&(u64, Bounds<Pixels>, usize)| score(x).total_cmp(&score(y));
            let seen = |i: &&(u64, Bounds<Pixels>, usize)| overlap(&i.1, &mask);
            let to = line.filter(|i| end || seen(i)).min_by(near);
            match to {
                Some(t) => put(&n.root, t.0, n.b, w, cx),
                None => land(&l, n, at, mask, dir, w, cx),
            }
            true
        }
        _ => {
            if let Some(i) = next_of(&l.items, from, dir) {
                put(&l.root, l.items[i].0, l.b, w, cx);
                return true;
            }
            // 並びの続きが隠れている（見えている分しか描かない一覧）か、行より広い表: 送ってから探し直す
            let step = f32::from(b.size.height).max(24.0);
            let (dx, dy) = match dir {
                Dir::Left => (-120.0, 0.0),
                Dir::Right => (120.0, 0.0),
                _ => (0.0, step * dir.sign() as f32),
            };
            // 横は、物が枠からはみ出しているときだけ（縦にだけ送る並びは、横のホイールも縦の送りに使ってしまう）
            if !dir.sideways() || spills(&b, &mask) {
                wheel(w, cx, at, dx, dy);
            }
            let Some(n) = look() else { return false };
            if dir.sideways() {
                with(|s| s.show = true);
                w.refresh();
                return true;
            }
            let Some(c) = n.items.iter().position(|i| i.0 == key) else { return true };
            match next_of(&n.items, c, dir) {
                Some(i) => put(&n.root, n.items[i].0, n.b, w, cx),
                // 端: 印を見せて、見える所に留める
                None => put(&n.root, key, n.b, w, cx),
            }
            true
        }
    }
}

/// 行の無い欄: 中身を送る。
fn scroll_by(l: &Look, dir: Dir, w: &mut Window) -> bool {
    let Some(h) = &l.scroll else { return false };
    let o = h.offset();
    // 横だけに送る欄（傾向の図）は、どの矢印も横へ
    let across = f32::from(h.max_offset().y) <= 0.5;
    if dir.sideways() != across && dir.sideways() {
        return false;
    }
    let (max, page, y) = if across {
        (f32::from(h.max_offset().x), f32::from(h.bounds().size.width) * 0.9, -f32::from(o.x))
    } else {
        (f32::from(h.max_offset().y), f32::from(h.bounds().size.height) * 0.9, -f32::from(o.y))
    };
    let to = match dir {
        Dir::Up | Dir::Down | Dir::Left | Dir::Right => y + if across { 96.0 } else { 48.0 } * dir.sign() as f32,
        Dir::PageUp | Dir::PageDown => y + page * dir.sign() as f32,
        Dir::Home => 0.0,
        Dir::End => max,
    };
    if max <= 0.5 {
        return false;
    }
    let to = px(-to.clamp(0.0, max));
    h.set_offset(if across { point(to, o.y) } else { point(o.x, to) });
    w.refresh();
    true
}

/// 枠 root の印を、物 id へ移す（画面が自分で行き先を決めるとき）。
pub fn mark(root: impl Into<SharedString>, id: impl Into<ElementId>) {
    let key = hash(&id.into());
    with(|s| {
        s.cur.insert(root.into(), key);
        s.show = true;
    })
}

/// 枠 root で次に動き始める物を id にする（印は今のまま。打っている間は出さない）。
pub fn aim(root: impl Into<SharedString>, id: impl Into<ElementId>) {
    let key = hash(&id.into());
    with(|s| s.cur.insert(root.into(), key));
}

/// 打つ欄を、矢印で止まれる物にする（Enter で打ち始める）。
pub fn typed_spot<T: Focusable + 'static>(st: &gpui::Entity<T>) -> Spot {
    let to = st.clone();
    Spot::default().typed().run(move |w, cx| {
        let f = to.read(cx).focus_handle(cx);
        w.focus(&f, cx)
    })
}

/// 印の付いた物を押す（無ければ false）。
pub fn press(w: &mut Window, cx: &mut App) -> bool {
    if !marked() {
        return false;
    }
    let Some(k) = look().and_then(|l| l.cur.map(|c| l.items[c].0)) else { return false };
    let Some((b, mask, sp)) = spot_of(k) else { return false };
    match sp.run {
        Some(f) => f(w, cx),
        None => click(w, cx, b.intersect(&mask).center()),
    }
    w.refresh();
    true
}

/// Esc: いちばん上の小窓を閉じる・押した欄から中央へ戻す（どちらも無ければ false）。
pub fn escape(w: &mut Window, cx: &mut App) -> bool {
    let top = with(|s| s.regions.iter().rev().find(|r| r.modal).map(|r| r.close.clone()));
    match top {
        Some(Some(f)) => {
            f(w, cx);
            w.refresh();
            true
        }
        _ => false,
    }
}

/// キーを受けている欄の目印（見出しの上の青い線）。
pub fn zone_mark(id: &str) -> Option<gpui::Div> {
    with(|s| s.zone.as_deref() == Some(id)).then(|| div().absolute().top_0().left_0().right_0().h(px(3.)).bg(rgb(pal::ACC)))
}

/// 撮影の場面: 本物のキー・押す所を順に流した後（印・受けている欄・下の案内）。
pub fn scenes() -> Vec<crate::views::Scene> {
    use crate::model::{model, Mode};
    use crate::views::{views, Scene};
    /// 描き終えてから、（押す所）とキーを順に流す。
    fn play(w: &mut Window, cx: &mut App, at: Option<(f32, f32)>, keys: &'static [&'static str]) {
        set_zone(None);
        w.spawn(cx, async move |cx| {
            let ex = cx.background_executor().clone();
            let wait = |ms| ex.timer(std::time::Duration::from_millis(ms));
            wait(1200).await;
            if let Some((x, y)) = at {
                let e = MouseDownEvent { button: MouseButton::Left, position: point(px(x), px(y)), click_count: 1, ..Default::default() };
                let _ = cx.update(|w, cx| w.dispatch_event(PlatformInput::MouseDown(e), cx));
            }
            for k in keys {
                wait(150).await;
                let k = gpui::Keystroke::parse(k).expect("キーの名前");
                let _ = cx.update(|w, cx| w.dispatch_keystroke(k, cx));
            }
        })
        .detach();
    }
    vec![
        // 画像の一覧で ↓ → Shift+↓ → Shift+→ と続けて選んだ所
        Scene { name: "keys-grid", run: |w, cx| play(w, cx, None, &["down", "shift-down", "shift-right"]), settle_ms: 2200 },
        // ロットの木を押し、↓ で下のロットへ動いた所
        Scene { name: "keys-tree", run: |w, cx| play(w, cx, Some((60., 262.)), &["down"]), settle_ms: 2200 },
        // 品質異常の一覧で、3 行目まで動いた所
        Scene {
            name: "keys-table",
            run: |w, cx| {
                model(cx).update(cx, |m, cx| m.set_mode(Mode::Quality, cx));
                play(w, cx, None, &["down", "down", "down"])
            },
            settle_ms: 2600,
        },
        // データ項目の窓で、左の並びを 2 つ下がり、右の項目へ移った所
        Scene {
            name: "keys-window",
            run: |w, cx| {
                views(cx).data_items.clone().update(cx, |d, cx| {
                    d.open = true;
                    cx.notify();
                });
                play(w, cx, None, &["down", "down", "right", "down"])
            },
            settle_ms: 2600,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn at(k: u64, x: f32, y: f32, w: f32, r: usize) -> (u64, Bounds<Pixels>, usize) {
        (k, Bounds { origin: point(px(x), px(y)), size: size(px(w), px(20.)) }, r)
    }

    /// 並び（左の頁）と中身（右のボタン）: 上下は同じ並び・左右は隣の枠へ。
    #[test]
    fn moves_to_the_nearest_ahead() {
        let it =
            [at(1, 0., 0., 100., 1), at(2, 0., 30., 100., 1), at(3, 200., 10., 60., 2), at(4, 300., 10., 60., 2), at(5, 200., 80., 60., 2)];
        let go = |from: usize, d| next_of(&it, from, d).map(|i| it[i].0);
        assert_eq!(go(0, Dir::Down), Some(2));
        assert_eq!(go(1, Dir::Up), Some(1));
        assert_eq!(go(1, Dir::Down), None, "左の並びの端から、右の中身へは跳ばない");
        assert_eq!(go(0, Dir::Right), Some(3));
        assert_eq!(go(2, Dir::Right), Some(4));
        assert_eq!(go(3, Dir::Down), Some(5), "真下に無ければ、同じ枠の次の段");
        assert_eq!(go(2, Dir::Left), Some(1));
        assert_eq!(go(3, Dir::Right), None);
    }

    /// 升目は、真下・真上へ動く。
    #[test]
    fn keeps_the_column_in_a_grid() {
        let it: Vec<_> = (0..9).map(|i| at(i, (i % 3) as f32 * 50., (i / 3) as f32 * 24., 46., 0)).collect();
        for c in 0..3 {
            assert_eq!(next_of(&it, c, Dir::Down), Some(c + 3));
            assert_eq!(next_of(&it, c + 6, Dir::Up), Some(c + 3));
        }
        assert_eq!(next_of(&it, 4, Dir::Left), Some(3));
        assert_eq!(next_of(&it, 4, Dir::Right), Some(5));
    }
}
