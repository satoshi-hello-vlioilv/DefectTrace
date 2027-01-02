//! 転写・ピッチ計算（LotScope の「ロット検索」と「入力＋転写計算」「入力＋ピッチ計算」を移した物。3D の「計算の考え方」は移さない）。
//!
//! 中身は dt_core（/api/lotdsp/… でロットの工程を LotDsp から取り込み、/api/calc で計算する）。ここは画面だけ:
//! - 状態と問い合わせ・外から呼ぶ口（このファイル）
//! - 部品（どれも `CalcView` の pub な関数で、置き場に依らない）:
//!   検索の帯 `search_el`（search.rs）・基本情報 `basic_el`・解析条件 `conditions_el`・結果 `summary_el`（panels.rs）・
//!   表の上の帯 `toolbar_el`・工程の表 `table_el`（table.rs）・起点の 2D `origins_el`（origins.rs）
//! - 決まり（列の定義・行の読み・書式・CSV。試験つき）: data.rs
//!
//! 既定の置き場は、見出しの帯の窓の切り替え「転写・ピッチ計算」（shell の tabs。`Mode::Calc`）。左に番号の段
//! ① ロットを引く → ② 何のロットか → ③ 解析条件 → ④ 結果（steps.rs）、
//! 右に 表の帯 → 表 → 起点（見る順）。

mod ahead;
mod cands;
pub mod data;
mod fit;
pub mod link;
mod origins;
mod panels;
mod pitch;
pub mod rolls;
mod search;
mod steps;
mod table;

pub use ahead::AheadState;
pub use data::CalcMode;
pub use link::{go_calc, Link, SoilCand};

use crate::api::{api, q, Res};
use crate::model::{model, Mode, ModelEvent};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::views::Scene;
use data::Row;
use dt_core::text::num_text;
use gpui::prelude::*;
use gpui::{div, rgb, App, AppContext, Context, Entity, Focusable, ScrollHandle, Task, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// 検索の様子。
#[derive(Clone, Debug, PartialEq)]
pub enum Search {
    /// 何もしていない
    Idle,
    /// 引いている（ロット・LotDsp の窓で読むか・始めた時・いまの段・使い回したか・道 api|direct）
    Busy { lot: String, window: bool, t0: Instant, stage: String, reused: bool, route: String, cancelling: bool },
    /// 読めなかった（kind は中身の言葉: invalid・busy・cancelled・login …）
    Failed { lot: String, kind: String, message: String, login_window: bool },
}

pub struct CalcView {
    // ---- 検索
    query: Entity<InputState>,
    search: Search,
    /// 取り込みの知らせ（知らせ・どの道で・時刻）と、中身を開いているか
    report: Option<(Value, String, String)>,
    report_open: bool,
    /// 基本情報の全部の項目を開いているか（既定は要約だけ）
    basic_open: bool,
    /// 取り込みの道（HTML のファイル・貼り付け）を開いているか
    import_open: bool,
    // ---- ロット
    /// 取り込んだロットの項目（processes を除く）
    lot: Option<Map<String, Value>>,
    rows: Vec<Row>,
    // ---- 条件
    found: Option<String>,
    found_manual: bool,
    found_open: bool,
    pitch: Entity<InputState>,
    soil_a: Entity<InputState>,
    soil_b: Entity<InputState>,
    tol: Entity<InputState>,
    /// 汚れ位置 A・B をどこから入れたか（出どころの字・入れた A の字・入れた B の字）。欄の字が入れたときのままの間だけ、
    /// A/B の欄の下に出す（手で直したら出さない）
    soil_src: Option<(String, String, String)>,
    /// /api/calc/masters の答え
    masters: Option<Value>,
    // ---- 検査データとの結び付け（link.rs）
    link: Link,
    /// 結び付けたロットの汚れ位置の候補（検査計の転写候補）
    cands: Vec<SoilCand>,
    link_task: Option<Task<()>>,
    cands_task: Option<Task<()>>,
    /// 候補の画像の一致率を聞いている
    rate_task: Option<Task<()>>,
    /// 下部の帯の頁（0 から）・帯の幅（入る枚数を決める。測る）
    dock_page: usize,
    dock_w: std::rc::Rc<std::cell::Cell<f32>>,
    // ---- 答え
    result: Option<Value>,
    calc_err: Option<String>,
    calc_seq: u64,
    /// ロールマスタとの比較（ロットがあれば計算の答えの物・無ければ発見ピッチだけで比べた物）
    compare: Option<std::sync::Arc<rolls::Compare>>,
    /// 比べている工程か設備（None は、まだ選んでいない）・並び（登録の順か、差の小さい順か）・表の送り
    roll_sel: Option<rolls::Sel>,
    rolls_line: bool,
    rolls_y: ScrollHandle,
    list_y: ScrollHandle,
    rolls_w: std::rc::Rc<std::cell::Cell<f32>>,
    /// 点検から来たロール（表の行に印を付ける）
    roll_mark: Option<usize>,

    // ---- 見方
    mode: CalcMode,
    cols_ov: HashMap<CalcMode, Map<String, Value>>,
    col_menu: bool,
    // ---- その場で直す
    editor: Entity<InputState>,
    editing: Option<(usize, &'static str)>,
    edit_err: Option<String>,
    menu: Option<(usize, &'static str)>,
    // ---- 段（steps.rs）: 押して開いた段（① ② の要約を開く。ロットを取り込み直すと閉じる）
    steps_open: [bool; 5],
    // ---- 送り（左の欄・右の中身・表の横）
    left_y: ScrollHandle,
    body_y: ScrollHandle,
    tbl_x: ScrollHandle,
    /// 表の欄の幅（描いたときに測る。列の幅をこれに合わせる）
    tbl_w: std::rc::Rc<std::cell::Cell<f32>>,
    ruler: crate::widgets::Ruler,
    // ---- 先取り（ahead.rs）
    ahead: ahead::Ahead,
    /// 先取りで入れたときの表（手を付けていなければ同じ。利用者が引いたロットは None）
    untouched: Option<Vec<Row>>,
    win: gpui::AnyWindowHandle,
    // ---- 裏の仕事
    ahead_task: Option<Task<()>>,
    search_task: Option<Task<()>>,
    poll_task: Option<Task<()>>,
    calc_task: Option<Task<()>>,
    other_task: Option<Task<()>>,
}

fn cols_key(m: CalcMode) -> String {
    format!("calcCols.{}", m.key())
}

impl CalcView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |v: &str, ph: &str, window: &mut Window, cx: &mut Context<Self>| {
            let (v, ph) = (v.to_string(), ph.to_string());
            cx.new(|cx| InputState::new(window, cx).default_value(v).placeholder(ph))
        };
        let query = input("", "ロット番号（例: L7150C0）", window, cx);
        let pitch = input("610", "", window, cx);
        let soil_a = input("", "未入力", window, cx);
        let soil_b = input("", "未入力", window, cx);
        let tol = input("5", "", window, cx);
        let editor = input("", "", window, cx);
        cx.subscribe_in(&query, window, |me, _, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::PressEnter { .. } => me.search(false, cx),
                // 引いている間は、欄の番号で「検索」を押せるかが変わる
                InputEvent::Change if me.busy() => cx.notify(),
                _ => {}
            }
        })
        .detach();
        for e in [&pitch, &soil_a, &soil_b, &tol] {
            cx.subscribe_in(e, window, |me, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    me.schedule_recalc(cx);
                }
            })
            .detach();
        }
        cx.subscribe_in(&editor, window, |me, e, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                let t = e.read(cx).value().to_string();
                me.edit_changed(&t, cx);
            }
            InputEvent::PressEnter { .. } => me.edit_next(window, cx),
            InputEvent::Blur => {
                // 同じ欄を別の行へ移したときは閉じない（移した先で開いている）
                if !e.read(cx).focus_handle(cx).is_focused(window) {
                    me.finish_edit(cx);
                }
            }
            _ => {}
        })
        .detach();
        // 窓を開いたとき、検索欄が空で、開いているロットがあれば、そのロット番号を入れておく（思い出させない）
        cx.subscribe_in(&model(cx), window, |me, _, e: &ModelEvent, window, cx| {
            if matches!(e, ModelEvent::LotInfo) {
                // 開いているロットが、計算しているロットと同じロット番号になったら結び付ける
                me.relink(false, cx);
            }
            if matches!(e, ModelEvent::ViewChanged | ModelEvent::LotInfo) {
                if model(cx).read(cx).mode == Mode::Calc && me.query.read(cx).value().trim().is_empty() && me.lot.is_none() {
                    if let Some(no) = open_lot_no(cx) {
                        me.query.update(cx, |s, cx| s.set_value(no, window, cx));
                    }
                }
                // 開いているロットの工程を先に取っておく・計算の画面へ来たら使う
                me.ahead_look(window, cx);
                cx.notify();
            }
            if matches!(e, ModelEvent::LotOpened) {
                me.ahead_left(cx);
            }
        })
        .detach();
        let mut cols_ov = HashMap::new();
        for m in CalcMode::ALL {
            cols_ov.insert(m, pref::<Map<String, Value>>(cx, &cols_key(m)).unwrap_or_default());
        }
        let mode = CalcMode::from_key(&pref::<String>(cx, "calcView").unwrap_or_default());
        let mut me = CalcView {
            query,
            search: Search::Idle,
            report: None,
            report_open: false,
            basic_open: false,
            import_open: false,
            lot: None,
            rows: vec![],
            found: None,
            found_manual: false,
            found_open: false,
            pitch,
            soil_a,
            soil_b,
            soil_src: None,
            tol,
            masters: None,
            link: Link::None,
            cands: vec![],
            link_task: None,
            cands_task: None,
            rate_task: None,
            dock_page: 0,
            dock_w: Default::default(),
            result: None,
            calc_err: None,
            calc_seq: 0,
            compare: None,
            roll_sel: None,
            rolls_line: false,
            rolls_y: ScrollHandle::new(),
            list_y: ScrollHandle::new(),
            rolls_w: Default::default(),
            roll_mark: None,

            mode,
            cols_ov,
            col_menu: false,
            editor,
            editing: None,
            edit_err: None,
            menu: None,
            steps_open: [false; 5],
            left_y: ScrollHandle::new(),
            body_y: ScrollHandle::new(),
            tbl_x: ScrollHandle::new(),
            tbl_w: Default::default(),
            ruler: Default::default(),
            ahead: Default::default(),
            untouched: None,
            win: window.window_handle(),
            ahead_task: None,
            search_task: None,
            poll_task: None,
            calc_task: None,
            other_task: None,
        };
        me.load_masters(false, window, cx);
        me
    }

    // ================================================================ 外から呼ぶ口（置き場・つなぎ方を変えるときに使う）

    /// 見方を切り替える（転写・ピッチ）。
    pub fn set_mode(&mut self, m: CalcMode, cx: &mut Context<Self>) {
        if self.mode != m {
            self.mode = m;
            self.col_menu = false;
            set_pref(cx, "calcView", m.key());
            cx.notify();
        }
    }

    /// 計算の画面の様子（撮影の道具の `--probe ahead` が測る）: (取り込んだロット, 答えが出ているか, 汚れ位置 A の字, 読めなかった訳の種類)。
    pub fn probe(&self, cx: &App) -> (Option<String>, bool, String, Option<String>) {
        let kind = match &self.search {
            Search::Failed { kind, .. } => Some(kind.clone()),
            _ => None,
        };
        (self.lot_label().map(|l| l.0), self.result.is_some(), self.soil_a.read(cx).value().to_string(), kind)
    }

    /// 引いているロット番号（LotDsp から読んでいる間だけ）。
    pub fn busy_lot(&self) -> Option<String> {
        match &self.search {
            Search::Busy { lot, .. } => Some(lot.clone()),
            _ => None,
        }
    }

    /// 計算しているロット（ロットNo・どこから取り込んだか）。見出しの道筋に出す（開いているロットと混同しない）。
    pub fn lot_label(&self) -> Option<(String, String)> {
        let no = self.lot.as_ref().map(|l| data::text(l.get("lot_no"))).filter(|s| !s.is_empty())?;
        let via = self.report.as_ref().map(|r| r.1.clone()).unwrap_or_default();
        Some((no, via))
    }

    /// 汚れ位置 A・B（m）を入れて計算し直す（転写の見方へ）。出どころは消す（`set_soil_from` で付ける）。
    pub fn set_soil(&mut self, a: Option<f64>, b: Option<f64>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_soil_from(a, b, None, window, cx);
    }

    /// 汚れ位置 A・B（m）を、出どころ src（例「転写候補の組 500.00 → 502.50 m」）を付けて入れ、計算し直す（転写の見方へ）。
    pub fn set_soil_from(&mut self, a: Option<f64>, b: Option<f64>, src: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let t = |v: Option<f64>| v.map(num_text).unwrap_or_default();
        self.soil_src = src.map(|s| (s, t(a), t(b)));
        self.soil_a.update(cx, |s, cx| s.set_value(t(a), window, cx));
        self.soil_b.update(cx, |s, cx| s.set_value(t(b), window, cx));
        self.set_mode(CalcMode::Transfer, cx);
        self.schedule_recalc(cx);
    }

    /// 汚れ位置 A・B の出どころ（欄の字が入れたときのままなら。手で直したら None）。
    pub fn soil_source(&self, cx: &App) -> Option<String> {
        let (src, ta, tb) = self.soil_src.as_ref()?;
        soil_source_shown(ta, tb, &self.soil_a.read(cx).value(), &self.soil_b.read(cx).value()).then(|| src.clone())
    }

    /// 発見ピッチ（mm）を入れて計算し直す（ピッチの見方へ。ピッチ候補〈views/pitch.rs〉から）。
    pub fn set_found_pitch(&mut self, mm: f64, window: &mut Window, cx: &mut Context<Self>) {
        let t = num_text((mm * 1000.0).round() / 1000.0);
        self.pitch.update(cx, |s, cx| s.set_value(t, window, cx));
        self.set_mode(CalcMode::Pitch, cx);
        self.schedule_recalc(cx);
    }

    /// 発見設備を設備名で選ぶ（DefectTrace の検査の設備名から。実績のある工程のうち、その名前の最後の工程）。選べたら true。
    pub fn set_found_equipment(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        match self.row_of_equipment(name) {
            Some(i) => {
                self.found = Some(data::found_value(&self.rows[i]));
                self.found_manual = true;
                self.schedule_recalc(cx);
                cx.notify();
                true
            }
            None => false,
        }
    }

    /// 実績のある工程のうち、設備名 name の最後の行。
    fn row_of_equipment(&self, name: &str) -> Option<usize> {
        let want = data::norm(name);
        if want.is_empty() {
            return None;
        }
        self.rows.iter().rposition(|r| data::has_result(r) && data::norm(&data::text(r.get("equipment"))) == want)
    }

    /// 検索欄にロット番号を入れる（引くのは `search`）。
    pub fn set_lot_no(&mut self, lot_no: &str, window: &mut Window, cx: &mut Context<Self>) {
        let v = lot_no.trim().to_string();
        self.query.update(cx, |s, cx| s.set_value(v, window, cx));
        cx.notify();
    }

    /// 開いているロット（DefectTrace）のロット番号で引く。
    pub fn search_open_lot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(no) = open_lot_no(cx) {
            self.set_lot_no(&no, window, cx);
            self.search(false, cx);
        }
    }

    // ================================================================ 検索

    pub fn query_text(&self, cx: &App) -> String {
        self.query.read(cx).value().trim().to_uppercase()
    }

    /// 引いている間に、検索欄へ別のロット番号が入っているか（「検索」を押せば、そちらに替える）。
    fn other_query(&self, cx: &App) -> bool {
        let q = self.query_text(cx);
        !q.is_empty() && self.busy_lot().is_some_and(|b| dt_core::findlot::norm(&b) != dt_core::findlot::norm(&q))
    }

    pub fn busy(&self) -> bool {
        matches!(self.search, Search::Busy { .. })
    }

    /// 引いている間、表と結果に残っている前のロットのロットNo（引き終えると替わる。何も取り込んでいなければ None）。
    pub fn stale_lot(&self) -> Option<String> {
        if !self.busy() {
            return None;
        }
        self.lot_label().map(|l| l.0).or_else(|| self.lot.as_ref().map(|_| "（手入力）".into()))
    }

    /// 検索欄のロット番号で LotDsp から引く。login_window: LotDsp の窓で読む（ログインが要るとき。利用者がその窓でログインする）。
    pub fn search(&mut self, login_window: bool, cx: &mut Context<Self>) {
        let lot = self.query_text(cx);
        if let Search::Busy { window, .. } = &self.search {
            // 引いている間に別のロット番号を検索したら、そちらを引く（利用者がログインしている LotDsp の窓は閉じない）
            if *window || !self.other_query(cx) {
                return;
            }
            self.search = Search::Idle;
        }
        if lot.is_empty() {
            self.search =
                Search::Failed { lot, kind: "invalid".into(), message: "ロット番号が空です".into(), login_window: false };
            cx.notify();
            return;
        }
        self.import_open = false;
        self.ahead_task = None;
        self.ahead.accept();
        // 先に取ってあれば頼まずに使う（計算しているのと同じロットなら、読み直したいので頼む）
        let same = self.lot_label().is_some_and(|l| l.0.eq_ignore_ascii_case(&lot));
        if let Some((v, clock)) = self.ahead.hit(&lot).filter(|_| !login_window && !same) {
            self.on_found(Ok(v), &lot, "LotDsp", Some(clock), cx);
            return;
        }
        // 同じロットを取っている途中なら、その続きを待つ。別のロットなら先取りを止めて引く
        let join = !login_window && self.ahead.asking(&lot);
        if !join {
            self.stop_asking(cx);
        }
        self.begin(lot.clone(), login_window, cx);
        if !join {
            self.ask(&lot, login_window, cx);
        }
    }

    /// 引くのを止める（中身に頼む。答えは kind cancelled で戻る）。
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Search::Busy { cancelling, lot, .. } = &mut self.search {
            *cancelling = true;
            self.ahead.decline(lot);
            api(cx).send(cx, "POST", "/api/lotdsp/cancel", json!({})).detach();
            cx.notify();
        }
    }

    /// 保存した進度情報の画面（HTML）から取り込む（撮影の場面もこれで作る）。
    pub fn import_html(&mut self, html: String, lot_no: &str, cx: &mut Context<Self>) {
        let lot = lot_no.trim().to_uppercase();
        let t = api(cx).send(cx, "POST", "/api/lotdsp/import", json!({"html": html, "lot_no": lot}));
        self.search_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| me.on_found(r, &lot, "保存した画面", None, cx));
        }));
    }

    /// 答えを受け取る。clock: 前に取っておいた物なら、その時刻。
    fn on_found(&mut self, r: Res<Value>, lot: &str, via: &str, clock: Option<String>, cx: &mut Context<Self>) {
        self.poll_task = None;
        match r {
            Ok(v) if v["ok"] == true => {
                self.search = Search::Idle;
                self.import_open = false;
                let via = match data::text(v.get("route")).as_str() {
                    "api" => "LotDsp の API".to_string(),
                    "direct" if v["window"] == true => "LotDsp の窓".to_string(),
                    "direct" => "LotDsp（直接）".to_string(),
                    _ => via.to_string(),
                };
                self.apply_lot(&v["lot"], v["report"].clone(), via, clock, cx);
            }
            Ok(v) => {
                self.search = Search::Failed {
                    lot: lot.to_string(),
                    kind: data::text(v.get("kind")),
                    message: data::text(v.get("message")),
                    login_window: v["login_window"] == true,
                };
                // 引いている間に止めていた計算を、前のロットのまま今の条件でやり直す
                self.schedule_recalc(cx);
            }
            Err(e) => {
                self.search = Search::Failed { lot: lot.to_string(), kind: "network".into(), message: e, login_window: false };
                self.schedule_recalc(cx);
            }
        }
        // 読めなかったら、結び付けを計算しているロット（前のロット）に戻す（引こうとしたロットの候補を、別のロットに入れない）
        self.relink(false, cx);
        cx.notify();
    }

    /// 読めたロットを表と計算へ（どの道で読んでも同じ）。
    fn apply_lot(&mut self, lot: &Value, report: Value, via: String, clock: Option<String>, cx: &mut Context<Self>) {
        let procs = lot["processes"].as_array().cloned().unwrap_or_default();
        let mut info = lot.as_object().cloned().unwrap_or_default();
        info.remove("processes");
        self.rows = data::rows_of(&procs);
        self.untouched = None;
        self.lot = Some(info);
        self.result = None;
        self.calc_err = None;
        self.found = None;
        self.found_manual = false;
        self.editing = None;
        self.menu = None;
        self.report = Some((report, via, clock.unwrap_or_else(|| chrono::Local::now().format("%H:%M").to_string())));
        self.report_open = false;
        self.steps_open = [false; 5];
        // 作業日の範囲が分かったので、見つかっていなければその範囲で探し直す
        self.relink(true, cx);
        self.default_found(cx);
    }

    /// 既定の発見設備（/api/calc/found: 実績の設備のうち検査計のある最後の設備）を選び、計算する。手で選んでいれば変えない。
    fn default_found(&mut self, cx: &mut Context<Self>) {
        let procs = data::active_processes(&self.rows);
        if procs.is_empty() || self.found_manual {
            self.schedule_recalc(cx);
            return;
        }
        let t = api(cx).send(cx, "POST", "/api/calc/found", json!({"processes": procs}));
        self.other_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if !me.found_manual {
                    me.found = r.ok().and_then(|v| v["found_equipment"].as_str().map(str::to_string));
                }
                me.recalc(cx);
            });
        }));
    }

    /// LotDsp を既定のブラウザで開く（検索欄のロット番号・取り込んだロットの鋳造No で。進度情報のタブ）。
    pub fn open_lotdsp(&mut self, cx: &mut Context<Self>) {
        let lot = self.query_text(cx);
        let casting = self.lot.as_ref().map(|l| data::text(l.get("casting_no"))).unwrap_or_default();
        let t = api(cx).get(cx, "/api/lotdsp/open-url", q(&[("lot", &lot), ("casting", &casting), ("tab", "1")]));
        self.other_task = Some(cx.spawn(async move |_, cx| {
            let r = t.await;
            cx.update(|cx| match r {
                Ok(v) if v["url"].is_string() => cx.open_url(v["url"].as_str().unwrap_or("")),
                Ok(_) => {}
                Err(e) => model(cx).update(cx, |m, cx| m.set_status(format!("LotDsp を開けません: {e}"), true, cx)),
            });
        }));
    }

    /// 保存した HTML のファイルを選んで取り込む。
    pub fn pick_html_file(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("取り込む".into()),
        });
        let lot = self.query_text(cx);
        self.other_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(ps))) = rx.await else { return };
            let Some(p) = ps.into_iter().next() else { return };
            let r = std::fs::read(&p).map(|b| String::from_utf8_lossy(&b).into_owned());
            let _ = this.update(cx, |me, cx| match r {
                Ok(html) => me.import_html(html, &lot, cx),
                Err(e) => {
                    me.search = Search::Failed {
                        lot: lot.clone(),
                        kind: "parse".into(),
                        message: format!("ファイルを読めません（{}）: {e}", p.display()),
                        login_window: false,
                    };
                    cx.notify();
                }
            });
        }));
    }

    /// クリップボードの進度情報（LotDsp の画面で Ctrl+A → Ctrl+C した物）を取り込む。
    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        let lot = self.query_text(cx);
        if text.trim().is_empty() {
            self.search =
                Search::Failed { lot, kind: "parse".into(), message: "クリップボードが空です".into(), login_window: false };
            cx.notify();
            return;
        }
        self.import_html(data::paste_to_html(&text), &lot, cx);
    }

    // ================================================================ マスタ・計算

    fn load_masters(&mut self, reload: bool, window: &mut Window, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/calc/masters", if reload { "reload=1".into() } else { String::new() });
        let w = window.window_handle();
        self.other_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = w.update(cx, |_, window, cx| {
                let _ = this.update(cx, |me, cx| {
                    if let Ok(v) = r {
                        // 条件の既定（設定 calculation の発見ピッチ・誤差）。利用者が変えていなければ入れる
                        let s = &v["settings"];
                        for (e, k, d) in [(&me.pitch, "found_pitch_mm", "610"), (&me.tol, "tolerance_percent", "5")] {
                            if let Some(x) = data::num(s.get(k)) {
                                if e.read(cx).value().trim() == d {
                                    e.update(cx, |st, cx| st.set_value(num_text(x), window, cx));
                                }
                            }
                        }
                        me.masters = Some(v);
                        me.recalc(cx);
                        cx.notify();
                    }
                });
            });
        }));
    }

    /// 設備マスタで検査計のある設備か（masters の inspection。全角半角・大小は区別しない）。
    fn has_meter(&self, eq: &str) -> bool {
        let n = data::norm(eq);
        self.masters
            .as_ref()
            .and_then(|m| m["inspection"].as_array())
            .is_some_and(|a| a.iter().any(|x| data::norm(&data::text(Some(x))) == n))
    }

    /// 入力が止まってから少し待って計算し直す。
    pub fn schedule_recalc(&mut self, cx: &mut Context<Self>) {
        self.calc_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update(cx, |me, cx| me.recalc(cx));
        }));
    }

    fn input_num(&self, e: &Entity<InputState>, cx: &App) -> Option<f64> {
        data::parse_input(data::Kind::Num, &e.read(cx).value()).ok().and_then(|v| v.as_f64())
    }

    /// 答えに汚れ位置がまだ効いていないときの案内（効いていれば None）。引いている間は前のロットの答え（計算を止めている）なので、
    /// 欄に A・B が揃っていれば「入れると…」ではなく「引き終えると計算します」と言う（欄と言葉を食い違わせない）。
    pub(crate) fn soil_hint(&self, ready: bool, unset: &'static str, cx: &App) -> Option<&'static str> {
        let both = self.input_num(&self.soil_a, cx).is_some() && self.input_num(&self.soil_b, cx).is_some();
        soil_hint_text(ready, both, self.busy(), unset)
    }

    /// いまの入力で計算する（応答は頼んだ順の最新だけを使う）。
    pub fn recalc(&mut self, cx: &mut Context<Self>) {
        // 引いている間は計算しない（表と結果は前のロットの値のまま「前のロット」と示す。引き終えると新しいロットで計算する）
        if self.busy() {
            return;
        }
        let procs = data::active_processes(&self.rows);
        self.calc_seq += 1;
        let seq = self.calc_seq;
        if procs.is_empty() {
            self.result = None;
            self.calc_err = None;
            self.compare_only(seq, cx);
            cx.notify();
            return;
        }
        // 発見設備が工程から外れていたら、既定に戻す
        let valid = self
            .found
            .as_ref()
            .is_some_and(|f| procs.iter().any(|p| format!("{}:{}", data::text(p.get("no")), data::text(p.get("equipment"))) == *f));
        if !valid {
            self.found_manual = false;
            self.found = procs.last().map(|p| format!("{}:{}", data::text(p.get("no")), data::text(p.get("equipment"))));
        }
        let mut lot = self.lot.clone().unwrap_or_default();
        lot.insert("processes".into(), Value::Array(procs));
        let opt = |v: Option<f64>| v.map(|x| json!(x)).unwrap_or(Value::Null);
        let inputs = json!({
            "found_equipment": self.found.clone().unwrap_or_default(),
            "found_pitch_mm": self.input_num(&self.pitch, cx).unwrap_or(0.0),
            "soil_a_m": opt(self.input_num(&self.soil_a, cx)),
            "soil_b_m": opt(self.input_num(&self.soil_b, cx)),
            "tolerance_percent": self.input_num(&self.tol, cx).unwrap_or(5.0),
        });
        let t = api(cx).send(cx, "POST", "/api/calc", json!({"lot": lot, "inputs": inputs}));
        self.calc_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.calc_seq != seq {
                    return;
                }
                match r {
                    Ok(v) => {
                        me.compare = rolls::Compare::parse(&v["roll_compare"]);
                        me.result = Some(v);
                        me.calc_err = None;
                    }
                    Err(e) => me.calc_err = Some(e),
                }
                cx.notify();
            });
        }));
    }

    /// ロットが無いとき: 発見ピッチを、全部の設備のロールと比べる（板厚の変化は見ない）。
    fn compare_only(&mut self, seq: u64, cx: &mut Context<Self>) {
        let body = json!({
            "pitch": self.input_num(&self.pitch, cx).unwrap_or(0.0),
            "tol": self.input_num(&self.tol, cx).unwrap_or(5.0),
        });
        let t = api(cx).send(cx, "POST", "/api/calc/compare", body);
        self.calc_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.calc_seq == seq {
                    me.compare = r.ok().as_ref().and_then(rolls::Compare::parse);
                    cx.notify();
                }
            });
        }));
    }

    /// 答えの工程（行の番号で）。
    fn result_of(&self, row: &Row) -> Option<Value> {
        self.result.as_ref().and_then(|r| data::result_by_no(r, row.get("no").unwrap_or(&Value::Null)))
    }

    // ================================================================ その場で直す

    /// 行 ri の列 key を直し始める。
    fn start_edit(&mut self, ri: usize, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ri) else { return };
        let v = data::text(row.get(key));
        self.editing = Some((ri, key));
        // ピッチの見方では、直している工程のロールを右に出す（次の行へ移っても、右が前の工程のままにならない）
        let sel = rolls::Sel::Group(pitch::key_of(row));
        if self.mode == CalcMode::Pitch && self.roll_sel() != Some(sel.clone()) {
            self.pick_roll_sel(sel, cx);
        }
        crate::keys::aim(crate::keys::CENTER, gpui::SharedString::from(format!("calcCell-{ri}-{key}")));
        self.edit_err = None;
        self.menu = None;
        self.editor.update(cx, |s, cx| {
            s.set_value(v, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    fn edit_changed(&mut self, t: &str, cx: &mut Context<Self>) {
        let Some((ri, key)) = self.editing else { return };
        let kind = data::col(key).map(|c| c.kind).unwrap_or(data::Kind::Text);
        match data::parse_input(kind, t) {
            Ok(v) => {
                self.edit_err = None;
                if let Some(r) = self.rows.get_mut(ri) {
                    let v = if key == "equipment" && v.is_null() { json!("") } else { v };
                    r.insert(key.into(), v);
                }
                if matches!(key, "equipment" | "thickness") && !self.found_manual {
                    self.default_found(cx);
                } else {
                    self.schedule_recalc(cx);
                }
            }
            Err(e) => self.edit_err = Some(e),
        }
        cx.notify();
    }

    /// Enter: 次の行の同じ列へ（最後の行なら閉じる）。
    fn edit_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((ri, key)) = self.editing else { return };
        if self.edit_err.is_some() {
            return;
        }
        if ri + 1 < self.rows.len() {
            self.start_edit(ri + 1, key, window, cx);
        } else {
            self.finish_edit(cx);
            window.blur(cx);
        }
    }

    /// ↑ ↓: 上下の行の同じ列へ（表計算と同じ。端の行・読めない値では動かない）。打っていなければ false。
    pub fn edit_move(&mut self, d: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((ri, key)) = self.editing else { return false };
        let to = ri.saturating_add_signed(d).min(self.rows.len().saturating_sub(1));
        if to != ri && self.edit_err.is_none() {
            self.start_edit(to, key, window, cx);
        }
        true
    }

    /// 表の欄を直しているか（下の案内）。
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// 表の欄を直すのを終える（Esc）。直していなければ false。
    pub fn end_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((ri, key)) = self.editing else { return false };
        self.finish_edit(cx);
        // 直した欄に印を戻す（続けて矢印で隣へ動ける）
        crate::keys::mark(crate::keys::CENTER, gpui::SharedString::from(format!("calcCell-{ri}-{key}")));
        true
    }

    fn finish_edit(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.edit_err = None;
            cx.notify();
        }
    }

    /// 選ぶ列（巻出・巻取）の値を決める。
    fn pick_value(&mut self, ri: usize, key: &'static str, v: &str, cx: &mut Context<Self>) {
        if let Some(r) = self.rows.get_mut(ri) {
            r.insert(key.into(), json!(v));
        }
        self.menu = None;
        self.schedule_recalc(cx);
        cx.notify();
    }

    /// 行を足す（手で工程を入れる）。
    fn add_row(&mut self, cx: &mut Context<Self>) {
        let n = self.rows.len() + 1;
        self.rows.push(data::empty_row(n));
        if self.lot.is_none() {
            self.lot = Some(Map::new());
        }
        cx.notify();
    }

    fn overrides(&self) -> Map<String, Value> {
        self.cols_ov.get(&self.mode).cloned().unwrap_or_default()
    }

    fn toggle_col(&mut self, key: &str, cx: &mut Context<Self>) {
        let m = self.mode;
        let on = data::visible(m, key, &self.overrides());
        let ov = self.cols_ov.entry(m).or_default();
        ov.insert(key.into(), json!(!on));
        let v = ov.clone();
        set_pref(cx, &cols_key(m), v);
        cx.notify();
    }

    fn reset_cols(&mut self, cx: &mut Context<Self>) {
        self.cols_ov.insert(self.mode, Map::new());
        set_pref(cx, &cols_key(self.mode), Map::<String, Value>::new());
        cx.notify();
    }

    /// 見せている列の CSV を書き出す。
    pub fn save_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cols = data::visible_cols(self.mode, &self.overrides());
        let rows = data::csv_rows(&cols, &self.rows, self.result.as_ref());
        let lot = self.lot.as_ref().map(|l| data::text(l.get("lot_no"))).filter(|s| !s.is_empty()).unwrap_or_else(|| "result".into());
        crate::save::save_file(&format!("転写ピッチ解析_{lot}_{}.csv", self.mode.key()), dt_core::text::csv(&rows), window, cx);
    }
}

/// 開いているロット（DefectTrace）のロット番号（/api/info の条件の XML から）。
pub fn open_lot_no(cx: &App) -> Option<String> {
    model(cx).read(cx).lot_info.as_ref().and_then(data::lot_no_of_info)
}

/// 計算している（引いている）ロットが、開いているロットと別なら、開いているロットのロットNo（見出しの「別のロット」の札と、
/// 左の「開いているロットで計算する」に使う）。どちらかが無ければ None。
pub fn other_lot(cx: &App) -> Option<String> {
    crate::views::views(cx).calc.read(cx).other_lot(cx)
}

impl CalcView {
    /// `other_lot` の中身（計算の画面を描く中からはこちら。自分を読み直さない）。
    pub fn other_lot(&self, cx: &App) -> Option<String> {
        let open = open_lot_no(cx)?;
        let cur = self.busy_lot().or_else(|| self.lot_label().map(|l| l.0))?;
        (cur != open).then_some(open)
    }
}

impl CalcView {
    /// 計算に使った汚れ位置 A・B（m）。転写候補の一覧で「計算に使った組」を見分ける。開いているロットと計算しているロットが
    /// 同じで、引いている間でなく、A・B の両方で答えが出ているときだけ（別のロットの計算を、開いているロットの組に結び付けない）。
    pub fn used_soil(&self, cx: &App) -> Option<(f64, f64)> {
        let ab = self
            .result
            .as_ref()
            .filter(|r| r["soil_positions_ready"] == true)
            .and_then(|_| Some((self.input_num(&self.soil_a, cx)?, self.input_num(&self.soil_b, cx)?)));
        used_soil_of(open_lot_no(cx).as_deref(), self.lot_label().map(|l| l.0).as_deref(), self.busy(), ab)
    }

    /// 最有力の起点の字（「No.4 L-1」）。
    pub fn likely_text(&self) -> Option<String> {
        let o = panels::likely_origin(self.result.as_ref()?)?;
        Some(format!("No.{} {}", data::text(o.get("no")), data::text(o.get("equipment"))))
    }
}

/// `used_soil` の決まり（開いているロット open・計算しているロット cur・引いている間か busy・計算に使った A/B）。
pub fn used_soil_of(open: Option<&str>, cur: Option<&str>, busy: bool, ab: Option<(f64, f64)>) -> Option<(f64, f64)> {
    (!busy && open.is_some() && open == cur).then_some(ab).flatten()
}

/// 出どころを出すか（入れたときの A・B の字 set_a・set_b と、いまの欄の字 cur_a・cur_b が同じ間だけ。手で直したら出さない）。
pub fn soil_source_shown(set_a: &str, set_b: &str, cur_a: &str, cur_b: &str) -> bool {
    set_a == cur_a.trim() && set_b == cur_b.trim()
}

/// 組の位置（基準 a・候補 b。m）が、計算に使った A・B と同じか（計算は 1 mm に丸めて入れるので、丸めて比べる）。
pub fn same_pair(used: (f64, f64), a: f64, b: f64) -> bool {
    let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
    (used.0 - r3(a)).abs() < 5e-4 && (used.1 - r3(b)).abs() < 5e-4
}

/// 開いているロットの設備名（検査の設備。発見設備の候補）。
pub fn open_lot_equipment(cx: &App) -> Option<String> {
    model(cx).read(cx).lot.as_ref().map(|l| l.eq.clone()).filter(|s| !s.is_empty())
}

/// 左の段（①〜④）の幅。
const STEPS_W: f32 = 300.;

impl Render for CalcView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 表の欄を離れてほかの欄を打ち始めたら、直すのを終える（橙の枠と下の案内を、打っている欄に合わせる）
        if self.is_editing() && !self.editor.read(cx).focus_handle(cx).is_focused(window) {
            self.finish_edit(cx);
        }
        // 左: 番号の段 ① ロットを引く → ② 何のロットか → ③ 解析条件 → ④ 結果（steps.rs。済んだ ① ② は要約に畳む。③ は畳まない）
        let (lg, lbar) = crate::widgets::vbar_auto(&self.left_y);
        let left = div()
            .relative()
            .flex_none()
            .w(u(STEPS_W))
            .h_full()
            .min_h_0()
            .bg(rgb(pal::BG))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .child(
                div()
                    .id("calcLeft")
                    .flex()
                    .flex_col()
                    .size_full()
                    .gap(u(10.))
                    .p(u(10.))
                    .pr(u(10.) + lg)
                    .overflow_y_scroll()
                    .track_scroll(&self.left_y)
                    .child(self.search_el(window, cx))
                    .child(self.basic_el(cx))
                    .child(self.conditions_el(window, cx))
                    .child(self.summary_el(cx)),
            )
            .children(lbar);
        let (bg, bbar) = crate::widgets::vbar_auto(&self.body_y);
        let stale = self.stale_lot();
        let body = self.pitch_body(window, cx);
        let right = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(pal::PANE))
            .child(self.toolbar_el(window, cx))
            .child(if let Some(b) = body {
                b
            } else {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("calcBody")
                            .flex()
                            .flex_col()
                            .size_full()
                            .pr(bg)
                            .overflow_y_scroll()
                            .track_scroll(&self.body_y)
                            .children(stale.clone().map(|no| stale_note(&no, true)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .when(stale.is_some(), |d| d.opacity(STALE_OPACITY))
                                    .child(self.table_el(window, cx))
                                    .child(self.origins_el(cx)),
                            ),
                    )
                    .children(bbar)
                    .into_any_element()
            })
            // 下部: 検査計の転写候補（画像つき。押すと汚れ位置 A・B に入る）。表と起点を送っても下に留まる
            .children(self.cands_dock(f32::from(window.viewport_size().height) < cands::LOW_H, cx));
        div()
            .id("calcView")
            .relative()
            .child(crate::keys::pane(crate::keys::CENTER))
            .flex()
            .size_full()
            .min_h_0()
            .text_size(u(fs::MD))
            .child(left)
            .child(right)
    }
}

/// 引いている間、前のロットの表・起点・結果を描く濃さ。札（`stale_note`）で「前のロットの値」と言うので、値そのものは本文として
/// 読める濃さに留める（本文の字〈pal::TXT〉を白地に重ねてコントラスト 4.5 以上。tests の `stale_text_is_readable`）。
pub(crate) const STALE_OPACITY: f32 = 0.7;

/// 引いている間の札: 表・結果の値は前のロット no の物で、引き終えると替わる（薄くした値の上に字で出す。色だけで区別しない）。
/// wide: 表の上の帯（横いっぱい）。
pub(crate) fn stale_note(no: &str, wide: bool) -> gpui::Div {
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .child(div().flex_none().font_weight(gpui::FontWeight::BOLD).child("⟳ 前のロット"))
        .child(div().flex_none().font_family(crate::theme::mono_font()).font_weight(gpui::FontWeight::BOLD).child(no.to_string()))
        .child(div().flex_none().font_weight(gpui::FontWeight::BOLD).child("の値"));
    let tail = if wide {
        "引き終えると、新しいロットで計算し直して替わります"
    } else {
        "引き終えると替わります"
    };
    div()
        .flex()
        .flex_none()
        .when(wide, |d| d.items_center().gap(u(10.)).mx(u(10.)).mt(u(8.)))
        .when(!wide, |d| d.flex_col().gap(u(2.)))
        .px(u(10.))
        .py(u(4.))
        .rounded(u(4.))
        .bg(rgb(pal::AMBER_SOFT))
        .border_1()
        .border_color(rgb(pal::AMBER))
        .text_size(u(fs::SM))
        .text_color(rgb(pal::AMBER_INK))
        .child(head)
        .child(div().whitespace_nowrap().child(tail))
}

/// 撮影の場面: ロット lot を LotDsp から引いている間（撮影では LotDsp に繋がないので、引いている状態を作る。経過 secs 秒）。
pub(crate) fn shoot_busy(lot: &str, secs: u64, window: &mut Window, cx: &mut App) {
    crate::views::views(cx).calc.update(cx, |c, cx| {
        c.set_lot_no(lot, window, cx);
        c.search = Search::Busy {
            lot: lot.into(),
            window: false,
            t0: Instant::now() - Duration::from_secs(secs),
            stage: "search".into(),
            reused: false,
            route: "direct".into(),
            cancelling: false,
        };
        c.relink(false, cx);
        cx.notify();
    });
}

/// 撮影の場面: 取り込んだロットのロットNo を no に替える（計算しているロットを開いているロットと同じにする）。
pub(crate) fn shoot_rename_lot(no: &str, cx: &mut App) {
    crate::views::views(cx).calc.update(cx, |c, cx| {
        if let Some(l) = c.lot.as_mut() {
            l.insert("lot_no".into(), serde_json::json!(no));
        }
        c.relink(true, cx);
        cx.notify();
    });
}

/// 撮影の場面: 見本の LotDsp の画面（tests/fixtures/lotdsp/progress_L7150C0.html）を取り込む。
pub(crate) fn import_fixture(window: &mut Window, cx: &mut App) {
    let html = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("lotdsp")
            .join("progress_L7150C0.html"),
    )
    .unwrap_or_default();
    let c = crate::views::views(cx).calc;
    c.update(cx, |c, cx| {
        c.cols_ov.clear();
        c.set_lot_no("L7150C0", window, cx);
        c.import_html(html, "L7150C0", cx);
    });
}

fn open_calc(cx: &mut App) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Calc, cx));
}

/// 撮影の用意: 開いているロットを計算していて、検査計の転写候補の 2 つ目を汚れ位置 A・B に入れた。
fn shoot_linked(w: &mut Window, cx: &mut App) {
    open_calc(cx);
    // 試験のロットは画像のある組が少ないので、転写候補の場面と同じく画像ありのみを外す
    crate::views::views(cx).pairs.update(cx, |p, cx| p.set_img_only(false, cx));
    import_fixture(w, cx);
    let h = w.window_handle();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
        let _ = h.update(cx, |_, _, cx| {
            let open = open_lot_no(cx).unwrap_or_else(|| "L2610-0042".into());
            shoot_rename_lot(&open, cx);
        });
        cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
        let _ = h.update(cx, |_, w, cx| {
            crate::views::views(cx).calc.update(cx, |c, cx| c.pick_cand(1, w, cx));
        });
    })
    .detach();
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene { name: "calc-empty", run: |_, cx| open_calc(cx), settle_ms: 600 },
        Scene {
            name: "calc-transfer",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_mode(CalcMode::Transfer, cx);
                    c.set_soil(Some(100.0), Some(112.9), w, cx);
                });
            },
            settle_ms: 1500,
        },
        // いちばん近い起点でも許容の外（最有力だが一致ではない）
        Scene {
            name: "calc-near",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_mode(CalcMode::Transfer, cx);
                    c.set_soil(Some(100.0), Some(113.925), w, cx);
                });
            },
            settle_ms: 1500,
        },
        // 基本情報の「詳しく」を開いた（要約の下に全部の項目）
        Scene {
            name: "calc-basic-open",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.basic_open = true;
                    c.set_soil(Some(100.0), Some(112.9), w, cx);
                });
            },
            settle_ms: 1500,
        },
        // 畳んだ ① ② を押して開いた（① 検索の欄・② 基本情報の要約）
        Scene {
            name: "calc-steps-open",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let h = w.window_handle();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    let _ = h.update(cx, |_, w, cx| {
                        crate::views::views(cx).calc.update(cx, |c, cx| {
                            c.steps_open[1] = true;
                            c.steps_open[2] = true;
                            c.set_soil(Some(100.0), Some(112.9), w, cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 1500,
        },
        // 計算しているロットが開いているロットと同じ（撮影では見本の画面のロットNo を開いているロットの番号に替える）
        Scene {
            name: "calc-same",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let h = w.window_handle();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    let _ = h.update(cx, |_, w, cx| {
                        let open = open_lot_no(cx).unwrap_or_else(|| "L2610-0042".into());
                        crate::views::views(cx).calc.update(cx, |c, cx| {
                            if let Some(l) = c.lot.as_mut() {
                                l.insert("lot_no".into(), serde_json::json!(open));
                            }
                            c.relink(false, cx);
                            c.set_soil(Some(100.0), Some(112.9), w, cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 1500,
        },
        // 画像を見るでロット番号を押して計算へ入った直後（開いているロットを LotDsp から引いている間。検査計の転写候補はもう出る）
        Scene {
            name: "calc-lotno",
            run: |w, cx| {
                open_calc(cx);
                crate::views::views(cx).pairs.update(cx, |p, cx| p.set_img_only(false, cx));
                let open = open_lot_no(cx).unwrap_or_else(|| "L2610-0042".into());
                shoot_busy(&open, 3, w, cx);
            },
            settle_ms: 1500,
        },
        // 開いているロットと同じロットを計算している（検査計の転写候補から汚れ位置 A・B を入れた）
        Scene { name: "calc-linked", run: shoot_linked, settle_ms: 2600 },
        // 同じ場面を、画像のある組が多い見本のロットで（候補に画像の一致率が付き、基準ごとに似ている順に並ぶ）
        Scene { name: "match-calc", run: shoot_linked, settle_ms: 2600 },
        // 別のロット（DL2）を開いていて、計算の画面でロット番号を直に引いた: 検査データを逆引きして結び付けた（同じロット番号が 2 回）
        Scene {
            name: "calc-link-found",
            run: |w, cx| {
                open_calc(cx);
                let h = w.window_handle();
                let t = api(cx).get(cx, "/api/equipments", String::new());
                cx.spawn(async move |cx| {
                    let eqs = t.await.unwrap_or_default();
                    let dl2 = eqs
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|e| e["name"] == "DL2")
                        .and_then(|e| e["path"].as_str())
                        .map(str::to_string);
                    let Some(dl2) = dl2 else { return };
                    let Ok(t) = h.update(cx, |_, _, cx| api(cx).get(cx, "/api/lots", crate::api::q(&[("path", &dl2)]))) else { return };
                    let lots = t.await.unwrap_or_default();
                    let Some(p) = lots["lots"][0]["path"].as_str().map(str::to_string) else { return };
                    let _ = h.update(cx, |_, _, cx| {
                        model(cx).update(cx, |m, cx| m.open_lot(crate::model::Lot::from_path(&p, "DL2"), cx));
                    });
                    cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
                    let _ = h.update(cx, |_, w, cx| import_fixture(w, cx));
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    let _ = h.update(cx, |_, _, cx| shoot_rename_lot("L2610-0042", cx));
                })
                .detach();
            },
            settle_ms: 4000,
        },
        Scene {
            name: "calc-pitch",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| c.set_found_pitch(628.3, w, cx));
            },
            settle_ms: 1500,
        },
        // ピッチ計算で、入側のロールの合う工程を選んだ・点検・ロットなし
        Scene {
            name: "calc-pitch-pick",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_found_pitch(1700.0, w, cx);
                    c.pick_roll_sel(rolls::Sel::Group("6:L-2".into()), cx);
                });
            },
            settle_ms: 1500,
        },
        Scene {
            name: "calc-pitch-check",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_found_pitch(628.3, w, cx);
                    c.pick_roll_sel(rolls::Sel::Check, cx);
                });
            },
            settle_ms: 1500,
        },
        // 工程の表も開いた（覚えた開き方は、ほかの場面へ残さない）
        Scene {
            name: "calc-pitch-table",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_found_pitch(628.3, w, cx);
                    crate::prefs::set_pref(cx, pitch::TABLE, true);
                });
            },
            settle_ms: 1500,
        },
        Scene {
            name: "calc-pitch-nolot",
            run: |w, cx| {
                open_calc(cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_found_pitch(628.3, w, cx);
                    c.pick_roll_sel(rolls::Sel::Group(":TLV".into()), cx);
                });
            },
            settle_ms: 1500,
        },
        Scene {
            name: "calc-searching",
            run: |w, cx| {
                open_calc(cx);
                shoot_busy("L7150C0", 7, w, cx);
            },
            settle_ms: 600,
        },
        Scene {
            name: "calc-login",
            run: |w, cx| {
                open_calc(cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_lot_no("L7150C0", w, cx);
                    c.search = Search::Failed {
                        lot: "L7150C0".into(),
                        kind: "login".into(),
                        message: "LotDsp にログインが要ります（ログインの画面が出ました）".into(),
                        login_window: true,
                    };
                    cx.notify();
                });
            },
            settle_ms: 600,
        },
        Scene {
            name: "calc-columns",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_mode(CalcMode::Transfer, cx);
                    c.col_menu = true;
                    cx.notify();
                });
            },
            settle_ms: 1500,
        },
        // 欄を直している（いちばん狭い列でも、打った字が見えるか）
        Scene {
            name: "calc-edit",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                let h = w.window_handle();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(Duration::from_millis(700)).await;
                    let _ = h.update(cx, |_, w, cx| c.update(cx, |c, cx| c.start_edit(8, "horizontal_split", w, cx)));
                })
                .detach();
            },
            settle_ms: 1500,
        },
        // 隠してある列を全部出した（入り切らないときだけ、間の列を横に送る）
        Scene {
            name: "calc-allcols",
            run: |w, cx| {
                open_calc(cx);
                import_fixture(w, cx);
                let c = crate::views::views(cx).calc;
                c.update(cx, |c, cx| {
                    c.set_mode(CalcMode::Transfer, cx);
                    let all = data::default_hidden(CalcMode::Transfer).iter().map(|k| (k.to_string(), json!(true))).collect();
                    c.cols_ov.insert(CalcMode::Transfer, all);
                    c.set_soil(Some(100.0), Some(112.9), w, cx);
                });
            },
            settle_ms: 1500,
        },
    ]
}

/// 汚れ位置の案内の言葉（ready: 答えに汚れ位置が効いている・both: 欄に A と B が揃っている・busy: 引いている間）。
fn soil_hint_text(ready: bool, both: bool, busy: bool, unset: &'static str) -> Option<&'static str> {
    match (ready, both && busy) {
        (true, _) => None,
        (false, true) => Some("引き終えると、入れた汚れ位置 A・B で計算します"),
        (false, false) => Some(unset),
    }
}

#[cfg(test)]
mod soil_hint_tests {
    use super::soil_hint_text;

    #[test]
    fn the_hint_follows_the_inputs_while_fetching() {
        let unset = "汚れ位置 A・B を入れると…";
        assert_eq!(soil_hint_text(true, true, true, unset), None, "答えに効いていれば出さない");
        assert_eq!(soil_hint_text(false, true, true, unset), Some("引き終えると、入れた汚れ位置 A・B で計算します"));
        assert_eq!(soil_hint_text(false, false, true, unset), Some(unset), "欄が空なら入れるよう案内する");
        assert_eq!(soil_hint_text(false, true, false, unset), Some(unset));
    }
}
