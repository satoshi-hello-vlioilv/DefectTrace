//! 表示項目の小窓: 名前と書式（✎・ダブルクリック）・名前を付けて置く・確かめる（初期の項目を外す・表示設定を初期化）。
//!
//! 名前と書式の形は 3 回の案出しと別のエージェントの採点で決めた（M: program/tools/proposals/2026-11-10-num-format*）。どの置き場の札・行でも
//! 同じ小窓: 名前・書式（よく使う形に見本の値・自由に）。形を押せばその場で決まり、「元に戻す」で開いたときの書式に戻る。
//! 数値の書式は Excel と同じ書式コード（ロット表の列と同じ numfmt）。裏は書式を当てる前の数（num）を返す。

use super::{label_of, pin_call, pin_of, pin_path, place_short, time_formats, DataItems, PLACES};
use crate::keys::{KeySpot, Spot};
use crate::model::model;
use crate::numfmt;
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn, btn_primary, close_x, tip};
use dt_core::text::repeat_all;
use gpui::prelude::*;
use gpui::{
    div, px, rgb, rgba, AnyElement, App, AppContext, Context, ElementId, Entity, FontWeight, Pixels, Point, SharedString, Subscription,
    Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::json;

/// 数の書式のよく使う形（"" は自動〈今までの表示〉）。
const NUM_PRESETS: [&str; 8] = ["", "0", "0.0", "0.00", "0.000", "#,##0", "#,##0.0", "0.0%"];

/// 名前と書式の小窓の状態。
pub struct Edit {
    pub id: String,
    /// 開いたときの書式（元に戻す）
    orig: String,
    msg: String,
    at: Point<Pixels>,
    /// 左の欄の札（小窓を右へ出す。直している札の値を隠さない）
    side: bool,
    name: Entity<InputState>,
    free: Entity<InputState>,
    prev: String,
    prev_err: bool,
    _subs: Vec<Subscription>,
}

/// 名前を付けて置く小窓の状態。
pub struct Named {
    scope: String,
    file: String,
    key: String,
    val: String,
    place: String,
    /// 繰り返し項目（[n]）をまとめて表示（[*]）
    all: bool,
    at: Point<Pixels>,
    label: Entity<InputState>,
}

/// 確かめる小窓（初期の項目を外す・表示設定を初期化）。
pub struct Confirm {
    pub title: String,
    /// 名前の札（外す項目）
    pub chips: Vec<String>,
    pub body: String,
    pub sub: String,
    pub go_label: String,
    /// 消す操作（赤いボタン）
    pub danger: bool,
    pub go: Option<GoFn>,
}

/// 確かめの「する」ボタンで行う事。
pub type GoFn = Box<dyn FnOnce(&mut Window, &mut App)>;

/// 表示項目の、いま出している値と書式を当てる前の数（ロットの値・選んだ画像の値。見本に使う）。
fn pin_now(pid: &str, cx: &App) -> (String, Option<f64>) {
    let m = model(cx).read(cx);
    let lot = m.lot_info.as_ref().and_then(|d| d["pinned"].as_array()).into_iter().flatten();
    let img = m
        .img_info
        .as_ref()
        .into_iter()
        .flat_map(|d| d["card"].as_array().into_iter().flatten().chain(d["pinned"].as_array().into_iter().flatten()));
    lot.chain(img)
        .find(|v| v["id"] == pid)
        .map(|x| (x["value"].as_str().map(str::to_string).unwrap_or_else(|| x["value"].to_string()), x["num"].as_f64()))
        .unwrap_or_default()
}

/// 小窓の外枠（白・青灰の線・影）。
fn pop_box() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(u(8.))
        .px(u(12.))
        .py(u(10.))
        .bg(rgb(pal::PANE))
        .border_1()
        .border_color(rgb(0x9fb3cc))
        .rounded(u(8.))
        .shadow_lg()
        .text_size(u(fs::MD))
}

impl DataItems {
    /// 名前と書式の小窓を開く（at: 押した所。side: 左の欄の札〈右へ出す〉）。
    pub fn open_edit(&mut self, pid: &str, at: Point<Pixels>, side: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = pin_of(pid, cx) else { return };
        let orig = p["fmt"].as_str().unwrap_or("").to_string();
        let label = p["label"].as_str().unwrap_or("").to_string();
        let free_v = if NUM_PRESETS.contains(&orig.as_str()) { String::new() } else { orig.clone() };
        let name = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(label, window, cx);
            s
        });
        let free = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("例 0.000");
            s.set_value(free_v, window, cx);
            s
        });
        let subs = vec![
            cx.subscribe_in(&name, window, |me, st, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let v = st.read(cx).value().to_string();
                    me.edit_name(v, cx);
                }
            }),
            cx.subscribe_in(&free, window, |me, st, e: &InputEvent, _, cx| {
                let v = st.read(cx).value().trim().to_string();
                match e {
                    InputEvent::Change => me.edit_preview(&v, cx),
                    InputEvent::PressEnter { .. } if v.is_empty() || numfmt::check(&v).is_empty() => me.edit_apply(v, cx),
                    _ => {}
                }
            }),
        ];
        self.edit = Some(Edit {
            id: pid.to_string(),
            orig,
            msg: String::new(),
            at,
            side,
            name: name.clone(),
            free,
            prev: String::new(),
            prev_err: false,
            _subs: subs,
        });
        cx.defer_in(window, move |_, window, cx| name.update(cx, |s, cx| s.focus(window, cx)));
        cx.notify();
    }

    fn edit_preview(&mut self, v: &str, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_mut() else { return };
        let (_, num) = pin_now(&e.id, cx);
        let w = if v.is_empty() { vec![] } else { numfmt::check(v) };
        e.prev_err = !w.is_empty();
        e.prev = if v.is_empty() {
            String::new()
        } else if let Some(w) = w.first() {
            w.clone()
        } else if let Some(n) = num {
            format!("→ {}（Enter で決める）", numfmt::text(n, v))
        } else {
            "Enter で決める".into()
        };
        cx.notify();
    }

    /// 書式を決める（その場で裏へ送る）。
    fn edit_apply(&mut self, fmt: String, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_mut() else { return };
        let Some(p) = pin_of(&e.id, cx) else { return };
        let (_, num) = pin_now(&e.id, cx);
        let sample = match num {
            Some(n) if time_formats(&p).is_none() && !fmt.is_empty() => format!("・{}", numfmt::text(n, &fmt)),
            _ => String::new(),
        };
        e.msg = format!("✓ 決めました（{}{sample}）", if fmt.is_empty() { "自動" } else { &fmt });
        pin_call("PATCH", pin_path(&e.id), json!({"fmt": fmt}), None, cx);
        cx.notify();
    }

    /// 名前を変える（Enter・欄を離れたとき。変わっていなければ何もしない）。
    fn edit_name(&mut self, v: String, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_mut() else { return };
        let Some(p) = pin_of(&e.id, cx) else { return };
        let v = v.trim().to_string();
        if v == p["label"].as_str().unwrap_or("") {
            return;
        }
        e.msg = "✓ 名前を変えました".into();
        pin_call("PATCH", pin_path(&e.id), json!({"label": v}), None, cx);
        cx.notify();
    }

    pub(super) fn render_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let e = self.edit.as_ref()?;
        let Some(p) = pin_of(&e.id, cx) else {
            self.edit = None;
            return None;
        };
        let times = time_formats(&p);
        let cur = p["fmt"].as_str().unwrap_or("").to_string();
        let (now_v, now_n) = pin_now(&e.id, cx);
        let sample = |f: &str| -> String {
            match now_n {
                Some(n) if times.is_none() => {
                    if f.is_empty() {
                        now_v.clone()
                    } else {
                        numfmt::text(n, f)
                    }
                }
                _ => String::new(),
            }
        };
        let opts: Vec<(String, String, String)> = match times {
            Some(t) => t.iter().map(|(k, l)| (k.to_string(), l.to_string(), String::new())).collect(),
            None => {
                NUM_PRESETS.iter().map(|k| (k.to_string(), if k.is_empty() { "自動".into() } else { k.to_string() }, sample(k))).collect()
            }
        };
        let on = |k: &str| match times {
            Some(t) => (if cur.is_empty() { t[0].0 } else { cur.as_str() }) == k,
            None => cur == k,
        };
        let grid = div().grid().grid_cols(2).gap(px(3.)).children(opts.into_iter().enumerate().map(|(i, (k, l, v))| {
            let sel = on(&k);
            div()
                .id(ElementId::Name(format!("pefmt-{i}").into()))
                .key_spot(ElementId::Name(format!("pefmt-{i}").into()), Spot::default().on(sel))
                .flex()
                .justify_between()
                .gap(u(8.))
                .px(u(8.))
                .py(u(3.))
                .rounded(u(4.))
                .border_1()
                .font_family(mono_font())
                .text_size(u(12.5))
                .cursor_pointer()
                .map(|d| {
                    if sel {
                        d.bg(rgb(pal::ACCBG)).border_color(rgb(pal::ACC)).text_color(rgb(pal::ACC)).font_weight(FontWeight::BOLD)
                    } else {
                        d.border_color(rgb(pal::LINE2)).hover(|s| s.border_color(rgb(pal::ACC)))
                    }
                })
                .on_click(cx.listener(move |me, _, _, cx| me.edit_apply(k.clone(), cx)))
                .child(div().whitespace_nowrap().child(l))
                .child(div().min_w_0().overflow_hidden().text_ellipsis().text_color(rgb(if sel { pal::ACC } else { pal::SUB })).child(v))
        }));
        let row = |label: &'static str, input: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(div().flex_none().w(u(42.)).text_color(rgb(pal::SUB)).text_size(u(fs::SM)).child(label))
                .child(div().flex_1().min_w_0().child(input))
        };
        let undo_off = cur == e.orig;
        let orig = e.orig.clone();
        let (w, h) = (330.0, if times.is_some() { 200.0 } else { 330.0 });
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let (ax, ay) = (f32::from(e.at.x), f32::from(e.at.y));
        let (mut x, mut y) = if e.side { (ax + 12.0, ay - 12.0) } else { (ax - 40.0, ay + 14.0) };
        if !e.side && y + h > vh - 8.0 {
            y = ay - h - 14.0;
        }
        x = x.min(vw - w - 8.0).max(8.0);
        y = y.min(vh - h - 8.0).max(8.0);
        let bx = pop_box()
            .id("pe-pop")
            .occlude()
            .child(crate::keys::modal_closing("pe-pop", {
                let me = cx.entity().downgrade();
                move |_, cx| {
                    let _ = me.update(cx, |me, cx| {
                        me.edit = None;
                        cx.notify();
                    });
                }
            }))
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .on_mouse_down_out(cx.listener(|me, _, _, cx| {
                me.edit = None;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(pal::ACC))
                            .child(label_of(&p)),
                    )
                    .child(
                        div()
                            .text_size(u(fs::SM))
                            .text_color(rgb(pal::SUB))
                            .whitespace_nowrap()
                            .child(place_short(p["place"].as_str().unwrap_or(""))),
                    )
                    .child(div().flex_1())
                    .child(close_x("pe-x").on_click(cx.listener(|me, _, _, cx| {
                        me.edit = None;
                        cx.notify();
                    }))),
            )
            .child(row("名前", crate::widgets::field(&e.name, Input::new(&e.name)).into_any_element()))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(8.))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("書式")
                    .child(
                        div()
                            .font_weight(FontWeight::NORMAL)
                            .font_family(mono_font())
                            .child(format!("いま {}", if cur.is_empty() { "自動（今までの表示）" } else { &cur })),
                    ),
            )
            .child(grid)
            .when(times.is_none(), |d| {
                d.child(
                    row("自由に", crate::widgets::field(&e.free, Input::new(&e.free)).into_any_element())
                        .id("pe-free")
                        .tooltip(tip("Excel と同じ書式コード（例 0.000・#,##0・0.0%）。Enter で決める")),
                )
                .child(
                    div()
                        .ml(u(50.))
                        .mt(u(-4.))
                        .min_h(u(16.))
                        .text_size(u(12.5))
                        .map(|d| if e.prev_err { d.text_color(rgb(pal::NG)) } else { d.text_color(rgb(pal::SUB)).font_family(mono_font()) })
                        .child(e.prev.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .pt(u(6.))
                    .border_t_1()
                    .border_color(rgb(pal::LINE2))
                    .child(div().flex_1().min_w_0().text_size(u(fs::SM)).text_color(rgb(pal::OK)).child(e.msg.clone()))
                    .child(btn("pe-undo", "元に戻す").text_size(u(fs::SM)).when(undo_off, |b| b.opacity(0.45).cursor_default()).on_click(
                        cx.listener(move |me, _, _, cx| {
                            if !undo_off {
                                me.edit_apply(orig.clone(), cx)
                            }
                        }),
                    )),
            );
        Some(bx.into_any_element())
    }

    /// 名前を付けて置く小窓を開く（データ項目の窓の「名前を付けて置く…」。at: 押した所）。
    pub(super) fn open_named(
        &mut self,
        r: (String, String, String, String, String),
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (scope, file, key, val, name) = r;
        let place = PLACES.iter().find(|p| super::ok(&scope, p.0)).map(|p| p.0).unwrap_or("image").to_string();
        let label = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(name, window, cx);
            s
        });
        let l2 = label.clone();
        cx.defer_in(window, move |_, window, cx| {
            l2.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            })
        });
        self.named = Some(Named { scope, file, key, val, place, all: false, at, label });
        cx.notify();
    }

    fn named_submit(&mut self, cx: &mut Context<Self>) {
        let Some(n) = self.named.take() else { return };
        let key = if n.all { repeat_all(&n.key) } else { n.key.clone() };
        let label = n.label.read(cx).value().trim().to_string();
        pin_call(
            "POST",
            "/api/pins".into(),
            json!({"scope": n.scope, "file": n.file, "key": key, "label": label, "named": true, "place": n.place}),
            None,
            cx,
        );
        cx.notify();
    }

    pub(super) fn render_named(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.named.as_ref()?;
        let w = 280.0;
        let vp = window.viewport_size();
        let x = (f32::from(n.at.x) - w).min(f32::from(vp.width) - w - 8.0).max(8.0);
        let y = (f32::from(n.at.y) - 10.0).min(f32::from(vp.height) - 260.0).max(8.0);
        let lab = |t: &'static str| div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(t);
        let places = div().flex().flex_wrap().gap(u(4.)).children(PLACES.iter().filter(|p| super::ok(&n.scope, p.0)).map(|p| {
            let (pl, on) = (p.0, n.place == p.0);
            crate::widgets::seg_btn(ElementId::Name(format!("np-{pl}").into()), p.1, on)
                .border_1()
                .rounded(u(4.))
                .text_size(u(fs::SM))
                .on_click(cx.listener(move |me, _, _, cx| {
                    if let Some(n) = me.named.as_mut() {
                        n.place = pl.into();
                    }
                    cx.notify();
                }))
        }));
        let repeat = has_index(&n.key);
        let all = n.all;
        let bx = pop_box()
            .id("pin-pop")
            .occlude()
            .child(crate::keys::modal_closing("pin-pop", {
                let me = cx.entity().downgrade();
                move |_, cx| {
                    let _ = me.update(cx, |me, cx| {
                        me.named = None;
                        cx.notify();
                    });
                }
            }))
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .gap(u(6.))
            .on_mouse_down_out(cx.listener(|me, _, _, cx| {
                me.named = None;
                cx.notify();
            }))
            .child(
                div()
                    .p(u(4.))
                    .rounded(u(4.))
                    .bg(rgb(pal::LINE2))
                    .font_family(mono_font())
                    .text_size(u(fs::XS))
                    .child(format!("{} : {}", n.file, n.key))
                    .child(format!("= {}", n.val)),
            )
            .child(lab("表示名"))
            .child(crate::widgets::field(&n.label, Input::new(&n.label)))
            .child(lab("表示先"))
            .child(places)
            .when(repeat, |d| {
                d.child(crate::widgets::check_label("pin-all", all, "繰り返し項目をまとめて表示").text_size(u(fs::SM)).on_click(
                    cx.listener(|me, _, _, cx| {
                        if let Some(n) = me.named.as_mut() {
                            n.all = !n.all;
                        }
                        cx.notify();
                    }),
                ))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(u(6.))
                    .child(btn("pin-cancel", "取消").on_click(cx.listener(|me, _, _, cx| {
                        me.named = None;
                        cx.notify();
                    })))
                    .child(btn_primary("pin-add", "追加").on_click(cx.listener(|me, _, _, cx| me.named_submit(cx)))),
            );
        Some(bx.into_any_element())
    }

    /// 確かめる小窓（画面の真ん中。外を押す・Esc・やめるで閉じる）。
    pub(super) fn render_confirm(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.as_ref()?;
        let cancel = cx.listener(|me, _, _, cx| {
            me.confirm = None;
            cx.notify();
        });
        let go = cx.listener(|me, _, window, cx| {
            if let Some(mut c) = me.confirm.take() {
                if let Some(f) = c.go.take() {
                    cx.defer_in(window, move |_, w, cx| f(w, cx));
                }
            }
            cx.notify();
        });
        let chips = c.chips.iter().map(|n| {
            div()
                .flex_none()
                .px(u(8.))
                .rounded(u(5.))
                .border(px(1.5))
                .border_color(rgb(super::ink::INI_LINE))
                .bg(rgb(pal::PANE))
                .text_color(rgb(super::ink::INI_TXT))
                .font_weight(FontWeight::BOLD)
                .child(n.clone())
        });
        let dlg = div()
            .id("pin-warn-dlg")
            .occlude()
            .child(crate::keys::modal_closing("pin-warn", {
                let me = cx.entity().downgrade();
                move |_, cx| {
                    let _ = me.update(cx, |me, cx| {
                        me.confirm = None;
                        cx.notify();
                    });
                }
            }))
            .w(u(460.))
            .px(u(20.))
            .py(u(18.))
            .bg(rgb(pal::PANE))
            .rounded(u(10.))
            .shadow_lg()
            .text_size(u(fs::MD))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().mb(u(8.)).text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(c.title.clone()))
            .child(div().flex().flex_wrap().items_center().gap(u(4.)).my(u(6.)).line_height(u(21.)).children(chips).child(c.body.clone()))
            .when(!c.sub.is_empty(), |d| d.child(div().my(u(6.)).text_color(rgb(pal::SUB)).child(c.sub.clone())))
            .child(div().flex().justify_end().gap(u(8.)).mt(u(14.)).child(btn("pw-no", "やめる").on_click(cancel)).child(if c.danger {
                btn("pw-go", SharedString::from(c.go_label.clone()))
                    .bg(rgb(pal::NG))
                    .border_color(rgb(pal::NG))
                    .text_color(rgb(pal::PANE))
                    .on_click(go)
            } else {
                btn_primary("pw-go", SharedString::from(c.go_label.clone())).on_click(go)
            }));
        Some(
            div()
                .id("pin-warn")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0f172a59))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|me, _, _, cx| {
                        me.confirm = None;
                        cx.notify();
                    }),
                )
                .child(dlg)
                .into_any_element(),
        )
    }
}

/// キーに繰り返しの番号（[n]）があるか。
fn has_index(k: &str) -> bool {
    for (i, c) in k.char_indices() {
        if c == '[' {
            let rest = &k[i + 1..];
            let n = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            if n > 0 && rest[n..].starts_with(']') {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_with_an_index_are_repeated() {
        assert!(has_index("Root/幅[2]/値") && !has_index("Root/幅[x]"));
    }
}
