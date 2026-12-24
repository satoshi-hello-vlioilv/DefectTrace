//! 欠陥のフィルタ（ロットの画像一覧を DETECT_INFO の項目で絞る。条件の置き場・当て方は desktop/src/filters.rs）。版 4.14 の filters-view.js。
//!
//! 形は 3 回の案出しと別のエージェントの採点で決めた（F4c: program/tools/proposals/2026-10-27-defect-filter*）:
//!   画像一覧の上の帯 = 使っている条件の札（中身つき・× で外す。1 段に入りきらなければ札を折り返す）・
//!   「条件 ▾」（登録した条件をチェックで重ねる小窓）・「⚲ 作る・管理…」（窓: 左に既定／共有／自分の条件と枚数、右に作る所・分布・当てはまる見本）・
//!   表示している枚数・外す。重ねた条件は、どれも満たす欠陥の画像だけを出す。使っている条件はこの PC に覚える。
//! 仕分けで絞っているときは、その札も同じ帯に出す（同じ「絞る」は同じ置き場・同じ形。classify.rs）。
//!
//! 作り: `Filters`（登録した条件・使っている条件・項目・枚数。帯と窓が同じ物を読む）・`FilterBar`（帯と小窓）・`FilterWindow`（窓。window.rs）。

pub mod text;
mod window;

pub use window::FilterWindow;

use crate::api::{api, q};
use crate::model::{model, ModelEvent, Ph, View};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, pal, u};
use crate::views::{views, Scene};
use crate::widgets::{dismiss, float_below, tip, Squeeze};
use gpui::prelude::*;
use gpui::{
    div, px, rgb, AnyElement, App, AppContext, Context, Div, Entity, FontWeight, Global, SharedString, Stateful, Subscription, Window,
};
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
    div()
        .id(id)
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

// ================================================================ 帯

/// 欠陥のフィルタの帯（画像一覧・MAP の上）。
pub struct FilterBar {
    f: Entity<Filters>,
    _subs: Vec<Subscription>,
}

impl FilterBar {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let f = filters(cx);
        let m = model(cx);
        let subs = vec![
            cx.observe(&f, |_, _, cx| cx.notify()),
            cx.subscribe(&m, |_, _, e: &ModelEvent, cx| {
                if matches!(
                    e,
                    ModelEvent::ShownChanged
                        | ModelEvent::ViewChanged
                        | ModelEvent::LotOpened
                        | ModelEvent::LinkReady
                        | ModelEvent::ItemsChanged
                ) {
                    cx.notify();
                }
            }),
        ];
        FilterBar { f, _subs: subs }
    }

    fn chip(&self, f: &Value, cx: &App) -> AnyElement {
        let temp = f["scope"] == "temp";
        let txt = self.f.read(cx).text(f, cx);
        let k = if temp { "temp".to_string() } else { key_of(f) };
        let fe = self.f.clone();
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
                        fe.update(cx, |me, cx| {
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
}

impl Render for FilterBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx).read(cx);
        // 帯は画像一覧と MAP の見方だけ（転写・ピッチは自分の絞り方を持つ）
        if !matches!(m.view, View::Grid | View::Map) {
            return div().into_any_element();
        }
        let (shown, total) = (m.shown_count(), m.items.len());
        let slim = views(cx).card_zone.read(cx).slim();
        let has_lot = m.lot.is_some();
        let f = self.f.read(cx);
        let fs_on = f.active_filters();
        let cls = crate::views::classify::bar_chip(cx);
        let region = crate::views::map::region_chip(slim, cx);
        let on = !fs_on.is_empty() || cls.is_some() || region.is_some();
        let err = f.err.clone();
        let mut chips: Vec<AnyElement> = region.into_iter().chain(cls).collect();
        chips.extend(fs_on.iter().map(|x| self.chip(x, cx)));
        let many = chips.len() > 1;
        let chips_box = if on {
            div().squeeze_row().gap(u(6.)).children(chips)
        } else {
            div().flex_1().squeeze_text().text_size(u(12.5)).text_color(rgb(pal::SUB)).child(if slim {
                "なし"
            } else {
                "なし（全部の画像を出しています）"
            })
        };
        let count: AnyElement = match (err, has_lot && fctx(cx).is_some()) {
            (Some(e), _) => div().text_size(u(fs::MD)).text_color(rgb(pal::NG)).child(e).into_any_element(),
            (None, true) if on => div()
                .flex()
                .items_baseline()
                .gap(u(3.))
                .whitespace_nowrap()
                .text_size(u(fs::MD))
                .child(div().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).text_color(rgb(pal::ACC)).child(shown.to_string()))
                .child(format!("/ {total} 枚"))
                .into_any_element(),
            (None, true) => div().whitespace_nowrap().text_size(u(fs::MD)).child(format!("{total} 枚")).into_any_element(),
            _ => div().into_any_element(),
        };
        let fw = views(cx).filter_window;
        let pick_open = fw.read(cx).pick;
        let (fw1, fw2, fw3) = (fw.clone(), fw.clone(), fw.clone());
        let fe = self.f.clone();
        let pick = div().relative().flex_none().child(fbtn("fPick", "条件 ▾").tooltip(tip("登録した条件を選んで重ねる")).on_click(
            move |_, _, cx| {
                fw1.update(cx, |w, cx| w.toggle_pick(cx));
            },
        ));
        let tight = slim && on;
        let rule = div().flex_none().w(px(1.)).h(u(18.)).bg(rgb(pal::LINE));
        // 小窓は帯の右端の下（版 4.14 の .f-pop: right 12px）
        let pop = pick_open.then(|| {
            let vh = f32::from(window.viewport_size().height);
            (
                dismiss(window, move |_, cx| fw3.update(cx, |w, cx| w.set_pick(false, cx))),
                float_below(true, div().mr(u(12.)).child(fw.update(cx, |w, cx| w.pick_box(vh, cx)))),
            )
        });
        div()
            .id("fBar")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(6.))
            .px(u(12.))
            .py(u(5.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(col::BAND))
            .min_w_0()
            // 狭くて絞っているときは、札（外す × つき）が見出しの代わり。範囲の数まで読めるように場所を譲る
            .when(!tight, |d| {
                d.child(div().flex_none().text_size(u(12.5)).text_color(rgb(pal::SUB)).font_weight(FontWeight::SEMIBOLD).child("フィルタ"))
            })
            .child(chips_box)
            .child(pick)
            .child(fbtn("fOpen", if tight { "⚲ 作る…" } else { "⚲ 作る・管理…" }).tooltip(tip("条件を作る・直す・消す")).on_click(
                move |_, w, cx| {
                    fw2.update(cx, |me, cx| me.open_win(None, w, cx));
                },
            ))
            .child(div().flex_none().id("fCount").tooltip(tip("表示している画像 / ロットの画像")).child(count))
            // 札が 1 つなら、外すのは札の ×
            .when(many, |d| {
                d.child(
                    fbtn("fClear", "外す")
                        .tooltip(tip("フィルタをすべて外す"))
                        .on_click(move |_, _, cx| fe.update(cx, |me, cx| me.clear(cx))),
                )
            })
            // ロットの 1 枚まとめ（画像一覧でも MAP でも同じ場所）。並べる・印刷は、一覧の頭の段（grid.rs）
            .when(has_lot, |d| d.child(rule).children(crate::views::grid::summary_button(tight, cx)))
            .when_some(pop, |d, (a, b)| d.child(a).child(b))
            .into_any_element()
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
/// - filter-pick: 「条件 ▾」の小窓（登録した条件と枚数）
/// - filter-win: 「⚲ 作る・管理…」の窓（新しい条件・分布・このロットの画像）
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
