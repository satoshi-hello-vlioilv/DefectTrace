//! 新着のロットの見張りと、前後のロットへの送り。
//!
//! 見張り: 設備ごとに、いちばん新しい日（と 1 つ前の日。日をまたいだ直後の取りこぼしを防ぐ）のフォルダだけを、1 分ごとに読み直す。
//! 前に見た時に無かったロットを木に足し、「新着」として覚える（開けば消える）。初めて読んだときの物は新着にしない。
//! 検査の途中のロットは値が変わるので、新しい 2 ロットの行は、始まって少しの間（SETTLE_H 時間）、ファイルが変わるたびに読み直す。
//!
//! 送り: 木で見えている順（上が新しい）に、絞り込みに残っているロットを 1 つずつ。日の端では、隣の日を読んで続ける。

use super::{Kind, LotSum, Node, TreeView};
use crate::api::{api, q};
use crate::model::{model, Lot, ModelEvent};
use crate::scout::scout;
use dt_core::text::text_of;
use gpui::{Context, Task};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// 読み直す間隔。
const EVERY: Duration = Duration::from_secs(60);
/// 起動して最初に読むまで（最初の画面の読み込みを待たせない）。
const FIRST: Duration = Duration::from_secs(4);
/// 新しいロットの行を読み直し続ける時間（検査は長くても数時間）。
const SETTLE_H: i64 = 3;
/// 前後の日を探して読むフォルダの数の上限（空の月が続いても止まる）。
const REACH: usize = 40;

/// 新着の様子。
#[derive(Default)]
pub(super) struct Watch {
    /// 設備の場所 → これまでに見たロット（新しい日の分だけ）
    seen: HashMap<String, HashSet<String>>,
    /// まだ開いていない新着（新しい順）
    fresh: Vec<Lot>,
    /// 前後へ送っている間（連打で飛ばさない）
    moving: bool,
}

/// 見張りで読んだフォルダ 1 つ: (場所, /api/children の答え)
type Level = (String, Vec<Value>);

fn is_day(name: &str) -> bool {
    let p: Vec<&str> = name.split('_').collect();
    p.len() == 3 && [4, 2, 2].iter().zip(&p).all(|(n, s)| s.len() == *n && s.bytes().all(|b| b.is_ascii_digit()))
}

/// 今読んだ levels のロットのうち、前に見ていない物（新しい順）。初めてなら覚えるだけ。
fn news(seen: &mut HashMap<String, HashSet<String>>, root: &str, levels: &[Level]) -> Vec<String> {
    let now: Vec<String> = levels.iter().flat_map(|l| &l.1).filter(|c| c["kind"] == "lot").map(|c| text_of(&c["path"])).collect();
    let first = !seen.contains_key(root);
    let old = seen.entry(root.to_string()).or_default();
    let new: Vec<String> = now.iter().filter(|p| !first && !old.contains(*p)).cloned().collect();
    old.extend(now);
    new
}

impl TreeView {
    /// 見張りを始める（作るときに 1 度）。
    pub(super) fn start_watch(&mut self, cx: &mut Context<Self>) {
        cx.subscribe(&model(cx), |me, _, e: &ModelEvent, cx| {
            if matches!(e, ModelEvent::LotOpened) {
                if let Some(p) = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone()) {
                    me.watch.fresh.retain(|l| l.path != p);
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST).await;
            loop {
                let Ok(roots) = this.update(cx, |me, _| me.roots.iter().map(|&r| me.nodes[r].path.clone()).collect::<Vec<_>>()) else {
                    return;
                };
                for root in roots {
                    let a = cx.update(|cx| api(cx));
                    let mut levels: Vec<Level> = vec![];
                    let mut next = vec![root.clone()];
                    let mut whole = true;
                    while let Some(path) = next.pop() {
                        let t = cx.update(|cx| a.get(cx, "/api/children", q(&[("path", &path)])));
                        // 届かない設備は、次の回にまた読む（開いている画面には何も出さない）
                        let Ok(v) = t.await else {
                            whole = false;
                            break;
                        };
                        let kids = v.as_array().cloned().unwrap_or_default();
                        // 日付の名前の節を先に（memo などの名前が並びの頭に来ても、日付の方へ降りる）
                        let mut dirs: Vec<&Value> = kids.iter().filter(|c| c["kind"] != "lot").collect();
                        dirs.sort_by_key(|c| !text_of(&c["name"]).starts_with(|x: char| x.is_ascii_digit()));
                        // 新しい順: 日の段では 2 つ、上の段では 1 つだけ降りる。日が分かれたら、それより下は探さない
                        let take = if dirs.first().is_some_and(|c| is_day(&text_of(&c["name"]))) { 2 } else { 1 };
                        if levels.len() < 6 && !levels.iter().any(|l| l.1.iter().any(|c| c["kind"] == "lot") && path.starts_with(&l.0)) {
                            next.extend(dirs.iter().take(take).rev().map(|c| text_of(&c["path"])));
                        }
                        levels.push((path, kids));
                    }
                    // 途中までしか読めなかった回は使わない（半分だけ覚えると、次の回に残りが全部「新着」に見える）
                    let took = this.update(cx, |me, cx| {
                        if whole {
                            me.take_levels(&root, levels, cx)
                        }
                    });
                    if took.is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
    }

    /// 読み直した物を木に足し、新着を覚える。
    pub(super) fn take_levels(&mut self, root: &str, levels: Vec<Level>, cx: &mut Context<Self>) {
        let new = news(&mut self.watch.seen, root, &levels);
        let eq = self.nodes.iter().find(|n| n.path == root).map(|n| n.eq.clone()).unwrap_or_default();
        let open = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone());
        let fresh: Vec<Lot> = new.iter().filter(|p| open.as_ref() != Some(p)).map(|p| Lot::from_path(p, &eq)).collect();
        for l in fresh {
            if !self.watch.fresh.iter().any(|x| x.path == l.path) {
                self.watch.fresh.push(l);
            }
        }
        self.watch.fresh.sort_by(|a, b| b.name.cmp(&a.name));
        let mut read = new;
        for (path, kids) in &levels {
            // まだ開いていない節は、開いたときに読む
            let Some(i) = self.nodes.iter().position(|n| n.path == *path && n.kids.is_some()) else { continue };
            read.extend(self.merge(i, kids));
        }
        // 新しいロットは、検査の途中なら値が変わる。次のロットが始まったときに前のロットの終わりの値も取れるよう、2 つを見る
        let lots = levels.iter().flat_map(|l| &l.1).filter(|c| c["kind"] == "lot").map(|c| text_of(&c["path"]));
        // 下見を頼む（新しい 2 ロットは、検査の途中かもしれないので、見ていてももう 1 度）
        let lots: Vec<String> = lots.collect();
        let scouts: Vec<Lot> = lots.iter().map(|p| Lot::from_path(p, &eq)).collect();
        let lots = lots.into_iter();
        let mut lots: Vec<(String, String)> = lots.map(|p| (Lot::from_path(&p, "").name, p)).collect();
        lots.sort_by(|a, b| b.cmp(a));
        let mut again: Vec<String> = vec![];
        for (name, p) in lots.into_iter().take(2) {
            let at = chrono::NaiveDateTime::parse_from_str(&name, "%Y_%m_%d_%H_%M_%S").ok();
            if at.is_some_and(|t| (chrono::Local::now().naive_local() - t).num_hours() < SETTLE_H) {
                read.push(p.clone());
                again.push(p);
            }
        }
        scout(cx).update(cx, |s, cx| s.ask(scouts, &again, cx));
        read.sort();
        read.dedup();
        read.retain(|p| self.nodes.iter().any(|n| n.path == *p));
        if !read.is_empty() {
            self.reread(read, cx);
        }
        cx.notify();
    }

    /// 節 i の子に、増えた物を答えの順で差し込む。→ 増えたロット
    fn merge(&mut self, i: usize, kids: &[Value]) -> Vec<String> {
        let mut have = self.nodes[i].kids.clone().unwrap_or_default();
        let (eq, depth) = (self.nodes[i].eq.clone(), self.nodes[i].depth + 1);
        let mut added = vec![];
        for (at, c) in kids.iter().enumerate() {
            let path = text_of(&c["path"]);
            if have.iter().any(|&k| self.nodes[k].path == path) {
                continue;
            }
            let lot = c["kind"] == "lot";
            let k = self.push(Node {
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
            have.insert(at.min(have.len()), k);
            if lot {
                added.push(path);
            }
        }
        self.nodes[i].kids = Some(have);
        added
    }

    /// 行の要約を読み直す（ファイルが変わっていれば、覚えを捨てて）。
    fn reread(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let t = api(cx).send(cx, "POST", "/api/lotsum", json!({"paths": paths, "fresh": true}));
        cx.spawn(async move |this, cx| {
            let Ok(res) = t.await else { return };
            let _ = this.update(cx, |me, cx| {
                for (p, s) in res.as_object().into_iter().flatten() {
                    for n in me.nodes.iter_mut().filter(|n| n.kind == Kind::Lot && n.path == *p) {
                        n.sum = Some(LotSum::from(s, p));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn is_fresh(&self, path: &str) -> bool {
        self.watch.fresh.iter().any(|l| l.path == path)
    }

    /// まだ開いていない新着（新しい順）。
    pub fn fresh(&self) -> &[Lot] {
        &self.watch.fresh
    }

    /// 新着の知らせを消す（開かずに済ませる）。
    pub fn clear_fresh(&mut self, cx: &mut Context<Self>) {
        self.watch.fresh.clear();
        cx.notify();
    }

    /// 新着のうち、いちばん古い物から開く（来た順に見る）。
    pub fn open_fresh(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.watch.fresh.last().cloned() {
            model(cx).update(cx, |m, cx| m.open_lot(l, cx));
        }
    }

    // ------------------------------------------------------------ 前後のロット

    /// 前後のロットを開く（down: 木の下へ〈古い方〉）。todo: 印の付いていない（未確認の）ロットだけを送る。
    pub fn step_lot(&mut self, down: bool, todo: bool, cx: &mut Context<Self>) {
        if self.watch.moving {
            return;
        }
        let Some(open) = model(cx).read(cx).lot.as_ref().map(|l| l.path.clone()) else { return };
        self.watch.moving = true;
        let f = self.filter.read(cx).value().trim().to_lowercase();
        let t = self.seek(open, down, todo, f, cx);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.watch.moving = false;
                let m = model(cx);
                match r {
                    Some(l) => m.update(cx, |m, cx| m.open_lot(l, cx)),
                    None => {
                        let what = if todo { "未確認のロット" } else { "ロット" };
                        let t = format!("これより{}{what}はありません", if down { "古い" } else { "新しい" });
                        m.update(cx, |m, cx| m.set_status(t, false, cx))
                    }
                }
            });
        })
        .detach();
    }

    /// ロット from の前後のロット（f: 絞り込みの字。空でなければ、読んである日の中だけを探す）。要れば隣の日を読む。
    pub fn seek(&mut self, from: String, down: bool, todo: bool, f: String, cx: &mut Context<Self>) -> Task<Option<Lot>> {
        cx.spawn(async move |this, cx| {
            // 開いたばかりのロットは、木がそこまで開くのを待つ
            while this.update(cx, |me, _| me.revealing && me.find_lot(&from).is_none()).unwrap_or(false) {
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            // 読めなかった節は、中が無い物として通り過ぎる（同じ所を読み続けない）
            let mut unread: HashSet<usize> = HashSet::new();
            let mut found = None;
            for left in (0..REACH).rev() {
                let step = this.update(cx, |me, cx| {
                    let start = me.find_lot(&from)?;
                    match me.walk(start, down, todo, (left > 0).then_some(&unread), &f, cx) {
                        Walk::Lot(i) => {
                            found = Some(Lot::from_path(&me.nodes[i].path, &me.nodes[i].eq));
                            None
                        }
                        Walk::End => None,
                        Walk::Load(i) => Some((i, me.load_kids(i, cx))),
                    }
                });
                let Ok(Some((i, t))) = step else { break };
                t.await;
                if this.update(cx, |me, _| me.nodes[i].kids.is_none()).unwrap_or(true) {
                    unread.insert(i);
                }
            }
            found
        })
    }

    pub(super) fn find_lot(&self, path: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.kind == Kind::Lot && n.path == path)
    }

    /// 読んである、同じ設備のロット（木の順。上が新しい）と、行の見出し。
    pub fn known_lots(&self, eq: &str) -> Vec<(Lot, String)> {
        let mut v: Vec<(Lot, String)> = self
            .nodes
            .iter()
            .filter(|n| n.kind == Kind::Lot && n.eq == eq)
            .map(|n| (Lot::from_path(&n.path, &n.eq), n.sum.as_ref().map(|s| s.words()).unwrap_or_default()))
            .collect();
        v.sort_by(|a, b| b.0.name.cmp(&a.0.name));
        v.dedup_by(|a, b| a.0.path == b.0.path);
        v
    }

    /// 節 path と同じ年・月・日の、設備ごとの場所（設備で比べるとき）。
    pub fn peers(&self, path: &str) -> Vec<(String, String)> {
        let roots: Vec<&Node> = self.roots.iter().map(|&r| &self.nodes[r]).collect();
        let Some(rest) = roots.iter().filter_map(|r| path.strip_prefix(r.path.as_str())).min_by_key(|r| r.len()) else {
            return vec![];
        };
        roots.iter().map(|r| (r.eq.clone(), format!("{}{rest}", r.path))).collect()
    }

    /// 節 from から木の順に進み、次に開くロットか、読まないと分からない節を返す。may_load: まだ読んでいない節を読んでよいとき、
    /// 読めなかった節（通り過ぎる）。
    fn walk(&self, from: usize, down: bool, todo: bool, may_load: Option<&HashSet<usize>>, f: &str, cx: &Context<Self>) -> Walk {
        let marks = crate::marks::marks(cx);
        let ok = |i: usize| {
            let n = &self.nodes[i];
            self.lot_hit(n, f, cx) && !(todo && !marks.read(cx).state(&crate::marks::id_of(&Lot::from_path(&n.path, &n.eq))).is_empty())
        };
        let mut at = from;
        loop {
            // 兄弟の次へ。無ければ親の次へ。設備の端では止まる（別の設備へは移らない）
            let Some(parent) = self.nodes[at].parent else { return Walk::End };
            let kids = self.nodes[parent].kids.as_deref().unwrap_or(&[]);
            let Some(ix) = kids.iter().position(|&k| k == at) else { return Walk::End };
            let next = if down { kids.get(ix + 1) } else { ix.checked_sub(1).and_then(|i| kids.get(i)) };
            let Some(&n) = next else {
                at = parent;
                continue;
            };
            match self.descend(n, down, &ok, may_load.filter(|_| f.is_empty())) {
                Some(w) => return w,
                None => at = n,
            }
        }
    }

    /// 節 i の中の、進む向きで最初のロット（無ければ None）。
    fn descend(&self, i: usize, down: bool, ok: &dyn Fn(usize) -> bool, may_load: Option<&HashSet<usize>>) -> Option<Walk> {
        let n = &self.nodes[i];
        if n.kind == Kind::Lot {
            return ok(i).then_some(Walk::Lot(i));
        }
        let Some(kids) = &n.kids else { return may_load.is_some_and(|unread| !unread.contains(&i)).then_some(Walk::Load(i)) };
        let mut go = |k: &usize| self.descend(*k, down, ok, may_load);
        if down {
            kids.iter().find_map(&mut go)
        } else {
            kids.iter().rev().find_map(&mut go)
        }
    }

    /// 撮影・試験: 開いているロットの日を、14 ロットある日にする（行の字は、読んであるロットの写し）。→ その日のロット（新しい順）
    pub fn pretend_day(&mut self, open: &Lot, cx: &mut Context<Self>) -> Vec<Lot> {
        let Some(i) = self.find_lot(&open.path) else { return vec![] };
        let Some(day) = self.nodes[i].parent else { return vec![] };
        let dir = self.nodes[day].path.clone();
        let have = self.nodes[day].kids.clone().unwrap_or_default();
        let sums: Vec<LotSum> = have.iter().filter_map(|&k| self.nodes[k].sum.clone()).collect();
        let Some(date) = open.name.get(..10).map(str::to_string) else { return vec![] };
        for k in 0..12usize {
            let (h, m) = (23 - (k * 93 / 60 + (k > 1) as usize), (k * 37 + 11) % 60);
            let name = format!("{date}_{h:02}_{m:02}_{:02}", (k * 17) % 60);
            let path = format!("{dir}/{name}");
            let mut sum = sums.get(k % sums.len().max(1)).cloned().unwrap_or_default();
            sum.time = format!("{h:02}:{m:02}");
            for (at, it) in sum.items.iter_mut().enumerate() {
                match (at, it.1.as_str()) {
                    (0, _) => it.2 = format!("L2610-{:04}", 131 - k),
                    (_, "@lot") => it.2 = sum.time.clone(),
                    _ => {}
                }
            }
            sum.flags = match k {
                4 => json!({"overload": 3, "overload_defined": true}),
                5 | 9 => json!({"no_image": true, "overload_defined": true, "overload": 0}),
                _ => json!({"overload": 0, "overload_defined": true}),
            };
            let (eq, depth) = (self.nodes[day].eq.clone(), self.nodes[i].depth);
            let n =
                Node { path, name, eq, kind: Kind::Lot, depth, parent: Some(day), kids: None, open: false, loading: false, sum: Some(sum) };
            let at = self.push(n);
            self.nodes[day].kids.get_or_insert_default().push(at);
        }
        let mut kids = self.nodes[day].kids.take().unwrap_or_default();
        kids.sort_by(|a, b| self.nodes[*b].name.cmp(&self.nodes[*a].name));
        let lots = kids
            .iter()
            .filter(|&&k| self.nodes[k].kind == Kind::Lot)
            .map(|&k| Lot::from_path(&self.nodes[k].path, &self.nodes[k].eq))
            .collect();
        self.nodes[day].kids = Some(kids);
        self.reveal_open();
        cx.notify();
        lots
    }

    /// 撮影・試験: 新しいロットが来たことにする。
    pub fn pretend_fresh(&mut self, lots: Vec<Lot>, cx: &mut Context<Self>) {
        self.watch.fresh = lots;
        cx.notify();
    }
}

enum Walk {
    Lot(usize),
    Load(usize),
    End,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lots_seen_after_the_first_look_are_news() {
        let lv = |names: &[&str]| vec![("/r/d".to_string(), names.iter().map(|n| json!({"path": n, "kind": "lot"})).collect::<Vec<_>>())];
        let mut seen = HashMap::new();
        assert!(news(&mut seen, "/r", &lv(&["a", "b"])).is_empty(), "初めては知らせない");
        assert_eq!(news(&mut seen, "/r", &lv(&["c", "a", "b"])), ["c"]);
        assert!(news(&mut seen, "/r", &lv(&["c", "a"])).is_empty());
        assert!(news(&mut seen, "/other", &lv(&["x"])).is_empty(), "設備ごと");
    }

    #[test]
    fn days_are_told_from_months() {
        assert!(is_day("2026_10_25") && !is_day("2026_10") && !is_day("2026") && !is_day("work_10_25"));
    }
}
