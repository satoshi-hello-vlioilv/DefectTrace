//! 表示項目（ピン）: どの置き場にも同じ形の札・行と、置き場（ドロップ先）・ドラッグ・外す・名前と書式・データ項目の窓（版 4.14 の app.js の
//! 「sources」「表示の初期値」「表示項目の名前と書式」「drag & drop」を移した物）。
//!
//! - 札（chip）・行（pin_row）: 初期の項目は角の少し丸い輪郭の札、この PC で足した物は丸い黄の札。どの置き場でも初期を先に並べ、
//!   足した物の前に「足した物」の区切りを置く（3 回の案出しと採点で決めた: program/tools/proposals/2026-10-27-pin-defaults*）
//! - ドラッグ: 札・行・データ項目の行を、置き場（一覧・サマリ・画像表示・画像情報・ロット情報・MAP の横と縦）へ。札の上に落とすと、
//!   その前（右半分・下半分なら後ろ）に入る。置けない置き場（ロットの項目を画像表示へ など）は受けない
//! - 名前と書式（✎・ダブルクリック）: pins/pop.rs。データ項目の窓: pins/window.rs

mod pop;
mod window;

use crate::api::api;
use crate::keys::{KeySpot, Spot};
use crate::model::{model, LotModel};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u};
use crate::views::{views, DragPin, DragPreview, Scene};
use crate::widgets::{drop_zone, tip};
use gpui::prelude::*;
use gpui::{
    div, px, rgb, AnyElement, App, AppContext, Bounds, Context, Div, ElementId, Entity, FontWeight, Global, Pixels, Point, SharedString,
    Window,
};
use serde_json::{json, Value};

pub use pop::{Confirm, Edit, Named};

/// 置き場（版 4.14 の PLACE と同じ順）: (名前, 長い名前, 短い名前, 説明, 置ける項目 lot・image・any, 置き場の札の頭の字)
pub const PLACES: [(&str, &str, &str, &str, &str, &str); 7] = [
    ("list", "ロット一覧", "一覧", "左の一覧の各行", "lot", "一覧"),
    ("summary", "サマリ", "サマリ", "ロットの札", "lot", "サマリ"),
    ("lot", "ロット情報", "ロット情報", "右列", "lot", "ロット情報"),
    ("card", "画像表示（各画像の下）", "画像表示", "各画像の下", "image", "画像表示"),
    ("image", "画像情報", "画像情報", "右列の上", "any", "画像情報"),
    ("mapx", "MAP 横軸", "MAP 横軸", "MAP の横", "image", "横"),
    ("mapy", "MAP 縦軸", "MAP 縦軸", "MAP の縦", "image", "縦"),
];

fn place_row(pl: &str) -> Option<&'static (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str)> {
    PLACES.iter().find(|p| p.0 == pl)
}
/// 置き場の名前（「ロット情報」に置きました など）。
pub fn place_name(pl: &str) -> &'static str {
    place_row(pl).map(|p| p.1).unwrap_or("")
}
pub fn place_short(pl: &str) -> &'static str {
    place_row(pl).map(|p| p.2).unwrap_or("")
}
/// その置き場に置けるか（ロットの項目・画像の項目・どちらも）。
pub fn ok(scope: &str, place: &str) -> bool {
    place_row(place).is_some_and(|p| p.4 == "any" || p.4 == scope)
}

/// 初期の項目の札・行の色（style.css の .chip.ini・tr.pinned.ini・.pinsep。初期は紺の輪郭、足した物は黄）。
mod ink {
    pub const INI_LINE: u32 = 0x8ea3c2;
    pub const INI_TXT: u32 = 0x1e3a5f;
    pub const ADD_BAR: u32 = 0xe0a83a;
    pub const SEP_LINE: u32 = 0xc9a24a;
    pub const FDOT: u32 = 0xc9a227;
}

// ---------------------------------------------------------------- 表示項目を読む

/// 表示項目（/api/pins の 1 つ）。
pub fn pin_of(pid: &str, cx: &App) -> Option<Value> {
    model(cx).read(cx).pins.iter().find(|p| p["id"] == pid).cloned()
}

/// ロット番号の項目か（条件の XML の roll_info のコメント 0。一覧・サマリの「ロットNo」と同じ値。名前を変えても見分ける）。
pub fn is_lot_no_pin(p: &Value) -> bool {
    let (file, key) = (p["file"].as_str().unwrap_or(""), p["key"].as_str().unwrap_or(""));
    file.to_lowercase().starts_with("cond/cond")
        && (key.ends_with("roll_info/comments/comment[0]@value") || key.ends_with("roll_info/comments/comment@value"))
}

/// ロット番号の値を、押すと転写・ピッチ計算へ移るリンクにする（ロット番号の項目でなければ、字のまま）。
/// 札・行のドラッグとダブルクリック（名前と書式）は、名前の所で続けて使える（値を押したときだけ移る）。
fn lot_no_value(full: Option<&Value>, place: &str, value: String, text: Div) -> AnyElement {
    let no = value.trim().to_string();
    if no.is_empty() || !full.is_some_and(is_lot_no_pin) {
        return text.into_any_element();
    }
    text.id(ElementId::Name(format!("lotno-{place}").into()))
        .flex()
        .items_center()
        .gap(u(4.))
        .text_color(rgb(pal::ACC))
        .cursor_pointer()
        .hover(|s| s.underline())
        .tooltip(tip(format!("{no} の転写・ピッチ計算へ（LotDsp から引き、この検査データの転写候補を画像つきで出します）")))
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            crate::views::calc::go_calc(&no, w, cx);
        })
        .child(div().flex_none().text_size(u(fs::XS)).child("⇔"))
        .into_any_element()
}

/// 値を押すと計算へ移る項目か（ロット番号）。
pub fn links(pid: &str, cx: &App) -> bool {
    pin_of(pid, cx).as_ref().is_some_and(is_lot_no_pin)
}

/// 表示の初期値に入っている項目か（初期の項目と足した物の見分け）。
pub fn is_ini(pid: &str, cx: &App) -> bool {
    model(cx).read(cx).ini["pins"].as_array().is_some_and(|a| a.iter().any(|p| p["id"] == pid))
}

/// いまの初期値の名前（「アプリの初期値」・「開発者 maint が決めた初期値」）。
pub fn ini_name(cx: &App) -> String {
    let ini = &model(cx).read(cx).ini;
    if ini["source"] == "developer" {
        format!("開発者{}が決めた初期値", ini["setBy"].as_str().map(|s| format!(" {s}")).unwrap_or_default())
    } else {
        "アプリの初期値".into()
    }
}

/// 日時の項目（ロットのフォルダ名の時刻・日）の書式の選び。数の書式ではなく、札の中のボタンで切り替える。
pub fn time_formats(p: &Value) -> Option<&'static [(&'static str, &'static str)]> {
    if p["file"] != "@lot" {
        return None;
    }
    match p["key"].as_str() {
        Some("time") => Some(&[("hhmm", "hh:mm"), ("hhmmss", "hh:mm:ss")]),
        Some("date") => Some(&[("mmdd", "mm/dd"), ("yyyymmdd", "yyyy/mm/dd")]),
        _ => None,
    }
}

/// 札の値の字（書式 fmt を当てる。数値の書式があり、数のときだけ。それ以外〈日時・文字〉は裏の値のまま。印刷と同じ dt_core::pins::value_text）。
/// pid: 表示項目の id。
pub fn pin_text(pid: &str, value: &str, num: Option<f64>, cx: &gpui::App) -> String {
    match pin_of(pid, cx) {
        Some(p) => dt_core::pins::value_text(&p, value, num),
        None => value.to_string(),
    }
}

/// 名前（無ければキーの後ろ 2 段）。
pub fn short_key(k: &str) -> String {
    let parts: Vec<&str> = k.split('/').collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

/// キーから名前を作る（a/b/幅[2]@unit → 幅2）。
pub fn auto_label(k: &str) -> String {
    // ([^/@\[\]]+)(?:\[(\d+)\])?(?:@(\w+))?$
    let mut s = k;
    if let Some(at) = s.rfind('@') {
        if s[at + 1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s[at + 1..].is_empty() {
            s = &s[..at];
        }
    }
    let mut idx = String::new();
    if s.ends_with(']') {
        if let Some(b) = s.rfind('[') {
            if !s[b + 1..s.len() - 1].is_empty() && s[b + 1..s.len() - 1].bytes().all(|c| c.is_ascii_digit()) {
                idx = s[b + 1..s.len() - 1].to_string();
                s = &s[..b];
            }
        }
    }
    let name = s.rsplit(['/', '@', '[', ']']).next().unwrap_or("");
    if name.is_empty() {
        k.to_string()
    } else {
        format!("{name}{idx}")
    }
}

/// 表示の名前（名前が無ければキー）。
pub fn label_of(p: &Value) -> String {
    p["label"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| short_key(p["key"].as_str().unwrap_or("")))
}

/// その置き場に置いた表示項目（初期を先・足した物を後ろ。画面に並ぶ順）。
pub fn placed(place: &str, cx: &App) -> Vec<Value> {
    let pins: Vec<Value> = model(cx).read(cx).pins.iter().filter(|p| p["place"] == place).cloned().collect();
    let (a, b): (Vec<Value>, Vec<Value>) = pins.into_iter().partition(|p| is_ini(p["id"].as_str().unwrap_or(""), cx));
    a.into_iter().chain(b).collect()
}

/// 初期の項目を先、足した物を後ろに（それぞれの中の並びはそのまま）。足した物があれば前に区切り（sep）。
pub fn grouped<T>(
    list: Vec<T>,
    id_of: impl Fn(&T) -> String,
    mut one: impl FnMut(T) -> AnyElement,
    sep: impl FnOnce() -> AnyElement,
    cx: &App,
) -> Vec<AnyElement> {
    let (a, b): (Vec<T>, Vec<T>) = list.into_iter().partition(|x| is_ini(&id_of(x), cx));
    let mut out: Vec<AnyElement> = a.into_iter().map(&mut one).collect();
    if !b.is_empty() {
        out.push(sep());
    }
    out.extend(b.into_iter().map(one));
    out
}

/// 札の並びの区切り「足した物」。
pub fn sep_chip() -> AnyElement {
    div()
        .id("pinsep")
        .flex_none()
        .pl(u(7.))
        .ml(u(3.))
        .border_l(px(1.5))
        .border_dashed()
        .border_color(rgb(ink::SEP_LINE))
        .text_color(rgb(pal::WARN_INK))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .whitespace_nowrap()
        .tooltip(tip("この PC で足した表示項目"))
        .child("足した物")
        .into_any_element()
}

/// 表の行の区切り「足した物」。
pub fn sep_row() -> AnyElement {
    div()
        .id("pinseprow")
        .pt(u(5.))
        .px(u(4.))
        .border_t(px(1.5))
        .border_dashed()
        .border_color(rgb(ink::SEP_LINE))
        .text_color(rgb(pal::WARN_INK))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .tooltip(tip("この PC で足した表示項目"))
        .child("足した物")
        .into_any_element()
}

// ---------------------------------------------------------------- ドラッグ

/// 運んでいる表示項目と、落とす先の目安（どの札の前か後ろか）。
#[derive(Default)]
struct PinDrag {
    drag: Option<DragPin>,
    /// (置き場, 札の id, 後ろか, 札の場所)
    hint: Option<(String, String, bool, Bounds<Pixels>)>,
}
impl Global for PinDrag {}

fn drag_state(cx: &mut App) -> &mut PinDrag {
    if !cx.has_global::<PinDrag>() {
        cx.set_global(PinDrag::default());
    }
    cx.global_mut::<PinDrag>()
}

/// いま運んでいる表示項目（運んでいなければ None）。一覧の置き場をドラッグの間だけ出す などに使う。
pub fn dragging(cx: &App) -> Option<DragPin> {
    if !cx.has_active_drag() {
        return None;
    }
    cx.try_global::<PinDrag>().and_then(|d| d.drag.clone())
}

/// 札の前・後ろの印を出すか（運んでいる物を札 pid の前〈false〉・後ろ〈true〉に入れる）。
fn hint_at(place: &str, pid: &str, cx: &App) -> Option<bool> {
    dragging(cx)?;
    let h = cx.try_global::<PinDrag>()?.hint.as_ref()?;
    (h.0 == place && h.1 == pid).then_some(h.2)
}

/// ドラッグを始める（札・行・データ項目の行）。運ぶ物と、指の下の札。
pub fn drag_source<E: StatefulInteractiveElement>(e: E, d: DragPin) -> E {
    e.on_drag(d, |d: &DragPin, _, _, cx: &mut App| {
        drag_state(cx).drag = Some(d.clone());
        drag_state(cx).hint = None;
        let label: SharedString = d.label.clone().into();
        cx.new(|_| DragPreview(label))
    })
}

/// 置き場の札の上を通る間、前か後ろかを覚える（rows: 縦に並ぶ行なら上下で、札なら左右で決める）。
fn drop_hint<E: InteractiveElement>(e: E, place: &'static str, pid: String, rows: bool) -> E {
    e.on_drag_move::<DragPin>(move |ev, _, cx| {
        let (b, p) = (ev.bounds, ev.event.position);
        if !b.contains(&p) {
            return;
        }
        let after = if rows { p.y > b.center().y } else { p.x > b.center().x };
        drag_state(cx).hint = Some((place.to_string(), pid.clone(), after, b));
    })
}

/// 置き場（落とす先）にする。持って来ている間は緑、置けない物は受けない。
pub fn drop_target<E: InteractiveElement + StatefulInteractiveElement>(e: E, place: &'static str) -> E {
    e.drag_over::<DragPin>(move |s, d, _, _| if ok(&d.scope, place) { s.bg(rgb(pal::DROP)).border_color(rgb(pal::OK)) } else { s })
        .can_drop(move |v, _, _| v.downcast_ref::<DragPin>().is_some_and(|d| ok(&d.scope, place)))
        .on_drag_move::<DragPin>(move |ev, _, cx| {
            // 札の外（置き場の空いた所）では、前・後ろの目安を消す（末尾に置く）
            let p = ev.event.position;
            if ev.bounds.contains(&p) {
                let st = drag_state(cx);
                if st.hint.as_ref().is_some_and(|h| h.0 == place && !h.3.contains(&p)) {
                    st.hint = None;
                }
            }
        })
        .on_drop(move |d: &DragPin, window, cx| drop_pin(place, d.clone(), window, cx))
}

/// 置き場 place に落とした。札の上なら、その前（後ろ）へ入れる。
fn drop_pin(place: &'static str, d: DragPin, window: &mut Window, cx: &mut App) {
    let st = drag_state(cx);
    let hint = st.hint.take().filter(|h| h.0 == place && h.3.contains(&window.mouse_position()));
    st.drag = None;
    let order: Vec<String> = placed(place, cx).iter().filter_map(|p| p["id"].as_str().map(str::to_string)).collect();
    let before: Option<String> =
        hint.and_then(
            |(_, pid, after, _)| {
                if after {
                    order.iter().position(|x| *x == pid).and_then(|i| order.get(i + 1).cloned())
                } else {
                    Some(pid)
                }
            },
        );
    let msg = format!("「{}」に設定しました", place_name(place));
    match &d.pin_id {
        None => {
            let body = json!({"scope": d.scope, "file": d.file, "key": d.key, "label": d.label, "place": place, "before": before});
            pin_call("POST", "/api/pins".into(), body, Some(msg), cx);
        }
        Some(id) if before.as_deref() != Some(id.as_str()) => {
            let same = pin_of(id, cx).is_some_and(|p| p["place"] == place);
            let b = before.unwrap_or_default();
            let body = if same { json!({"before": b}) } else { json!({"place": place, "before": b}) };
            pin_call("PATCH", pin_path(id), body, Some(msg), cx);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- 変える（裏へ送り、表示を読み直す）

fn pin_path(id: &str) -> String {
    format!("/api/pins/{}", crate::api::q(&[("", id)]).trim_start_matches('='))
}

/// 表示項目を変える問い合わせを送り、済んだら読み直す（msg: 済んだときの下の状態の字）。
pub fn pin_call(method: &str, path: String, body: Value, msg: Option<String>, cx: &mut App) {
    let t = api(cx).send(cx, method, &path, body);
    let m = model(cx);
    cx.spawn(async move |cx| {
        let r = t.await;
        m.update(cx, |m, cx| match r {
            Err(e) => m.set_status(e, true, cx),
            Ok(_) => {
                after_pins(m, cx);
                if let Some(msg) = msg {
                    m.set_status(msg, false, cx);
                }
            }
        });
    })
    .detach();
}

/// 表示項目が変わった後: 表示項目・ロット情報・画像情報・画像の下の値（対応付け）を読み直す（木の一覧の行は PinsChanged で読み直す）。
pub fn after_pins(m: &mut LotModel, cx: &mut Context<LotModel>) {
    m.reload_pins(cx);
    if m.lot.is_some() {
        let gen = m.gen;
        m.load_imgmap(gen, cx);
    }
}

/// 外す（初期の項目なら、画面の真ん中の小窓で確かめてから）。
pub fn unpin(ids: Vec<String>, window: &mut Window, cx: &mut App) {
    let msg = None;
    confirm_unpin(ids.clone(), window, cx, move |_, cx| delete_pins(ids, msg, cx));
}

/// ids を順に外して読み直す。
pub fn delete_pins(ids: Vec<String>, msg: Option<String>, cx: &mut App) {
    let a = api(cx);
    let ts: Vec<_> = ids.iter().map(|id| a.send(cx, "DELETE", &pin_path(id), json!({}))).collect();
    let m = model(cx);
    cx.spawn(async move |cx| {
        let mut err = None;
        for t in ts {
            if let Err(e) = t.await {
                err = Some(e);
            }
        }
        m.update(cx, |m, cx| {
            after_pins(m, cx);
            match err {
                Some(e) => m.set_status(e, true, cx),
                None => {
                    if let Some(msg) = msg {
                        m.set_status(msg, false, cx)
                    }
                }
            }
        });
    })
    .detach();
}

/// 初期の項目を外す前に確かめる（足した物だけなら聞かずに go）。
pub fn confirm_unpin(ids: Vec<String>, window: &mut Window, cx: &mut App, go: impl FnOnce(&mut Window, &mut App) + 'static) {
    let ini: Vec<Value> = ids.iter().filter_map(|id| pin_of(id, cx)).filter(|p| is_ini(p["id"].as_str().unwrap_or(""), cx)).collect();
    if ini.is_empty() {
        go(window, cx);
        return;
    }
    let names: Vec<String> = ini.iter().map(label_of).collect();
    let whose = if model(cx).read(cx).ini["source"] == "developer" {
        format!("{}の項目", ini_name(cx))
    } else {
        "アプリ（開発者）が決めた初期の項目".into()
    };
    let pl = ini[0]["place"].as_str().unwrap_or("");
    let place = if place_name(pl).is_empty() { pl.to_string() } else { place_name(pl).to_string() };
    let c = Confirm {
        title: "⚠ 初期の表示項目を外しますか".into(),
        chips: names,
        body: format!("は{whose}です。外すと、この PC の「{place}」から消えます。"),
        sub: "戻すときは「⚙ 設定」の「表示設定を初期化」か、データ項目で置き直します。".into(),
        go_label: "外す".into(),
        danger: true,
        go: Some(Box::new(go)),
    };
    views(cx).data_items.update(cx, |d, cx| {
        d.confirm = Some(c);
        cx.notify();
    });
}

/// 「表示設定を初期化」（設定の「この PC」の札）。表示項目を初期値に戻す（いまの初期値を読み、確かめてから）。
pub fn reset_pins(_window: &mut Window, cx: &mut gpui::App) {
    let t = api(cx).get(cx, "/api/pins/default", String::new());
    let m = model(cx);
    let di = views(cx).data_items;
    cx.spawn(async move |cx| {
        if let Ok(ini) = t.await {
            m.update(cx, |m, _| m.ini = ini);
        }
        cx.update(|cx| {
            let name = ini_name(cx);
            let c = Confirm {
                title: "表示設定を初期化".into(),
                chips: vec![],
                body: format!("この PC の表示項目を、{name}に戻しますか？（足した物は消えます）"),
                sub: String::new(),
                go_label: "戻す".into(),
                danger: false,
                go: Some(Box::new(move |_, cx: &mut App| {
                    pin_call("POST", "/api/pins/reset".into(), json!({}), Some(format!("表示項目を{name}に戻しました")), cx)
                })),
            };
            di.update(cx, |d, cx| {
                d.confirm = Some(c);
                cx.notify();
            });
        });
    })
    .detach();
}

/// 名前と書式の小窓を開く（✎・ダブルクリック。at: 押した所）。
pub fn open_edit(pid: &str, at: Point<Pixels>, side: bool, window: &mut Window, cx: &mut App) {
    let pid = pid.to_string();
    views(cx).data_items.update(cx, |d, cx| d.open_edit(&pid, at, side, window, cx));
}

// ---------------------------------------------------------------- 札・行

/// 札（置き場 place の表示項目 pid）。value: 値も出す（サマリ・ロット情報など）。big: サマリの大きい札。
pub fn chip(pid: &str, label: &str, value: Option<String>, place: &'static str, big: bool, cx: &App) -> AnyElement {
    let full = pin_of(pid, cx);
    let ini = is_ini(pid, cx);
    let fmt = full.as_ref().and_then(|p| p["fmt"].as_str()).unwrap_or("").to_string();
    let times = full.as_ref().and_then(time_formats);
    let group: SharedString = format!("chip-{place}-{pid}").into();
    let id = pid.to_string();
    // Enter は、ダブルクリックと同じ（名前と書式の小窓）
    let (p1, list) = (id.clone(), place == "list");
    let edit = Spot::default().run(move |w, cx| {
        if let Some(at) = crate::keys::marked_at() {
            open_edit(&p1, at, list, w, cx);
        }
    });
    let mut c = div()
        .id(ElementId::Name(format!("chip-{place}-{pid}").into()))
        .key_spot(SharedString::from(format!("chip-{place}-{pid}")), edit)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(4.))
        .max_w_full()
        .px(u(if big { 6.5 } else { 6. }))
        .py(u(if big { 2. } else { 1. }))
        .text_size(u(if big { fs::MD } else { fs::SM }))
        .line_height(u(if big { 18. } else { 16. }))
        .whitespace_nowrap()
        .cursor_grab();
    c = if big {
        // サマリは枠なし（字の濃さで名前と値を分ける。指を乗せると枠が出て、つかめると分かる）
        c.px(u(7.))
            .py(px(0.))
            .line_height(u(20.))
            .rounded(u(4.))
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|s| s.border_color(rgb(ink::INI_LINE)).bg(rgb(pal::ACCBG)))
    } else if ini {
        c.rounded(u(5.)).border(px(1.5)).border_color(rgb(ink::INI_LINE)).bg(rgb(pal::PANE)).text_color(rgb(ink::INI_TXT))
    } else {
        c.rounded(u(12.)).border_1().border_color(rgb(pal::PIN_LINE)).bg(rgb(pal::PINBG))
    };
    match hint_at(place, pid, cx) {
        Some(false) => c = c.border_l_2().border_color(rgb(pal::ACC)),
        Some(true) => c = c.border_r_2().border_color(rgb(pal::ACC)),
        None => {}
    }
    if !fmt.is_empty() && times.is_none() {
        c = c.pl(u(9.)).child(div().absolute().left(px(2.)).top(px(2.)).size(px(5.)).rounded(px(3.)).bg(rgb(ink::FDOT)));
    }
    if !label.is_empty() {
        c = c.child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .when(!big, |d| d.font_weight(FontWeight::BOLD))
                .when(big, |d| d.text_size(u(fs::SM)))
                .text_color(rgb(if big && ini {
                    pal::PLAIN_INK
                } else if ini {
                    ink::INI_TXT
                } else {
                    pal::PIN
                }))
                .child(label.to_string()),
        );
    }
    if let Some(opts) = times {
        let cur = opts.iter().position(|o| o.0 == fmt).unwrap_or(0);
        let next = opts[(cur + 1) % opts.len()].0;
        let pid2 = id.clone();
        c = c.child(
            div()
                .id(ElementId::Name(format!("fm-{place}-{pid}").into()))
                .px(u(5.))
                .rounded(u(8.))
                .border_1()
                .border_color(rgb(pal::PIN_LINE))
                .bg(rgb(pal::PANE))
                .font_family(mono_font())
                .text_size(u(fs::XS))
                .text_color(rgb(pal::PIN))
                .line_height(u(14.))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(pal::PIN)))
                .tooltip(tip("表示書式を切り替え"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    pin_call("PATCH", pin_path(&pid2), json!({"fmt": next}), None, cx)
                })
                .child(opts[cur].1),
        );
    }
    if let Some(v) = value {
        let shown = if v.is_empty() { "—".to_string() } else { v.clone() };
        let text = div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .font_family(mono_font())
            .text_color(rgb(pal::TXT))
            .when(big, |d| d.font_weight(FontWeight::BOLD))
            .child(shown);
        c = c.child(lot_no_value(full.as_ref(), place, v, text));
    }
    let p2 = id.clone();
    c = c.tooltip(tip("ドラッグで並べ替え・移動／ダブルクリックで名前と書式")).on_click(move |e, w, cx| {
        if e.click_count() >= 2 {
            open_edit(&p2, e.position(), place == "list", w, cx);
        }
    });
    let scope = full.as_ref().and_then(|p| p["scope"].as_str()).unwrap_or("").to_string();
    let d = DragPin {
        file: full.as_ref().and_then(|p| p["file"].as_str()).unwrap_or("").into(),
        key: full.as_ref().and_then(|p| p["key"].as_str()).unwrap_or("").into(),
        scope,
        pin_id: Some(id.clone()),
        label: if label.is_empty() { id.clone() } else { label.to_string() },
    };
    // 角の丸いボタンは札の兄弟に置く（札の子にすると、札の枠の線が丸の上に描かれる）。サマリはロットの札の上端に
    // 接するので、切れない所まで下げる
    let (lift, left) = if big { (-4., -8.) } else { (-8., -6.) };
    div()
        .group(group.clone())
        .relative()
        .flex()
        .flex_none()
        .max_w_full()
        .child(drop_hint(drag_source(c, d), place, id.clone(), false))
        .child(edit_btn(&id, place, group.clone()).top(px(lift)).left(px(left)))
        .child(x_btn(pid, place, group).top(px(lift)).right(px(-6.)))
        .into_any_element()
}

/// 札・行に指を乗せたときだけ出る丸いボタン（group: 札・行の group）。置く所は呼ぶ側が決める。
fn hover_btn(id: String, mark: &'static str, ink: u32, group: SharedString) -> gpui::Stateful<Div> {
    div()
        .id(ElementId::Name(id.into()))
        .absolute()
        .size(px(15.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(ink))
        .bg(rgb(pal::PANE))
        .text_color(rgb(ink))
        .text_size(u(fs::XS))
        .cursor_pointer()
        .invisible()
        .group_hover(group, |s| s.visible())
        .child(mark)
}

/// ×（表示から外す）。
fn x_btn(pid: &str, place: &str, group: SharedString) -> gpui::Stateful<Div> {
    let id = pid.to_string();
    hover_btn(format!("x-{place}-{pid}"), "×", pal::NG, group).tooltip(tip("表示から外す")).on_click(move |_, w, cx| {
        cx.stop_propagation();
        unpin(vec![id.clone()], w, cx)
    })
}

/// ✎（名前と書式）。
fn edit_btn(pid: &str, place: &'static str, group: SharedString) -> gpui::Stateful<Div> {
    let id = pid.to_string();
    hover_btn(format!("pe-{place}-{pid}"), "✎", pal::ACC, group).tooltip(tip("名前と書式（ダブルクリックでも）")).on_click(
        move |e, w, cx| {
            cx.stop_propagation();
            open_edit(&id, e.position(), place == "list", w, cx)
        },
    )
}

/// 表の 1 行（画像情報・ロット情報）: 表示項目の行。place が None なら動かせない（拡大の窓の右の欄など）。num: 値を右寄せの等幅。
pub fn pin_row(pid: &str, label: &str, value: &str, num: Option<f64>, place: Option<&'static str>, right: bool, cx: &App) -> AnyElement {
    let ini = is_ini(pid, cx);
    let full = pin_of(pid, cx);
    let has_fmt = full.as_ref().is_some_and(|p| p["fmt"].as_str().is_some_and(|f| !f.is_empty()) && time_formats(p).is_none());
    let text = pin_text(pid, value, num, cx);
    let text = if text.is_empty() { "—".to_string() } else { text };
    let pl = place.unwrap_or("x");
    let group: SharedString = format!("row-{pl}-{pid}").into();
    let mut k = div()
        .relative()
        .flex_none()
        .w(relative_w())
        .pl(u(5.))
        .min_w_0()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(if ini { ink::INI_TXT } else { pal::PIN }))
        .border_l(px(3.))
        .border_color(rgb(if ini { ink::INI_LINE } else { ink::ADD_BAR }));
    if has_fmt {
        k = k.child(div().absolute().left(px(2.)).top(px(2.)).size(px(5.)).rounded(px(3.)).bg(rgb(ink::FDOT)));
    }
    let label = if label.is_empty() { "（無題）".to_string() } else { label.to_string() };
    k = k.child(label.clone());
    // 名前・値は省かずに折り返す（版 4.14 の table.kv td: overflow-wrap:anywhere・上に揃える）
    let v = div().flex_1().min_w_0().when(right, |d| d.text_right().font_family(mono_font())).child(lot_no_value(
        full.as_ref(),
        place.unwrap_or("x"),
        value.to_string(),
        div().child(text),
    ));
    let mut row = div()
        .id(ElementId::Name(format!("row-{pl}-{pid}").into()))
        .group(group.clone())
        .relative()
        .flex()
        .items_start()
        .gap(u(6.))
        .pr(u(4.))
        .py(u(2.))
        .border_b_1()
        .border_color(rgb(pal::LINE2))
        .text_size(u(fs::SM))
        .line_height(u(17.))
        .bg(rgb(if ini { pal::PANE } else { pal::PINBG }))
        .child(k)
        .child(v);
    let Some(place) = place else { return row.into_any_element() };
    match hint_at(place, pid, cx) {
        Some(false) => row = row.border_t_2().border_color(rgb(pal::ACC)),
        Some(true) => row = row.border_b_2().border_color(rgb(pal::ACC)),
        None => {}
    }
    let p2 = pid.to_string();
    row = row
        .child(
            div()
                .relative()
                .flex_none()
                .w(px(36.))
                .h(u(17.))
                .child(edit_btn(pid, place, group.clone()).top(px(1.)).left(px(2.)))
                .child(x_btn(pid, place, group).top(px(1.)).right(px(0.))),
        )
        .cursor_grab()
        .tooltip(tip("ドラッグで並べ替え・移動／ダブルクリックで名前と書式"))
        .on_click(move |e, w, cx| {
            if e.click_count() >= 2 {
                open_edit(&p2, e.position(), false, w, cx);
            }
        });
    let d = DragPin {
        file: full.as_ref().and_then(|p| p["file"].as_str()).unwrap_or("").into(),
        key: full.as_ref().and_then(|p| p["key"].as_str()).unwrap_or("").into(),
        scope: full.as_ref().and_then(|p| p["scope"].as_str()).unwrap_or("").into(),
        pin_id: Some(pid.to_string()),
        label,
    };
    drop_hint(drag_source(row, d), place, pid.to_string(), true).into_any_element()
}

/// 表の名前の欄の幅（46%。style.css の table.kv td.k）。
fn relative_w() -> gpui::DefiniteLength {
    gpui::relative(0.46)
}

/// 名前と値の 1 行（表示項目でない行: 設備・作業日時・画像 など）。
pub fn kv(k: impl Into<SharedString>, v: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(u(6.))
        .px(u(4.))
        .py(u(2.))
        .border_b_1()
        .border_color(rgb(pal::LINE2))
        .text_size(u(fs::SM))
        .line_height(u(17.))
        .child(div().flex_none().w(relative_w()).pl(u(4.)).text_color(rgb(pal::SUB)).child(k.into()))
        .child(div().flex_1().min_w_0().child(v))
}

/// その置き場の札（値なし。窓の外の枠とデータ項目の窓の表示先が使う）。
pub fn place_chips(place: &'static str, cx: &App) -> Vec<AnyElement> {
    let ps: Vec<Value> = model(cx).read(cx).pins.iter().filter(|p| p["place"] == place).cloned().collect();
    grouped(
        ps,
        |p| p["id"].as_str().unwrap_or("").to_string(),
        |p| chip(p["id"].as_str().unwrap_or(""), &label_of(&p), None, place, false, cx),
        sep_chip,
        cx,
    )
}

/// 表示先の欄（list・summary・card・image・lot・mapx・mapy）: 置いた札を並べ、DragPin を受ける。
/// 他の部（MAP の横・縦の欄など）もこれを置く。
pub fn place_zone(place: &'static str, cx: &mut gpui::App) -> gpui::AnyElement {
    let chips = place_chips(place, cx);
    let label = place_row(place).map(|p| p.5).unwrap_or(place);
    let z = drop_zone(label, false).id(ElementId::Name(format!("zone-{place}").into()));
    let z = if chips.is_empty() { z.child(crate::widgets::hint("ここへドラッグ")) } else { z.children(chips) };
    drop_target(z, place).into_any_element()
}

// ---------------------------------------------------------------- データ項目の窓（と、表示項目の小窓）

/// データ項目の窓（見出し帯の「☰ データ項目」・Ctrl+F）。表示項目の名前と書式の小窓・名前を付けて置く小窓・確かめる小窓もここが出す
/// （どの置き場の札からも開くので、画面のいちばん上に描く部に置く）。
pub struct DataItems {
    pub open: bool,
    /// 開いた直後（探す欄に字を入れられるようにする）
    was_open: bool,
    /// 左の分類（何番目）
    cat: usize,
    /// 押して選んだ行（file, key）
    pick: Option<(String, String)>,
    filter: Entity<gpui_component::input::InputState>,
    pub edit: Option<Edit>,
    pub named: Option<Named>,
    pub confirm: Option<Confirm>,
}

impl DataItems {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        use gpui_component::input::{InputEvent, InputState};
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("項目名・キー・値で探す（Ctrl+F）"));
        cx.subscribe(&filter, |me, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                me.pick = None;
                cx.notify();
            }
        })
        .detach();
        let m = model(cx);
        cx.subscribe(&m, |_, _, e: &crate::model::ModelEvent, cx| {
            use crate::model::ModelEvent as E;
            if matches!(e, E::PinsChanged | E::LotInfo | E::ImgInfo | E::LotOpened) {
                cx.notify();
            }
        })
        .detach();
        DataItems { open: false, was_open: false, cat: 0, pick: None, filter, edit: None, named: None, confirm: None }
    }
}

impl crate::views::Overlay for DataItems {
    fn is_open(&self) -> bool {
        self.open || self.edit.is_some() || self.named.is_some() || self.confirm.is_some()
    }
    /// いちばん上の小窓から閉じる（確かめる → 名前と書式 → 名前を付けて置く → 窓）。
    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm.take().is_none() && self.edit.take().is_none() && self.named.take().is_none() {
            self.open = false;
        }
        cx.notify();
    }
}

impl Render for DataItems {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.open && !self.was_open {
            // 開いたら探す欄に字を入れられるように（前の字は選んでおく）
            let f = self.filter.clone();
            cx.defer_in(window, move |_, window, cx| {
                f.update(cx, |s, cx| {
                    s.focus(window, cx);
                    s.select_all(window, cx);
                })
            });
        }
        self.was_open = self.open;
        let mut root = div().absolute().top_0().left_0().size_full();
        let mut any = false;
        if self.open {
            root = root.child(self.render_window(window, cx));
            any = true;
        }
        // 小窓は、押した札のある小窓（「画像表示▾」）より上に描く
        let pops = [self.render_named(window, cx), self.render_edit(window, cx), self.render_confirm(cx)];
        for e in pops.into_iter().flatten() {
            root = root.child(gpui::deferred(e).with_priority(3));
            any = true;
        }
        if !any {
            return div();
        }
        root
    }
}

/// 場面: 指を at の順に動かす（1 つずつ描いてから次へ。press: 初めの所で押したまま運ぶ）。
pub fn move_over(at: &[(f32, f32)], press: bool, w: &mut Window, cx: &mut App) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput};
    let mut steps = vec![];
    for (i, &(x, y)) in at.iter().enumerate() {
        let (position, modifiers) = (gpui::point(px(x), px(y)), Modifiers::default());
        let pressed_button = (press && i > 0).then_some(MouseButton::Left);
        steps.push(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button, modifiers }));
        if press && i == 0 {
            let button = MouseButton::Left;
            steps.push(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
        }
    }
    w.spawn(cx, async move |cx| {
        for e in steps {
            // 描き終わってから次の出来事を渡す（描く前は、指の下の部品がまだ無い）
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            let _ = cx.update(|w, cx| w.dispatch_event(e, cx));
        }
    })
    .detach();
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "data-items",
            run: |_, cx| {
                views(cx).data_items.update(cx, |d, cx| {
                    d.open = true;
                    cx.notify();
                })
            },
            settle_ms: 600,
        },
        Scene {
            name: "data-items-pick",
            run: |_, cx| {
                let first = model(cx).read(cx).img_info.as_ref().and_then(|d| d["detect"][0][0].as_str().map(str::to_string));
                views(cx).data_items.update(cx, |d, cx| {
                    d.open = true;
                    d.pick = first.map(|k| ("dat:DETECT_INFO".to_string(), k));
                    cx.notify();
                })
            },
            settle_ms: 600,
        },
        Scene {
            name: "pin-edit",
            run: |w, cx| {
                let pid = placed("card", cx).first().and_then(|p| p["id"].as_str().map(str::to_string));
                if let Some(pid) = pid {
                    open_edit(&pid, gpui::point(px(1180.), px(260.)), false, w, cx);
                }
            },
            settle_ms: 600,
        },
        // 札・行に指を乗せた（× と ✎ が出る）。札はロットの札（低い窓では名前の右、高い窓では 2 段目）
        Scene { name: "pins-hover", run: |w, cx| move_over(&[(90., 145.)], false, w, cx), settle_ms: 700 },
        Scene {
            name: "pins-hover-row",
            run: |w, cx| move_over(&[(f32::from(w.viewport_size().width) - 150., 206.)], false, w, cx),
            settle_ms: 700,
        },
        // 画像情報の項目を一覧へ運んでいる所（画像の下の項目の置き場が一覧の上に出る）
        Scene {
            name: "pins-drag",
            run: |w, cx| {
                let x = f32::from(w.viewport_size().width) - 320.;
                move_over(&[(x, 206.), (x - 12., 206.), (x - 300., 300.)], true, w, cx)
            },
            settle_ms: 1200,
        },
        Scene { name: "pin-reset", run: |w, cx| reset_pins(w, cx), settle_ms: 800 },
    ]
}

/// 撮影・試験用: 覚えた並び（データ項目の行の並び。srcOrder:<file>）。
fn src_order(file: &str, cx: &App) -> Option<Vec<String>> {
    pref::<Vec<String>>(cx, &format!("srcOrder:{file}"))
}

fn save_src_order(file: &str, keys: Vec<String>, cx: &mut App) {
    set_pref(cx, &format!("srcOrder:{file}"), keys);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_come_from_keys_like_before() {
        assert_eq!(auto_label("cond/COND01.xml/Root/幅[2]"), "幅2");
        assert_eq!(auto_label("a/b/width@unit"), "width");
        assert_eq!(auto_label("speed"), "speed");
        assert_eq!(short_key("a/b/c/d"), "c/d");
        assert_eq!(short_key("d"), "d");
    }

    #[test]
    fn places_take_only_their_kind() {
        assert!(ok("lot", "summary") && ok("image", "card") && ok("lot", "image") && ok("image", "image"));
        assert!(!ok("lot", "card") && !ok("image", "list") && !ok("lot", "mapx"));
    }

    #[test]
    fn pin_ids_are_escaped_in_the_path() {
        assert_eq!(pin_path("p_1"), "/api/pins/p_1");
        assert_eq!(pin_path("a b"), "/api/pins/a%20b");
    }
}
