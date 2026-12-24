//! 開いているロットの情報: 中央の上のサマリ・画像表示の項目の欄（ツールバー）・画像情報（右のブロック）・ロット情報（右のブロック）
//! （版 4.14 の app.js の renderLot・renderImgInfo・index.html の #summary・.cardzone を移した物）。
//!
//! どの欄も表示項目（ピン）の置き場で、札・行の形とドラッグ・外す・名前と書式は pins.rs の物を使う（同じ物は同じ形）。

use crate::model::{model, ModelEvent, View};
use crate::theme::{css_color, fs, mono_font, pal, u};
use crate::views::layout::block;
use crate::views::pins::{self, chip, drop_target, grouped, kv, pin_row, pin_text, sep_chip, sep_row};
use crate::views::{views, Scene};
use crate::widgets::Squeeze;
use crate::widgets::{hint, tip};
use gpui::prelude::*;
use gpui::{div, px, rgb, AnyElement, App, Context, Div, ElementId, FontWeight, SharedString, Window};
use serde_json::Value;

/// 表示項目の値（ロット情報・画像情報の pinned の 1 つ）→ (id, 名前, 値, 書式を当てる前の数)。
fn item(p: &Value) -> (String, String, String, Option<f64>) {
    let s = |k: &str| match &p[k] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    (s("id"), s("label"), s("value"), p["num"].as_f64())
}

/// 欄の見出し（検査状態チェック・分類別集計 など）。
fn sec(t: impl Into<SharedString>) -> Div {
    div().mt(u(8.)).mb(u(2.)).text_size(u(fs::XS)).text_color(rgb(pal::SUB)).font_weight(FontWeight::BOLD).child(t.into())
}

/// 描き直す知らせ（ロット・画像・表示項目・絞り）。
fn redraw_on(e: &ModelEvent) -> bool {
    use ModelEvent as E;
    matches!(
        e,
        E::LotOpened
            | E::LotInfo
            | E::ImgInfo
            | E::Selected
            | E::PinsChanged
            | E::ShownChanged
            | E::LinkReady
            | E::ViewChanged
            | E::ItemsChanged
    )
}

// ---------------------------------------------------------------- サマリ

/// ロットサマリ（中央の上。ロット情報の項目をここへドラッグ）。
pub struct SummaryBar {}

impl SummaryBar {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = model(cx);
        cx.subscribe(&m, |_, _, e, cx| {
            if redraw_on(e) {
                cx.notify()
            }
        })
        .detach();
        SummaryBar {}
    }
}

impl Render for SummaryBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx).read(cx);
        let (has_lot, info) = (m.lot.is_some(), m.lot_info.is_some());
        let items = m.lot_pins("summary");
        let chips: Vec<AnyElement> = if !info {
            if has_lot {
                vec![]
            } else {
                vec![hint("ロットを選択").into_any_element()]
            }
        } else {
            let cs = grouped(
                items,
                |p| p["id"].as_str().unwrap_or("").to_string(),
                |p| {
                    let (id, label, value, num) = item(&p);
                    let v = pin_text(&id, &value, num, cx);
                    chip(&id, &label, Some(v), "summary", true, cx)
                },
                sep_chip,
                cx,
            );
            if cs.is_empty() {
                vec![hint("ロット情報の項目をここへドラッグ").into_any_element()]
            } else {
                cs
            }
        };
        let z = div()
            .id("summary")
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(u(4.))
            .px(u(6.))
            .py(u(2.))
            .bg(rgb(pal::PANE))
            .relative()
            .border_1()
            .border_color(gpui::transparent_black())
            .rounded(u(4.))
            .tooltip(tip("ロットサマリ（ロット情報をここへドラッグ）"))
            .child(div().mr(u(2.)).text_size(u(fs::XS)).text_color(rgb(pal::SUB)).font_weight(FontWeight::BOLD).child("サマリ"))
            .children(chips);
        drop_target(z, "summary")
    }
}

// ---------------------------------------------------------------- 画像表示の項目

/// 画像表示の項目（ツールバーの右。各画像の下に出す項目の置き場）。画像一覧の見方のときだけ出す。
pub struct CardZone {
    /// ツールバーの段の幅（shell.rs が測る。置き方を決める）
    pub row_w: std::rc::Rc<std::cell::Cell<f32>>,
}

/// ツールバーの段がこれより狭いときは、画像表示の枠を 2 段目の全幅に置く（横に置くと札の枠が細くなり、何段にも折れる）。
/// 1 段目の切り替え・列（約 720）の横に、札が 3 段ほどで入る幅（400）が残るか。
const ZONE_BESIDE: f32 = 1120.0;

impl CardZone {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = model(cx);
        cx.subscribe(&m, |_, _, e, cx| {
            if redraw_on(e) {
                cx.notify()
            }
        })
        .detach();
        CardZone { row_w: Default::default() }
    }
    /// 中央の欄が狭いか（帯のボタンの字を短くする）。
    pub fn slim(&self) -> bool {
        (0.1..780.0).contains(&self.row_w.get())
    }
}

impl Render for CardZone {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if model(cx).read(cx).view != View::Grid {
            return div();
        }
        // 中央が狭いときは、画像表示の枠をいつも 2 段目の全幅に置く（1 段目の切り替え・列の位置が、数の出入りで動かない）。
        // 窓の幅でなく、ツールバーの段の幅で決める（左右の欄の開き方で中央の幅が変わる）
        let w = self.row_w.get();
        let narrow = w > 0.0 && w < ZONE_BESIDE;
        let z = pins::place_zone("card", cx);
        let d = div().min_w_0().child(z);
        if narrow {
            d.w_full()
        } else {
            let mut d = d.max_w(gpui::relative(0.55));
            d.style().flex_grow = Some(1.0);
            d.style().flex_shrink = Some(1.0);
            d.style().flex_basis = Some(px(220.).into());
            d
        }
    }
}

// ---------------------------------------------------------------- 画像情報

/// 画像情報（右のブロック。選んだ画像の欠陥の値・画像の項目。画像の項目をここへドラッグ）。
pub struct ImageInfo {
    note: gpui::Entity<crate::marks::NoteBox>,
}

impl ImageInfo {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = model(cx);
        cx.subscribe(&m, |_, _, e, cx| {
            if redraw_on(e) {
                cx.notify()
            }
        })
        .detach();
        ImageInfo { note: cx.new(|cx| crate::marks::NoteBox::new(window, cx)) }
    }
}

/// 欠陥の見出し（欠陥No・分類と印・面の札）。拡大の窓の右の欄も使う。
pub fn defect_head(h: &Value) -> AnyElement {
    let s = |k: &str| match &h[k] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let kc = css_color(&s("kcolor")).unwrap_or(rgb(pal::TXT).into());
    let sc = css_color(&s("scolor")).unwrap_or(rgb(pal::ACC).into());
    let mark = if s("kmark").is_empty() { "●".to_string() } else { s("kmark") };
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap(u(8.))
        .mt(px(2.))
        .mb(u(4.))
        .font_weight(FontWeight::BOLD)
        .child(format!("欠陥No:{}", s("no")))
        .child(
            div()
                .id("ihead-k")
                .flex()
                .child(s("kname"))
                .child(div().id("ihead-mk").ml(u(6.)).text_color(kc).tooltip(tip(s("kname"))).child(mark)),
        )
        .child(div().px(u(5.)).rounded(u(3.)).bg(sc).text_color(rgb(pal::PANE)).text_size(u(fs::XS)).child(s("sname")))
        .into_any_element()
}

/// 表示項目の値の 1 行（書式を当て、動かさない）。拡大の窓のロットの項目などが使う。
pub fn value_row(p: &Value, cx: &App) -> AnyElement {
    let (id, label, value, n) = item(p);
    pin_row(&id, &label, &value, n, None, false, cx)
}

/// 画像情報の行（欠陥の項目〈画像表示〉・画像の項目・ロット情報の画像情報の項目 と「画像」）。movable: 動かせる（右のブロック）。
pub fn image_rows(movable: bool, cx: &App) -> Vec<AnyElement> {
    let m = model(cx).read(cx);
    let (Some(d), Some(it)) = (m.img_info.clone(), m.current().cloned()) else { return vec![] };
    let mut list: Vec<(Value, &'static str, bool)> = vec![];
    for p in d["card"].as_array().into_iter().flatten() {
        list.push((p.clone(), "card", true));
    }
    for p in d["pinned"].as_array().into_iter().flatten() {
        list.push((p.clone(), "image", false));
    }
    for p in m.lot_pins("image") {
        list.push((p, "image", false));
    }
    let mut rows = grouped(
        list,
        |x| x.0["id"].as_str().unwrap_or("").to_string(),
        |(p, place, num)| {
            let (id, label, value, n) = item(&p);
            pin_row(&id, &label, &value, n, movable.then_some(place), num, cx)
        },
        sep_row,
        cx,
    );
    let bits = d["bits"].as_u64().map(|b| format!(" {b}bit")).unwrap_or_default();
    rows.push(
        kv("画像", format!("{}/{}  {}×{}{bits}", it.cab, it.name, d["width"].as_u64().unwrap_or(0), d["height"].as_u64().unwrap_or(0)))
            .into_any_element(),
    );
    rows
}

impl Render for ImageInfo {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx).read(cx);
        let title = if m.current().is_some() {
            m.cur_title()
        } else if m.lot.is_some() && m.narrowed() && !m.items.is_empty() {
            "当てはまる画像がありません".into()
        } else {
            String::new()
        };
        let mut body = div().id("imgInfo").flex().flex_col().flex_1().px(u(8.)).py(u(4.));
        match (&m.img_info, &m.img_err, m.current()) {
            (_, Some(e), Some(_)) => body = body.child(hint(e.clone()).text_color(rgb(pal::NG))),
            (Some(d), _, Some(_)) => {
                let d = d.clone();
                if d["head"].is_object() {
                    body = body.child(defect_head(&d["head"]));
                }
                body = body.child(self.note.clone());
                body = body.child(div().flex().flex_col().flex_none().children(image_rows(true, cx)));
                if d["detect_index"].is_null() {
                    body = body.child(
                        hint(if d["map_final"] == true {
                            "欠陥データとの対応なし"
                        } else {
                            "全画像の展開後に欠陥データと対応付けます"
                        })
                        .mt(u(6.)),
                    );
                }
            }
            _ => body = body.child(hint("画像をクリックで表示")),
        }
        let bn = vec![div().text_color(rgb(pal::SUB)).squeeze_text().child(title).into_any_element()];
        let b = div().id("blk-img").flex().flex_col().size_full().min_h_0().child(block("img", bn, body, cx));
        drop_target(b, "image")
    }
}

// ---------------------------------------------------------------- ロット情報

/// ロット情報（右のブロック。設備・日時・ロットの項目・画像・容量・検査状態・日時の整合・分類別集計・作業情報）。
pub struct LotInfo {}

impl LotInfo {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = model(cx);
        cx.subscribe(&m, |_, _, e, cx| {
            if redraw_on(e) {
                cx.notify()
            }
        })
        .detach();
        LotInfo {}
    }
}

/// 表の 1 行（名前・値・右の数）。bg: 行の地（多量・時刻のずれ）。
fn row3(k: impl IntoElement, v: impl IntoElement, n: Option<String>, bg: Option<u32>, small: bool) -> Div {
    div()
        .flex()
        .items_start()
        .gap(u(6.))
        .px(u(4.))
        .py(u(if small { 2. } else { 3. }))
        .border_b_1()
        .border_color(rgb(pal::LINE2))
        .text_size(u(if small { fs::XS } else { fs::SM }))
        .when_some(bg, |d, c| d.bg(rgb(c)))
        .child(div().flex_none().w(gpui::relative(if small { 0.36 } else { 0.46 })).pl(u(4.)).text_color(rgb(pal::SUB)).child(k))
        .child(div().flex_1().min_w_0().child(v))
        .children(n.map(|n| div().flex_none().w(u(56.)).text_right().font_family(mono_font()).whitespace_nowrap().child(n)))
}

/// ロット情報の中身（検査状態チェック・日時の整合・分類別集計・作業情報）。
fn lot_body(d: &Value, eq: &str, cx: &App) -> Vec<AnyElement> {
    let m = model(cx).read(cx);
    let s = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let mut out: Vec<AnyElement> = vec![];
    out.push(kv("設備", eq.to_string()).into_any_element());
    out.push(kv("作業日時", format!("{} {}", s(&d["date"]), s(&d["time"]))).into_any_element());
    out.extend(grouped(
        m.lot_pins("lot"),
        |p| p["id"].as_str().unwrap_or("").to_string(),
        |p| {
            let (id, label, value, n) = item(&p);
            pin_row(&id, &label, &value, n, Some("lot"), false, cx)
        },
        sep_row,
        cx,
    ));
    let groups: Vec<String> =
        d["cab_groups"].as_object().map(|o| o.iter().map(|(k, v)| format!("{k}:{}", s(v))).collect()).unwrap_or_default();
    out.push(kv("画像", if groups.is_empty() { "なし".into() } else { groups.join(" / ") }).into_any_element());
    out.push(kv("総容量", format!("{:.1} MB", d["total_bytes"].as_f64().unwrap_or(0.0) / 1048576.0)).into_any_element());
    // 検査状態チェック（多量・欠陥数上限）
    let ov = &d["overload"];
    if ov.is_object() {
        out.push(sec("検査状態チェック").into_any_element());
        let count = ov["count"].as_i64().unwrap_or(0);
        if ov["defined"] == true {
            let v = div()
                .flex()
                .flex_wrap()
                .gap(u(4.))
                .map(|d| {
                    if count > 0 {
                        d.child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::NG)).child(format!("{count} 件")))
                            .child("（処理落ちの可能性）")
                    } else {
                        d.child("0 件（正常）")
                    }
                })
                .when(!ov["detect_count"].is_null() && ov["detect_count"].as_i64() != Some(count), |d| {
                    d.child(div().text_color(rgb(pal::SUB)).child(format!("DETECT_INFO {}件", s(&ov["detect_count"]))))
                });
            let k = div().id("ovl-by").tooltip(tip(s(&ov["by"]))).child("多量");
            out.push(row3(k, v, None, (count > 0).then_some(pal::DANGER_BG), false).into_any_element());
            if count > 0 {
                let sides: Vec<String> = ov["sides"]
                    .as_object()
                    .map(|o| o.iter().map(|(g, n)| format!("{} {}", m.side_name(&side_key(g)), s(n))).collect())
                    .unwrap_or_default();
                if !sides.is_empty() {
                    out.push(kv("面別", sides.join("・")).into_any_element());
                }
                if let Some(t) = ov["detect_total"].as_i64() {
                    let it = if ov["image_total"].is_null() { "—".into() } else { s(&ov["image_total"]) };
                    out.push(
                        kv("欠陥数の内訳", format!("合計 {t} ＝ 通常 {} ＋ 多量 {count}（画像 {it} 枚）", t - count)).into_any_element(),
                    );
                }
                if ov["events"].as_i64().is_some_and(|e| e > 0) {
                    out.push(
                        kv("発生位置", format!("{} か所（{} 〜 {} m）", s(&ov["events"]), s(&ov["y_first"]), s(&ov["y_last"])))
                            .into_any_element(),
                    );
                }
                let cams: Vec<String> =
                    ov["cams"].as_object().map(|o| o.iter().map(|(c, n)| format!("{c}：{}", s(n))).collect()).unwrap_or_default();
                if !cams.is_empty() {
                    out.push(kv("カメラ別", div().flex().flex_col().children(cams)).into_any_element());
                }
            }
        } else {
            out.push(kv("多量", "判定データなし（INSP_INFO.error_count なし）").into_any_element());
        }
        let dms = ov["detect_max_status"].as_i64();
        let v: AnyElement = match dms {
            Some(n) if n > 0 => div()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(pal::NG))
                .child(if n == 2 { "HDD容量オーバー" } else { "最大数オーバー" })
                .into_any_element(),
            Some(0) => "なし（正常）".into_any_element(),
            _ => "—".into_any_element(),
        };
        out.push(row3("欠陥数上限", v, None, dms.filter(|n| *n > 0).map(|_| pal::DANGER_BG), false).into_any_element());
    }
    // 日時の整合
    let tc = &d["timecheck"];
    if let Some(rows) = tc["rows"].as_array().filter(|r| !r.is_empty()) {
        out.push(sec(format!("日時の整合（基準：フォルダ名 {}）", s(&tc["ref"]))).into_any_element());
        for (i, r) in rows.iter().enumerate() {
            let mode = match r["mode"].as_str() {
                Some("binary") => "（UTC保存→時差補正）",
                Some(_) => "（現地時刻で保存）",
                None => "",
            };
            let diff = r["diff_min"].as_i64().map(|n| format!("{}{n}分", if n > 0 { "+" } else { "" }));
            let k = div()
                .id(ElementId::Name(format!("tc-{i}").into()))
                .whitespace_nowrap()
                .tooltip(tip(format!("{}{mode}", s(&r["src"]))))
                .child(s(&r["label"]));
            let v = s(&r["value"]);
            let v = div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(if v.is_empty() { "—".into() } else { v });
            out.push(row3(k, v, diff, (r["warn"] == true).then_some(pal::AMBER_SOFT), true).into_any_element());
        }
    }
    // 分類別集計（表の面を先に）
    let cs = &d["classes"];
    if let (Some(rows), Some(sides)) = (cs["rows"].as_array().filter(|r| !r.is_empty()), cs["sides"].as_object()) {
        let mut sids: Vec<&String> = sides.keys().collect();
        let front = |g: &String| sides[g.as_str()]["name"].as_str().is_some_and(|n| n.contains('表'));
        sids.sort_by(|a, b| front(b).cmp(&front(a)).then(a.parse::<f64>().unwrap_or(0.0).total_cmp(&b.parse::<f64>().unwrap_or(0.0))));
        out.push(sec("分類別集計").into_any_element());
        let cell = |t: AnyElement, right: bool| div().flex_1().min_w_0().when(right, |d| d.text_right().font_family(mono_font())).child(t);
        let head = div()
            .flex()
            .gap(u(6.))
            .px(u(4.))
            .py(px(2.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .text_size(u(fs::XS))
            .font_weight(FontWeight::BOLD)
            .child(div().flex_1().text_color(rgb(pal::SUB)).child("分類"))
            .children(sids.iter().map(|g| {
                let c = css_color(sides[g.as_str()]["color"].as_str().unwrap_or("")).unwrap_or(rgb(pal::TXT).into());
                div().flex_1().text_right().text_color(c).child(s(&sides[g.as_str()]["name"]))
            }))
            .child(div().flex_1().text_right().child("合計"));
        out.push(head.into_any_element());
        for r in rows {
            let total = r["total"]
                .as_i64()
                .unwrap_or_else(|| r["sides"].as_object().map(|o| o.values().filter_map(Value::as_i64).sum()).unwrap_or(0));
            let mc = css_color(r["color"].as_str().unwrap_or("")).unwrap_or(rgb(pal::TXT).into());
            out.push(
                div()
                    .flex()
                    .gap(u(6.))
                    .px(u(4.))
                    .py(px(2.))
                    .border_b_1()
                    .border_color(rgb(pal::LINE2))
                    .text_size(u(fs::SM))
                    .child(div().flex_1().min_w_0().flex().gap(u(4.)).child(div().text_color(mc).child(s(&r["mark"]))).child(s(&r["name"])))
                    .children(sids.iter().map(|g| cell(r["sides"][g.as_str()].as_i64().unwrap_or(0).to_string().into_any_element(), true)))
                    .child(cell(div().font_weight(FontWeight::BOLD).child(total.to_string()).into_any_element(), true))
                    .into_any_element(),
            );
        }
    }
    // 作業情報
    if let Some(w) = d["work"].as_object() {
        out.push(sec("作業情報").into_any_element());
        for (k, v) in w {
            out.push(kv(k.clone(), s(v)).into_any_element());
        }
    }
    out
}

/// 面の番号の鍵（"0"・"1"）を、面の名前を引く値にする。
fn side_key(g: &str) -> Value {
    g.parse::<i64>().map(Value::from).unwrap_or_else(|_| Value::from(g))
}

impl Render for LotInfo {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = model(cx).read(cx);
        let mut body = div().id("lotInfo").flex().flex_col().flex_1().px(u(8.)).py(u(4.));
        match (&m.lot, &m.lot_info) {
            (None, _) => body = body.child(hint("ロットを選択すると表示")),
            (Some(_), None) => body = body.child(hint("読込中...")),
            (Some(_), Some(d)) if !d["error"].is_null() => {
                body = body.child(hint(d["error"].as_str().unwrap_or("").to_string()).text_color(rgb(pal::NG)))
            }
            (Some(l), Some(d)) => {
                let (d, eq) = (d.clone(), l.eq.clone());
                // 行を縮めない（スクロールの中で、はみ出す行が潰れて見切れないように）
                body = body.child(div().flex().flex_col().flex_none().children(lot_body(&d, &eq, cx)));
            }
        }
        let b = div().id("blk-lot").flex().flex_col().size_full().min_h_0().child(block("lot", vec![], body, cx));
        drop_target(b, "lot")
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![Scene {
        name: "info",
        // ロット情報を広く見る（画像情報・MAP をたたみ、ロット情報を開く。低い窓〈900 未満〉では標準でたたんでいるので開き直す）
        run: |_, cx| {
            let ls = crate::views::layout::layout_state(cx);
            ls.update(cx, |s, cx| {
                for (id, fold) in [("img", true), ("map", true), ("lot", false)] {
                    if s.layout.folded(id) != fold {
                        s.toggle_fold(id, cx);
                    }
                }
            });
            let _ = views(cx);
        },
        settle_ms: 400,
    }]
}
