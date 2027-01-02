//! 開いているロットの状態（版 4.14 までの app.js の S）。画面の各部はこれを読んで描き、知らせ（ModelEvent）で描き直す。
//!
//! ここが持つのは、どの部品も使う物だけ: ロット・画像の並び・選んだ画像・画像と欠陥の対応・ロット情報・画像情報・表示項目（pins）・
//! フィルタと仕分けの答え（絞る組）・見方（画像一覧／MAP／転写／ピッチ）・窓（画像を見る／ロット表）・読み込みの段階・下の状態の字。
//! 各部だけが使う物（MAP の描き方・転写の条件 など）は、その部品が持つ。

use crate::api::{api, q};
use crate::prefs::{pref, set_pref};
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Task};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 開いているロット。
#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    pub path: String,
    /// フォルダの名前（2026_10_25_22_03_53）
    pub name: String,
    /// 設備の名前
    pub eq: String,
}

impl Lot {
    pub fn from_path(path: &str, eq: &str) -> Lot {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        Lot { path: path.to_string(), name, eq: eq.to_string() }
    }
    /// 日（2026/10/25）
    pub fn date(&self) -> String {
        self.name.get(..10).unwrap_or(&self.name).replace('_', "/")
    }
    /// 時刻（22:03:53）
    pub fn time(&self) -> String {
        self.name.get(11..).unwrap_or("").replace('_', ":")
    }
}

/// 画像 1 枚（画像のまとまり g・塊〈CAB・フォルダ〉・名前・塊の順）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Item {
    pub g: String,
    pub cab: String,
    pub name: String,
    pub rank: usize,
}

impl Item {
    /// 欠陥との対応・フィルタ・仕分けの鍵（cab/name）
    pub fn mkey(&self) -> String {
        format!("{}/{}", self.cab, self.name)
    }
    /// 鍵（cab/name）が key か（字を作らずに比べる）
    pub fn is(&self, key: &str) -> bool {
        key.strip_prefix(self.cab.as_str()).and_then(|r| r.strip_prefix('/')) == Some(self.name.as_str())
    }
    /// 画像を取る問い合わせ（/thumb・/img に添える）
    pub fn query(&self, lot: &str) -> String {
        q(&[("lot", lot), ("g", &self.g), ("cab", &self.cab), ("name", &self.name)])
    }
}

/// 中央の見方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Grid,
    Map,
    Pairs,
    Pitch,
    /// ほかのロットと重ねて比べる（views/compare.rs）
    Compare,
}

/// 画面全体の窓（主の切り替え）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 画像を見る
    Images,
    /// ロット表
    Table,
    /// 転写・ピッチ計算（LotDsp からロットの工程を取り込んで計算する。views/calc）
    Calc,
    /// 品質異常（品質データの一覧。LotScope の「品質異常」。views/lottable/quality.rs）
    Quality,
    /// 作業実績（設備ごとの実績の一覧。同じ部品）
    Work,
}

impl Mode {
    /// 窓いっぱいに自分の中身を出す窓か（左右の欄〈木・ブロック〉を出さない）
    pub fn full(self) -> bool {
        matches!(self, Mode::Calc | Mode::Quality | Mode::Work)
    }
}

/// 読み込みの段階の状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Ph {
    #[default]
    Wait,
    Run,
    Done,
    Error,
}

impl Ph {
    pub fn fin(self) -> bool {
        matches!(self, Ph::Done | Ph::Error)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Phase {
    pub info: Ph,
    pub link: Ph,
    pub map: Ph,
    pub pairs: Ph,
    pub pitch: Ph,
}

/// 読み込みの帯の 1 段（版 4.14 の loadModel と同じ 6 段）。
#[derive(Clone, Debug)]
pub struct Step {
    pub key: &'static str,
    pub label: &'static str,
    pub verb: &'static str,
    pub num: String,
    /// 進み（0〜1。測れないときは None）
    pub frac: Option<f32>,
    pub state: Ph,
}

/// 読み込みの見取り図。
#[derive(Clone, Debug)]
pub struct Load {
    pub steps: Vec<Step>,
    /// 一覧・欠陥データ・画像の枠がそろった（縮小画像は待たなくてよい）
    pub usable: bool,
    pub all: bool,
    /// いま見せる段（steps の番号）
    pub cur: Option<usize>,
    /// 縮小画像の残り秒（測れないとき None）
    pub eta: Option<f32>,
}

/// 状態が変わった知らせ。
#[derive(Clone, Debug, PartialEq)]
pub enum ModelEvent {
    /// ロットを開いた（前のロットの物は消えた）
    LotOpened,
    /// 画像の並びが増えた・変わった（/api/status）
    ItemsChanged,
    /// 画像と欠陥の対応が付いた（imap・sides・kinds・card）。MAP・転写・ピッチはここで読み始める
    LinkReady,
    /// ロット情報（/api/info）が来た
    LotInfo,
    /// 画像を選んだ（cur）
    Selected,
    /// 画像情報（/api/imginfo）が来た
    ImgInfo,
    /// 表示項目（pins）が変わった
    PinsChanged,
    /// フィルタ・仕分けの絞りが変わった
    ShownChanged,
    /// 転写・ピッチの候補で、重複検出を 1 件と数えるかが変わった
    OnceChanged,
    /// 見方・窓が変わった
    ViewChanged,
    /// 読み込みの段階が進んだ
    Progress,
    /// 下の状態の字が変わった
    Status,
}

/// 重複検出（1 つの欠陥が続けて何枚にも写った物）のまとめ方。画像は鍵（cab/name）で持つ。
#[derive(Default)]
pub struct Once {
    /// 一覧でまとめて表示するか（見せ方だけ。この PC の覚え once）
    pub on: bool,
    /// 転写・ピッチの候補で 1 件と数えるか（この PC の覚え onceCand）
    pub one: bool,
    /// 組（代表が先頭・続きは画像の順）・欠陥の番号でも
    groups: Vec<Vec<String>>,
    dets: HashMap<i64, i64>,
    of: HashMap<String, usize>,
    /// 続きの画像も出している組
    open: HashSet<usize>,
    /// 一覧から省いた画像・出している 1 枚の番号 → すぐ後ろに並べる続きの画像・続きの画像 → その 1 枚
    hidden: HashSet<String>,
    after: HashMap<usize, Vec<usize>>,
    head: HashMap<usize, usize>,
}

impl Once {
    /// 何枚にも写った欠陥の数・代表のほかの画像の数
    pub fn size(&self) -> (usize, usize) {
        (self.groups.len(), self.groups.iter().map(|g| g.len() - 1).sum())
    }
    /// 1 つの欠陥が写った画像（代表が先頭）
    pub fn group(&self, key: &str) -> Option<&[String]> {
        self.of.get(key).map(|&g| self.groups[g].as_slice())
    }
    /// 代表（欠陥が中央に写った 1 枚）か
    pub fn is_lead(&self, key: &str) -> bool {
        self.group(key).is_some_and(|g| g[0] == key)
    }
    /// 組の中で何枚目か（代表が 1）
    pub fn nth(&self, key: &str) -> usize {
        self.group(key).and_then(|g| g.iter().position(|k| k == key)).map_or(1, |i| i + 1)
    }
    /// 続きの画像を出しているか
    pub fn opened(&self, key: &str) -> bool {
        self.of.get(key).is_some_and(|g| self.open.contains(g))
    }
    /// 前のロットの組を捨てた物（切り替えは残す）
    fn fresh(&self) -> Once {
        Once { on: self.on, one: self.one, ..Default::default() }
    }
    /// 画像の並びを欠陥の件数にする（1 つの欠陥が写った物は、何枚出していても 1 件）
    pub fn count<'a>(&self, items: impl Iterator<Item = &'a Item>) -> usize {
        let mut seen = HashSet::new();
        items.filter(|it| !self.on || self.of.get(&it.mkey()).is_none_or(|g| seen.insert(*g))).count()
    }
    /// 一覧でたたんでいる組の画像か
    pub fn folded(&self, key: &str) -> bool {
        self.on && self.of.contains_key(key) && !self.opened(key)
    }
    /// 一覧で続けて並べている、同じ欠陥の画像か（地の色でつなぐ）
    pub fn mate(&self, key: &str) -> bool {
        self.on && self.opened(key)
    }
    /// 欠陥 i を数える代表の欠陥
    pub fn lead(&self, i: i64) -> i64 {
        if self.one {
            self.dets.get(&i).copied().unwrap_or(i)
        } else {
            i
        }
    }
}

pub struct LotModel {
    pub once: Once,
    pub lot: Option<Lot>,
    /// ロットを開くたびに増える（前のロットの遅れた答えを捨てる）
    pub gen: u64,
    pub group: Option<String>,
    pub groups: Vec<String>,
    /// /api/status の最後の答え
    pub st: Value,
    pub named: bool,
    pub items: Vec<Item>,
    seen: HashSet<String>,
    pub cur: Option<usize>,
    /// 画像（cab/name）→ 欠陥（/api/imgmap の map）
    pub imap: HashMap<String, Value>,
    pub sides: Value,
    pub kinds: Value,
    /// 画像の下に出す欠陥の項目（/api/imgmap の card）
    pub card: Vec<Value>,
    pub link_info: Value,
    /// ロット情報（/api/info）
    pub lot_info: Option<Value>,
    /// 画像情報（/api/imginfo）
    pub img_info: Option<Value>,
    pub img_err: Option<String>,
    /// 表示項目（/api/pins）
    pub pins: Vec<Value>,
    /// 表示項目の初期値（/api/pins/default）
    pub ini: Value,
    /// フィルタの答え: 当てはまる画像（cab/name）・欠陥の番号・重ねた数
    pub fk: Option<HashSet<String>>,
    pub fd: Option<HashSet<i64>>,
    pub fn_count: usize,
    /// 仕分けで絞る画像（cab/name）と名前
    pub ck: Option<HashSet<String>>,
    pub cn: String,
    /// MAP で囲んだ範囲で絞る画像（cab/name）と、帯に出す名前
    pub rk: Option<HashSet<String>>,
    pub rn: String,
    /// 一覧の並び（items の番号。全部の画像）。CAB 順なら None。画像一覧が決める
    pub seq: Option<Arc<Vec<usize>>>,
    pub view: View,
    pub mode: Mode,
    pub phase: Phase,
    pub status: String,
    pub status_err: bool,
    t0: Instant,
    samples: Vec<(Instant, u64)>,
    finished: bool,
    poll: Option<Task<()>>,
    info_task: Option<Task<()>>,
}

impl EventEmitter<ModelEvent> for LotModel {}

/// 画面のどこからでも状態を取る（`model(cx)`）。
#[derive(Clone)]
pub struct ModelHandle(pub Entity<LotModel>);
impl Global for ModelHandle {}

pub fn model(cx: &App) -> Entity<LotModel> {
    cx.global::<ModelHandle>().0.clone()
}

/// 状態を読み込む間隔（/api/status）。
const POLL: Duration = Duration::from_millis(400);

impl LotModel {
    pub fn new() -> LotModel {
        LotModel {
            once: Once { on: true, one: true, ..Default::default() },
            lot: None,
            gen: 0,
            group: None,
            groups: vec![],
            st: Value::Null,
            named: false,
            items: vec![],
            seen: HashSet::new(),
            cur: None,
            imap: HashMap::new(),
            sides: json!({}),
            kinds: json!({}),
            card: vec![],
            link_info: Value::Null,
            lot_info: None,
            img_info: None,
            img_err: None,
            pins: vec![],
            ini: json!({}),
            fk: None,
            fd: None,
            fn_count: 0,
            ck: None,
            cn: String::new(),
            rk: None,
            rn: String::new(),
            seq: None,
            view: View::Grid,
            mode: Mode::Images,
            phase: Phase::default(),
            status: "準備完了".into(),
            status_err: false,
            t0: Instant::now(),
            samples: vec![],
            finished: false,
            poll: None,
            info_task: None,
        }
    }

    // ------------------------------------------------------------ 状態の字
    pub fn set_status(&mut self, msg: impl Into<String>, err: bool, cx: &mut Context<Self>) {
        self.status = msg.into();
        self.status_err = err;
        cx.emit(ModelEvent::Status);
        cx.notify();
    }

    // ------------------------------------------------------------ 絞り（フィルタ・仕分け）
    /// 一覧に出す画像か（フィルタと仕分けの両方を満たす）。
    pub fn shown(&self, it: &Item) -> bool {
        if !self.narrowed() && self.once.hidden.is_empty() {
            return true; // 3 万枚で鍵の字を作らない（描くたびに数える）
        }
        let k = it.mkey();
        self.passes(&k) && !self.once.hidden.contains(&k)
    }
    /// 絞りに当てはまる画像か
    fn passes(&self, key: &str) -> bool {
        [&self.fk, &self.ck, &self.rk].into_iter().flatten().all(|s| s.contains(key))
    }

    // ------------------------------------------------------------ 重複検出を 1 件に
    /// 一覧での出し方を決め直す: たたんだ組は、絞りに当てはまる中の先頭（代表に近い 1 枚）だけを残し、出している組は、その 1 枚の
    /// すぐ後ろへ続きを集める（どの並びでも、CAB をまたいでも）。
    fn fold(&mut self) {
        (self.once.hidden, self.once.after, self.once.head) = Default::default();
        if self.once.groups.is_empty() {
            return;
        }
        let at: HashMap<String, usize> =
            self.items.iter().enumerate().map(|(i, it)| (it.mkey(), i)).filter(|(k, _)| self.once.of.contains_key(k)).collect();
        for g in &mut self.once.groups {
            g[1..].sort_by_key(|k| at.get(k).copied().unwrap_or(usize::MAX));
        }
        if !self.once.on {
            return;
        }
        let groups = std::mem::take(&mut self.once.groups);
        for (n, g) in groups.iter().enumerate() {
            let mut g_shown = g.iter().filter(|k| self.passes(k)).filter_map(|k| Some((k, *at.get(k)?)));
            let Some((_, first)) = g_shown.next() else { continue };
            if self.once.open.contains(&n) {
                let rest: Vec<usize> = g_shown.map(|x| x.1).collect();
                self.once.head.extend(rest.iter().map(|&i| (i, first)));
                self.once.after.insert(first, rest);
            } else {
                let rest: Vec<String> = g_shown.map(|x| x.0.clone()).collect();
                self.once.hidden.extend(rest);
            }
        }
        self.once.groups = groups;
    }
    /// 画像 i のすぐ後ろに並べている続きの、最後の 1 枚（続きが無ければ i）。
    pub fn tail(&self, i: usize) -> usize {
        self.once.after.get(&i).and_then(|v| v.last()).copied().unwrap_or(i)
    }
    /// 画像 i を一覧のどこに置くか（続けて並べている続きの画像なら、先頭の 1 枚の所）。
    pub fn place(&self, i: usize) -> usize {
        self.once.head.get(&i).copied().unwrap_or(i)
    }
    /// 一覧に出していない画像なら、代わりに出している画像の番号。
    fn stand_in(&self, i: usize) -> usize {
        let key = self.items[i].mkey();
        if !self.once.hidden.contains(&key) {
            return i;
        }
        let first = self.once.group(&key).and_then(|g| g.iter().find(|k| self.passes(k)));
        first.and_then(|k| self.items.iter().position(|it| it.is(k))).unwrap_or(i)
    }
    /// 一覧でまとめて表示するかを切り替える（見せ方だけ。この PC に覚える）。
    pub fn set_once(&mut self, on: bool, cx: &mut Context<Self>) {
        self.once.on = on;
        crate::prefs::set_pref(cx, "once", if on { "1" } else { "0" });
        self.once.open.clear();
        self.apply_shown(cx);
    }
    /// 転写・ピッチの候補で 1 件と数えるかを切り替える（この PC に覚える）。
    pub fn set_one(&mut self, one: bool, cx: &mut Context<Self>) {
        self.once.one = one;
        crate::prefs::set_pref(cx, "onceCand", if one { "1" } else { "0" });
        cx.emit(ModelEvent::OnceChanged);
        cx.notify();
    }
    /// Space で続きを出す・たたむ画像（一覧・転写候補で、選んでいる画像が何枚にも写った欠陥のとき）。
    pub fn once_key(&self) -> Option<String> {
        let on = match self.view {
            View::Grid => self.once.on,
            View::Pairs => self.once.one,
            _ => false,
        };
        let here = on && self.mode == Mode::Images;
        self.current().filter(|_| here).map(Item::mkey).filter(|k| self.once.of.contains_key(k))
    }
    /// 画像 key の組の続きを出す・たたむ（一覧でも転写候補でも）。
    pub fn unfold(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(&g) = self.once.of.get(key) {
            if !self.once.open.remove(&g) {
                self.once.open.insert(g);
            }
            // 一覧では、ほかの欠陥を選んでいたらこの欠陥を選ぶ（選んでいる所へ送るので、押した所から離れないように）
            if self.view == View::Grid && !self.current().is_some_and(|it| self.once.of.get(&it.mkey()) == Some(&g)) {
                self.select_key(key, cx);
            }
            self.apply_shown(cx);
        }
    }
    /// 画像 key（cab/name）を選ぶ。
    pub fn select_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.items.iter().position(|it| it.is(key)) {
            self.select(i, cx);
        }
    }
    /// 重複検出の組（/api/bursts）。
    fn load_once(&mut self, cx: &mut Context<Self>) {
        let Some(lot) = self.lot.clone() else { return };
        let (gen, g) = (self.gen, self.group.clone().unwrap_or_else(|| "img".into()));
        let t = api(cx).get(cx, "/api/bursts", q(&[("lot", &lot.path), ("g", &g)]));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let Ok(d) = r else { return };
                if me.gen != gen || me.group.as_deref().unwrap_or("img") != g {
                    return;
                }
                let key_of: HashMap<i64, &String> = me.imap.iter().filter_map(|(k, v)| Some((v["d"].as_i64()?, k))).collect();
                let mut once = me.once.fresh();
                for v in d["groups"].as_array().into_iter().flatten() {
                    let ids: Vec<i64> = v.as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
                    let keys: Vec<String> = ids.iter().filter_map(|i| key_of.get(i).map(|k| k.to_string())).collect();
                    if keys.len() < 2 || keys.len() != ids.len() {
                        continue;
                    }
                    once.dets.extend(ids.iter().map(|i| (*i, ids[0])));
                    once.of.extend(keys.iter().map(|k| (k.clone(), once.groups.len())));
                    once.groups.push(keys);
                }
                let changed = once.groups != me.once.groups;
                if changed {
                    me.once = once;
                    me.apply_shown(cx);
                }
            });
        })
        .detach();
    }
    /// 画像の下に出す欠陥の項目の数。対応付けの前は、出す予定の数（表示項目のうち、置き場がカードの物）を先に答える
    /// （対応付けが済んでもカードの高さが変わらないように）。欠陥データの無いロットは 0。
    pub fn card_lines(&self) -> usize {
        match self.phase.link {
            Ph::Done if self.imap.is_empty() => 0,
            Ph::Done => self.card.len(),
            _ => self.pins.iter().filter(|p| p["place"] == "card").count(),
        }
    }
    pub fn narrowed(&self) -> bool {
        self.fk.is_some() || self.ck.is_some() || self.rk.is_some()
    }
    pub fn shown_count(&self) -> usize {
        self.items.iter().filter(|it| self.shown(it)).count()
    }
    /// 当てはまる数・ロットの全部の数・単位（重複を 1 件にまとめていれば欠陥の「件」。続きの画像を出していても増えない）
    pub fn found(&self) -> (usize, usize, &'static str) {
        let all = self.once.count(self.items.iter());
        let hit = self.once.count(self.items.iter().filter(|it| self.shown(it)));
        (hit, all, if all < self.items.len() { "件" } else { "枚" })
    }
    /// 一覧に出している画像の番号（一覧の並びの順）。
    pub fn listed(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        // 並びを決めた後に画像が増えた（読み込み中）なら、並び直すまでは元の順
        let seq = self.seq.as_deref().filter(|s| s.len() == self.items.len());
        (0..self.items.len())
            .map(move |k| seq.map_or(k, |s| s[k]))
            .filter(|&i| self.shown(&self.items[i]) && !self.once.head.contains_key(&i))
            .flat_map(|i| std::iter::once(i).chain(self.once.after.get(&i).into_iter().flatten().copied()))
    }
    /// フィルタの答えを当てる（keys: 画像 cab/name・detects: 欠陥の番号・n: 重ねた数）。None で外す。
    pub fn set_filter(&mut self, r: Option<(Vec<String>, Vec<i64>, usize)>, gen: u64, cx: &mut Context<Self>) {
        if gen != self.gen {
            return;
        }
        match r {
            Some((keys, dets, n)) => {
                self.fk = Some(keys.into_iter().collect());
                self.fd = Some(dets.into_iter().collect());
                self.fn_count = n;
            }
            None => {
                self.fk = None;
                self.fd = None;
                self.fn_count = 0;
            }
        }
        self.apply_shown(cx);
    }
    /// 仕分けで絞る（keys: 画像 cab/name・name: 帯に出す名前）。None で外す。
    pub fn set_class(&mut self, r: Option<(Vec<String>, String)>, gen: u64, cx: &mut Context<Self>) {
        if gen != self.gen {
            return;
        }
        match r {
            Some((keys, name)) => {
                self.ck = Some(keys.into_iter().collect());
                self.cn = name;
            }
            None => {
                self.ck = None;
                self.cn.clear();
            }
        }
        self.apply_shown(cx);
    }
    /// MAP で囲んだ範囲で絞る（keys: 範囲の欠陥の画像・name: 帯に出す名前）。None で外す。
    pub fn set_region(&mut self, r: Option<(HashSet<String>, String)>, cx: &mut Context<Self>) {
        (self.rk, self.rn) = r.map(|(k, n)| (Some(k), n)).unwrap_or_default();
        self.apply_shown(cx);
    }
    fn apply_shown(&mut self, cx: &mut Context<Self>) {
        self.fold();
        // 選んでいる画像が外れたら、当てはまる最初の画像へ（1 件にまとめて省いた画像なら、出している 1 枚へ）
        if let Some(c) = self.cur.filter(|&c| c < self.items.len()) {
            let to = self.stand_in(c);
            if to != c {
                self.select(to, cx);
            } else if !self.shown(&self.items[c]) {
                let first = self.listed().next();
                match first {
                    Some(i) => self.select(i, cx),
                    None => self.cur = None,
                }
            }
        }
        self.finished = false;
        self.finish_if_done(cx);
        cx.emit(ModelEvent::ShownChanged);
        cx.notify();
    }

    // ------------------------------------------------------------ 見方・窓
    pub fn set_view(&mut self, v: View, cx: &mut Context<Self>) {
        if self.view != v {
            self.view = v;
            cx.emit(ModelEvent::ViewChanged);
            cx.notify();
        }
    }
    pub fn set_mode(&mut self, m: Mode, cx: &mut Context<Self>) {
        if self.mode != m {
            self.mode = m;
            cx.emit(ModelEvent::ViewChanged);
            cx.notify();
        }
    }

    // ------------------------------------------------------------ 面と分類
    pub fn side_name(&self, v: &Value) -> String {
        let k = key_of(v);
        self.sides[&k]["name"].as_str().map(str::to_string).unwrap_or_else(|| if v.is_null() { String::new() } else { format!("G{k}") })
    }
    pub fn side_color(&self, v: &Value) -> String {
        self.sides[key_of(v)]["color"].as_str().unwrap_or("#1e5aa8").to_string()
    }
    /// 分類（name・mark・color）
    pub fn kind_of(&self, v: &Value) -> Value {
        let k = key_of(v);
        let d = &self.kinds[&k];
        if d.is_object() {
            d.clone()
        } else {
            json!({"name": format!("分類{k}"), "mark": "●", "color": "#333"})
        }
    }

    // ------------------------------------------------------------ 表示項目
    /// ロット情報の中の、置き場 place の項目（summary・lot・image・list）。
    pub fn lot_pins(&self, place: &str) -> Vec<Value> {
        self.lot_info
            .as_ref()
            .and_then(|d| d["pinned"].as_array())
            .map(|a| a.iter().filter(|p| p["place"] == place).cloned().collect())
            .unwrap_or_default()
    }
    /// 表示項目を読み直す（/api/pins）。置き場が変わったら、ロット情報・画像情報も読み直す。
    pub fn reload_pins(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/pins", String::new());
        cx.spawn(async move |this, cx| {
            if let Ok(v) = t.await {
                let _ = this.update(cx, |me, cx| {
                    me.pins = v.as_array().cloned().unwrap_or_default();
                    cx.emit(ModelEvent::PinsChanged);
                    let gen = me.gen;
                    if me.lot.is_some() {
                        me.load_lot_info(gen, cx);
                        if let Some(c) = me.cur {
                            me.load_img_info(c, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
    /// 表示項目の初期値（/api/pins/default）を読み、続けて表示項目を読む。
    pub fn load_pins_first(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/pins/default", String::new());
        cx.spawn(async move |this, cx| {
            let ini = t.await.unwrap_or_default();
            let _ = this.update(cx, |me, cx| {
                me.ini = ini;
                me.reload_pins(cx);
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ ロットを開く
    pub fn open_lot(&mut self, lot: Lot, cx: &mut Context<Self>) {
        self.poll = None;
        self.gen += 1;
        let gen = self.gen;
        set_pref(cx, "lastLot", &lot.path);
        self.lot = Some(lot.clone());
        self.group = None;
        self.once = self.once.fresh();
        self.groups.clear();
        self.st = Value::Null;
        self.named = false;
        self.items.clear();
        self.seen.clear();
        self.cur = None;
        self.imap.clear();
        self.sides = json!({});
        self.kinds = json!({});
        self.card.clear();
        self.link_info = Value::Null;
        self.lot_info = None;
        self.img_info = None;
        self.img_err = None;
        // 前のロットのフィルタ・仕分けの答えは使わない（対応付けが済んだら、それぞれの係が当て直す）
        self.fk = None;
        self.fd = None;
        self.fn_count = 0;
        self.ck = None;
        self.cn.clear();
        self.rk = None;
        self.rn.clear();
        self.seq = None;
        self.phase = Phase { info: Ph::Run, ..Phase::default() };
        self.t0 = Instant::now();
        self.samples.clear();
        self.finished = false;
        cx.emit(ModelEvent::LotOpened);
        self.set_status("ロットを開いています...", false, cx);
        let t = api(cx).send(cx, "POST", "/api/open", json!({"lot": lot.path}));
        self.poll = Some(cx.spawn(async move |this, cx| {
            if let Err(e) = t.await {
                let _ = this.update(cx, |me, cx| me.set_status(e, true, cx));
                return;
            }
            let _ = this.update(cx, |me, cx| me.load_lot_info(gen, cx));
            loop {
                let Ok(Some((path, brief))) = this
                    .update(cx, |me, _| (me.gen == gen).then(|| (me.lot.as_ref().map(|l| l.path.clone()).unwrap_or_default(), me.named)))
                else {
                    return;
                };
                let mut qs = vec![("lot", path.as_str())];
                if brief {
                    qs.push(("brief", "1"));
                }
                let r = cx.update(|cx| api(cx).get(cx, "/api/status", q(&qs))).await;
                let done = this
                    .update(cx, |me, cx| match r {
                        Ok(st) if me.gen == gen => me.on_status(st, cx),
                        Ok(_) => true,
                        Err(e) => {
                            me.set_status(e, true, cx);
                            true
                        }
                    })
                    .unwrap_or(true);
                if done {
                    return;
                }
                cx.background_executor().timer(POLL).await;
            }
        }));
        cx.notify();
    }

    /// ロットを開いてからの時間。
    pub fn opened_for(&self) -> Duration {
        self.t0.elapsed()
    }

    /// /api/status の答え。読み終えたら true。
    fn on_status(&mut self, st: Value, cx: &mut Context<Self>) -> bool {
        let empty = vec![];
        let cabs = st["cabs"].as_array().unwrap_or(&empty);
        let mut groups: Vec<String> = vec![];
        for c in cabs {
            if let Some(g) = c["group"].as_str() {
                if !groups.iter().any(|x| x == g) {
                    groups.push(g.to_string());
                }
            }
        }
        if self.group.is_none() {
            // 画像のフォルダが無い（欠陥データだけ）ときは img
            self.group = Some(groups.first().cloned().unwrap_or_else(|| "img".into()));
        }
        self.groups = groups;
        let group = self.group.clone().unwrap_or_default();
        let mut changed = false;
        for (rank, c) in cabs.iter().enumerate() {
            if c["group"].as_str() != Some(group.as_str()) || c["state"] != "done" {
                continue;
            }
            let Some(images) = c["images"].as_array() else { continue };
            let cab = c["cab"].as_str().unwrap_or("").to_string();
            let sk = format!("{group}/{cab}");
            if !self.seen.insert(sk) {
                continue;
            }
            let its: Vec<Item> = images
                .iter()
                .filter_map(|n| n.as_str())
                .map(|name| Item { g: group.clone(), cab: cab.clone(), name: name.to_string(), rank })
                .collect();
            // 後ろの塊（rank が大きい）の前へ差し込む（塊の順を保つ）
            let at = self.items.partition_point(|x| x.rank <= rank);
            if let Some(c) = self.cur.as_mut() {
                if *c >= at {
                    *c += its.len();
                }
            }
            self.items.splice(at..at, its);
            changed = true;
        }
        if changed {
            self.fold(); // 画像の番号がずれたので、続けて並べる組を取り直す
        }
        if st["named"] == true {
            self.named = true;
        }
        let finished = st["finished"] == true;
        self.samples.push((Instant::now(), st["thumbs"].as_u64().unwrap_or(0)));
        self.st = st;
        if changed {
            if self.cur.is_none() {
                if let Some(i) = self.items.iter().position(|it| self.shown(it)) {
                    self.select(i, cx);
                }
            }
            cx.emit(ModelEvent::ItemsChanged);
        }
        if self.named && self.phase.link == Ph::Wait {
            let gen = self.gen;
            self.load_imgmap(gen, cx);
        }
        cx.emit(ModelEvent::Progress);
        self.finish_if_done(cx);
        if !self.finished {
            let m = self.load();
            if let Some(c) = m.cur.map(|i| &m.steps[i]) {
                let eta = if c.key == "thumbs" { fmt_sec(m.eta) } else { "計算中".into() };
                let num = if c.num.is_empty() { String::new() } else { format!(" {}", c.num) };
                self.status = format!("{}{}{num} ・ あと {eta}", c.label, c.verb);
                self.status_err = false;
                cx.emit(ModelEvent::Status);
            }
        }
        cx.notify();
        finished
    }

    /// 画像のまとまり（img・fm_img など）を替える。
    pub fn set_group(&mut self, g: &str, cx: &mut Context<Self>) {
        if self.group.as_deref() == Some(g) {
            return;
        }
        self.group = Some(g.to_string());
        self.once = self.once.fresh();
        self.items.clear();
        self.seen.clear();
        self.cur = None;
        self.imap.clear();
        self.named = false;
        self.phase.link = Ph::Wait;
        let st = self.st.clone();
        if !st.is_null() {
            self.on_status(st, cx);
        }
        cx.emit(ModelEvent::ItemsChanged);
        cx.notify();
    }

    /// 画像と欠陥の対応（/api/imgmap）。
    pub fn load_imgmap(&mut self, gen: u64, cx: &mut Context<Self>) {
        let (Some(lot), Some(g)) = (self.lot.clone(), self.group.clone()) else { return };
        self.phase.link = Ph::Run;
        cx.emit(ModelEvent::Progress);
        let t = api(cx).get(cx, "/api/imgmap", q(&[("lot", &lot.path), ("g", &g)]));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.gen != gen {
                    return;
                }
                match r {
                    Err(e) => {
                        me.phase.link = Ph::Error;
                        me.set_status(e, true, cx);
                    }
                    Ok(d) => {
                        me.phase.link = Ph::Done;
                        me.imap = d["map"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
                        if d["sides"].is_object() {
                            me.sides = d["sides"].clone();
                        }
                        if d["kinds"].is_object() {
                            me.kinds = d["kinds"].clone();
                        }
                        me.card = d["card"].as_array().cloned().unwrap_or_default();
                        me.link_info = d["info"].clone();
                        if let Some(c) = me.cur {
                            me.load_img_info(c, cx);
                        }
                        if me.imap.is_empty() && !d["info"].is_null() {
                            me.set_status(format!("画像と欠陥データの対応付けができません（{}）", d["info"]), true, cx);
                        }
                        cx.emit(ModelEvent::LinkReady);
                        me.load_once(cx);
                    }
                }
                cx.emit(ModelEvent::Progress);
                me.finish_if_done(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// ロット情報（/api/info）。
    pub fn load_lot_info(&mut self, gen: u64, cx: &mut Context<Self>) {
        let Some(lot) = self.lot.clone() else { return };
        let t = api(cx).get(cx, "/api/info", q(&[("lot", &lot.path)]));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.gen != gen {
                    return;
                }
                match r {
                    Ok(d) => {
                        if me.sides.as_object().is_none_or(|o| o.is_empty()) && d["sides"].is_object() {
                            me.sides = d["sides"].clone();
                        }
                        if me.kinds.as_object().is_none_or(|o| o.is_empty()) && d["kinds"].is_object() {
                            me.kinds = d["kinds"].clone();
                        }
                        me.lot_info = Some(d);
                        me.phase.info = Ph::Done;
                    }
                    Err(e) => {
                        me.lot_info = Some(json!({"error": e}));
                        me.phase.info = Ph::Error;
                    }
                }
                cx.emit(ModelEvent::LotInfo);
                cx.emit(ModelEvent::Progress);
                me.finish_if_done(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ 選ぶ・送る
    pub fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.items.len() {
            return;
        }
        self.cur = Some(i);
        cx.emit(ModelEvent::Selected);
        cx.notify();
        self.load_img_info(i, cx);
    }
    /// 選びを解く（画像を 1 枚も選んでいない状態へ。画像一覧の選びの帯の「選びを解く」）。
    pub fn deselect(&mut self, cx: &mut Context<Self>) {
        if self.cur.take().is_some() {
            cx.emit(ModelEvent::Selected);
            cx.notify();
        }
    }
    /// ← → の送り（絞っているときは当てはまる画像だけを順に）。
    pub fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        // 並びの端より先へは行かない（端の画像で止まる）。隠れた画像を選んでいるときは、並びの初めから
        let to = match self.cur.map(|c| self.stand_in(c)).and_then(|c| self.listed().position(|i| i == c)) {
            None => self.listed().next(),
            Some(k) => self.listed().nth(k.saturating_add_signed(d).min(self.listed().count() - 1)),
        };
        if let Some(i) = to {
            self.select(i, cx);
        }
    }
    pub fn current(&self) -> Option<&Item> {
        self.cur.and_then(|c| self.items.get(c))
    }
    /// 選んでいる画像の見出し（0000/0.bmp  (1/24)・絞り込み中は当てはまる中の番号）。
    pub fn cur_title(&self) -> String {
        let Some(c) = self.cur else { return String::new() };
        let it = &self.items[c];
        let k = self.listed().position(|i| i == self.stand_in(c)).unwrap_or(c) + 1;
        let tail = if self.narrowed() { "・絞り込み中" } else { "" };
        format!("{}/{}  ({k}/{}{tail})", it.cab, it.name, self.shown_count())
    }

    /// 画像情報（/api/imginfo）。続けて選ぶ間は読まない（60ms 待ってから）。
    fn load_img_info(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(lot), Some(it)) = (self.lot.clone(), self.items.get(i).cloned()) else { return };
        let gen = self.gen;
        self.info_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(60)).await;
            let t = cx.update(|cx| api(cx).get(cx, "/api/imginfo", it.query(&lot.path)));
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.gen != gen || me.current() != Some(&it) {
                    return;
                }
                match r {
                    Ok(d) => {
                        me.img_info = Some(d);
                        me.img_err = None;
                    }
                    Err(e) => me.img_err = Some(e),
                }
                cx.emit(ModelEvent::ImgInfo);
                cx.notify();
            });
        }));
    }

    // ------------------------------------------------------------ 読み込みの段階
    /// MAP・転写・ピッチの係が、計算が済んだら知らせる。
    pub fn set_phase(&mut self, which: &str, ph: Ph, gen: u64, cx: &mut Context<Self>) {
        if gen != self.gen {
            return;
        }
        match which {
            "map" => self.phase.map = ph,
            "pairs" => self.phase.pairs = ph,
            "pitch" => self.phase.pitch = ph,
            _ => return,
        }
        cx.emit(ModelEvent::Progress);
        self.finish_if_done(cx);
        cx.notify();
    }

    /// 読み込みの見取り図（版 4.14 の loadModel と同じ段・同じ言葉）。
    pub fn load(&self) -> Load {
        let st = &self.st;
        let n = |k: &str| st[k].as_u64().unwrap_or(0);
        let (total, done, thumbs, thumbs_total) = (n("total"), n("done"), n("thumbs"), n("thumbs_total"));
        let finished = st["finished"] == true;
        let now = Instant::now();
        let last = self.samples.last();
        let old = self.samples.iter().find(|x| now.duration_since(x.0) <= Duration::from_secs(3)).or(self.samples.first());
        let rate = match (last, old) {
            (Some(l), Some(o)) if l.0 > o.0 => (l.1 as f32 - o.1 as f32) / l.0.duration_since(o.0).as_secs_f32(),
            _ => 0.0,
        };
        let eta = if finished {
            Some(0.0)
        } else if rate > 0.0 {
            Some((thumbs_total.saturating_sub(thumbs)) as f32 / rate)
        } else {
            None
        };
        let ph = self.phase;
        let an = [ph.map, ph.pairs, ph.pitch].iter().filter(|p| **p == Ph::Done).count();
        let items = self.items.len() as u64;
        let total_items = self.group_total();
        let steps = vec![
            Step {
                key: "names",
                label: "画像の一覧",
                verb: "を読んでいます",
                num: format!("CAB {} / {}", fmt_n(done), fmt_n(total)),
                frac: Some(if total > 0 { done as f32 / total as f32 } else { 0.0 }),
                state: if self.named || (total > 0 && done >= total) { Ph::Done } else { Ph::Run },
            },
            Step {
                key: "info",
                label: "欠陥データ",
                verb: "を読んでいます",
                num: String::new(),
                frac: None,
                state: if ph.info.fin() { ph.info } else { Ph::Run },
            },
            Step {
                key: "cards",
                label: "画像の枠",
                verb: "を並べています",
                num: format!("{} / {}", fmt_n(items), fmt_n(total_items)),
                frac: Some(if total_items > 0 { items as f32 / total_items as f32 } else { 0.0 }),
                state: if self.named { Ph::Done } else { Ph::Wait },
            },
            Step {
                key: "link", label: "画像と欠陥の対応", verb: "を付けています", num: String::new(), frac: None, state: ph.link
            },
            Step {
                key: "analysis",
                label: "MAP・転写・ピッチ",
                verb: "を計算しています",
                num: format!("{an} / 3"),
                frac: Some(an as f32 / 3.0),
                state: if an == 3 {
                    Ph::Done
                } else if ph.link == Ph::Done {
                    Ph::Run
                } else {
                    Ph::Wait
                },
            },
            Step {
                key: "thumbs",
                label: "縮小画像",
                verb: "を作っています",
                num: format!("{} / {}", fmt_n(thumbs), fmt_n(thumbs_total)),
                frac: Some(if thumbs_total > 0 { thumbs as f32 / thumbs_total as f32 } else { 1.0 }),
                state: if finished {
                    Ph::Done
                } else if self.named {
                    Ph::Run
                } else {
                    Ph::Wait
                },
            },
        ];
        let usable = steps.iter().filter(|s| matches!(s.key, "names" | "info" | "cards")).all(|s| s.state.fin());
        let all = steps.iter().all(|s| s.state.fin());
        let runs: Vec<usize> = (0..steps.len()).filter(|&i| steps[i].state == Ph::Run).collect();
        let cur = if usable { runs.iter().copied().find(|&i| steps[i].key == "thumbs") } else { None }.or(runs.first().copied());
        Load { steps, usable, all, cur, eta }
    }

    /// 今のまとまりの画像の数（読み終わっていない塊も数える）。
    pub fn group_total(&self) -> u64 {
        let g = self.group.clone().unwrap_or_default();
        self.st["cabs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|c| c["group"].as_str() == Some(g.as_str()))
                    .map(|c| c["images"].as_array().map(|x| x.len() as u64).unwrap_or_else(|| c["n"].as_u64().unwrap_or(0)))
                    .sum()
            })
            .unwrap_or(0)
    }

    /// 全部済んだら下の状態に結果を出す（版 4.14 の finishIfDone）。
    fn finish_if_done(&mut self, cx: &mut Context<Self>) {
        if self.finished || self.lot.is_none() || self.st["finished"] != true || self.phase.link != Ph::Done || !self.load().all {
            return;
        }
        self.finished = true;
        let empty = vec![];
        let cabs = self.st["cabs"].as_array().unwrap_or(&empty);
        let ng = cabs.iter().filter(|c| c["state"] == "error").count();
        let kd = &self.st["kinds"];
        let kl: Vec<String> = [
            kd["cab"].as_u64().filter(|n| *n > 0).map(|n| format!("CAB {n}")),
            kd["dir"].as_u64().filter(|n| *n > 0).map(|n| format!("フォルダ {n}")),
            kd["loose"].as_u64().filter(|n| *n > 0).map(|_| "直下".to_string()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let shown = if self.narrowed() {
            let why: Vec<String> = [
                self.fk.as_ref().map(|_| format!("絞り込み {} つ", self.fn_count)),
                self.ck.as_ref().map(|_| format!("仕分け {}", self.cn)),
                self.rk.as_ref().map(|_| format!("MAP の範囲 {}", self.rn)),
            ]
            .into_iter()
            .flatten()
            .collect();
            let (hit, all, unit) = self.found();
            format!("{hit} / {all} {unit}を表示（{}）", why.join("・"))
        } else {
            let (n, all) = (self.items.len(), self.found().1);
            if all < n {
                format!("一覧 {all} 件（{n} 枚のうち重複 {} 枚をまとめ）", n - all)
            } else {
                format!("{n} 枚")
            }
        };
        let kl = if kl.is_empty() { "画像なし".to_string() } else { kl.join("・") };
        let fail = if ng > 0 { format!(" / 失敗 {ng}") } else { String::new() };
        self.status = format!("{shown} / {kl}{fail} / {:.1}秒", self.t0.elapsed().as_secs_f32());
        self.status_err = ng > 0;
        cx.emit(ModelEvent::Status);
    }
}

impl Default for LotModel {
    fn default() -> Self {
        Self::new()
    }
}

/// 面・分類の番号（数でも文字でも）を JSON の鍵の文字にする。
pub fn key_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// 数を 3 桁ごとに区切る（12,345）。
pub fn fmt_n(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 残り時間の言葉（版 4.14 の fmtSec と同じ）。
pub fn fmt_sec(s: Option<f32>) -> String {
    match s {
        None => "計算中".into(),
        Some(s) if s < 1.0 => "1 秒未満".into(),
        Some(s) if s < 60.0 => format!("約 {} 秒", s.ceil() as u64),
        Some(s) => format!("約 {} 分 {} 秒", (s / 60.0).floor() as u64, (s % 60.0).round() as u64),
    }
}

/// 前に開いたロット（この PC の覚え）。
pub fn last_lot(cx: &App) -> Option<String> {
    pref::<String>(cx, "lastLot")
}

/// 状態を作り、画面のどこからでも取れるようにする。
pub fn install(cx: &mut App) -> Entity<LotModel> {
    let m = cx.new(|cx| {
        let mut m = LotModel::new();
        let on = |k: &str| crate::prefs::pref::<String>(cx, k).is_none_or(|v| v != "0");
        (m.once.on, m.once.one) = (on("once"), on("onceCand"));
        m
    });
    cx.set_global(ModelHandle(m.clone()));
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_seconds_read_like_before() {
        assert_eq!(fmt_n(1234567), "1,234,567");
        assert_eq!(fmt_n(12), "12");
        assert_eq!(fmt_sec(None), "計算中");
        assert_eq!(fmt_sec(Some(0.4)), "1 秒未満");
        assert_eq!(fmt_sec(Some(12.2)), "約 13 秒");
        assert_eq!(fmt_sec(Some(125.0)), "約 2 分 5 秒");
    }

    #[test]
    fn lot_names_split_into_date_and_time() {
        let l = Lot::from_path("/x/LS3/2026/2026_10/2026_10_25/2026_10_25_22_03_53", "LS3");
        assert_eq!((l.date(), l.time()), ("2026/10/25".into(), "22:03:53".into()));
    }
}
