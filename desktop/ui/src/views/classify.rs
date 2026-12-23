//! 画像の仕分け（左のブロック「仕分け」。版 4.14 の class-view.js）。
//!
//! グループを作り、見本の画像を 3 枚以上ドラッグ＆ドロップで登録 → 中身（/api/classify）が見本とロットの画像の特徴
//! （画像の明るさ・欠陥の形と大きさ・欠陥データの項目）から振り分けの条件を割り出し、ロットの画像を振り分ける（desktop/src/classify.rs）。
//! 形は 3 回の案出しと別のエージェントの採点で L に決めた（program/tools/proposals/2026-11-02-classify*）:
//!   左の欄の木のすぐ下に、グループの行（カードのドロップ先・記号と色・見本 n/3・当てはまる枚数・条件 1 行）。行を押すと一覧をそのグループに絞り、
//!   絞り込みはフィルタの帯にも札で出す（同じ「絞る」は同じ置き場・同じ形）。一覧の並び（CAB 順／グループ順）は仕分けの欄の中。
//!   色は表裏（赤・青）・分類（赤・青・緑・橙）と重ならない色に記号を添える（色だけで区別しない）。札は 見本＝塗り・当てはまる＝枠。
//! グループは この PC の作業場所の classes.json に残す。見本は特徴の値ごと残すので、ほかのロットにも使える。

use crate::api::{api, q, Outbox, Res};
use crate::model::{model, ModelEvent, Ph};
use crate::prefs::{pref, set_pref};
use crate::theme::{css_color, fs, mono_font, pal, u};
use crate::views::layout::block;
use crate::views::{views, DragImages, Scene, Views};
use crate::widgets::{btn_mini, seg, seg_btn, tip, Squeeze};
use gpui::prelude::*;
use gpui::{
    div, img, px, rgb, AnyElement, App, ClickEvent, Context, Entity, FontWeight, Hsla, Image, ObjectFit, SharedString, Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// 条件を割り出す見本の数（中身の classify::MIN_EXAMPLES と同じ）。
pub const NEED: usize = 3;
/// グループの色と記号（表裏・分類の色と重ならない）。色は中身の答えと同じ「#rrggbb」の字（分類の色と同じ読み方）。
pub const LOOK: [(&str, &str); 6] =
    [("#7b3fb0", "◆"), ("#0f766e", "▼"), ("#9d174d", "⬟"), ("#475569", "✚"), ("#92400e", "⬢"), ("#4338ca", "✱")];
/// グループ順の並びの番号の刻み（group_order の値 = グループの番号 × これ ＋ 一覧の番号。未分類はグループの数）。
pub const GROUP_STRIDE: usize = 1_000_000;

/// 見本 1 枚（どのロット・まとまりの、どの画像か。特徴の値ごと残すので、ほかのロットでも使える）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Example {
    pub lot: String,
    pub g: String,
    pub key: String,
    #[serde(default)]
    pub feat: Value,
}

/// グループ 1 つ（classes.json の形。知らない値も消さずに残す）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub look: Option<usize>,
    #[serde(default)]
    pub examples: Vec<Example>,
    /// 共有のグループ（全員で使う。置き場は /api/classes/share。自分のは classes.json）
    #[serde(skip)]
    pub shared: bool,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Group {
    /// 色と記号
    pub fn look(&self) -> (Hsla, &'static str) {
        let (c, mk) = LOOK[self.look.unwrap_or(0) % LOOK.len()];
        (css_color(c).unwrap_or_else(|| rgb(pal::ACC).into()), mk)
    }
    fn is_example(&self, c: &Ctx, key: &str) -> bool {
        self.examples.iter().any(|e| e.lot == c.lot && e.g == c.g && e.key == key)
    }
}

/// 仕分けに使う、いま開いているロット（対応付けが済んでいれば）。
#[derive(Clone, Debug, PartialEq)]
struct Ctx {
    lot: String,
    g: String,
    gen: u64,
}

fn ctx(cx: &App) -> Option<Ctx> {
    let m = model(cx).read(cx);
    let lot = m.lot.as_ref()?;
    (m.phase.link == Ph::Done).then(|| Ctx { lot: lot.path.clone(), g: m.group.clone().unwrap_or_default(), gen: m.gen })
}

/// 淡い地（グループの色を pane に 9〜10% 重ねた色。CSS の color-mix の代わり）。
fn tint(c: Hsla, a: f32) -> Hsla {
    Hsla { a, ..c }
}

/// 仕分け（左のブロック）
pub struct ClassifyView {
    groups: Vec<Group>,
    /// /api/classify の答え（groups・assign）
    res: Option<Value>,
    /// 一覧を絞っているグループ
    on: Option<String>,
    /// 一覧の並び（true: グループ順）
    by_group: bool,
    /// 割り出しの番号（遅れた答えを捨てる）
    running: u64,
    busy: bool,
    /// 消す前の確かめ中のグループ
    del: Option<String>,
    /// 名前を直しているグループと入力欄
    edit: Option<(String, Entity<InputState>)>,
    err: String,
    /// 共有の置き場に届いているか
    can_share: bool,
    /// 自分のグループを読み終えたか・読む前に残そうとした物
    ready: bool,
    early: Vec<String>,
    /// 共有をやめて自分の物に戻している途中のグループ
    keep: HashMap<String, Group>,
    out: Outbox,
    /// 見本の縮小画像（問い合わせ → 画像。読み中は None）
    thumbs: HashMap<String, Option<Arc<Image>>>,
    _subs: Vec<Subscription>,
}

impl ClassifyView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = model(cx);
        let sub = cx.subscribe(&m, |me, _, e: &ModelEvent, cx| match e {
            // ロットを開いて対応付けが済んだら、振り分け直す（グループはほかのロットでも使える）
            ModelEvent::LinkReady => me.run(cx),
            ModelEvent::LotOpened => {
                me.res = None;
                // ほかの人が直した共有のグループを取り込む
                me.load_shared(cx);
                cx.notify();
            }
            _ => {}
        });
        let mut me = ClassifyView {
            groups: vec![],
            res: None,
            on: None,
            by_group: pref::<String>(cx, "clsSort").as_deref() == Some("group"),
            running: 0,
            busy: false,
            del: None,
            edit: None,
            err: String::new(),
            can_share: false,
            ready: false,
            early: vec![],
            keep: HashMap::new(),
            out: Outbox::default(),
            thumbs: HashMap::new(),
            _subs: vec![sub],
        };
        me.load_mine(cx);
        me
    }

    /// 自分のグループを読む（起動したとき）。読み終えるまで書かない（読む前に作った物だけで上書きして、前の物を消さない）。
    fn load_mine(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/classes", String::new());
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                match r {
                    Ok(v) => {
                        let mut all: Vec<Group> = serde_json::from_value(v["groups"].clone()).unwrap_or_default();
                        // 読む前に作った物は後ろへ
                        all.append(&mut me.groups);
                        me.groups = all;
                        me.ready = true;
                        if me.groups.iter().any(|g| me.early.contains(&g.id)) {
                            me.save(cx);
                        }
                    }
                    Err(e) => me.err = format!("グループを読めません: {e}"),
                }
                me.load_shared(cx);
                me.run(cx);
            });
        })
        .detach();
    }

    /// 共有のグループを読み直す（ロットを開くたび。ほかの人の直しを取り込む）。
    fn load_shared(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).get(cx, "/api/classes/share", String::new());
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                // 自分の直しを送っている間に読んだ物は古いことがある。送り終えてから読み直す
                if !me.out.idle() {
                    return me.load_shared(cx);
                }
                let before = me.groups.clone();
                match r {
                    Ok(v) => {
                        me.can_share = v["groups"].is_array();
                        if me.can_share {
                            me.take_shared(&v["groups"]);
                        }
                        if let Some(e) = v["error"].as_str() {
                            me.err = format!("共有のグループを読めません: {e}");
                        }
                    }
                    Err(e) => me.err = format!("共有のグループを読めません: {e}"),
                }
                if me.groups != before {
                    me.run(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 共有のグループを、読んだ物に入れ替える（自分の物はそのまま・共有は後ろに並べる）。
    fn take_shared(&mut self, v: &Value) {
        let mut all: Vec<Group> = serde_json::from_value(v.clone()).unwrap_or_default();
        all.iter_mut().for_each(|g| g.shared = true);
        self.groups.retain(|g| !g.shared && !all.iter().any(|x| x.id == g.id));
        self.groups.extend(all);
    }

    /// 共有のグループの変えた所を、順に送る（置き場では読み直した物へ当てるので、ほかの人の直しを消さない）。
    fn send_shared(&mut self, changes: Vec<Value>, cx: &mut Context<Self>) {
        for c in changes {
            self.post("/api/classes/share", c, cx);
        }
    }

    fn post(&mut self, path: &'static str, body: Value, cx: &mut Context<Self>) {
        Outbox::post(self, |me| &mut me.out, (path, body), Self::posted, cx);
    }

    /// 1 つ書けた・書けなかった。
    fn posted(&mut self, path: &'static str, r: Res<Value>, cx: &mut Context<Self>) {
        match (path, r) {
            ("/api/classes/share", Ok(v)) => {
                self.err.clear();
                // 後にまだ送る直しがあれば、画面はその分も入った今のまま（最後の答えで合わせる）
                if !self.out.waiting("/api/classes/share") {
                    self.take_shared(&v["groups"]);
                }
                // 自分だけに戻した物: 共有にあった最新の中身（ほかの人が足した見本も）を自分の物にする
                let left = |id: &String| v["groups"].as_array().is_some_and(|a| a.iter().any(|g| g["id"] == json!(id)));
                let (_, back): (Vec<_>, Vec<_>) = self.keep.clone().into_iter().partition(|(id, _)| left(id));
                for (id, mine) in back {
                    self.keep.remove(&id);
                    let was = serde_json::from_value::<Group>(v["was"].clone()).ok().filter(|g| g.id == id);
                    self.groups.retain(|x| x.id != id);
                    self.groups.insert(0, Group { shared: false, ..was.unwrap_or(mine) });
                }
                self.save(cx);
                self.run(cx);
            }
            // 残せなかった直しは、画面からも外す（置き場の物に合わせる）
            ("/api/classes/share", Err(e)) => {
                self.keep.clear();
                self.err = format!("共有のグループを直せません: {e}");
                self.load_shared(cx);
                cx.notify();
            }
            (_, Ok(_)) => cx.notify(),
            (_, Err(e)) => {
                self.err = format!("グループを残せません: {e}");
                cx.notify();
            }
        }
    }

    /// 自分のグループを共有へ（全員の画面に出る）。
    fn share(&mut self, gid: &str, cx: &mut Context<Self>) {
        if let Some(g) = self.groups.iter().find(|g| g.id == gid) {
            self.send_shared(vec![json!({"group": g})], cx);
        }
    }

    /// 共有をやめて、自分だけの物に戻す（ほかの人の画面からは消える）。
    fn unshare(&mut self, gid: &str, cx: &mut Context<Self>) {
        self.del = None;
        let Some(g) = self.groups.iter().find(|g| g.id == gid).cloned() else { return };
        self.keep.insert(gid.to_string(), g);
        self.post("/api/classes/share", json!({"id": gid, "delete": true}), cx);
    }

    /// グループ gid の変えた所を残す: 共有なら変えた所だけを送り、自分のなら一覧ごと書く。
    fn store(&mut self, gid: &str, mut change: Value, cx: &mut Context<Self>) {
        if self.groups.iter().any(|g| g.id == gid && g.shared) {
            change["id"] = json!(gid);
            self.send_shared(vec![change], cx);
        } else {
            self.save(cx);
        }
    }

    // ---------------------------------------------------------------- 残す・当てる
    fn save(&mut self, cx: &mut Context<Self>) {
        let mine: Vec<&Group> = self.groups.iter().filter(|g| !g.shared).collect();
        if !self.ready {
            self.early = mine.iter().map(|g| g.id.clone()).collect();
            return;
        }
        let body = json!({"groups": mine});
        self.post("/api/classes", body, cx);
    }

    /// 条件を割り出し、ロットの画像を振り分ける（グループが変わるたび・ロットを開くたび）。
    pub fn run(&mut self, cx: &mut Context<Self>) {
        self.running += 1;
        let my = self.running;
        let Some(c) = ctx(cx).filter(|_| !self.groups.is_empty()) else {
            self.res = None;
            self.busy = false;
            self.after(cx);
            return;
        };
        self.busy = true;
        cx.notify();
        let body = json!({"lot": c.lot, "g": c.g, "groups": self.groups.iter().map(|g| json!({
            "id": g.id, "examples": g.examples.iter().map(|e| json!({"feat": e.feat})).collect::<Vec<_>>()
        })).collect::<Vec<_>>()});
        let t = api(cx).send(cx, "POST", "/api/classify", body);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if my != me.running || ctx(cx).map(|x| x.gen) != Some(c.gen) {
                    return;
                }
                me.busy = false;
                match r {
                    Ok(v) => {
                        me.res = Some(v);
                        me.err.clear();
                    }
                    Err(e) => {
                        me.res = None;
                        me.err = format!("振り分けられません: {e}");
                    }
                }
                me.after(cx);
            });
        })
        .detach();
    }

    fn after(&mut self, cx: &mut Context<Self>) {
        if self.on.as_ref().is_some_and(|on| !self.groups.iter().any(|g| &g.id == on)) {
            self.on = None;
        }
        self.apply_filter(cx);
        refresh_cards(cx);
        cx.notify();
    }

    /// 絞っているグループの画像（当てはまる・見本）。一覧・送り・MAP の数は model がフィルタと重ねて当てる。
    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let Some(c) = ctx(cx) else { return };
        let m = model(cx);
        let Some(g) = self.on.as_ref().and_then(|on| self.groups.iter().find(|g| &g.id == on)) else {
            if m.read(cx).ck.is_some() {
                m.update(cx, |m, cx| m.set_class(None, c.gen, cx));
            }
            return;
        };
        let mut keys: Vec<String> = self
            .res
            .as_ref()
            .and_then(|r| r["assign"].as_object())
            .map(|a| a.iter().filter(|(_, v)| v["g"].as_str() == Some(&g.id) && v["hit"] == true).map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        for e in &g.examples {
            if e.lot == c.lot && e.g == c.g && !keys.contains(&e.key) {
                keys.push(e.key.clone());
            }
        }
        let name = format!("{} {}", g.look().1, g.name);
        m.update(cx, |m, cx| m.set_class(Some((keys, name)), c.gen, cx));
    }

    fn res_of(&self, g: &Group) -> Option<&Value> {
        self.res.as_ref()?["groups"].as_array()?.iter().find(|r| r["id"].as_str() == Some(&g.id))
    }

    /// 条件の 1 行（見本が足りなければ、あと何枚か）。
    pub fn rule_text(&self, g: &Group) -> String {
        if g.examples.len() < NEED {
            return format!("見本をあと {} 枚（{NEED} 枚で条件を割り出します）", NEED - g.examples.len());
        }
        let Some(r) = self.res_of(g) else {
            return if self.busy { "条件を割り出しています…".into() } else { String::new() };
        };
        match r["rules"].as_array().filter(|a| !a.is_empty()) {
            Some(a) => a.iter().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join(" かつ "),
            None => r["why"].as_str().unwrap_or("").to_string(),
        }
    }

    /// 画像（cab/name）が入るグループの番号（見本が先・当てはまる物。どれでもなければ None）と、見本か。
    fn group_of(&self, c: &Ctx, key: &str) -> Option<(usize, bool)> {
        if let Some(i) = self.groups.iter().position(|g| g.is_example(c, key)) {
            return Some((i, true));
        }
        let a = &self.res.as_ref()?["assign"][key];
        if a["hit"] != true {
            return None;
        }
        self.groups.iter().position(|g| a["g"].as_str() == Some(&g.id)).map(|i| (i, false))
    }

    // ---------------------------------------------------------------- 操作
    /// 見本を足す（1 枚の画像は 1 つのグループの見本だけ: 入れ直したら移す）。keys は cab/name。
    pub fn add_examples(&mut self, gid: String, keys: Vec<String>, cx: &mut Context<Self>) {
        let Some(c) = ctx(cx) else { return };
        let a = api(cx);
        let tasks: Vec<_> = keys
            .iter()
            .filter(|k| !self.groups.iter().any(|g| g.id == gid && g.is_example(&c, k)))
            .map(|k| {
                let (cab, name) = k.split_once('/').unwrap_or((k, ""));
                (k.clone(), a.get(cx, "/api/classify/feat", q(&[("lot", &c.lot), ("g", &c.g), ("cab", cab), ("name", name)])))
            })
            .collect();
        if tasks.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let mut got = vec![];
            for (k, t) in tasks {
                match t.await {
                    Ok(f) => got.push((k, f["feat"].clone())),
                    Err(e) => {
                        let _ = this.update(cx, |me, cx| {
                            me.err = format!("見本にできません: {e}");
                            cx.notify();
                        });
                    }
                }
            }
            let _ = this.update(cx, |me, cx| {
                if got.is_empty() || ctx(cx).map(|x| x.gen) != Some(c.gen) {
                    return;
                }
                // 入れ先からも同じ画像を外してから足す（続けて 2 度落としても 1 枚）。共有のグループは、外す見本・足す見本だけを送る
                let mut shared: Vec<Value> = vec![];
                for o in me.groups.iter_mut() {
                    let is = |e: &Example| e.lot == c.lot && e.g == c.g && got.iter().any(|(k, _)| *k == e.key);
                    let gone: Vec<Example> = o.examples.iter().filter(|e| is(e)).cloned().collect();
                    o.examples.retain(|e| !is(e));
                    if o.shared && o.id != gid && !gone.is_empty() {
                        shared.push(json!({"id": o.id, "remove": gone}));
                    }
                }
                let new: Vec<Example> =
                    got.into_iter().map(|(key, feat)| Example { lot: c.lot.clone(), g: c.g.clone(), key, feat }).collect();
                if let Some(g) = me.groups.iter_mut().find(|g| g.id == gid) {
                    if g.shared {
                        shared.push(json!({"id": gid, "add": new}));
                    }
                    g.examples.extend(new);
                }
                me.save(cx);
                me.send_shared(shared, cx);
                me.run(cx);
            });
        })
        .detach();
    }

    /// グループを作る（色と記号はまだ使っていない物から）。名前を直す欄を開く。
    pub fn new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) -> String {
        let lk = (0..LOOK.len()).find(|i| !self.groups.iter().any(|g| g.look == Some(*i))).unwrap_or(self.groups.len() % LOOK.len());
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let g = Group {
            id: format!("g{}", base36(ms)),
            name: format!("グループ {}", self.groups.len() + 1),
            look: Some(lk),
            examples: vec![],
            shared: false,
            rest: Map::new(),
        };
        let id = g.id.clone();
        self.groups.push(g);
        self.start_edit(id.clone(), window, cx);
        self.save(cx);
        cx.notify();
        id
    }

    fn start_edit(&mut self, gid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.groups.iter().find(|g| g.id == gid).map(|g| g.name.clone()) else { return };
        let st = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let sub = cx.subscribe(&st, |me, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                me.commit_name(cx);
            }
        });
        self._subs.push(sub);
        st.update(cx, |s, cx| s.select_all(window, cx));
        self.edit = Some((gid, st));
        cx.notify();
    }

    fn commit_name(&mut self, cx: &mut Context<Self>) {
        let Some((gid, st)) = self.edit.take() else { return };
        let v = st.read(cx).value().trim().chars().take(24).collect::<String>();
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
            if !v.is_empty() && g.name != v {
                g.name = v.clone();
                self.store(&gid, json!({"name": v}), cx);
            }
        }
        if self.on.is_some() {
            self.apply_filter(cx);
        }
        refresh_cards(cx);
        cx.notify();
    }

    fn click_row(&mut self, gid: &str, cx: &mut Context<Self>) {
        self.del = None;
        self.on = if self.on.as_deref() == Some(gid) { None } else { Some(gid.to_string()) };
        self.apply_filter(cx);
        cx.notify();
    }

    fn delete(&mut self, gid: &str, cx: &mut Context<Self>) {
        if self.del.as_deref() != Some(gid) {
            self.del = Some(gid.to_string());
            cx.notify();
            return;
        }
        let shared = self.groups.iter().any(|g| g.id == gid && g.shared);
        self.groups.retain(|g| g.id != gid);
        if shared {
            self.send_shared(vec![json!({"id": gid, "delete": true})], cx);
        } else {
            self.save(cx);
        }
        self.del = None;
        if self.on.as_deref() == Some(gid) {
            self.on = None;
        }
        self.run(cx);
    }

    fn remove_example(&mut self, gid: &str, i: usize, cx: &mut Context<Self>) {
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
            if i < g.examples.len() {
                let e = g.examples.remove(i);
                self.store(gid, json!({"remove": [e]}), cx);
            }
        }
        self.run(cx);
    }

    fn set_sort(&mut self, by_group: bool, cx: &mut Context<Self>) {
        self.by_group = by_group;
        set_pref(cx, "clsSort", if by_group { "group" } else { "cab" });
        refresh_cards(cx);
        cx.notify();
    }

    /// 仕分けの絞り込みを外す（フィルタの帯の「外す」・札の ×）。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.on = None;
        self.apply_filter(cx);
        cx.notify();
    }

    // ---------------------------------------------------------------- 外への口（カードの札・帯の札・並び）
    fn tag(&self, key: &str, cx: &App) -> Option<AnyElement> {
        let c = ctx(cx)?;
        let (gi, ex) = self.group_of(&c, key)?;
        let g = &self.groups[gi];
        let (col, mk) = g.look();
        let text = if ex { format!("{mk} {} 見本", g.name) } else { format!("{mk} {}", g.name) };
        let why = if ex { format!("{} の見本", g.name) } else { format!("{} に当てはまる（{}）", g.name, self.rule_text(g)) };
        let d = div()
            .id(SharedString::from(format!("ctag-{key}")))
            .flex_none()
            .px(u(6.))
            .rounded(u(4.))
            .border(px(1.5))
            .border_color(col)
            .text_size(u(fs::SM))
            .font_weight(FontWeight::BOLD)
            .line_height(u(18.))
            .whitespace_nowrap()
            .tooltip(tip(why))
            .child(text);
        // 見本＝塗り・当てはまる＝枠（色だけで区別しない: 見本は「見本」と字でも書く）
        Some(if ex { d.bg(col).text_color(rgb(pal::PANE)) } else { d.bg(rgb(pal::PANE)).text_color(col) }.into_any_element())
    }

    fn order(&self, cx: &App) -> Option<HashMap<String, usize>> {
        if !self.by_group || self.groups.is_empty() {
            return None;
        }
        let c = ctx(cx)?;
        let m = model(cx).read(cx);
        Some(
            m.items
                .iter()
                .enumerate()
                .map(|(i, it)| {
                    let k = it.mkey();
                    let g = self.group_of(&c, &k).map(|x| x.0).unwrap_or(self.groups.len());
                    (k, g * GROUP_STRIDE + i + 1)
                })
                .collect(),
        )
    }

    fn chip(&self) -> Option<AnyElement> {
        let g = self.groups.iter().find(|g| Some(&g.id) == self.on.as_ref())?;
        let (col, mk) = g.look();
        Some(
            div()
                .id("cls-chip")
                .flex()
                .squeeze_box()
                .items_center()
                .gap(u(4.))
                .pl(u(6.))
                .pr(u(2.))
                .py(px(1.))
                .rounded(u(14.))
                .border_1()
                .border_color(col)
                .bg(tint(col, 0.09))
                .text_size(u(12.5))
                .whitespace_nowrap()
                .tooltip(tip(format!("仕分けで絞っています（{}）", self.rule_text(g))))
                .child(div().keep().text_color(col).child(mk))
                .child(div().keep().child("仕分け:"))
                .child(div().squeeze_text().font_weight(FontWeight::SEMIBOLD).child(g.name.clone()))
                .child(
                    div()
                        .id("cls-chip-x")
                        .keep()
                        .px(u(5.))
                        .text_color(col)
                        .cursor_pointer()
                        .tooltip(tip("仕分けの絞り込みを外す"))
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                            clear(cx)
                        })
                        .child("×"),
                )
                .into_any_element(),
        )
    }

    // ---------------------------------------------------------------- 描く
    fn thumb(&mut self, e: &Example, cx: &mut Context<Self>) -> Option<Arc<Image>> {
        let (cab, name) = e.key.split_once('/').unwrap_or((&e.key, ""));
        let query = q(&[("lot", &e.lot), ("g", &e.g), ("cab", cab), ("name", name)]);
        if let Some(v) = self.thumbs.get(&query) {
            return v.clone();
        }
        self.thumbs.insert(query.clone(), None);
        let t = api(cx).image(cx, "/thumb", query.clone());
        cx.spawn(async move |this, cx| {
            if let Ok(im) = t.await {
                let _ = this.update(cx, |me, cx| {
                    me.thumbs.insert(query, Some(im));
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }

    fn row(&mut self, gi: usize, c: Option<&Ctx>, dragging: bool, cx: &mut Context<Self>) -> AnyElement {
        let g = self.groups[gi].clone();
        let (col, mk) = g.look();
        let on = self.on.as_ref() == Some(&g.id);
        let hit = self.res_of(&g).and_then(|r| r["hit"].as_u64()).unwrap_or(0);
        let gid = g.id.clone();
        let editing = self.edit.as_ref().filter(|(id, _)| *id == g.id).map(|(_, st)| st.clone());
        let name: AnyElement = match editing {
            Some(st) => Input::new(&st).text_size(u(fs::MD)).flex_1().min_w(u(NAME_MIN)).into_any_element(),
            None => {
                let gid2 = gid.clone();
                div()
                    .id(SharedString::from(format!("cls-nm-{gid}")))
                    .flex_1()
                    .min_w(u(NAME_MIN))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_weight(FontWeight::BOLD)
                    .tooltip(tip("ダブルクリックで名前を直す"))
                    .on_click(cx.listener(move |me, e: &ClickEvent, w, cx| {
                        if e.click_count() >= 2 {
                            cx.stop_propagation();
                            me.start_edit(gid2.clone(), w, cx);
                        }
                    }))
                    .child(g.name.clone())
                    .into_any_element()
            }
        };
        let armed = self.del.as_ref() == Some(&g.id);
        // 共有: 自分のなら「共有する」・共有の物は「共有」の札（消すときに「自分だけに戻す」も選べる）
        let share = |id: &str, t: &'static str, why: String| {
            btn_mini(SharedString::from(format!("{id}-{gid}")), t).text_size(u(fs::XS)).text_color(rgb(pal::ACC)).tooltip(tip(why))
        };
        let gids = gid.clone();
        let share: Option<AnyElement> = if g.shared && armed {
            Some(
                share(
                    "cls-unsh",
                    "自分だけに戻す",
                    "共有をやめて、このグループを自分だけの物にする（ほかの人の画面からは消えます）".into(),
                )
                .on_click(cx.listener(move |me, _, _, cx| {
                    cx.stop_propagation();
                    me.unshare(&gids, cx)
                }))
                .into_any_element(),
            )
        } else if g.shared {
            let by = ["by", "at"].iter().filter_map(|k| g.rest.get(*k)?.as_str()).collect::<Vec<_>>().join(" ");
            let by = if by.is_empty() { String::new() } else { format!("\n最後に直した人: {by}") };
            Some(
                div()
                    .id(SharedString::from(format!("cls-sh-{gid}")))
                    .tooltip(tip(format!("全員で使うグループ。だれでも見本を足し、直せます{by}")))
                    .child(crate::views::filters::scope_badge("share"))
                    .into_any_element(),
            )
        } else if !armed && self.can_share && g.examples.len() >= NEED {
            Some(
                share("cls-share", "共有する", "このグループを全員で使う（ほかの人の仕分けにも出て、だれでも見本を足せます）".into())
                    .on_click(cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.share(&gids, cx)
                    }))
                    .into_any_element(),
            )
        } else {
            None
        };
        let gid3 = gid.clone();
        let del = div().id(SharedString::from(format!("cls-del-{gid}"))).flex_none().cursor_pointer().on_click(cx.listener(
            move |me, _, _, cx| {
                cx.stop_propagation();
                me.delete(&gid3, cx)
            },
        ));
        let del = if armed {
            del.px(u(6.))
                .py(px(1.))
                .rounded(u(4.))
                .bg(rgb(pal::NG))
                .text_color(rgb(pal::PANE))
                .text_size(u(fs::SM))
                .tooltip(tip(if g.shared {
                    "もう一度押すと、共有から消します（全員の画面から消えます）"
                } else {
                    "もう一度押すと消します"
                }))
                .child(if g.shared { "全員から消す？" } else { "消す？" })
        } else {
            del.px(u(4.)).text_color(rgb(pal::SUB)).hover(|s| s.text_color(rgb(pal::NG))).tooltip(tip("グループを消す")).child("×")
        };
        // 見本の小さな画像（8 枚まで。ほかのロットの見本は点線の枠）
        let mut exs: Vec<AnyElement> = vec![];
        for (i, e) in g.examples.iter().take(8).enumerate() {
            let here = c.is_some_and(|c| e.lot == c.lot && e.g == c.g);
            let im = self.thumb(e, cx);
            let title = if here {
                e.key.clone()
            } else {
                format!("{}（ほかのロット: {}）", e.key, e.lot.rsplit(['/', '\\']).next().unwrap_or(""))
            };
            let gid4 = gid.clone();
            let gname = SharedString::from(format!("cls-exi-{gid}-{i}"));
            let mut b = div()
                .id(gname.clone())
                .group(gname.clone())
                .relative()
                .flex_none()
                .w(u(34.))
                .h(u(26.))
                .border(px(1.5))
                .border_color(col)
                .rounded(u(3.))
                .overflow_hidden()
                .bg(rgb(pal::FAINT))
                .tooltip(tip(title));
            if !here {
                b = b.border_dashed();
            }
            exs.push(
                b.children(im.map(|im| img(im).size_full().object_fit(ObjectFit::Cover)))
                    .child(
                        div()
                            .id(SharedString::from(format!("cls-rmex-{gid}-{i}")))
                            .absolute()
                            .top_0()
                            .right_0()
                            .px(px(3.))
                            .bg(gpui::rgba(0x00000099))
                            .text_color(rgb(pal::PANE))
                            .text_size(u(fs::XS))
                            .line_height(u(13.))
                            .cursor_pointer()
                            .opacity(0.)
                            .group_hover(gname, |s| s.opacity(1.))
                            .tooltip(tip("この見本を外す"))
                            .on_click(cx.listener(move |me, _, _, cx| {
                                cx.stop_propagation();
                                me.remove_example(&gid4, i, cx)
                            }))
                            .child("×"),
                    )
                    .into_any_element(),
            );
        }
        if g.examples.len() > 8 {
            exs.push(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!("＋{}", g.examples.len() - 8)).into_any_element());
        }
        let need = g.examples.len() < NEED;
        let rule = self.rule_text(&g);
        let gid5 = gid.clone();
        let gid6 = gid.clone();
        let mut row = div()
            .id(SharedString::from(format!("cls-g-{gid}")))
            .flex()
            .flex_col()
            .gap(px(2.))
            .rounded(u(6.))
            .bg(rgb(pal::PANE))
            .cursor_pointer()
            .tooltip(tip("押すと一覧をこのグループに絞る（もう一度で外す）・カードをここへドラッグで見本に"))
            .on_click(cx.listener(move |me, _, _, cx| me.click_row(&gid5, cx)))
            .on_drop(cx.listener(move |me, d: &DragImages, _, cx| me.add_examples(gid6.clone(), d.keys.clone(), cx)))
            .drag_over::<DragImages>(move |s, _, _, _| s.bg(tint(col, 0.10)).border_color(col).border_dashed());
        row = if on {
            row.border_2().border_color(col).px(px(7.)).py(px(5.)).bg(tint(col, 0.09))
        } else {
            row.border_1()
                .border_color(if dragging { col } else { rgb(pal::LINE).into() })
                .px(u(8.))
                .py(u(6.))
                .hover(|s| s.border_color(col))
        };
        if dragging && !on {
            row = row.border_dashed();
        }
        row.child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(div().flex_none().w(u(18.)).text_center().text_size(u(14.)).text_color(col).child(mk))
                // 名前と数: 狭い欄では数を名前の下の段へ送る（名前は NAME_MIN より縮めない。… だけにしない）
                .child(
                    div().squeeze_row().gap_x(u(8.)).child(name).child(
                        div()
                            .flex_none()
                            .font_family(mono_font())
                            .text_size(u(fs::SM))
                            .text_color(rgb(pal::SUB))
                            .whitespace_nowrap()
                            .child(format!("見本 {}/{NEED} ・ {hit} 枚", g.examples.len())),
                    ),
                )
                .child(del),
        )
        .when(!exs.is_empty() || share.is_some(), |d| {
            // 見本の右の端に、共有のこと（名前の段は、共有していてもいなくても同じ形）
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex().flex_1().min_w_0().flex_wrap().gap(u(4.)).children(exs))
                    .children(share),
            )
        })
        .when(!rule.is_empty(), |d| {
            // 見本が足りない間の言葉はグループの色に寄せる（次にすることが目に入る）
            d.child(div().text_size(u(fs::SM)).line_height(rems_lh()).text_color(if need { col } else { rgb(pal::SUB).into() }).child(rule))
        })
        .into_any_element()
    }
}

/// グループの名前の最小の幅（4〜5 字が読める）。
const NAME_MIN: f32 = 72.0;

/// 説明の行の高さ（12px の字の 1.45 倍）。
fn rems_lh() -> gpui::Pixels {
    u(17.5)
}

fn base36(mut n: u128) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut s = vec![];
    loop {
        s.push(D[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// 札・並びが変わった: 一覧のカードを描き直す。
fn refresh_cards(cx: &mut App) {
    if let Some(v) = cx.try_global::<Views>().cloned() {
        v.grid.update(cx, |_, cx| cx.notify());
        v.filter_bar.update(cx, |_, cx| cx.notify());
    }
}

impl Render for ClassifyView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ctx(cx);
        let dragging = cx.has_active_drag();
        let rows: Vec<AnyElement> = (0..self.groups.len()).map(|i| self.row(i, c.as_ref(), dragging, cx)).collect();
        let empty = self.groups.is_empty();
        let bn: Vec<AnyElement> = if empty { vec![] } else { vec![format!("{} グループ", self.groups.len()).into_any_element()] };
        let sub = |t: &'static str| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).line_height(rems_lh()).child(t);
        let head = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(sub(if empty {
                "似た欠陥の画像をまとめる"
            } else {
                "カードをグループへドラッグ・行を押すと絞る"
            }))
            .when(self.busy, |d| d.child(div().flex_1()).child(sub("割り出し中…")));
        let add = div()
            .id("cls-add")
            .px(u(8.))
            .py(u(4.))
            .rounded(u(6.))
            .border_1()
            .border_dashed()
            .border_color(rgb(pal::ACC))
            .text_color(rgb(pal::ACC))
            .text_size(u(fs::SM))
            .text_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(pal::ACCBG)))
            .tooltip(tip("カードをここへドラッグしても作れます"))
            .on_click(cx.listener(|me, _, w, cx| {
                me.new_group(w, cx);
            }))
            .on_drop(cx.listener(|me, d: &DragImages, w, cx| {
                let id = me.new_group(w, cx);
                me.add_examples(id, d.keys.clone(), cx);
            }))
            .drag_over::<DragImages>(|s, _, _, _| s.bg(rgb(pal::ACCBG)).border_2())
            .when(dragging, |d| d.border_2())
            .child("＋ グループを作る");
        let sort = div().flex().items_center().gap(u(6.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("一覧の並び").child(
            seg()
                .child(
                    seg_btn("cls-sort-cab", "CAB 順", !self.by_group)
                        .border_l_0()
                        .text_size(u(fs::SM))
                        .px(u(8.))
                        .py(px(1.))
                        .on_click(cx.listener(|me, _, _, cx| me.set_sort(false, cx))),
                )
                .child(
                    seg_btn("cls-sort-group", "グループ順", self.by_group)
                        .text_size(u(fs::SM))
                        .px(u(8.))
                        .py(px(1.))
                        .on_click(cx.listener(|me, _, _, cx| me.set_sort(true, cx))),
                ),
        );
        // まだ条件を割り出せていない間は手順、割り出せたらこつ
        let howto = self.groups.iter().all(|g| g.examples.len() < NEED);
        let lines: Vec<String> = if howto {
            vec![
                "「＋ グループを作る」で名前を付ける（カードを「＋」へドラッグしても作れます）".into(),
                format!("似た欠陥の画像のカードを、{NEED} 枚以上グループの行へドラッグ"),
                "見本に共通する特徴から条件を割り出し、当てはまる画像に札が付く。行を押すと一覧をそのグループに絞る".into(),
            ]
        } else {
            vec![
                "見本を足すほど条件が確かになります（違う種類の画像は別のグループへ）".into(),
                "名前はダブルクリックで直す・見本は小さな画像の × で外す".into(),
                "グループはほかのロットでも使えます。「共有する」で全員の仕分けに出ます".into(),
            ]
        };
        let notes = div().flex().flex_col().pl(u(4.)).text_size(u(fs::SM)).text_color(rgb(pal::SUB)).children(
            lines.into_iter().enumerate().map(|(i, t)| {
                let mark = if howto { format!("{}.", i + 1) } else { "・".to_string() };
                div()
                    .flex()
                    .gap(u(4.))
                    .line_height(u(19.))
                    .child(div().flex_none().w(u(14.)).text_right().child(mark))
                    .child(div().flex_1().min_w_0().child(t))
            }),
        );
        let body = div()
            .id("clsPane")
            .flex()
            .flex_col()
            .gap(u(6.))
            .pt(u(6.))
            .px(u(10.))
            .pb(u(10.))
            .flex_1()
            .child(head)
            .when(!rows.is_empty(), |d| d.child(div().flex().flex_col().gap(u(6.)).children(rows)))
            .child(add)
            .when(!self.err.is_empty(), |d| d.child(div().text_size(u(fs::SM)).text_color(rgb(pal::NG)).child(self.err.clone())))
            .child(sort)
            .child(notes);
        block("cls", bn, body, cx)
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
/// - classify: グループを 1 つ作り、見本を 3 枚入れて振り分け、行を押して一覧を絞った状態
/// - classify-group: 同じうえで一覧をグループ順に並べた状態
pub fn scenes() -> Vec<Scene> {
    fn setup(window: &mut Window, cx: &mut App, by_group: bool) {
        let keys: Vec<String> = model(cx).read(cx).items.iter().take(3).map(|it| it.mkey()).collect();
        views(cx).classify.update(cx, |me, cx| {
            me.groups.clear();
            let id = me.new_group(window, cx);
            me.edit = None;
            if let Some(g) = me.groups.iter_mut().find(|g| g.id == id) {
                g.name = "四角い穴".into();
            }
            me.on = Some(id.clone());
            me.add_examples(id, keys, cx);
            if by_group {
                me.set_sort(true, cx);
            }
        });
    }
    vec![
        Scene { name: "classify", run: |w, cx| setup(w, cx, false), settle_ms: 2500 },
        Scene {
            name: "classify-share",
            run: |w, cx| {
                setup(w, cx, false);
                views(cx).classify.update(cx, |me, cx| {
                    let mut g = me.groups[0].clone();
                    (g.id, g.name, g.look, g.shared) = ("gs".into(), "ロール傷".into(), Some(1), true);
                    me.groups.push(g);
                    me.can_share = true;
                    cx.notify();
                });
            },
            settle_ms: 2500,
        },
        Scene { name: "classify-group", run: |w, cx| setup(w, cx, true), settle_ms: 2500 },
    ]
}

/// 画像のカードの左上に出す仕分けの札（そのグループに入っていれば）。key は cab/name。
/// 見本は塗り（字にも「見本」）、当てはまる画像は枠。置き場（カードのどこに重ねるか）は呼ぶ側が決める。
pub fn card_tag(key: &str, cx: &gpui::App) -> Option<gpui::AnyElement> {
    let v = cx.try_global::<Views>()?;
    v.classify.read(cx).tag(key, cx)
}

/// 一覧を「グループ順」に並べるときの順（cab/name → 何番目）。CAB 順なら None。
/// 値は `グループの番号 × GROUP_STRIDE ＋ 一覧の番号 ＋ 1`（未分類はグループの数）。群の見出しは `group_head` で。
pub fn group_order(cx: &gpui::App) -> Option<std::collections::HashMap<String, usize>> {
    let v = cx.try_global::<Views>()?;
    v.classify.read(cx).order(cx)
}

/// グループ順の群の見出し（group_order の値 / GROUP_STRIDE の番号 → 記号・色・名前）。未分類（グループの数）は記号なし・「未分類」。
pub fn group_head(i: usize, cx: &App) -> Option<(SharedString, Hsla, SharedString)> {
    let v = cx.try_global::<Views>()?;
    let me = v.classify.read(cx);
    match me.groups.get(i) {
        Some(g) => {
            let (c, mk) = g.look();
            Some((mk.into(), c, g.name.clone().into()))
        }
        None if i == me.groups.len() => Some(("".into(), rgb(pal::SUB).into(), "未分類".into())),
        None => None,
    }
}

/// フィルタの帯に出す仕分けの札（絞っているときだけ。× で外す）。
pub fn bar_chip(cx: &App) -> Option<AnyElement> {
    let v = cx.try_global::<Views>()?;
    v.classify.read(cx).chip()
}

/// 仕分けの絞り込みを外す。
pub fn clear(cx: &mut App) {
    if let Some(v) = cx.try_global::<Views>().cloned() {
        v.classify.update(cx, |me, cx| me.clear(cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_keep_what_they_do_not_know() {
        let v = json!({"id": "g1", "name": "穴", "look": null, "examples": [{"lot": "L", "g": "img", "key": "0000/0.bmp", "feat": {"a": 1}}], "memo": "x"});
        let g: Group = serde_json::from_value(v).unwrap();
        assert_eq!(g.look().1, LOOK[0].1, "色の番号が無ければ 1 つ目");
        assert_eq!(serde_json::to_value(&g).unwrap()["memo"], "x");
    }

    #[test]
    fn ids_read_like_before() {
        assert_eq!(base36(0), "0");
        assert_eq!(base36(36 * 36 + 35), "10z");
    }

    use dt_core::app::Reply;
    use gpui::HeadlessAppContext;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// 作り物の置き場（自分のグループと共有のグループ）。書くたびに少し待つ（並べて送ると順が入れ替わるように）。
    #[derive(Default)]
    struct Fake {
        mine: Mutex<Value>,
        shared: Mutex<Vec<Value>>,
        /// 自分のグループを読むのにかかる時間（ms）
        slow: u64,
    }
    impl crate::Backend for Fake {
        fn call(&self, method: &str, path: &str, _: &str, body: &[u8]) -> Reply {
            let b: Value = serde_json::from_slice(body).unwrap_or_default();
            let v = match (method, path) {
                ("GET", "/api/classes") => {
                    std::thread::sleep(Duration::from_millis(self.slow));
                    json!({"groups": *self.mine.lock().unwrap()})
                }
                ("POST", "/api/classes") => {
                    std::thread::sleep(Duration::from_millis(5 * b["groups"].as_array().map_or(0, |a| a.len() as u64)));
                    *self.mine.lock().unwrap() = b["groups"].clone();
                    json!({"ok": true})
                }
                ("GET", "/api/classes/share") => json!({"groups": *self.shared.lock().unwrap()}),
                ("POST", "/api/classes/share") => {
                    let mut all = self.shared.lock().unwrap();
                    let was = all.iter().position(|g| g["id"] == b["id"]).map(|i| all.remove(i));
                    json!({"groups": *all, "was": was})
                }
                _ => json!({}),
            };
            Reply::json(&v)
        }
    }

    /// 画面を作り、f を試して、静まるまで待つ。
    fn play(fake: &Arc<Fake>, wait_first: bool, f: impl FnOnce(&mut ClassifyView, &mut Window, &mut Context<ClassifyView>) + 'static) {
        let ts = Arc::new(gpui_wgpu::CosmicTextSystem::new("IPAPGothic"));
        let mut cx = HeadlessAppContext::with_platform(ts, Arc::new(crate::Assets), || Ok(None));
        let b = fake.clone();
        let win = cx
            .open_window(gpui::size(px(1280.), px(720.)), move |w, cx| {
                crate::install(cx, b, None);
                crate::main_view(w, cx)
            })
            .unwrap();
        let settle = |cx: &mut HeadlessAppContext| {
            let end = Instant::now() + Duration::from_millis(600);
            while Instant::now() < end {
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        if wait_first {
            settle(&mut cx);
        }
        cx.update_window(win.into(), |_, w, cx| {
            let v = views(cx).classify;
            v.update(cx, |me, cx| f(me, w, cx))
        })
        .unwrap();
        settle(&mut cx);
    }

    fn ids(v: &Value) -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(|g| g["id"].as_str().map(String::from)).collect()
    }

    #[test]
    fn a_group_made_before_reading_ends_does_not_wipe_the_old_ones() {
        let f = Arc::new(Fake { mine: Mutex::new(json!([{"id": "old", "name": "穴", "examples": []}])), slow: 200, ..Default::default() });
        play(&f, false, |me, w, cx| {
            me.new_group(w, cx);
        });
        let left = ids(&f.mine.lock().unwrap());
        assert!(left.len() == 2 && left[0] == "old", "{left:?}");
    }

    #[test]
    fn a_deleted_group_stays_deleted() {
        let two = json!([{"id": "a", "name": "穴", "examples": []}, {"id": "b", "name": "傷", "examples": []}]);
        let f = Arc::new(Fake { mine: Mutex::new(two), ..Default::default() });
        play(&f, true, |me, _, cx| {
            me.delete("a", cx);
            me.delete("a", cx);
        });
        assert_eq!(ids(&f.mine.lock().unwrap()), ["b"]);
    }

    #[test]
    fn taking_a_shared_group_back_keeps_what_others_added() {
        let ex = |k: &str| json!({"lot": "L", "g": "img", "key": k, "feat": {}});
        let f = Arc::new(Fake { mine: Mutex::new(json!([])), ..Default::default() });
        *f.shared.lock().unwrap() = vec![json!({"id": "s", "name": "穴", "examples": [ex("1")]})];
        let g = f.clone();
        play(&f, true, move |me, _, cx| {
            assert_eq!(me.groups.len(), 1);
            // 画面が読んだ後に、ほかの人が見本を足した
            g.shared.lock().unwrap()[0]["examples"].as_array_mut().unwrap().push(ex("2"));
            me.unshare("s", cx);
        });
        let mine = f.mine.lock().unwrap();
        assert_eq!((ids(&mine), mine[0]["examples"].as_array().map(Vec::len)), (vec!["s".to_string()], Some(2)));
        assert!(f.shared.lock().unwrap().is_empty());
    }
}
