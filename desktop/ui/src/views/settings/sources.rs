//! データ元の頁: 読み込むデータ（Parquet・SQLite）の登録と、その扱い（品質・実績）。だれでもこの PC の分を決められる。
//!
//! 左に登録の並び、右に選んだ登録の中身。変えるたびに、いまその場所で当たるファイルを右に出す（保存する前に確かめられる）。
//! 設備ごとに分かれた数十のファイルは「フォルダの中を名前の決まりで」1 つにまとめて登録し、工程のまとまりで階層にする。

use super::*;
use crate::keys::{KeySpot, Spot};
use crate::widgets::{btn_mini, btn_off, check_label, flag, seg, seg_btn, select_box, select_field, select_opt, Tone};
use dt_core::quality::source::Role;
use gpui::{PathPromptOptions, Subscription};
use gpui_component::input::InputEvent;
use std::collections::HashMap;

/// 打ち終えてから確かめるまで
const CHECK_MS: u64 = 500;
/// 「列」の説明（扱いが品質のとき・実績のとき）
const AUTO: &str = "「自動」のままで、名前と中身から見分けます";
const AUTO_WORK: &str = "「自動」のままで見分けます。画像検査のロットNo と枝番だけが違うときは、枝番の落ちる字数を選びます";
/// 列の役（鍵・名前・説明）
const COLS: [(&str, &str, &str); 7] = [
    ("lot", "ロット番号", "画像検査のロットNo と突き合わせる列"),
    ("insp_no", "検査番号", "画像検査の検査番号と突き合わせる列"),
    ("material", "材質", "画像検査の材質と突き合わせる列"),
    ("temper", "調質", "画像検査の調質と突き合わせる列"),
    ("start", "作業開始", "履歴の順と並びに使う日時"),
    ("end", "作業終了", "無くてもよい"),
    ("equip", "設備", "1 つのファイルに全設備が入っているとき"),
];

#[derive(Default)]
pub(super) struct Srcs {
    list: Vec<Value>,
    /// 読んだまま（変えたかを比べる）
    saved: Vec<Value>,
    sel: usize,
    /// 選んでいる登録に当たるファイル（/api/sources/check）
    check: Option<Value>,
    checking: bool,
    gen: u64,
    inputs: HashMap<String, (Entity<InputState>, Subscription)>,
    pub(super) menu: Option<String>,
    /// 全 PC の初期値にもする
    shared: bool,
    err: Option<String>,
}

/// 保存する形（答えに足されている、当たったファイルの様子を除く）
fn bare(v: &Value) -> Value {
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        for k in ["parts", "others", "found", "error", "sample", "many"] {
            o.remove(k);
        }
    }
    v
}

/// 扱いの札（品質: 琥珀・実績: 青。字も必ず出す）
fn role_flag(r: Role) -> Div {
    match r {
        Role::Quality => flag("品質", Tone::Warn),
        Role::Work => flag("実績", Tone::Info),
    }
}

impl SettingsWindow {
    /// 「データ元」の頁を開く（ロット表の帯から）
    pub fn open_sources(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        self.shown = true;
        self.load_me(cx);
        self.show(Page::Sources, cx);
    }

    pub(super) fn load_sources(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).send_long(cx, "GET", "/api/sources", Value::Null);
        cx.spawn(async move |this, cx| {
            let v = t.await;
            let _ = this.update(cx, |me, cx| {
                match v {
                    Ok(v) => {
                        let list = v["sources"].as_array().cloned().unwrap_or_default();
                        me.src.saved = list.iter().map(bare).collect();
                        me.src.sel = me.src.sel.min(list.len().saturating_sub(1));
                        me.src.list = list;
                        me.src.err = None;
                        me.src.inputs.clear();
                        me.src_check(0, cx);
                    }
                    Err(e) => me.src.err = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 撮影: 実績の登録を選ぶ
    pub(super) fn demo_sources(&mut self, cx: &mut Context<Self>) {
        self.src_pick(1, cx);
    }

    fn cur(&self) -> Value {
        self.src.list.get(self.src.sel).cloned().unwrap_or_default()
    }

    fn src_dirty(&self) -> bool {
        self.src_unsaved() > 0
    }

    /// 保存していない登録の数（足した・外した・直した）
    pub(super) fn src_unsaved(&self) -> usize {
        let (now, was) = (&self.src.list, &self.src.saved);
        now.len().abs_diff(was.len()) + now.iter().zip(was).filter(|(x, y)| bare(x) != **y).count()
    }

    fn src_pick(&mut self, i: usize, cx: &mut Context<Self>) {
        self.src.sel = i;
        self.src.menu = None;
        self.src.inputs.clear();
        self.src.check = None;
        self.src_check(0, cx);
    }

    /// 選んでいる登録の項目を変え、当たるファイルを確かめ直す
    fn src_set(&mut self, k: &str, v: Value, wait: u64, cx: &mut Context<Self>) {
        let i = self.src.sel;
        if let Some(x) = self.src.list.get_mut(i) {
            if x[k] == v {
                return;
            }
            // 名前の決まりを打ち直す途中で空になっても、「1 つのファイル」に切り替えない
            if k == "pattern" && x["many"].is_null() {
                x["many"] = json!(true);
            }
            x[k] = v;
        }
        self.src_check(wait, cx);
    }

    fn src_check(&mut self, wait: u64, cx: &mut Context<Self>) {
        self.src.gen += 1;
        self.src.checking = true;
        cx.notify();
        let gen = self.src.gen;
        let a = api(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            let Ok(Some(body)) = this.update(cx, |me, _| (me.src.gen == gen).then(|| json!({"source": bare(&me.cur())}))) else { return };
            let v = cx.update(|cx| a.send_long(cx, "POST", "/api/sources/check", body)).await;
            let _ = this.update(cx, |me, cx| {
                if me.src.gen != gen {
                    return;
                }
                me.src.checking = false;
                me.src.check = Some(v.unwrap_or_else(|e| json!({"error": e})));
                cx.notify();
            });
        })
        .detach();
    }

    fn src_save(&mut self, cx: &mut Context<Self>) {
        if let Some(x) = self.src.list.iter().find(|x| x["many"] == true && s(&x["pattern"]).trim().is_empty()) {
            self.src.err = Some(format!("「{}」の名前の決まりを入れてください（例: 実績_*）", s(&x["name"])));
            cx.notify();
            return;
        }
        let list: Vec<Value> = self.src.list.iter().map(bare).collect();
        let t = api(cx).send_long(cx, "POST", "/api/sources", json!({"sources": list, "shared": self.src.shared}));
        self.src_after(t, "データ元を保存しました", cx);
    }

    /// 保存・初期値に戻した後: 言葉を出し、一覧と履歴を読み直す
    fn src_after(&mut self, t: Task<Res<Value>>, msg: &'static str, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                match r {
                    Ok(_) => {
                        me.src.err = None;
                        Self::say(msg, false, cx);
                        me.load_sources(cx);
                        let v = views(cx);
                        for t in [v.quality, v.work, v.lot_table] {
                            t.update(cx, |t, cx| t.sources_changed(cx));
                        }
                    }
                    Err(e) => me.src.err = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn src_add(&mut self, cx: &mut Context<Self>) {
        let role = if self.src.list.iter().any(|x| x["role"] == "work") { "quality" } else { "work" };
        let groups = if role == "work" { dt_core::quality::source::default_groups() } else { vec![] };
        self.src.list.push(json!({"key": "", "name": "新しいデータ元", "role": role, "place": "", "pattern": "", "groups": groups}));
        self.src_pick(self.src.list.len() - 1, cx);
    }

    /// 打つ欄（選んでいる登録の項目 k。まとまりは `g:<番号>:name`・`g:<番号>:equips`）
    fn src_input(&mut self, k: &str, init: String, ph: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.src.inputs.contains_key(k) {
            let ph = ph.to_string();
            let e = cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(init));
            let key = k.to_string();
            let sub = cx.subscribe(&e, move |me: &mut Self, s, ev: &InputEvent, cx| {
                if !matches!(ev, InputEvent::Change) {
                    return;
                }
                let v = s.read(cx).value().to_string();
                match key.strip_prefix("g:").and_then(|r| r.split_once(':')) {
                    Some((i, f)) => {
                        let mut g = me.cur()["groups"].clone();
                        if let Some(x) = i.parse::<usize>().ok().and_then(|i| g.get_mut(i)) {
                            x[f] = json!(v);
                        }
                        me.src_set("groups", g, CHECK_MS, cx);
                    }
                    None => me.src_set(&key, json!(v), CHECK_MS, cx),
                }
            });
            self.src.inputs.insert(k.to_string(), (e, sub));
        }
        div().flex_1().min_w_0().child(crate::widgets::field(&self.src.inputs[k].0, Input::new(&self.src.inputs[k].0)))
    }

    fn src_browse(&mut self, folder: bool, cx: &mut Context<Self>) {
        let rx =
            cx.prompt_for_paths(PathPromptOptions { files: !folder, directories: folder, multiple: false, prompt: Some("選ぶ".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(p))) = rx.await else { return };
            let _ = this.update(cx, |me, cx| {
                if let Some(p) = p.first() {
                    me.src.inputs.remove("place");
                    me.src_set("place", json!(p.to_string_lossy()), 0, cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ 描く

    pub(super) fn sources_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.src.list.is_empty() && self.src.err.is_none() {
            return sub("読んでいます…").into_any_element();
        }
        let list = self.src_list(cx);
        let form = self.src_form(window, cx);
        // 右は「いま当たるファイル」（登録の中身が長くても、直しながら確かめられる）
        let narrow = window.viewport_size().width < px(1400.);
        let side = div().flex().flex_col().flex_none().gap(u(12.)).w(u(if narrow { 330. } else { 400. })).child(self.src_found());
        div().flex().items_start().gap(u(16.)).child(list.w(u(if narrow { 180. } else { 220. }))).child(form).child(side).into_any_element()
    }

    fn src_list(&mut self, cx: &mut Context<Self>) -> Div {
        let rows: Vec<_> = self
            .src
            .list
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let on = i == self.src.sel;
                let x2 = if on { self.src.check.as_ref().unwrap_or(x) } else { x };
                let n = x2["parts"].as_u64().unwrap_or(0);
                let bad = x2["error"].is_string();
                div()
                    .id(("srcRow", i))
                    .key_spot(("srcRow", i), Spot::default().on(on).follow())
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .px(u(12.))
                    .py(u(10.))
                    .rounded(u(8.))
                    .border_1()
                    .border_color(rgb(if on { pal::ACC } else { pal::LINE }))
                    .when(on, |d| d.bg(rgb(pal::ACCBG)))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(pal::ACC)))
                    .on_click(cx.listener(move |me, _, _, cx| me.src_pick(i, cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .child(role_flag(Role::of(&s(&x["role"]))))
                            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::BOLD).child(s(&x["name"]))),
                    )
                    .child(div().text_size(u(fs::SM)).text_color(rgb(if bad { pal::NG } else { pal::SUB })).child(if bad {
                        "⚠ 届きません".to_string()
                    } else {
                        format!("{n} ファイル")
                    }))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(u(8.))
            .children(rows)
            .child(btn("srcAdd", "＋ データ元を足す").justify_center().on_click(cx.listener(|me, _, _, cx| me.src_add(cx))))
            .child(self.src_drop(cx))
    }

    /// 項目 1 つ（名前・控え・欄）
    fn src_row(name: &str, help: &str, field: impl IntoElement) -> Div {
        div()
            .flex()
            .items_start()
            .gap(u(12.))
            .child(
                div().flex().flex_col().flex_none().w(u(104.)).pt(u(4.)).child(div().font_weight(FontWeight::BOLD).child(name.to_string())),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(u(4.))
                    .child(field)
                    .when(!help.is_empty(), |d| d.child(sub(help.to_string()).text_size(u(fs::SM)))),
            )
    }

    fn src_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let x = self.cur();
        let role = Role::of(&s(&x["role"]));
        let pattern = s(&x["pattern"]);
        let many = x["many"].as_bool().unwrap_or(!pattern.is_empty());
        let rb = |id: &'static str, name: &'static str, v: Role, cx: &mut Context<Self>| {
            seg_btn(id, name, role == v).on_click(cx.listener(move |me, _, _, cx| me.src_set("role", json!(v), 0, cx)))
        };
        let role_seg =
            div().flex().child(seg().child(rb("srcQ", "品質", Role::Quality, cx).border_l_0()).child(rb("srcW", "実績", Role::Work, cx)));
        let role_help = match role {
            Role::Quality => "「品質異常」の一覧に出します",
            Role::Work => "「作業実績」の一覧に出し、ロットごとの設備の履歴（通った設備での絞り込み・傾向）にも使います",
        };
        let mb = |id: &'static str, name: &'static str, v: bool, cx: &mut Context<Self>| {
            seg_btn(id, name, many == v).on_click(cx.listener(move |me, _, _, cx| {
                me.src.inputs.remove("pattern");
                if let Some(x) = me.src.list.get_mut(me.src.sel) {
                    x["many"] = json!(v);
                }
                me.src_set("pattern", json!(if v { "実績_*" } else { "" }), 0, cx)
            }))
        };
        let many_seg =
            div().flex().child(seg().child(mb("srcMany", "フォルダの中を、名前の決まりでまとめて", true, cx).border_l_0()).child(mb(
                "srcOne",
                "1 つのファイル",
                false,
                cx,
            )));
        let name = self.src_input("name", s(&x["name"]), "例: 作業実績", window, cx);
        let place = self.src_input(
            "place",
            s(&x["place"]),
            if many { r"\\サーバー\フォルダ" } else { r"\\サーバー\フォルダ\ファイル.parquet" },
            window,
            cx,
        );
        let place = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(place)
            .child(btn("srcBrowse", "選ぶ…").on_click(cx.listener(move |me, _, _, cx| me.src_browse(many, cx))));
        let mut d = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(u(12.))
            .child(Self::src_row("扱い", role_help, role_seg))
            .child(Self::src_row("名前", "", name))
            .child(Self::src_row("登録のしかた", "", many_seg))
            .child(Self::src_row(if many { "フォルダ" } else { "ファイル" }, "", place));
        if many {
            let p = self.src_input("pattern", pattern, "実績_*", window, cx);
            d = d.child(Self::src_row(
                "名前の決まり",
                "* の所が設備の名前になります（例: 実績_* → 実績_CM1.parquet は CM1）。Parquet と SQLite の両方を読み、両方あれば Parquet を使います",
                p,
            ));
            d = d.child(Self::src_row(
                "工程のまとまり",
                "設備は、書いた字・* で当てます（、で幾つでも）。当たらない設備は、頭の字が同じ物どうしでまとまります",
                self.src_groups(window, cx),
            ));
        }
        d.child(Self::src_row("列", if self.cur()["role"] == "work" { AUTO_WORK } else { AUTO }, self.src_cols(window, cx)))
    }

    fn src_groups(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let gs = self.cur()["groups"].as_array().cloned().unwrap_or_default();
        let found = self.src.check.as_ref().map(|c| c["found"].clone()).unwrap_or_default();
        let mut d = div().flex().flex_col().gap(u(5.));
        let n = gs.len();
        for (i, g) in gs.iter().enumerate() {
            let a = self.src_input(&format!("g:{i}:name"), s(&g["name"]), "工程の名前", window, cx);
            let b = self.src_input(&format!("g:{i}:equips"), s(&g["equips"]), "CM1、CM2 や CM*", window, cx);
            let hit = found
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["name"] == g["name"])
                .map_or(0, |f| f["equips"].as_array().map_or(0, Vec::len));
            let mv = |id: &'static str, t: &'static str, to: Option<usize>, cx: &mut Context<Self>| {
                let ok = to.is_some_and(|t| t < n);
                let b = if ok { btn_mini((id, i), t) } else { btn_off((id, i), t).px(u(6.)).py(u(1.)).text_size(u(fs::SM)) };
                b.when(ok, |b| {
                    b.on_click(cx.listener(move |me, _, _, cx| {
                        let mut g = me.cur()["groups"].as_array().cloned().unwrap_or_default();
                        g.swap(i, to.unwrap_or(i));
                        me.src.inputs.retain(|k, _| !k.starts_with("g:"));
                        me.src_set("groups", json!(g), 0, cx);
                    }))
                })
            };
            d = d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_none().w(u(112.)).flex().child(a))
                    .child(b)
                    .child(
                        div()
                            .flex_none()
                            .w(u(36.))
                            .text_right()
                            .text_size(u(fs::SM))
                            .text_color(rgb(if hit == 0 { pal::NG } else { pal::SUB }))
                            .child(format!("{hit} 台")),
                    )
                    .child(mv("srcUp", "↑", i.checked_sub(1), cx).tooltip(tip("前の工程へ")))
                    .child(mv("srcDown", "↓", Some(i + 1), cx).tooltip(tip("後の工程へ")))
                    .child(btn_mini(("srcDel", i), "×").tooltip(tip("このまとまりを外す")).on_click(cx.listener(move |me, _, _, cx| {
                        let mut g = me.cur()["groups"].as_array().cloned().unwrap_or_default();
                        g.remove(i);
                        me.src.inputs.retain(|k, _| !k.starts_with("g:"));
                        me.src_set("groups", json!(g), 0, cx);
                    }))),
            );
        }
        let auto: Vec<Value> = found.as_array().cloned().unwrap_or_default();
        d.child(
            div()
                .flex()
                .gap(u(8.))
                .child(btn_mini("srcGAdd", "＋ 工程を足す").on_click(cx.listener(|me, _, _, cx| {
                    let mut g = me.cur()["groups"].as_array().cloned().unwrap_or_default();
                    g.push(json!({"name": "", "equips": ""}));
                    me.src_set("groups", json!(g), CHECK_MS, cx);
                })))
                .when(gs.is_empty() && auto.len() > 1, |d| {
                    d.child(
                        btn_mini("srcGAuto", "いまのまとまりから作る")
                            .tooltip(tip("右に出ている自動のまとまりを書き出します。名前と並びを直して使えます"))
                            .on_click(cx.listener(move |me, _, _, cx| {
                                let g: Vec<Value> = auto
                                    .iter()
                                    .map(|f| {
                                        let es: Vec<String> = f["equips"].as_array().into_iter().flatten().map(|e| s(&e["name"])).collect();
                                        json!({"name": f["name"], "equips": es.join("、")})
                                    })
                                    .collect();
                                me.src_set("groups", json!(g), 0, cx);
                            })),
                    )
                }),
        )
    }

    fn src_cols(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let x = self.cur();
        let work = x["role"] == "work";
        let sample = self.src.check.as_ref().map(|c| c["sample"].clone()).unwrap_or_default();
        let columns: Vec<String> = sample["columns"].as_array().into_iter().flatten().map(s).collect();
        let boxes: Vec<_> = COLS
            .iter()
            .filter(|c| work || c.0 == "lot")
            .map(|&(k, name, help)| {
                let auto = s(&sample[k]);
                let auto = if auto.is_empty() || !s(&x[k]).is_empty() { "自動".to_string() } else { format!("自動（{auto}）") };
                let mut opts = vec![(auto, json!(""))];
                opts.extend(columns.iter().map(|c| (c.clone(), json!(c))));
                // 枝番の付き方が検査と違うときのため、実績のロット番号は合わせる字の数も決められる
                let tail = if work && k == "lot" {
                    // 実例をその字数で切って見せる（枝番が落ちる所が見て分かる）。実例の長さまで（枝番が画像検査の側だけに付くとき）
                    let no: Vec<char> = s(&sample["lotNo"]).chars().collect();
                    let (cur, most) = (x["lot_chars"].as_u64().unwrap_or(0) as usize, if no.is_empty() { 16 } else { no.len() });
                    let mut chars = vec![("全部の字で合わせる".to_string(), json!(0))];
                    chars.extend((1..=40).filter(|&n| (4..=most).contains(&n) || n == cur).map(|n| {
                        let eg: String = no.iter().take(n).collect();
                        (if eg.is_empty() { format!("先頭の {n} 文字") } else { format!("先頭の {n} 文字（{eg}）") }, json!(n))
                    }));
                    self.src_select("lot_chars", chars, 180., window, cx).into_any_element()
                } else {
                    sub(help).text_size(u(fs::SM)).truncate().into_any_element()
                };
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(div().flex_none().w(u(76.)).child(name))
                    .child(self.src_select(k, opts, 250., window, cx))
                    .child(tail)
            })
            .collect();
        div().flex().flex_col().gap(u(5.)).children(boxes)
    }

    /// 登録の項目 k を、決まった値から選ぶ欄（opts … 見せる字と値。どれでもなければ値をそのまま見せる）
    fn src_select(
        &self,
        k: &'static str,
        opts: Vec<(String, Value)>,
        w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let cur = self.cur()[k].clone();
        let open = self.src.menu.as_deref() == Some(k);
        let shown = opts.iter().find(|o| o.1 == cur).map_or_else(|| s(&cur), |o| o.0.clone());
        let list = opts.into_iter().enumerate().map(|(i, (label, v))| {
            select_opt(SharedString::from(format!("srcC:{k}:{i}")), label, v == cur).on_click(cx.listener(move |me, _, _, cx| {
                me.src.menu = None;
                me.src_set(k, v.clone(), 0, cx);
            }))
        });
        let list = list.collect();
        let me = cx.entity();
        select_field(
            window,
            select_box(SharedString::from(format!("srcCol:{k}")), shown, w, open).on_click(cx.listener(move |me, _, _, cx| {
                me.src.menu = (!open).then(|| k.to_string());
                cx.notify();
            })),
            open,
            SharedString::from(format!("srcColL:{k}")),
            w,
            list,
            move |_, cx| {
                me.update(cx, |me, cx| {
                    me.src.menu = None;
                    cx.notify();
                })
            },
        )
    }

    /// いま当たるファイル（工程のまとまりごと）
    fn src_found(&self) -> Div {
        let c = self.src.check.clone().unwrap_or_default();
        let groups = c["found"].as_array().cloned().unwrap_or_default();
        let others: Vec<String> = c["others"].as_array().into_iter().flatten().map(s).collect();
        let n = c["parts"].as_u64().unwrap_or(0);
        let mut d = card().bg(rgb(pal::SURFACE_2)).child(
            sec(if self.src.checking { "確かめています…".to_string() } else { format!("いま当たるファイル {n}") })
                .children((!self.src.checking && n > 0).then(|| flag("読めます", Tone::Ok))),
        );
        if let Some(e) = c["error"].as_str() {
            d = d.child(err_text(e.to_string()));
        }
        for g in &groups {
            let es: Vec<Value> = g["equips"].as_array().cloned().unwrap_or_default();
            d = d.child(
                div()
                    .flex()
                    .items_start()
                    .gap(u(8.))
                    .py(u(3.))
                    .border_t_1()
                    .border_color(rgb(pal::LINE2))
                    .child(div().flex_none().w(u(92.)).text_size(u(fs::SM)).font_weight(FontWeight::BOLD).child(s(&g["name"])))
                    .child(div().flex().flex_wrap().flex_1().min_w_0().gap(u(4.)).children(es.iter().enumerate().map(|(i, e)| {
                        let size = e["size"].as_u64().unwrap_or(0) as f64 / 1024. / 1024.;
                        div()
                            .px(u(7.))
                            .py(u(1.))
                            .rounded(u(4.))
                            .border_1()
                            .border_color(rgb(pal::LINE))
                            .bg(rgb(pal::PANE))
                            .text_size(u(fs::SM))
                            .child(s(&e["name"]))
                            .id(SharedString::from(format!("srcF:{}:{i}", s(&g["name"]))))
                            .key_spot(SharedString::from(format!("srcF:{}:{i}", s(&g["name"]))), Spot::default())
                            .tooltip(tip(format!("{}（{size:.1} MB）", s(&e["file"]))))
                    }))),
            );
        }
        if !others.is_empty() {
            let head: Vec<String> = others.iter().take(6).cloned().collect();
            let rest = if others.len() > 6 { format!(" ほか {}", others.len() - 6) } else { String::new() };
            d = d.child(sub(format!("決まりに当たらないファイル {}: {}{rest}", others.len(), head.join("・"))).text_size(u(fs::SM)));
        }
        d
    }

    /// 保存の帯（窓の下の端。頁を送っても、まだ保存していないことと「保存」が見える）
    pub(super) fn src_foot(&mut self, cx: &mut Context<Self>) -> Div {
        let dirty = self.src_dirty();
        let dev = self.developer();
        let shared = self.src.shared;
        let save = if dirty || shared {
            btn_primary("srcSave", "保存").on_click(cx.listener(|me, _, _, cx| me.src_save(cx)))
        } else {
            btn_off("srcSave", "保存")
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .px(u(22.))
            .py(u(8.))
            .rounded_br(u(12.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::SURFACE_2))
            .child(save)
            .when(dirty, |d| {
                d.child(btn("srcUndo", "変更をやめる").on_click(cx.listener(|me, _, _, cx| me.load_sources(cx))))
                    .child(div().text_color(rgb(pal::WARN_INK)).child("まだ保存していません"))
            })
            .when(dev, |d| {
                d.child(check_label("srcShared", shared, "全 PC の初期値にもする").on_click(cx.listener(|me, _, _, cx| {
                    me.src.shared = !me.src.shared;
                    cx.notify();
                })))
            })
            .children(self.src.err.clone().map(err_text))
    }

    /// 外す・初期値に戻す（保存とは離して置く）
    fn src_drop(&mut self, cx: &mut Context<Self>) -> Div {
        let one = self.src.list.len() > 1;
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .mt(u(12.))
            .pt(u(12.))
            .border_t_1()
            .border_color(rgb(pal::LINE2))
            .when(one, |d| {
                d.child(btn("srcRemove", "選んだ登録を外す").justify_center().on_click(cx.listener(|me, _, _, cx| {
                    let i = me.src.sel;
                    me.src.list.remove(i);
                    me.src_pick(i.saturating_sub(1), cx);
                })))
            })
            .child(
                btn("srcReset", "全部を初期値に戻す")
                    .justify_center()
                    .tooltip(tip("この PC で決めた登録を捨て、初期値に戻します"))
                    .on_click(cx.listener(|me, _, _, cx| {
                        let t = api(cx).send(cx, "POST", "/api/sources/reset", json!({}));
                        me.src_after(t, "データ元を初期値に戻しました", cx);
                    })),
            )
    }
}
