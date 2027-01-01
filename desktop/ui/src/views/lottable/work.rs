//! 設備の履歴: 範囲のロットが、どの設備をいつ通ったか（作業実績から。dt_core::quality::history）と、履歴での絞り込み・並び。
//!
//! 1 つの条件（通った設備・並び）を、ロット表の見方（表・傾向・幅位置・履歴）の全部が使う。見方を替えても条件は変わらない。
//! - 設備は幾つでも選べる。同じ工程の中は「どれか」、工程が違えば「どちらも」通ったロット
//! - 選ぶと、その設備で作業した順に並ぶ（検査の順にも戻せる）
//! - 索引を作っている間は、できた分から出し、終わるまで問い直す
//! - 突き合わせの鍵は、ロットNo・検査番号・材質・調質（key_cols）。どれも同じ条件の XML にあるので、一緒に読んでも共有を読む回数は増えない
//! - 表を待たせない: 表の値がそろうまでは手元の索引だけで答えてもらい（hold）、共有の実績はその後に裏で確かめる。
//!   答えをほどくのは裏の糸で、画面に当てるのは AGAIN に 1 度まで

use crate::api::api;
use dt_core::pose::{self, Line, Pose, Why};
use dt_core::quality::history::{when, Apart, Key, MATCH};
use dt_core::trend::Via;
use gpui::{App, Context, Task};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

/// 続けて届くロット（40 ずつ読む）をまとめる間
const SOON: Duration = Duration::from_millis(30);
/// 続けて聞くとき・索引を作っている間に進みを聞く間
const AGAIN: Duration = Duration::from_millis(700);
/// 索引を作っている間に、もう聞いたロットを聞き直す間（できた分から出す）
const PARTIAL: Duration = Duration::from_secs(3);
/// 裏で実績を確かめている間に、済んだかを聞く間
const WATCH: Duration = Duration::from_millis(1500);

/// 1 つの作業。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Op {
    pub eq: String,
    pub start: i64,
    pub end: Option<i64>,
    pub val: String,
}

/// 履歴の答え（/api/history。裏の糸でほどく）
#[derive(Default)]
struct Answer {
    any: bool,
    groups: Vec<(String, Vec<String>)>,
    lots: HashMap<String, Vec<Op>>,
    apart: HashMap<String, Apart>,
    building: Option<(usize, usize)>,
    notes: Vec<String>,
    ver: u64,
    after: Option<u64>,
    checking: bool,
}

impl Answer {
    fn of(v: &Value) -> Answer {
        let strs = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
        let op = |o: &Value| Op {
            eq: o[0].as_str().unwrap_or("").into(),
            start: o[1].as_i64().unwrap_or(0),
            end: o[2].as_i64(),
            val: o[3].as_str().unwrap_or("").into(),
        };
        let n = |b: &Value, k: &str| b[k].as_u64().unwrap_or(0) as usize;
        Answer {
            any: v["any"] == true,
            groups: v["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|g| (g["name"].as_str().unwrap_or("").into(), strs(&g["equips"])))
                .collect(),
            lots: v["lots"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(p, ops)| (p.clone(), ops.as_array().into_iter().flatten().map(op).collect()))
                .collect(),
            apart: serde_json::from_value(v["apart"].clone()).unwrap_or_default(),
            building: v["building"].is_object().then(|| (n(&v["building"], "n"), n(&v["building"], "total"))),
            notes: strs(&v["notes"]),
            ver: v["ver"].as_u64().unwrap_or(0),
            after: v["after"].as_u64(),
            checking: v["checking"] == true,
        }
    }
}

#[derive(Default)]
pub struct Work {
    /// 作業実績のデータ元があるか（None: まだ聞いていない）
    pub any: Option<bool>,
    /// 工程のまとまりと設備（並びの順）
    pub groups: Vec<(String, Vec<String>)>,
    place: HashMap<String, (usize, usize)>,
    /// ロット（道）→ 通った作業（開始の順）
    ops: HashMap<String, Vec<Op>>,
    /// ロットNo は同じでも、検査番号・材質・調質が違うので外した作業のあるロット
    apart: HashMap<String, Apart>,
    /// 履歴を聞くロット（道 → 突き合わせの鍵）と、答えの決まったロット
    lots: HashMap<String, Key>,
    done: HashSet<String>,
    pub building: Option<(usize, usize)>,
    pub notes: Vec<String>,
    pub err: Option<String>,
    /// 通った設備での絞り込み
    pub on: Vec<String>,
    /// 並び（true: 選んだ設備で作業した順・false: 検査の順）
    pub by_work: bool,
    /// 値を引く実績の項目（選んだ設備の）
    pub value: Option<String>,
    /// 選んだ設備の実績の項目の名前
    pub columns: Vec<String>,
    /// 設備のかけ方（履歴に出た名前・検査した設備の名前 → dt_core::pose::Line。設備マスタに無い設備は入らない）と、聞いた名前
    lines: BTreeMap<String, Line>,
    lines_of: BTreeSet<String>,
    /// 変わるたびに増える（使う側が作り直すかを決める）
    pub ver: u64,
    asking: bool,
    /// 共有の実績はまだ見に行かない（表が先）
    hold: bool,
    /// 前の答えの時刻と、聞いたロットの全部を聞き直した時刻（続けて聞きすぎない）
    last: Option<Instant>,
    whole: Option<Instant>,
    /// 読み直し（元の実績が変わったかを確かめ直してもらう）と、頼んだ回の番号（済むまで添えて聞く）
    fresh: bool,
    after: Option<u64>,
    /// 答えの決まったロットを引いた索引の版と、その後に索引が変わったか
    seen: u64,
    stale: bool,
    /// 聞くロットは無く、裏の確かめが済むのを待っているだけ
    watching: bool,
    task: Option<Task<()>>,
}

/// 突き合わせの鍵を作る検査計の項目（ロットNo・検査番号・材質・調質。後ろの 3 つは MATCH の順）
pub fn key_cols(cx: &App) -> Vec<Value> {
    let ini = dt_core::pins::defaults();
    let of = |id: &str| ini.iter().find(|p| p["id"] == id).map(|p| json!({"file": p["file"], "key": p["key"]})).unwrap_or_default();
    vec![super::trend::lot_no_col(cx), of("d_l_ino"), of("d_s_mat"), of("d_s_tmp")]
}

/// key_cols の順の値から、突き合わせの鍵を作る
pub fn key_of<'a>(vals: impl IntoIterator<Item = &'a str>) -> Key {
    let mut v = vals.into_iter().map(|s| s.trim().to_string());
    Key { no: v.next().unwrap_or_default(), marks: std::array::from_fn(|_| v.next().unwrap_or_default()) }
}

fn name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

impl Work {
    /// 実績のデータ元があるか・設備の並びを聞く（初めの 1 度）
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.any.is_none() && !self.asking {
            self.fetch(cx);
        }
    }

    /// 表を先に出す間は、手元の索引で答えてもらう（true）。表の値がそろったら、共有の実績を裏で確かめてもらう（false）
    pub fn hold(&mut self, on: bool, cx: &mut Context<Self>) {
        let go = self.hold && !on;
        self.hold = on;
        if go && self.any != Some(false) && (!self.asking || self.watching) {
            self.fetch(cx);
        }
    }

    /// データ元の設定が変わった: 初めから聞き直す
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.any = None;
        self.last = None;
        self.done.clear();
        self.on.clear();
        self.columns.clear();
        self.value = None;
        self.ver += 1;
        self.fetch(cx);
    }

    /// 「読み直す」: 元の実績を確かめ直し、履歴を全部聞き直す（絞り込みはそのまま）
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        self.done.clear();
        self.last = None;
        self.fresh = true;
        self.fetch(cx);
    }

    /// ロットの履歴を聞く（聞いたことのある物は聞かない）
    pub fn ask(&mut self, lots: impl IntoIterator<Item = (String, Key)>, cx: &mut Context<Self>) {
        let mut new = false;
        for (p, key) in lots {
            if !key.no.is_empty() && self.lots.get(&p) != Some(&key) {
                self.done.remove(&p);
                self.lots.insert(p, key);
                new = true;
            }
        }
        if new && self.any != Some(false) && (!self.asking || self.watching) {
            self.fetch(cx);
        }
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        self.asking = true;
        self.watching = false;
        let a = api(cx);
        self.task = Some(cx.spawn(async move |this, cx| loop {
            let Ok(pace) = this.update(cx, |me, _| me.last.map_or(SOON, |t| AGAIN.saturating_sub(t.elapsed()).max(SOON))) else {
                return;
            };
            cx.background_executor().timer(pace).await;
            let Ok((sent, body)) = this.update(cx, |me, _| {
                let sent = me.next();
                let lots: Vec<Value> = sent.iter().map(|p| json!({"id": p, "key": me.lots[p], "at": name_of(p)})).collect();
                let value = me.value.as_ref().map(|c| json!({"equips": me.on, "column": c}));
                (sent, json!({"lots": lots, "value": value, "fresh": me.fresh, "after": me.after, "hold": me.hold}))
            }) else {
                return;
            };
            let t = cx.update(|cx| a.send_long(cx, "POST", "/api/history", body));
            let r = cx.background_executor().spawn(async move { t.await.map(|v| Answer::of(&v)) }).await;
            let more = this.update(cx, |me, cx| {
                let more = me.take(&sent, r);
                me.last = Some(Instant::now());
                me.asking = more.is_some();
                cx.notify();
                more
            });
            match more {
                Ok(Some(wait)) => cx.background_executor().timer(wait).await,
                _ => return,
            }
        }));
    }

    /// 次に聞くロット: 答えの決まっていない物。索引を作っている間は、もう聞いた物は PARTIAL ごとにだけ
    fn next(&mut self) -> Vec<String> {
        let whole = self.building.is_none() || self.whole.is_none_or(|t| t.elapsed() >= PARTIAL);
        if whole {
            self.whole = Some(Instant::now());
        }
        self.lots.keys().filter(|p| !self.done.contains(*p) && (whole || !self.ops.contains_key(*p))).cloned().collect()
    }

    /// 答えを入れる → まだ聞くなら、待つ間
    fn take(&mut self, sent: &[String], r: Result<Answer, String>) -> Option<Duration> {
        let mut v = match r {
            Ok(v) => v,
            Err(e) => {
                self.err = Some(e);
                self.fresh = false;
                self.after = None;
                return None;
            }
        };
        self.err = None;
        let mut changed = self.any != Some(v.any);
        self.any = Some(v.any);
        changed |= v.groups != self.groups;
        self.groups = v.groups;
        self.place.clear();
        for (i, g) in self.groups.iter().enumerate() {
            for (k, e) in g.1.iter().enumerate() {
                self.place.insert(e.clone(), (i, k));
            }
        }
        self.notes = v.notes;
        self.building = v.building;
        self.stale |= !self.done.is_empty() && v.ver != self.seen;
        for p in sent {
            let ops = v.lots.remove(p).unwrap_or_default();
            // 初めて聞いたロットに実績が無かっただけなら、使う側は変わらない
            changed |= self.ops(p) != ops;
            self.ops.insert(p.clone(), ops);
            match v.apart.remove(p) {
                Some(a) => self.apart.insert(p.clone(), a),
                None => self.apart.remove(p),
            };
            if self.building.is_none() {
                self.done.insert(p.clone());
            }
        }
        // 使う側が作り直すのは、中身が変わったときだけ
        self.ver += u64::from(changed);
        self.fresh = false;
        self.after = v.after;
        if self.building.is_some() {
            return Some(AGAIN);
        }
        if self.stale && !v.checking {
            // 裏の確かめで索引が変わった: 前に聞いたロットも聞き直す
            self.done = sent.iter().cloned().collect();
            self.stale = false;
        }
        self.seen = v.ver;
        let left = self.lots.keys().any(|p| !self.done.contains(p));
        self.watching = !left && v.checking;
        match (left, v.checking) {
            (true, _) => Some(Duration::ZERO),
            (_, true) => Some(WATCH),
            _ => None,
        }
    }

    // ---------------------------------------------------------------- 絞り込み・並び

    pub fn ops(&self, path: &str) -> &[Op] {
        self.ops.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    /// ロットNo は同じでも、検査番号などが違うので外した作業のあるロットの数と、その説明（無ければ None）。
    /// 別のロットなら正しい。書き方が違うだけなら、突き合わせの列を設定で直せるように、違った値をそのまま見せる
    pub fn apart<'a>(&self, paths: impl Iterator<Item = &'a str>) -> Option<(usize, String)> {
        let all: Vec<(&Key, &Apart)> = paths.filter_map(|p| Some((self.lots.get(p)?, self.apart.get(p)?))).collect();
        let eg = all.iter().take(5).filter_map(|(k, a)| {
            let (mine, theirs) = MATCH.get(a.at)?;
            Some(format!("{}: 検査計の{mine}「{}」・実績の{theirs}「{}」（{}）", k.no, a.mine, a.theirs, a.eq))
        });
        let head = "近い日に同じロットNo の実績がありますが、検査番号・材質・調質が違うので、別のロットとして外しました。\n書き方が違うだけなら、設定の「データ元」で突き合わせる列を選び直せます。";
        let lines: Vec<String> = std::iter::once(head.to_string()).chain(eg).collect();
        (!all.is_empty()).then(|| (all.len(), lines.join("\n")))
    }

    /// 設備の工程（まとまり）の番号
    pub fn group_at(&self, eq: &str) -> Option<usize> {
        self.place.get(eq).map(|p| p.0)
    }

    /// 聞くことが無い（実績のデータ元が無いか、範囲のロットの答えが全部そろった）
    pub fn idle(&self) -> bool {
        self.any == Some(false) || (self.any.is_some() && self.building.is_none() && self.lots.keys().all(|p| self.done.contains(p)))
    }

    pub fn picked(&self) -> bool {
        !self.on.is_empty()
    }

    /// 選んだ設備を全部（同じ工程の中はどれか）通ったか
    pub fn passes(&self, path: &str) -> bool {
        self.on.iter().all(|e| self.passes_at(path, self.group_at(e)))
    }

    /// 工程 g のほかの選びを、全部通ったか
    fn passes_but(&self, path: &str, g: Option<usize>) -> bool {
        self.on.iter().map(|e| self.group_at(e)).filter(|x| *x != g).all(|x| self.passes_at(path, x))
    }

    /// 工程 g で選んだ設備のどれかを通ったか
    fn passes_at(&self, path: &str, g: Option<usize>) -> bool {
        let ops = self.ops(path);
        self.on.iter().filter(|e| self.group_at(e) == g).any(|e| ops.iter().any(|o| &o.eq == e))
    }

    /// 並びに使う作業（いちばん後に選んだ設備の工程の、最後の作業）
    pub fn key_op(&self, path: &str) -> Option<&Op> {
        let g = self.group_at(self.on.last()?);
        self.ops(path).iter().rev().find(|o| self.on.contains(&o.eq) && self.group_at(&o.eq) == g)
    }

    /// 並べる設備（工程に 2 台以上選んでいれば「CM1・CM2」）
    pub fn key_name(&self) -> Option<String> {
        let g = self.group_at(self.on.last()?);
        Some(self.on.iter().filter(|e| self.group_at(e) == g).cloned().collect::<Vec<_>>().join("・"))
    }

    /// ロットを、並べる設備にかけたときの向き（検査したときとの違い）。inspected … 検査した設備・name … ロットの名前（検査の時刻）
    pub fn pose(&self, path: &str, inspected: &str, name: &str) -> Result<Pose, Why> {
        let none = || Why::NoWork(self.key_name().unwrap_or_default());
        let ops = self.ops(path);
        let key = self.key_op(path).and_then(|k| ops.iter().position(|o| o == k)).ok_or_else(none)?;
        let p: Vec<&str> = name.split('_').collect();
        let at = when(&p.iter().take(6).copied().collect::<String>()).map_or(0, |t| t.0);
        let walk: Vec<(&str, i64)> = ops.iter().map(|o| (o.eq.as_str(), o.start)).collect();
        pose::since(&walk, &self.lines, inspected, at, key)
    }

    /// 並べる設備から検査までに通った設備（時刻の順。同じ設備は 1 度）と、そのかけ方
    pub fn route(&self, path: &str) -> Vec<&str> {
        let ops = self.ops(path);
        let from = self.key_op(path).and_then(|k| ops.iter().position(|o| o == k)).unwrap_or(ops.len());
        ops[from..].iter().map(|o| o.eq.as_str()).collect()
    }

    /// 設備のかけ方
    pub fn line(&self, eq: &str) -> Option<&Line> {
        self.lines.get(eq)
    }

    /// 設備のかけ方を聞く（聞いた名前が増えたときだけ）。inspected … 検査した設備
    pub fn ask_lines(&mut self, inspected: &str, cx: &mut Context<Self>) {
        let names: BTreeSet<String> =
            self.groups.iter().flat_map(|g| g.1.iter().cloned()).chain((!inspected.is_empty()).then(|| inspected.to_string())).collect();
        if !self.picked() || names.is_subset(&self.lines_of) {
            return;
        }
        self.lines_of.extend(names);
        self.read_lines(cx);
    }

    fn read_lines(&self, cx: &mut Context<Self>) {
        let t = api(cx).send(cx, "POST", "/api/pose", json!({"names": self.lines_of}));
        cx.spawn(async move |this, cx| {
            let v = t.await.unwrap_or_default();
            let _ = this.update(cx, |me, cx| {
                let new: BTreeMap<String, Line> = serde_json::from_value(v["lines"].clone()).unwrap_or_default();
                if new != me.lines {
                    me.lines = new;
                    me.ver += 1;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 撮影: 作り物の履歴（設備は設備マスタにある名前で）にし、設備 on で並べる
    pub(super) fn pretend(&mut self, groups: &[(&str, &[&str])], ops: HashMap<String, Vec<Op>>, lines: BTreeMap<String, Line>, on: &str) {
        self.task = None;
        (self.any, self.asking, self.building, self.by_work) = (Some(true), false, None, true);
        self.groups = groups.iter().map(|g| (g.0.into(), g.1.iter().map(|e| e.to_string()).collect())).collect();
        self.place.clear();
        for (i, g) in self.groups.iter().enumerate() {
            self.place.extend(g.1.iter().enumerate().map(|(k, e)| (e.clone(), (i, k))));
        }
        self.lines_of = self.place.keys().cloned().chain(lines.keys().cloned()).collect();
        (self.ops, self.lines, self.on) = (ops, lines, vec![on.into()]);
        self.lots.clear();
        self.ver += 1;
    }

    /// 巻出しの向きを直す（この PC の全部の図に効く）
    pub fn set_unwind(&mut self, eq: &str, unwind: &str, cx: &mut Context<Self>) {
        let t = api(cx).send(cx, "POST", "/api/pose/unwind", json!({"eq": eq, "unwind": unwind}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| match r {
                Ok(_) => me.read_lines(cx),
                Err(e) => crate::model::model(cx).update(cx, |m, cx| m.set_status(&e, true, cx)),
            });
        })
        .detach();
    }

    /// 並べる時刻（作業の順なら 2026_10_22_08_05_00 の形の作業開始・検査の順ならフォルダの名前のまま）
    pub fn time_name(&self, path: &str, name: &str) -> String {
        let at = if self.by_work && self.picked() { self.key_op(path) } else { None };
        at.and_then(|o| chrono::DateTime::from_timestamp(o.start, 0))
            .map_or(name.to_string(), |t| t.format("%Y_%m_%d_%H_%M_%S").to_string())
    }

    /// 設備を選ぶ・外す（選ぶと、その設備の作業の順に並ぶ）
    pub fn toggle(&mut self, eq: &str, cx: &mut Context<Self>) {
        match self.on.iter().position(|e| e == eq) {
            Some(i) => {
                self.on.remove(i);
            }
            None => {
                if self.on.is_empty() {
                    self.by_work = true;
                }
                self.on.push(eq.into());
            }
        }
        self.changed(cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.on.clear();
        self.changed(cx);
    }

    pub fn set_order(&mut self, by_work: bool, cx: &mut Context<Self>) {
        self.by_work = by_work;
        self.ver += 1;
        cx.notify();
    }

    /// 選んだ設備が変わった: その設備の実績の項目を聞き、項目の値を引いていれば引き直す
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.ver += 1;
        cx.notify();
        let Some(eq) = self.on.last().cloned() else {
            self.columns.clear();
            self.value = None;
            return;
        };
        let t = api(cx).send(cx, "POST", "/api/history/columns", json!({"equip": &eq}));
        cx.spawn(async move |this, cx| {
            let v = t.await.unwrap_or_default();
            let _ = this.update(cx, |me, cx| {
                // 待つ間に別の設備を選んでいたら、その答えを待つ
                if me.on.last() != Some(&eq) {
                    return;
                }
                let lot = v["lot"].as_str().unwrap_or("");
                me.columns = v["columns"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.as_str())
                    .filter(|c| *c != lot)
                    .map(String::from)
                    .collect();
                cx.notify();
            });
        })
        .detach();
        if self.value.is_some() {
            self.pick_value(self.value.clone(), cx);
        }
    }

    /// 実績の項目を選ぶ（値を引き直す）
    pub fn pick_value(&mut self, col: Option<String>, cx: &mut Context<Self>) {
        self.value = col;
        self.ver += 1;
        self.done.clear();
        self.last = None;
        self.whole = None;
        // 聞いている途中でも聞き直す（前の項目の答えは捨てる）
        self.fetch(cx);
    }

    /// 設備ごとの、渡したロットの数。その設備を選びに足したときに残る数（ほかの工程の選びは込み・同じ工程の中は「どれか」なので込めない）
    pub fn counts<'a>(&self, paths: impl Iterator<Item = &'a str>) -> HashMap<String, usize> {
        let mut out: HashMap<String, usize> = HashMap::new();
        for p in paths {
            let eqs: HashSet<&String> = self.ops(p).iter().map(|o| &o.eq).collect();
            for e in eqs.into_iter().filter(|e| self.passes_but(p, self.group_at(e))) {
                *out.entry(e.clone()).or_default() += 1;
            }
        }
        out
    }

    /// 傾向の「通った設備」
    pub fn via(&self, path: &str) -> Vec<Via> {
        self.ops(path)
            .iter()
            .filter_map(|o| {
                let at = *self.place.get(&o.eq)?;
                Some(Via { at, group: self.groups[at.0].0.clone(), eq: o.eq.clone() })
            })
            .collect()
    }

    /// 工程 g で通った設備（2 台以上なら「CM1・CM2」）
    pub fn eq_in(&self, path: &str, g: usize) -> String {
        let mut out: Vec<&str> = vec![];
        for o in self.ops(path).iter().filter(|o| self.group_at(&o.eq) == Some(g)) {
            if !out.contains(&o.eq.as_str()) {
                out.push(&o.eq);
            }
        }
        out.join("・")
    }

    /// 条件の言葉（書き出しの条件・図の見出し）
    pub fn label(&self) -> String {
        if !self.picked() {
            return String::new();
        }
        let mut gs: Vec<Option<usize>> = vec![];
        for e in &self.on {
            let g = self.group_at(e);
            if !gs.contains(&g) {
                gs.push(g);
            }
        }
        let part = |g: &Option<usize>| self.on.iter().filter(|e| self.group_at(e) == *g).cloned().collect::<Vec<_>>().join(" か ");
        gs.iter().map(part).collect::<Vec<_>>().join("・") + " を通ったロット"
    }
}

/// 作業の時刻の字（10/22 08:05）
pub fn at(t: i64) -> String {
    dt_core::quality::history::stamp(t).get(5..).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> Work {
        let mut w = Work::default();
        let v = json!({"any": true, "building": null, "notes": [],
            "groups": [{"name": "熱間", "equips": ["HOT"]}, {"name": "冷間", "equips": ["CM1", "CM2"]}],
            "lots": {"/a/2026_10_25_22_03_53": [["HOT", 10, 20, null], ["CM1", 30, 40, null], ["CM2", 50, 60, null]],
                     "/a/2026_10_26_22_03_53": [["HOT", 5, 6, null], ["CM1", 7, 8, null]]}});
        assert_eq!(w.take(&["/a/2026_10_25_22_03_53".into(), "/a/2026_10_26_22_03_53".into()], Ok(Answer::of(&v))), None);
        w
    }

    #[test]
    fn lots_are_asked_again_when_the_index_changes_behind() {
        let mut w = Work::default();
        for (p, no) in [("/a/x", "1"), ("/a/y", "2")] {
            w.lots.insert(p.into(), key_of([no]));
        }
        let r = |ver: u64, checking: bool, lots: Value| {
            Ok(Answer::of(&json!({"any": true, "building": null, "notes": [], "groups": [{"name": "熱間", "equips": ["HOT"]}],
                                  "ver": ver, "checking": checking, "after": null, "lots": lots})))
        };
        let both = ["/a/x".to_string(), "/a/y".to_string()];
        // 古い索引で答えながら、裏で確かめている
        assert_eq!(w.take(&both, r(1, true, json!({"/a/x": [["HOT", 1, 2, null]], "/a/y": []}))), Some(WATCH));
        let ver = w.ver;
        assert_eq!(w.take(&[], r(2, true, json!({}))), Some(WATCH), "確かめが済むまで待つ");
        assert_eq!((w.ver, w.ops("/a/x").len()), (ver, 1), "中身が変わらなければ、作り直させない");
        assert_eq!(w.take(&[], r(3, false, json!({}))), Some(Duration::ZERO), "索引が変わったので聞き直す");
        assert_eq!(w.take(&both, r(3, false, json!({"/a/x": [["HOT", 1, 2, null]], "/a/y": [["HOT", 3, 4, null]]}))), None);
        assert_eq!((w.ops("/a/y").len(), w.ver), (1, ver + 1));
    }

    #[test]
    fn works_left_out_by_the_key_are_told() {
        let mut w = Work::default();
        w.lots.insert("/a/x".into(), key_of([" L1 ", "88", "A5182", "H19"]));
        assert_eq!(w.lots["/a/x"].marks, ["88", "A5182", "H19"]);
        let v = json!({"any": true, "building": null, "notes": [], "groups": [], "ver": 1, "checking": false, "lots": {"/a/x": []},
            "apart": {"/a/x": {"at": 1, "mine": "A5182", "theirs": "5182", "eq": "HOT"}}});
        w.take(&["/a/x".into()], Ok(Answer::of(&v)));
        let (n, why) = w.apart(["/a/x", "/a/y"].into_iter()).unwrap();
        assert!(n == 1 && why.ends_with("L1: 検査計の材質「A5182」・実績の製造材質「5182」（HOT）"), "{why}");
        assert!(w.apart(["/a/y"].into_iter()).is_none());
    }

    #[test]
    fn known_lots_are_not_asked_over_and_over_while_the_index_is_made() {
        let mut w = Work::default();
        w.lots.insert("/a/x".into(), key_of(["1"]));
        let r = |building: Value, lots: Value| {
            Ok(Answer::of(&json!({"any": true, "building": building, "notes": [], "groups": [], "ver": 1, "checking": true, "lots": lots})))
        };
        let x = ["/a/x".to_string()];
        assert_eq!(w.next(), x);
        assert_eq!(w.take(&x, r(json!({"n": 1, "total": 9}), json!({"/a/x": []}))), Some(AGAIN));
        let ver = w.ver;
        assert!(w.next().is_empty(), "聞いたばかりのロットは、進みだけを聞く");
        w.lots.insert("/a/y".into(), key_of(["2"]));
        let y = ["/a/y".to_string()];
        assert_eq!(w.next(), y, "まだ聞いていないロットは、すぐ聞く");
        w.take(&y, r(json!({"n": 2, "total": 9}), json!({"/a/y": []})));
        assert_eq!(w.ver, ver, "実績の無いロットが増えただけなら、表を作り直させない");
        w.whole = Instant::now().checked_sub(PARTIAL);
        assert_eq!(w.next().len(), 2, "間を空けて、できた分を聞き直す");
        assert_eq!(w.take(&[], r(Value::Null, json!({}))), Some(Duration::ZERO), "作り終えたら、全部聞く");
        assert_eq!(w.next().len(), 2);
    }

    #[test]
    fn machines_of_one_process_are_or_and_processes_are_and() {
        let mut w = work();
        let (a, b) = ("/a/2026_10_25_22_03_53", "/a/2026_10_26_22_03_53");
        w.on = vec!["CM1".into(), "CM2".into()];
        assert!(w.passes(a) && w.passes(b));
        w.on = vec!["CM2".into(), "HOT".into()];
        assert_eq!((w.passes(a), w.passes(b)), (true, false));
        assert_eq!(w.label(), "CM2・HOT を通ったロット");
        w.by_work = true;
        assert_eq!(w.key_op(a).map(|o| o.start), Some(10), "後に選んだ工程の作業で並べる");
        assert_eq!(w.time_name(a, "x"), "1970_01_01_00_00_10");
        assert_eq!((w.eq_in(a, 1), w.via(b).len()), ("CM1・CM2".into(), 2));
        // 数は「足したときに残るロット」: 冷間で CM2 を選んでいるので、熱間は a だけ・同じ冷間の CM1 は両方
        let n = w.counts([a, b].into_iter());
        assert_eq!((n["HOT"], n["CM1"], n["CM2"]), (1, 2, 1));
    }
}
