//! 品質異常（ロット表の部品の出どころを品質データにした物。LotScope の「品質異常」〈lotlist.js〉を移した物）。
//!
//! - 行は中身の `/api/quality`（手元へ写した品質データを SQL で引く）から 1 頁ずつ読む。下まで送ると次の頁を足す
//! - 検索・条件・値で絞る・並べ替えは中身の SQL（数万行でも画面には読んだ頁だけ）。計算列の式も中身へ渡し、計算列でも並べ替え・絞り込める
//! - 表示列・計算列・読み替え・書き出しはロット表と同じ部品（表示列の設定は表ごと `quality:<表>`）
//! - 条件は「列・比べ方・値」。帯に札で並べ、押すと一時的に外す・× で消す・☆ で登録（登録した条件は次から 1 押しで足せる）

use super::*;
use crate::widgets::{check_label, select_opt, Tone};
use serde::{Deserialize, Serialize};

/// 1 頁の行の数（中身の上限 5000 の内。送るたびに足す）
const PAGE: i64 = 500;
/// 検索の打鍵を待つ間（打ち終えてから引く）
const DEBOUNCE_MS: u64 = 280;
/// 書き出しで 1 度に引く行の数（中身の上限）
const EXPORT_PAGE: i64 = 5000;

const P_CONDS: &str = "quality.conds";
const P_SAVED: &str = "quality.saved";
const P_TABLE: &str = "quality.table";

/// 比べ方（中身の op・画面の言葉・値の欄に出す例。値の要らない物は例が空）
pub const OPS: &[(&str, &str, &str)] = &[
    ("contains", "を含む", "字（* ? が使えます）"),
    ("not_contains", "を含まない", "字"),
    ("eq", "と等しい", "字・数"),
    ("neq", "と等しくない", "字・数"),
    ("starts", "で始まる", "字"),
    ("starts_any", "のどれかで始まる", "L71, L72（, で区切る）"),
    ("ends", "で終わる", "字"),
    ("gt", "より大きい", "数・日付"),
    ("gte", "以上", "数・日付"),
    ("lt", "より小さい", "数・日付"),
    ("lte", "以下", "数・日付"),
    ("within_days", "日以内", "7"),
    ("within_weeks", "週以内", "2"),
    ("within_months", "か月以内", "3"),
    ("within_years", "年以内", "1"),
    ("date_range", "の期間", "2026-12-01..2026-12-31"),
    ("empty", "が空欄", ""),
    ("not_empty", "が空欄でない", ""),
];

fn op_label(op: &str) -> &'static str {
    OPS.iter().find(|o| o.0 == op).map(|o| o.1).unwrap_or(if op == "in" { "のどれか" } else { "" })
}

fn needs_value(op: &str) -> bool {
    !matches!(op, "empty" | "not_empty")
}

/// 1 つの条件（中身の filters の 1 つ。on: 一時的に外していなければ true）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cond {
    pub column: String,
    pub op: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub key: String,
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

impl Cond {
    /// 札の字（「不良名：キズ を含む」・「発生日：7 日以内」・「不良名：キズ・ヘゲ ほか 1 のどれか」・「備考：空欄」）。label: 列の表示名
    pub fn text(&self, label: &str) -> String {
        let v = match self.op.as_str() {
            "in" => {
                let vs = in_list(&self.value);
                let shown: Vec<String> = vs.iter().take(2).map(|v| if v.is_empty() { "（空欄）".into() } else { v.clone() }).collect();
                let more = vs.len().saturating_sub(2);
                format!("{}{}", shown.join("・"), if more > 0 { format!(" ほか {more}") } else { String::new() })
            }
            o if !needs_value(o) => return format!("{label}：{}", op_label(o).trim_start_matches('が')),
            _ => self.value.trim().to_string(),
        };
        format!("{label}：{v} {}", op_label(&self.op))
    }

    fn same(&self, o: &Cond) -> bool {
        self.column == o.column && self.op == o.op && self.value == o.value && self.key == o.key
    }
}

/// `in` の値（JSON の字の並び）
pub fn in_list(v: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(v).unwrap_or_default()
}

/// 開いている小窓
#[derive(Clone, Debug, PartialEq)]
pub enum PopKind {
    /// 条件を作る（列・比べ方・値）
    Build,
    /// 値で絞る（列の値を選ぶ）
    Values,
    /// 表を選ぶ
    Tables,
}

/// 値で絞るの材料
#[derive(Default)]
struct ValPick {
    column: String,
    key: String,
    list: Vec<(String, i64)>,
    picked: HashSet<String>,
    truncated: bool,
    loading: bool,
    gen: u64,
}

/// 品質異常の状態（LotTable の qs）。
pub struct QState {
    pub table: String,
    tables: Vec<String>,
    pub rows: Vec<Arc<Row>>,
    pub count: Option<usize>,
    page: i64,
    loading: bool,
    search: String,
    pub conds: Vec<Cond>,
    saved: Vec<Cond>,
    dates: Vec<String>,
    source: Value,
    error: Option<(String, String)>,
    hints: Vec<Value>,
    calc_sig: String,
    gen: u64,
    started: bool,
    ms: u64,
    pop: Option<(PopKind, Point<Pixels>)>,
    draft: Cond,
    vals: ValPick,
    search_gen: u64,
    exporting: bool,
}

impl QState {
    pub fn load(cx: &App) -> QState {
        QState {
            table: pref(cx, P_TABLE).unwrap_or_default(),
            tables: vec![],
            rows: vec![],
            count: None,
            page: 0,
            loading: false,
            search: String::new(),
            conds: pref(cx, P_CONDS).unwrap_or_default(),
            saved: pref(cx, P_SAVED).unwrap_or_default(),
            dates: vec![],
            source: Value::Null,
            error: None,
            hints: vec![],
            calc_sig: String::new(),
            gen: 0,
            started: false,
            ms: 0,
            pop: None,
            draft: Cond { column: String::new(), op: "contains".into(), value: String::new(), key: String::new(), on: true },
            vals: ValPick::default(),
            search_gen: 0,
            exporting: false,
        }
    }

    /// 表示列の設定の名前（表ごと）
    pub fn target(&self) -> String {
        format!("quality:{}", self.table)
    }

    fn more(&self) -> bool {
        self.count.is_some_and(|n| self.rows.len() < n)
    }
}

impl LotTable {
    fn qs_mut(&mut self) -> &mut QState {
        self.qs.as_mut().expect("品質異常")
    }

    fn qs_ref(&self) -> &QState {
        self.qs.as_ref().expect("品質異常")
    }

    /// 計算列の式（中身へ渡す。式の計算は中身の formula::Calc）
    fn q_calc(&mut self) -> Value {
        let l = self.st.get(&self.tgt);
        json!({ "formulas": l.formulas, "names": l.names })
    }

    /// 中身へ渡す問い合わせ（検索・効いている条件・並び・計算列）
    fn q_body(&mut self, page: i64, size: i64) -> Value {
        let calc = self.q_calc();
        let sorts = if self.sort.0.is_empty() {
            json!([])
        } else {
            json!([{ "column": self.sort.0, "dir": if self.sort.1 < 0 { "desc" } else { "asc" } }])
        };
        let q = self.qs_ref();
        let conds: Vec<&Cond> = q.conds.iter().filter(|c| c.on).collect();
        json!({ "table": q.table, "page": page, "page_size": size, "search": q.search, "filters": conds, "sorts": sorts, "calc": calc })
    }

    /// 窓を開いた: 初めてなら 1 頁目を読む。2 度目からは元が変わっていないかだけ（中身が間を見て写し直す）
    pub(super) fn q_activate(&mut self, cx: &mut Context<Self>) {
        if !self.qs_ref().started {
            self.qs_mut().started = true;
            self.q_reset(cx);
        }
    }

    /// 1 頁目から読み直す（検索・条件・並べ替え・表を変えた）
    fn q_reset(&mut self, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        q.started = true;
        q.gen += 1;
        q.page = 0;
        q.loading = false;
        self.q_page(cx);
    }

    /// 次の頁を読む（0 頁目なら最初から）
    fn q_page(&mut self, cx: &mut Context<Self>) {
        if self.qs_ref().loading {
            return;
        }
        let page = self.qs_ref().page + 1;
        let body = self.q_body(page, PAGE);
        let (gen, sig) = (self.qs_ref().gen, body["calc"].to_string());
        self.qs_mut().loading = true;
        let t0 = Instant::now();
        let t = api(cx).send(cx, "POST", "/api/quality", body);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.qs_ref().gen != gen {
                    return;
                }
                me.qs_mut().loading = false;
                match r {
                    Ok(v) if v["error"].is_null() => me.q_take(page, &v, sig, t0.elapsed().as_millis() as u64, cx),
                    Ok(v) => {
                        let q = me.qs_mut();
                        q.error = Some((v["error"].as_str().unwrap_or("").into(), v["kind"].as_str().unwrap_or("").into()));
                        q.count = None;
                        q.rows.clear();
                        me.data_ver += 1;
                    }
                    Err(e) => {
                        me.qs_mut().error = Some((e, "query".into()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 届いた 1 頁を入れる（1 頁目なら列と表も入れ替える）
    fn q_take(&mut self, page: i64, v: &Value, sig: String, ms: u64, cx: &mut Context<Self>) {
        let strs = |x: &Value| -> Vec<String> {
            x.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
        };
        let cols = strs(&v["columns"]);
        let table = v["table"].as_str().unwrap_or("").to_string();
        if page == 1 {
            if cols != self.cols || self.qs_ref().table != table {
                self.cols = cols.clone();
                self.by_name = cols
                    .iter()
                    .map(|c| {
                        (
                            c.clone(),
                            ColSpec {
                                id: c.clone(),
                                label: c.clone(),
                                group: "品質データ".into(),
                                file: "@quality".into(),
                                key: c.clone(),
                            },
                        )
                    })
                    .collect();
                self.view = None;
            }
            self.lot_col = v["lotColumn"].as_str().unwrap_or("").to_string();
            let q = self.qs_mut();
            if q.table != table {
                q.table = table.clone();
                set_pref(cx, P_TABLE, &table);
            }
            q.rows.clear();
            q.tables = strs(&v["tables"]);
            q.dates = strs(&v["dateColumns"]);
            q.hints = v["dateHints"].as_array().cloned().unwrap_or_default();
            q.calc_sig = sig;
            self.tgt = self.qs_ref().target();
        }
        let start = (page - 1) * PAGE;
        let mut add: Vec<Arc<Row>> = vec![];
        for (i, r) in v["rows"].as_array().into_iter().flatten().enumerate() {
            let mut row = Row { path: (start as usize + i).to_string(), ..Default::default() };
            for (j, c) in cols.iter().enumerate() {
                row.vals.insert(c.clone(), r[j].as_str().map(String::from).unwrap_or_default());
            }
            add.push(Arc::new(row));
        }
        let q = self.qs_mut();
        q.rows.extend(add);
        q.page = page;
        q.count = v["count"].as_u64().map(|n| n as usize);
        q.source = v["source"].clone();
        q.error = None;
        q.ms = ms;
        self.count = self.qs_ref().count;
        self.data_ver += 1;
    }

    /// 表示列を変えた後: 計算列の式が変わったら 1 頁目から（並び・条件に計算列を使っていれば答えが変わる）
    pub(super) fn q_after_layout(&mut self, cx: &mut Context<Self>) {
        let sig = self.q_calc().to_string();
        if self.qs_ref().started && sig != self.qs_ref().calc_sig {
            self.q_reset(cx);
        }
    }

    /// ↻: 元をすぐ確かめて（変わっていれば写し直し）、1 頁目から
    pub(super) fn q_refresh(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).send(cx, "POST", "/api/quality/refresh", json!({}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if let Ok(v) = r {
                    me.qs_mut().source = v["source"].clone();
                    if let Some(e) = v["error"].as_str() {
                        model(cx).update(cx, |m, cx| m.set_status(e, true, cx));
                    }
                }
                me.q_reset(cx);
            });
        })
        .detach();
    }

    pub(super) fn q_sorted(&mut self, cx: &mut Context<Self>) {
        self.q_reset(cx);
    }

    /// 見えている行が読んだ行の終わりに近づいたら、次の頁を読む
    pub(super) fn q_near_end(&mut self, end: usize, cx: &mut Context<Self>) {
        let q = self.qs_ref();
        if q.more() && !q.loading && end + 60 >= q.rows.len() {
            self.q_page(cx);
        }
    }

    /// 検索の字が変わった（打ち終えてから引く）
    pub(super) fn q_search(&mut self, v: String, cx: &mut Context<Self>) {
        if self.qs_ref().search == v {
            return;
        }
        let q = self.qs_mut();
        q.search = v;
        q.search_gen += 1;
        let g = q.search_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(DEBOUNCE_MS)).await;
            let _ = this.update(cx, |me, cx| {
                if me.qs_ref().search_gen == g {
                    me.q_reset(cx);
                }
            });
        })
        .detach();
    }

    /// Enter: 待たずに引く
    pub(super) fn q_search_now(&mut self, cx: &mut Context<Self>) {
        self.qs_mut().search_gen += 1;
        self.q_reset(cx);
    }

    // ---------------------------------------------------------------- 条件

    pub(super) fn q_set_conds(&mut self, f: impl FnOnce(&mut Vec<Cond>), cx: &mut Context<Self>) {
        let q = self.qs_mut();
        f(&mut q.conds);
        let c = q.conds.clone();
        set_pref(cx, P_CONDS, &c);
        self.q_reset(cx);
    }

    /// 条件を足す（同じ列・同じ比べ方の条件があれば置き換える）
    fn q_add(&mut self, c: Cond, cx: &mut Context<Self>) {
        self.q_set_conds(
            |v| {
                if let Some(i) = v.iter().position(|x| x.column == c.column && x.op == c.op) {
                    v[i] = c;
                } else {
                    v.push(c);
                }
            },
            cx,
        );
    }

    fn q_save_cond(&mut self, c: Cond, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        if !q.saved.iter().any(|x| x.same(&c)) {
            q.saved.push(Cond { on: true, ..c });
            let s = q.saved.clone();
            set_pref(cx, P_SAVED, &s);
        }
        cx.notify();
    }

    fn q_unsave(&mut self, i: usize, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        if i < q.saved.len() {
            q.saved.remove(i);
            let s = q.saved.clone();
            set_pref(cx, P_SAVED, &s);
        }
        cx.notify();
    }

    /// 入力欄（鍵 q:…）
    pub(super) fn q_input(&mut self, k: &str, v: &str, done: bool, cx: &mut Context<Self>) {
        match k {
            "value" => {
                self.qs_mut().draft.value = v.to_string();
                if done && !v.trim().is_empty() {
                    self.q_apply_draft(false, cx);
                }
            }
            "find" => self.q_find_values(v, cx),
            _ => {}
        }
        cx.notify();
    }

    /// 小窓を開く（同じ物を押せば閉じる）
    fn q_open(&mut self, kind: PopKind, at: Point<Pixels>, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        if q.pop.as_ref().is_some_and(|p| p.0 == kind) {
            q.pop = None;
        } else {
            q.pop = Some((kind, at));
        }
        self.drop_inputs("q:");
        cx.notify();
    }

    /// Esc: 小窓を閉じる（閉じた物があれば true）
    pub(super) fn q_close_pop(&mut self) -> bool {
        let Some(q) = self.qs.as_mut() else { return false };
        let had = q.pop.take().is_some();
        if had {
            self.drop_inputs("q:");
        }
        had
    }

    /// 条件を作るの小窓を、列 c で開く（見出しの右押しの「この列で条件を作る」）
    pub(super) fn q_build_for(&mut self, c: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        let date = self.qs_ref().dates.iter().any(|d| d == c);
        let q = self.qs_mut();
        q.draft = Cond {
            column: c.into(),
            op: if date { "within_days".into() } else { "contains".into() },
            value: String::new(),
            key: String::new(),
            on: true,
        };
        q.pop = None;
        self.q_open(PopKind::Build, at, cx);
    }

    fn q_apply_draft(&mut self, save: bool, cx: &mut Context<Self>) {
        let d = self.qs_ref().draft.clone();
        if d.column.is_empty() || (needs_value(&d.op) && d.value.trim().is_empty()) {
            return;
        }
        if save {
            self.q_save_cond(d.clone(), cx);
        }
        self.q_close_pop();
        self.q_add(d, cx);
    }

    // ---------------------------------------------------------------- 値で絞る

    /// 列 c の値の一覧を開く（いまの選びに印。その列の条件は外して数える）
    pub(super) fn q_values_for(&mut self, c: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        let key = if self.qs_ref().dates.iter().any(|d| d == c) { "date" } else { "" };
        let picked: HashSet<String> = self
            .qs_ref()
            .conds
            .iter()
            .find(|x| x.column == c && x.op == "in" && x.key == key)
            .map(|x| in_list(&x.value).into_iter().collect())
            .unwrap_or_default();
        let q = self.qs_mut();
        q.vals = ValPick { column: c.into(), key: key.into(), picked, ..Default::default() };
        q.pop = None;
        self.q_open(PopKind::Values, at, cx);
        self.q_find_values("", cx);
    }

    fn q_find_values(&mut self, find: &str, cx: &mut Context<Self>) {
        let mut body = self.q_body(1, 1);
        let (col, key) = (self.qs_ref().vals.column.clone(), self.qs_ref().vals.key.clone());
        body["column"] = json!(col);
        body["key"] = json!(key);
        body["find"] = json!(find);
        let q = self.qs_mut();
        q.vals.gen += 1;
        q.vals.loading = true;
        let g = q.vals.gen;
        let t = api(cx).send(cx, "POST", "/api/quality/values", body);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let p = &mut me.qs_mut().vals;
                if p.gen != g {
                    return;
                }
                p.loading = false;
                if let Ok(v) = r {
                    p.list = v["values"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|x| (x["value"].as_str().unwrap_or("").to_string(), x["count"].as_i64().unwrap_or(0)))
                        .collect();
                    p.truncated = v["truncated"].as_bool().unwrap_or(false);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn q_apply_values(&mut self, cx: &mut Context<Self>) {
        let p = &self.qs_ref().vals;
        let (col, key) = (p.column.clone(), p.key.clone());
        // 一覧の並びで入れる（札に出る頭の 2 つが一覧と同じ順）
        let mut vs: Vec<String> = p.list.iter().filter(|x| p.picked.contains(&x.0)).map(|x| x.0.clone()).collect();
        let rest: Vec<String> = p.picked.iter().filter(|x| !vs.contains(x)).cloned().collect();
        vs.extend(rest);
        self.q_close_pop();
        if vs.is_empty() {
            self.q_set_conds(|v| v.retain(|x| !(x.column == col && x.op == "in")), cx);
        } else {
            let value = serde_json::to_string(&vs).unwrap_or_default();
            self.q_add(Cond { column: col, op: "in".into(), value, key, on: true }, cx);
        }
    }

    // ---------------------------------------------------------------- 書き出し（当たる全件）

    pub(super) fn q_export(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.qs_ref().exporting {
            return;
        }
        let total = self.qs_ref().count.unwrap_or(0);
        if total == 0 {
            model(cx).update(cx, |m, cx| m.set_status("書き出す行がありません（検索・条件を確かめてください）", true, cx));
            return;
        }
        // 読んである行で足りれば、そのまま書く
        if self.qs_ref().rows.len() >= total {
            self.q_write(kind, self.qs_ref().rows.clone(), window, cx);
            return;
        }
        self.qs_mut().exporting = true;
        model(cx).update(cx, |m, cx| m.set_status(format!("書き出す {} 行を読んでいます", fmt_n(total as u64)), false, cx));
        let pages = total.div_ceil(EXPORT_PAGE as usize) as i64;
        let tasks: Vec<_> = (1..=pages)
            .map(|p| {
                let b = self.q_body(p, EXPORT_PAGE);
                api(cx).send(cx, "POST", "/api/quality", b)
            })
            .collect();
        let kind = kind.to_string();
        let wh = window.window_handle();
        cx.spawn(async move |this, cx| {
            let mut all: Vec<Value> = vec![];
            let mut cols: Vec<String> = vec![];
            let mut err = None;
            for t in tasks {
                match t.await {
                    Ok(v) if v["error"].is_null() => {
                        cols = v["columns"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
                            .unwrap_or_default();
                        all.extend(v["rows"].as_array().cloned().unwrap_or_default());
                    }
                    Ok(v) => err = Some(v["error"].as_str().unwrap_or("").to_string()),
                    Err(e) => err = Some(e),
                }
            }
            let _ = cx.update_window(wh, |_, window, cx| {
                let _ = this.update(cx, |me, cx| {
                    me.qs_mut().exporting = false;
                    if let Some(e) = err {
                        model(cx).update(cx, |m, cx| m.set_status(format!("書き出せませんでした: {e}"), true, cx));
                        return;
                    }
                    let rows: Vec<Arc<Row>> = all
                        .iter()
                        .enumerate()
                        .map(|(i, r)| {
                            let mut row = Row { path: i.to_string(), ..Default::default() };
                            for (j, c) in cols.iter().enumerate() {
                                row.vals.insert(c.clone(), r[j].as_str().map(String::from).unwrap_or_default());
                            }
                            Arc::new(row)
                        })
                        .collect();
                    me.q_write(&kind, rows, window, cx);
                });
            });
        })
        .detach();
    }

    fn q_write(&mut self, kind: &str, rows: Vec<Arc<Row>>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.table();
        let q = self.qs_ref();
        let conds: Vec<String> = q.conds.iter().filter(|c| c.on).map(|c| c.text(t.label(&c.column))).collect();
        let cond = vec![
            vec!["表".into(), q.table.clone()],
            vec!["検索".into(), if q.search.is_empty() { "（なし）".into() } else { q.search.clone() }],
            vec!["条件".into(), if conds.is_empty() { "（なし）".into() } else { conds.join(" かつ ") }],
            vec!["並び".into(), self.sort_text(&t)],
        ];
        let tag = q.table.clone();
        self.write_export(kind, "品質異常", &tag, rows, cond, window, cx);
    }

    // ================================================================ 描く

    /// 表が出せないとき（読んでいる・元が無い・当たる行が無い）
    pub(super) fn q_empty(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.qs_ref();
        let msg: Div = if let Some((e, kind)) = &q.error {
            let head = match kind.as_str() {
                "no_source" => "品質データの元ファイルが決まっていません",
                "unreachable" => "品質データの元ファイルに届きません",
                _ => "品質データを読めませんでした",
            };
            div()
                .flex()
                .flex_col()
                .gap(u(6.))
                .items_center()
                .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::NG)).child(head))
                .child(div().max_w(u(560.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(e.clone()))
        } else if self.cols.is_empty() || q.count.is_none() {
            div().child("品質データを読んでいます…")
        } else {
            let on = q.conds.iter().filter(|c| c.on).count();
            let mut d = div().flex().flex_col().gap(u(8.)).items_center().child(div().font_weight(FontWeight::BOLD).child(
                if on > 0 || !q.search.is_empty() {
                    "検索・条件に当たる行がありません"
                } else {
                    "この表には行がありません"
                },
            ));
            // 「以内」の条件の手がかり（いちばん新しい日付・その条件だけなら何件か）
            for h in &q.hints {
                d = d.child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!(
                    "「{}」のいちばん新しい日付は {}（この条件だけなら {} 件）",
                    h["column"].as_str().unwrap_or(""),
                    h["newest"].as_str().unwrap_or("なし"),
                    h["alone"].as_i64().unwrap_or(0)
                )));
            }
            if on > 0 {
                d = d.child(
                    btn("qClearAll", "条件をすべて外す").on_click(cx.listener(|this, _, _, cx| this.q_set_conds(|v| v.clear(), cx))),
                );
            }
            d
        };
        div().flex().flex_1().items_center().justify_center().p(u(30.)).text_color(rgb(pal::SUB)).child(msg).into_any_element()
    }

    /// 元データの様子（写した時刻・古い・届かない）
    fn q_source_flag(&self) -> (String, Tone, String) {
        let s = &self.qs_ref().source;
        let at = |k: &str| {
            s[k].as_f64()
                .and_then(|t| chrono::DateTime::from_timestamp(t as i64, 0))
                .map(|d| d.with_timezone(&chrono::Local).format("%m/%d %H:%M").to_string())
        };
        let tipx = format!(
            "元: {}\n元の更新: {}\n手元へ写した: {}",
            s["configured"].as_str().unwrap_or(""),
            at("modified").unwrap_or_else(|| "—".into()),
            at("copied").unwrap_or_else(|| "—".into())
        );
        if let Some(n) = s["note"].as_str().filter(|n| !n.is_empty()) {
            return ("⚠ 前に写した物".into(), Tone::Warn, format!("{n}\n{tipx}"));
        }
        match at("modified") {
            Some(m) if s["stale"].as_bool() == Some(true) => {
                (format!("⚠ 元の更新 {m}"), Tone::Warn, format!("元が {} 時間より前から更新されていません\n{tipx}", s["staleHours"]))
            }
            Some(m) => (format!("元の更新 {m}"), Tone::Plain, tipx),
            None => (String::new(), Tone::Plain, tipx),
        }
    }

    /// 当たる件数の字（読んである行が少なければ添える）
    fn q_count_text(&self) -> String {
        let q = self.qs_ref();
        match q.count {
            Some(n) if q.rows.len() < n => format!("{} 件（{} 件を表示）", fmt_n(n as u64), fmt_n(q.rows.len() as u64)),
            Some(n) => format!("{} 件", fmt_n(n as u64)),
            None => String::new(),
        }
    }

    /// 帯の部品: 見ている表（表が 2 つ以上なら押して選べる）
    fn q_table_pick(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let q = self.qs_ref();
        div()
            .id("qTable")
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .child(div().text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child("表"))
            .child(div().text_size(u(14.)).font_weight(FontWeight::BOLD).child(if q.table.is_empty() {
                "—".to_string()
            } else {
                q.table.clone()
            }))
            .when(q.tables.len() > 1, |d| {
                d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("▾"))
                    .cursor_pointer()
                    .tooltip(tip("ほかの表を選ぶ"))
                    .on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.q_open(PopKind::Tables, e.position(), cx)))
            })
    }

    /// 帯の部品: 元データの札（無ければ None）
    fn q_source(&self) -> Option<Stateful<Div>> {
        let (src, tone, src_tip) = self.q_source_flag();
        (!src.is_empty()).then(|| div().id("qSrc").flex_none().child(crate::widgets::flag(src, tone)).tooltip(tip(src_tip)))
    }

    /// 帯の部品: 「＋ 条件」（条件を作るの小窓）
    fn q_cond_btn(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let n_on = self.qs_ref().conds.iter().filter(|c| c.on).count();
        let b = btn("qCond", if n_on > 0 { format!("＋ 条件（{n_on}）") } else { "＋ 条件".into() });
        self.q_ready(b)
            .tooltip(tip("列・比べ方・値で絞る（登録した条件もここから）。列の見出しを右押しすると、その列の値で絞れます"))
            .on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.q_open(PopKind::Build, e.position(), cx)))
    }

    /// 読めるまでは押せない見た目
    fn q_ready(&self, b: Stateful<Div>) -> Stateful<Div> {
        if self.cols.is_empty() {
            b.opacity(0.45).cursor_default()
        } else {
            b
        }
    }

    /// 帯の部品: 読み直す・表示列・CSV・Excel
    fn q_actions(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .child(
                self.q_ready(btn("qReload", "↻ 読み直す"))
                    .tooltip(tip(
                        "元の品質データが変わっていないか今すぐ確かめ、変わっていれば写し直して読み直す（ふだんは 1 分ごとに確かめます）",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
            )
            .child(
                self.q_ready(btn("lvCols", "表示列…"))
                    .tooltip(tip("出す列・並び・表示名・幅・値の整え方・計算で作る列・読み替え（ロット表と同じ表示列の設定）"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_cols(cx))),
            )
            .child(
                self.q_ready(btn("lvCsv", "CSV"))
                    .tooltip(tip("いまの検索・条件・並びに当たる全件を、表示列の見え方のまま CSV で保存"))
                    .on_click(cx.listener(|this, _, w, cx| this.export("csv", w, cx))),
            )
            .child(
                self.q_ready(btn_primary("lvXlsx", "Excel に出力"))
                    .tooltip(tip("いまの検索・条件・並びに当たる全件を、表示列の見え方のまま Excel（.xlsx）で保存"))
                    .on_click(cx.listener(|this, _, w, cx| this.export("xlsx", w, cx))),
            )
    }

    /// 条件の札 1 つ（押すと一時的に外す／効かせる・× で消す。外した札は ○ と取り消し線〈色だけで分けない〉）
    fn q_chip(&self, i: usize, c: &Cond, t: &Table, cx: &mut Context<Self>) -> Stateful<Div> {
        let label = c.text(t.label(&c.column));
        let on = c.on;
        div()
            .id(("qChip", i))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .pl(u(8.))
            .pr(u(2.))
            .py(u(1.))
            .rounded(u(12.))
            .border_1()
            .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
            .bg(rgb(if on { pal::ACCBG } else { pal::PANE }))
            .text_size(u(fs::SM))
            .whitespace_nowrap()
            .cursor_pointer()
            .tooltip(tip(if on {
                "押すと一時的に外す（消さない）"
            } else {
                "外している条件。押すと効かせる"
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.q_set_conds(|v| v[i].on = !v[i].on, cx)))
            .child(div().text_color(rgb(if on { pal::ACC } else { pal::FAINT })).child(if on { "✓" } else { "○" }))
            .child(div().text_color(rgb(if on { pal::TXT } else { pal::FAINT })).when(!on, |d| d.line_through()).child(label))
            .child(
                div()
                    .id(("qChipX", i))
                    .px(u(5.))
                    .rounded(u(9.))
                    .text_color(rgb(pal::SUB))
                    .hover(|s| s.bg(rgb(pal::DANGER_BG)).text_color(rgb(pal::DANGER)))
                    .tooltip(tip("この条件を消す"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.q_set_conds(
                            |v| {
                                v.remove(i);
                            },
                            cx,
                        )
                    }))
                    .child("×"),
            )
    }

    /// 条件の札をすべて（と「すべて外す」）
    fn q_chips(&self, t: &Table, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let conds = self.qs_ref().conds.clone();
        let mut out: Vec<AnyElement> = conds.iter().enumerate().map(|(i, c)| self.q_chip(i, c, t, cx).into_any_element()).collect();
        if !conds.is_empty() {
            out.push(
                crate::widgets::btn_link("qClear", "すべて外す")
                    .on_click(cx.listener(|this, _, _, cx| this.q_set_conds(|v| v.clear(), cx)))
                    .into_any_element(),
            );
        }
        out
    }

    /// 帯（表・数・検索・条件・元の様子・読み直す・表示列・書き出し）と、条件の札の段
    pub(super) fn q_bar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.table();
        let loading = self.qs_ref().loading;
        let has = !self.qs_ref().conds.is_empty();
        let row1 = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .child(self.q_table_pick(cx))
            .child(div().min_w_0().truncate().text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child(self.q_count_text()))
            .when(loading, |d| d.child(div().text_size(u(fs::SM)).text_color(rgb(pal::ACC)).child("読んでいます…")))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_end()
                    .items_center()
                    .gap(u(8.))
                    .min_w(u(640.))
                    .children(self.q_source())
                    .child(div().flex_1().min_w(u(120.)).max_w(u(300.)).child(Input::new(&self.search)))
                    .child(self.q_cond_btn(cx))
                    .child(self.q_actions(cx)),
            );
        let chips = self.q_chips(&t, cx);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(u(6.))
            .px(u(10.))
            .py(u(6.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(row1)
            .when(has, |d| d.child(div().flex().flex_wrap().items_center().gap(u(6.)).children(chips)))
            .into_any_element()
    }

    /// 小窓（条件を作る・値で絞る・表を選ぶ）
    pub(super) fn q_pops(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (kind, at) = self.qs.as_ref()?.pop.clone()?;
        let body = match kind {
            PopKind::Build => self.q_build_pop(window, cx),
            PopKind::Values => self.q_values_pop(window, cx),
            PopKind::Tables => self.q_tables_pop(cx),
        };
        let card = div()
            .id("qPop")
            .occlude()
            .flex()
            .flex_col()
            .bg(rgb(pal::PANE))
            .border_1()
            .border_color(rgb(pal::LINE))
            .rounded(u(6.))
            .shadow_lg()
            .text_color(rgb(pal::TXT))
            .text_size(u(fs::MD))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.q_close_pop();
                cx.notify();
            }))
            .child(body);
        Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(card)).with_priority(2).into_any_element())
    }

    fn q_tables_pop(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.qs_ref();
        let opts: Vec<AnyElement> = q
            .tables
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let n = name.clone();
                select_opt(("qTab", i), name.clone(), *name == q.table)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.q_close_pop();
                        this.qs_mut().table = n.clone();
                        this.sort = (String::new(), 1);
                        this.tgt = this.qs_ref().target();
                        this.view = None;
                        this.q_reset(cx);
                    }))
                    .into_any_element()
            })
            .collect();
        div().flex().flex_col().py(u(4.)).min_w(u(200.)).children(opts).into_any_element()
    }

    fn q_build_pop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.table();
        let cols = t.ordered(&t.all_columns(), &self.lot_col);
        let d = self.qs_ref().draft.clone();
        let cap =
            |s: &str| div().text_size(u(fs::XS)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).pb(u(2.)).child(s.to_string());
        // 1. 列
        let mut col_list =
            div().id("qColList").flex().flex_col().h(u(250.)).overflow_y_scroll().border_1().border_color(rgb(pal::LINE2)).rounded(u(4.));
        for (i, c) in cols.iter().enumerate() {
            let cc = c.clone();
            let date = self.qs_ref().dates.contains(c);
            col_list = col_list.child(
                select_opt(
                    ("qCol", i),
                    format!(
                        "{}{}",
                        t.label(c),
                        if date {
                            "　📅"
                        } else if t.is_computed(c) {
                            "　ƒ"
                        } else {
                            ""
                        }
                    ),
                    d.column == *c,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let date = this.qs_ref().dates.contains(&cc);
                    let q = this.qs_mut();
                    q.draft.column = cc.clone();
                    // 日付の列は「以内」から、ほかは「含む」から（いちばん使う比べ方）
                    if date && !q.draft.op.starts_with("within_") && q.draft.op != "date_range" {
                        q.draft.op = "within_days".into();
                    } else if !date && (q.draft.op.starts_with("within_") || q.draft.op == "date_range") {
                        q.draft.op = "contains".into();
                    }
                    cx.notify();
                })),
            );
        }
        // 2. 比べ方
        let mut op_list =
            div().id("qOpList").flex().flex_col().h(u(250.)).overflow_y_scroll().border_1().border_color(rgb(pal::LINE2)).rounded(u(4.));
        for (i, (op, label, _)) in OPS.iter().enumerate() {
            let o = op.to_string();
            op_list = op_list.child(
                select_opt(("qOp", i), label.trim_start_matches(['を', 'と', 'で', 'の', 'が']).to_string(), d.op == *op).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.qs_mut().draft.op = o.clone();
                        cx.notify();
                    }),
                ),
            );
        }
        // 3. 値
        let ex = OPS.iter().find(|o| o.0 == d.op).map(|o| o.2).unwrap_or("");
        let value = if needs_value(&d.op) {
            let e = self.input("q:value", &d.value, ex, window, cx);
            div().child(Input::new(&e)).into_any_element()
        } else {
            div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("値は要りません").into_any_element()
        };
        let ok = !d.column.is_empty() && (!needs_value(&d.op) || !d.value.trim().is_empty());
        let preview = if d.column.is_empty() {
            "列を選んでください".to_string()
        } else if needs_value(&d.op) && d.value.trim().is_empty() {
            "値を入れてください".to_string()
        } else {
            d.text(t.label(&d.column))
        };
        let apply = |b: Stateful<Div>| if ok { b } else { b.opacity(0.45).cursor_default() };
        let right = div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .w(u(240.))
            .child(cap("3. 値"))
            .child(value)
            .child(div().p(u(8.)).rounded(u(4.)).bg(rgb(pal::SURFACE_2)).text_size(u(fs::SM)).child(preview))
            .child(
                div()
                    .flex()
                    .gap(u(6.))
                    .child(apply(btn_primary("qApply", "絞る")).on_click(cx.listener(|this, _, _, cx| this.q_apply_draft(false, cx))))
                    .child(
                        apply(btn("qApplySave", "絞って登録"))
                            .tooltip(tip("この条件を登録しておく（次から下の「登録した条件」から 1 押しで足せます）"))
                            .on_click(cx.listener(|this, _, _, cx| this.q_apply_draft(true, cx))),
                    ),
            )
            .when(!d.column.is_empty(), |el| {
                let c = d.column.clone();
                el.child(
                    crate::widgets::btn_link("qToValues", "値を一覧から選ぶ…")
                        .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| this.q_values_for(&c, e.position(), cx))),
                )
            });
        let grid = div()
            .flex()
            .gap(u(10.))
            .child(div().flex().flex_col().w(u(200.)).child(cap("1. 列")).child(col_list))
            .child(div().flex().flex_col().w(u(150.)).child(cap("2. 比べ方")).child(op_list))
            .child(right);
        // 登録した条件
        let saved = self.qs_ref().saved.clone();
        let mut sv = div().flex().flex_wrap().gap(u(6.));
        for (i, c) in saved.iter().enumerate() {
            let cc = c.clone();
            let label = c.text(t.label(&c.column));
            sv = sv.child(
                crate::widgets::chip(
                    label,
                    None,
                    Some(
                        div()
                            .id(("qSavedX", i))
                            .px(u(4.))
                            .text_color(rgb(pal::SUB))
                            .hover(|s| s.text_color(rgb(pal::DANGER)))
                            .tooltip(tip("登録を消す"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.q_unsave(i, cx)
                            }))
                            .child("×")
                            .into_any_element(),
                    ),
                )
                .id(("qSaved", i))
                .cursor_pointer()
                .tooltip(tip("この条件で絞る"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.q_close_pop();
                    this.q_add(cc.clone(), cx)
                })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(u(10.))
            .p(u(12.))
            .child(div().font_weight(FontWeight::BOLD).child("条件で絞る"))
            .child(grid)
            .child(div().h(px(1.)).bg(rgb(pal::LINE2)))
            .child(cap("登録した条件（押すと足す）"))
            .child(if saved.is_empty() {
                div().text_size(u(fs::SM)).text_color(rgb(pal::FAINT)).child("まだありません（「絞って登録」で増えます）")
            } else {
                sv
            })
            .into_any_element()
    }

    fn q_values_pop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.table();
        let find = self.input("q:find", "", "値を探す（* ? が使えます）", window, cx);
        let p = &self.qs_ref().vals;
        let label = t.label(&p.column).to_string();
        let mut list =
            div().id("qValList").flex().flex_col().h(u(300.)).overflow_y_scroll().border_1().border_color(rgb(pal::LINE2)).rounded(u(4.));
        for (i, (v, n)) in p.list.iter().enumerate() {
            let vv = v.clone();
            let on = p.picked.contains(v);
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(8.))
                    .py(u(2.))
                    .hover(|s| s.bg(rgb(pal::ACCBG)))
                    .child(
                        check_label(("qVal", i), on, if v.is_empty() { "（空欄）".to_string() } else { v.clone() })
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let s = &mut this.qs_mut().vals.picked;
                                if !s.remove(&vv) {
                                    s.insert(vv.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(crate::theme::mono_font())
                            .text_size(u(fs::SM))
                            .text_color(rgb(pal::SUB))
                            .child(fmt_n(*n as u64)),
                    ),
            );
        }
        if p.list.is_empty() {
            list = list.child(div().p(u(10.)).text_color(rgb(pal::SUB)).child(if p.loading {
                "値を数えています…"
            } else {
                "当たる値がありません"
            }));
        }
        let n_pick = p.picked.len();
        let had = self.qs_ref().conds.iter().any(|x| x.column == p.column && x.op == "in");
        div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .p(u(12.))
            .w(u(340.))
            .child(div().font_weight(FontWeight::BOLD).child(format!("「{label}」の値で絞る")))
            .child(Input::new(&find))
            .child(list)
            .when(p.truncated, |d| {
                d.child(
                    div().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child("頭の 1,000 個だけ出しています（上の欄で探すと絞れます）"),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(btn("qValAll", "見えている値を全部").on_click(cx.listener(|this, _, _, cx| {
                        let p = &mut this.qs_mut().vals;
                        let all: Vec<String> = p.list.iter().map(|x| x.0.clone()).collect();
                        p.picked.extend(all);
                        cx.notify();
                    })))
                    .child(btn("qValNone", "選びを消す").on_click(cx.listener(|this, _, _, cx| {
                        this.qs_mut().vals.picked.clear();
                        cx.notify();
                    })))
                    .child(div().flex_1())
                    .child(if n_pick > 0 {
                        btn_primary("qValApply", format!("{n_pick} 個で絞る"))
                            .on_click(cx.listener(|this, _, _, cx| this.q_apply_values(cx)))
                    } else if had {
                        btn("qValApply", "この列の絞りを外す").on_click(cx.listener(|this, _, _, cx| this.q_apply_values(cx)))
                    } else {
                        crate::widgets::btn_off("qValApply", "値を選んでください")
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(column: &str, op: &str, value: &str) -> Cond {
        Cond { column: column.into(), op: op.into(), value: value.into(), key: String::new(), on: true }
    }

    #[test]
    fn condition_text_reads_naturally() {
        assert_eq!(c("不良名", "contains", "キズ").text("不良名"), "不良名：キズ を含む");
        assert_eq!(c("発生日", "within_days", "7").text("発生日"), "発生日：7 日以内");
        assert_eq!(c("備考", "empty", "").text("備考"), "備考：空欄");
        assert_eq!(c("不良名", "in", r#"["キズ","ヘゲ",""]"#).text("不良名"), "不良名：キズ・ヘゲ ほか 1 のどれか");
        assert_eq!(c("重量", "gte", "1000").text("重さ"), "重さ：1000 以上");
    }

    #[test]
    fn every_op_is_known_to_the_core() {
        for (op, _, _) in OPS {
            assert!(dt_core::quality::sql::OPS.contains(op), "{op}");
        }
    }
}
