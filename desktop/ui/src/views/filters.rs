//! 欠陥のフィルタ（ロットの画像一覧を DETECT_INFO の項目で絞る。条件の置き場・当て方は desktop/src/filters.rs）。版 4.14 の filters-view.js。
//!
//! 形は 3 回の案出しと別のエージェントの採点で決めた（F4c: program/tools/proposals/2026-10-27-defect-filter*）:
//!   画像の上の段（topbar.rs）= 使っている条件の札（絞っている間だけ。中身つき・× で外す）・
//!   「⚲ 絞り込み n 枚 ▾」（登録した条件をチェックで重ねる小窓）・「＋」（窓: 左に既定／共有／自分の条件と枚数、右に作る所・分布・当てはまる見本）・
//!   表示している枚数・外す。重ねた条件は、どれも満たす欠陥の画像だけを出す。使っている条件はこの PC に覚える。
//! 仕分けで絞っているときは、その札も同じ帯に出す（同じ「絞る」は同じ置き場・同じ形。classify.rs）。
//!
//! 作り: `Filters`（登録した条件・使っている条件・項目・枚数。帯と窓が同じ物を読む）・`chips`・`picker`（上の段の札とボタン）・`FilterWindow`（窓。window.rs）。

pub mod text;
mod window;

pub use window::FilterWindow;

use crate::api::{api, q};
use crate::keys::{KeySpot, Spot};
use crate::model::{model, ModelEvent, Ph, View};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::views::{views, Scene};
use crate::widgets::{dismiss, float_below, tip, Squeeze};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, App, AppContext, Context, Div, Entity, FontWeight, Global, SharedString, Stateful, Window};
use serde_json::{json, Value};
use std::collections::HashMap;
use text::{key_of, Names};

/// 帯と窓だけが使う色（版 4.14 の style.css の .f-* と同じ値。theme.rs に無い物だけ）。
pub(crate) mod col {
    /// 置き場の札（既定・共有・自分。今だけは表示項目の札と同じ琥珀）: 字・線・地
    pub const SC_DEF: (u32, u32, u32) = (0x3f4a5a, 0x9aa6b6, 0xeef1f5);
    pub const SC_SHARE: (u32, u32, u32) = (0x0b6b62, 0x8fd0c8, 0xe6f6f4);
    pub const SC_MINE: (u32, u32, u32) = (0x5a3fa0, 0xc3b3ea, 0xf3effc);
    /// 帯のボタンの線・札の中身の字
    pub const BTN_LINE: u32 = 0xb7cbe6;
    pub const CHIP_SUB: u32 = 0x36506f;
    /// 帯・窓の左の列の地
    pub const BAND: u32 = 0xf8fafc;
    pub const RES_BG: u32 = 0xfbfcfe;
    /// 例のボタンの線
    pub const EX_LINE: u32 = 0xc9d6e8;
    /// 分布の棒（当てはまらない）・入れた値の線
    pub const BAR: u32 = 0xc3d3ea;
    pub const MARK: u32 = 0xc2410c;
    /// 当てはまる所の地（主の色の 8%）
    pub const SHADE: u32 = 0x1f5fbf14;
    /// 窓の外の暗い幕
    pub const SCRIM: u32 = 0x0f192873;
    /// 選べない置き場の字
    pub const OFF: u32 = 0x9aa3ad;
}

/// 使っている条件をこの PC に覚える名前（版 4.14 の localStorage と同じ）。
const ACTIVE: &str = "dtActiveFilters";

/// フィルタを当てる、いま開いているロット（対応付けが済んでいれば）。
#[derive(Clone, Debug, PartialEq)]
pub struct FCtx {
    pub lot: String,
    pub g: String,
    pub gen: u64,
    pub total: usize,
}

pub fn fctx(cx: &App) -> Option<FCtx> {
    let m = model(cx).read(cx);
    let lot = m.lot.as_ref()?;
    (m.phase.link == Ph::Done).then(|| FCtx {
        lot: lot.path.clone(),
        g: m.group.clone().unwrap_or_default(),
        gen: m.gen,
        total: m.items.len(),
    })
}

/// 登録した条件・使っている条件・項目・枚数（帯と窓が同じ物を読む）。
pub struct Filters {
    /// 登録した条件（scope を付けた物）
    pub list: Vec<Value>,
    pub developer: bool,
    /// 置き場を読めなかった理由
    pub problems: Vec<String>,
    /// 使っている条件の鍵（置き場:id）
    pub active: Vec<String>,
    /// このロットの、条件に使える項目（名前・表示名）
    pub fields: Vec<(String, String)>,
    fields_lot: String,
    /// 登録した条件ごとの枚数（このロット。数えられなければ None）
    pub counts: HashMap<String, Option<u64>>,
    counts_key: String,
    /// 保存せずに絞る条件（「絞るだけ」）
    pub temp: Option<Value>,
    applying: u64,
    /// 絞れなかった理由（帯の枚数の所に出す）
    pub err: Option<String>,
}

#[derive(Clone)]
struct FiltersHandle(Entity<Filters>);
impl Global for FiltersHandle {}

/// 帯と窓が読む条件（無ければ作る）。
pub fn filters(cx: &mut App) -> Entity<Filters> {
    if let Some(h) = cx.try_global::<FiltersHandle>() {
        return h.0.clone();
    }
    let e = cx.new(Filters::new);
    cx.set_global(FiltersHandle(e.clone()));
    e
}

impl Filters {
    fn new(cx: &mut Context<Self>) -> Filters {
        let m = model(cx);
        cx.subscribe(&m, |me, _, e: &ModelEvent, cx| {
            // ロットを開いて対応付けが済んだら、使っている条件を当て直す（項目の名前もそのロットの物に）
            if *e == ModelEvent::LinkReady {
                me.counts.clear();
                me.load_fields(cx);
                me.apply(cx);
            }
        })
        .detach();
        let mut me = Filters {
            list: vec![],
            developer: false,
            problems: vec![],
            active: pref::<Vec<String>>(cx, ACTIVE).unwrap_or_default(),
            fields: vec![],
            fields_lot: String::new(),
            counts: HashMap::new(),
            counts_key: String::new(),
            temp: None,
            applying: 0,
            err: None,
        };
        me.load_list(cx, |_, _| {});
        me
    }

    /// 使っている条件（登録した物の順・最後に今だけの条件）。
    pub fn active_filters(&self) -> Vec<Value> {
        let mut v: Vec<Value> = self.list.iter().filter(|f| self.active.contains(&key_of(f))).cloned().collect();
        v.extend(self.temp.clone());
        v
    }

    pub fn can_write(&self, f: &Value) -> bool {
        f["scope"] != "def" || self.developer
    }

    /// 条件の字を作る（項目の表示名・分類と面の名前は、いま開いているロットの物）。
    pub fn text(&self, f: &Value, cx: &App) -> String {
        let m = model(cx).read(cx);
        Names { fields: &self.fields, kinds: &m.kinds, sides: &m.sides }.filter(f)
    }

    fn save_active(&self, cx: &mut App) {
        set_pref(cx, ACTIVE, &self.active);
    }

    /// 登録した条件を読み直す（then: 読んだあと）。
    pub fn load_list(&mut self, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) {
        let t = api(cx).get(cx, "/api/filters", String::new());
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                match r {
                    Ok(v) => {
                        me.list = v["filters"].as_array().cloned().unwrap_or_default();
                        me.developer = v["me"]["developer"] == true;
                        me.problems = v["problems"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                            .unwrap_or_default();
                    }
                    Err(e) => me.problems = vec![e],
                }
                let list = me.list.clone();
                me.active.retain(|k| list.iter().any(|f| &key_of(f) == k));
                me.save_active(cx);
                then(me, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// このロットの、条件に使える項目。
    pub fn load_fields(&mut self, cx: &mut Context<Self>) {
        let Some(c) = fctx(cx) else { return };
        if self.fields_lot == c.lot {
            return;
        }
        let t = api(cx).get(cx, "/api/filters/fields", q(&[("lot", &c.lot)]));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.fields = r
                    .ok()
                    .and_then(|v| v["fields"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .map(|f| (f["name"].as_str().unwrap_or("").to_string(), f["label"].as_str().unwrap_or("").to_string()))
                    .collect();
                me.fields_lot = c.lot.clone();
                cx.notify();
            });
        })
        .detach();
    }

    /// 使っている条件を当てる（どれも満たす欠陥の画像だけを出す）。
    pub fn apply(&mut self, cx: &mut Context<Self>) {
        self.applying += 1;
        let my = self.applying;
        self.err = None;
        cx.notify();
        let Some(c) = fctx(cx) else { return };
        let fs = self.active_filters();
        let m = model(cx);
        if fs.is_empty() {
            m.update(cx, |m, cx| m.set_filter(None, c.gen, cx));
            return;
        }
        let n = fs.len();
        let t = api(cx).send(cx, "POST", "/api/filters/apply", json!({"lot": c.lot, "g": c.g, "filters": fs}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if my != me.applying {
                    return;
                }
                match r {
                    Ok(r) => {
                        let keys = r["keys"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                            .unwrap_or_default();
                        let dets = r["detects"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
                        model(cx).update(cx, |m, cx| m.set_filter(Some((keys, dets, n)), c.gen, cx));
                    }
                    Err(e) => me.err = Some(format!("絞れません: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 登録した条件ごとの枚数（このロット。小窓・窓を開いたときに数える）。
    pub fn load_counts(&mut self, cx: &mut Context<Self>) {
        let Some(c) = fctx(cx) else { return };
        let ck = format!("{}|{}", c.lot, c.g);
        if self.counts_key != ck {
            self.counts.clear();
            self.counts_key = ck;
        }
        let a = api(cx);
        for f in self.list.clone() {
            let k = key_of(&f);
            if self.counts.contains_key(&k) {
                continue;
            }
            self.counts.insert(k.clone(), None);
            let t = a.send(cx, "POST", "/api/filters/apply", json!({"lot": c.lot, "g": c.g, "filters": [f]}));
            cx.spawn(async move |this, cx| {
                let n = t.await.ok().and_then(|r| r["nimg"].as_u64());
                let _ = this.update(cx, |me, cx| {
                    me.counts.insert(k, n);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub fn toggle(&mut self, k: &str, on: bool, cx: &mut Context<Self>) {
        self.active.retain(|x| x != k);
        if on {
            self.active.push(k.to_string());
        }
        self.save_active(cx);
        self.apply(cx);
    }

    /// この条件だけを使う（ロット表の件数を押してロットを開くとき。絞りはロットの対応付けが済むと当たる）。
    pub fn only(&mut self, k: &str, cx: &mut Context<Self>) {
        self.active = vec![k.to_string()];
        self.temp = None;
        self.save_active(cx);
        self.apply(cx);
    }

    /// 全部外す（仕分けの絞り込みも）。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.active.clear();
        self.temp = None;
        self.save_active(cx);
        crate::views::classify::clear(cx);
        crate::views::map::clear_region(cx);
        self.apply(cx);
    }
}

// ================================================================ 共通の部品（帯と窓で同じ形）

/// 帯・窓のボタン（白地・青字・淡い青の線）。
pub(crate) fn fbtn(id: impl Into<gpui::ElementId>, label: impl IntoElement) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .key_spot(id, Spot::default())
        .flex()
        .flex_none()
        .items_center()
        .gap(u(4.))
        .px(u(10.))
        .py(u(3.))
        .rounded(u(5.))
        .border_1()
        .border_color(rgb(col::BTN_LINE))
        .bg(rgb(pal::PANE))
        .text_color(rgb(pal::ACC))
        .text_size(u(12.5))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal::ACCBG)))
        .child(label)
}

/// 置き場の札（既定・共有・自分・今だけ）。色だけで区別しないよう、必ず字を入れる。
pub(crate) fn scope_badge(sc: &str) -> Div {
    let (fg, line, bg) = match sc {
        "def" => col::SC_DEF,
        "share" => col::SC_SHARE,
        "mine" => col::SC_MINE,
        _ => (pal::PIN, pal::PIN_LINE, pal::PINBG),
    };
    div()
        .flex_none()
        .px(u(5.))
        .rounded(u(3.))
        .border_1()
        .border_color(rgb(line))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .line_height(u(16.))
        .whitespace_nowrap()
        .child(text::scope_short(sc))
}

// ================================================================ 画像の上の段に出す物（置くのは topbar.rs）

/// 絞れる見方か（転写・ピッチは自分の絞り方を持つ）。
fn narrows(cx: &App) -> bool {
    matches!(model(cx).read(cx).view, View::Grid | View::Map)
}

/// 今の条件（まだ読んでいなければ None）。
fn now(cx: &App) -> Option<&Filters> {
    cx.try_global::<FiltersHandle>().map(|h| h.0.read(cx))
}

/// 条件を読めないときの訳。
pub fn problem(cx: &App) -> Option<String> {
    now(cx).filter(|_| narrows(cx))?.err.clone()
}

/// 今の絞りの札（囲んだ範囲・仕分け・条件）。2 つ以上なら「全部外す」も。
pub fn chips(cx: &App) -> Vec<AnyElement> {
    if !narrows(cx) {
        return vec![];
    }
    let mut chips: Vec<AnyElement> = crate::views::map::region_chip(cx).into_iter().chain(crate::views::classify::bar_chip(cx)).collect();
    if let Some(f) = now(cx) {
        chips.extend(f.active_filters().iter().map(|x| chip(f, x, cx)));
    }
    if chips.len() > 1 {
        chips.push(
            fbtn("fClear", "全部外す")
                .py(px(1.))
                .tooltip(tip("絞り込みをすべて外す"))
                .on_click(|_, _, cx| filters(cx).update(cx, |me, cx| me.clear(cx)))
                .into_any_element(),
        );
    }
    chips
}

/// 絞り込みのボタン（枚数つき。押すと登録した条件の小窓）と、新しい条件を作る「＋」。room: 段の幅。
pub fn picker(room: f32, window: &mut Window, cx: &mut App) -> Option<Div> {
    if !narrows(cx) {
        return None;
    }
    let m = model(cx).read(cx);
    let (shown, total, unit) = m.found();
    let ready = m.lot.is_some() && fctx(cx).is_some();
    let on = !chips(cx).is_empty();
    // とても狭い段では「枚」「件」を省く
    let (word, tiny) = (room >= 560., room < 500.);
    let unit = if tiny { String::new() } else { format!(" {unit}") };
    let count = match (ready, on) {
        (false, _) => String::new(),
        (_, true) => format!("{shown}/{total}{unit} "),
        _ => format!("{total}{unit} "),
    };
    let fw = views(cx).filter_window;
    let (fw1, fw2, fw3) = (fw.clone(), fw.clone(), fw.clone());
    let btn = fbtn("fPick", format!("⚲ {}{count}▾", if word { "絞り込み " } else { "" }))
        .px(u(if room >= crate::views::topbar::ROOMY { 8. } else { 5. }))
        .when(on, |d| d.border_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD))
        .tooltip(tip("絞り込み: 登録した条件を選んで重ねる（数は 表示中 / ロットの全部）"))
        .on_click(move |_, _, cx| fw1.update(cx, |w, cx| w.toggle_pick(cx)));
    let make = ready.then(|| {
        fbtn("fOpen", if room >= 900. { "＋ 条件" } else { "＋" })
            .px(u(5.))
            .tooltip(tip("新しい条件を作って絞る・登録した条件を直す"))
            .on_click(move |_, w, cx| fw2.update(cx, |f, cx| f.open_win(None, w, cx)))
    });
    let d = div().relative().flex().flex_none().gap(u(3.)).child(btn).children(make);
    if !fw.read(cx).pick {
        return Some(d);
    }
    let vh = f32::from(window.viewport_size().height);
    let body = fw.update(cx, |w, cx| w.pick_box((room * 0.68).min(440.), vh, cx));
    Some(d.child(dismiss(window, move |_, cx| fw3.update(cx, |w, cx| w.set_pick(false, cx)))).child(float_below(true, body)))
}

fn chip(all: &Filters, f: &Value, cx: &App) -> AnyElement {
    let temp = f["scope"] == "temp";
    let txt = all.text(f, cx);
    let k = if temp { "temp".to_string() } else { key_of(f) };
    div()
        .id(SharedString::from(format!("f-chip-{k}")))
        .flex()
        .squeeze_box()
        .items_center()
        .gap(u(4.))
        .pl(u(4.))
        .pr(px(2.))
        .py(px(1.))
        .rounded(u(14.))
        .border_1()
        .border_color(rgb(pal::ACC))
        .bg(rgb(pal::ACCBG))
        .text_color(rgb(pal::ACC))
        .text_size(u(12.5))
        .whitespace_nowrap()
        .tooltip(tip(txt.clone()))
        .child(scope_badge(if temp { "temp" } else { f["scope"].as_str().unwrap_or("") }))
        // 狭いときは中身の字（（…））から先に縮め、名前はその後で「…」に。× は縮めず必ず残す（外す手を消さない）
        .child(div().squeeze_text().font_weight(FontWeight::SEMIBOLD).child(f["name"].as_str().unwrap_or("").to_string()))
        .child(div().squeeze_text().squeeze_first().text_color(rgb(col::CHIP_SUB)).child(format!("（{txt}）")))
        .child(
            div()
                .id(SharedString::from(format!("f-off-{k}")))
                .keep()
                .px(u(5.))
                .text_size(u(fs::MD))
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(pal::NG)))
                .tooltip(tip("この条件を外す"))
                .on_click(move |_, _, cx| {
                    filters(cx).update(cx, |me, cx| {
                        if temp {
                            me.temp = None;
                            me.apply(cx);
                        } else {
                            me.toggle(&k, false, cx);
                        }
                    })
                })
                .child("×"),
        )
        .into_any_element()
}

/// 撮影の場面（examples/shoot.rs が撮る）。
/// - filter-pick: 「⚲ 絞り込み ▾」の小窓（登録した条件と枚数）
/// - filter-win: 「＋」の窓（新しい条件・分布・このロットの画像）
/// - filter-hit: 窓で「長さ ≥ 2」を入れ、当てはまる画像に絞られた所
/// - filter-on: 「絞るだけ」で一覧を絞り、帯に札が出た所
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "filter-pick",
            run: |_, cx| {
                views(cx).filter_window.update(cx, |w, cx| w.set_pick(true, cx));
            },
            settle_ms: 800,
        },
        Scene {
            name: "filter-win",
            run: |w, cx| {
                views(cx).filter_window.update(cx, |me, cx| me.open_win(None, w, cx));
            },
            settle_ms: 1500,
        },
        Scene {
            name: "filter-hit",
            run: |w, cx| {
                views(cx).filter_window.update(cx, |me, cx| {
                    me.open_win(None, w, cx);
                    me.scene_value("2", w, cx);
                });
            },
            settle_ms: 1500,
        },
        Scene { name: "filter-on", run: scene_filter_on, settle_ms: 1500 },
    ]
}

/// 撮影の場面 filter-on: 「絞るだけ」で一覧を絞り、帯に札が出た所（画面の配置の各形の場面も使う。layout.rs）。
pub fn scene_filter_on(w: &mut Window, cx: &mut App) {
    views(cx).filter_window.update(cx, |me, cx| {
        me.open_win(None, w, cx);
        me.scene_value("2", w, cx);
        me.narrow_only(cx);
    });
}
