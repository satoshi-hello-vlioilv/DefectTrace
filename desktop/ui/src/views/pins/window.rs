//! データ項目の窓（3 回の案出しと採点で M に決めた: program/tools/proposals/2026-10-26-data-items*）。
//! 左に分類・中に探せる項目・右に表示先（いつも右の 1 か所）。項目はドラッグで表示先へ（窓の中の表示先にも、窓の外の本物の枠にも置ける）。
//! 行を選ぶと、その行に置ける先がボタンで出て、押して出し入れできる（置き済みは ✓）。名前は置いた表示項目の名前でも探せる。
//! 行は同じまとまりの中でドラッグして並べ替えられる（この PC に残す: srcOrder:<file>）。

use super::{
    auto_label, confirm_unpin, delete_pins, drag_source, dragging, drop_target, is_ini, ok, pin_call, place_chips, DataItems, PLACES,
};
use crate::model::model;
use crate::theme::{fs, mono_font, pal, u};
use crate::views::DragPin;
use crate::widgets::{btn_link, close_x, hint, tip};
use gpui::prelude::*;
use gpui::{
    div, px, relative, rgb, rgba, AnyElement, App, Bounds, Context, ElementId, FontWeight, Global, HighlightStyle, Pixels, StyledText,
    Window,
};
use gpui_component::input::Input;
use serde_json::{json, Value};

/// 表示先の位置の小さな図（画面のどこに出るか。左・上・幅・高さの %）。
const POS: [(&str, [f32; 4]); 7] = [
    ("list", [0., 0., 22., 100.]),
    ("summary", [25., 0., 47., 20.]),
    ("card", [25., 24., 47., 14.]),
    ("image", [75., 0., 25., 30.]),
    ("mapx", [75., 34., 25., 12.]),
    ("mapy", [75., 48., 25., 12.]),
    ("lot", [75., 64., 25., 36.]),
];

/// 置ける項目の札の色（ロット＝緑・画像ごと＝紫・どちらも＝青緑。style.css の .dsc）。
fn scope_ink(s: &str) -> (u32, u32, u32, &'static str) {
    match s {
        "image" => (0x6a3d9a, 0xcdb6e6, 0xf5effb, "画像ごと"),
        "lot" => (0x1b5e20, 0x9ccc9c, 0xeef7ee, "ロット"),
        _ => (0x0d5f6b, 0x9fd3da, 0xeaf7f9, "どちらも"),
    }
}

/// 窓の脇の地（分類・表示先の欄）。
const SIDE_BG: u32 = 0xf7f8fa;
const SEARCH_LINE: u32 = 0xb7cbe6;
const MARK: u32 = 0xffe58a;

/// 1 つの項目（行）。
#[derive(Clone, Debug)]
struct Row {
    key: String,
    /// 見せる値（単位の倍率を掛けた物）
    val: String,
    raw: String,
    scale: Option<f64>,
    /// 元の名前（dat・xml の説明）
    l: String,
    /// 見せる名前（同じ項目の表示項目・初期値の名前 → 元の名前 → キー）
    label: String,
}

/// 項目のまとまり（分類）。
struct Group {
    src: &'static str,
    name: String,
    /// 置ける先の種類（lot・image）。付帯ファイルは置けない（None）
    scope: Option<&'static str>,
    file: String,
    info: String,
    rows: Vec<Row>,
}

/// [n] を [*] にしたキー（繰り返しをまとめた表示項目と見比べる）。
fn wild_key(k: &str) -> String {
    let mut out = String::new();
    let mut rest = k;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let n = after.bytes().take_while(|c| c.is_ascii_digit()).count();
        if n > 0 && after[n..].starts_with(']') {
            out.push_str(&rest[..i]);
            out.push_str("[*]");
            rest = &after[n + 1..];
        } else {
            out.push_str(&rest[..=i]);
            rest = after;
        }
    }
    out + rest
}

/// その行（file・key）を出している表示項目（[*] でまとめた物も）。
fn pins_of(file: &str, key: &str, cx: &App) -> Vec<Value> {
    let w = wild_key(key);
    model(cx).read(cx).pins.iter().filter(|p| p["file"] == file && (p["key"] == key || p["key"] == w.as_str())).cloned().collect()
}

/// 同じ項目（file・key）の決まり（名前・単位の倍率）: いまの表示項目 → 表示の初期値（裏の Pins::add と同じ順）。
fn item_def(file: &str, key: &str, cx: &App) -> Option<Value> {
    pins_of(file, key, cx).into_iter().next().or_else(|| {
        let w = wild_key(key);
        model(cx).read(cx).ini["pins"].as_array().and_then(|a| {
            a.iter().find(|p| p["file"] == file && (p["key"] == key || wild_key(p["key"].as_str().unwrap_or("")) == w)).cloned()
        })
    })
}

/// 倍率を掛けた値（裏の fmt_num と同じ: 小数 2 桁）。数でなければそのまま。
fn scaled(v: &str, scale: Option<f64>) -> String {
    match (scale, v.trim().parse::<f64>()) {
        (Some(s), Ok(n)) if s != 0.0 && !v.is_empty() && n.is_finite() => format!("{:.2}", n * s),
        _ => v.to_string(),
    }
}

fn s_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// 覚えた並びに並べ替える（覚えていない行は後ろへ、元の順で）。
fn apply_order(order: Option<Vec<String>>, rows: Vec<Value>) -> Vec<Value> {
    let Some(ord) = order else { return rows };
    let mut rs: Vec<(usize, Value)> =
        rows.into_iter().enumerate().map(|(i, r)| (ord.iter().position(|k| *k == s_of(&r[0])).unwrap_or(1_000_000 + i), r)).collect();
    rs.sort_by_key(|x| x.0);
    rs.into_iter().map(|x| x.1).collect()
}

/// 画像情報・ロット情報から、項目のまとまりを作る。
fn groups(cx: &App) -> Vec<Group> {
    let m = model(cx).read(cx);
    let mut gs = vec![];
    // 行の名前と値は、同じ項目の決まり（いまの表示項目 → 表示の初期値 の名前・単位の倍率）にそろえる。置いたときも同じ決まりで置かれる
    let mut add = |src: &'static str, name: String, scope: &'static str, file: String, items: &Value, info: String| {
        let rows: Vec<Value> = items.as_array().cloned().unwrap_or_default();
        let rows = apply_order(super::src_order(&file, cx), rows)
            .into_iter()
            .map(|r| {
                let (k, v, l) = (s_of(&r[0]), s_of(&r[1]), s_of(&r[2]));
                let def = item_def(&file, &k, cx);
                let scale = def.as_ref().and_then(|d| d["scale"].as_f64());
                let label = def
                    .as_ref()
                    .and_then(|d| d["label"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
                    .or_else(|| (!l.is_empty()).then(|| l.clone()))
                    .unwrap_or_else(|| super::short_key(&k));
                Row { val: scaled(&v, scale), raw: v, scale, label, l, key: k }
            })
            .collect();
        gs.push(Group { src, name, scope: Some(scope), file, info, rows });
    };
    if let Some(img) = &m.img_info {
        if img["detect"].as_array().is_some_and(|a| !a.is_empty()) {
            add("画像", "DETECT_INFO（選んだ画像）".into(), "image", "dat:DETECT_INFO".into(), &img["detect"], String::new());
        }
        for x in img["xml"].as_array().into_iter().flatten() {
            add("画像", s_of(&x["name"]), "image", "@image".into(), &x["items"], String::new());
        }
    }
    let Some(d) = m.lot_info.as_ref().filter(|d| d["error"].is_null()) else { return gs };
    if d["meta"].is_array() {
        add("ロット", "フォルダ名（作業日時）".into(), "lot", "@lot".into(), &d["meta"], String::new());
    }
    for x in d["dat"].as_array().into_iter().flatten() {
        let n = x["count"].as_u64().unwrap_or(0);
        let info = match x["error"].as_str() {
            Some(e) => e.to_string(),
            None => format!("{n}件{}", if n > 3 { "（レコード多数: 画像・MAP で使う）" } else { "" }),
        };
        add("ロット", format!("{}.dat", s_of(&x["name"])), "lot", format!("dat:{}", s_of(&x["name"])), &x["fields"], info);
    }
    for x in d["xml"].as_array().into_iter().flatten() {
        add("ロット", s_of(&x["name"]), "lot", s_of(&x["glob"]), &x["items"], String::new());
    }
    let files = d["files"].as_array().cloned().unwrap_or_default();
    gs.push(Group {
        src: "ロット",
        name: "付帯ファイル".into(),
        scope: None,
        file: String::new(),
        info: format!("{} 件", files.len()),
        rows: files
            .iter()
            .map(|f| {
                let n = s_of(&f["name"]);
                Row {
                    key: n.clone(),
                    val: format!("{:.1} KB", f["size"].as_f64().unwrap_or(0.0) / 1024.0),
                    raw: String::new(),
                    scale: None,
                    l: String::new(),
                    label: n,
                }
            })
            .collect(),
    });
    gs
}

/// 探す字を黄の地で示す（最初の 1 か所）。
fn hl(text: &str, f: &str) -> StyledText {
    let low = text.to_lowercase();
    let mut st = StyledText::new(text.to_string());
    if !f.is_empty() && low.len() == text.len() {
        if let Some(i) = low.find(f) {
            if text.is_char_boundary(i) && text.is_char_boundary(i + f.len()) {
                st = st.with_highlights(vec![(
                    i..i + f.len(),
                    HighlightStyle { background_color: Some(rgb(MARK).into()), ..Default::default() },
                )]);
            }
        }
    }
    st
}

/// 表示先の位置の小さな図。
pub fn place_icon(pl: &str, w: f32, h: f32) -> impl IntoElement {
    div()
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .mr(u(5.))
        .border_1()
        .border_color(rgb(0x8a94a2))
        .rounded(px(3.))
        .bg(rgb(pal::PANE))
        .children(POS.iter().map(|(k, [x, y, ww, hh])| {
            div()
                .absolute()
                .left(relative(x / 100.))
                .top(relative(y / 100.))
                .w(relative(ww / 100.))
                .h(relative(hh / 100.))
                .border(px(0.5))
                .border_color(rgb(pal::PANE))
                .bg(rgb(if *k == pl { pal::ACC } else { 0xdfe4ea }))
        }))
}

/// 置ける項目の札（ロット・画像ごと・どちらも）。
fn scope_tag(s: &str) -> impl IntoElement {
    let (fg, line, bg, t) = scope_ink(s);
    div()
        .flex_none()
        .ml(u(4.))
        .px(u(6.))
        .rounded(u(9.))
        .border_1()
        .border_color(rgb(line))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(u(fs::XS))
        .line_height(u(15.))
        .whitespace_nowrap()
        .child(t)
}

/// 行の並べ替えの目安（どの行の前か後ろか）。
#[derive(Default)]
struct RowHint(Option<(String, bool, Bounds<Pixels>)>);
impl Global for RowHint {}

impl DataItems {
    fn filter_text(&self, cx: &App) -> String {
        self.filter.read(cx).value().trim().to_lowercase()
    }

    #[allow(clippy::too_many_arguments)]
    /// 行の置き場を出し入れする（置き済みなら外す〈初期の項目は確かめてから〉・無ければ置く）。
    fn toggle_place(
        &mut self,
        scope: &str,
        file: String,
        key: String,
        l: String,
        pl: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let have: Vec<String> =
            pins_of(&file, &key, cx).iter().filter(|p| p["place"] == pl).filter_map(|p| p["id"].as_str().map(str::to_string)).collect();
        let name = super::place_name(pl);
        if have.is_empty() {
            let label = if l.is_empty() { auto_label(&key) } else { l };
            let body = json!({"scope": scope, "file": file, "key": key, "label": label, "place": pl});
            pin_call("POST", "/api/pins".into(), body, Some(format!("「{name}」に置きました")), cx);
        } else {
            let msg = Some(format!("「{name}」から外しました"));
            let ids = have.clone();
            cx.defer_in(window, move |_, w, cx| confirm_unpin(ids.clone(), w, cx, move |_, cx| delete_pins(ids, msg, cx)));
        }
    }

    /// 同じまとまりの中で行を並べ替えて覚える。
    fn reorder(&mut self, file: &str, keys: Vec<String>, from: &str, to: &str, after: bool, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let mut ks: Vec<String> = keys.into_iter().filter(|k| k != from).collect();
        let at = ks.iter().position(|k| k == to).map(|i| if after { i + 1 } else { i }).unwrap_or(ks.len());
        ks.insert(at, from.to_string());
        super::save_src_order(file, ks, cx);
        model(cx).update(cx, |m, cx| m.set_status("データ項目の並び順を保存しました", false, cx));
        cx.notify();
    }

    pub(super) fn render_window(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = self.filter_text(cx);
        let gs = groups(cx);
        self.cat = self.cat.min(gs.len().saturating_sub(1));
        let hit = |r: &Row| f.is_empty() || format!("{} {} {} {}", r.label, r.key, r.val, r.l).to_lowercase().contains(&f);
        let total: usize = gs.iter().map(|g| g.rows.len()).sum();
        let hits: usize = gs.iter().map(|g| g.rows.iter().filter(|r| hit(r)).count()).sum();
        let count = if f.is_empty() { format!("{total} 項目") } else { format!("{hits} 件") };
        // 左: 分類
        let cats: Vec<AnyElement> = if gs.is_empty() {
            vec![hint("ロットを選ぶと出ます").into_any_element()]
        } else {
            gs.iter()
                .enumerate()
                .map(|(i, g)| {
                    let n = if f.is_empty() { g.rows.len() } else { g.rows.iter().filter(|r| hit(r)).count() };
                    let on = i == self.cat && f.is_empty();
                    div()
                        .id(ElementId::Name(format!("dcat-{i}").into()))
                        .flex()
                        .flex_none()
                        .justify_between()
                        .gap(u(6.))
                        .px(u(8.))
                        .py(u(5.))
                        .rounded(u(5.))
                        .text_size(u(12.5))
                        .cursor_pointer()
                        .when(n == 0, |d| d.opacity(0.4))
                        .map(|d| {
                            if on {
                                d.bg(rgb(pal::ACCBG)).text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD)
                            } else {
                                d.hover(|s| s.bg(rgb(0xeef2f7)))
                            }
                        })
                        .tooltip(tip(format!("{}：{}", g.src, g.name)))
                        .on_click(cx.listener(move |me, _, window, cx| {
                            me.cat = i;
                            me.pick = None;
                            me.filter.update(cx, |s, cx| s.set_value("", window, cx));
                            cx.notify();
                        }))
                        .child(
                            div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(format!("{}：{}", g.src, g.name)),
                        )
                        .child(div().flex_none().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(n.to_string()))
                        .into_any_element()
                })
                .collect()
        };
        // 中: 項目
        let show: Vec<&Group> =
            if f.is_empty() { gs.get(self.cat).into_iter().collect() } else { gs.iter().filter(|g| g.rows.iter().any(&hit)).collect() };
        let mut rows: Vec<AnyElement> = vec![];
        for (gi, g) in show.iter().enumerate() {
            let rs: Vec<&Row> = g.rows.iter().filter(|r| hit(r)).collect();
            rows.push(
                div()
                    .flex()
                    .flex_none()
                    .items_baseline()
                    .mt(u(8.))
                    .mb(u(2.))
                    .pb(u(2.))
                    .border_b_1()
                    .border_color(rgb(pal::LINE))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .child(format!("{}：", g.src))
                    .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::TXT)).child(g.name.clone()))
                    .child(format!(" {} 件{}", rs.len(), if g.info.is_empty() { String::new() } else { format!(" ・ {}", g.info) }))
                    .into_any_element(),
            );
            let Some(scope) = g.scope else {
                for (ri, r) in rs.iter().enumerate() {
                    rows.push(
                        div()
                            .id(ElementId::Name(format!("dfile-{gi}-{ri}").into()))
                            .flex()
                            .flex_none()
                            .gap(u(6.))
                            .px(u(6.))
                            .py(u(4.))
                            .border_b_1()
                            .border_color(rgb(pal::LINE2))
                            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(hl(&r.label, &f)))
                            .child(div().w(u(180.)).flex_none().font_family(mono_font()).text_size(u(12.5)).child(hl(&r.val, &f)))
                            .into_any_element(),
                    );
                }
                continue;
            };
            if rs.is_empty() {
                rows.push(hint("（値の項目なし）").into_any_element());
                continue;
            }
            let keys: Vec<String> = g.rows.iter().map(|r| r.key.clone()).collect();
            for (ri, r) in rs.iter().enumerate() {
                rows.push(self.item_row(gi, ri, scope, &g.file, r, &keys, &f, cx));
                let picked = self.pick.as_ref().is_some_and(|(pf, pk)| *pf == g.file && *pk == r.key);
                if picked {
                    rows.push(self.pick_row(scope, &g.file, r, cx));
                }
            }
        }
        if rows.is_empty() {
            rows.push(
                hint(if f.is_empty() {
                    "ロットを選ぶと出ます"
                } else {
                    "見つかりません（項目名・キー・値で探します）"
                })
                .into_any_element(),
            );
        }
        // 右: 表示先
        let drag = dragging(cx);
        let places: Vec<AnyElement> = PLACES
            .iter()
            .map(|p| {
                let pl = p.0;
                let chips = place_chips(pl, cx);
                let state = drag.as_ref().map(|d| ok(&d.scope, pl));
                let card = div()
                    .id(ElementId::Name(format!("dplace-{pl}").into()))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .px(u(7.))
                    .py(u(5.))
                    .rounded(u(6.))
                    .border(px(1.5))
                    .border_dashed()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::PANE))
                    .map(|d| match state {
                        Some(true) => d.border_color(rgb(pal::OK)).bg(rgb(pal::DROP)),
                        Some(false) => d.opacity(0.4),
                        None => d,
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .text_size(u(12.5))
                            .child(place_icon(pl, 34., 24.))
                            .child(div().flex_none().font_weight(FontWeight::BOLD).whitespace_nowrap().child(p.2))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(u(fs::XS))
                                    .text_color(rgb(pal::SUB))
                                    .child(p.3),
                            )
                            .child(scope_tag(p.4)),
                    )
                    .child(div().flex().flex_wrap().gap(px(3.)).mt(px(3.)).min_h(u(20.)).map(|d| {
                        if chips.is_empty() {
                            d.child(hint("ここへドラッグ"))
                        } else {
                            d.children(chips)
                        }
                    }));
                drop_target(card, pl).into_any_element()
            })
            .collect();
        let close = cx.listener(|me, _, _, cx| {
            me.open = false;
            me.pick = None;
            cx.notify();
        });
        let bx = div()
            .id("dbox")
            .occlude()
            .flex()
            .flex_col()
            .w(relative(0.94))
            .max_w(u(1260.))
            .h(relative(0.9))
            .max_h(u(840.))
            .bg(rgb(pal::PANE))
            .rounded(u(10.))
            .shadow_lg()
            .overflow_hidden()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(10.))
                    .px(u(16.))
                    .py(u(12.))
                    .border_b_1()
                    .border_color(rgb(pal::LINE))
                    .child(div().text_size(u(16.)).font_weight(FontWeight::BOLD).child("データ項目"))
                    .child(div().text_color(rgb(pal::SUB)).child("探して、右の表示先へドラッグ／行を押すと置く先のボタン"))
                    .child(div().flex_1())
                    .child(close_x("srcClose").on_click(close)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("srcCats")
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(u(270.))
                            .gap(px(2.))
                            .p(u(6.))
                            .border_r_1()
                            .border_color(rgb(pal::LINE))
                            .bg(rgb(SIDE_BG))
                            .overflow_y_scroll()
                            .children(cats),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .px(u(12.))
                            .py(u(8.))
                            .gap(u(6.))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(u(8.))
                                    .px(u(12.))
                                    .py(u(3.))
                                    .border_2()
                                    .border_color(rgb(SEARCH_LINE))
                                    .rounded(u(8.))
                                    .child(div().text_size(u(18.)).text_color(rgb(pal::ACC)).child("⌕"))
                                    .child(div().flex_1().text_size(u(15.)).child(Input::new(&self.filter).appearance(false)))
                                    .child(div().flex_none().text_color(rgb(pal::SUB)).child(count)),
                            )
                            .child(div().id("srcRows").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().children(rows)),
                    )
                    .child(
                        div()
                            .id("srcPlaces")
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(u(310.))
                            .gap(u(6.))
                            .p(u(8.))
                            .border_l_1()
                            .border_color(rgb(pal::LINE))
                            .bg(rgb(SIDE_BG))
                            .overflow_y_scroll()
                            .child(
                                div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).whitespace_nowrap().child("表示先（ここへドラッグ）"),
                            )
                            .children(places),
                    ),
            );
        div()
            .id("srcModal")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x0f192873))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|me, _, _, cx| {
                    me.open = false;
                    cx.notify();
                }),
            )
            .child(bx)
            .into_any_element()
    }

    /// 項目の行（ドラッグで表示先へ・同じまとまりの中で並べ替え・押すと置く先のボタン）。
    #[allow(clippy::too_many_arguments)]
    fn item_row(
        &self,
        gi: usize,
        ri: usize,
        scope: &'static str,
        file: &str,
        r: &Row,
        keys: &[String],
        f: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ps = pins_of(file, &r.key, cx);
        let mut placed: Vec<String> = vec![];
        for p in &ps {
            let pl = p["place"].as_str().unwrap_or("").to_string();
            if !placed.contains(&pl) {
                placed.push(pl);
            }
        }
        let mine = |pl: &str| ps.iter().any(|p| p["place"] == pl && !is_ini(p["id"].as_str().unwrap_or(""), cx));
        let tags: Vec<AnyElement> = placed
            .iter()
            .take(2)
            .map(|pl| {
                let add = mine(pl);
                div()
                    .id(ElementId::Name(format!("dpl-{gi}-{ri}-{pl}").into()))
                    .flex_none()
                    .mr(px(3.))
                    .px(u(6.))
                    .text_size(u(fs::XS))
                    .line_height(u(16.))
                    .map(|d| {
                        if add {
                            d.rounded(u(10.)).border_1().border_color(rgb(pal::PIN_LINE)).bg(rgb(pal::PINBG)).text_color(rgb(pal::PIN))
                        } else {
                            d.rounded(u(5.))
                                .border(px(1.5))
                                .border_color(rgb(super::ink::INI_LINE))
                                .bg(rgb(pal::PANE))
                                .text_color(rgb(super::ink::INI_TXT))
                        }
                    })
                    .tooltip(tip(format!("{}（{}）", super::place_name(pl), if add { "足した物" } else { "初期の項目" })))
                    .child(super::place_short(pl))
                    .into_any_element()
            })
            .collect();
        let more = placed.len().saturating_sub(2);
        let picked = self.pick.as_ref().is_some_and(|(pf, pk)| pf == file && *pk == r.key);
        let (file_s, key_s) = (file.to_string(), r.key.clone());
        let label_send = if r.l.is_empty() { auto_label(&r.key) } else { r.l.clone() };
        let order_hint = cx
            .try_global::<RowHint>()
            .and_then(|h| h.0.clone())
            .filter(|h| h.0 == r.key && dragging(cx).is_some_and(|d| d.file == file && d.pin_id.is_none()));
        let small = if !r.l.is_empty() && r.l != r.label { format!("{}・{}", r.key, r.l) } else { r.key.clone() };
        let row = div()
            .id(ElementId::Name(format!("drow-{gi}-{ri}").into()))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(6.))
            .pr(u(6.))
            .py(u(4.))
            .border_b_1()
            .border_color(rgb(pal::LINE2))
            .text_size(u(fs::MD))
            .cursor_grab()
            .map(|d| if picked { d.bg(rgb(pal::ACCBG)) } else { d.hover(|s| s.bg(rgb(0xf3f7fc))) })
            .map(|d| match order_hint.as_ref().map(|h| h.1) {
                Some(false) => d.border_t_2().border_color(rgb(pal::ACC)),
                Some(true) => d.border_b_2().border_color(rgb(pal::ACC)),
                None => d,
            })
            .tooltip(tip("ドラッグで表示先へ／押すと置く先のボタン"))
            .on_click(cx.listener({
                let (file, key) = (file_s.clone(), key_s.clone());
                move |me, _, _, cx| {
                    let same = me.pick.as_ref().is_some_and(|(pf, pk)| *pf == file && *pk == key);
                    me.pick = if same { None } else { Some((file.clone(), key.clone())) };
                    cx.notify();
                }
            }))
            .child(div().flex_none().w(u(14.)).text_center().text_size(u(fs::SM)).text_color(rgb(0xb0b8c3)).child("⠿"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::BOLD)
                            .line_height(u(17.))
                            .child(hl(&r.label, f)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .font_family(mono_font())
                            .text_size(u(fs::XS))
                            .line_height(u(16.))
                            .text_color(rgb(pal::SUB))
                            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(hl(&small, f)))
                            .child(scope_tag(scope)),
                    ),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("dv-{gi}-{ri}").into()))
                    .flex_none()
                    .w(u(180.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_family(mono_font())
                    .text_size(u(12.5))
                    .tooltip(tip(match r.scale {
                        Some(s) => format!("元の値 {}（×{s}）", r.raw),
                        None => r.val.clone(),
                    }))
                    .child(hl(if r.val.is_empty() { "—" } else { &r.val }, f)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .items_center()
                    .w(u(220.))
                    .overflow_hidden()
                    .children(tags)
                    .when(more > 0, |d| {
                        d.child(
                            div()
                                .px(u(6.))
                                .rounded(u(9.))
                                .border_1()
                                .border_color(rgb(pal::LINE))
                                .bg(rgb(pal::LINE2))
                                .text_size(u(fs::XS))
                                .text_color(rgb(pal::SUB))
                                .child(format!("+{more}")),
                        )
                    })
                    .child(div().ml(u(6.)).text_size(u(fs::SM)).text_color(rgb(pal::ACC)).child(if picked {
                        "▴"
                    } else {
                        "置く先 ▾"
                    })),
            );
        let d = DragPin { file: file_s.clone(), key: key_s.clone(), scope: scope.into(), pin_id: None, label: label_send };
        let keys = keys.to_vec();
        let (k1, k2) = (key_s.clone(), key_s);
        let row = drag_source(row, d)
            .on_drag_move::<DragPin>(move |ev, _, cx| {
                let (b, p) = (ev.bounds, ev.event.position);
                if b.contains(&p) {
                    if !cx.has_global::<RowHint>() {
                        cx.set_global(RowHint::default());
                    }
                    cx.global_mut::<RowHint>().0 = Some((k1.clone(), p.y > b.center().y, b));
                }
            })
            .on_drop(cx.listener(move |me, d: &DragPin, window, cx| {
                // 同じまとまりの行だけ並べ替える（ほかの物は表示先へ落とす）
                if d.pin_id.is_some() || d.file != file_s {
                    return;
                }
                let h =
                    cx.try_global::<RowHint>().and_then(|h| h.0.clone()).filter(|h| h.0 == k2 && h.2.contains(&window.mouse_position()));
                let after = h.map(|h| h.1).unwrap_or(false);
                me.reorder(&file_s, keys.clone(), &d.key, &k2, after, cx);
            }));
        row.into_any_element()
    }

    /// 選んだ行の下: 置ける先のボタン（置き済みは ✓。押すと出し入れ）・名前を付けて置く。
    fn pick_row(&self, scope: &'static str, file: &str, r: &Row, cx: &mut Context<Self>) -> AnyElement {
        let ps = pins_of(file, &r.key, cx);
        let btns: Vec<AnyElement> = PLACES
            .iter()
            .filter(|p| ok(scope, p.0))
            .map(|p| {
                let pl = p.0;
                let on = ps.iter().any(|x| x["place"] == pl);
                let (file, key, l) = (file.to_string(), r.key.clone(), r.l.clone());
                div()
                    .id(ElementId::Name(format!("mb-{pl}").into()))
                    .flex()
                    .flex_none()
                    .items_center()
                    .m(px(3.))
                    .pl(px(3.))
                    .pr(u(8.))
                    .py(px(2.))
                    .rounded(u(6.))
                    .border_1()
                    .text_size(u(fs::SM))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .map(|d| {
                        if on {
                            d.bg(rgb(pal::ACCBG)).border_color(rgb(pal::ACC)).text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD)
                        } else {
                            d.bg(rgb(pal::PANE)).border_color(rgb(SEARCH_LINE)).hover(|s| s.border_color(rgb(pal::ACC)))
                        }
                    })
                    .tooltip(tip(if on { "押すと外す" } else { "押すと置く" }))
                    .on_click(cx.listener(move |me, _, w, cx| {
                        cx.stop_propagation();
                        me.toggle_place(scope, file.clone(), key.clone(), l.clone(), pl, w, cx)
                    }))
                    .child(place_icon(pl, 24., 17.))
                    .child(format!("{}{}", p.1, if on { " ✓" } else { "" }))
                    .into_any_element()
            })
            .collect();
        let rr = (
            scope.to_string(),
            file.to_string(),
            r.key.clone(),
            r.val.clone(),
            if r.label.is_empty() { auto_label(&r.key) } else { r.label.clone() },
        );
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .px(u(8.))
            .pt(u(6.))
            .pb(u(8.))
            .bg(rgb(0xf3f7fc))
            .border_b_1()
            .border_color(rgb(pal::LINE2))
            .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("置く先:"))
            .children(btns)
            .child(btn_link("named", "名前を付けて置く…").ml(u(8.)).text_size(u(fs::SM)).on_click(cx.listener(
                move |me, e: &gpui::ClickEvent, w, cx| {
                    cx.stop_propagation();
                    me.open_named(rr.clone(), e.position(), w, cx)
                },
            )))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_keys_match_their_wild_pin() {
        assert_eq!(wild_key("Root/幅[2]/値[10]"), "Root/幅[*]/値[*]");
        assert_eq!(wild_key("a[b]"), "a[b]");
    }

    #[test]
    fn scaled_values_use_two_decimals() {
        assert_eq!(scaled("1.5", Some(1000.0)), "1500.00");
        assert_eq!(scaled("abc", Some(2.0)), "abc");
        assert_eq!(scaled("1.5", None), "1.5");
    }

    #[test]
    fn remembered_order_comes_first() {
        let rows = vec![json!(["a", 1]), json!(["b", 2]), json!(["c", 3])];
        let out = apply_order(Some(vec!["c".into(), "a".into()]), rows);
        let ks: Vec<String> = out.iter().map(|r| s_of(&r[0])).collect();
        assert_eq!(ks, ["c", "a", "b"]);
    }
}
