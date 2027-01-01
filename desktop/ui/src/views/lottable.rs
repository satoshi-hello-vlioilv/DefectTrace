//! ロット表（窓「ロット表」。版 4.14 の lotlist-view.js と lotscope/ の表示列を移した物）。
//!
//! 木の節（設備・年・月・日）の下のロットを表で出し、ロット単位で取れる値を列にして、全件を書き出す。
//! - 列は裏の目録（/api/lotcols: フォルダ名・確かめ・1〜3 件の .dat の項目・条件の XML・分類別の欠陥数）。列の名前は項目の名前
//!   （同じ名前が 2 つあれば置き場を添える）。式では [品名] のように書ける
//! - 列の出し入れ・並び・表示名・幅・揃え・値の整え方・計算で作る列・読み替え・保存した設定・書き出しは表示列（columns.rs・panel.rs・
//!   fxwin.rs）が受け持つ。この部品は表を描き、表示列に「いまの表」を渡すだけ
//! - 値は出している列（と式が使う列）だけを、40 ロットずつ読む（/api/lotrows）。読み込みの進みは画像の読み込みと同じ帯の形で出す
//! - 書き出し（CSV・Excel）は、いまの検索・並びの全件を、表示列の見え方（表示名・値の整え方・読み替え・計算列）のまま出す
//! - 表の体は見えている行だけを描く（uniform_list。数千ロットでも、値が届くたびの描き直しと送りが軽い）。横は自分で送り、
//!   先頭の列（ロット）を左に固定する（版 4.14 の「左に固定する列」の既定 1 列）

pub mod arrange;
pub mod builder;
pub mod columns;
mod draw;
mod flow;
pub mod formula;
mod fxwin;
mod group;
mod look;
mod machines;
mod panel;
pub mod posview;
pub mod quality;
pub mod rules;
mod scenes;
pub mod trend;
mod vfilter;
pub mod work;
pub mod xlsx;

use crate::api::{api, q};
use crate::model::{fmt_n, fmt_sec, model, Lot, Mode, ModelEvent};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::views::tree::{dir_label, Scope};
use crate::widgets::{btn, btn_primary, check_label, count_badge, seg, seg_btn, tip, DragEnd, Face, Ruler};
use columns::{Cell, Look, Overflow, Row, Store, Table, GRIP_SETTLE_MS, LINE_H, TINTS, WRAP_MAX, W_MAX, W_MIN};
use dt_core::quality::history::Key;
use gpui::prelude::*;
use gpui::{
    actions, anchored, canvas, deferred, div, point, px, rgb, rgba, uniform_list, AnyElement, App, Bounds, ClickEvent, Context, Div,
    Entity, FocusHandle, FontWeight, Hsla, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent,
    SharedString, Size, Stateful, Subscription, UniformListScrollHandle, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollbarHandle;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use draw::overlay;
pub use scenes::{grip_probe, open_scope, open_table, progressed, scenes, Progressed};

actions!(lot_table, [CloseOverlay]);

/// 表示列の設定の名前（ロット表は表が 1 つ。品質異常は表ごと `quality:<表>`）。
const TARGET: &str = "defecttrace:lots";

/// 覚えの名前（版 4.14 の localStorage の名前に当たる）。出どころごとに別に持つ（2 つの窓が互いの覚えを上書きしない）。
#[derive(Clone, Copy)]
pub(crate) struct Keys {
    pub layouts: &'static str,
    pub rules: &'static str,
    pub presets: &'static str,
    /// 見たことのある列（新しく出た列は隠して足す。数百の XML の項目を一度に並べない）
    pub known: &'static str,
}
const LOT_KEYS: Keys = Keys { layouts: "lotlist.layout", rules: "lotlist.rules", presets: "lotlist.colPresets", known: "lotlist.known" };
const QUALITY_KEYS: Keys =
    Keys { layouts: "quality.layout", rules: "quality.rules", presets: "quality.colPresets", known: "quality.known" };
const BATCH: usize = 40;
const CONC: usize = 3;
/// 表の見せ方（列と文字）の覚えの名前（この PC。ロット表と品質異常で同じ）。
pub const LOOK_KEY: &str = "tableLook";
/// 見出しの色（版 4.14 の .ll-grid thead th）。
const TH_BG: u32 = pal::META;
const TH_HOVER: u32 = 0x4a5a6c;
const TH_CALC: u32 = 0x5b6b86;
const SORTED: u32 = 0xffd27a;
const ODD: u32 = 0xfafcfd;
/// 設備の履歴の列
const COL_CHAIN: &str = "通った設備";
const COL_AT: &str = "選んだ設備の作業開始";

/// 目録の 1 列（/api/lotcols）。
#[derive(Clone, Debug, Default)]
pub struct ColSpec {
    pub id: String,
    pub label: String,
    pub group: String,
    pub file: String,
    pub key: String,
}

#[derive(Clone, Debug)]
struct LotRef {
    name: String,
    path: String,
}

/// 読み込みの進み（帯）。
#[derive(Clone, Debug)]
struct Progress {
    phase: String,
    n: usize,
    total: usize,
    eta: Option<f32>,
}

/// 描くための「いま」（設定・検索・並べ替え・値が変わったときだけ作り直す）。
struct ViewCache {
    key: (u64, u64, String, String, i8, Look, String),
    /// 行の字の段の数（折り返すときは、いちばん多い行に合わせる。ほかは 1）
    lines: usize,
    table: Rc<Table>,
    cols: Vec<String>,
    rows: Vec<Arc<Row>>,
    widths: Vec<f32>,
    aligns: Vec<(String, String)>,
    /// 並び・まとめ: 描く物（見出し行と行。まとめていなければ空）・見える物（畳んだ中を除く）・段の列
    ents: Vec<arrange::Ent>,
    shown: Vec<usize>,
    lv: Vec<String>,
}

/// 見出しの右クリックのメニュー。
struct HeadMenu {
    col: String,
    at: Point<Pixels>,
}

/// 取っ手で幅を動かしている途中（列・押した所・押したときの幅）。
struct Resize {
    col: String,
    x0: f32,
    w0: f32,
}

/// 尋ねる窓（確かめ・名前を打つ・保存していない変更）。
pub(crate) struct Ask {
    title: String,
    lines: Vec<String>,
    input: Option<Entity<InputState>>,
    /// (言葉・押した後の一言・することの名前・主のボタンか)
    buttons: Vec<(String, String, Act, bool)>,
}

/// 尋ねる窓のボタンを押したときにすること。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    Back,
    DeleteCols(Vec<String>),
    DelPreset(String),
    SavePreset,
    ExportAll,
    ExportOne,
    PanelSave,
    PanelDiscard,
    FxApply,
    FxDiscard,
    RuleDelete(String),
    NewRule(String),
    /// 表示列の窓の「＋ 列を作る」: 名前を聞いて、選んでいる列のすぐ後ろに足す（None: 最後）
    NewCol(Option<String>),
    /// 品質異常: 固定の条件も外す（None: 全部）・外さない・見方を保存（既定の名前）・登録した条件か見方を削除（id・見方か）
    QDropLocked(Option<usize>),
    QKeepLocked(Option<usize>),
    QSaveView(String),
    QDelete(String, bool),
}

/// 一覧の行を描くのに要る物（行・見出し行で同じ）。
#[derive(Clone, Copy)]
struct Grid<'a> {
    t: &'a Table,
    cols: &'a [String],
    widths: &'a [f32],
    aligns: &'a [(String, String)],
    tints: &'a [Option<u32>],
    sx: f32,
}

/// 列のドラッグ（見出し・表示列の窓の一覧）。
#[derive(Clone)]
struct DragCol {
    cols: Vec<String>,
    label: String,
    from_panel: bool,
}

struct DragLabel(SharedString);
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(u(8.))
            .py(u(3.))
            .rounded(u(4.))
            .bg(rgb(pal::HEAD))
            .text_color(rgb(pal::PANE))
            .text_size(u(fs::SM))
            .opacity(0.9)
            .child(self.0.clone())
    }
}

/// 横の送り（自分で持つ。先頭の列を固定するため。部品集の横のつまみ〈Scrollbar〉にもこの値を渡す）。見える幅は縦の一覧の枠。
#[derive(Clone)]
struct HScroll {
    st: Rc<RefCell<(f32, f32)>>,
    list: UniformListScrollHandle,
}

impl HScroll {
    fn x(&self) -> f32 {
        self.st.borrow().0
    }
    fn max(&self) -> f32 {
        (self.st.borrow().1 - f32::from(self.viewport_bounds().size.width)).max(0.)
    }
    fn set_x(&self, x: f32) {
        let m = self.max();
        self.st.borrow_mut().0 = x.clamp(0., m);
    }
    fn set_content(&self, w: f32) {
        self.st.borrow_mut().1 = w;
        let x = self.x();
        self.set_x(x);
    }
}

impl ScrollbarHandle for HScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.list.0.borrow().base_handle.bounds()
    }
    fn offset(&self) -> Point<Pixels> {
        point(px(-self.x()), px(0.))
    }
    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_x(-f32::from(offset.x));
    }
    fn content_size(&self) -> Size<Pixels> {
        let b = self.viewport_bounds();
        Size { width: px(self.st.borrow().1.max(f32::from(b.size.width))), height: b.size.height }
    }
}

/// ロット表の見方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LookAs {
    #[default]
    Table,
    /// 欠陥の傾向（棒）
    Trend,
    /// 幅位置の推移（升目の濃さ）
    Pos,
    /// 設備の履歴（工程 × ロット）
    Flow,
}

/// ロット表（窓「ロット表」）
pub struct LotTable {
    /// 見方（表・欠陥の傾向・幅位置の推移）と、図の部品（品質異常には無い）
    pub(crate) look_as: LookAs,
    pub(crate) trend: Option<Entity<trend::TrendView>>,
    pub(crate) pos: Option<Entity<posview::PosView>>,
    /// 設備の履歴（作業実績から。どの見方でも同じ絞り込み・並び。品質異常・作業実績の一覧には無い）
    pub(crate) work: Option<Entity<work::Work>>,
    /// 設備を選ぶ部品の様子
    mach: machines::MState,
    /// ロット（道）→ ロットNo（履歴の突き合わせに使う）
    lot_nos: HashMap<String, Key>,
    /// 表に無いロットNo を読み始めた範囲（gen）
    nos_gen: u64,
    /// 履歴で絞っているとき: 残すロット（道 → 並べる時刻）
    walk: Option<HashMap<String, String>>,
    /// 残すロットと並びの印（図が読み直すかを決める）・範囲で実績のあるロットの数・設備ごとの通った数
    walk_sig: String,
    /// 列の値を作った履歴の版（work::Work::ver）
    work_ver: u64,
    walk_n: (usize, HashMap<String, usize>),
    /// 並びの元にしている設備（いちばん後に選んだ設備）
    key_eq: Option<String>,
    /// その設備で作業した順に並べている（検査の順なら false）
    by_work: bool,
    flow_scroll: UniformListScrollHandle,
    flow_x: gpui::ScrollHandle,
    focus: FocusHandle,
    scope: Option<Scope>,
    lots: Vec<LotRef>,
    /// 元のデータの列（目録の表示名）と、その出どころ
    cols: Vec<String>,
    by_name: HashMap<String, ColSpec>,
    lot_col: String,
    /// 列と同じ項目の表示項目（単位の倍率 scale・日時の形 fmt）
    unit: HashMap<String, Value>,
    pick: Vec<String>,
    /// ロット → 行（値は届いた列だけ）
    cache: HashMap<String, Arc<Row>>,
    data_ver: u64,
    sort: (String, i8),
    q: String,
    gen: u64,
    busy: u64,
    queue: VecDeque<Vec<String>>,
    workers: usize,
    need: usize,
    got: usize,
    t0: Instant,
    drawn_at: Instant,
    progress: Option<Progress>,
    error: Option<String>,
    count: Option<usize>,
    st: Store,
    view: Option<ViewCache>,
    search: Entity<InputState>,
    inputs: HashMap<String, (Entity<InputState>, Subscription)>,
    list: UniformListScrollHandle,
    hs: HScroll,
    resize: Option<Resize>,
    /// 表の見せ方（列と文字。描くたびに覚えから読む）
    look: Look,
    /// 「表の見せ方」のボタンの場所と、開いている小窓
    look_at: Rc<std::cell::Cell<Bounds<Pixels>>>,
    look_pop: Option<look::LookPop>,
    look_open: bool,
    /// 並び・まとめ（表ごと。描くたびに覚えから読む）と、畳んだまとまり
    arr: arrange::Arrange,
    shut: HashSet<String>,
    /// 小窓の「まとめる列を足す」の一覧を出している
    lv_pick: bool,
    /// 表の枠の場所（見える行の数を出す）
    grid_at: Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// 見出しの左上（画面の上の位置。列の取っ手の場所を外から確かめる `grip_probe` が使う）
    head_at: Rc<std::cell::Cell<Point<Pixels>>>,
    menu: Option<HeadMenu>,
    /// 「フィルタの件数 ▾」を開いている
    fcols_open: bool,
    ask: Option<Ask>,
    panel: Option<panel::Panel>,
    fx: Option<fxwin::FxWin>,
    ruler: Ruler,
    /// 表示列の設定の名前（いまの表）と覚えの名前
    tgt: String,
    keys: Keys,
    /// 品質異常（出どころが品質データのとき。絞り込み・頁・並べ替えは中身の SQL。quality.rs）
    qs: Option<Box<quality::QState>>,
    _subs: Vec<Subscription>,
}

impl LotTable {
    /// ロット表（左の木で選んだ範囲のロット）。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(window, cx, None)
    }

    /// 品質異常・作業実績（データ元の一覧。表示列・計算列・読み替え・書き出しはロット表と同じ部品）。
    pub fn new_data(role: quality::Role, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let qs = quality::QState::load(role, cx);
        Self::build(window, cx, Some(Box::new(qs)))
    }

    /// 見ているデータの道（設備か表。ロット表では空）。
    pub fn data_crumbs(&self) -> Vec<String> {
        self.qs.as_ref().map(|q| q.crumbs()).unwrap_or_default()
    }

    fn build(window: &mut Window, cx: &mut Context<Self>, qs: Option<Box<quality::QState>>) -> Self {
        cx.bind_keys([KeyBinding::new("escape", CloseOverlay, Some("LotTableOverlay"))]);
        let keys = if qs.is_some() { QUALITY_KEYS } else { LOT_KEYS };
        let ph = if qs.is_some() { "一覧を検索（どの列の字でも。* ? が使えます）" } else { "一覧を検索" };
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let mut subs = vec![cx.subscribe_in(&search, window, |this, s, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let v = s.read(cx).value().trim().to_string();
                if this.qs.is_some() {
                    this.q_search(v, cx);
                } else {
                    this.q = v.to_lowercase();
                }
                cx.notify();
            } else if matches!(ev, InputEvent::PressEnter { .. }) && this.qs.is_some() {
                this.q_search_now(cx);
            }
        })];
        // ロット表の窓に替えたのに範囲が無ければ、開いているロットの日を範囲にする（版 4.14 の listScope と同じ既定）
        subs.push(cx.subscribe(&model(cx), |this, m, ev: &ModelEvent, cx| {
            if this.qs.is_some() {
                if *ev == ModelEvent::ViewChanged && this.qs.as_ref().is_some_and(|q| q.mode() == m.read(cx).mode) {
                    this.q_activate(cx);
                }
                return;
            }
            if *ev == ModelEvent::ViewChanged && m.read(cx).mode == Mode::Table && this.scope.is_none() {
                if let Some(s) = m.read(cx).lot.as_ref().map(scope_of_lot) {
                    this.set_scope(Some(s), cx);
                }
            }
        }));
        // 変換表が替わった: 読み替え・足す列・読む列が替わる。品質異常・作業実績は、並べ替えと絞り込みも引き直す
        let mut conv_ver = dt_core::conversions::current().ver;
        subs.push(cx.observe(&crate::convs::convs(cx), move |this, _, cx| {
            let ver = dt_core::conversions::current().ver;
            if std::mem::replace(&mut conv_ver, ver) != ver {
                this.st.touch();
                match this.qs.as_ref().map(|q| q.started()) {
                    None => this.rerender(cx),
                    Some(true) => this.q_reset(cx),
                    Some(false) => {}
                }
                cx.notify();
            }
        }));
        let work = qs.is_none().then(|| cx.new(|_| work::Work::default()));
        if let Some(w) = &work {
            subs.push(cx.observe(w, |this, w, cx| {
                // 索引作りの進みだけなら、表は作り直さない
                if this.work_ver != w.read(cx).ver {
                    this.work_changed(cx);
                } else {
                    cx.notify();
                }
            }));
        }
        let saved = pref(cx, keys.layouts).unwrap_or_default();
        let list = UniformListScrollHandle::new();
        let rules = pref(cx, keys.rules).unwrap_or_default();
        let tgt = qs.as_ref().map(|q| q.target()).unwrap_or_else(|| TARGET.to_string());
        LotTable {
            look_as: LookAs::Table,
            trend: work.clone().map(|w| cx.new(|cx| trend::TrendView::new(w, cx))),
            pos: work.clone().map(|w| cx.new(|cx| posview::PosView::new(w, cx))),
            work,
            mach: Default::default(),
            lot_nos: HashMap::new(),
            nos_gen: 0,
            walk: None,
            walk_sig: String::new(),
            work_ver: 0,
            walk_n: Default::default(),
            key_eq: None,
            by_work: false,
            flow_scroll: UniformListScrollHandle::new(),
            flow_x: gpui::ScrollHandle::new(),
            focus: cx.focus_handle(),
            scope: None,
            lots: vec![],
            cols: vec![],
            by_name: HashMap::new(),
            lot_col: String::new(),
            unit: HashMap::new(),
            pick: vec![],
            cache: HashMap::new(),
            data_ver: 0,
            sort: (String::new(), 1),
            q: String::new(),
            gen: 0,
            busy: 0,
            queue: VecDeque::new(),
            workers: 0,
            need: 0,
            got: 0,
            t0: Instant::now(),
            drawn_at: Instant::now(),
            progress: None,
            error: None,
            count: None,
            st: Store::new(saved, rules),
            view: None,
            search,
            inputs: HashMap::new(),
            hs: HScroll { st: Rc::new(RefCell::new((0., 0.))), list: list.clone() },
            list,
            resize: None,
            look: Look::default(),
            look_at: Rc::default(),
            look_pop: None,
            look_open: false,
            arr: arrange::Arrange::default(),
            shut: HashSet::new(),
            lv_pick: false,
            grid_at: Rc::default(),
            head_at: Rc::default(),
            menu: None,
            fcols_open: false,
            ask: None,
            panel: None,
            fx: None,
            ruler: Ruler::default(),
            tgt,
            keys,
            qs,
            _subs: subs,
        }
    }

    /// 表を下へ送った量（px。測る道具が読む）
    pub fn sent(&self) -> f32 {
        -f32::from(self.list.0.borrow().base_handle.offset().y)
    }

    /// 見方の切り替え・タブの横に出す数（範囲のロットの数。集め終えるまでは None）。
    pub fn tab_count(&self) -> Option<usize> {
        if let Some(q) = &self.qs {
            return q.count;
        }
        self.count
    }

    // ---------------------------------------------------------------- 範囲（木の節）

    /// ロット表の範囲を替える（木で節を押したとき・ロット表の窓に替えたとき、木が呼ぶ）。
    /// scope: { path, eq, crumbs（設備から選んだ節まで。押すと範囲を広げられる）}
    pub fn set_scope(&mut self, scope: Option<Scope>, cx: &mut Context<Self>) {
        let Some(scope) = scope else { return };
        if self.scope.as_ref().is_some_and(|s| s.path == scope.path) && !self.lots.is_empty() {
            self.scope = Some(scope);
            cx.notify();
            return;
        }
        self.scope = Some(scope.clone());
        self.gen += 1;
        let gen = self.gen;
        self.lots.clear();
        self.view = None;
        self.sort = (String::new(), 1);
        self.error = None;
        self.count = None;
        self.queue.clear();
        self.progress = Some(Progress { phase: "ロットを集めています".into(), n: 0, total: 0, eta: None });
        cx.notify();
        let t = api(cx).get(cx, "/api/lots", q(&[("path", &scope.path), ("turn", &gen.to_string())]));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if gen != me.gen {
                    return;
                }
                match r {
                    Err(e) => {
                        me.progress = None;
                        me.error = Some(e);
                    }
                    Ok(v) => {
                        me.lots = v["lots"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .map(|l| LotRef {
                                        name: l["name"].as_str().unwrap_or("").into(),
                                        path: l["path"].as_str().unwrap_or("").into(),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        me.count = Some(me.lots.len());
                        me.load_columns(gen, cx);
                        if let Some(w) = me.work.clone().filter(|_| !me.lots.is_empty()) {
                            // 表が先: 設備の並びと手元の履歴だけを聞き、共有の実績は表の値がそろってから
                            w.update(cx, |w, cx| {
                                w.hold(true, cx);
                                w.start(cx);
                            });
                            // 設備で絞っているときは、履歴が無いと残すロットが決まらない
                            if w.read(cx).picked() {
                                me.load_nos(gen, cx);
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---------------------------------------------------------------- 列

    fn load_columns(&mut self, gen: u64, cx: &mut Context<Self>) {
        if self.lots.is_empty() {
            self.progress = None;
            return;
        }
        // 見本: 新しい・真ん中・古いロット（ロットごとに条件の XML の項目が違っても、だいたい拾える）
        let n = self.lots.len() as i64;
        let mut pick: Vec<String> = vec![];
        for i in [0, 1, n / 2, n - 2, n - 1] {
            if i >= 0 && i < n {
                let p = self.lots[i as usize].path.clone();
                if !pick.contains(&p) {
                    pick.push(p);
                }
            }
        }
        let t = api(cx).send(cx, "POST", "/api/lotcols", json!({ "paths": pick }));
        let pins_have = model(cx).read(cx).pins.clone();
        let tp = if pins_have.is_empty() { Some(api(cx).get(cx, "/api/pins", String::new())) } else { None };
        cx.spawn(async move |this, cx| {
            let cat = t.await.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let pins = match tp {
                Some(t) => t.await.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default(),
                None => pins_have,
            };
            let _ = this.update(cx, |me, cx| {
                if gen != me.gen {
                    return;
                }
                me.take_columns(&cat, &pins, pick, cx);
                let light: Vec<String> = me.cols.iter().filter(|k| !me.heavy(k) && me.by_name[*k].file != "@work").cloned().collect();
                me.read_sample(gen, light, false, cx);
            });
        })
        .detach();
    }

    fn take_columns(&mut self, cat: &[Value], pins: &[Value], pick: Vec<String>, cx: &mut Context<Self>) {
        // 列と同じ項目（ファイル・鍵）の表示項目があれば、その単位の倍率（scale）・日時の形（fmt）で値を作る
        // （サマリの「検査長(m)」は mm の値 × 0.001。表と画面で同じ項目は同じ値にする）。表示先は 一覧 → サマリ → ロット情報 の順に採る
        let rank = |p: &Value| match p["place"].as_str() {
            Some("list") => 0,
            Some("summary") => 1,
            Some("lot") => 2,
            _ => 9,
        };
        let mut lot_pins: Vec<&Value> = pins.iter().filter(|p| p["scope"] == "lot").collect();
        lot_pins.sort_by_key(|p| rank(p));
        self.unit.clear();
        for p in &lot_pins {
            let id = format!("{}|{}", p["file"].as_str().unwrap_or(""), p["key"].as_str().unwrap_or(""));
            self.unit.entry(id).or_insert_with(|| (*p).clone());
        }
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let specs: Vec<ColSpec> = cat
            .iter()
            .map(|c| ColSpec { id: s(c, "id"), label: s(c, "label"), group: s(c, "group"), file: s(c, "file"), key: s(c, "key") })
            .collect();
        let mut count: HashMap<String, usize> = HashMap::new();
        for c in &specs {
            *count.entry(c.label.clone()).or_default() += 1;
        }
        self.by_name.clear();
        self.cols = specs
            .into_iter()
            .map(|c| {
                let name = if count[&c.label] > 1 { format!("{}（{}）", c.label, c.group) } else { c.label.clone() };
                self.by_name.insert(name.clone(), c);
                name
            })
            .collect();
        self.lot_col = self.cols.iter().find(|c| self.by_name[*c].id == "@lot|lot").or(self.cols.first()).cloned().unwrap_or_default();
        self.seed_layout(pins, cx);
        self.pick = pick;
        self.view = None;
        self.work_changed(cx);
    }

    // ---------------------------------------------------------------- 設備の履歴（work.rs。作業実績と突き合わせる）

    /// 突き合わせの鍵の項目の、目録での列の名前（work::key_cols の順。目録に無い物は抜ける）
    fn key_names(&self, cx: &App) -> Vec<String> {
        let id = |c: &Value| format!("{}|{}", c["file"].as_str().unwrap_or(""), c["key"].as_str().unwrap_or(""));
        let name = |id: String| self.cols.iter().find(|c| self.by_name[*c].id == id).cloned();
        work::key_cols(cx).iter().filter_map(|c| name(id(c))).collect()
    }

    /// 表の値を読むついでに、鍵の項目も読む列（同じファイルにあるので、共有を読む回数は増えない）。実績のデータ元が無ければ足さない
    fn with_keys(&self, mut cols: Vec<String>, cx: &App) -> Vec<String> {
        if self.work.as_ref().is_some_and(|w| w.read(cx).any != Some(false)) {
            let more: Vec<String> = self.key_names(cx).into_iter().filter(|k| !cols.contains(k)).collect();
            cols.extend(more);
        }
        cols
    }

    /// 表に読んだ突き合わせの鍵で、履歴を聞く（paths: 値が届いたロット。同じロットを 2 度読まない）
    fn tell_nos(&mut self, paths: &[String], cx: &mut Context<Self>) {
        let Some(w) = self.work.clone() else { return };
        let cols = self.key_names(cx);
        if cols.len() < work::key_cols(cx).len() {
            return;
        }
        let found = |p: &String| {
            let r = self.cache.get(p)?;
            let vals = cols.iter().map(|c| r.vals.get(c).map(String::as_str)).collect::<Option<Vec<_>>>()?;
            Some((p.clone(), work::key_of(vals)))
        };
        let nos: Vec<(String, Key)> = paths.iter().filter_map(found).filter(|(p, key)| self.lot_nos.get(p) != Some(key)).collect();
        self.lot_nos.extend(nos.clone());
        w.update(cx, |w, cx| w.ask(nos, cx));
    }

    /// まだ読んでいない突き合わせの鍵を読んで、履歴を聞く（実績のデータ元が無ければ読まない）
    fn load_nos(&mut self, gen: u64, cx: &mut Context<Self>) {
        let Some(w) = self.work.clone() else { return };
        self.tell_nos(&self.lots.iter().map(|l| l.path.clone()).collect::<Vec<_>>(), cx);
        if w.read(cx).any == Some(false) || self.nos_gen == gen {
            return;
        }
        self.nos_gen = gen;
        let known: Vec<(String, Key)> =
            self.lots.iter().filter_map(|l| Some((l.path.clone(), self.lot_nos.get(&l.path)?.clone()))).collect();
        w.update(cx, |w, cx| w.ask(known, cx));
        let paths: Vec<String> = self.lots.iter().filter(|l| !self.lot_nos.contains_key(&l.path)).map(|l| l.path.clone()).collect();
        let a = api(cx);
        let cols = work::key_cols(cx);
        cx.spawn(async move |this, cx| {
            for part in paths.chunks(BATCH) {
                let body = json!({"paths": part, "turn": gen, "cols": cols});
                let v = cx.update(|cx| a.send(cx, "POST", "/api/lotrows", body)).await.unwrap_or_default();
                let key = |p: &String| work::key_of(v[p.as_str()].as_array().into_iter().flatten().map(|x| x.as_str().unwrap_or("")));
                let nos: Vec<(String, Key)> = part.iter().map(|p| (p.clone(), key(p))).collect();
                let go = this.update(cx, |me, cx| {
                    if me.gen != gen {
                        return false;
                    }
                    me.lot_nos.extend(nos.clone());
                    w.update(cx, |w, cx| w.ask(nos, cx));
                    true
                });
                if !go.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// 表の値がそろった: 共有の実績を裏で確かめてもらう
    fn work_go(&mut self, cx: &mut Context<Self>) {
        if let Some(w) = self.work.clone() {
            w.update(cx, |w, cx| w.hold(false, cx));
        }
    }

    /// 履歴の列の値を行に入れる: 出している列は全部のロット・隠している列は見本のロットだけ（表示列の窓の「見え方」）→ 変わったか
    fn work_cells(&mut self, cx: &App) -> bool {
        let Some(w) = self.work.clone() else { return false };
        let w = w.read(cx);
        let shown = self.shown_sources(true);
        let all: Vec<String> = self.cols.iter().filter(|c| self.by_name[*c].file == "@work").cloned().collect();
        if all.is_empty() {
            return false;
        }
        let mut changed = false;
        for l in &self.lots {
            let cols = if self.pick.contains(&l.path) { &all } else { &shown };
            for name in cols {
                let v = match self.by_name[name].key.as_str() {
                    "at" => w.key_op(&l.path).map(|o| dt_core::quality::history::stamp(o.start)).unwrap_or_default(),
                    "chain" => w.ops(&l.path).iter().map(|o| o.eq.as_str()).collect::<Vec<_>>().join(" › "),
                    k => w.eq_in(&l.path, k[1..].parse().unwrap_or(usize::MAX)),
                };
                let name_row =
                    || Arc::new(Row { path: l.path.clone(), vals: [(self.lot_col.clone(), l.name.clone())].into(), ..Default::default() });
                let r = self.cache.entry(l.path.clone()).or_insert_with(name_row);
                // 変わった値だけ（行は表も持っているので、書くと行ごと写すことになる）
                if r.vals.get(name) != Some(&v) {
                    Arc::make_mut(r).vals.insert(name.clone(), v);
                    changed = true;
                }
            }
        }
        changed
    }

    /// 履歴（か絞り込み・並び）が変わった: 残すロットと、履歴の列の値を作り直す（表は、出している物が変わったときだけ作り直す）
    fn work_changed(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.work.clone() else { return };
        let w = w.read(cx);
        self.work_ver = w.ver;
        self.key_eq = w.on.last().cloned();
        self.by_work = w.picked() && w.by_work;
        let walk = w.picked().then(|| {
            let keep = self.lots.iter().filter(|l| w.passes(&l.path));
            keep.map(|l| (l.path.clone(), w.time_name(&l.path, &l.name))).collect()
        });
        let mut changed = walk != self.walk;
        self.walk = walk;
        self.walk_n =
            (self.lots.iter().filter(|l| !w.ops(&l.path).is_empty()).count(), w.counts(self.lots.iter().map(|l| l.path.as_str())));
        self.walk_sig = match &self.walk {
            Some(_) => self.walked().iter().map(|l| l.path.as_str()).collect::<Vec<_>>().join("\n"),
            None => String::new(),
        };
        if !self.cols.is_empty() && !w.groups.is_empty() {
            // 列: 工程ごとの設備・通った設備の全部・選んだ設備の作業開始
            let specs: Vec<(String, String)> = [(COL_AT.to_string(), "at".to_string()), (COL_CHAIN.to_string(), "chain".to_string())]
                .into_iter()
                .chain(w.groups.iter().enumerate().map(|(i, g)| (format!("{}の設備", g.0), format!("g{i}"))))
                .collect();
            let new: Vec<String> = specs.iter().map(|s| s.0.clone()).filter(|n| !self.by_name.contains_key(n)).collect();
            changed |= !new.is_empty();
            for (name, key) in &specs {
                if new.contains(name) {
                    self.cols.push(name.clone());
                }
                let spec = ColSpec {
                    id: format!("@work|{key}"),
                    label: name.clone(),
                    group: "設備の履歴".into(),
                    file: "@work".into(),
                    key: key.clone(),
                };
                self.by_name.insert(name.clone(), spec);
            }
            // 作業開始の列は、設備を選んでいる間だけ出す（ほかの履歴の列は、表示列で出すまで隠しておく）
            let on = w.picked();
            let known: HashSet<String> = pref::<Vec<String>>(cx, self.keys.known).unwrap_or_default().into_iter().collect();
            let fresh: Vec<String> = new.into_iter().filter(|c| c != COL_AT && !known.contains(c)).collect();
            if !fresh.is_empty() {
                self.st.patch(&self.tgt, &["hidden"], |l| l.hidden.extend(fresh.clone()));
                set_pref(cx, self.keys.known, known.into_iter().chain(fresh).collect::<Vec<_>>());
            }
            if self.shown_cols().iter().any(|c| c == COL_AT) != on {
                self.show_front(COL_AT, on);
            }
            self.persist(cx);
            changed |= self.work_cells(cx);
        }
        if changed {
            self.data_ver += 1;
            self.view = None;
        }
        cx.notify();
    }

    /// データ元の登録が変わった: 一覧・設備の並び・履歴を読み直す
    pub fn sources_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(w) = &self.work {
            w.update(cx, |w, cx| w.restart(cx));
            self.nos_gen = 0;
            if self.busy == 0 {
                self.load_nos(self.gen, cx);
            }
        } else if self.qs.as_ref().is_some_and(|q| q.started()) {
            self.q_load_nodes(cx);
            self.q_reset(cx);
        }
    }

    /// 撮影: 傾向と同じ作り物の 150 ロット（作業実績の見本に、鋳造から検査までの流れがある）を範囲にする
    fn pretend(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.lots.first().and_then(|l| self.cache.get(&l.path)).cloned() else { return };
        let no = trend::lot_no_col(cx);
        let id = format!("{}|{}", no["file"].as_str().unwrap_or(""), no["key"].as_str().unwrap_or(""));
        let no_col = self.cols.iter().find(|c| self.by_name[*c].id == id).cloned();
        let at = |k: &str| self.cols.iter().find(|c| self.by_name[*c].id == k).cloned();
        let (date, time) = (at("@lot|date"), at("@lot|time"));
        self.lots.clear();
        for i in (0..150u64).rev() {
            let t = dt_core::quality::sample::inspected(i);
            let name = t.format("%Y_%m_%d_%H_%M_%S").to_string();
            let (path, key) = (format!("/x/{name}"), dt_core::quality::sample::key(i));
            let mut r = Row { path: path.clone(), ..(*base).clone() };
            let vals = [
                (Some(&self.lot_col), name.clone()),
                (no_col.as_ref(), key.no.clone()),
                (date.as_ref(), t.format("%Y/%m/%d").to_string()),
                (time.as_ref(), t.format("%H:%M:%S").to_string()),
            ];
            r.vals.extend(vals.into_iter().filter_map(|(k, v)| Some((k?.clone(), v))));
            self.cache.insert(path.clone(), Arc::new(r));
            self.lot_nos.insert(path.clone(), key);
            self.lots.push(LotRef { name, path });
        }
        self.count = Some(self.lots.len());
        let nos: Vec<(String, Key)> = self.lots.iter().map(|l| (l.path.clone(), self.lot_nos[&l.path].clone())).collect();
        if let Some(w) = self.work.clone() {
            w.update(cx, |w, cx| w.ask(nos, cx));
        }
        self.data_ver += 1;
        self.view = None;
        self.work_changed(cx);
    }

    /// 履歴の絞り込み・並びを当てたロット（新しい順）
    fn walked(&self) -> Vec<LotRef> {
        let Some(k) = &self.walk else { return self.lots.clone() };
        let mut v: Vec<LotRef> = self.lots.iter().filter(|l| k.contains_key(&l.path)).cloned().collect();
        v.sort_by(|a, b| k[&b.path].cmp(&k[&a.path]));
        v
    }

    /// 欠陥の記録（DETECT_INFO・数 MB）を読む列。
    fn heavy(&self, k: &str) -> bool {
        self.by_name.get(k).is_some_and(|c| matches!(c.file.as_str(), "@class" | "@filter") || c.id == "@check|defects")
    }

    /// 1 つの列の問い合わせ（{file, key} と、同じ項目の表示項目の scale・fmt）。
    fn spec(&self, k: &str) -> Value {
        let c = &self.by_name[k];
        let mut out = json!({ "file": c.file, "key": c.key });
        if let Some(p) = self.unit.get(&c.id) {
            if !p["scale"].is_null() {
                out["scale"] = p["scale"].clone();
            }
            if p["fmt"].as_str().is_some_and(|f| !f.is_empty()) {
                out["fmt"] = p["fmt"].clone();
            }
        }
        out
    }

    /// 初めての表: ロット・作業日時・木の一覧に出している項目・確かめを出し、ほかは隠す。前から使っている表: 新しく出た列だけ隠して足す。
    fn seed_layout(&mut self, pins: &[Value], cx: &mut Context<Self>) {
        let by_id: HashMap<&str, &String> = self.cols.iter().map(|c| (self.by_name[c].id.as_str(), c)).collect();
        let pid = |p: &Value| format!("{}|{}", p["file"].as_str().unwrap_or(""), p["key"].as_str().unwrap_or(""));
        let mut want: Vec<String> = vec!["@lot|lot".into(), "@lot|date".into(), "@lot|time".into()];
        want.extend(pins.iter().filter(|p| p["place"] == "list" || p["place"] == "summary").map(pid));
        want.extend(["@check|overload", "@check|detect_max", "@check|time_warn"].map(String::from));
        // 「欠陥数（分類の合計）」（@check|defects）と分類別の列は、ロットごとに DETECT_INFO（数 MB）を読むので、初めは出さない
        let mut defaults: Vec<String> = vec![];
        for id in &want {
            if let Some(c) = by_id.get(id.as_str()) {
                if !defaults.contains(c) {
                    defaults.push((*c).clone());
                }
            }
        }
        let known: HashSet<String> = pref::<Vec<String>>(cx, self.keys.known).unwrap_or_default().into_iter().collect();
        let mut l = self.st.layout_of(&self.tgt);
        let fresh = known.is_empty() && l.order.is_empty();
        let added: Vec<String> = self.cols.iter().filter(|c| !known.contains(*c)).cloned().collect();
        // 表示名: 表示項目に付けた名前（サマリ・一覧の札と同じ言葉）を、まだ表示名を付けていない列に当てる。列の鍵（項目の名前）は変えない
        let pin_name: HashMap<String, String> = pins
            .iter()
            .filter(|p| p["scope"] == "lot" && p["label"].as_str().is_some_and(|s| !s.is_empty()))
            .map(|p| (pid(p), p["label"].as_str().unwrap_or("").to_string()))
            .collect();
        for c in &self.cols {
            if let Some(n) = pin_name.get(&self.by_name[c].id) {
                if n != c && !l.names.contains_key(c) {
                    l.names.insert(c.clone(), n.clone());
                }
            }
        }
        if fresh {
            l.order = defaults.iter().cloned().chain(self.cols.iter().filter(|c| !defaults.contains(c)).cloned()).collect();
            l.hidden = self.cols.iter().filter(|c| !defaults.contains(c)).cloned().collect();
        } else if !added.is_empty() {
            for c in added {
                if !l.hidden.contains(&c) {
                    l.hidden.push(c);
                }
            }
        }
        self.st.replace(&self.tgt, &l);
        self.persist(cx);
        let mut all: Vec<String> = known.into_iter().collect();
        all.sort();
        for c in &self.cols {
            if !all.contains(c) {
                all.push(c.clone());
            }
        }
        set_pref(cx, self.keys.known, all);
    }

    /// いまの表（設定と元の列）。
    fn table(&mut self) -> Table {
        Table::new(self.st.get(&self.tgt), self.cols.clone(), Arc::new(self.st.rules.clone()))
    }

    fn shown_cols(&mut self) -> Vec<String> {
        let t = self.table();
        t.visible(&t.all_columns(), &self.lot_col)
    }

    /// 読む列: 出している元の列と、出している計算列の式が使う列。
    fn needed_cols(&mut self) -> Vec<String> {
        self.shown_sources(false)
    }

    /// 出している列（と、その計算の元）のうち、設備の履歴の列（work。元のファイルではなく実績から入る）か、ほかの列
    fn shown_sources(&mut self, work: bool) -> Vec<String> {
        let t = self.table();
        let mut out: Vec<String> = vec![];
        for c in t.visible(&t.all_columns(), &self.lot_col) {
            if let Some(s) = self.by_name.get(&c) {
                if !out.contains(&c) && (s.file == "@work") == work {
                    out.push(c);
                }
                continue;
            }
            for s in t.sources_of(&c).unwrap_or_else(|| self.cols.clone()) {
                if self.by_name.get(&s).is_some_and(|x| (x.file == "@work") == work) && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    }

    /// 保存した設定・ルールが変わっていれば覚えに書く。
    fn persist(&mut self, cx: &mut Context<Self>) {
        if self.st.saved_changed {
            self.st.saved_changed = false;
            set_pref(cx, self.keys.layouts, &self.st.saved);
        }
    }

    // ---------------------------------------------------------------- 値（足りない列だけ・40 ロットずつ）

    fn ask_rows(&self, paths: &[String], cols: &[String], extra: Value, cx: &mut Context<Self>) -> gpui::Task<crate::api::Res<Value>> {
        let mut body = json!({ "paths": paths, "turn": self.gen, "cols": cols.iter().map(|k| self.spec(k)).collect::<Vec<_>>() });
        if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
            b.extend(e.clone());
        }
        api(cx).send(cx, "POST", "/api/lotrows", body)
    }

    /// 届いた値を行に入れる（only_hit: 覚えにあった値だけ。null は「無い」）。
    fn take(&mut self, paths: &[String], d: &Value, miss: &[String], only_hit: bool) {
        for p in paths {
            let v = &d[p.as_str()];
            if only_hit && !v.is_array() {
                continue;
            }
            let name = p.rsplit(['/', '\\']).next().unwrap_or("").to_string();
            let lot_col = self.lot_col.clone();
            let row = self.cache.entry(p.clone()).or_insert_with(|| {
                let mut r = Row { path: p.clone(), ..Default::default() };
                if !lot_col.is_empty() {
                    r.vals.insert(lot_col, name);
                }
                Arc::new(r)
            });
            let r = Arc::make_mut(row);
            for (j, k) in miss.iter().enumerate() {
                let x = v.get(j);
                if only_hit && x.is_none_or(Value::is_null) {
                    continue;
                }
                let s = match x {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(o) => o.to_string(),
                };
                r.vals.insert(k.clone(), s);
            }
            if let Some(e) = v["error"].as_str() {
                r.error = Some(e.into());
            }
        }
        self.data_ver += 1;
    }

    /// 見本のロットの値（表示列の窓の「見え方（実データ 1 件）」に、隠している列の値も出す）。then_fill: 読んだ後に表を埋める。
    fn read_sample(&mut self, gen: u64, cols: Vec<String>, open_panel: bool, cx: &mut Context<Self>) {
        let pick: Vec<String> = self
            .pick
            .iter()
            .filter(|p| cols.iter().any(|k| !self.cache.get(*p).is_some_and(|r| r.vals.contains_key(k))))
            .cloned()
            .collect();
        if pick.is_empty() || cols.is_empty() {
            self.after_sample(gen, open_panel, cx);
            return;
        }
        let t = self.ask_rows(&pick, &cols, json!({}), cx);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if gen != me.gen {
                    return;
                }
                if let Ok(d) = r {
                    me.take(&pick, &d, &cols, false);
                    me.tell_nos(&pick, cx);
                }
                me.after_sample(gen, open_panel, cx);
            });
        })
        .detach();
    }

    fn after_sample(&mut self, gen: u64, open_panel: bool, cx: &mut Context<Self>) {
        if open_panel {
            self.open_panel(cx);
        } else {
            self.fill(gen, false, cx);
        }
        cx.notify();
    }

    /// 値を集める: まず覚え（裏の lotvalues.json）にある分を 1 度に並べ、覚えに無いロットだけを読む（CONC 本を同時に）。
    fn fill(&mut self, gen: u64, refresh: bool, cx: &mut Context<Self>) {
        // 読む役は範囲ごと（gen）に 1 つ。前の範囲の読みは gen が変わった所で止まるので、待たずに今の範囲の読みを始める
        if self.busy == gen || self.lots.is_empty() || self.qs.is_some() {
            return;
        }
        let cols = self.needed_cols();
        let todo = self.lacking(&cols);
        if todo.is_empty() {
            self.progress = None;
            self.filled(gen, cx);
            cx.notify();
            return;
        }
        self.busy = gen;
        if refresh {
            self.read_all(gen, todo, cols, true, cx);
            return;
        }
        // 1. 初めの 1 画面分をそろえる（覚えている分 → 無い分は読む）。残りは、覚えている分を 1 度に並べる
        //    （変わっていないかをロットごとに確かめるので、数千ロットを確かめ終わるまで待たせない）
        self.progress = Some(Progress { phase: "覚えている値を並べています".into(), n: 0, total: 0, eta: None });
        let read = self.with_keys(cols.clone(), cx);
        cx.spawn(async move |this, cx| {
            let (top, rest) = todo.split_at(todo.len().min(BATCH));
            for (part, cached) in [(top, true), (top, false), (rest, true)] {
                let ask = this.update(cx, |me, cx| {
                    // 読む間に範囲が替わったら、もう聞かない
                    let lack = gen == me.gen && part.iter().any(|p| me.lacks(p, &cols));
                    lack.then(|| me.ask_rows(part, &read, json!({ "cached": cached }), cx))
                });
                let Ok(t) = ask else { return };
                let Some(t) = t else { continue };
                let r = t.await;
                let go = this.update(cx, |me, cx| {
                    if gen != me.gen {
                        return false;
                    }
                    if let Ok(d) = r {
                        me.take(part, &d, &read, cached);
                        me.tell_nos(part, cx);
                    }
                    cx.notify();
                    true
                });
                if !go.unwrap_or(false) {
                    return;
                }
            }
            let _ = this.update(cx, |me, cx| {
                if gen != me.gen {
                    return;
                }
                let todo = me.lacking(&cols);
                me.read_all(gen, todo, cols, false, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 範囲のロットのうち、cols の値がまだそろっていない物
    fn lacking(&self, cols: &[String]) -> Vec<String> {
        self.lots.iter().map(|l| &l.path).filter(|p| self.lacks(p, cols)).cloned().collect()
    }

    fn lacks(&self, path: &str, cols: &[String]) -> bool {
        self.cache.get(path).is_none_or(|r| cols.iter().any(|k| !r.vals.contains_key(k)))
    }

    /// 2. 覚えに無いロットを読む（BATCH ロットずつ・CONC 本を同時に）。
    fn read_all(&mut self, gen: u64, todo: Vec<String>, cols: Vec<String>, refresh: bool, cx: &mut Context<Self>) {
        self.need = todo.len();
        self.got = 0;
        self.t0 = Instant::now();
        self.queue = todo.chunks(BATCH).map(<[String]>::to_vec).collect();
        if self.queue.is_empty() {
            self.finish_fill(gen, cx);
            return;
        }
        self.progress = Some(Progress { phase: "ロットの値を読んでいます".into(), n: 0, total: self.need, eta: None });
        self.workers = CONC.min(self.queue.len());
        for _ in 0..self.workers {
            self.worker(gen, cols.clone(), refresh, cx);
        }
    }

    fn worker(&mut self, gen: u64, cols: Vec<String>, refresh: bool, cx: &mut Context<Self>) {
        let Some(part) = self.queue.pop_front() else {
            self.workers = self.workers.saturating_sub(1);
            if self.workers == 0 {
                self.finish_fill(gen, cx);
            }
            return;
        };
        let miss: Vec<String> =
            cols.iter().filter(|k| part.iter().any(|p| !self.cache.get(p).is_some_and(|r| r.vals.contains_key(*k)))).cloned().collect();
        let miss = self.with_keys(miss, cx);
        let t = self.ask_rows(&part, &miss, if refresh { json!({ "refresh": true }) } else { json!({}) }, cx);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if gen != me.gen {
                    return;
                }
                me.take(&part, &r.unwrap_or(Value::Null), &miss, false);
                me.tell_nos(&part, cx);
                me.got += part.len();
                let el = me.t0.elapsed().as_secs_f32().max(0.001);
                let rate = me.got as f32 / el;
                me.progress = Some(Progress {
                    phase: "ロットの値を読んでいます".into(),
                    n: me.got,
                    total: me.need,
                    eta: (rate > 0.).then(|| (me.need - me.got) as f32 / rate),
                });
                // 読む間は 0.5 秒に 1 度だけ描き直す
                if me.drawn_at.elapsed().as_millis() > 500 {
                    me.drawn_at = Instant::now();
                    cx.notify();
                }
                me.worker(gen, cols, refresh, cx);
            });
        })
        .detach();
    }

    fn finish_fill(&mut self, gen: u64, cx: &mut Context<Self>) {
        if self.busy == gen {
            self.busy = 0;
        }
        self.progress = None;
        cx.notify();
        // 読む間に列が増えた
        let cols = self.needed_cols();
        if !self.lacking(&cols).is_empty() {
            self.fill(gen, false, cx);
            return;
        }
        self.filled(gen, cx);
    }

    /// 表の値がそろった: 残りの突き合わせの鍵を読み、履歴を聞く。共有の実績を裏で確かめるのも、ここから
    fn filled(&mut self, gen: u64, cx: &mut Context<Self>) {
        self.work_go(cx);
        if self.nos_gen != gen {
            self.load_nos(gen, cx);
        }
    }

    /// 表示列を変えた後（出す列が増えたら、その値を読む）。
    fn rerender(&mut self, cx: &mut Context<Self>) {
        self.view = None;
        self.persist(cx);
        if self.qs.is_some() {
            self.q_after_layout(cx);
            cx.notify();
            return;
        }
        if self.work_cells(cx) {
            self.data_ver += 1;
        }
        let gen = self.gen;
        self.fill(gen, false, cx);
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.qs.is_some() {
            self.q_refresh(cx);
            return;
        }
        if self.lots.is_empty() || self.busy != 0 {
            return;
        }
        // 履歴の列の値は、ロットの読み直しでは入らないので残す
        let own: HashSet<&String> = self.cols.iter().filter(|c| self.by_name[*c].file == "@work" || **c == self.lot_col).collect();
        for l in &self.lots {
            if let Some(r) = self.cache.get_mut(&l.path) {
                let r = Arc::make_mut(r);
                r.vals.retain(|k, _| own.contains(k));
                r.error = None;
            }
        }
        self.data_ver += 1;
        let gen = self.gen;
        self.fill(gen, true, cx);
        if let Some(t) = &self.trend {
            t.update(cx, |t, _| t.stale());
        }
        if let Some(t) = &self.pos {
            t.update(cx, |t, _| t.stale());
        }
        if let Some(w) = &self.work {
            w.update(cx, |w, cx| w.reread(cx));
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- 行・並べ替え・検索

    fn rows_all(&self) -> Vec<Arc<Row>> {
        if let Some(q) = &self.qs {
            return q.rows.clone();
        }
        self.lots
            .iter()
            .map(|l| {
                self.cache.get(&l.path).cloned().unwrap_or_else(|| {
                    let mut r = Row { path: l.path.clone(), ..Default::default() };
                    if !self.lot_col.is_empty() {
                        r.vals.insert(self.lot_col.clone(), l.name.clone());
                    }
                    Arc::new(r)
                })
            })
            .collect()
    }

    fn view_rows(&self, t: &Table, cols: &[String]) -> Vec<Arc<Row>> {
        let mut rows = self.rows_all();
        if let Some(k) = &self.walk {
            rows.retain(|r| k.contains_key(&r.path));
            rows.sort_by(|a, b| k[&b.path].cmp(&k[&a.path]));
        }
        // 品質異常は検索・並べ替えを中身の SQL でしてある（頁の行をそのまま）
        if self.qs.is_some() {
            return rows;
        }
        if !self.q.is_empty() {
            rows.retain(|r| cols.iter().any(|c| t.cell(c, r).text.to_lowercase().contains(&self.q)));
        }
        let (sc, dir) = (&self.sort.0, self.sort.1);
        if !sc.is_empty() && cols.contains(sc) {
            let mut ks: Vec<(SortVal, Arc<Row>)> = rows.into_iter().map(|r| (sort_val(t, sc, &r), r)).collect();
            ks.sort_by(|(x, _), (y, _)| sort_cmp(x, y, dir < 0));
            rows = ks.into_iter().map(|(_, r)| r).collect();
        }
        rows
    }

    /// 字の幅（px）。同じ字は覚えておく。
    fn measure(&mut self, s: &str, head: bool, window: &mut Window) -> f32 {
        let (face, size) = if head { (Face::Bold, 12.5) } else { (Face::Ui, 13.) };
        self.ruler.width(s, face, size, window)
    }

    /// 描くための「いま」を作る（変わったときだけ）。
    fn ensure_view(&mut self, window: &mut Window) {
        let look = self.look;
        let key = (self.st.ver(), self.data_ver, self.q.clone(), self.sort.0.clone(), self.sort.1, look, self.arrange_sig());
        if self.view.as_ref().is_some_and(|v| v.key == key) {
            return;
        }
        let t = self.table();
        let cols = t.visible(&t.all_columns(), &self.lot_col);
        let rows = self.view_rows(&t, &cols);
        // 並び・まとめ: 段の値が同じ行を隣り合わせ、見出し行・面の一覧を作る
        let (rows, ents, lv) = self.group_rows(&t, rows);
        let shown = arrange::shown(&ents, &self.shut);
        let mut texts: HashMap<(String, bool), f32> = HashMap::new();
        let mut widths = vec![];
        for c in &cols {
            let w = match t.l.width(c) {
                Some(w) => w,
                None => {
                    // 幅の見積もりは字の幅を測る（窓の字の仕組み）。先に字を集めてから測る
                    let mut need: Vec<(String, bool)> = rows.iter().take(40).map(|r| (t.cell(c, r).text, false)).collect();
                    need.push((t.label(c).to_string(), true));
                    for (s, h) in need {
                        let shown = if h { self.th_text(&t, c) } else { s.clone() };
                        let w = self.measure(&shown, h, window);
                        texts.insert((s, h), w);
                    }
                    // 見出しの印（並べ替え・絞り込み）は列名の幅を取らない（LotScope と同じ +10）。並べ替えている列だけは、印が字に触れない幅に
                    let marked = if self.qs.is_some() { self.q_sort_mark(c).is_some() } else { self.by_work && c == COL_AT };
                    let extra = if marked { 24. } else { 10. };
                    let w = t.estimate(c, &rows, look.pad, extra, &|s, h| texts.get(&(s.to_string(), h)).copied().unwrap_or(0.));
                    // 品質異常: 行が絞られても列を狭めない（日付などが途中で切れない・目の置き場が動かない）
                    match self.qs.as_mut() {
                        Some(q) => {
                            let m = q.auto_w.entry(format!("{}\u{1}{c}", look.pad)).or_insert(0.);
                            *m = m.max(w);
                            *m
                        }
                        None => w,
                    }
                }
            };
            widths.push(w);
        }
        // まとめているとき: 先頭の列は字下げと見出しの札のぶん、面にする段の列は件数のぶん広げる（幅を決めていない列だけ）
        self.fit_group_widths(&t, &cols, &mut widths, &rows, &ents, &lv, window);
        let aligns = cols
            .iter()
            .map(|c| {
                let (d, h) = t.align_of(c);
                (d.to_string(), h.to_string())
            })
            .collect();
        // 折り返す: 先頭の行から、いちばん多く折れる行の段の数（WRAP_MAX まで）に行の高さを合わせる
        let mut lines = 1;
        if look.overflow == Overflow::Wrap {
            for r in rows.iter().take(200) {
                for (c, w) in cols.iter().zip(&widths) {
                    let txt = t.cell(c, r).text;
                    if txt.is_empty() {
                        continue;
                    }
                    let tw = self.measure(&txt, false, window);
                    let room = (w - look.pad * 2.).max(1.);
                    lines = lines.max(((tw / room).ceil() as usize).min(WRAP_MAX));
                }
                if lines >= WRAP_MAX {
                    break;
                }
            }
        }
        self.view = Some(ViewCache { key, lines, table: Rc::new(t), cols, rows, widths, aligns, ents, shown, lv });
    }

    /// 列 c の値の読み替えへの入口の言葉（変換表が当たっていれば開く・式の無い元の列なら作る。どちらでも無ければ出さない）。
    fn conv_word(&self, t: &Table, c: &str) -> Option<String> {
        match t.conv_of(c) {
            Some(d) => Some(format!("⇄ 変換表「{}」を開く…", d.table)),
            None if c == self.lot_col || t.is_computed(c) || t.l.has_formula(c) => None,
            None => Some("値を変換表で読み替える…".into()),
        }
    }
    /// 列 c の値の読み替えを開く（設定の「変換表」）。
    fn open_conv(&mut self, c: &str, cx: &mut Context<Self>) {
        let (column, name) = match self.table().conv_of(c) {
            Some(d) => (None, Some(d.table.clone())),
            None => (Some(c.to_string()), None),
        };
        cx.defer(move |cx| super::settings::open_convs(column.as_deref(), name.as_deref(), cx));
    }

    /// 変換表の頁の実例: 開いているロットの行にある、読む項目の値の組と件数・列の名前（読み終えた列の分だけ）。
    pub fn conv_samples(&self, inputs: &[Vec<String>]) -> (HashMap<Vec<String>, u64>, Vec<String>) {
        let at: Vec<Option<&String>> = inputs.iter().map(|c| dt_core::conversions::match_column(c, &self.cols)).collect();
        let mut out: HashMap<Vec<String>, u64> = HashMap::new();
        if matches!(at.first(), Some(Some(_))) {
            for r in self.lots.iter().filter_map(|l| self.cache.get(&l.path)) {
                let v = |c: &Option<&String>| c.and_then(|c| r.vals.get(c)).cloned();
                if at.first().is_some_and(|c| v(c).is_some()) {
                    *out.entry(at.iter().map(|c| v(c).unwrap_or_default()).collect()).or_default() += 1;
                }
            }
        }
        (out, self.cols.clone())
    }

    // ---------------------------------------------------------------- 書き出し（全件・表示列の見え方のまま）

    fn export(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.qs.is_some() {
            // 品質異常: 当たる全件を中身から集めてから書く（画面に読んである頁だけでなく）
            self.q_export(kind, window, cx);
            return;
        }
        if self.busy != 0 {
            model(cx).update(cx, |m, cx| m.set_status("値を読み終えてから書き出します。帯の進みが済むまでお待ちください", true, cx));
            return;
        }
        self.ensure_view(window);
        let Some(v) = &self.view else { return };
        let rows = v.rows.clone();
        let crumbs: Vec<String> = self.scope.as_ref().map(|s| s.crumbs.iter().map(|c| c.1.clone()).collect()).unwrap_or_default();
        let sort = self.sort_text(&v.table.clone());
        let cond = vec![
            vec!["範囲".into(), crumbs.join(" › ")],
            vec![
                "通った設備".into(),
                self.work.as_ref().map(|w| w.read(cx).label()).filter(|l| !l.is_empty()).unwrap_or_else(|| "（なし）".into()),
            ],
            vec!["検索".into(), if self.q.is_empty() { "（なし）".into() } else { self.q.clone() }],
            vec!["並び".into(), sort],
        ];
        self.write_export(kind, "ロット表", &crumbs.join("_"), rows, cond, window, cx);
    }

    /// 並びの言葉（書き出しの条件のシート）。
    fn sort_text(&self, t: &Table) -> String {
        if self.qs.is_some() {
            self.q_sort_text(t)
        } else if self.sort.0.is_empty() && self.by_work {
            format!("（{}の新しい順）", self.head_text(COL_AT, COL_AT))
        } else if self.sort.0.is_empty() {
            "（新しいロットから）".into()
        } else {
            format!("{} {}", t.label(&self.sort.0), if self.sort.1 == 1 { "小さい順" } else { "大きい順" })
        }
    }

    /// 書き出す（行を表示列の見え方のまま。CSV か Excel。Excel には「出力の条件」のシートも）。
    /// title … シートとファイルの名前の頭。tag … ファイル名に入れる範囲・表。cond … 条件のシートの行（行の数と日時は足す）
    #[allow(clippy::too_many_arguments)]
    fn write_export(
        &mut self,
        kind: &str,
        title: &str,
        tag: &str,
        rows: Vec<Arc<Row>>,
        mut cond: Vec<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if rows.is_empty() {
            model(cx).update(cx, |m, cx| m.set_status("書き出す行がありません（検索・条件を確かめてください）", true, cx));
            return;
        }
        let t = self.table();
        let cols = t.visible(&t.all_columns(), &self.lot_col);
        let head: Vec<String> = cols.iter().map(|c| t.label(c).to_string()).collect();
        let lot_raw = self.qs.is_none();
        let body: Vec<Vec<String>> = rows
            .iter()
            .map(|r| {
                cols.iter()
                    .map(|c| if lot_raw && *c == self.lot_col { r.vals.get(c).cloned().unwrap_or_default() } else { t.cell(c, r).text })
                    .collect()
            })
            .collect();
        let now = chrono::Local::now();
        let clean: String = tag.chars().filter(|c| !"\\/:*?\"<>|".contains(*c) && !c.is_whitespace()).collect();
        let stem = format!("{title}_{clean}_{}", now.format("%Y%m%d-%H%M"));
        let mut out = vec![head];
        let n = body.len();
        out.extend(body);
        if kind == "csv" {
            crate::save::save_file(&format!("{stem}.csv"), dt_core::text::csv(&out), window, cx);
            return;
        }
        cond.push(vec!["出力した行".into(), format!("{} 行", fmt_n(n as u64))]);
        cond.push(vec!["出力した日時".into(), now.format("%Y/%m/%d %H:%M").to_string()]);
        let bytes = xlsx::build(&[
            xlsx::Sheet { name: title.into(), rows: out, header: true },
            xlsx::Sheet { name: "出力の条件".into(), rows: cond, header: false },
        ]);
        crate::save::save_file(&format!("{stem}.xlsx"), bytes, window, cx);
    }

    // ---------------------------------------------------------------- 入力欄（必要になったときに作る。打った字は on_input へ）

    /// 鍵 key の入力欄（無ければ作って init を入れる）。打つと on_input(key, 字) が呼ばれる。
    fn input(&mut self, key: &str, init: &str, placeholder: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some((e, _)) = self.inputs.get(key) {
            return e.clone();
        }
        let (init, ph) = (init.to_string(), placeholder.to_string());
        let e = cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(init));
        let k = key.to_string();
        let sub = cx.subscribe_in(&e, window, move |this, s, ev: &InputEvent, window, cx| {
            let v = s.read(cx).value().to_string();
            match ev {
                InputEvent::Change => this.on_input(&k, &v, false, window, cx),
                InputEvent::PressEnter { .. } => {
                    this.on_input(&k, &v, true, window, cx);
                    if let Some(q) = k.strip_prefix("q:") {
                        this.q_enter(q, cx);
                    }
                }
                InputEvent::Blur => this.on_input(&k, &v, true, window, cx),
                _ => {}
            }
        });
        self.inputs.insert(key.to_string(), (e.clone(), sub));
        e
    }

    /// 鍵の頭（prefix）で始まる入力欄を捨てる（窓を閉じた・行が変わった）。
    fn drop_inputs(&mut self, prefix: &str) {
        self.inputs.retain(|k, _| !k.starts_with(prefix));
    }

    /// 入力欄の字が変わった（done: Enter・欄を離れた＝確定）。
    fn on_input(&mut self, key: &str, v: &str, done: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(k) = key.strip_prefix("lc:") {
            self.panel_input(k, v, done, window, cx);
        } else if let Some(k) = key.strip_prefix("fx:") {
            self.fx_input(k, v, done, window, cx);
        } else if let Some(k) = key.strip_prefix("q:") {
            self.q_input(k, v, done, cx);
        } else if key == "mc:find" && self.mach.find != v {
            self.mach.find = v.into();
            cx.notify();
        }
    }

    // ---------------------------------------------------------------- 見出しの操作

    fn click_head(&mut self, c: &str, shift: bool, cx: &mut Context<Self>) {
        // 品質異常は並べ替えのキーを 4 つまで（Shift で足す。中身の SQL で並べる）
        if self.qs.is_some() {
            self.q_click_sort(c, shift, cx);
            return;
        }
        // ▲ 小さい順 → ▼ 大きい順 → 外す
        self.sort = if self.sort.0 != c {
            (c.to_string(), 1)
        } else if self.sort.1 == 1 {
            (c.to_string(), -1)
        } else {
            (String::new(), 1)
        };
        cx.notify();
    }

    fn start_resize(&mut self, c: &str, x: f32, w0: f32, cx: &mut Context<Self>) {
        if self.st.get(&self.tgt).locks.iter().any(|k| k == c) {
            return;
        }
        self.resize = Some(Resize { col: c.to_string(), x0: x, w0 });
        cx.notify();
    }

    fn move_resize(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(r) = &self.resize else { return };
        let w = (r.w0 + x - r.x0).clamp(W_MIN, W_MAX).round();
        let c = r.col.clone();
        self.st.hold(&self.tgt, &["widths"], |l| l.set_width(&c, w));
        cx.notify();
    }

    fn end_resize(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.resize.take() else { return };
        let w = self.st.get(&self.tgt).width(&r.col);
        // 離してすぐ描き直すと手の下の列が跳ぶので、少し待ってから保存する（版 4.14 と同じ）
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(GRIP_SETTLE_MS)).await;
            let _ = this.update(cx, |me, cx| {
                me.st.release(&me.tgt);
                if let Some(w) = w {
                    me.st.patch(&me.tgt, &["widths"], |l| l.set_width(&r.col, w));
                }
                me.rerender(cx);
            });
        })
        .detach();
    }

    fn auto_width(&mut self, c: &str, cx: &mut Context<Self>) {
        let l = self.st.get(&self.tgt);
        if l.locks.iter().any(|k| k == c) {
            return;
        }
        self.st.patch(&self.tgt, &["widths"], |l| {
            l.widths.remove(c);
        });
        self.rerender(cx);
    }

    /// 見出しへ落とした列を、その列の前（右から運んだとき）か後ろ（左から運んだとき）へ。
    fn drop_on_head(&mut self, d: &DragCol, to: &str, cx: &mut Context<Self>) {
        let Some(from) = d.cols.first().cloned() else { return };
        if from == to || d.from_panel {
            return;
        }
        let t = self.table();
        let full = t.ordered(&t.all_columns(), &self.lot_col);
        let (fi, ti) = (full.iter().position(|c| *c == from), full.iter().position(|c| c == to));
        let (Some(fi), Some(ti)) = (fi, ti) else { return };
        let mut order: Vec<String> = full.into_iter().filter(|c| *c != from).collect();
        let at = order.iter().position(|c| c == to).unwrap_or(0) + usize::from(fi < ti);
        order.insert(at.min(order.len()), from);
        self.st.patch(&self.tgt, &["order"], |l| l.order = order);
        self.rerender(cx);
    }

    fn head_menu_act(&mut self, a: &str, c: &str, cx: &mut Context<Self>) {
        let l = self.st.get(&self.tgt);
        match a {
            "group" | "ungroup" => {
                self.menu = None;
                self.group_by(c, a == "group", cx);
                return;
            }
            "conv" => {
                self.menu = None;
                self.open_conv(c, cx);
                cx.notify();
                return;
            }
            "hide" => {
                if self.shown_cols().len() > 1 {
                    self.st.patch(&self.tgt, &["hidden"], |l| {
                        if !l.hidden.iter().any(|k| k == c) {
                            l.hidden.push(c.into())
                        }
                    });
                }
            }
            "auto" => self.st.patch(&self.tgt, &["widths", "locks"], |l| {
                l.widths.remove(c);
                l.locks.retain(|k| k != c);
            }),
            "lock" => {
                if l.locks.iter().any(|k| k == c) {
                    self.st.patch(&self.tgt, &["locks"], |l| l.locks.retain(|k| k != c));
                } else {
                    let w = l.width(c).unwrap_or_else(|| {
                        self.view.as_ref().and_then(|v| v.cols.iter().position(|k| k == c).map(|i| v.widths[i])).unwrap_or(120.)
                    });
                    self.st.patch(&self.tgt, &["locks", "widths"], |l| {
                        l.locks.push(c.into());
                        l.set_width(c, w);
                    });
                }
            }
            "untint" => self.st.set_tint(&self.tgt, c, ""),
            "untintAll" => {
                self.st.tints.remove(&self.tgt);
            }
            "showAll" => self.st.patch(&self.tgt, &["hidden"], |l| l.hidden.clear()),
            "panel" => {
                self.menu = None;
                self.open_cols(cx);
                return;
            }
            "qvalues" | "qbuild" => {
                let at = self.menu.take().map(|m| m.at).unwrap_or_default();
                if a == "qvalues" {
                    self.q_values_for(c, at, cx);
                } else {
                    self.q_build_for(c, cx);
                }
                return;
            }
            x if x.starts_with("tint:") => self.st.set_tint(&self.tgt, c, &x[5..]),
            x if x.starts_with("show:") => {
                let k = x[5..].to_string();
                self.st.patch(&self.tgt, &["hidden"], |l| l.hidden.retain(|h| *h != k));
            }
            _ => {}
        }
        self.st.touch();
        self.menu = None;
        self.rerender(cx);
    }

    /// 「表示列…」: 重い列の見本を読んでから窓を開く（窓の「見え方」に出す）。
    fn open_cols(&mut self, cx: &mut Context<Self>) {
        if self.cols.is_empty() {
            return;
        }
        if self.panel.is_some() {
            self.try_close_panel(cx);
            return;
        }
        let heavy: Vec<String> = self.cols.iter().filter(|k| self.heavy(k)).cloned().collect();
        let gen = self.gen;
        self.read_sample(gen, heavy, true, cx);
    }

    /// 見出しに出す字。フィルタの列は「（件）」を省く（表の上の札と同じ名前・列を細く。書き出しには単位が付く）。
    fn head_text(&self, c: &str, label: &str) -> String {
        // どの設備の時刻かを、見出しでも分かるように
        if let Some(e) = self.key_eq.as_ref().filter(|_| c == COL_AT) {
            return format!("{e} の作業開始");
        }
        match self.by_name.get(c).is_some_and(|s| s.file == "@filter") {
            true => label.trim_end_matches("（件）").into(),
            false => label.into(),
        }
    }

    /// 表の見出しに出す字。変換表が当たっている列は頭に ⇄（値が元のままでないことを、開かずに分かるように）。
    fn th_text(&self, t: &Table, c: &str) -> String {
        let l = self.head_text(c, t.label(c));
        if t.conv_of(c).is_some() {
            format!("⇄ {l}")
        } else {
            l
        }
    }

    /// 登録したフィルタの列（「…（件）」）。
    fn filter_cols(&self) -> Vec<String> {
        self.cols.iter().filter(|c| self.by_name[*c].file == "@filter").cloned().collect()
    }

    /// フィルタの件数の列を出す・しまう。出すときは、探させないよう作業日時のすぐ右に置く。
    fn toggle_filter_col(&mut self, c: &str, cx: &mut Context<Self>) {
        let on = self.shown_cols().iter().any(|x| x == c);
        self.show_front(c, !on);
        self.rerender(cx);
    }

    /// 列を、作業日時のすぐ右に出す・しまう
    fn show_front(&mut self, c: &str, show: bool) {
        let shown = self.shown_cols();
        // 先に出しているフィルタの列があればその右、無ければロット・日付・時刻の右
        let front = |x: &String| {
            self.by_name.get(x).is_some_and(|s| s.file == "@filter" || matches!(s.id.as_str(), "@lot|lot" | "@lot|date" | "@lot|time"))
        };
        let after = shown.iter().take_while(|x| front(x)).last().cloned();
        let all = self.table().all_columns();
        self.st.patch(&self.tgt, &["hidden", "order"], |l| {
            l.hidden.retain(|x| x != c);
            if !show {
                l.hidden.push(c.into());
                return;
            }
            // 並びをまだ決めていない表では、いまの並びから始める
            let mut order: Vec<String> = l.order.iter().cloned().chain(all.iter().filter(|x| !l.order.contains(x)).cloned()).collect();
            order.retain(|x| x != c);
            let at = after.and_then(|a| order.iter().position(|x| *x == a)).map_or(0, |i| i + 1);
            order.insert(at, c.into());
            l.order = order;
        });
        self.st.touch();
    }

    /// 登録したフィルタを札で並べ、押すと件数の列を出す・しまう。
    fn filter_chips(&self, cx: &mut Context<Self>) -> Div {
        let shown: HashSet<String> = self.view.as_ref().map(|v| v.cols.iter().cloned().collect()).unwrap_or_default();
        let cols = self.filter_cols();
        let none = cols.is_empty();
        let chips = cols.into_iter().enumerate().map(|(i, c)| {
            let on = shown.contains(&c);
            let name = c.trim_end_matches("（件）").to_string();
            div()
                .id(("lvFchip", i))
                .flex_none()
                .px(u(10.))
                .py(px(1.))
                .rounded(u(14.))
                .border_1()
                .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
                .bg(rgb(if on { pal::ACCBG } else { pal::PANE }))
                .text_color(rgb(if on { pal::ACC } else { pal::TXT }))
                .text_size(u(fs::SM))
                .whitespace_nowrap()
                .cursor_pointer()
                .tooltip(tip(if on {
                    "この件数の列をしまう"
                } else {
                    "このフィルタに当たる欠陥の数を、列に出す"
                }))
                .child(format!("{}{name}", if on { "✓ " } else { "＋ " }))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_filter_col(&c, cx)))
        });
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("フィルタの件数を列に出す"))
            .children(chips)
            .when(none, |d| d.child(crate::widgets::hint("画像の上の「⚲ 絞り込み」の「＋」で条件を保存すると、ここに出ます")))
    }

    /// 「フィルタの件数 ▾」: 登録したフィルタに当たる欠陥の数を、列に出す・しまう。
    fn filter_menu(&self, short: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let cols = self.filter_cols();
        let shown: HashSet<String> = self.view.as_ref().map(|v| v.cols.iter().cloned().collect()).unwrap_or_default();
        let on = cols.iter().filter(|c| shown.contains(*c)).count();
        let label = div()
            .flex()
            .items_center()
            .gap(u(4.))
            .child(if short { "⚲ フィルタ" } else { "⚲ フィルタの件数" })
            .when(on > 0, |d| d.child(count_badge(on.to_string())))
            .child(div().text_size(u(fs::XS)).child("▾"));
        let trigger = btn("lvFilters", label).tooltip(tip("登録したフィルタに当たる欠陥が、ロットごとに何件あるかを列に出す")).on_click(
            cx.listener(|this, _, _, cx| {
                this.fcols_open = !this.fcols_open;
                cx.notify();
            }),
        );
        let d = div().relative().flex_none().child(trigger);
        if !self.fcols_open {
            return d;
        }
        let rows = cols.iter().enumerate().map(|(i, c)| {
            let k = c.clone();
            check_label(("lvFcol", i), shown.contains(c), c.trim_end_matches("（件）").to_string())
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_filter_col(&k, cx)))
        });
        let none = "登録したフィルタがありません。画像の上の「⚲ 絞り込み」の「＋」で条件を保存すると、ここに出ます";
        let pop = div()
            .id("lvFiltersPop")
            .occlude()
            .mt(u(4.))
            .w(u(320.))
            .max_h(u(420.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(u(8.))
            .px(u(14.))
            .py(u(12.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .shadow_lg()
            .child(div().font_weight(FontWeight::BOLD).child("件数を出すフィルタ"))
            .when(cols.is_empty(), |d| d.child(crate::widgets::hint(none)))
            .children(rows)
            .when(!cols.is_empty(), |d| {
                d.child(crate::widgets::hint(
                    "チェックすると列が出ます。見出しを押すと多い順、件数を押すとそのロットをこの条件で絞って開きます",
                ))
            });
        let me = cx.entity();
        d.child(crate::widgets::dismiss(window, move |_, cx| {
            me.update(cx, |me, cx| {
                me.fcols_open = false;
                cx.notify();
            })
        }))
        .child(crate::widgets::float_below(true, pop))
    }

    /// フィルタの件数を押した: その条件だけで絞って、ロットを開く。
    fn open_with_filter(&mut self, path: &str, c: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(k) = self.by_name.get(c).map(|s| s.key.clone()) {
            crate::views::filters::filters(cx).update(cx, |f, cx| f.only(&k, cx));
        }
        self.open_lot(path, window, cx);
    }

    fn open_lot(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(q) = &self.qs {
            // 品質異常: 行のロット番号で転写・ピッチ計算へ（LotScope と同じ: ロット番号を押すと計算へ移って取り込む）
            let no = q.rows.iter().find(|r| r.path == path).and_then(|r| r.vals.get(&self.lot_col)).cloned().unwrap_or_default();
            crate::views::calc::link::go_calc(&no, window, cx);
            return;
        }
        let eq = self.scope.as_ref().map(|s| s.eq.clone()).unwrap_or_default();
        let lot = Lot::from_path(path, &eq);
        model(cx).update(cx, |m, cx| {
            m.set_mode(Mode::Images, cx);
            m.open_lot(lot, cx);
        });
    }

    // ---------------------------------------------------------------- 尋ねる窓

    fn ask_act(&mut self, a: Act, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.ask.as_ref().and_then(|x| x.input.as_ref()).map(|e| e.read(cx).value().trim().to_string()).unwrap_or_default();
        self.ask = None;
        match a {
            Act::Back => {}
            Act::DeleteCols(cols) => self.remove_cols_now(&cols, cx),
            Act::DelPreset(n) => self.del_preset(&n, cx),
            Act::SavePreset => self.save_preset(&typed, cx),
            Act::ExportAll => self.export_layouts(true, window, cx),
            Act::ExportOne => self.export_layouts(false, window, cx),
            Act::PanelSave => {
                self.st.save(&self.tgt);
                self.close_panel(true, cx);
            }
            Act::PanelDiscard => self.close_panel(false, cx),
            Act::FxApply => {
                if !self.fx_save(window, cx) {
                    cx.notify();
                    return;
                }
                self.fx = None;
                self.drop_inputs("fx:");
            }
            Act::FxDiscard => {
                self.fx = None;
                self.drop_inputs("fx:");
            }
            Act::RuleDelete(n) => self.rule_delete_now(&n, cx),
            Act::NewRule(c) => self.new_rule(&typed, &c, cx),
            Act::NewCol(after) => {
                let name = if typed.trim().is_empty() { "計算列".to_string() } else { typed.clone() };
                self.add_calc(&name, "", after.as_deref(), None, cx)
            }
            Act::QDropLocked(Some(i)) => self.q_remove_filter(i, true, cx),
            Act::QDropLocked(None) => self.q_drop_all(true, cx),
            Act::QKeepLocked(at) => self.q_keep_locked(at, cx),
            Act::QSaveView(_) => self.q_save_view(&typed, cx),
            Act::QDelete(id, view) => self.q_delete(&id, view, cx),
        }
        cx.notify();
    }

    /// Esc: いちばん上の窓から閉じる（尋ねる窓 → 作り方の窓 → 表示列の窓 → メニュー → 表の見せ方）。
    fn close_overlay(&mut self, _: &CloseOverlay, window: &mut Window, cx: &mut Context<Self>) {
        if self.ask.is_some() {
            self.ask = None;
        } else if self.fx.is_some() {
            self.try_close_fx(window, cx);
        } else if self.panel.is_some() {
            self.try_close_panel(cx);
        } else if self.menu.is_some() {
            self.menu = None;
        } else if self.look_open {
            self.look_open = false;
            self.look_pop = None;
        } else if self.q_close_pop() || self.q_close_rows(cx) {
        } else {
            cx.propagate();
            return;
        }
        cx.notify();
    }
}

/// 数を数として比べる字の並べ方（Intl.Collator の numeric: true に当たる）。
/// 並べ替えの値（数に読めれば数・見えている字）。
pub(crate) type SortVal = (Option<f64>, String);

pub(super) fn sort_val(t: &Table, c: &str, r: &Row) -> SortVal {
    let x = t.cell(c, r);
    let n = columns::js_number(&x.raw.replace(',', "")).filter(|n| n.is_finite() && !formula::js_trim(&x.raw).is_empty());
    (n, x.text)
}

/// 並べ替えの比べ方（数どうしは数で、ほかは自然な字の順。空欄はどちらの向きでも最後）。
pub(crate) fn sort_cmp(x: &SortVal, y: &SortVal, desc: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if x.1.is_empty() && !y.1.is_empty() {
        return Ordering::Greater;
    }
    if y.1.is_empty() && !x.1.is_empty() {
        return Ordering::Less;
    }
    let o = match (x.0, y.0) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        _ => natcmp(&x.1, &y.1),
    };
    if desc {
        o.reverse()
    } else {
        o
    }
}

fn natcmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let mut n1 = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n1.push(c);
                    x.next();
                }
                let mut n2 = String::new();
                while let Some(c) = y.peek().copied().filter(char::is_ascii_digit) {
                    n2.push(c);
                    y.next();
                }
                let (t1, t2) = (n1.trim_start_matches('0'), n2.trim_start_matches('0'));
                let o = t1.len().cmp(&t2.len()).then(t1.cmp(t2));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(p), Some(q)) => {
                let o = p.to_lowercase().cmp(q.to_lowercase()).then(p.cmp(&q));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// 開いているロットの日を範囲にする（木の節の名前の付け方は版 4.14 の dirLabel と同じ: 2026・2026/10・10/25 (日)）。
pub fn scope_of_lot(l: &Lot) -> Scope {
    let parts: Vec<&str> = l.path.split(['/', '\\']).collect();
    let dirs = &parts[..parts.len().saturating_sub(1)];
    // 道は設備（木のいちばん上）から。設備が分からなければ、日付の 3 段（年・月・日）と、その上の 1 段
    let start = dirs.iter().rposition(|d| !l.eq.is_empty() && *d == l.eq).unwrap_or(dirs.len().saturating_sub(4));
    let mut crumbs = vec![];
    for i in start..dirs.len() {
        let path = dirs[..=i].join("/");
        let label = if i == start { dirs[i].to_string() } else { dir_label(dirs[i]) };
        crumbs.push((path, label));
    }
    let path = crumbs.last().map(|c| c.0.clone()).unwrap_or_default();
    Scope { path, eq: if l.eq.is_empty() { dirs.get(start).copied().unwrap_or("").to_string() } else { l.eq.clone() }, crumbs }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_and_order_helpers() {
        let s = scope_of_lot(&Lot::from_path("LS3/2026/2026_10/2026_10_25/2026_10_25_22_03_53", "LS3"));
        assert_eq!(s.path, "LS3/2026/2026_10/2026_10_25");
        let labels: Vec<&str> = s.crumbs.iter().map(|c| c.1.as_str()).collect();
        assert_eq!(labels, vec!["LS3", "2026", "2026/10", "10/25 (日)"]);
        assert_eq!(natcmp("L2", "L10"), std::cmp::Ordering::Less);
        assert_eq!(natcmp("b", "A"), std::cmp::Ordering::Greater);
    }
}
