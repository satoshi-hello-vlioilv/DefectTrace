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
pub mod formula;
mod fxwin;
mod group;
mod look;
mod panel;
pub mod posview;
pub mod quality;
pub mod rules;
pub mod trend;
mod vfilter;
pub mod xlsx;

use crate::api::{api, q};
use crate::model::{fmt_n, fmt_sec, model, Lot, Mode, ModelEvent};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::views::tree::Scope;
use crate::views::Scene;
use crate::widgets::{btn, btn_primary, check_label, count_badge, seg, seg_btn, tip, DragEnd, Face, Ruler};
use columns::{Cell, Look, Overflow, Row, Store, Table, GRIP_SETTLE_MS, LINE_H, TINTS, WRAP_MAX, W_MAX, W_MIN};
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
}

/// ロット表（窓「ロット表」）
pub struct LotTable {
    /// 見方（表・欠陥の傾向・幅位置の推移）と、図の部品（品質異常には無い）
    pub(crate) look_as: LookAs,
    pub(crate) trend: Option<Entity<trend::TrendView>>,
    pub(crate) pos: Option<Entity<posview::PosView>>,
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

    /// 品質異常（品質データの一覧。表示列・計算列・読み替え・書き出しはロット表と同じ部品）。
    pub fn new_quality(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let qs = quality::QState::load(cx);
        Self::build(window, cx, Some(Box::new(qs)))
    }

    /// 品質異常で見ている表（品質異常でなければ None）。
    pub fn quality_table(&self) -> Option<String> {
        self.qs.as_ref().map(|q| q.table.clone())
    }

    fn build(window: &mut Window, cx: &mut Context<Self>, qs: Option<Box<quality::QState>>) -> Self {
        cx.bind_keys([KeyBinding::new("escape", CloseOverlay, Some("LotTableOverlay"))]);
        let keys = if qs.is_some() { QUALITY_KEYS } else { LOT_KEYS };
        let ph = if qs.is_some() {
            "一覧を検索（どの列の字でも。* ? が使えます）"
        } else {
            "一覧を検索（どの列の字でも）"
        };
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
                if *ev == ModelEvent::ViewChanged && m.read(cx).mode == Mode::Quality {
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
        let saved = pref(cx, keys.layouts).unwrap_or_default();
        let list = UniformListScrollHandle::new();
        let rules = pref(cx, keys.rules).unwrap_or_default();
        let tgt = qs.as_ref().map(|q| q.target()).unwrap_or_else(|| TARGET.to_string());
        LotTable {
            look_as: LookAs::Table,
            trend: qs.is_none().then(|| cx.new(trend::TrendView::new)),
            pos: qs.is_none().then(|| cx.new(posview::PosView::new)),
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
        let t = api(cx).get(cx, "/api/lots", q(&[("path", &scope.path)]));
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
                let light: Vec<String> = me.cols.iter().filter(|k| !me.heavy(k)).cloned().collect();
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
        let t = self.table();
        let mut out: Vec<String> = vec![];
        for c in t.visible(&t.all_columns(), &self.lot_col) {
            if self.by_name.contains_key(&c) {
                if !out.contains(&c) {
                    out.push(c);
                }
                continue;
            }
            for s in t.sources_of(&c).unwrap_or_else(|| self.cols.clone()) {
                if self.by_name.contains_key(&s) && !out.contains(&s) {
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
        let mut body = json!({ "paths": paths, "cols": cols.iter().map(|k| self.spec(k)).collect::<Vec<_>>() });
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
            let name = self.lots.iter().find(|l| &l.path == p).map(|l| l.name.clone()).unwrap_or_default();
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
            cx.notify();
            return;
        }
        self.busy = gen;
        if refresh {
            self.read_all(gen, todo, cols, true, cx);
            return;
        }
        // 1. 覚えている分（読まない。数千ロットでも 1 度の問い合わせ）
        self.progress = Some(Progress { phase: "覚えている値を並べています".into(), n: 0, total: 0, eta: None });
        let t = self.ask_rows(&todo, &cols, json!({ "cached": true }), cx);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if gen != me.gen {
                    return;
                }
                if let Ok(d) = r {
                    me.take(&todo, &d, &cols, true);
                }
                let todo = me.lacking(&cols);
                me.read_all(gen, todo, cols, false, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn lacking(&self, cols: &[String]) -> Vec<String> {
        self.lots
            .iter()
            .filter(|l| self.cache.get(&l.path).is_none_or(|r| cols.iter().any(|k| !r.vals.contains_key(k))))
            .map(|l| l.path.clone())
            .collect()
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
        let t = self.ask_rows(&part, &miss, if refresh { json!({ "refresh": true }) } else { json!({}) }, cx);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if gen != me.gen {
                    return;
                }
                me.take(&part, &r.unwrap_or(Value::Null), &miss, false);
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
        for l in &self.lots {
            self.cache.remove(&l.path);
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
                        let w = self.measure(if h { self.head_text(c, &s) } else { &s }, h, window);
                        texts.insert((s, h), w);
                    }
                    // 見出しの印（並べ替え・絞り込み）は列名の幅を取らない（LotScope と同じ +10）
                    let w = t.estimate(c, &rows, look.pad, 10., &|s, h| texts.get(&(s.to_string(), h)).copied().unwrap_or(0.));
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
            vec!["検索".into(), if self.q.is_empty() { "（なし）".into() } else { self.q.clone() }],
            vec!["並び".into(), sort],
        ];
        self.write_export(kind, "ロット表", &crumbs.join("_"), rows, cond, window, cx);
    }

    /// 並びの言葉（書き出しの条件のシート）。
    fn sort_text(&self, t: &Table) -> String {
        if self.qs.is_some() {
            self.q_sort_text(t)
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
            crate::save::save_file(&format!("{stem}.csv"), xlsx::csv(&out), window, cx);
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
    fn head_text<'a>(&self, c: &str, label: &'a str) -> &'a str {
        match self.by_name.get(c).is_some_and(|s| s.file == "@filter") {
            true => label.trim_end_matches("（件）"),
            false => label,
        }
    }

    /// 登録したフィルタの列（「…（件）」）。
    fn filter_cols(&self) -> Vec<String> {
        self.cols.iter().filter(|c| self.by_name[*c].file == "@filter").cloned().collect()
    }

    /// フィルタの件数の列を出す・しまう。出すときは、探させないよう作業日時のすぐ右に置く。
    fn toggle_filter_col(&mut self, c: &str, cx: &mut Context<Self>) {
        let shown = self.shown_cols();
        let on = shown.iter().any(|x| x == c);
        // 先に出しているフィルタの列があればその右、無ければロット・日付・時刻の右
        let front = |x: &String| {
            self.by_name.get(x).is_some_and(|s| s.file == "@filter" || matches!(s.id.as_str(), "@lot|lot" | "@lot|date" | "@lot|time"))
        };
        let after = shown.iter().take_while(|x| front(x)).last().cloned();
        let all = self.table().all_columns();
        self.st.patch(&self.tgt, &["hidden", "order"], |l| {
            if on {
                l.hidden.push(c.into());
                return;
            }
            l.hidden.retain(|x| x != c);
            // 並びをまだ決めていない表では、いまの並びから始める
            let mut order: Vec<String> = l.order.iter().cloned().chain(all.iter().filter(|x| !l.order.contains(x)).cloned()).collect();
            order.retain(|x| x != c);
            let at = after.and_then(|a| order.iter().position(|x| *x == a)).map_or(0, |i| i + 1);
            order.insert(at, c.into());
            l.order = order;
        });
        self.st.touch();
        self.rerender(cx);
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
            .when(none, |d| d.child(crate::widgets::hint("画像一覧の「⚲ 作る・管理…」で条件を保存すると、ここに出ます")))
    }

    /// 「フィルタの件数 ▾」: 登録したフィルタに当たる欠陥の数を、列に出す・しまう。
    fn filter_menu(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let cols = self.filter_cols();
        let shown: HashSet<String> = self.view.as_ref().map(|v| v.cols.iter().cloned().collect()).unwrap_or_default();
        let on = cols.iter().filter(|c| shown.contains(*c)).count();
        let label = div()
            .flex()
            .items_center()
            .gap(u(4.))
            .child("⚲ フィルタの件数")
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
        let none = "登録したフィルタがありません。画像一覧の上の「⚲ 作る・管理…」で条件を保存すると、ここに出ます";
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

    // ================================================================ 描く

    fn render_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.scope.is_some() && !self.cols.is_empty();
        // 範囲の道は削らない（狭いときは検索の欄が縮む）
        let mut scope = div().flex().flex_none().items_center().gap(u(4.)).whitespace_nowrap();
        match &self.scope {
            Some(s) => {
                scope =
                    scope.child(div().text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).mr(u(4.)).child("範囲"));
                let n = s.crumbs.len();
                for (i, (path, label)) in s.crumbs.iter().enumerate() {
                    if i + 1 == n {
                        scope = scope.child(div().text_size(u(14.)).font_weight(FontWeight::BOLD).child(label.clone()));
                    } else {
                        let (p, sc) = (path.clone(), s.clone());
                        scope = scope
                            .child(
                                div()
                                    .id(("lvScope", i))
                                    .px(u(2.))
                                    .text_color(rgb(pal::ACC))
                                    .underline()
                                    .cursor_pointer()
                                    .tooltip(tip(format!("範囲を「{label}」全体に広げる")))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_scope(
                                            Some(Scope { path: p.clone(), eq: sc.eq.clone(), crumbs: sc.crumbs[..=i].to_vec() }),
                                            cx,
                                        )
                                    }))
                                    .child(label.clone()),
                            )
                            .child(div().text_color(rgb(pal::SUB)).child("›"));
                    }
                }
            }
            None => scope = scope.child(div().text_color(rgb(pal::SUB)).child("範囲を選んでください")),
        }
        let count = match &self.view {
            Some(_) if self.look_as != LookAs::Table => format!("{} ロット", fmt_n(self.lots.len() as u64)),
            Some(v) if ready => format!(
                "{}{} ロット・{} 列",
                fmt_n(v.rows.len() as u64),
                if v.rows.len() != self.lots.len() { format!(" / {}", fmt_n(self.lots.len() as u64)) } else { String::new() },
                v.cols.len()
            ),
            _ if self.scope.is_some() && self.lots.is_empty() && self.progress.is_none() && self.error.is_none() => {
                "ロットがありません".into()
            }
            _ => String::new(),
        };
        let dis = |b: Stateful<Div>| if ready { b } else { b.opacity(0.45).cursor_default() };
        let gbar = if self.look_as != LookAs::Table { None } else { self.group_bar(cx) };
        let now = self.look_as;
        // 狭いときは見方の字を短くして、検索とボタンを同じ段に収める
        let short = window.viewport_size().width < px(1700.);
        let to = |id: &'static str, name: &'static str, v: LookAs, help: &'static str, cx: &mut Context<Self>| {
            seg_btn(id, name, now == v).tooltip(tip(help)).on_click(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.look_as = v;
                cx.notify();
            }))
        };
        let chart_seg = seg()
            .child(to("lvAsTable", "▦ 表", LookAs::Table, "ロットの値を表で並べる", cx).border_l_0())
            .child(to(
                "lvAsChart",
                if short { "▥ 傾向" } else { "▥ 欠陥の傾向" },
                LookAs::Trend,
                "範囲のロットの欠陥数を、日・設備・材質・分類で並べる",
                cx,
            ))
            .child(to(
                "lvAsPos",
                if short { "▩ 幅位置" } else { "▩ 幅位置の推移" },
                LookAs::Pos,
                "同じ幅位置に続く欠陥が、いつ始まり・いつ消えたかを見る",
                cx,
            ));
        // 狭いときは折り返す（ボタンを切らない）
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(10.))
            .py(u(6.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(scope)
            .child(chart_seg)
            .child(div().min_w_0().truncate().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child(count))
            // 検索とボタンは 1 まとまり（狭いときは、まとめて次の段へ）。グラフのときは使わないので出さない
            .when(now == LookAs::Table, |d| {
                d.child(
                div()
                    .flex()
                    .flex_1()
                    .justify_end()
                    .items_center()
                    .gap(u(8.))
                    .min_w(u(520.))
                    .child(div().flex_1().min_w(u(100.)).max_w(u(300.)).child(Input::new(&self.search)))
                    .child(
                        dis(btn("lvReload", "↻ 読み直す"))
                            .tooltip(tip(
                                "範囲のロットを、元のファイルから読み直す（ふだんは 1 度読んだ値を覚えて使い、同じロットは読み直しません）",
                            ))
                            .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                    )
                    .when(ready && self.filter_cols().is_empty(), |d| d.child(self.filter_menu(window, cx)))
                    .child(
                        dis(btn("lvCols", "表示列…"))
                            .tooltip(tip("出す列・並び・表示名・幅・値の整え方・計算で作る列・読み替え（LotScope と同じ表示列の設定）"))
                            .on_click(cx.listener(|this, _, _, cx| this.open_cols(cx))),
                    )
                    .map(|d| {
                        d.child(
                            dis(btn("lvLook", self.look_label()))
                                .relative()
                                .child(self.look_anchor())
                                .tooltip(tip(
                                    "並び・まとめ（列の値でまとめる）と、列と文字: 詰め具合・セルの余白・入り切らない字・左に固定・行間",
                                ))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_look(cx))),
                        )
                    })
                    .child(
                        dis(btn("lvCsv", "CSV"))
                            .tooltip(tip("いまの検索・並びの全件を、表示列の見え方のまま CSV で保存"))
                            .on_click(cx.listener(|this, _, w, cx| this.export("csv", w, cx))),
                    )
                    .child(
                        dis(btn_primary("lvXlsx", "Excel に出力"))
                            .tooltip(tip("いまの検索・並びの全件を、表示列の見え方のまま Excel（.xlsx）で保存"))
                            .on_click(cx.listener(|this, _, w, cx| this.export("xlsx", w, cx))),
                    ),
            )
            })
            // まとめているときの段の札は、帯の下に 1 行で（品質異常と同じく表のすぐ上。検索とボタンの置き場を動かさない）
            .when(ready && now == LookAs::Table && !self.filter_cols().is_empty(), |d| d.child(self.filter_chips(cx)))
            .children(gbar.map(|g| div().w_full().flex().items_center().child(g)))
    }

    /// 読み込みの進み（画像の読み込みと同じ帯の形: いまの段階・数・棒・残り時間）。
    fn render_progress(&self) -> Option<Div> {
        let p = self.progress.as_ref()?;
        let frac = (p.total > 0).then(|| p.n as f32 / p.total as f32);
        let mut r = div()
            .flex()
            .items_center()
            .gap(u(12.))
            .whitespace_nowrap()
            .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(p.phase.clone()));
        if p.total > 0 {
            r = r.child(div().font_family(crate::theme::mono_font()).child(format!(
                "{} / {} ロット",
                fmt_n(p.n as u64),
                fmt_n(p.total as u64)
            )));
        }
        r = r
            .child(
                div()
                    .flex_1()
                    .min_w(u(80.))
                    .h(u(8.))
                    .rounded(u(4.))
                    .bg(rgb(0xd9e3f0))
                    .overflow_hidden()
                    .child(div().h_full().rounded(u(4.)).bg(rgb(pal::ACC)).w(gpui::relative(frac.unwrap_or(0.3)))),
            )
            .child(div().text_color(rgb(pal::SUB)).child("あと"))
            .child(div().child(fmt_sec(p.eta)));
        if p.total > 0 {
            r = r.child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::OK)).child("✓ 読めた行から見られます"));
        }
        Some(
            div()
                .flex_none()
                .px(u(14.))
                .py(u(7.))
                .bg(rgb(0xeef4fc))
                .border_b_1()
                .border_color(rgb(0xc9d9ee))
                .border_l_4()
                .border_color(rgb(pal::ACC))
                .text_size(u(fs::MD))
                .child(r),
        )
    }

    fn render_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // 品質異常: 読めない・まだ読んでいないときは表の代わりに訳を出す（0 件のときは見出しを残して札を重ねる）
        if self.qs.as_ref().is_some_and(|q| self.cols.is_empty() || q.error.is_some()) {
            return self.q_empty();
        }
        if self.qs.is_none() && (self.scope.is_none() || self.cols.is_empty()) {
            let msg = self.error.clone().unwrap_or_else(|| "左の木で設備・年・月・日を選ぶと、その下のロットをここに一覧にします".into());
            return crate::widgets::empty(msg).into_any_element();
        }
        self.ensure_view(window);
        let Some(v) = &self.view else { return div().into_any_element() };
        let (cols, widths) = (v.cols.clone(), v.widths.clone());
        // まとめているときは見出し行も 1 行（畳んだまとまりの中は数えない）
        let n = if v.ents.is_empty() { v.rows.len() } else { v.shown.len() };
        let total: f32 = widths.iter().sum();
        let f = self.look.freeze.min(cols.len());
        let fw: f32 = widths[..f].iter().sum();
        // 右端の列が縦の棒の下に隠れないよう、棒の分だけ先まで送れるようにする
        self.hs.set_content(total + crate::widgets::BAR_GUTTER);
        let sx = self.hs.x();
        let l = self.st.get(&self.tgt);
        // 見出し
        let mut head_rest = div().absolute().top_0().left(px(fw - sx)).flex().h_full();
        let mut head_frozen = div().absolute().top_0().left_0().flex().h_full();
        for (i, c) in cols.iter().enumerate() {
            let th = self.render_th(i, c, widths[i], &l.locks, cx);
            if i < f {
                head_frozen = head_frozen.child(th);
            } else {
                head_rest = head_rest.child(th);
            }
        }
        let edge = |d: Div| {
            d.when(f > 0, |d| {
                d.shadow(vec![gpui::BoxShadow {
                    color: rgb(pal::LINE).into(),
                    offset: point(px(1.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
        };
        let head = div()
            .relative()
            .flex_none()
            .h(px(self.look.head_h()))
            .w_full()
            .overflow_hidden()
            .bg(rgb(pal::PANE))
            .child(head_rest)
            .child(edge(head_frozen))
            .child({
                let at = self.head_at.clone();
                canvas(move |b, _, _| at.set(b.origin), |_, _, _, _| {}).absolute().size_full()
            });
        // 品質異常: 見出しのすぐ下の「値で絞る段」（列ごとの ▾。絞っている列は何で絞っているか）
        let frow = self.qs.is_some().then(|| {
            let mut rest = div().absolute().top_0().left(px(fw - sx)).flex().h_full();
            let mut frozen = div().absolute().top_0().left_0().flex().h_full();
            for (i, c) in cols.iter().enumerate() {
                let cell = self.q_frow_cell(c, widths[i], cx);
                if i < f {
                    frozen = frozen.child(cell);
                } else {
                    rest = rest.child(cell);
                }
            }
            div()
                .relative()
                .flex_none()
                .h(px(quality::FROW_H))
                .w_full()
                .overflow_hidden()
                .bg(rgb(pal::PANE))
                .child(rest)
                .child(edge(frozen))
        });
        let none = self.qs.as_ref().is_some_and(|q| q.count == Some(0)).then(|| self.q_none_note(cx));
        let list = uniform_list(
            "lvRows",
            n,
            cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
                if this.qs.is_some() {
                    this.q_near_end(range.end, cx);
                }
                let Some(v) = &this.view else { return vec![] };
                let (t, cols, widths, aligns) = (v.table.clone(), v.cols.clone(), v.widths.clone(), v.aligns.clone());
                let sx = this.hs.x();
                let tints: Vec<Option<u32>> = cols.iter().map(|c| this.st.tint(&this.tgt, c)).collect();
                let grid = Grid { t: &t, cols: &cols, widths: &widths, aligns: &aligns, tints: &tints, sx };
                if v.ents.is_empty() {
                    let rows: Vec<(usize, Arc<Row>)> = range.filter_map(|i| v.rows.get(i).cloned().map(|r| (i, r))).collect();
                    return rows.into_iter().map(|(i, r)| this.render_row(i, &r, &grid, None, cx)).collect();
                }
                // まとめているとき: 見える物の i 番目（見出し行か行）
                let items: Vec<arrange::Ent> = range.filter_map(|i| v.shown.get(i).and_then(|&k| v.ents.get(k)).cloned()).collect();
                items
                    .iter()
                    .map(|e| match e.kind {
                        arrange::Kind::Row(i) => {
                            let r = this.view.as_ref().and_then(|v| v.rows.get(i).cloned());
                            r.map_or_else(|| div().into_any_element(), |r| this.render_row(i, &r, &grid, Some(e), cx))
                        }
                        arrange::Kind::Head { .. } => this.render_head(e, &grid, cx),
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .flex_1()
        .w_full()
        // 最後の行が横の棒の下に隠れないよう、下に棒の分の空き
        .pb(px(crate::widgets::BAR_GUTTER));
        // 横の回し（Shift＋ホイール・タッチパッドの横）を縦へ変えない（横は外側の on_scroll_wheel で動かす）
        let mut list = list;
        list.style().restrict_scroll_to_axis = Some(true);
        let hs = self.hs.clone();
        // 表は枠に入れる（左右 16px・下 14px の空き・線・角 8px。LotScope の .ll-grid-wrap と同じ。帯の箱と左右の端を揃える）
        div()
            .id("lvWrap")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .max_w(px(self.frame_w(total)))
            .mx(u(16.))
            .mb(u(14.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(8.))
            .overflow_hidden()
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, w, cx| {
                let d = e.delta.pixel_delta(w.line_height());
                let dx = if f32::from(d.x) != 0. {
                    f32::from(d.x)
                } else if e.modifiers.shift {
                    f32::from(d.y)
                } else {
                    0.
                };
                if dx != 0. {
                    hs.set_x(hs.x() - dx);
                    this.menu = None;
                    cx.notify();
                }
            }))
            .child({
                let at = self.grid_at.clone();
                canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()
            })
            .child(head)
            .children(frow)
            .child(list)
            .children(self.drag_guide(&cols, &widths, f, sx))
            .children(none)
            // 送りの棒は止まっていても出す（右の列・下の行が隠れていると分かるように。木・ブロックと同じ widgets の棒）
            .child(crate::widgets::vbar(&self.list))
            .child(crate::widgets::hbar(&self.hs))
            .into_any_element()
    }

    fn render_th(&self, i: usize, c: &str, w: f32, locks: &[String], cx: &mut Context<Self>) -> AnyElement {
        let v = self.view.as_ref().expect("view");
        let t = &v.table;
        let calc = t.is_computed(c);
        let src = self.by_name.get(c);
        // 並べ替えの印（何番目・向き・いくつ）。品質異常は 4 つまで
        let mark = if self.qs.is_some() { self.q_sort_mark(c) } else { (self.sort.0 == c).then_some((0, self.sort.1, 1)) };
        let sorted = mark.map(|m| m.1);
        // 品質異常: この列で絞っている（見出しの地を青緑に）
        let filtered = self.qs.as_ref().is_some_and(|q| q.filters_column(c, &self.cols));
        let locked = locks.iter().any(|k| k == c);
        let lotc = c == self.lot_col;
        let label = self.head_text(c, t.label(c)).to_string();
        let facts = [
            mark.filter(|_| self.qs.is_some()).map(|(i, d, n)| {
                format!(
                    "― 並べ替え{}: {}",
                    if n > 1 { format!(" {}番目", i + 1) } else { String::new() },
                    if d == 1 { "▲ 小さい順" } else { "▼ 大きい順" }
                )
            }),
            filtered.then(|| "― この列で絞り込んでいます".to_string()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let tipx = format!(
            "{label}{}{}\n{}\nドラッグで列の入れ替え・右クリックで隠す・幅・色など",
            if calc {
                "（計算列・式）".to_string()
            } else {
                src.map(|s| format!("\n元: {}・{}", s.group, s.key)).unwrap_or_default()
            },
            if facts.is_empty() { String::new() } else { format!("\n{}", facts.join("\n")) },
            if self.qs.is_some() {
                "クリックで ▲ 小さい順 → ▼ 大きい順 → 外す。Shift+クリックで並べ替えのキーを足します（最大 4 つ）"
            } else {
                "クリックで ▲ 小さい順 → ▼ 大きい順 → 外す"
            }
        );
        let bg = self.st.tint(&self.tgt, c).unwrap_or(if filtered {
            quality::TEAL
        } else if lotc {
            pal::ACC
        } else if calc {
            TH_CALC
        } else {
            TH_BG
        });
        let head = v.aligns[i].1.clone();
        let (cc, cc2, cc3, cc4, cc5) = (c.to_string(), c.to_string(), c.to_string(), c.to_string(), c.to_string());
        let mut inner = div().flex().flex_1().min_w_0().items_center().child(match self.drag_label(c, &label, w) {
            // 幅を引いているあいだは、列名の代わりにいまの幅（行に重ねない）
            Some(t) => div().min_w_0().truncate().font_weight(FontWeight::BOLD).text_color(rgb(SORTED)).child(t),
            None => div().min_w_0().truncate().when(calc, |d| d.italic()).child(label.clone()),
        });
        inner = match head.as_str() {
            "center" => inner.justify_center(),
            "right" => inner.justify_end(),
            _ => inner,
        };
        // 並べ替えの印は列名の幅を取らない（下線と右下の小さな ▲▼・番号。LotScope の見出しと同じ。幅を詰めても列名が残る）
        let badge = mark.map(|(i, d, n)| {
            let arrow = if d == 1 { "▲" } else { "▼" };
            let txt = if n > 1 { format!("{arrow}{}", i + 1) } else { arrow.to_string() };
            div()
                .absolute()
                .right(px(self.look.pad.max(6.)))
                .bottom(px(2.))
                .text_size(u(fs::XS))
                .line_height(px(12.))
                .text_color(rgb(SORTED))
                .child(txt)
        });
        div()
            .id(SharedString::from(format!("th:{c}")))
            .group("th")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w(px(w))
            .h_full()
            .pl(px(self.look.pad))
            .pr(px(self.look.pad + 4.))
            .bg(rgb(bg))
            .hover(|s| s.bg(rgb(if lotc { 0x174a8c } else { TH_HOVER })))
            .text_color(rgb(pal::PANE))
            .font_weight(FontWeight::BOLD)
            .text_size(u(12.5))
            .border_b_1()
            .border_color(rgb(0xeef0f3))
            .cursor_pointer()
            .tooltip(tip(tipx))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| this.click_head(&cc, e.modifiers().shift, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.menu = Some(HeadMenu { col: cc2.clone(), at: e.position });
                    cx.notify();
                }),
            )
            .on_drag(DragCol { cols: vec![c.to_string()], label: label.clone(), from_panel: false }, |d, _, _, cx| {
                cx.new(|_| DragLabel(d.label.clone().into()))
            })
            .drag_over::<DragCol>(|s, d, _, _| if d.from_panel { s } else { s.border_l_2().border_color(rgb(SORTED)) })
            .on_drop(cx.listener(move |this, d: &DragCol, _, cx| this.drop_on_head(d, &cc3, cx)))
            // 掴める手がかり（見出しにマウスを乗せると左端に ⠿）
            .child(
                div()
                    .absolute()
                    .left(px(1.))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .text_size(u(11.))
                    .text_color(rgba(0xffffff8c))
                    .invisible()
                    .group_hover("th", |s| s.visible())
                    .child("⠿"),
            )
            .when(sorted.is_some(), |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(3.)).bg(rgb(SORTED))))
            .child(inner)
            .children(badge)
            // 取っ手で幅（ダブルクリックで自動）
            .child(
                div()
                    .id(SharedString::from(format!("grip:{c}")))
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(px(8.))
                    .h_full()
                    .when(!locked, |d| d.cursor_col_resize())
                    .when(locked, |d| d.cursor_not_allowed())
                    .tooltip(tip(if locked {
                        "この列は幅を固定しています（表示列で解けます）"
                    } else {
                        "ドラッグで列幅を調整（ダブルクリックで自動）"
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.start_resize(&cc4, f32::from(e.position.x), w, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if e.click_count() >= 2 {
                            this.auto_width(&cc5, cx);
                        }
                    }))
                    .child(
                        div()
                            .absolute()
                            .top(gpui::relative(0.22))
                            .bottom(gpui::relative(0.22))
                            .right(px(3.))
                            .w(px(2.))
                            .rounded(px(1.))
                            .bg(rgba(if locked { 0xffffff1a } else { 0xffffff47 }))
                            .hover(|s| s.bg(rgb(SORTED))),
                    ),
            )
            .into_any_element()
    }

    /// 1 行（g: まとめているときの飾り〈帯・字下げ・面・切れ目の線〉）。
    fn render_row(&self, i: usize, r: &Arc<Row>, grid: &Grid, g: Option<&arrange::Ent>, cx: &mut Context<Self>) -> AnyElement {
        let Grid { t, cols, widths, aligns, tints, sx } = *grid;
        let f = self.look.freeze.min(cols.len());
        let fw: f32 = widths[..f].iter().sum();
        // 行の縞・指を乗せた色は表の幅まで（右の空きまで縞を伸ばさない。LotScope と同じ）
        let row_w = (widths.iter().sum::<f32>() - sx).max(fw);
        let (ov, lines) = (self.look.overflow, self.view.as_ref().map_or(1, |v| v.lines));
        // まとめているときは、いちばん上の段のまとまりごとに交互の帯（行ごとの縞は使わない）
        let base = match g {
            Some(e) => {
                if e.alt {
                    pal::SURFACE_2
                } else {
                    pal::PANE
                }
            }
            None if i % 2 == 1 => ODD,
            None => pal::PANE,
        };
        let lv: &[String] = self.view.as_ref().map_or(&[], |v| v.lv.as_slice());
        let mut rest = div().absolute().top_0().left(px(fw - sx)).flex().h_full();
        let mut frozen = div().absolute().top_0().left_0().flex().h_full().bg(rgb(base)).group_hover("lrow", |s| s.bg(rgb(pal::ACCBG)));
        for (j, c) in cols.iter().enumerate() {
            let wait = !r.vals.contains_key(c) && self.by_name.contains_key(c) && *c != self.lot_col;
            let x: Cell = if wait { Cell { raw: String::new(), text: "…".into(), color: "" } } else { t.cell(c, r) };
            let mut td = div()
                .id(j)
                .flex_none()
                .w(px(widths[j]))
                .h_full()
                .flex()
                .when(ov != Overflow::Wrap, |d| d.items_center())
                .when(ov == Overflow::Wrap, |d| d.items_start().py(px(self.look.row_pad())))
                .px(px(self.look.pad))
                .border_b_1()
                .border_color(rgb(pal::LINE2));
            if let Some(hex) = tints[j] {
                td = td.bg(mix(hex, 0.14));
            }
            // まとめているとき: 先頭の列の字下げと左の細い線（この見出しの下）・まとまりの最後の線・段の列の面
            let deco = g.and_then(|e| lv.iter().position(|x| x == c).and_then(|d| e.deco.get(d).copied()));
            if let Some(e) = g {
                if j == 0 && e.ind > 0 {
                    td = td
                        .pl(px(self.look.pad + e.ind as f32 * group::IND + 4.))
                        .relative()
                        .child(group::ind_bar(e.ind - 1, group::CHILD_BAR));
                }
                if e.last {
                    td = td.border_color(rgb(group::LAST_LINE));
                }
            }
            if let Some(arrange::Deco::Rep(d) | arrange::Deco::Top { depth: d, .. }) = deco {
                td = td.bg(rgb(group::blk(d))).border_color(rgb(group::blk(d)));
            }
            // 入り切らない字: 「…」で切る・記号なしで切る・折り返す（表の見せ方）
            let mut txt = div().w_full().line_height(px(LINE_H));
            txt = match ov {
                Overflow::Ellipsis => txt.truncate(),
                Overflow::Clip => txt.overflow_hidden().whitespace_nowrap(),
                Overflow::Wrap => txt.overflow_hidden(),
            };
            txt = match aligns[j].0.as_str() {
                "right" => txt.text_right(),
                "center" => txt.text_center(),
                _ => txt,
            };
            txt = match x.color {
                "ok" => txt.text_color(rgb(pal::OK)).font_weight(FontWeight::BOLD),
                "ng" => txt.text_color(rgb(pal::NG)).font_weight(FontWeight::BOLD),
                "warn" => txt.text_color(rgb(pal::WARN_INK)).font_weight(FontWeight::BOLD),
                "muted" => txt.text_color(rgb(pal::SUB)),
                _ if wait => txt.text_color(rgb(pal::SUB)),
                _ => txt,
            };
            if *c == self.lot_col {
                txt = txt.font_weight(FontWeight::BOLD);
                // 品質異常: ロット番号を押すと計算へ取り込み（LotScope と同じ。青字・下線で押せると分かる）
                if self.qs.is_some() && !x.text.is_empty() {
                    txt = txt.text_color(rgb(pal::ACC)).underline();
                    let path = r.path.clone();
                    td = td.cursor_pointer().on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.open_lot(&path, w, cx);
                    }));
                }
            }
            // フィルタの件数: 押すと、その条件で絞ってロットを開く（1 件以上のときだけ）
            if self.by_name.get(c).is_some_and(|s| s.file == "@filter") && x.text.parse::<f64>().is_ok_and(|n| n > 0.0) {
                txt = txt.text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD).underline();
                let (path, c) = (r.path.clone(), c.clone());
                td = td.cursor_pointer().on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.open_with_filter(&path, &c, w, cx);
                }));
            }
            let mut body = x.text.clone();
            if j == 0 && r.error.is_some() {
                body.push_str(" （読めません）");
            }
            if !x.raw.is_empty() {
                td = td.tooltip(tip(if j == 0 { r.error.clone().map(|e| format!("{}\n{e}", x.raw)).unwrap_or(x.raw) } else { x.raw }));
            }
            let td = match deco {
                // 繰り返しを省いた値: 字は見せない（行に指を乗せると薄く出る。探させない）
                Some(arrange::Deco::Rep(_)) => {
                    td.child(txt.text_color(gpui::transparent_black()).group_hover("lrow", |s| s.text_color(rgb(pal::FAINT))).child(body))
                }
                // 面の始まり: 値を太字で 1 回だけ、横に件数（空欄のまとまりは「（空欄）」）
                Some(arrange::Deco::Top { len, empty, .. }) => {
                    let txt = if empty {
                        txt.text_color(rgb(pal::FAINT)).child("（空欄）")
                    } else {
                        txt.font_weight(FontWeight::EXTRA_BOLD).text_color(rgb(pal::TXT)).child(body)
                    };
                    td.child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .min_w_0()
                            .child(div().flex_shrink(1.).min_w(u(24.)).overflow_hidden().child(txt))
                            .children(
                                (len > 1).then(|| group::count_pill(format!("{len}件"), "この値が続く行（読んである行の中）").ml(u(6.))),
                            ),
                    )
                }
                _ => td.child(txt.child(body)),
            };
            if j < f {
                frozen = frozen.child(td);
            } else {
                rest = rest.child(td);
            }
        }
        let path = r.path.clone();
        div()
            .id(SharedString::from(format!("lr:{}", r.path)))
            .group("lrow")
            .relative()
            .h(px(self.look.row_h(lines)))
            .w(px(row_w))
            .overflow_hidden()
            .bg(rgb(base))
            .hover(|s| s.bg(rgb(pal::ACCBG)))
            .text_size(u(fs::MD))
            .tooltip(tip(if self.qs.is_some() {
                "ダブルクリックでこのロット番号の転写・ピッチ計算へ（LotDsp から取り込む）"
            } else {
                "ダブルクリックでこのロットの画像を開く"
            }))
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                if e.click_count() >= 2 {
                    this.open_lot(&path, w, cx);
                }
            }))
            .child(rest)
            .child(frozen.when(f > 0, |d| {
                d.shadow(vec![gpui::BoxShadow {
                    color: rgb(pal::LINE).into(),
                    offset: point(px(1.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            }))
            // 見出しを付けないときの、まとまりの切れ目の線（上の段ほど濃い）
            .children(g.and_then(|e| e.gb).map(group::cut_line))
            .into_any_element()
    }

    fn render_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.table();
        let m = self.menu.as_ref()?;
        let c = m.col.clone();
        let l = t.l.clone();
        let lotc = c == self.lot_col;
        let mode = if l.locks.contains(&c) {
            "固定（動かさない）"
        } else if l.width(&c).is_some() {
            "手で決めた幅"
        } else {
            "内容に合わせる（自動）"
        };
        let hidden: Vec<String> = t.ordered(&t.all_columns(), &self.lot_col).into_iter().filter(|k| l.hidden.contains(k)).collect();
        let cur = self.st.tints.get(&self.tgt).and_then(|m| m.get(&c)).cloned();
        let ntint = self.st.tints.get(&self.tgt).map(|m| m.len()).unwrap_or(0);
        let item = |id: String, label: String, act: String, on: bool, cx: &mut Context<Self>| {
            let cc = c.clone();
            div()
                .id(SharedString::from(id))
                .px(u(12.))
                .py(u(4.))
                .text_size(u(fs::MD))
                .whitespace_nowrap()
                .when(on, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(pal::ACCBG)))
                        .on_click(cx.listener(move |this, _, _, cx| this.head_menu_act(&act, &cc, cx)))
                })
                .when(!on, |d| d.text_color(rgb(pal::FAINT)))
                .child(label)
                .into_any_element()
        };
        let cap = |s: String| {
            div().px(u(12.)).pt(u(6.)).pb(u(2.)).text_size(u(fs::XS)).text_color(rgb(pal::SUB)).font_weight(FontWeight::BOLD).child(s)
        };
        let mut body = div()
            .id("lvColMenu")
            .occlude()
            .flex()
            .flex_col()
            .min_w(u(240.))
            .py(u(4.))
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .px(u(12.))
                    .py(u(4.))
                    .font_weight(FontWeight::BOLD)
                    .border_b_1()
                    .border_color(rgb(pal::LINE2))
                    .child(t.label(&c).to_string()),
            )
            .when(self.qs.is_some(), |d| {
                d.child(item("cm-qvalues".into(), "この列の値で絞る…".into(), "qvalues".into(), true, cx))
                    .child(item("cm-qbuild".into(), "この列で条件を作る…".into(), "qbuild".into(), true, cx))
                    .child(div().h(px(1.)).my(u(4.)).bg(rgb(pal::LINE2)))
            })
            .child(item(
                "cm-hide".into(),
                if lotc { "この列を隠す（ロット番号の列は隠せません）".into() } else { "この列を隠す".into() },
                "hide".into(),
                !lotc,
                cx,
            ))
            .child({
                // この列でまとめる（いまの段の下に足す）・外す（LotScope の見出しの右クリックと同じ）
                let n = self.levels_in(&t).len();
                if self.arr.levels.iter().any(|x| x.column == c) {
                    item("cm-ungroup".into(), "この列のまとめを外す".into(), "ungroup".into(), true, cx)
                } else {
                    item("cm-group".into(), format!("この列でまとめる（{}段目に足す）", n + 1), "group".into(), n < arrange::MAX_LEVELS, cx)
                }
            })
            .child(cap(format!("幅: {mode}")))
            .child(item("cm-auto".into(), "幅を内容に合わせる（自動）".into(), "auto".into(), true, cx))
            .child(item(
                "cm-lock".into(),
                if l.locks.contains(&c) { "幅の固定を解く".into() } else { "いまの幅で固定する".into() },
                "lock".into(),
                true,
                cx,
            ))
            .child(cap(format!(
                "色: {}　この端末だけ・一時的（列を動かすときの目印）",
                cur.as_ref().and_then(|k| TINTS.iter().find(|x| x.0 == k)).map(|x| x.1).unwrap_or("なし")
            )));
        let mut tints = div().flex().flex_wrap().gap(u(4.)).px(u(12.)).py(u(4.)).max_w(u(260.));
        for (k, name, hex, mean) in TINTS {
            let (cc, act) = (c.clone(), format!("tint:{k}"));
            let on = cur.as_deref() == Some(k);
            tints = tints.child(
                div()
                    .id(SharedString::from(format!("tint:{k}")))
                    .size(u(20.))
                    .rounded(u(4.))
                    .bg(rgb(hex))
                    .border_2()
                    .border_color(if on { rgb(pal::TXT) } else { rgb(pal::PANE) })
                    .cursor_pointer()
                    .tooltip(tip(format!("{name} — {mean}")))
                    .on_click(cx.listener(move |this, _, _, cx| this.head_menu_act(&act, &cc, cx))),
            );
        }
        body = body.child(tints);
        if cur.is_some() {
            body = body.child(item("cm-untint".into(), "この列の色を外す".into(), "untint".into(), true, cx));
        }
        if ntint > 0 {
            body = body.child(item("cm-untintall".into(), format!("すべての色を外す（{ntint}列）"), "untintAll".into(), true, cx));
        }
        if !hidden.is_empty() {
            body = body.child(cap(format!("隠している列（{}）", hidden.len())));
            for (i, k) in hidden.iter().take(10).enumerate() {
                body = body.child(item(format!("cm-show{i}"), format!("「{}」を出す", t.label(k)), format!("show:{k}"), true, cx));
            }
            if hidden.len() > 10 {
                body = body.child(
                    div()
                        .px(u(12.))
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::SUB))
                        .child(format!("ほか{}件は「表示列」から", hidden.len() - 10)),
                );
            }
            body = body.child(item("cm-showall".into(), "すべての列を表示".into(), "showAll".into(), true, cx));
        }
        body = body.child(div().h(px(1.)).my(u(4.)).bg(rgb(pal::LINE2))).child(item(
            "cm-panel".into(),
            "表示列の設定を開く…".into(),
            "panel".into(),
            true,
            cx,
        ));
        Some(deferred(anchored().position(m.at).snap_to_window_with_margin(px(8.)).child(body)).with_priority(2).into_any_element())
    }

    fn render_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // 新しいルールの名前を聞く窓: 欄は window が要るので、描くときに作る
        if let Some(a) = &mut self.ask {
            let named = a.buttons.iter().find_map(|b| match &b.2 {
                Act::NewRule(_) => Some(("ルールの名前", String::new())),
                Act::NewCol(_) => Some(("列の名前", "計算列".to_string())),
                Act::QSaveView(init) => Some(("見方の名前", init.clone())),
                _ => None,
            });
            if let (None, Some((ph, init))) = (&a.input, named) {
                let e = cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(init));
                e.update(cx, |s, cx| s.focus(window, cx));
                a.input = Some(e);
            }
        }
        let a = self.ask.as_ref()?;
        let mut acts = div().flex().flex_col().gap(u(6.));
        for (i, (label, note, act, primary)) in a.buttons.iter().enumerate() {
            let act = act.clone();
            let b = if *primary { btn_primary(("ask", i), label.clone()) } else { btn(("ask", i), label.clone()) };
            acts = acts.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(b.min_w(u(150.)).justify_center().on_click(cx.listener(move |this, _, w, cx| this.ask_act(act.clone(), w, cx))))
                    .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(note.clone())),
            );
        }
        let mut body = div().flex().flex_col().gap(u(10.)).p(u(16.)).w(u(460.));
        for l in &a.lines {
            body = body.child(div().text_size(u(fs::MD)).child(l.clone()));
        }
        if let Some(inp) = &a.input {
            body = body.child(Input::new(inp));
        }
        body = body.child(acts);
        let card = crate::widgets::dialog_frame(
            a.title.clone(),
            "",
            vec![],
            crate::widgets::close_x("askX").on_click(cx.listener(|this, _, _, cx| {
                this.ask = None;
                cx.notify();
            })),
            body,
        );
        Some(overlay("ask", card, 4, window, cx))
    }
}

/// 全面の暗い幕の上に真ん中寄せで出す（表示列・作り方・尋ねる窓。Esc で閉じる）。
fn overlay(id: &'static str, card: impl IntoElement, prio: usize, window: &mut Window, cx: &mut Context<LotTable>) -> AnyElement {
    let vs = window.viewport_size();
    deferred(
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .id(id)
                .key_context("LotTableOverlay")
                .on_action(cx.listener(LotTable::close_overlay))
                .occlude()
                .w(vs.width)
                .h(vs.height)
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0f172a59))
                .child(card),
        ),
    )
    .with_priority(prio)
    .into_any_element()
}

/// 色を白に混ぜる（列の色の淡い地。版 4.14 の color-mix(in srgb, 色 14%, #fff)）。
fn mix(hex: u32, k: f32) -> Hsla {
    let ch = |s: u32| {
        let c = ((hex >> s) & 0xff) as f32;
        (c * k + 255. * (1. - k)).round() as u32
    };
    rgb((ch(16) << 16) | (ch(8) << 8) | ch(0)).into()
}

/// 数を数として比べる字の並べ方（Intl.Collator の numeric: true に当たる）。
/// 並べ替えの値（数に読めれば数・見えている字）。
pub(super) type SortVal = (Option<f64>, String);

pub(super) fn sort_val(t: &Table, c: &str, r: &Row) -> SortVal {
    let x = t.cell(c, r);
    let n = columns::js_number(&x.raw.replace(',', "")).filter(|n| n.is_finite() && !formula::js_trim(&x.raw).is_empty());
    (n, x.text)
}

/// 並べ替えの比べ方（数どうしは数で、ほかは自然な字の順。空欄はどちらの向きでも最後）。
pub(super) fn sort_cmp(x: &SortVal, y: &SortVal, desc: bool) -> std::cmp::Ordering {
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

fn dir_label(name: &str) -> String {
    let b: Vec<&str> = name.split('_').collect();
    let num = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if b.len() == 3 && b[0].len() == 4 && b[1].len() == 2 && b[2].len() == 2 && b.iter().all(|s| num(s)) {
        let (y, m, d) = (b[0].parse().unwrap_or(2000), b[1].parse().unwrap_or(1), b[2].parse().unwrap_or(1));
        let wd =
            chrono::NaiveDate::from_ymd_opt(y, m, d).map(|x| chrono::Datelike::weekday(&x).num_days_from_sunday() as usize).unwrap_or(0);
        return format!("{}/{} ({})", b[1], b[2], ["日", "月", "火", "水", "木", "金", "土"][wd]);
    }
    if b.len() == 2 && b[0].len() == 4 && b[1].len() == 2 && b.iter().all(|s| num(s)) {
        return format!("{}/{}", b[0], b[1]);
    }
    name.to_string()
}

impl Render for LotTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.look = crate::prefs::pref::<Look>(cx, LOOK_KEY).unwrap_or_default().clean();
        self.read_arrange(cx);
        let grid = self.render_grid(window, cx);
        // 傾向（グラフ）: 表と同じ範囲のロットで描く
        let scope = self.scope.clone().filter(|_| !self.lots.is_empty());
        let chart: Option<AnyElement> = match self.look_as {
            LookAs::Table => None,
            LookAs::Trend => self.trend.clone().map(|t| {
                if let Some(s) = &scope {
                    t.update(cx, |t, cx| t.show(s, &self.lots, cx));
                }
                t.into_any_element()
            }),
            LookAs::Pos => self.pos.clone().map(|t| {
                if let Some(s) = &scope {
                    t.update(cx, |t, cx| t.show(s, &self.lots, cx));
                }
                t.into_any_element()
            }),
        };
        let menu = self.render_menu(cx);
        let panel = self.render_panel(window, cx);
        let fx = self.render_fx(window, cx);
        let ask = self.render_ask(window, cx);
        let bar =
            if self.qs.is_some() { self.q_bar(window, cx).into_any_element() } else { self.render_bar(window, cx).into_any_element() };
        let qpop = self.q_pops(window, cx);
        let lpop = self.render_look(window, cx);
        div()
            .id("lotTable")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, w, cx| this.panel_key(e, w, cx)))
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(pal::PANE))
            .text_color(rgb(pal::TXT))
            .when(self.resize.is_some(), |d| d.cursor_col_resize())
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.resize.is_some() {
                    if e.dragging() {
                        this.move_resize(f32::from(e.position.x), cx);
                    } else {
                        this.end_resize(cx);
                    }
                }
            }))
            .on_drag_end(cx.listener(|this, _, _, cx| this.end_resize(cx)))
            .child(bar)
            .children(if chart.is_some() { None } else { self.render_progress() })
            .child(chart.unwrap_or_else(|| grid.into_any_element()))
            .children(menu)
            .children(panel)
            .children(fx)
            .children(ask)
            .children(qpop)
            .children(lpop)
    }
}

// ================================================================ 撮影の場面

fn table(cx: &mut App) -> Entity<LotTable> {
    crate::views::views(cx).lot_table
}

/// ロット表の窓に替え、開いているロットの日を範囲にする（木がまだ範囲を渡していなくても撮れるように）。
fn to_table(cx: &mut App) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Table, cx));
    let lot = model(cx).read(cx).lot.clone();
    if let Some(l) = lot {
        table(cx).update(cx, |t, cx| t.set_scope(Some(scope_of_lot(&l)), cx));
    }
}

fn quality_view(cx: &mut App) -> Entity<LotTable> {
    crate::views::views(cx).quality
}

/// 品質異常の表の i 列目の幅の取っ手（画面の上の位置）と、いま描いている幅。
/// 撮影の道具の `--probe drag` が、取っ手を押して引いて離す操作を本物の出来事で流して確かめるのに使う。
pub fn grip_probe(cx: &mut App, i: usize) -> Option<(Point<Pixels>, f32)> {
    let t = quality_view(cx);
    let t = t.read(cx);
    let v = t.view.as_ref()?;
    let w = *v.widths.get(i)?;
    let f = t.look.freeze.min(v.cols.len());
    let right: f32 = v.widths[..=i].iter().sum::<f32>() - if i < f { 0. } else { t.hs.x() };
    let o = t.head_at.get();
    Some((point(o.x + px(right - 4.), o.y + px(t.look.head_h() / 2.)), w))
}

/// 品質異常の窓に替え、読み終えた頃に f を呼ぶ（条件・小窓を出した場面）。
fn on_quality(cx: &mut App, f: fn(&mut LotTable, &mut Context<LotTable>)) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Quality, cx));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
        cx.update(|cx| quality_view(cx).update(cx, f));
    })
    .detach();
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "trend",
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Trend;
                    cx.notify();
                })
            },
            settle_ms: 3500,
        },
        Scene {
            name: "trend-day",
            // 作り物の 3 か月分（ロットの多いときの見え方。1 本に指を乗せる）
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Trend;
                    cx.notify();
                });
                cx.spawn(async |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(2500)).await;
                    cx.update(|cx| {
                        let t = table(cx).read(cx).trend.clone();
                        t.map(|t| t.update(cx, |t, cx| t.pretend(cx)))
                    });
                })
                .detach();
            },
            settle_ms: 4000,
        },
        // フィルタの件数の列を 2 つ出し、選びの小窓を開いた所
        Scene {
            name: "filter-cols",
            run: |_, cx| {
                for (id, name, field, op, v) in
                    [("s1", "面積 2mm² 以上", "area_mm", ">=", "2"), ("s2", "OS 側 500mm まで", "x_mm", "<=", "600")]
                {
                    let f = json!({"id": id, "name": name, "all": true, "conds": [{"field": field, "op": op, "v": v}]});
                    api(cx).send(cx, "POST", "/api/filters", json!({"scope": "mine", "filter": f})).detach();
                }
                to_table(cx);
                cx.spawn(async |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            for c in t.filter_cols().into_iter().take(2) {
                                t.toggle_filter_col(&c, cx);
                            }
                            t.fcols_open = true;
                            cx.notify();
                        })
                    });
                })
                .detach();
            },
            settle_ms: 3500,
        },
        Scene {
            name: "pos",
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Pos;
                    cx.notify();
                })
            },
            settle_ms: 3500,
        },
        Scene {
            name: "pos-many",
            // 作り物の 48 ロット（続いた筋が 3 本。1 つに指を乗せる）
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Pos;
                    cx.notify();
                });
                cx.spawn(async |cx| {
                    for ms in [2500, 200] {
                        // 2 度目は、1 度目で決まった割り付けの上に指を乗せる
                        cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
                        cx.update(|cx| {
                            let t = table(cx).read(cx).pos.clone();
                            t.map(|t| t.update(cx, |t, cx| t.pretend(cx)))
                        });
                    }
                })
                .detach();
            },
            settle_ms: 4000,
        },
        Scene { name: "quality", run: |_, cx| on_quality(cx, |_, _| {}), settle_ms: 1800 },
        Scene { name: "quality-look", run: |_, cx| on_quality(cx, |t, cx| t.toggle_look(cx)), settle_ms: 2000 },
        Scene {
            name: "quality-tight",
            // 最も詰める（余白 1・記号なしで切る）＋ いちばん詰める行間
            run: |_, cx| {
                on_quality(cx, |t, cx| t.put_look(Look { pad: 1., overflow: Overflow::Clip, freeze: 1, gap: 1 }, cx));
            },
            settle_ms: 2000,
        },
        Scene {
            name: "quality-tight-look",
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    t.put_look(Look { pad: 4., overflow: Overflow::Ellipsis, freeze: 2, gap: 2 }, cx);
                    t.toggle_look(cx);
                });
            },
            settle_ms: 2200,
        },
        Scene {
            name: "quality-drag",
            // 3 列目（品種）の幅の取っ手を掴んで右へ 60px 引いている途中
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    let Some((c, w)) = t.view.as_ref().and_then(|v| Some((v.cols.get(2)?.clone(), *v.widths.get(2)?))) else { return };
                    t.start_resize(&c, 0., w, cx);
                    t.move_resize(60., cx);
                });
            },
            settle_ms: 2000,
        },
        Scene {
            name: "quality-headmenu",
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    let Some(c) = t.view.as_ref().and_then(|v| v.cols.get(2).cloned()) else { return };
                    t.menu = Some(HeadMenu { col: c, at: point(px(190.), px(230.)) });
                    cx.notify();
                });
            },
            settle_ms: 2000,
        },
        Scene { name: "quality-group", run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, false, false, false, cx)), settle_ms: 2600 },
        Scene {
            name: "quality-group-merge",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(false, true, false, false, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-both",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, true, false, false, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-shut",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, false, true, false, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-look",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, false, false, true, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-menu",
            // 見出しの右クリック（この列でまとめる）
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    let Some(c) = t.view.as_ref().and_then(|v| v.cols.get(1).cloned()) else { return };
                    t.menu = Some(HeadMenu { col: c, at: point(px(140.), px(230.)) });
                    cx.notify();
                });
            },
            settle_ms: 2000,
        },
        Scene {
            name: "lot-group",
            // ロット表を 2 列目の値でまとめた（見出し行）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            let c = t.shown_cols().get(1).cloned().unwrap_or_default();
                            t.group_by(&c, true, cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2500,
        },
        Scene { name: "quality-filtered", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("filtered", cx)), settle_ms: 2400 },
        Scene { name: "quality-cond", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("cond", cx)), settle_ms: 2400 },
        Scene { name: "quality-build", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("build", cx)), settle_ms: 2000 },
        Scene { name: "quality-adhoc", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("adhoc", cx)), settle_ms: 2200 },
        Scene { name: "quality-values", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("values", cx)), settle_ms: 2200 },
        Scene { name: "quality-wild", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("wild", cx)), settle_ms: 2200 },
        Scene { name: "quality-preset", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("preset", cx)), settle_ms: 2200 },
        Scene { name: "quality-modal", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("modal", cx)), settle_ms: 2200 },
        Scene { name: "quality-empty", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("empty", cx)), settle_ms: 2200 },
        Scene { name: "lot-table", run: |_, cx| to_table(cx), settle_ms: 1500 },
        Scene {
            name: "lot-table-full",
            // すべての列を出し、2 列目で並べ替えた（横に送れる幅・並べ替えの印）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.st.patch(&t.tgt, &["hidden"], |l| l.hidden.clear());
                            let c = t.shown_cols().get(1).cloned().unwrap_or_default();
                            t.sort = (c, -1);
                            t.rerender(cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2500,
        },
        Scene {
            name: "list-cfg",
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| table(cx).update(cx, |t, cx| t.open_cols(cx)));
                })
                .detach();
            },
            settle_ms: 2200,
        },
        Scene {
            name: "lot-table-menu",
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            let c = t.shown_cols().get(2).cloned().unwrap_or_default();
                            t.menu = Some(HeadMenu { col: c, at: point(px(700.), px(150.)) });
                            cx.notify();
                        })
                    });
                })
                .detach();
            },
            settle_ms: 1800,
        },
        Scene {
            name: "list-fx",
            // 作った列の作り方の窓（式を書く・部品から作る）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.open_panel(cx);
                            t.add_calc("板厚×幅", "round([板厚] * [板幅], 1)", None, None, cx);
                            t.open_formula("板厚×幅", cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2200,
        },
        Scene {
            name: "list-fx-saved",
            // 作った列の作り方の窓（≡ 保存したルール）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.open_panel(cx);
                            t.demo_saved_rules(cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2200,
        },
        Scene {
            name: "list-rule",
            // 読み替えルールの窓（組み立てる）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.open_panel(cx);
                            t.demo_rule(cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2200,
        },
    ]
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
        assert_eq!(mix(0x000000, 0.14), rgb(0xdbdbdb).into());
    }
}
