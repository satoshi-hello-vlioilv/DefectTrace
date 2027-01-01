//! ロットの確認の印（未確認・確認済・要注意）と、画像の所見の状態。この PC だけに残す（中身は dt_core::marks）。
//!
//! 木・見出し・画像のカード・画像情報・ロット表が同じ物を見る。変わったら `cx.observe(&marks(cx), …)` で描き直す。
//! 所見の欄（NoteBox）は画像情報と拡大の窓が 1 つずつ持つ。

use crate::api::{api, Outbox, Res};
use crate::model::{model, Lot, ModelEvent};
use crate::theme::{fs, pal, u};
use crate::widgets::{flag, tip, Tone};
use dt_core::marks::{self as core, NOTE_MAX, UNSEEN};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, App, Context, ElementId, Entity, FontWeight, Global, Stateful, Subscription, Window};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::{json, Value};

/// 印と所見の全部（/api/marks の答えそのまま）。
#[derive(Default)]
pub struct Marks {
    v: Value,
    out: Outbox,
}

#[derive(Clone)]
struct Handle(Entity<Marks>);
impl Global for Handle {}

pub fn install(cx: &mut App) {
    let e = cx.new(|_| Marks::default());
    cx.set_global(Handle(e.clone()));
    let t = api(cx).get(cx, "/api/marks", String::new());
    cx.spawn(async move |cx| {
        let r = t.await;
        e.update(cx, |me, cx| me.take(r, cx));
    })
    .detach();
}

pub fn marks(cx: &App) -> Entity<Marks> {
    cx.global::<Handle>().0.clone()
}

/// ロットの鍵（設備とフォルダの名前。つなぎ方〈ドライブ・\\server〉が違っても同じロットになる）。
pub fn id_of(l: &Lot) -> String {
    core::id(&l.eq, &l.name)
}

impl Marks {
    fn write(&mut self, path: &'static str, body: Value, cx: &mut Context<Self>) {
        Outbox::post(self, |me| &mut me.out, (path, body), |me, _, r, cx| me.take(r, cx), cx);
    }

    fn take(&mut self, r: Res<Value>, cx: &mut Context<Self>) {
        match r {
            Ok(v) => self.v = v,
            Err(e) => model(cx).update(cx, |m, cx| m.set_status(format!("印・所見を残せません: {e}"), true, cx)),
        }
        cx.notify();
    }

    /// 印（"ok"・"warn"・空＝未確認）
    pub fn state(&self, id: &str) -> &str {
        self.v["lots"][id]["state"].as_str().unwrap_or("")
    }

    /// 所見のある画像の数
    pub fn note_count(&self, id: &str) -> usize {
        self.v["notes"][id].as_object().map_or(0, |o| o.len())
    }

    pub fn note(&self, id: &str, g: &str, key: &str) -> &str {
        self.v["notes"][id][format!("{g}|{key}")]["text"].as_str().unwrap_or("")
    }

    pub fn set_state(&mut self, id: String, state: &str, cx: &mut Context<Self>) {
        self.write("/api/marks/lot", json!({"ids": [id], "state": state}), cx);
    }

    pub fn set_note(&mut self, id: &str, g: &str, key: &str, text: &str, cx: &mut Context<Self>) {
        self.write("/api/marks/note", json!({"id": id, "g": g, "key": key, "text": text}), cx);
    }
}

// ---------------------------------------------------------------- 見せ方（どこでも同じ形）

/// 印の選び 1 つ: (鍵, 記号, 名前, 塗りの色)。
pub const CHOICES: [(&str, &str, &str, u32); 3] =
    [("", "○", UNSEEN, pal::META), ("ok", "✓", "確認済", pal::OK), ("warn", "⚠", "要注意", pal::WARN_INK)];

/// 木の行の頭の判が入る幅（木の字下げの余白に置くので、行の字は 1 つも減らない）。
pub const STAMP_W: f32 = 34.0;

/// その判が実際に取る幅（字 1 つ 11.5 と、縁と余白 6。出さなければ 0）。ほかの判と並べる行で、要る分だけ余白を取るのに使う。
pub fn stamp_w(state: &str, fresh: bool, notes: usize) -> f32 {
    let n = (matches!(state, "ok" | "warn") || fresh) as usize + (notes > 0) as usize;
    if n == 0 {
        0.0
    } else {
        11.5 * n as f32 + 6.0
    }
}

/// 木の行の頭の判（1 字）。新＝まだ開いていない新着・済＝確認済・注＝要注意・空＝未確認。所見のある画像があれば ✎ を添える。
/// 自分で付けた印があれば、新着でも印の方を出す。
/// 記号の ✓ は使わない（行の右の「✓」は、多量が無いことを示す別の印）。
pub fn stamp(id: impl Into<ElementId>, state: &str, fresh: bool, notes: usize) -> Stateful<gpui::Div> {
    let one = match (state, fresh) {
        ("ok", _) => Some(("済", Tone::Ok, "確認済")),
        ("warn", _) => Some(("注", Tone::Warn, "要注意")),
        (_, true) => Some(("新", Tone::Info, "新しく来たロット（まだ開いていません）")),
        _ if notes > 0 => Some(("", Tone::Warn, UNSEEN)),
        _ => None,
    };
    let pen = if notes > 0 { "✎" } else { "" };
    let more = if notes > 0 { format!("・所見のある画像 {notes} 枚") } else { String::new() };
    div()
        .id(id)
        .flex()
        .flex_none()
        .justify_end()
        .w(u(STAMP_W))
        .when_some(one, |d, (t, tone, why)| d.tooltip(tip(format!("{why}{more}"))).child(flag(format!("{pen}{t}"), tone).px(u(2.))))
}

/// 印の切り替えの字。
#[derive(Clone, Copy, PartialEq)]
pub enum Names {
    /// 全部の言葉（選んでも字と幅が変わらない）
    Full,
    /// 選んでいる物だけ全部の言葉、ほかは木の凡例と同じ 1 字（未・済・注）
    Short,
}

/// 開いているロットの印の切り替え。tight: 狭い所は余白を詰める。
pub fn state_seg(id: &'static str, names: Names, tight: bool, cx: &App) -> Option<AnyElement> {
    let lot = model(cx).read(cx).lot.clone()?;
    let key = id_of(&lot);
    let now = marks(cx).read(cx).state(&key).to_string();
    Some(
        crate::widgets::seg()
            .children(CHOICES.iter().zip(["未", "済", "注"]).enumerate().map(|(i, (&(st, mk, name, color), short))| {
                let on = now == st;
                let key = key.clone();
                crate::widgets::seg_btn(
                    ElementId::Name(format!("{id}-{st}").into()),
                    format!("{mk} {}", if on || names == Names::Full { name } else { short }),
                    on,
                )
                .px(u(match (tight, names) {
                    (true, _) => 3.,
                    (_, Names::Full) => 4.,
                    _ => 5.,
                }))
                .py(u(2.))
                .text_size(u(fs::SM))
                .when(i == 0, |d| d.border_l_0())
                .when(on, |d| d.bg(rgb(color)).font_weight(FontWeight::BOLD))
                .tooltip(tip(format!("このロットを「{name}」にする（印はこの PC だけに残ります）")))
                .on_click(move |_, _, cx| marks(cx).update(cx, |m, cx| m.set_state(key.clone(), st, cx)))
            }))
            .into_any_element(),
    )
}

/// 所見のある画像のカードの札（✎ と、入るだけの字。全部は指を乗せて見る）。
pub fn note_tag(g: &str, key: &str, cx: &App) -> Option<Stateful<gpui::Div>> {
    let lot = model(cx).read(cx).lot.clone()?;
    let t = marks(cx).read(cx).note(&id_of(&lot), g, key).to_string();
    if t.is_empty() {
        return None;
    }
    Some(
        div()
            .id(ElementId::Name(format!("note-{key}").into()))
            .max_w_full()
            .px(u(5.))
            .rounded(u(3.))
            .bg(rgb(pal::AMBER_SOFT))
            .border_1()
            .border_color(rgb(pal::AMBER))
            .text_color(rgb(pal::AMBER_INK))
            .text_size(u(fs::XS))
            .line_height(u(17.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .tooltip(tip(format!("所見: {t}")))
            .child(format!("✎ {t}")),
    )
}

// ---------------------------------------------------------------- 所見の欄

/// 所見の欄（選んでいる画像に、ひとこと）。Enter・欄の外を押す・ほかの画像へ送る で残る。
pub struct NoteBox {
    input: Entity<InputState>,
    /// 出している画像（ロットの鍵・まとまり・cab/name）と、書けた字
    at: Option<(String, String, String)>,
    saved: String,
    _subs: Vec<Subscription>,
}

impl NoteBox {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("所見をひとこと（Enter で残す）"));
        let subs = vec![
            cx.subscribe(&input, |me, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    me.commit(cx);
                }
            }),
            cx.subscribe_in(&model(cx), window, |me, _, e: &ModelEvent, w, cx| {
                if matches!(e, ModelEvent::Selected | ModelEvent::LotOpened | ModelEvent::ShownChanged | ModelEvent::ItemsChanged) {
                    me.sync(w, cx);
                }
            }),
            cx.observe_in(&marks(cx), window, |me, _, w, cx| me.sync(w, cx)),
        ];
        let mut me = NoteBox { input, at: None, saved: String::new(), _subs: subs };
        me.sync(window, cx);
        me
    }

    /// 書きかけがあれば残す。
    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some((id, g, key)) = self.at.clone() else { return };
        let text: String = self.input.read(cx).value().trim().chars().take(NOTE_MAX).collect();
        if text != self.saved {
            marks(cx).update(cx, |m, cx| m.set_note(&id, &g, &key, &text, cx));
        }
    }

    /// 選んだ画像の所見に合わせる（別の画像へ移る前に、書きかけを残す）。
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let at = m.lot.as_ref().zip(m.current()).map(|(l, it)| (id_of(l), it.g.clone(), it.mkey()));
        let moved = at != self.at;
        if moved {
            self.commit(cx);
            self.at = at;
        }
        let now = self.at.as_ref().map(|(id, g, k)| marks(cx).read(cx).note(id, g, k).to_string()).unwrap_or_default();
        // 同じ画像で書きかけなら、手元の字を残す（ほかの所の知らせで消さない・書けなかったときも残す）
        let typed = self.input.read(cx).value().trim().to_string();
        let was = std::mem::replace(&mut self.saved, now.clone());
        if moved || (now != was && typed == was) {
            self.input.update(cx, |s, cx| s.set_value(now, window, cx));
        }
        cx.notify();
    }
}

impl Render for NoteBox {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().when(self.at.is_some(), |d| {
            d.flex()
                .items_center()
                .gap(u(6.))
                .my(u(4.))
                .child(
                    div()
                        .id("noteLab")
                        .flex_none()
                        .text_size(u(fs::SM))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(pal::AMBER_INK))
                        .tooltip(tip("この画像の所見。カード・印刷・貼り付ける絵にも出ます（この PC だけに残ります）"))
                        .child("✎ 所見"),
                )
                .child(div().relative().flex_1().min_w_0().child(Input::new(&self.input)).child(crate::keys::typing(&self.input)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answer_of_the_core() {
        let m = Marks {
            v: json!({"lots": {"LS3|a": {"state": "ok"}}, "notes": {"LS3|a": {"img|0000/1.bmp": {"text": "穴"}}}}),
            ..Default::default()
        };
        assert_eq!((m.state("LS3|a"), m.state("LS3|b")), ("ok", ""));
        assert_eq!((m.note("LS3|a", "img", "0000/1.bmp"), m.note("LS3|a", "fm_img", "0000/1.bmp")), ("穴", ""));
        assert_eq!((m.note_count("LS3|a"), m.note_count("LS3|b")), (1, 0));
    }

    #[test]
    fn names_are_the_same_as_the_core() {
        for (k, _, name, _) in CHOICES {
            assert_eq!(name, core::label(k));
        }
    }
}
