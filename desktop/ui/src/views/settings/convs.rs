//! 変換表の頁（設定の窓）。表の中身・答え・保存は dt_core::conversions、聞く・直すは crate::convs。ここは見せ方と打ち込みだけ。
//!
//! 使い方の考え:
//! - **セルに打つだけ**: 条件も値も同じセルに字で打つ（`A・B`・`≦ 30`・`T で始まる`。読み書きは conversions::cell）。比べ方のボタンと、
//!   実データの値は、打っているセルのすぐ下に出る（書き方を思い出させない）
//! - **実データで確かめながら作る**: 行ごとの当たった件数と、まだ表に無い値を出し、押すと行になる
//! - **書きかけは消えない**: 表を替えても、窓を閉じても、保存するまでこの PC に残る（尋ねる窓を出さない）。保存した形は履歴から戻せる
//!
//! 打つ所はどれも同じ仕組み: ふだんは字、押すと入力欄になる（At が場所・text_at が字・put が書き戻し）。

use super::*;
use crate::convs::convs;
use crate::widgets::{btn_mini, btn_off, check_label, dismiss, float_below, seg, seg_btn};
use dt_core::conversions::{self, cell, Input as Reads, Row, Table, Test, Tried, INPUTS_MAX};
use gpui::{actions, Subscription};
use gpui_component::input::InputEvent;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod draw;

actions!(dt_conv, [CellNext, CellPrev, CellDown, CellUp, CellPaste]);

/// 打っているセルの中のキー（表計算と同じ: Tab で右・Enter と ↓ で下・↑ で上・Ctrl+V で何行でも貼る）
pub fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding;
    const IN: Option<&str> = Some("ConvCell > Input");
    cx.bind_keys([
        KeyBinding::new("tab", CellNext, IN),
        KeyBinding::new("shift-tab", CellPrev, IN),
        KeyBinding::new("down", CellDown, IN),
        KeyBinding::new("up", CellUp, IN),
        KeyBinding::new("ctrl-v", CellPaste, IN),
    ]);
}

/// 打ち込む場所。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum At {
    /// 表の名前・足す項目の名前・どれにも当たらないときの字
    Name,
    Added,
    Other,
    /// 読む項目 i の見出し・項目の名前の候補
    Head(usize),
    Columns(usize),
    /// 行 r の、読む項目 i の条件・出す値
    When(usize, usize),
    Out(usize),
    /// 試す値
    Try(usize),
    /// 一覧の絞り込み
    Find,
}

struct Edit {
    at: At,
    input: Entity<InputState>,
    _sub: Subscription,
}

/// 書きかけの表と、元にした形の版（保存で、間にほかの人が直していないかを見る）。
struct Draft {
    table: Table,
    base: String,
}

/// どれにも当たらないとき、元の値を出す決まりの字（表の中では式 =[1 つ目の項目]）
const KEEP: &str = "元の値のまま";

/// 実データの値の組と件数（どの項目を読むかごとに 1 度聞く）。
type Samples = Arc<Vec<(Vec<String>, u64)>>;

/// 右の面: 表を直す・履歴・取り込む前の確かめ。
#[derive(Default)]
enum Side {
    #[default]
    Edit,
    History(Option<Res<Vec<Value>>>),
    /// 取り込む表と、入れるか
    Import(Vec<(Table, bool)>),
}

/// 開いている小窓。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pop {
    Head(usize),
    /// 「＋ 新しい変換表」の小窓（true = まだ 1 つも無い所の案内のボタンから）
    New(bool),
}

#[derive(Default)]
pub struct Page {
    drafts: BTreeMap<String, Draft>,
    /// 選んでいる表（id。まだ保存していない表は「新N」）
    cur: String,
    made: usize,
    edit: Option<Edit>,
    side: Side,
    pop: Option<Pop>,
    find: String,
    tries: Vec<String>,
    seen: HashMap<String, Samples>,
    asking: HashSet<String>,
    /// 読んだデータにある項目の名前（選ぶ並び）
    known: Vec<String>,
    tried: RefCell<Option<(Table, usize, Arc<Tried>)>>,
    note: Option<(bool, String)>,
    busy: bool,
}

impl Page {
    /// 書きかけの表の数（頁の見出しの札）。
    pub(super) fn unsaved(&self) -> usize {
        self.drafts.len()
    }
}

fn find_table(id: &str) -> Option<Table> {
    conversions::current().tables.iter().find(|t| t.id == id).cloned()
}

fn samples_key(t: &Table) -> String {
    t.inputs.iter().map(|i| i.columns.join("\u{1}")).collect::<Vec<_>>().join("\u{2}")
}

/// 比べ方だけを替えた字（値は残す）。
fn with_op(text: &str, op: &str) -> String {
    let vals = cell::parse(text).ok().and_then(|t| t.into_iter().next()).map(|t| match t.op.as_str() {
        "range" => [t.min, t.max].into_iter().filter(|v| !v.is_null()).collect(),
        _ => t.v,
    });
    let v: Vec<Value> = vals.unwrap_or_default();
    match op {
        "" => String::new(),
        "range" => match &v[..] {
            [a, b, ..] => format!("{} 〜 {}", s(a), s(b)),
            [a] => format!("≦ {}", s(a)),
            [] => "≦ ".into(),
        },
        _ => {
            let t = Test { op: op.into(), v, ..Default::default() };
            match (t.blank(), op) {
                (true, "ne") => "≠ ".into(),
                (true, "starts") => "*".into(),
                (true, "contains") => "**".into(),
                (true, _) => String::new(),
                _ => cell::show(&[t]),
            }
        }
    }
}

impl SettingsWindow {
    // ------------------------------------------------------------ 表と書きかけ
    pub(super) fn conv_load(&mut self, cx: &mut Context<Self>) {
        convs(cx).update(cx, |c, cx| c.call("GET", "", "", json!({}), cx, |_, _, _| {}));
        self.conv.note = None;
        // 前に聞いたときから、読み込んだデータが増えているかもしれない
        self.conv.seen.clear();
        if self.conv_now().is_none() {
            let first = conversions::current().tables.first().map(|t| t.id.clone());
            self.conv.cur = first.or_else(|| self.conv.drafts.keys().next().cloned()).unwrap_or_default();
        }
        self.conv_ask(cx);
    }

    /// 一覧に出す表（書きかけはその形で）。→ (id, 表, 書きかけか)
    fn conv_list_of(&self) -> Vec<(String, Table, bool)> {
        let d = &self.conv.drafts;
        let mut out: Vec<_> = conversions::current()
            .tables
            .iter()
            .map(|t| (t.id.clone(), d.get(&t.id).map_or(t, |x| &x.table).clone(), d.contains_key(&t.id)))
            .collect();
        out.extend(d.iter().filter(|x| find_table(x.0).is_none()).map(|(k, x)| (k.clone(), x.table.clone(), true)));
        out
    }

    fn conv_now(&self) -> Option<Table> {
        let id = &self.conv.cur;
        self.conv.drafts.get(id).map(|d| d.table.clone()).or_else(|| find_table(id))
    }

    fn conv_pick(&mut self, id: &str, cx: &mut Context<Self>) {
        let c = &mut self.conv;
        (c.cur, c.edit, c.pop, c.note, c.side) = (id.into(), None, None, None, Side::Edit);
        c.tries.clear();
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.conv_ask(cx);
        cx.notify();
    }

    /// 選んでいる表を直す（元の形に戻れば、書きかけでなくなる）。
    fn conv_change(&mut self, f: impl FnOnce(&mut Table), cx: &mut Context<Self>) {
        let Some(mut t) = self.conv_now() else { return };
        f(&mut t);
        let id = self.conv.cur.clone();
        let saved = find_table(&id);
        if saved.as_ref().is_some_and(|b| b.same(&t)) {
            self.conv.drafts.remove(&id);
        } else {
            let base = saved.map(|b| b.at).unwrap_or_default();
            self.conv.drafts.entry(id).or_insert(Draft { table: Table::default(), base }).table = t;
        }
        self.conv.note = None;
        self.conv_ask(cx);
        cx.notify();
    }

    fn conv_add(&mut self, t: Table, cx: &mut Context<Self>) {
        self.conv.made += 1;
        let id = format!("新{}", self.conv.made);
        self.conv.drafts.insert(id.clone(), Draft { table: t, base: String::new() });
        self.conv_pick(&id, cx);
    }

    /// 項目 column を読み替える新しい表を、実データの値を行に並べて開く（ほかの画面からも呼ぶ）。
    pub fn conv_for_column(&mut self, column: &str, cx: &mut Context<Self>) {
        let mut t = Table::for_column(column);
        let names: Vec<String> = self.conv_list_of().into_iter().map(|x| x.1.name).collect();
        let mut n = 1;
        while names.contains(&t.name) {
            n += 1;
            t.name = format!("{column} {n}");
        }
        self.conv_add(t, cx);
    }

    /// 名前の表を開く（ロット表の「この列の作り方」から）。
    pub fn conv_open(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some((id, ..)) = self.conv_list_of().into_iter().find(|x| x.1.name == name) {
            self.conv_pick(&id, cx);
        }
    }

    // ------------------------------------------------------------ 実データ
    /// 読む項目の実例を聞く（品質異常・作業実績の手元の写しと、開いているロット表）。
    fn conv_ask(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.conv_now() else { return };
        let key = samples_key(&t);
        if self.conv.seen.contains_key(&key) || !self.conv.asking.insert(key.clone()) {
            return;
        }
        let inputs: Vec<Vec<String>> = t.inputs.iter().map(|i| i.columns.clone()).collect();
        let (lots, cols) = views(cx).lot_table.read(cx).conv_samples(&inputs);
        let ask = api(cx).send(cx, "POST", "/api/quality/samples", json!({"inputs": inputs}));
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |me, cx| {
                let mut all = lots;
                let mut known = cols;
                if let Ok(v) = &r {
                    for x in v["samples"].as_array().into_iter().flatten() {
                        let k: Vec<String> = x[0].as_array().into_iter().flatten().map(s).collect();
                        *all.entry(k).or_default() += x[1].as_u64().unwrap_or(0);
                    }
                    known.extend(v["columns"].as_array().into_iter().flatten().map(s));
                }
                for c in known {
                    if !me.conv.known.contains(&c) {
                        me.conv.known.push(c);
                    }
                }
                me.conv.asking.remove(&key);
                let mut all: Vec<_> = all.into_iter().collect();
                all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                me.conv.seen.insert(key, Arc::new(all));
                cx.notify();
            });
        })
        .detach();
    }

    fn conv_samples(&self, t: &Table) -> Option<Samples> {
        self.conv.seen.get(&samples_key(t)).cloned()
    }

    /// 実データを表に当てた結果（表と実データが同じ間は使い回す）。
    fn conv_tried(&self, t: &Table) -> Arc<Tried> {
        let sm = self.conv_samples(t).unwrap_or_default();
        let at = Arc::as_ptr(&sm) as usize;
        let mut kept = self.conv.tried.borrow_mut();
        if let Some((a, b, x)) = kept.as_ref().filter(|k| k.1 == at && k.0 == *t) {
            let _ = (a, b);
            return x.clone();
        }
        let x = Arc::new(conversions::try_on(t, &sm));
        *kept = Some((t.clone(), at, x.clone()));
        x
    }

    /// まだ表に無い値の組（件数の多い順。全部が空の組は除く）。
    fn conv_missed(&self, tr: &Tried) -> Vec<(Vec<String>, u64)> {
        tr.samples.iter().filter(|x| x.2.is_none() && x.0.iter().any(|v| !v.is_empty())).map(|x| (x.0.clone(), x.1)).collect()
    }

    /// 値の組を行にする。
    fn conv_rows_from(&mut self, list: &[Vec<String>], cx: &mut Context<Self>) {
        self.conv_change(
            |t| {
                for vs in list {
                    let when = t.inputs.iter().zip(vs).filter(|x| !x.1.is_empty()).map(|(i, v)| (i.name.clone(), vec![Test::eq(v)]));
                    let when = when.collect();
                    t.rows.push(Row { when, out: String::new() });
                }
            },
            cx,
        );
    }

    // ------------------------------------------------------------ 打ち込み
    fn conv_text(&self, at: At) -> String {
        let t = self.conv_now().unwrap_or_default();
        match at {
            At::Name => t.name,
            At::Added => t.apply.column,
            At::Other if t.keeps_other() => KEEP.into(),
            At::Other => t.other,
            At::Head(i) => t.inputs.get(i).map(|x| x.name.clone()).unwrap_or_default(),
            At::Columns(i) => t.inputs.get(i).map(|x| x.columns.join("・")).unwrap_or_default(),
            At::When(r, i) => {
                let of = t.inputs.get(i).zip(t.rows.get(r)).and_then(|(i, r)| r.when.get(&i.name));
                of.map(|x| cell::show(x)).unwrap_or_default()
            }
            At::Out(r) => t.rows.get(r).map(|x| x.out.clone()).unwrap_or_default(),
            At::Try(i) => self.conv.tries.get(i).cloned().unwrap_or_default(),
            At::Find => self.conv.find.clone(),
        }
    }

    fn conv_put(&mut self, at: At, text: &str, cx: &mut Context<Self>) {
        let v = text.trim().to_string();
        let split = |v: &str| v.split('・').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>();
        match at {
            At::Try(i) => {
                self.conv.tries.resize(self.conv.tries.len().max(i + 1), String::new());
                self.conv.tries[i] = v;
                cx.notify();
            }
            At::Find => {
                self.conv.find = v;
                cx.notify();
            }
            At::When(r, i) => {
                let (tests, odd) = match cell::parse(&v) {
                    Ok(x) => (x, None),
                    // 読めない書き方は捨てずに、その字と比べる
                    Err(e) => (vec![Test::eq(&v)], Some(format!("{e} いまは「{v}」という字と比べます。"))),
                };
                self.conv_change(
                    |t| {
                        let Some(name) = t.inputs.get(i).map(|x| x.name.clone()) else { return };
                        let Some(row) = t.rows.get_mut(r) else { return };
                        match tests.is_empty() {
                            true => row.when.remove(&name),
                            false => row.when.insert(name, tests),
                        };
                    },
                    cx,
                );
                self.conv.note = odd.map(|e| (false, e));
            }
            At::Head(i) => self.conv_change(
                |t| {
                    if v.is_empty() || t.inputs.iter().enumerate().any(|(j, x)| j != i && x.name == v) {
                        return;
                    }
                    let Some(old) = t.inputs.get_mut(i).map(|x| std::mem::replace(&mut x.name, v.clone())) else { return };
                    // 見出しを替えても、条件と式はその項目を読み続ける
                    let (a, b) = (format!("[{old}]"), format!("[{v}]"));
                    let fix = |o: &mut String| {
                        if o.starts_with('=') {
                            *o = o.replace(&a, &b)
                        }
                    };
                    fix(&mut t.other);
                    for r in &mut t.rows {
                        fix(&mut r.out);
                        if let Some(x) = r.when.remove(&old) {
                            r.when.insert(v.clone(), x);
                        }
                    }
                },
                cx,
            ),
            _ => self.conv_change(
                |t| match at {
                    At::Name => t.name = v,
                    At::Added => t.apply.column = v,
                    At::Other if v == KEEP => t.other = t.inputs.first().map(|i| format!("=[{}]", i.name)).unwrap_or_default(),
                    At::Other => t.other = v,
                    At::Out(r) => {
                        if let Some(r) = t.rows.get_mut(r) {
                            r.out = v
                        }
                    }
                    At::Columns(i) => {
                        if let Some(x) = t.inputs.get_mut(i) {
                            x.columns = split(&v)
                        }
                    }
                    _ => {}
                },
                cx,
            ),
        }
    }

    /// 場所 at を打てるようにする（打っていた所は書き戻す）。
    fn conv_edit(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.conv_done(cx);
        let text = self.conv_text(at);
        let hint = match at {
            At::When(..) => "問わない（空のまま）",
            At::Out(_) => "出す値",
            At::Name => "変換表の名前",
            At::Added => "足す項目の名前",
            At::Columns(_) => "項目の名前（・で区切ると、先にある物を読む）",
            At::Try(_) => "値",
            At::Find => "表・項目・値で探す",
            _ => "",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(text));
        let sub = cx.subscribe_in(&input, window, move |me, e, ev: &InputEvent, window, cx| {
            // 前の欄の離れた知らせが、次の欄を閉じないように
            if !me.conv.edit.as_ref().is_some_and(|x| x.input == *e) {
                return;
            }
            match ev {
                InputEvent::Change if at == At::Find => {
                    me.conv.find = e.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => me.conv_move(1, 0, window, cx),
                InputEvent::Blur if at != At::Find => me.conv_done(cx),
                _ => {}
            }
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.conv.edit = Some(Edit { at, input, _sub: sub });
        cx.notify();
    }

    /// 打っている欄を書き戻して閉じる。
    fn conv_done(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.conv.edit.take() {
            let v = e.input.read(cx).value().to_string();
            if v != self.conv_text(e.at) {
                self.conv_put(e.at, &v, cx);
            }
            cx.notify();
        }
    }

    /// 打っているセルから、下へ rows・右へ cols 動く（最後の行の下は、新しい行）。
    fn conv_move(&mut self, rows: isize, cols: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.conv.edit.as_ref().map(|e| e.at) else { return };
        self.conv_done(cx);
        let Some(t) = self.conv_now() else { return };
        let wide = t.inputs.len() + 1;
        let (r, c) = match at {
            At::When(r, i) => (r, i),
            At::Out(r) => (r, wide - 1),
            _ => return,
        };
        let n = (r * wide + c) as isize + cols + rows * wide as isize;
        if n < 0 {
            return;
        }
        let (r, c) = (n as usize / wide, n as usize % wide);
        if r >= t.rows.len() {
            // 空の行を重ねて足さない
            if t.rows.last().is_some_and(|x| x.when.is_empty() && x.out.is_empty()) {
                return;
            }
            self.conv_change(|t| t.rows.push(Row::default()), cx);
        }
        self.conv_edit(if c + 1 == wide { At::Out(r) } else { At::When(r, c) }, window, cx);
    }

    /// 貼り付け: 表計算の何行か（タブ・改行がある字）なら行にする。1 つの値なら入力欄に任せる。
    fn conv_paste(&mut self, always: bool, cx: &mut Context<Self>) -> bool {
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        let many = text.contains('\t') || text.trim_end().contains('\n');
        if text.trim().is_empty() || !(many || always) {
            if always {
                self.conv.note =
                    Some((false, "コピーした表がありません。Excel などで「元の値・出す値」の列を選んでコピーしてください。".into()));
                cx.notify();
            }
            return false;
        }
        let Some(t) = self.conv_now() else { return false };
        self.conv.edit = None;
        let rows = conversions::parse_paste(&text, &t.inputs);
        let n = rows.len();
        self.conv_change(
            |t| {
                t.rows.retain(|r| !(r.when.is_empty() && r.out.is_empty()));
                t.rows.extend(rows);
            },
            cx,
        );
        self.conv.note = Some((true, format!("{n} 行を貼り付けました（まだ保存していません）")));
        true
    }

    // ------------------------------------------------------------ 保存・消す・履歴・取り込み・書き出し
    /// 直す問い合わせ。できたら ok を呼び、結果の言葉を下の帯に出す。
    fn conv_send(
        &mut self,
        method: &'static str,
        path: &'static str,
        query: String,
        body: Value,
        cx: &mut Context<Self>,
        ok: impl FnOnce(&mut Self, &Value, &mut Context<Self>) -> String + 'static,
    ) {
        self.conv.busy = true;
        let me = cx.entity().downgrade();
        convs(cx).update(cx, |c, cx| {
            c.call(method, path, &query, body, cx, move |_, r, cx| {
                let _ = me.update(cx, |me, cx| {
                    me.conv.busy = false;
                    me.conv.note = Some(match r {
                        Ok(v) => (true, ok(me, &v, cx)),
                        Err(e) => (false, e),
                    });
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    fn conv_save(&mut self, cx: &mut Context<Self>) {
        self.conv_done(cx);
        let id = self.conv.cur.clone();
        let Some(d) = self.conv.drafts.get(&id) else { return };
        let t = d.table.clone();
        let body = json!({"table": t, "base": d.base});
        self.conv_send("POST", "", String::new(), body, cx, move |me, v, cx| {
            me.conv.drafts.remove(&id);
            me.conv.cur = s(&v["id"]);
            me.conv_ask(cx);
            format!("✓ 「{}」を保存しました", t.name)
        });
    }

    fn conv_drop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.conv.cur.clone();
        let Some(saved) = find_table(&id) else {
            self.conv.drafts.remove(&id);
            self.conv.cur.clear();
            return self.conv_load(cx);
        };
        let q = format!("変換表「{}」を消しますか？ 当たっていた項目は元の値に戻ります（履歴から戻せます）。", saved.name);
        self.confirm(q, "消す", window, cx, move |me, cx| {
            let query = crate::api::q(&[("id", &id)]);
            me.conv_send("DELETE", "", query, json!({}), cx, move |me, _, cx| {
                me.conv.drafts.remove(&id);
                me.conv.cur.clear();
                me.conv_load(cx);
                format!("「{}」を消しました（左の「履歴」で戻せます）", saved.name)
            });
        });
    }

    /// 履歴の 1 件の、直す前の形に戻す（その表の書きかけだけを捨てる。ほかの表の書きかけは残す）。
    fn conv_back_to(&mut self, no: String, id: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let lost = if self.conv.drafts.contains_key(&id) { "書きかけは消えます。" } else { "" };
        let q = format!("変換表「{name}」を、この直しの前の形に戻しますか？ {lost}全員の PC に当たります（戻したことも履歴に残ります）。");
        self.confirm(q, "戻す", window, cx, move |me, cx| {
            me.conv_send("POST", "/back", String::new(), json!({"no": no}), cx, move |me, _, cx| {
                me.conv.drafts.remove(&id);
                me.conv.side = Side::Edit;
                me.conv_load(cx);
                format!("✓ 「{name}」を前の形に戻しました")
            })
        });
    }

    fn conv_history(&mut self, cx: &mut Context<Self>) {
        self.conv.side = Side::History(None);
        let t = api(cx).get(cx, "/api/conversions/history", String::new());
        cx.spawn(async move |this, cx| {
            let r = t.await.map(|v| v["points"].as_array().cloned().unwrap_or_default());
            let _ = this.update(cx, |me, cx| {
                if matches!(me.conv.side, Side::History(_)) {
                    me.conv.side = Side::History(Some(r));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn conv_import(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("変換表のファイルを選ぶ".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(p) = paths.into_iter().next() else { return };
            let r = cx
                .background_spawn(async move {
                    let text = std::fs::read_to_string(&p).map_err(|e| format!("{} を読めません: {e}", p.display()))?;
                    conversions::parse_file(&text)
                })
                .await;
            let _ = this.update(cx, |me, cx| {
                match r {
                    Ok(list) => me.conv_incoming(list),
                    Err(e) => me.conv.note = Some((false, e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 取り込む前の確かめを出す（いまと同じ表は、初めから外しておく）。
    fn conv_incoming(&mut self, list: Vec<Table>) {
        let now = conversions::current();
        let list = list.into_iter().map(|t| {
            let same = now.get(&t.name).is_some_and(|x| x.same(&t));
            (t, !same)
        });
        self.conv.side = Side::Import(list.collect());
        self.conv.note = None;
    }

    fn conv_take(&mut self, cx: &mut Context<Self>) {
        let Side::Import(list) = &self.conv.side else { return };
        let take: Vec<Table> = list.iter().filter(|x| x.1).map(|x| x.0.clone()).collect();
        let n = take.len();
        self.conv_send("POST", "/import", String::new(), json!({"tables": take}), cx, move |me, _, cx| {
            me.conv.side = Side::Edit;
            if let Some(id) = take.first().and_then(|t| conversions::current().get(&t.name).map(|x| x.id.clone())) {
                me.conv_pick(&id, cx);
            }
            format!("✓ {n} 個の変換表を取り込みました")
        });
    }

    fn conv_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = chrono::Local::now();
        let v = json!({"kind": "conversions", "version": 1, "savedAt": now.format("%Y-%m-%dT%H:%M:%S").to_string(),
                       "items": conversions::current().tables});
        let bytes = serde_json::to_vec_pretty(&v).unwrap_or_default();
        crate::save::save_file(&format!("変換表_{}.json", now.format("%Y%m%d_%H%M")), bytes, window, cx);
    }
}

/// 設定の窓を変換表の頁で開く（column: その項目を読み替える新しい表・name: その表）。
pub fn open_convs(column: Option<&str>, name: Option<&str>, cx: &mut App) {
    let w = views(cx).settings;
    w.update(cx, |me, cx| {
        (me.open, me.shown) = (true, true);
        me.load_me(cx);
        me.show(super::Page::Convs, cx);
        match (column, name) {
            (Some(c), _) => me.conv_for_column(c, cx),
            (_, Some(n)) => me.conv_open(n, cx),
            _ => {}
        }
        cx.notify();
    });
}

/// 撮影・測りの見本（作り物の表を、本物と同じ道で取り込む）。
pub fn demo(cx: &mut App) {
    let v = json!([
        {"name": "処置の記号", "inputs": [{"name": "処置", "type": "text", "columns": ["処置", "処置内容"]}],
         "rows": [{"when": {"処置": [{"op": "eq", "v": ["保留"]}]}, "out": "保"}, {"when": {"処置": [{"op": "eq", "v": ["手入れ"]}]}, "out": "手"},
                  {"when": {"処置": [{"op": "eq", "v": ["格下げ"]}]}, "out": "格"}],
         "other": "=[処置]", "apply": {"mode": "replace"}, "loose": true},
        {"name": "設備の呼び名", "inputs": [{"name": "設備", "type": "text", "columns": ["設備"]}],
         "rows": [{"when": {"設備": [{"op": "eq", "v": ["CR1"]}]}, "out": "冷延 1 号"}, {"when": {"設備": [{"op": "eq", "v": ["CR2"]}]}, "out": "冷延 2 号"},
                  {"when": {"設備": [{"op": "eq", "v": ["L-1"]}]}, "out": "矯正 1 号"}, {"when": {"設備": [{"op": "eq", "v": ["L-2"]}]}, "out": "矯正 2 号"}],
         "other": "=[設備]", "apply": {"mode": "replace"}},
        {"name": "確かめる急ぎ", "inputs": [{"name": "不良区分", "type": "text", "columns": ["不良区分"]}, {"name": "板厚", "type": "num", "columns": ["板厚"]},
                                       {"name": "備考", "type": "text", "columns": ["備考"]}],
         "rows": [{"when": {"備考": [{"op": "eq", "v": ["客先指摘", "再発"]}]}, "out": "急ぐ"},
                  {"when": {"不良区分": [{"op": "eq", "v": ["寸法", "形状"]}], "板厚": [{"op": "range", "max": "0.5"}]}, "out": "急ぐ"},
                  {"when": {"不良区分": [{"op": "eq", "v": ["寸法", "形状"]}]}, "out": "その日のうち"},
                  {"when": {"不良区分": [{"op": "starts", "v": ["表"]}], "板厚": [{"op": "range", "min": "0.8", "max": "1.2"}]}, "out": "その日のうち"}],
         "other": "ふつう", "apply": {"mode": "add", "column": "急ぎ", "place": "after"}},
        {"name": "品種のまとまり", "inputs": [{"name": "品種", "type": "text", "columns": ["品種"]}],
         "rows": [{"when": {"品種": [{"op": "starts", "v": ["SUS"]}]}, "out": "ステンレス"}, {"when": {"品種": [{"op": "starts", "v": ["A"]}]}, "out": "アルミ"}],
         "other": "", "apply": {"mode": "add", "column": "", "place": "end", "auto": false}}
    ]);
    convs(cx).update(cx, |c, cx| c.call("POST", "/import", "", json!({"tables": v}), cx, |_, _, _| {}));
}

/// 撮影の場面。
pub(super) fn scenes() -> Vec<Scene> {
    fn at(name: &'static str, cx: &mut App, then: impl FnOnce(&mut SettingsWindow, &mut Window, &mut Context<SettingsWindow>) + 'static) {
        demo(cx);
        let copy = api(cx).send(cx, "POST", "/api/quality/refresh", json!({"role": "quality"}));
        let w = views(cx).settings;
        let win = cx.active_window().or_else(|| cx.windows().first().copied());
        cx.spawn(async move |cx| {
            let _ = copy.await;
            cx.background_executor().timer(Duration::from_millis(500)).await;
            cx.update(|cx| open_convs(None, Some(name), cx));
            cx.background_executor().timer(Duration::from_millis(900)).await;
            if let Some(win) = win {
                let _ = win.update(cx, |_, window, cx| w.update(cx, |me, cx| then(me, window, cx)));
            }
        })
        .detach();
    }
    let sc = |name, run| Scene { name, run, settle_ms: 2600 };
    vec![
        // コードの読み替え（まだ表に無い値が 1 つある）
        sc("convs", |_, cx| at("処置の記号", cx, |_, _, _| {})),
        // いくつかの項目からの判定・書きかけ
        sc("convs-rules", |_, cx| {
            at("確かめる急ぎ", cx, |me, _, cx| {
                me.conv_put(At::Out(3), "ふつう", cx);
                me.conv_put(At::Try(0), "形状", cx);
                me.conv_put(At::Try(1), "0.4", cx);
            })
        }),
        // 条件のセルを打っている所
        sc("convs-cell", |_, cx| at("確かめる急ぎ", cx, |me, w, cx| me.conv_edit(At::When(1, 0), w, cx))),
        // どれにも当たらないときの出し方
        sc("convs-other", |_, cx| at("処置の記号", cx, |me, w, cx| me.conv_edit(At::Other, w, cx))),
        // 読む項目の小窓
        sc("convs-head", |_, cx| {
            at("確かめる急ぎ", cx, |me, _, cx| {
                me.conv.pop = Some(Pop::Head(1));
                cx.notify();
            })
        }),
        // 履歴（1 つ直してから）
        sc("convs-history", |_, cx| {
            at("処置の記号", cx, |_, _, cx| {
                let mut t = conversions::current().tables[1].clone();
                t.rows[0].out = "冷延 1".into();
                t.rows.truncate(3);
                convs(cx).update(cx, |c, cx| c.call("POST", "/import", "", json!({"tables": [t]}), cx, |_, _, _| {}));
                cx.spawn(async move |me, cx| {
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    let _ = me.update(cx, |me, cx| me.conv_history(cx));
                })
                .detach();
            })
        }),
        sc("convs-import", |_, cx| {
            at("処置の記号", cx, |me, _, cx| {
                let mut t = conversions::current().tables.clone();
                t[1].rows[0].out = "冷延 1".into();
                t.remove(3);
                t.push(Table { name: "取り込む新しい表".into(), ..t[0].clone() });
                me.conv_incoming(t);
                cx.notify();
            })
        }),
        // 1 つも無い（初めて開いた所）
        // まだ 1 つも無い（前の場面の表は消してから）
        sc("convs-empty", |_, cx| {
            convs(cx).update(cx, |c, cx| {
                for t in conversions::current().tables.iter() {
                    c.call("DELETE", "", &crate::api::q(&[("id", &t.id)]), json!({}), cx, |_, _, _| {});
                }
            });
            open_convs(None, None, cx)
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_the_way_to_compare_keeps_the_values() {
        assert_eq!(with_op("A・B", "ne"), "≠ A・B");
        assert_eq!(with_op("≠ A・B", "eq"), "A・B");
        assert_eq!(with_op("T", "starts"), "T で始まる");
        assert_eq!(with_op("30", "range"), "≦ 30");
        assert_eq!(with_op("8 〜 10", "eq"), "8・10");
        assert_eq!(with_op("A", "empty"), "空欄");
        assert_eq!(with_op("A", ""), "");
        assert_eq!(with_op("", "range"), "≦ ");
    }
}
