//! 設備の履歴: 範囲のロットが、どの設備をいつ通ったか（作業実績から。dt_core::quality::history）と、履歴での絞り込み・並び。
//!
//! 1 つの条件（通った設備・並び）を、ロット表の見方（表・傾向・幅位置・履歴）の全部が使う。見方を替えても条件は変わらない。
//! - 設備は幾つでも選べる。同じ工程の中は「どれか」、工程が違えば「どちらも」通ったロット
//! - 選ぶと、その設備で作業した順に並ぶ（検査の順にも戻せる）
//! - 索引を作っている間は、できた分から出し、終わるまで問い直す

use crate::api::api;
use dt_core::trend::Via;
use gpui::{Context, Task};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// 索引を作っている間に問い直す間
const AGAIN: Duration = Duration::from_millis(700);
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

#[derive(Default)]
pub struct Work {
    /// 作業実績のデータ元があるか（None: まだ聞いていない）
    pub any: Option<bool>,
    /// 工程のまとまりと設備（並びの順）
    pub groups: Vec<(String, Vec<String>)>,
    place: HashMap<String, (usize, usize)>,
    /// ロット（道）→ 通った作業（開始の順）
    ops: HashMap<String, Vec<Op>>,
    /// 履歴を聞くロット（道 → ロットNo）と、答えの決まったロット
    lots: HashMap<String, String>,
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
    /// 変わるたびに増える（使う側が作り直すかを決める）
    pub ver: u64,
    asking: bool,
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

    /// データ元の設定が変わった: 初めから聞き直す
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.any = None;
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
        self.fresh = true;
        self.fetch(cx);
    }

    /// ロットの履歴を聞く（聞いたことのある物は聞かない）
    pub fn ask(&mut self, lots: impl IntoIterator<Item = (String, String)>, cx: &mut Context<Self>) {
        let mut new = false;
        for (p, no) in lots {
            if !no.is_empty() && self.lots.get(&p) != Some(&no) {
                self.done.remove(&p);
                self.lots.insert(p, no);
                new = true;
            }
        }
        if new && (!self.asking || self.watching) {
            self.fetch(cx);
        }
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        self.asking = true;
        self.watching = false;
        let a = api(cx);
        self.task = Some(cx.spawn(async move |this, cx| loop {
            // 続けて届くロット（40 ずつ読む）をまとめて聞く
            cx.background_executor().timer(Duration::from_millis(30)).await;
            let Ok((sent, body)) = this.update(cx, |me, _| {
                let sent: Vec<String> = me.lots.keys().filter(|p| !me.done.contains(*p)).cloned().collect();
                let lots: Vec<Value> = sent.iter().map(|p| json!({"id": p, "no": me.lots[p], "at": name_of(p)})).collect();
                let value = me.value.as_ref().map(|c| json!({"equips": me.on, "column": c}));
                (sent, json!({"lots": lots, "value": value, "fresh": me.fresh, "after": me.after}))
            }) else {
                return;
            };
            let t = cx.update(|cx| a.send_long(cx, "POST", "/api/history", body));
            let r = t.await;
            let more = this.update(cx, |me, cx| {
                let more = me.take(&sent, r);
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

    /// 答えを入れる → まだ聞くなら、待つ間
    fn take(&mut self, sent: &[String], r: Result<Value, String>) -> Option<Duration> {
        let v = match r {
            Ok(v) => v,
            Err(e) => {
                self.err = Some(e);
                self.fresh = false;
                self.after = None;
                return None;
            }
        };
        self.err = None;
        let mut changed = self.any != Some(v["any"] == true);
        self.any = Some(v["any"] == true);
        let strs = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
        let groups: Vec<(String, Vec<String>)> =
            v["groups"].as_array().into_iter().flatten().map(|g| (g["name"].as_str().unwrap_or("").into(), strs(&g["equips"]))).collect();
        changed |= groups != self.groups;
        self.groups = groups;
        self.place.clear();
        for (i, g) in self.groups.iter().enumerate() {
            for (k, e) in g.1.iter().enumerate() {
                self.place.insert(e.clone(), (i, k));
            }
        }
        self.notes = strs(&v["notes"]);
        self.building =
            v["building"].as_object().map(|b| (b["n"].as_u64().unwrap_or(0) as usize, b["total"].as_u64().unwrap_or(0) as usize));
        let ver = v["ver"].as_u64().unwrap_or(0);
        self.stale |= !self.done.is_empty() && ver != self.seen;
        for p in sent {
            let ops: Vec<Op> = v["lots"][p]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| Op {
                    eq: o[0].as_str().unwrap_or("").into(),
                    start: o[1].as_i64().unwrap_or(0),
                    end: o[2].as_i64(),
                    val: o[3].as_str().unwrap_or("").into(),
                })
                .collect();
            if self.ops.get(p) != Some(&ops) {
                self.ops.insert(p.clone(), ops);
                changed = true;
            }
            if self.building.is_none() {
                self.done.insert(p.clone());
            }
        }
        // 使う側が作り直すのは、中身が変わったときだけ
        self.ver += u64::from(changed);
        self.fresh = false;
        self.after = v["after"].as_u64();
        if self.building.is_some() {
            return Some(AGAIN);
        }
        let checking = v["checking"] == true;
        if self.stale && !checking {
            // 裏の確かめで索引が変わった: 前に聞いたロットも聞き直す
            self.done = sent.iter().cloned().collect();
            self.stale = false;
        }
        self.seen = ver;
        let left = self.lots.keys().any(|p| !self.done.contains(p));
        self.watching = !left && checking;
        match (left, checking) {
            (true, _) => Some(Duration::ZERO),
            (_, true) => Some(WATCH),
            _ => None,
        }
    }

    // ---------------------------------------------------------------- 絞り込み・並び

    pub fn ops(&self, path: &str) -> &[Op] {
        self.ops.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    /// 設備の工程（まとまり）の番号
    pub fn group_at(&self, eq: &str) -> Option<usize> {
        self.place.get(eq).map(|p| p.0)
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
        assert_eq!(w.take(&["/a/2026_10_25_22_03_53".into(), "/a/2026_10_26_22_03_53".into()], Ok(v)), None);
        w
    }

    #[test]
    fn lots_are_asked_again_when_the_index_changes_behind() {
        let mut w = Work::default();
        for (p, no) in [("/a/x", "1"), ("/a/y", "2")] {
            w.lots.insert(p.into(), no.into());
        }
        let r = |ver: u64, checking: bool, lots: Value| {
            Ok(json!({"any": true, "building": null, "notes": [], "groups": [{"name": "熱間", "equips": ["HOT"]}],
                      "ver": ver, "checking": checking, "after": null, "lots": lots}))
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
