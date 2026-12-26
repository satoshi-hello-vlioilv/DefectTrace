//! ロットの木（左のブロック「ロット」。版 4.14 の app.js の tree を移した物）。
//!
//! 設備 → 年 → 月 → 日 → ロット。節を押すと子を読み（/api/children）、ロットの行には一覧の項目（表示項目の「一覧」）と
//! 旗（多量・上限・時刻・画像なし）を後から埋める（/api/lotsum を 30 件ずつ）。日の行には、その日のロットの数と多量・画像なしの数。
//! 上の欄で絞り込み（ロットNo・時刻・項目の値・「多量」「画像なし」などの言葉）、「項目▾」で一覧の表示項目の置き場を出す
//! （表示項目をドラッグしている間も出す）。前に開いたロット（この PC の覚え）は、起動したら木を開いて開き直す。
//!
//! ロット表の窓では、押した節を開いて表の範囲にする（今の範囲の節を押したときだけ畳む）。画像の窓では開く・畳むだけ。
//! 数万のロットでも止まらないよう、見えている行だけを描く（uniform_list）。

mod find;
mod watch;

use self::find::Find;
use crate::api::{api, q};
use crate::keys::{KeySpot, Spot};
use crate::marks::marks;
use crate::model::{last_lot, model, Lot, Mode, ModelEvent};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::layout::block;
use crate::views::pins::{self, dragging, pin_text};
use crate::views::{views, Scene};
use crate::widgets::{btn_link, btn_mini, flag, hint, measure, tip, Tone};
use dt_core::findlot::RECENT_DAYS;
use dt_core::text::text_of;
use gpui::prelude::*;
use gpui::{
    div, px, rgb, uniform_list, AnyElement, App, AppContext, Context, ElementId, Entity, FontWeight, ScrollStrategy, SharedString, Task,
    UniformListScrollHandle, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// 曜日（日の節の名前 10/25 (日)）。
const WD: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

/// フォルダの名前を木の見出しにする（2026_10_25 → 10/25 (日)・2026_10 → 2026/10・ほかはそのまま）。
pub fn dir_label(name: &str) -> String {
    let p: Vec<&str> = name.split('_').collect();
    let num = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if p.len() == 3 && num(p[0], 4) && num(p[1], 2) && num(p[2], 2) {
        let (y, m, d) = (p[0].parse::<i32>().unwrap_or(0), p[1].parse::<u32>().unwrap_or(0), p[2].parse::<u32>().unwrap_or(0));
        // 年月日が日付にならないとき（13 月など）は、JS の Date と同じく繰り上げずに曜日を出さない代わりに、そのまま
        let wd = chrono::NaiveDate::from_ymd_opt(y, m, d)
            .map(|dt| WD[chrono::Datelike::weekday(&dt).num_days_from_sunday() as usize])
            .unwrap_or("");
        return format!("{}/{} ({wd})", p[1], p[2]);
    }
    if p.len() == 2 && num(p[0], 4) && num(p[1], 2) {
        return format!("{}/{}", p[0], p[1]);
    }
    name.to_string()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Eq,
    Dir,
    Lot,
}

/// ロットの行の要約（/api/lotsum の 1 つ）。
#[derive(Clone, Debug, Default)]
struct LotSum {
    /// (表示項目の id, ファイル, 値, 書式を当てる前の数)
    items: Vec<(String, String, String, Option<f64>)>,
    time: String,
    flags: Value,
    /// 絞り込みに使う字（小文字）
    search: String,
    tip: String,
}

/// 多量のロット（記録落ちの可能性）。
fn overload(f: &Value) -> bool {
    f["overload"].as_i64().is_some_and(|n| n > 0)
}

/// 画像なし: 検出画像が 0 件（良品などで残していない）＝確かめる画像が無い。
/// 多量・上限（HDD）のロットには付けない（記録落ちで画像を残せなかった可能性があり、確かめなくてよいとは言えない。赤い札のまま）
fn no_image(f: &Value) -> bool {
    f["no_image"] == true && !overload(f) && !f["detect_max_status"].as_i64().is_some_and(|n| n > 0)
}

/// 旗の言葉（行の説明）。
fn flag_text(f: &Value) -> String {
    if !f.is_object() {
        return String::new();
    }
    let mut t = if f["overload_defined"] == true {
        format!("多量: {}件\n", f["overload"].as_i64().map(|n| n.to_string()).unwrap_or_else(|| "不明".into()))
    } else {
        "多量: 判定データなし\n".into()
    };
    if let Some(n) = f["detect_max_status"].as_i64().filter(|n| *n > 0) {
        t += &format!("欠陥数上限: {}\n", if n == 2 { "HDD容量オーバー" } else { "最大数オーバー" });
    }
    if f["time_warn"] == true {
        t += &format!("時刻の不一致: 差 {} 分\n", f["time_max_diff"]);
    }
    if no_image(f) {
        t += "画像なし（確かめる画像なし）\n";
    }
    t
}

impl LotSum {
    /// 値を並べた字（ロットNo・材質 など。時刻は除く）
    fn words(&self) -> String {
        self.items.iter().filter(|x| x.1 != "@lot" && !x.2.is_empty()).map(|x| x.2.as_str()).take(2).collect::<Vec<_>>().join(" ")
    }
    fn from(s: &Value, path: &str) -> LotSum {
        let items: Vec<(String, String, String, Option<f64>)> = s["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| (text_of(&x["id"]), text_of(&x["file"]), text_of(&x["value"]), x["num"].as_f64()))
            .collect();
        let f = &s["flags"];
        let time = text_of(&s["time"]);
        let vals: Vec<String> = items.iter().map(|x| x.2.clone()).collect();
        let search = format!(
            "{time} {}{}{}{}",
            vals.join(" "),
            if overload(f) { " 多量" } else { "" },
            if f["time_warn"] == true { " 時刻" } else { "" },
            if no_image(f) { " 画像なし" } else { "" }
        )
        .to_lowercase();
        let lines: Vec<String> = s["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| format!("{}: {}", x["label"].as_str().filter(|l| !l.is_empty()).unwrap_or("値"), text_of(&x["value"])))
            .collect();
        let tip = format!("{} {time}\n{}\n{}{path}", text_of(&s["date"]), lines.join("\n"), flag_text(f));
        LotSum { items, time, flags: f.clone(), search, tip }
    }
}

/// 木の節（設備・フォルダ・ロット）。
#[derive(Clone, Debug)]
struct Node {
    path: String,
    name: String,
    eq: String,
    kind: Kind,
    depth: usize,
    parent: Option<usize>,
    /// 読んだ子（None: まだ読んでいない）
    kids: Option<Vec<usize>>,
    open: bool,
    loading: bool,
    sum: Option<LotSum>,
}

impl Node {
    /// 見出しの名前（設備はそのまま、フォルダは日付の形）。
    fn label(&self) -> String {
        match self.kind {
            Kind::Eq => self.eq.clone(),
            Kind::Dir => dir_label(&self.name),
            Kind::Lot => self.name.clone(),
        }
    }
}

/// 見えている行（節・空のフォルダの「（空）」）。
#[derive(Clone, Copy, Debug)]
enum Row {
    Node(usize),
    Empty(usize),
}

/// ロット表の範囲: 木で最後に押した節（設備・年・月・日）と、設備からその節までの道（押すと広げられる）。
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub path: String,
    pub eq: String,
    /// (節の場所, 見出しの名前) を設備から順に
    pub crumbs: Vec<(String, String)>,
}

/// ロットの木（左のブロック「ロット」）
pub struct TreeView {
    nodes: Vec<Node>,
    roots: Vec<usize>,
    /// 最後に押したフォルダ（ロット表の範囲）
    folder: Option<usize>,
    filter: Entity<InputState>,
    /// ロットNo で探す様子（find.rs）
    find: Find,
    find_task: Option<Task<()>>,
    /// 一覧の表示項目の置き場を出す（項目▾）
    list_cfg: bool,
    scroll: UniformListScrollHandle,
    /// 節の中身を待っている人（読めた・読めなかったで放す）
    waiters: HashMap<usize, Vec<futures_channel::oneshot::Sender<()>>>,
    /// 開いたロットまで木を開いている途中か（前後のロットは、それを待って探す）
    revealing: bool,
    /// 前のロットを開き直している間（開き直しで木を開く）
    restoring: Option<Task<()>>,
    /// 見えている行（描くたびに作り直す）
    rows: Vec<Row>,
    /// 木の上（絞込・一覧の置き場）・下（札の見本）・木に使える高さ（描いて測る。ブロックの最小の高さと、木を行の数で切る高さに使う）
    head_h: Rc<Cell<f32>>,
    legend_h: Rc<Cell<f32>>,
    /// 開いているロットの行まで送る残りの回数（置き場を開くと欄の高さが数回の描き直しで決まるので、決まるまで送り直す）
    reveal: u8,
    /// 新着の見張り・前後の送り（watch.rs）
    watch: watch::Watch,
}

/// 木の行を少なくともこの高さは見せる（一覧の置き場を開いても、選んだロットの前後が隠れない。行〈20px〉6 つ分と上下の余白 4px）。
const TREE_MIN: f32 = 128.0;
/// ブロックの見出しの高さ（layout.rs の block_head）。
const HEAD_H: f32 = 30.0;
/// 木の 1 行の高さ。
const ROW_H: f32 = 20.0;

impl TreeView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("ロットNo・時刻・材質で探す"));
        cx.subscribe_in(&filter, window, |me, _, e: &InputEvent, w, cx| match e {
            InputEvent::Change => me.find_clear(cx),
            InputEvent::PressEnter { .. } => me.enter(w, cx),
            _ => {}
        })
        .detach();
        let m = model(cx);
        cx.subscribe(&m, |me, _, e: &ModelEvent, cx| match e {
            // 一覧の項目（表示項目）が変わったら、読んだロットの行を読み直す
            ModelEvent::PinsChanged => me.refresh_summaries(cx),
            ModelEvent::LotOpened => {
                if let Some(p) = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone()) {
                    me.reveal(p, false, cx);
                }
                cx.notify();
            }
            ModelEvent::ViewChanged => {
                me.set_list_scope(cx);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let mut me = TreeView {
            nodes: vec![],
            roots: vec![],
            folder: None,
            filter,
            find: Find::None,
            find_task: None,
            list_cfg: pref::<String>(cx, "listCfg").as_deref() == Some("1"),
            scroll: UniformListScrollHandle::new(),
            waiters: HashMap::new(),
            revealing: false,
            restoring: None,
            rows: vec![],
            head_h: Rc::default(),
            legend_h: Rc::default(),
            reveal: 0,
            watch: Default::default(),
        };
        // 印・所見が変わったら、行の札を描き直す
        cx.observe(&marks(cx), |_, _, cx| cx.notify()).detach();
        me.start_watch(cx);
        me.load_equipments(cx);
        me
    }

    /// 設備を読み、前に開いたロットを開き直す。
    fn load_equipments(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/equipments", String::new());
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let m = model(cx);
                match r {
                    Err(e) => m.update(cx, |m, cx| m.set_status(e, true, cx)),
                    Ok(v) => {
                        for e in v.as_array().into_iter().flatten() {
                            let (name, path) = (text_of(&e["name"]), text_of(&e["path"]));
                            let i = me.push(Node {
                                path,
                                name: name.clone(),
                                eq: name,
                                kind: Kind::Eq,
                                depth: 0,
                                parent: None,
                                kids: None,
                                open: false,
                                loading: false,
                                sum: None,
                            });
                            me.roots.push(i);
                        }
                        if m.read(cx).lot.is_none() {
                            m.update(cx, |m, cx| m.set_status("設備を選択してください", false, cx));
                        }
                        match m.read(cx).lot.as_ref().map(|l| l.path.clone()) {
                            // 木より先に開いたロット（撮影・ロット表から）は、木を開いて示すだけ
                            Some(p) => me.reveal(p, false, cx),
                            None => {
                                if let Some(last) = last_lot(cx) {
                                    me.reveal(last, true, cx);
                                }
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 絞り込みに残っている、読み込んだロット。
    fn hits(&self, f: &str, cx: &App) -> Vec<usize> {
        let lots = |r: &Row| match r {
            Row::Node(i) if self.nodes[*i].kind == Kind::Lot => Some(*i),
            _ => None,
        };
        self.visible_rows_for(Some(f), cx).iter().filter_map(lots).collect()
    }

    /// ロットの行に出ているロットNo（一覧の表示項目に無ければ None）。
    fn lot_no(&self, i: usize, cx: &App) -> Option<String> {
        let items = &self.nodes[i].sum.as_ref()?.items;
        let no = items.iter().find(|x| pins::pin_of(&x.0, cx).is_some_and(|p| pins::is_lot_no_pin(&p)))?.2.trim().to_string();
        (!no.is_empty()).then_some(no)
    }

    fn open_node(&self, i: usize, cx: &mut Context<Self>) {
        let lot = Lot::from_path(&self.nodes[i].path, &self.nodes[i].eq);
        model(cx).update(cx, |m, cx| m.open_lot(lot, cx));
    }

    /// 絞込の欄の Enter: 木に 1 つだけ残っていればそれを開き、ほかは全部のロットから探す。
    fn enter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let f = self.filter.read(cx).value().trim().to_lowercase();
        match self.hits(&f, cx)[..] {
            _ if f.is_empty() => {}
            [i] => self.open_node(i, cx),
            _ if f.contains(':') => {} // 時刻で絞った（ロットNo ではない）
            ref h => {
                let all = !h.is_empty();
                self.find(f.to_uppercase(), RECENT_DAYS, all, w, cx)
            }
        }
    }

    fn push(&mut self, n: Node) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    /// 子を読む（/api/children）。読み終わったら子を木に入れ、ロットの行の要約を読み始める。
    /// 読むのは待つ側がやめても最後まで続ける（途中で捨てると「読んでいる途中」のまま開けなくなる）。読んでいる途中なら、それを待つ。
    fn load_kids(&mut self, i: usize, cx: &mut Context<Self>) -> Task<()> {
        let (tx, rx) = futures_channel::oneshot::channel::<()>();
        self.waiters.entry(i).or_default().push(tx);
        let wait = cx.background_executor().spawn(async move {
            let _ = rx.await;
        });
        if std::mem::replace(&mut self.nodes[i].loading, true) {
            return wait;
        }
        cx.notify();
        let t = api(cx).get(cx, "/api/children", q(&[("path", &self.nodes[i].path)]));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.nodes[i].loading = false;
                me.waiters.remove(&i);
                match r {
                    Err(e) => model(cx).update(cx, |m, cx| m.set_status(e, true, cx)),
                    Ok(v) => {
                        let (eq, depth) = (me.nodes[i].eq.clone(), me.nodes[i].depth + 1);
                        let mut kids = vec![];
                        let mut lots = vec![];
                        for c in v.as_array().into_iter().flatten() {
                            let lot = c["kind"] == "lot";
                            let path = text_of(&c["path"]);
                            let k = me.push(Node {
                                path: path.clone(),
                                name: text_of(&c["name"]),
                                eq: eq.clone(),
                                kind: if lot { Kind::Lot } else { Kind::Dir },
                                depth,
                                parent: Some(i),
                                kids: None,
                                open: false,
                                loading: false,
                                sum: None,
                            });
                            kids.push(k);
                            if lot {
                                lots.push(path);
                            }
                        }
                        me.nodes[i].kids = Some(kids);
                        if !lots.is_empty() {
                            me.fill_summaries(lots, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        wait
    }

    /// 開く・畳む（open: None は逆に）。
    fn toggle(&mut self, i: usize, open: Option<bool>, cx: &mut Context<Self>) {
        let want = open.unwrap_or(!self.nodes[i].open);
        if !want {
            self.nodes[i].open = false;
            cx.notify();
            return;
        }
        self.nodes[i].open = true;
        if self.nodes[i].kids.is_none() && !self.nodes[i].loading {
            self.load_kids(i, cx).detach();
        }
        cx.notify();
    }

    /// ロットの行の要約を 30 件ずつ読む（一覧の項目・旗）。
    fn fill_summaries(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let a = api(cx);
        cx.spawn(async move |this, cx| {
            for chunk in paths.chunks(30) {
                let t = cx.update(|cx| a.send(cx, "POST", "/api/lotsum", json!({"paths": chunk})));
                let Ok(res) = t.await else { continue };
                let ok = this.update(cx, |me, cx| {
                    for (p, s) in res.as_object().into_iter().flatten() {
                        for n in me.nodes.iter_mut().filter(|n| n.kind == Kind::Lot && n.path == *p) {
                            n.sum = Some(LotSum::from(s, p));
                        }
                    }
                    cx.notify();
                });
                if ok.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// 読んだロットの行を全部読み直す（一覧の項目を変えたとき）。
    fn refresh_summaries(&mut self, cx: &mut Context<Self>) {
        let ps: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| n.kind == Kind::Lot && n.parent.is_some_and(|p| self.nodes[p].kids.is_some()))
            .map(|n| n.path.clone())
            .collect();
        if !ps.is_empty() {
            self.fill_summaries(ps, cx);
        }
    }

    /// ロット path まで木を開いて示す（open: そのロットを開く〈前に開いたロットの復元〉）。
    pub fn reveal(&mut self, path: String, open: bool, cx: &mut Context<Self>) {
        let low = path.to_lowercase();
        let Some(start) = self.roots.iter().copied().find(|&r| low.starts_with(&self.nodes[r].path.to_lowercase())) else {
            self.revealing = false;
            return;
        };
        self.revealing = true;
        self.restoring = Some(cx.spawn(async move |this, cx| {
            let mut cur = start;
            for _ in 0..8 {
                let need = this.update(cx, |me, cx| {
                    me.nodes[cur].open = true;
                    cx.notify();
                    (me.nodes[cur].kids.is_none()).then(|| me.load_kids(cur, cx))
                });
                match need {
                    Ok(Some(t)) => t.await,
                    Ok(None) => {}
                    Err(_) => return,
                }
                let next = this.update(cx, |me, cx| {
                    let kids = me.nodes[cur].kids.clone().unwrap_or_default();
                    if let Some(&l) = kids.iter().find(|&&k| me.nodes[k].kind == Kind::Lot && me.nodes[k].path == path) {
                        if open {
                            let n = &me.nodes[l];
                            let lot = Lot::from_path(&n.path, &n.eq);
                            model(cx).update(cx, |m, cx| m.open_lot(lot, cx));
                        }
                        me.scroll_to(l, cx);
                        cx.notify();
                        return None;
                    }
                    // 区切り（/・\）までが同じ子へ進む（2026 と 2026_10 を取り違えない）
                    kids.iter().copied().find(|&k| {
                        let kp = me.nodes[k].path.to_lowercase();
                        me.nodes[k].kind != Kind::Lot
                            && low.starts_with(&kp)
                            && matches!(low[kp.len()..].chars().next(), Some('/') | Some('\\'))
                    })
                });
                match next {
                    Ok(Some(k)) => cur = k,
                    _ => break,
                }
            }
            let _ = this.update(cx, |me, _| me.revealing = false);
        }));
    }

    /// ロット欄の最小の高さ（見出し・絞込と置き場・木の TREE_MIN・札の見本）。欄（shell）がこれより低くしない。
    pub fn min_height(&self) -> f32 {
        HEAD_H + self.head_h.get() + TREE_MIN + self.legend_h.get()
    }

    /// 開いているロットの行が見えるように送る（一覧の置き場を開いて木が低くなったとき。欄の高さが決まるまで描くたびに送り直す）。
    fn reveal_open(&mut self) {
        self.reveal = 3;
    }

    fn do_reveal(&mut self, cx: &mut Context<Self>) {
        if self.reveal == 0 {
            return;
        }
        self.reveal -= 1;
        cx.notify();
        let Some(p) = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone()) else { return };
        let Some(l) = self.nodes.iter().position(|n| n.kind == Kind::Lot && n.path == p) else { return };
        // 2 行下（次のロット・次のフォルダ）を欄の下の端にそろえる（選んだ行とその上の日・フォルダも見え、下の行を半分で切らない）
        if let Some(ix) = self.rows.iter().position(|r| matches!(r, Row::Node(n) if *n == l)) {
            self.scroll.scroll_to_item((ix + 2).min(self.rows.len().saturating_sub(1)), ScrollStrategy::Bottom);
        }
    }

    /// 行 i が見えるように送る（描いた後に）。
    fn scroll_to(&mut self, node: usize, cx: &App) {
        self.rows = self.visible_rows_for(None, cx);
        if let Some(ix) = self.rows.iter().position(|r| matches!(r, Row::Node(n) if *n == node)) {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Center);
        }
    }

    /// 見えている行（開いた節の下・絞り込みに当てはまるロット）。
    fn visible_rows_for(&self, f: Option<&str>, cx: &App) -> Vec<Row> {
        let mut out = vec![];
        let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            let n = &self.nodes[i];
            if n.kind == Kind::Lot && f.is_some_and(|f| !self.lot_hit(n, f, cx)) {
                continue;
            }
            out.push(Row::Node(i));
            if n.kind != Kind::Lot && n.open {
                match &n.kids {
                    Some(k) if k.is_empty() => out.push(Row::Empty(n.depth + 1)),
                    Some(k) => stack.extend(k.iter().rev().copied()),
                    None => {}
                }
            }
        }
        out
    }

    /// ロットの印（"ok"・"warn"・空＝未確認）と、所見のある画像の数。
    fn mark_of<'a>(&self, n: &Node, cx: &'a App) -> (&'a str, usize) {
        let id = dt_core::marks::id(&n.eq, &n.name);
        let m = marks(cx).read(cx);
        (m.state(&id), m.note_count(&id))
    }

    /// 絞り込みに当てはまるロットか（要約の字・ロットの名前・印の言葉「未確認」「確認済」「要注意」「所見」）。
    fn lot_hit(&self, n: &Node, f: &str, cx: &App) -> bool {
        if f.is_empty() {
            return true;
        }
        let (st, notes) = self.mark_of(n, cx);
        if dt_core::marks::label(st) == f || (f == "所見" && notes > 0) {
            return true;
        }
        let s = match &n.sum {
            Some(s) => s.search.clone(),
            None => n.name.get(11..).unwrap_or("").replace('_', ":"),
        };
        s.contains(f) || n.name.contains(f)
    }

    /// ロット表の範囲: 木で最後に押した節。押していなければ、開いているロットの日（無ければ最初の設備）。
    pub fn list_scope(&self, cx: &App) -> Option<Scope> {
        let open = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone());
        let sel = open.and_then(|p| self.nodes.iter().find(|n| n.kind == Kind::Lot && n.path == p)).and_then(|n| n.parent);
        let i = self.folder.or(sel).or(self.roots.first().copied())?;
        let mut crumbs = vec![];
        let mut x = Some(i);
        while let Some(k) = x {
            crumbs.insert(0, (self.nodes[k].path.clone(), self.nodes[k].label()));
            x = self.nodes[k].parent;
        }
        Some(Scope { path: self.nodes[i].path.clone(), eq: self.nodes[i].eq.clone(), crumbs })
    }

    /// 表の範囲を表に渡す（表の窓の間だけ。木の上でも範囲の節を示す）。
    fn set_list_scope(&mut self, cx: &mut Context<Self>) {
        if model(cx).read(cx).mode != Mode::Table {
            return;
        }
        let sc = self.list_scope(cx);
        if cx.try_global::<crate::views::Views>().is_some() {
            views(cx).lot_table.update(cx, |t, cx| t.set_scope(sc, cx));
        }
    }

    /// 節を押した。表の窓では、押した節を開いて表の範囲にする（今の範囲の節を押したときだけ畳む）。画像の窓では開く・畳むだけ。
    fn click_dir(&mut self, i: usize, cx: &mut Context<Self>) {
        let again = self.folder == Some(i);
        self.folder = Some(i);
        if model(cx).read(cx).mode != Mode::Table {
            self.toggle(i, None, cx);
            return;
        }
        self.toggle(i, if again { None } else { Some(true) }, cx);
        self.set_list_scope(cx);
    }

    // ------------------------------------------------------------ 描く
    fn render_row(&self, row: Row, ix: usize, scope: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let indent = |d: usize| px(8.0 * d as f32);
        match row {
            Row::Empty(d) => div().h(u(ROW_H)).pl(indent(d) + px(22.)).flex().items_center().child(hint("（空）")).into_any_element(),
            Row::Node(i) => {
                let n = &self.nodes[i];
                if n.kind == Kind::Lot {
                    return self.render_lot(i, ix, cx);
                }
                let is_scope = scope == Some(i);
                let tw = if n.loading {
                    "…"
                } else if n.open {
                    "▼"
                } else {
                    "▶"
                };
                // 日などの行: ロットの数と、多量・画像なしのロットの数
                let all: Vec<usize> = n.kids.iter().flatten().copied().filter(|&k| self.nodes[k].kind == Kind::Lot).collect();
                // 絞っている間は、残ったロットだけを数える（「開いている日には無し」と数が食い違わない）
                let f = self.filter.read(cx).value().trim().to_lowercase();
                let lots: Vec<&Node> = all.iter().map(|&k| &self.nodes[k]).filter(|k| self.lot_hit(k, &f, cx)).collect();
                let ovl = lots.iter().filter(|l| l.sum.as_ref().is_some_and(|s| overload(&s.flags))).count();
                let nimg = lots.iter().filter(|l| l.sum.as_ref().is_some_and(|s| no_image(&s.flags))).count();
                let count = |s: &str| lots.iter().filter(|l| self.mark_of(l, cx).0 == s).count();
                let (done, warn) = (count("ok"), count("warn"));
                let news = lots.iter().filter(|l| self.is_fresh(&l.path)).count();
                let cnt = (!all.is_empty()).then(|| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(u(4.))
                        .ml_auto()
                        .text_size(u(fs::XS))
                        .text_color(rgb(pal::SUB))
                        .when(news > 0, |d| d.child(flag(format!("新着 {news}"), Tone::Info)))
                        .child(if done + warn > 0 {
                            div()
                                .id("dseen")
                                .tooltip(tip(format!("{} ロットのうち、確認済 {done}・要注意 {warn}", lots.len())))
                                .child(format!("確認済 {done}/{}", lots.len()))
                        } else {
                            div().id("dseen").child(format!("{}ロット", lots.len()))
                        })
                        // 「表の範囲」の札が付く行は狭いので、数は指したときの字に
                        .when(warn > 0 && !is_scope, |d| d.child(flag(format!("注 {warn}"), Tone::Warn)))
                        .when(ovl > 0, |d| {
                            d.child(div().id("dovl").tooltip(tip("多量ありのロット数")).child(flag(format!("多量 {ovl}"), Tone::Alert)))
                        })
                        .when(nimg > 0, |d| {
                            d.child(
                                div()
                                    .id("dnimg")
                                    .key_spot("dnimg", Spot::default())
                                    .tooltip(tip("画像なしのロット数（確かめる画像なし）"))
                                    .child(flag(format!("画像なし {nimg}"), Tone::Plain)),
                            )
                        })
                });
                let path = n.path.clone();
                // 行の幅を木の幅いっぱいにする（数・旗を右に寄せる）
                let row = div()
                    .id(ElementId::Name(format!("tr-{i}").into()))
                    .w_full()
                    .h(u(ROW_H))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .pl(indent(n.depth) + px(4.))
                    .pr(u(4.))
                    .rounded(px(3.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xf3f6fa)))
                    .when(is_scope, |d| d.border(px(1.5)).border_color(rgb(pal::ACC)))
                    .tooltip(tip(path))
                    .on_click(cx.listener(move |me, _, _, cx| me.click_dir(i, cx)))
                    .child(div().flex_none().w(px(10.)).text_center().text_size(u(fs::XS)).text_color(rgb(pal::SUB)).child(tw))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .when(n.kind == Kind::Eq || is_scope, |d| d.font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)))
                            .child(n.label()),
                    )
                    .when(is_scope, |d| d.child(flag("表の範囲", Tone::Info).rounded(u(8.)).px(u(6.))))
                    .children(cnt);
                div()
                    .w_full()
                    .px(u(4.))
                    .child(row)
                    .key_spot(SharedString::from(format!("tr-{i}")), self.tree_spot(i, is_scope, cx))
                    .into_any_element()
            }
        }
    }

    fn render_lot(&self, i: usize, _ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let n = &self.nodes[i];
        let sel = model(cx).read(cx).lot.as_ref().is_some_and(|l| l.path == n.path);
        let mono = |t: String, bold: bool, sub: bool| {
            div()
                .flex_none()
                .font_family(mono_font())
                .text_size(u(if bold { fs::MD } else { fs::SM }))
                .when(bold, |d| d.font_weight(FontWeight::BOLD).min_w(u(62.)))
                .text_color(rgb(if sub { pal::SUB } else { pal::TXT }))
                .whitespace_nowrap()
                .child(t)
        };
        let mut spans: Vec<AnyElement> = vec![];
        let mut flags: Vec<AnyElement> = vec![];
        let tipx = match &n.sum {
            None => {
                spans.push(mono("…".into(), true, false).into_any_element());
                spans.push(mono(n.name.get(11..16).unwrap_or("").replace('_', ":"), false, true).into_any_element());
                n.path.clone()
            }
            Some(s) => {
                if s.items.is_empty() {
                    spans.push(mono(s.time.clone(), true, false).into_any_element());
                }
                // 続く項目（材質など）は 1 つの字にまとめる（狭い欄では、まとめた字の後ろから … で省く。項目ごとに … が並ばない）
                let mut run: Vec<String> = vec![];
                let flush = |run: &mut Vec<String>, spans: &mut Vec<AnyElement>| {
                    if !run.is_empty() {
                        let t = std::mem::take(run).join(" ");
                        spans.push(mono(t, false, false).flex_shrink_1().min_w_0().overflow_hidden().text_ellipsis().into_any_element());
                    }
                };
                for (k, (id, file, value, num)) in s.items.iter().enumerate() {
                    let t = pin_text(id, value, *num, cx);
                    let t = if t.is_empty() && k == 0 { "—".to_string() } else { t };
                    if k == 0 {
                        spans.push(mono(t, true, false).into_any_element());
                    } else if file == "@lot" {
                        flush(&mut run, &mut spans);
                        // 時刻（5 字）は縮めない。縮める側を 1 つ（まとめた字）に絞り、時刻と材質などが両方「…」になるのを防ぐ
                        // （縮む物が 2 つあると縮み方の配り方で時刻が先に切れた。版 5.0.0 の採点で見つけた）
                        spans.push(mono(t, false, true).into_any_element());
                    } else if !t.is_empty() {
                        run.push(t);
                    }
                }
                flush(&mut run, &mut spans);
                flags = lot_flags(&s.flags, i);
                s.tip.clone()
            }
        };
        // この PC の印・所見の数
        let (state, notes) = self.mark_of(n, cx);
        let (path, eq) = (n.path.clone(), n.eq.clone());
        // 行は木の幅いっぱいまで（狭い欄では、旗は残して、時刻・材質などの字の方を … で省く）
        let row = div()
            .id(ElementId::Name(format!("tl-{i}").into()))
            .w_full()
            .min_w_0()
            .h(u(20.))
            .flex()
            .items_center()
            .gap(u(6.))
            .pl(px(4.))
            .pr(u(4.))
            .rounded(px(3.))
            .border_l(px(3.))
            .border_color(if sel { rgb(pal::ACC).into() } else { gpui::transparent_black() })
            .overflow_hidden()
            .whitespace_nowrap()
            .cursor_pointer()
            .map(|d| if sel { d.bg(rgb(pal::ACCBG)) } else { d.hover(|s| s.bg(rgb(0xf3f6fa))) })
            .tooltip(tip(tipx))
            .on_click(move |e, _, cx| {
                let lot = Lot::from_path(&path, &eq);
                // Ctrl を押しながら: 開いているロットと比べる相手にする
                if e.modifiers().control && model(cx).read(cx).lot.is_some() {
                    model(cx).update(cx, |m, cx| {
                        m.set_mode(Mode::Images, cx);
                        m.set_view(crate::model::View::Compare, cx)
                    });
                    return views(cx).compare.update(cx, |c, cx| c.set_other(lot, cx));
                }
                model(cx).update(cx, |m, cx| m.open_lot(lot, cx));
            })
            .children(spans)
            // 旗は右へ寄せる（版 4.14 の .fl{margin-left:auto}。詰め物を挟むと、その最小の幅と間の 1 つ分〈約 10px〉だけ字が先に削られた）
            .when(!flags.is_empty(), |d| d.child(div().ml_auto().flex().flex_none().items_center().gap(u(6.)).children(flags)));
        // 判は、行の前の字下げの余白に置く
        let gutter = px(8.0 * n.depth as f32 + 2.0).max(u(crate::marks::STAMP_W) + px(2.));
        let stamp = crate::marks::stamp(ElementId::Name(format!("ls-{i}").into()), state, self.is_fresh(&n.path), notes);
        div()
            .w_full()
            .relative()
            .pl(gutter)
            .pr(px(2.))
            .child(div().absolute().left_0().top_0().h_full().w(gutter - px(1.)).flex().items_center().justify_end().child(stamp))
            .child(row)
            .key_spot(SharedString::from(format!("tl-{i}")), self.tree_spot(i, sel && model(cx).read(cx).mode == Mode::Images, cx))
            .into_any_element()
    }

    /// 木の行の矢印: ← たたむ（たたんであれば親の行へ）・→ 開く（開いていれば最初の子へ）。Enter は押すのと同じ。
    fn tree_spot(&self, i: usize, on: bool, cx: &mut Context<Self>) -> Spot {
        let me = cx.entity().downgrade();
        Spot::default().on(on).side(move |open, w, cx| {
            let to = me.update(cx, |me, cx| {
                let n = &me.nodes[i];
                if n.kind != Kind::Lot && n.open != open {
                    me.toggle(i, Some(open), cx);
                    return Some(None);
                }
                // 次の行・親の行へ
                let to = if open { n.kids.as_ref().and_then(|k| k.first().copied()) } else { n.parent };
                to.filter(|_| !(open && me.nodes[i].kind == Kind::Lot)).map(|t| {
                    let ix = me.rows.iter().position(|r| matches!(r, Row::Node(x) if *x == t));
                    if let Some(ix) = ix {
                        me.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                    }
                    Some(format!("{}-{t}", if me.nodes[t].kind == Kind::Lot { "tl" } else { "tr" }))
                })
            });
            if let Ok(Some(Some(id))) = to {
                crate::keys::mark("tree", SharedString::from(id));
            }
            w.refresh();
            true
        })
    }
}

/// ロットの旗（多量 n・✓・上限／HDD・⏱・画像なし）。どれも字と説明を持つ（色だけで区別しない）。
fn lot_flags(f: &Value, i: usize) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = vec![];
    if !f.is_object() {
        return out;
    }
    let nm = f["overload_names"][0].as_str().unwrap_or("多量").to_string();
    let wrap = |k: &str, t: String, e: gpui::Div| {
        div().id(ElementId::Name(format!("fl-{k}-{i}").into())).flex_none().tooltip(tip(t)).child(e).into_any_element()
    };
    let ov = f["overload"].as_i64();
    if let Some(n) = ov.filter(|n| *n > 0) {
        out.push(wrap("o", format!("{nm} {n}件：検査計の処理落ち（画像未保存など）の可能性"), flag(format!("{nm} {n}"), Tone::Alert)));
    } else if f["overload_defined"] == true && ov == Some(0) {
        out.push(wrap("o0", format!("{nm} 0件"), div().px(px(2.)).text_size(u(fs::XS)).text_color(rgb(pal::OK)).child("✓")));
    }
    if let Some(n) = f["detect_max_status"].as_i64().filter(|n| *n > 0) {
        let what = if n == 2 { "HDD容量オーバー" } else { "欠陥最大数オーバー" };
        out.push(wrap(
            "m",
            format!("{what}（INSP_INFO.detect_max_status={n}）：以降の欠陥が記録されていない可能性"),
            flag(if n == 2 { "HDD" } else { "上限" }, Tone::Alert),
        ));
    }
    if f["time_warn"] == true {
        let d = if f["time_max_diff"].is_null() { "?".into() } else { f["time_max_diff"].to_string() };
        out.push(wrap("t", format!("フォルダ名の時刻と検査開始/終了時刻が一致しません（差 {d} 分）"), flag("⏱", Tone::Warn)));
    }
    if no_image(f) {
        out.push(wrap(
            "n",
            "画像なし: 検出画像が 0 件（良品などで画像を残していない）。確かめる画像はありません。多量・上限のロットには付けません（画像を残せなかった可能性があるため）".into(),
            flag("画像なし", Tone::Plain),
        ));
    }
    out
}

impl TreeView {
    /// 欄の下の、Enter で起きること（木に 1 件だけならそのロットを開く。ほかは、まだ開いていない日・ほかの設備も含めて探す）。
    fn enter_row(&self, f: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hits = self.hits(f, cx);
        let one = match hits[..] {
            [i] => Some(i),
            _ => None,
        };
        let text = match one {
            Some(i) => {
                let l = Lot::from_path(&self.nodes[i].path, &self.nodes[i].eq);
                format!("▸ この 1 件（{} {}）を開く", l.date(), l.time().get(..5).unwrap_or(""))
            }
            None if f.contains(':') => return None, // 時刻で絞った（ロットNo ではないので、ほかの日は探せない）
            None if hits.is_empty() => format!("⌕ 開いている日には無し。直近 {RECENT_DAYS} 日から探す"),
            None => format!("⌕ 下に {} 件。ほかの日からも探す", hits.len()),
        };
        let go = div()
            .id("findAll")
            .key_spot("findAll", Spot::default())
            .flex()
            .items_center()
            .gap(u(6.))
            .px(u(8.))
            .h(u(26.))
            .rounded(u(4.))
            .border_1()
            .border_color(rgb(pal::ACC))
            .bg(rgb(pal::ACCBG))
            .text_color(rgb(pal::ACC))
            .text_size(u(fs::SM))
            .whitespace_nowrap()
            .cursor_pointer()
            .tooltip(tip("全部の設備を、新しい順に探します（ロットNo の一部でも探せます）"))
            .on_click(cx.listener(move |me, _, w, cx| me.enter(w, cx)))
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(text))
            .child(div().flex_none().text_size(u(fs::XS)).child("Enter"));
        // 1 件だけのときも、同じロットのほかの日・ほかの設備の検査を探す道を残す
        let more = one.and_then(|i| self.lot_no(i, cx)).map(|no| {
            let t = format!("⌕ {no} をほかの日からも探す");
            div()
                .flex()
                .child(btn_link("findMore", t).on_click(cx.listener(move |me, _, w, cx| me.find(no.clone(), RECENT_DAYS, true, w, cx))))
        });
        div().flex().flex_col().gap(u(4.)).child(go).children(more).into_any_element().into()
    }
}

impl Render for TreeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let f = self.filter.read(cx).value().trim().to_lowercase();
        self.rows = self.visible_rows_for(Some(&f), cx);
        self.do_reveal(cx);
        let table = model(cx).read(cx).mode == Mode::Table;
        let scope = if table {
            let sc = self.list_scope(cx);
            sc.and_then(|s| self.nodes.iter().position(|n| n.kind != Kind::Lot && n.path == s.path))
        } else {
            None
        };
        let names: Vec<String> = self.roots.iter().map(|&r| self.nodes[r].eq.clone()).collect();
        let mut bn = vec![div().child(names.join("・")).into_any_element()];
        // 新着の知らせは、その行が出る木の見出しに（描いている間は自分を読めないので、並びを渡す）
        bn.extend(crate::views::lotnav::fresh_pill(self.fresh()).map(|p| div().flex().flex_1().justify_end().child(p).into_any_element()));
        // 一覧の置き場: 「項目▾」で開いたとき・ロットの項目をドラッグしている間
        let drag_list = dragging(cx).is_some_and(|d| pins::ok(&d.scope, "list"));
        let show_zone = self.list_cfg || drag_list;
        let open = self.list_cfg;
        let list_btn = btn_mini("listCfg", if open { "項目▴" } else { "項目▾" })
            .text_size(u(fs::XS))
            .when(open, |b| b.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)).border_color(rgb(pal::ACC)))
            .tooltip(tip("ロット一覧の表示項目（ドラッグ中は自動で開きます）"))
            .on_click(cx.listener(|me, _, _, cx| {
                me.list_cfg = !me.list_cfg;
                set_pref(cx, "listCfg", if me.list_cfg { "1" } else { "0" });
                me.reveal_open();
                cx.notify();
            }));
        let head = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(5.))
            .px(u(8.))
            .py(u(6.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(div().flex_1().min_w_0().child(crate::widgets::field(&self.filter, Input::new(&self.filter).cleanable(true))))
                    .child(list_btn),
            )
            .children((!f.is_empty() && self.find == Find::None).then(|| self.enter_row(&f, cx)).flatten())
            .children(self.find_result(cx))
            .when(show_zone, |d| {
                d.child(
                    div()
                        .id("listzone")
                        .tooltip(tip("ロット一覧に表示する項目（ここへドラッグ）"))
                        .when(drag_list, |d| d.border_2().border_dashed().border_color(rgb(pal::ACC)).rounded(u(4.)))
                        .child(pins::place_zone("list", cx)),
                )
            });
        let n = self.rows.len();
        let (gutter, bar) = crate::widgets::vbar_auto(&self.scroll);
        let list = uniform_list(
            "tree",
            n,
            cx.processor(move |me, range: std::ops::Range<usize>, _, cx| {
                let scope = scope;
                range.map(|ix| me.render_row(me.rows[ix], ix, scope, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .py(u(4.))
        .pr(gutter);
        // 木がはみ出すときは送りの棒を出す（ほかのブロックの中身〈layout.rs の block_body〉と同じ widgets::vbar_auto。
        // 無いと、隠れた行〈2 つ目のロット・ほかの設備〉が無いように見える。版 5.0.0 の採点で見つけた）
        let list = div().relative().flex_1().min_h_0().child(list).children(bar);
        let legend = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(u(10.))
            .gap_y(u(4.))
            .px(u(10.))
            .py(u(6.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .text_size(u(fs::SM))
            .text_color(rgb(pal::SUB))
            .children(
                // 上の段は中身のこと、下の段はこの PC の印（低い窓でも木の行を隠さないよう、2 段に収める）
                [
                    (&[("画像なし", Tone::Plain)][..], "良品など"),
                    (&[("多量 n", Tone::Alert), ("上限", Tone::Alert)][..], "記録落ち・要確認"),
                    (&[("新", Tone::Info)][..], "新着"),
                    (&[("済", Tone::Ok)][..], "確認済"),
                    (&[("注", Tone::Warn)][..], "要注意"),
                    (&[("✎", Tone::Warn)][..], "所見"),
                ]
                .map(|(flags, what)| {
                    let flags = flags.iter().map(|(t, tone)| flag(*t, *tone));
                    div().flex().items_center().gap(u(4.)).whitespace_nowrap().children(flags).child(what)
                }),
            );
        // 上と下の高さを測る（変われば描き直し、欄の最小の高さに入れる）
        let head = head.relative().child(measure(self.head_h.clone(), false, cx.entity_id()));
        let legend = legend.relative().child(measure(self.legend_h.clone(), false, cx.entity_id()));
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .when(crate::views::topbar::card_on_tree(cx), |d| d.child(views(cx).lot_card))
            .child(head)
            .child(list)
            .child(legend);
        block("tree", bn, body, cx)
    }
}

/// 場面: ロットNo を打つ。
fn scene_type(no: &'static str, w: &mut Window, cx: &mut App) {
    let i = views(cx).tree.read(cx).filter.clone();
    i.update(cx, |s, cx| s.set_value(no, w, cx));
}

/// 場面: 打って、探した様子にする（字を変えた知らせが様子を消すので、その後に）。
fn scene_find(f: fn(String) -> Find, w: &mut Window, cx: &mut App) {
    scene_type("L2609-0107", w, cx);
    let t = views(cx).tree;
    w.defer(cx, move |w, cx| {
        w.defer(cx, move |_, cx| {
            t.update(cx, |t, cx| {
                t.find = f("L2609-0107".into());
                cx.notify();
            })
        })
    });
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "tree-filter",
            // 時刻で絞る（08:15 のロットだけが残る）
            run: |window, cx| {
                let t = views(cx).tree;
                let f = t.read(cx).filter.clone();
                f.update(cx, |s, cx| s.set_value("08:15", window, cx));
                t.update(cx, |_, cx| cx.notify());
            },
            settle_ms: 400,
        },
        // ロットNo を打った（まだ探していない）
        Scene { name: "find-typed", run: |w, cx| scene_type("L2609-0107", w, cx), settle_ms: 500 },
        // 木に何件か残った・1 件だけ残った（時刻で・ロットNo で。Enter でそれを開く）
        Scene { name: "find-some", run: |w, cx| scene_type("L2610", w, cx), settle_ms: 500 },
        Scene { name: "find-one", run: |w, cx| scene_type("08:15", w, cx), settle_ms: 500 },
        // 探している・2 件見つかった・見つからない
        Scene { name: "find-asking", run: |w, cx| scene_find(|no| Find::Asking { no, days: 120 }, w, cx), settle_ms: 500 },
        Scene {
            name: "find-found",
            run: |w, cx| {
                scene_find(
                    |no| Find::Found {
                        more: false,
                        no,
                        lots: [("LS3", "2026_10_25_22_03_53"), ("DL2", "2026_10_24_08_15_10")]
                            .map(|(eq, n)| {
                                let l = Lot::from_path(n, eq);
                                crate::views::calc::link::InspLot::parse(
                                    &json!({"path": n, "eq": eq, "name": n, "date": l.date(), "time": l.time()}),
                                )
                            })
                            .to_vec(),
                    },
                    w,
                    cx,
                )
            },
            settle_ms: 500,
        },
        // 番号の一部で探した（多ければ中で送る）
        Scene {
            name: "find-part",
            run: |w, cx| {
                scene_find(
                    |_| Find::Found {
                        no: "L2609".into(),
                        more: true,
                        lots: (0..dt_core::findlot::HITS)
                            .map(|i| {
                                let n = format!("2026_09_{:02}_08_{:02}_10", 28 - i, 10 + i);
                                let eq = ["LS3", "DL2"][i % 2];
                                let l = Lot::from_path(&n, eq);
                                crate::views::calc::link::InspLot::parse(&json!({"path": n, "eq": eq, "name": n, "date": l.date(),
                                    "time": l.time(), "lot_no": format!("L2609-{:04}", 140 - i * 3)}))
                            })
                            .collect(),
                    },
                    w,
                    cx,
                )
            },
            settle_ms: 500,
        },
        Scene {
            name: "find-none",
            run: |w, cx| scene_find(|no| Find::NotFound { no, days: 120, scanned: 1284, complete: true }, w, cx),
            settle_ms: 500,
        },
        Scene {
            name: "tree-list",
            // 一覧の表示項目の置き場を開く（項目▴）
            run: |_, cx| {
                views(cx).tree.update(cx, |t, cx| {
                    t.list_cfg = true;
                    t.reveal_open();
                    cx.notify();
                })
            },
            settle_ms: 400,
        },
        Scene {
            name: "tree-scope",
            // ロット表の窓: 押した節（日）が表の範囲
            run: |_, cx| {
                model(cx).update(cx, |m, cx| m.set_mode(Mode::Table, cx));
            },
            settle_ms: 600,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_read_as_dates() {
        assert_eq!(dir_label("2026_10_25"), "10/25 (日)");
        assert_eq!(dir_label("2026_10"), "2026/10");
        assert_eq!(dir_label("2026"), "2026");
        assert_eq!(dir_label("work"), "work");
    }

    #[test]
    fn no_image_is_not_claimed_for_overloaded_lots() {
        assert!(no_image(&json!({"no_image": true})));
        assert!(!no_image(&json!({"no_image": true, "overload": 2})));
        assert!(!no_image(&json!({"no_image": true, "detect_max_status": 1})));
        let s = LotSum::from(&json!({"time": "08:15", "items": [{"id": "a", "value": "L1"}], "flags": {"overload": 3}}), "p");
        assert!(s.search.contains("多量") && s.search.contains("l1"));
    }
}
