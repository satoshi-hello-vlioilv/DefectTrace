//! 画像一覧（中央）・画像のまとまりのタブと列の数・読み込みの帯（版 4.14 の app.js の renderGrid・fillCard・fitThumbs・renderTabs・renderLoad）。
//!
//! 数万枚でも画面を止めない: 一覧は行（CAB の見出し・読込中の枠・カードの段）の並びにし、見えている行だけを描く（virtual_list）。
//! 行の高さは描く前に決まっている（`row_h`。描いて測らない）ので、送りの棒は開いた時から最後の画像までの長さになり、送っても
//! 縮小画像ができても変わらない。名前がまだ分からない CAB は、見込んだ枚数（`expected`）の枠を並べて場所を取る。
//! 縮小画像は描いた行のカードの分だけを読み、覚えておく（古い物から捨てる。通り過ぎた行の読みは止める）。行は画像の並び・絞り・列の数が変わったときだけ作り直し、
//! 同じなら作り直さない（読み込み中の 0.4 秒ごとの知らせで一覧を揺らさない）。
//!
//! 選ぶ: クリック＝1 枚・Ctrl＋クリック＝足す／外す・Shift＋クリック＝範囲。選んだ 1 枚（model の cur）が画像情報・MAP・拡大の窓の画像。
//! カードはドラッグで仕分けのグループへ運べる（選んだ物が複数なら、選んだ全部）。ダブルクリックで拡大の窓。

mod band;
mod card;
pub mod fit;
mod sort;

pub use band::LoadBand;
pub use sort::Sort;

use crate::clip;
use crate::keys::Dir;
use crate::model::{key_of, model, Item, ModelEvent, View};
use crate::prefs::{pref, set_pref};
use crate::theme::{fs, mono_font, pal, u, ui_font};
use crate::views::{classify, once, pairs, report, views, DragImages, DragPreview, Scene};
use crate::widgets::{btn, btn_primary, empty, measure, seg, seg_btn, select_field, select_opt, tip, Face, Ruler};
use gpui::prelude::*;
use gpui::{
    canvas, div, point, px, rgb, size, AnyElement, App, ClickEvent, Context, FontWeight, Hsla, Image, Pixels, SharedString, Size,
    Subscription, Task, TextRun, Window,
};
use gpui_component::{v_virtual_list, VirtualListScrollHandle};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// 選びの帯が一覧の下を覆う高さ（一覧の最後の段を帯の上まで送れるよう、下に空ける。棒の長さを変えないよう、帯が無いときも空ける）。
const SELECT_BAR_ROOM: f32 = 56.0;

/// 見出しの行の高さ（上のすき間を含む）・段の上のすき間。
const HEAD_H: f32 = 31.0;
const ROW_GAP: f32 = 8.0;

/// 覚えておく縮小画像の数（超えたら古い物から捨てる）。
const THUMB_KEEP: usize = 3000;

/// 一覧の行。
#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// CAB（フォルダ）の見出し: 名前・状態の字（8枚・読込中・失敗）・状態・失敗の訳
    Head { label: String, text: String, state: CabState, why: Option<String> },
    /// グループ順（仕分け）の群の見出し: 記号・色・名前・枚数・CAB ごとの内訳（版 4.14 の class-view.js の gsep）
    Group { mark: SharedString, color: Hsla, name: SharedString, n: usize, cabs: String },
    /// 名前がまだ分からない（読めなかった）CAB の枠 n 個の 1 段
    Wait { text: String, n: usize },
    /// カードの 1 段（画像の番号）
    Cards(Vec<usize>),
}

impl Row {
    /// CAB・グループの見出しか
    fn is_head(&self) -> bool {
        matches!(self, Row::Head { .. } | Row::Group { .. })
    }
}

/// 名前がこれより長く読み終わらなければ、枚数を見込んで送りの棒を出す（ふつうはこれより早く読み終わり、棒は初めから本当の長さで出る）。
const NAMES_WAIT: Duration = Duration::from_millis(1500);

/// 行の中身が何か（行を作り直しても、見ていた所へ戻るため）。
#[derive(Clone, Debug)]
struct Spot {
    /// CAB の順（グループ順のときは群の順）
    band: usize,
    /// CAB の中で何枚目からの段か（見出しは −1）
    nth: isize,
    /// 段の最初の画像（cab・name）
    first: Option<(String, String)>,
}

impl Spot {
    fn head(band: usize) -> Spot {
        Spot { band, nth: -1, first: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CabState {
    Run,
    Done,
    Error,
}

/// 縮小画像の覚えの鍵（ロットを開いた回・まとまり・塊・名前）。
fn thumb_key(it: &Item, gen: u64) -> String {
    format!("{gen}/{}/{}/{}", it.g, it.cab, it.name)
}

enum Thumb {
    Loading(#[allow(dead_code)] Task<()>),
    Ready(Arc<Image>),
    Failed,
}

/// 画像一覧（中央）
pub struct GridView {
    scroll: VirtualListScrollHandle,
    rows: Rc<Vec<Row>>,
    spots: Vec<Spot>,
    /// 行の高さ・行の上端（描く前に決まる）
    sizes: Rc<Vec<Size<Pixels>>>,
    tops: Vec<f32>,
    /// カードの下に取る欠陥の項目の数（対応付けの前は、出す予定の数）
    lines: usize,
    /// 名前の分かった CAB がまだ無く、長さを見込めない（棒を出さない）
    unknown: bool,
    /// 名前の読み取りが長引いたときに、まだの CAB へ見込む枚数（ロットを開いている間は変えない）
    guess: Option<usize>,
    /// 画像の番号 → 行（並べていない画像は無い）
    row_of: HashMap<usize, usize>,
    /// 並べた順の画像の番号（Shift の範囲選び）
    order: Vec<usize>,
    /// 行を作り直す
    /// 並べ直した後に、選んでいる画像を見せる
    show_cur: bool,
    /// 並びを替えたと自分で知らせた（送りはそのまま。替えたら先頭〈いちばん大きい物など〉から見せる）
    own_order: bool,
    dirty: bool,
    /// 一覧の幅（描いた後に測る）
    width: f32,
    /// 見出しの行で、名前と内訳に使える幅（内訳が入らなければ短くする）と、字の幅の物差し
    head_w: Rc<std::cell::Cell<f32>>,
    ruler: Ruler,
    /// 選んだ列の数（この PC の覚え thumbCols）
    pub cols: usize,
    /// 並べている列の数・入る列の数の最大（列のボタン）
    pub k: usize,
    pub max_cols: usize,
    ts: f32,
    /// カードの中身が要る幅（鍵が同じなら測り直さない）
    need: Option<(String, f32)>,
    thumbs: HashMap<String, Thumb>,
    lru: VecDeque<String>,
    /// 読んでいる縮小画像の鍵
    loading: HashSet<String>,
    /// 選んだ画像（cab/name）。1 枚だけのときは空か cur だけ
    picked: HashSet<String>,
    /// 上下に動くときの列（短い段を通っても、元の列へ戻る）
    col: Option<usize>,
    /// Shift の範囲の起点
    anchor: Option<String>,
    /// この一覧のクリックで選んだ画像（その知らせでは選びを崩さない）
    expect: Option<String>,
    watching: Vec<Subscription>,
    /// 選びの帯の「コピー ▾」を開いている
    copy_menu: bool,
    /// 並び（この PC の覚え gridSort）と、値の順に並べるときの値（ロットを開いた回・まとまり・cab/name → 値）
    sort: Sort,
    vals: Option<(u64, String, HashMap<String, sort::Vals>)>,
    vals_task: Option<Task<()>>,
}

/// 見出しの中身（一覧の中の見出しと、上に留めた見出しの行で同じ物）。brief: CAB ごとの内訳の代わりに出す字（入りきらない幅。空なら出さない。
/// 内訳は指を乗せると出る）。
fn head_line(r: &Row, brief: Option<&str>) -> gpui::Div {
    let d = div().flex().items_center().gap(u(8.)).text_size(u(fs::XS)).text_color(rgb(pal::PLAIN_INK)).whitespace_nowrap();
    match r {
        Row::Head { label, text, state, why } => {
            let color = match state {
                CabState::Run => pal::ACC,
                CabState::Done => pal::OK,
                CabState::Error => pal::NG,
            };
            let st = div().id(SharedString::from(format!("cabst-{label}"))).text_color(rgb(color)).child(text.clone());
            d.font_family(mono_font())
                .font_weight(FontWeight::BOLD)
                .child(label.clone())
                .child(st.when_some(why.clone(), |st, w| st.tooltip(tip(w))))
        }
        Row::Group { mark, color, name, n, cabs } => d
            .child(
                div()
                    .flex()
                    .gap(u(4.))
                    .font_weight(FontWeight::BOLD)
                    .child(div().text_color(*color).child(mark.clone()))
                    .child(div().text_color(rgb(pal::TXT)).child(name.clone())),
            )
            .child(
                div()
                    .id(SharedString::from(format!("cabs-{name}")))
                    .flex()
                    .gap(u(8.))
                    .child(div().text_color(rgb(pal::OK)).child(format!("{n}枚")))
                    .child(div().font_family(mono_font()).child(brief.unwrap_or(cabs).to_string()))
                    .when(brief.is_some(), |d| d.tooltip(tip(cabs.clone()))),
            ),
        Row::Wait { .. } | Row::Cards(_) => d,
    }
}

impl GridView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&model(cx), |me, _, e: &ModelEvent, cx| me.on_model(e, cx)).detach();
        // 並びの覚えが無ければ、版 5.8 までの仕分けの欄の選び（clsSort）を引き継ぐ
        let sort = pref::<String>(cx, "gridSort").or_else(|| pref(cx, "clsSort")).and_then(|k| Sort::of(&k)).unwrap_or_default();
        let cols = pref::<usize>(cx, "thumbCols").unwrap_or(fit::DEFAULT_COLS).clamp(1, fit::MAX_COLS);
        GridView {
            scroll: VirtualListScrollHandle::new(),
            rows: Rc::new(vec![]),
            spots: vec![],
            sizes: Rc::new(vec![]),
            tops: vec![],
            lines: 0,
            unknown: true,
            guess: None,
            row_of: HashMap::new(),
            order: vec![],
            show_cur: false,
            own_order: false,
            dirty: true,
            head_w: Default::default(),
            ruler: Ruler::default(),
            width: 0.0,
            cols,
            k: cols,
            max_cols: cols,
            ts: 150.0,
            need: None,
            thumbs: HashMap::new(),
            lru: VecDeque::new(),
            loading: HashSet::new(),
            picked: HashSet::new(),
            anchor: None,
            col: None,
            expect: None,
            watching: vec![],
            copy_menu: false,
            sort,
            vals: None,
            vals_task: None,
        }
    }

    /// 見出しの行の道具が要る物: 一覧の幅・並び・列の数・最大の列の数。
    pub fn tuning(&self) -> (f32, Sort, usize, usize) {
        (self.width, self.sort, self.k, self.max_cols.max(1))
    }

    /// 並びを選ぶ（いちばん上から見せる）。
    pub fn set_sort(&mut self, s: Sort, cx: &mut Context<Self>) {
        self.sort = s;
        set_pref(cx, "gridSort", s.key());
        self.scroll_y(0.0);
        self.dirty = true;
        cx.notify();
    }

    /// 並べ替えの値を読む（値の順のときだけ。同じロット・まとまりなら 1 度だけ）。
    fn load_vals(&mut self, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let (Sort::By(..), Some(lot), Some(g), gen, true) =
            (self.sort, m.lot.clone(), m.group.clone(), m.gen, m.phase.link == crate::model::Ph::Done)
        else {
            return;
        };
        if self.vals.as_ref().is_some_and(|v| v.0 == gen && v.1 == g) {
            return;
        }
        self.vals = Some((gen, g.clone(), HashMap::new()));
        let t = crate::api::api(cx).get(cx, "/api/imgsort", crate::api::q(&[("lot", &lot.path), ("g", &g)]));
        self.vals_task = Some(cx.spawn(async move |this, cx| {
            let Ok(v) = t.await else { return };
            let _ = this.update(cx, |me, cx| {
                let map = v.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), [v[0].as_f64(), v[1].as_f64(), v[2].as_f64()]));
                me.vals = Some((gen, g, map.collect()));
                me.dirty = true;
                cx.notify();
            });
        }));
    }

    /// 値の順の並び（値がまだ・無いロットは None＝CAB 順のまま）。
    fn by_value(&self, items: &[Item], k: usize, desc: bool) -> Option<Vec<usize>> {
        let (_, _, map) = self.vals.as_ref().filter(|v| !v.2.is_empty())?;
        let vals: Vec<Option<sort::Vals>> = items.iter().map(|it| map.get(&it.mkey()).copied()).collect();
        Some(sort::order(&vals, k, desc))
    }

    /// 札・並び（仕分け）・転写候補の数が変わった: 行を作り直して描き直す。仕分け・転写の係はその部を notify すればよい（一覧が見ている）。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        self.need = None;
        cx.notify();
    }

    /// 列の数を選ぶ（列のボタン）。
    pub fn set_cols(&mut self, n: usize, cx: &mut Context<Self>) {
        self.cols = n.clamp(1, fit::MAX_COLS);
        set_pref(cx, "thumbCols", self.cols);
        self.dirty = true;
        cx.notify();
    }

    fn on_model(&mut self, e: &ModelEvent, cx: &mut Context<Self>) {
        match e {
            ModelEvent::LotOpened => {
                for (_, t) in self.thumbs.drain() {
                    if let Thumb::Ready(img) = t {
                        gpui::ImageSource::from(img).remove_asset(cx);
                    }
                }
                self.lru.clear();
                self.loading.clear();
                self.picked.clear();
                self.anchor = None;
                self.guess = None;
                self.need = None;
                self.scroll_y(0.0);
                self.refresh(cx);
            }
            ModelEvent::ItemsChanged | ModelEvent::ShownChanged | ModelEvent::LinkReady | ModelEvent::Progress => {
                if matches!(e, ModelEvent::LinkReady) {
                    self.need = None;
                }
                self.dirty = true;
                self.show_cur |= matches!(e, ModelEvent::ShownChanged) && !std::mem::take(&mut self.own_order);
                cx.notify();
            }
            ModelEvent::Selected => {
                let cur = model(cx).read(cx).current().map(Item::mkey);
                if self.expect.take() != cur || cur.is_none() {
                    // ← → で送った・ほかの部が選んだ: 1 枚だけを選ぶ
                    self.picked = cur.iter().cloned().collect();
                    self.anchor = cur;
                }
                self.reveal(cx);
                cx.notify();
            }
            ModelEvent::ViewChanged => {
                self.reveal(cx);
                cx.notify();
            }
            _ => {}
        }
    }

    /// 選んでいる画像の段を見せる（一覧を出しているときだけ）。
    fn reveal(&self, cx: &App) {
        let m = model(cx).read(cx);
        if m.view != View::Grid {
            return;
        }
        if let Some((r, c)) = m.cur.and_then(|c| Some((self.row_of.get(&c)?, c))) {
            // 同じ欠陥の続きを出していれば、続きの最後の段まで見せる
            let last = self.row_of.get(&m.tail(c)).unwrap_or(r);
            let (Some(&top), Some(&end), Some(sz)) = (self.tops.get(*r), self.tops.get(*last), self.sizes.get(*last)) else { return };
            let view = f32::from(self.scroll.bounds().size.height) - SELECT_BAR_ROOM;
            let (y, bottom) = (self.y(), end + f32::from(sz.height));
            // 先頭の段なら、その上の見出しまで見せる
            let head = !matches!(self.rows.first(), Some(Row::Cards(_)));
            let top = if *r <= head as usize { 0.0 } else { top };
            if top < y {
                self.scroll_y(top);
            } else if view > 0.0 && bottom > y + view {
                self.scroll_y((bottom - view).min(top));
            }
        }
    }

    // ------------------------------------------------------------ 送り
    /// いまの送り（一覧の頭から何 px か）。
    fn y(&self) -> f32 {
        -f32::from(self.scroll.offset().y)
    }

    fn scroll_y(&self, y: f32) {
        self.scroll.set_offset(point(px(0.), px(-y.max(0.0))));
    }

    /// 送りの位置 y にある行（tops は昇順）。
    fn row_at(&self, y: f32) -> usize {
        self.tops.partition_point(|&t| t <= y).saturating_sub(1)
    }

    /// 行の高さ（描く物もこの高さにする）。
    fn row_h(&self, row: &Row) -> f32 {
        match row {
            Row::Head { .. } | Row::Group { .. } => HEAD_H,
            Row::Wait { .. } | Row::Cards(_) => ROW_GAP + card::height(self.ts, self.lines),
        }
    }

    /// 行の高さと上端を決め直す。
    fn measure(&mut self) {
        // 先頭の見出しは、一覧の上に留めた見出しの行（`pinned`）が兼ねる
        let hs: Vec<f32> = self.rows.iter().enumerate().map(|(i, r)| if i == 0 && r.is_head() { 0. } else { self.row_h(r) }).collect();
        self.tops = hs
            .iter()
            .scan(0.0f32, |y, h| {
                let top = *y;
                *y += h;
                Some(top)
            })
            .collect();
        let last = hs.len().saturating_sub(1);
        self.sizes =
            Rc::new(hs.iter().enumerate().map(|(i, h)| size(px(0.), px(if i == last { h + 8.0 + SELECT_BAR_ROOM } else { *h }))).collect());
    }

    /// 高さだけが変わった（幅・列・項目の数）: 見ていた行のまま、高さを決め直す。
    fn relayout(&mut self) {
        let ix = self.row_at(self.y());
        let (old_h, dy) = match (self.sizes.get(ix), self.tops.get(ix)) {
            (Some(s), Some(t)) => (f32::from(s.height).max(1.0), self.y() - t),
            _ => (1.0, 0.0),
        };
        self.measure();
        if let (Some(t), Some(s)) = (self.tops.get(ix), self.sizes.get(ix)) {
            self.scroll_y(t + dy * f32::from(s.height) / old_h);
        }
    }

    /// 前に見ていた所 at が、いまの行のどれか。その画像が残っていればその段、無ければ同じ CAB の同じ枚数目の段。
    fn find(&self, at: &Spot, items: &[Item]) -> usize {
        if let Some((cab, name)) = &at.first {
            let i = items.iter().position(|it| &it.name == name && &it.cab == cab);
            if let Some(r) = i.and_then(|i| self.row_of.get(&i)) {
                return *r;
            }
        }
        self.spots.partition_point(|s| (s.band, s.nth) <= (at.band, at.nth)).saturating_sub(1)
    }

    /// 通り過ぎて見えなくなったカードの縮小画像の読みを止める（一気に送っても、いま見えている所の読みが待たされない）。
    fn drop_passed(&mut self, cx: &App) {
        let m = model(cx).read(cx);
        let view = f32::from(self.scroll.bounds().size.height);
        let (from, to) = (self.row_at(self.y()).saturating_sub(1), self.row_at(self.y() + view) + 1);
        let near: HashSet<String> = self
            .rows
            .iter()
            .take(to + 1)
            .skip(from)
            .filter_map(|r| if let Row::Cards(c) = r { Some(c) } else { None })
            .flatten()
            .filter_map(|&i| m.items.get(i))
            .map(|it| thumb_key(it, m.gen))
            .collect();
        let thumbs = &mut self.thumbs;
        self.loading.retain(|k| {
            let keep = near.contains(k);
            if !keep && matches!(thumbs.get(k), Some(Thumb::Loading(_))) {
                thumbs.remove(k);
            }
            keep && matches!(thumbs.get(k), Some(Thumb::Loading(_)))
        });
    }

    /// 選んでいる枚数。
    pub fn picked_count(&self) -> usize {
        self.picked.len()
    }

    fn is_picked(&self, key: &str, cur: Option<&str>) -> bool {
        self.picked.contains(key) || cur == Some(key)
    }

    /// 選んだ画像か（一覧の全部に当てるとき。3 万枚の鍵の字を描くたびに作らないよう、選んだ物が少なければ字を作らずに比べる）。
    fn picks(&self, it: &Item, cur: Option<&str>) -> bool {
        if self.picked.len() <= 8 {
            self.picked.iter().map(String::as_str).chain(cur).any(|k| it.is(k))
        } else {
            self.is_picked(&it.mkey(), cur)
        }
    }

    // ------------------------------------------------------------ 行を作る
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.dirty = false;
        self.load_vals(cx);
        // 並び（全部の画像の番号）: ← → の送り・拡大の窓・印刷も同じ順に従うよう、model にも渡す
        let groups = if self.sort == Sort::Group { classify::group_order(cx) } else { None };
        let seq = {
            let m = model(cx).read(cx);
            match (self.sort, &groups) {
                (_, Some(ord)) => {
                    let mut its: Vec<usize> = (0..m.items.len()).collect();
                    its.sort_by_cached_key(|&i| ord.get(&m.items[i].mkey()).copied().unwrap_or(usize::MAX));
                    Some(its)
                }
                (Sort::By(k, desc), _) => self.by_value(&m.items, k, desc),
                _ => None,
            }
        };
        if model(cx).read(cx).seq.as_deref() != seq.as_ref() {
            model(cx).update(cx, |m, _| m.seq = seq.map(Arc::new));
            // 何枚目か（画像情報・拡大の窓の見出し）を、新しい並びで数え直させる
            self.own_order = true;
            cx.defer(|cx| model(cx).update(cx, |_, cx| cx.emit(ModelEvent::ShownChanged)));
        }
        let m = model(cx).read(cx);
        let mut rows = vec![];
        let mut spots: Vec<Spot> = vec![];
        let mut order = vec![];
        let mut unknown = false;
        let k = self.k.max(1);
        let push_cards = |rows: &mut Vec<Row>, spots: &mut Vec<Spot>, order: &mut Vec<usize>, band: usize, its: &[usize]| {
            for (r, ch) in its.chunks(k).enumerate() {
                let first = ch.first().map(|&i| (m.items[i].cab.clone(), m.items[i].name.clone()));
                rows.push(Row::Cards(ch.to_vec()));
                spots.push(Spot { band, nth: (r * k) as isize, first });
            }
            order.extend_from_slice(its);
        };
        if let Some(ord) = groups {
            // グループ順（仕分け）: CAB の見出しの代わりに群の見出し（記号・名前・枚数・CAB ごとの内訳）を置き、グループの順に並べる
            // （グループに入らない画像は「未分類」として後ろ）。中身の無い群は見出しも出さない
            let its: Vec<(usize, usize)> =
                m.listed().map(|i| (ord.get(&m.items[m.place(i)].mkey()).copied().unwrap_or(usize::MAX), i)).collect();
            for (band, chunk) in its.chunk_by(|a, b| a.0 / classify::GROUP_STRIDE == b.0 / classify::GROUP_STRIDE).enumerate() {
                let members: Vec<usize> = chunk.iter().map(|x| x.1).collect();
                if let Some((mark, color, name)) = classify::group_head(chunk[0].0 / classify::GROUP_STRIDE, cx) {
                    let mut cabs: Vec<(String, usize)> = vec![];
                    for &i in &members {
                        match cabs.iter_mut().find(|c| c.0 == m.items[i].cab) {
                            Some(c) => c.1 += 1,
                            None => cabs.push((m.items[i].cab.clone(), 1)),
                        }
                    }
                    let cabs = cabs.iter().map(|(c, n)| format!("{c}（{n}）")).collect::<Vec<_>>().join("・");
                    rows.push(Row::Group { mark, color, name, n: members.len(), cabs });
                    spots.push(Spot::head(band));
                }
                push_cards(&mut rows, &mut spots, &mut order, band, &members);
            }
        } else if m.seq.is_some() {
            // 値の順: CAB をまたいで 1 続きに並べる（値はカードの見出しの右。順の名前は一覧の頭の段）
            let its: Vec<usize> = m.listed().collect();
            push_cards(&mut rows, &mut spots, &mut order, 0, &its);
        } else {
            let g = m.group.clone().unwrap_or_default();
            let mut by_rank: HashMap<usize, Vec<usize>> = HashMap::new();
            for i in m.listed() {
                by_rank.entry(m.items[m.place(i)].rank).or_default().push(i);
            }
            let narrowed = m.narrowed();
            let empty = vec![];
            let cabs = m.st["cabs"].as_array().unwrap_or(&empty);
            let count = |c: &Value| c["images"].as_array().map(Vec::len).unwrap_or_else(|| c["n"].as_u64().unwrap_or(0) as usize);
            let here = |c: &&Value| c["group"].as_str() == Some(g.as_str());
            // 名前の読み取りが長引いたら（`NAMES_WAIT`）、まだの CAB の枚数を見込んで棒を出す。見込みは初めに決めた数のまま変えない
            if self.guess.is_none() && m.opened_for() >= NAMES_WAIT {
                self.guess = expected(cabs.iter().filter(here).filter(|c| c["state"] == "done").map(count).collect());
            }
            unknown = self.guess.is_none() && cabs.iter().filter(here).any(|c| c["state"] == "pending");
            for (rank, c) in cabs.iter().enumerate() {
                if !here(&c) {
                    continue;
                }
                let shown = by_rank.remove(&rank).unwrap_or_default();
                let n = count(c);
                let hits = m.once.count(shown.iter().map(|&i| &m.items[i]));
                let state = match c["state"].as_str() {
                    Some("done") => CabState::Done,
                    Some("error") => CabState::Error,
                    _ => CabState::Run,
                };
                // 当てはまる画像の無い CAB の見出しは出さない
                if narrowed && state == CabState::Done && shown.is_empty() {
                    continue;
                }
                let text = match state {
                    CabState::Done if narrowed => format!("{} / {n}枚", shown.len()),
                    // 重複を 1 件にまとめていれば、欠陥の件数と元の枚数（続きの画像を出していても件数は同じ）
                    CabState::Done if hits < n => format!("{hits}件（{n}枚）"),
                    CabState::Done => format!("{n}枚"),
                    CabState::Error => "失敗".into(),
                    CabState::Run => "読込中".into(),
                };
                let cab = c["cab"].as_str().unwrap_or("");
                let label = match c["kind"].as_str() {
                    Some("dir") => format!("{cab}/"),
                    Some("loose") => "(直下の画像)".into(),
                    _ => format!("{cab}.cab"),
                };
                let why = c["error"].as_str().map(str::to_string);
                let wait = if state == CabState::Run { format!("{label} を読込中") } else { text.clone() };
                rows.push(Row::Head { label, text, state, why });
                spots.push(Spot::head(rank));
                match state {
                    CabState::Done => push_cards(&mut rows, &mut spots, &mut order, rank, &shown),
                    // 枠には CAB の名前も出す（途中へ一気に送ると見出しが見えないので、どこにいるかを枠で示す）。読めない CAB は枠 1 つ・まだの CAB は見込みの枚数の枠（読めたらそこへ画像が入り、後ろの場所が動かない）
                    _ => {
                        let n = if state == CabState::Run { self.guess.unwrap_or(1).max(1) } else { 1 };
                        for r in 0..n.div_ceil(k) {
                            rows.push(Row::Wait { text: wait.clone(), n: (n - r * k).min(k) });
                            spots.push(Spot { band: rank, nth: (r * k) as isize, first: None });
                        }
                    }
                }
            }
        }
        self.unknown = unknown;
        if *self.rows == rows {
            self.order = order;
            return;
        }
        // 作り直しても、見ていた画像（まだの CAB なら、その枠）の所に留まる（読み込み中に前の CAB が増えても飛ばない）
        let ix = self.row_at(self.y());
        let was = (self.y() > 0.0).then(|| Some((self.spots.get(ix)?.clone(), self.y() - self.tops.get(ix)?))).flatten();
        let mut row_of = HashMap::new();
        for (r, row) in rows.iter().enumerate() {
            if let Row::Cards(c) = row {
                for &i in c {
                    row_of.insert(i, r);
                }
            }
        }
        self.rows = Rc::new(rows);
        self.spots = spots;
        self.row_of = row_of;
        self.order = order;
        self.measure();
        if let Some((at, dy)) = was {
            let r = self.find(&at, &model(cx).read(cx).items);
            self.scroll_y(self.tops.get(r).copied().unwrap_or(0.0) + dy);
        }
    }

    // ------------------------------------------------------------ カードの中身の幅
    /// カードの中身（項目名と値・面と転写候補の札・ファイル名）が切れずに入る幅。ロットのデータから測る。
    /// 対応付けと転写候補が済むまでは、同じ表示項目で前に測った幅を使う（途中で列の数が変わると、段の数も棒の長さも変わるため）。
    /// 初めてで覚えが無ければ、出す予定の項目名と、ふつうの桁の値・ファイル名（届いた分）・転写候補の札で見込む。
    fn need(&mut self, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let p = model(cx).read(cx).phase;
        if !(p.link.fin() && p.pairs.fin()) {
            let kept = pref::<(String, f32)>(cx, "cardNeed").filter(|(of, w)| *w > 0.0 && *of == card_items(cx));
            return kept.map(|x| x.1).unwrap_or_else(|| self.need_of(true, window, cx));
        }
        let had = self.need.as_ref().map(|n| n.0.clone());
        let w = self.need_of(false, window, cx);
        if self.need.as_ref().map(|n| &n.0) != had.as_ref() && !model(cx).read(cx).imap.is_empty() {
            let of = card_items(cx);
            set_pref(cx, "cardNeed", (of, w));
        }
        w
    }

    fn need_of(&mut self, early: bool, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let m = model(cx).read(cx);
        let pc = views(cx).pairs.read(cx).count().unwrap_or(0);
        let key = if early {
            format!("{}|見込み|{}|{}", m.gen, m.pins.len(), m.items.len())
        } else {
            format!("{}|{}|{}|{}|{}", m.gen, m.card.len(), m.items.len(), m.imap.len(), pc)
        };
        if let Some((k, w)) = &self.need {
            if *k == key {
                return *w;
            }
        }
        let ts = window.text_system().clone();
        let tw = |s: &str, family: SharedString, bold: bool| -> f32 {
            if s.is_empty() {
                return 0.0;
            }
            let font = gpui::Font { weight: if bold { FontWeight::BOLD } else { FontWeight::NORMAL }, ..gpui::font(family) };
            let run = TextRun { len: s.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
            f32::from(ts.shape_line(s.to_string().into(), px(fs::CARD), &[run], None).width)
        };
        let foot = |side: f32, badge: f32, file: f32| side + badge + 4.0 + file + 4.0;
        let frame = |rows: f32| rows + 12.0 + 4.0 + 4.0;
        let badge_w = |n: usize| tw(" ", mono_font(), false) + tw(&format!("転写候補 {n}"), ui_font(), true) + 8.0;
        let min = fit::MIN_IMG + fit::CARD_EXTRA;
        let files: Vec<String> = m.items.iter().map(|it| format!("{}/{}", it.cab, it.name)).collect();
        let file = fit::longest(files.iter().map(String::as_str));
        if early {
            let rows = m
                .pins
                .iter()
                .filter(|p| p["place"] == "card")
                .map(|p| tw(p["label"].as_str().unwrap_or(""), ui_font(), false) + tw("0000.0", mono_font(), false) + 6.0)
                .fold(0.0f32, f32::max);
            let foot = foot(
                tw("■ 表面", mono_font(), false),
                badge_w(1),
                tw(if file.is_empty() { "0000/00000.bmp" } else { file }, mono_font(), false),
            );
            let w = min.max(frame(rows)).max(foot).ceil();
            self.need = Some((key, w));
            return w;
        }
        let ms: Vec<&Value> = m.imap.values().collect();
        // 項目の行: 項目名＋値（等幅）＋すき間 6px
        let rows = m
            .card
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let vals: Vec<String> = ms.iter().map(|d| d["vals"].get(i).map(key_of).unwrap_or_default()).collect();
                tw(c["label"].as_str().unwrap_or(""), ui_font(), false)
                    + tw(fit::longest(vals.iter().map(String::as_str)), mono_font(), false)
                    + 6.0
            })
            .fold(0.0f32, f32::max);
        // 下の札（枠の外）: 「■ 面」＋（あれば）空白と転写候補の札（左右 4px）＋すき間 4px＋ファイル名
        let sides: Vec<String> = m
            .sides
            .as_object()
            .map(|o| o.values().map(|x| x["name"].as_str().map(str::to_string).unwrap_or_else(|| key_of(x))).collect())
            .unwrap_or_default();
        let side = tw(&format!("■ {}", fit::longest(sides.iter().map(String::as_str))), mono_font(), false);
        let most = ms.iter().filter_map(|d| d["d"].as_i64()).map(|d| pairs::pair_count(d, cx)).max().unwrap_or(0);
        let badge = if most > 0 { badge_w(most) } else { 0.0 };
        let file = tw(file, mono_font(), false);
        // 項目の行は枠の中（枠の内側の余白 6px×2・枠線 2px×2）、どちらもカードの余白（2px×2）の内側（選んだ印の縁はカードの外。幅を取らない）
        let w = min.max(frame(rows)).max(foot(side, badge, file)).ceil();
        self.need = Some((key, w));
        w
    }

    // ------------------------------------------------------------ 縮小画像
    /// 縮小画像（無ければ読み始め、読めたら描き直す）。
    fn thumb(&mut self, it: &Item, lot: &str, gen: u64, cx: &mut Context<Self>) -> Option<Arc<Image>> {
        let k = thumb_key(it, gen);
        match self.thumbs.get(&k) {
            Some(Thumb::Ready(img)) => return Some(img.clone()),
            Some(_) => return None,
            None => {}
        }
        let t = api_thumb(it, lot, cx);
        let k2 = k.clone();
        let task = cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if !me.thumbs.contains_key(&k2) {
                    return; // ほかのロットを開いた
                }
                match r {
                    Ok(img) => {
                        me.thumbs.insert(k2.clone(), Thumb::Ready(img));
                        me.lru.push_back(k2);
                        while me.lru.len() > THUMB_KEEP {
                            if let Some(Thumb::Ready(old)) = me.lru.pop_front().and_then(|o| me.thumbs.remove(&o)) {
                                gpui::ImageSource::from(old).remove_asset(cx);
                            }
                        }
                    }
                    Err(_) => {
                        me.thumbs.insert(k2, Thumb::Failed);
                    }
                }
                cx.notify();
            });
        });
        self.loading.insert(k.clone());
        self.thumbs.insert(k, Thumb::Loading(task));
        None
    }

    // ------------------------------------------------------------ 選ぶ
    fn click(&mut self, i: usize, e: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = model(cx);
        let (key, cur) = {
            let m = m.read(cx);
            let Some(it) = m.items.get(i) else { return };
            (it.mkey(), m.current().map(Item::mkey))
        };
        let mods = e.modifiers();
        self.col = None;
        if matches!(e, ClickEvent::Mouse(x) if x.down.click_count >= 2) {
            self.picked = HashSet::from([key.clone()]);
            self.expect = Some(key);
            m.update(cx, |m, cx| m.select(i, cx));
            views(cx).viewer.update(cx, |v, cx| v.show(cx));
            let _ = window;
            return;
        }
        let mut target = i;
        if mods.shift {
            let a = self.anchor.clone().or(cur.clone()).unwrap_or(key.clone());
            let items = &m.read(cx).items;
            let pos = |k: &str| self.order.iter().position(|&j| items[j].mkey() == k);
            if let (Some(p), Some(q)) = (pos(&a), pos(&key)) {
                let (lo, hi) = (p.min(q), p.max(q));
                self.picked = self.order[lo..=hi].iter().map(|&j| items[j].mkey()).collect();
            }
        } else if mods.control || mods.platform {
            if let Some(c) = &cur {
                if self.picked.is_empty() {
                    self.picked.insert(c.clone());
                }
            }
            if self.picked.contains(&key) && self.picked.len() > 1 {
                self.picked.remove(&key);
                if cur.as_deref() == Some(key.as_str()) {
                    // 外したのが選んでいた 1 枚なら、残りの最初を選ぶ
                    let items = &m.read(cx).items;
                    match self.order.iter().find(|&&j| self.picked.contains(&items[j].mkey())) {
                        Some(&j) => target = j,
                        None => return,
                    }
                } else {
                    cx.notify();
                    return;
                }
            } else {
                self.picked.insert(key.clone());
            }
            self.anchor = Some(key.clone());
        } else {
            self.picked = HashSet::from([key.clone()]);
            self.anchor = Some(key.clone());
        }
        let tk = m.read(cx).items.get(target).map(Item::mkey);
        self.expect = tk;
        m.update(cx, |m, cx| m.select(target, cx));
        cx.notify();
    }

    /// 方向キー: ↑ ↓ は同じ列の上下の段・← → は並びの前後・PageUp/Down は 1 画面・Home/End は端。
    /// extend（Shift）: 起点からの範囲を選ぶ（クリックの Shift と同じ）。段の端では、隣の段の近い列へ寄せ、列は覚えておく。
    pub fn go(&mut self, dir: Dir, extend: bool, cx: &mut Context<Self>) {
        if self.dirty {
            self.rebuild(cx);
        }
        let m = model(cx);
        let cur = m.read(cx).cur.filter(|c| self.row_of.contains_key(c));
        let cards: Vec<&Vec<usize>> = self.rows.iter().filter_map(|r| if let Row::Cards(v) = r { Some(v) } else { None }).collect();
        // 1 画面に入る段の数（1 段は重ねて、続きだと分かるように）
        let page = ((f32::from(self.scroll.bounds().size.height) - SELECT_BAR_ROOM) / self.row_h(&Row::Cards(vec![]))) as usize;
        let Some((to, col)) = next_card(&cards, cur, self.col, dir, page.saturating_sub(1).max(1)) else { return };
        self.col = Some(col);
        let key = {
            let items = &m.read(cx).items;
            let key = items[to].mkey();
            if extend {
                let a = self.anchor.clone().or_else(|| cur.map(|c| items[c].mkey())).unwrap_or_else(|| key.clone());
                let pos = |k: &str| self.order.iter().position(|&j| items[j].mkey() == k);
                if let (Some(p), Some(q)) = (pos(&a), pos(&key)) {
                    self.picked = self.order[p.min(q)..=p.max(q)].iter().map(|&j| items[j].mkey()).collect();
                }
                self.anchor = Some(a);
            } else {
                self.picked = HashSet::from([key.clone()]);
                self.anchor = Some(key.clone());
            }
            key
        };
        self.expect = Some(key);
        m.update(cx, |m, cx| m.select(to, cx));
        // 端で動かなくても、選んだ画像は見せる（送って離れていたとき）
        self.reveal(cx);
        cx.notify();
    }

    /// 印刷・PDF に渡す画像（並べた順の番号）: 選んだ画像があればそれ、無ければ一覧に見えている（絞った）画像。→ (番号, 選んだ物か)
    pub fn report_targets(&self, cx: &App) -> (Vec<usize>, bool) {
        let m = model(cx).read(cx);
        let cur = m.current().map(Item::mkey);
        let shown: Vec<usize> = if self.order.is_empty() { m.listed().collect() } else { self.order.clone() };
        if !self.picked.is_empty() || cur.is_some() {
            let sel: Vec<usize> = shown.iter().copied().filter(|&i| self.picks(&m.items[i], cur.as_deref())).collect();
            if !sel.is_empty() {
                return (sel, true);
            }
        }
        (shown, false)
    }

    /// 選びの帯（画像を選ぶと一覧の下に浮く）: 何枚を選んでいるか・印刷・PDF（主）・大きく見る・選びを解く。
    /// 選んでいないときは出さない。表示中の全部を渡す入口は、画像の上の段の右端の「⎙ 印刷」の 1 か所だけ（この帯には置かない。
    /// 同じ「表示中すべて」の入口を 2 か所に出さない）。
    fn select_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = model(cx).read(cx);
        if m.lot.is_none() || m.view != View::Grid {
            return None;
        }
        let (its, sel) = self.report_targets(cx);
        if !sel || its.is_empty() {
            return None;
        }
        let n = its.len();
        let lot = m.lot.as_ref().map(|l| l.path.clone()).unwrap_or_default();
        let sep = || div().w(px(1.)).h(u(20.)).bg(rgb(pal::HEAD_LINE));
        let me = cx.entity();
        let print = btn_primary("selReport", "⎙ 印刷・PDF")
            .tooltip(tip(
                "選んだ画像を、ロットの基本情報と一緒に紙に並べ、PDF に保存する・印刷する（Ctrl+P。表示中の全部なら、上の段の「⎙ 印刷」）",
            ))
            .on_click(move |_, w, cx| {
                let (its, _) = views(cx).grid.read(cx).report_targets(cx);
                let items = &model(cx).read(cx).items;
                let picks: Vec<report::Pick> = its.iter().filter_map(|&i| items.get(i)).map(report::Pick::from).collect();
                report::open_from(&lot, picks, "選んだ画像", w, cx);
            });
        // 狭いときは、従のボタンの字を短くして帯をはみ出させない（説明は指を乗せると出る）
        let slim = self.width > 0.0 && self.width < 720.0;
        let big = btn("selBig", if slim { "⤢ 拡大" } else { "⤢ 大きく見る" })
            .bg(rgb(pal::HEAD))
            .border_color(rgb(pal::HEAD_LINE))
            .text_color(rgb(pal::PANE))
            .tooltip(tip("選んでいる画像を拡大の窓で開く（ダブルクリック・Enter と同じ。窓の中で ← → で送る）"))
            .on_click(|_, _, cx| views(cx).viewer.update(cx, |v, cx| v.show(cx)));
        let dark = |b: gpui::Stateful<gpui::Div>| b.bg(rgb(pal::HEAD)).border_color(rgb(pal::HEAD_LINE)).text_color(rgb(pal::PANE));
        let menu = [
            ("画像と情報を 1 枚の絵で（Ctrl+C）", clip::Do::Copy),
            ("いまの 1 枚だけ（検査の画像そのまま・原寸）", clip::Do::CopyPlain),
            ("値の表（Excel に貼ると表になる）", clip::Do::CopyValues),
        ];
        let opts = menu.into_iter().enumerate().map(|(i, (t, what))| {
            select_opt(("selCopyO", i), t, false).on_click(cx.listener(move |me, _, w, cx| {
                me.copy_menu = false;
                cx.notify();
                clip::run(what, w, cx);
            }))
        });
        let me2 = cx.entity();
        let copy = div()
            .flex()
            .child(
                dark(btn("selCopy", "⧉ コピー"))
                    .rounded_r_none()
                    .tooltip(tip(
                        "選んだ画像を、ロット・欠陥の情報・所見と一緒の 1 枚の絵にしてコピー（Ctrl+C。メール・Excel に Ctrl+V で貼れます）",
                    ))
                    .on_click(|_, w, cx| clip::run(clip::Do::Copy, w, cx)),
            )
            .child(select_field(
                window,
                dark(btn("selCopyMenu", "▾")).px(u(6.)).rounded_l_none().border_l_0().tooltip(tip("コピーの種類を選ぶ")).on_click(
                    cx.listener(|me, _, _, cx| {
                        me.copy_menu = !me.copy_menu;
                        cx.notify();
                    }),
                ),
                self.copy_menu,
                "selCopyList",
                300.,
                opts.collect(),
                move |_, cx| {
                    me2.update(cx, |me, cx| {
                        me.copy_menu = false;
                        cx.notify();
                    })
                },
            ));
        let save = dark(btn("selSave", "⤓ 保存"))
            .tooltip(tip("選んだ画像を、情報と一緒の絵（PNG）で保存（2 枚以上は、選んだフォルダに 1 枚ずつ）"))
            .on_click(|_, w, cx| clip::run(clip::Do::Save, w, cx));
        let clear = btn("selClear", if slim { "✕ 解く" } else { "✕ 選びを解く" })
            .bg(rgb(pal::HEAD))
            .border_color(rgb(pal::HEAD_LINE))
            .text_color(rgb(pal::PANE))
            .tooltip(tip("選びを解いて、この帯を閉じる"))
            .on_click(move |_, _, cx| {
                me.update(cx, |g, cx| {
                    g.picked.clear();
                    g.anchor = None;
                    cx.notify();
                });
                model(cx).update(cx, |m, cx| m.deselect(cx));
            });
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(u(12.))
                .pr(px(crate::widgets::BAR_GUTTER))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("selBar")
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .px(u(14.))
                        .py(u(6.))
                        .rounded(u(8.))
                        .bg(rgb(pal::HEAD))
                        .text_color(rgb(pal::PANE))
                        .shadow_lg()
                        .whitespace_nowrap()
                        .occlude()
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(u(4.))
                                .child(
                                    div().font_family(mono_font()).font_weight(FontWeight::BOLD).text_size(u(fs::LG)).child(n.to_string()),
                                )
                                .child("枚を選択中"),
                        )
                        .child(sep())
                        .child(copy)
                        .child(save)
                        .child(print)
                        .child(sep())
                        .child(big)
                        .child(clear),
                )
                .into_any_element(),
        )
    }

    /// ドラッグで運ぶ物: 選んだ中のカードなら選んだ全部（並べた順）、そうでなければその 1 枚。
    fn drag_of(&self, it: &Item, cur: Option<&str>, items: &[Item]) -> DragImages {
        let key = it.mkey();
        if self.is_picked(&key, cur) && self.picked.len() > 1 {
            let keys: Vec<String> = self.order.iter().map(|&j| items[j].mkey()).filter(|k| self.picked.contains(k)).collect();
            let label = format!("{} 枚の画像", keys.len());
            return DragImages { keys, label };
        }
        DragImages { label: key.clone(), keys: vec![key] }
    }

    // ------------------------------------------------------------ 描く
    /// 一覧の見出しの行（送っても残る）: いま見ている CAB・グループと、右に並び・列・画像の下の項目（topbar.rs の Tune）。
    fn pinned(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let at = self.row_at(self.y() + 1.0);
        let left = match self.rows.iter().take(at + 1).rev().find(|r| r.is_head()).cloned() {
            Some(r) => {
                let brief = match &r {
                    Row::Group { name, cabs, .. } => {
                        // 全部 → CAB の数だけ → 無し の順に、切れずに入る物を出す
                        let room = self.head_w.get() - self.ruler.width(name, Face::Bold, fs::XS, window) - 80.;
                        let few = format!("CAB {}", cabs.split('・').count());
                        let mut fits = |t: &str| self.ruler.width(t, Face::Mono, fs::XS, window) <= room;
                        (!fits(cabs)).then(|| if fits(&few) { few } else { String::new() })
                    }
                    _ => None,
                };
                head_line(&r, brief.as_deref())
            }
            None => {
                let m = model(cx).read(cx);
                let (n, _, unit) = m.found();
                // 重複をまとめていれば元の枚数も（絞っている間は、絞った後の枚数と紛れるので出さない）
                let all = if unit == "件" && !m.narrowed() { format!("（{} 枚）", m.items.len()) } else { String::new() };
                div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child(format!("{n} {unit}{all}"))
            }
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(8.))
            .py(u(3.))
            .border_b_1()
            .border_color(rgb(pal::LINE2))
            .child(left.relative().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(measure(
                self.head_w.clone(),
                true,
                cx.entity_id(),
            )))
            .child(views(cx).tune)
    }

    fn render_row(&mut self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let base = div().px(u(8.)).pt(u(ROW_GAP)).h(px(self.row_h(row)));
        match row {
            Row::Head { .. } | Row::Group { .. } => {
                base.child(head_line(row, None).py(u(2.)).border_b_1().border_color(rgb(pal::LINE2))).into_any_element()
            }
            Row::Wait { text, n } => base
                .flex()
                .gap(u(fit::GAP))
                .children((0..*n).map(|_| {
                    div()
                        .w(px(self.ts + fit::CARD_EXTRA))
                        .h(px(card::height(self.ts, self.lines)))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .border_1()
                        .border_dashed()
                        .border_color(rgb(pal::LINE))
                        .rounded(u(4.))
                        .text_color(rgb(pal::SUB))
                        .text_size(u(fs::XS))
                        .child(text.clone())
                }))
                .into_any_element(),
            Row::Cards(its) => {
                let cards: Vec<AnyElement> = its.iter().map(|&i| self.render_card(i, cx)).collect();
                base.flex().gap(u(fit::GAP)).children(cards).into_any_element()
            }
        }
    }

    fn render_card(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let mh = model(cx);
        let (it, det, lot, gen, cur, card_items, linked) = {
            let m = mh.read(cx);
            let Some(it) = m.items.get(i).cloned() else { return div().into_any_element() };
            let det = m.imap.get(&it.mkey()).cloned();
            let lot = m.lot.as_ref().map(|l| l.path.clone()).unwrap_or_default();
            (it, det, lot, m.gen, m.current().map(Item::mkey), m.card.clone(), !m.imap.is_empty())
        };
        let thumb = self.thumb(&it, &lot, gen, cx);
        let key = it.mkey();
        let selected = if cur.as_deref() == Some(key.as_str()) {
            card::Picked::Current
        } else if self.picked.contains(&key) {
            card::Picked::With
        } else {
            card::Picked::No
        };
        let d = det.as_ref().and_then(|m| m["d"].as_i64());
        let n_pairs = d.map(|d| pairs::pair_count(d, cx)).unwrap_or(0);
        let badge = d.filter(|_| n_pairs > 0).map(|d| {
            card::pair_badge(SharedString::from(format!("pb-{key}")), n_pairs)
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    pairs::show_pairs_of(d, w, cx);
                })
                .into_any_element()
        });
        let value = self.sort.value(self.vals.as_ref().and_then(|v| v.2.get(&key))).filter(|_| mh.read(cx).seq.is_some());
        let tag = classify::card_tag(&key, value.is_some(), cx);
        let title = det.as_ref().map(|m| format!("{} / {}", m["sname"].as_str().unwrap_or(""), m["kname"].as_str().unwrap_or("")));
        let drag = self.drag_of(&it, cur.as_deref(), &mh.read(cx).items);
        let data = card::CardData {
            item: &it,
            det: det.as_ref(),
            card: &card_items,
            linked,
            thumb,
            ts: self.ts,
            lines: self.lines,
            selected,
            tag,
            value,
            note: crate::marks::note_tag(&it.g, &key, cx).map(|t| t.into_any_element()),
            once: once::card_tag(&it, cx),
            stacked: mh.read(cx).once.folded(&key),
            mate: mh.read(cx).once.mate(&key),
        };
        let el = card::card(data, SharedString::from(format!("card-{i}")), badge, cx)
            .id(("card", i))
            .on_click(cx.listener(move |me, e: &ClickEvent, w, cx| me.click(i, e, w, cx)))
            .on_drag(drag, |d: &DragImages, _, _, cx| cx.new(|_| DragPreview(d.label.clone().into())));
        match title {
            Some(t) => el.tooltip(tip(t)).into_any_element(),
            None => el.into_any_element(),
        }
    }

    /// 仕分け・転写候補の部を見る（作る順の都合で、描くときに 1 度だけ）。
    fn watch(&mut self, cx: &mut Context<Self>) {
        if !self.watching.is_empty() || !cx.has_global::<crate::views::Views>() {
            return;
        }
        let v = views(cx);
        self.watching.push(cx.observe(&v.classify, |me, _, cx| me.refresh(cx)));
        self.watching.push(cx.observe(&v.pairs, |me, _, cx| me.refresh(cx)));
    }
}

/// 一覧の送りの様子（撮影の道具の `--probe scroll` が測る）。
#[derive(Clone, Debug, Default)]
pub struct ScrollProbe {
    /// 送りの棒が言う中身の高さ・見えている高さ・いまの位置（px）
    pub content: f32,
    pub view: f32,
    pub offset: f32,
    /// 一覧の右端の x・上端の y（棒の場所）
    pub right: f32,
    pub top: f32,
    /// 見えている最初と最後の画像（並べた順）
    pub first: Option<usize>,
    pub last: Option<usize>,
    /// 見えているカードのうち、縮小画像がまだの数
    pub waiting: usize,
    /// 並べた画像の数・行の数
    pub images: usize,
    pub rows: usize,
    /// 上の端に見えている CAB の順
    pub band: usize,
    /// 送りの棒を出しているか
    pub bar: bool,
}

/// 送りの様子を測る。
pub fn scroll_probe(cx: &App) -> ScrollProbe {
    let g = views(cx).grid.read(cx);
    let m = model(cx).read(cx);
    let vb = g.scroll.bounds();
    let mut seen = vec![];
    let (y, view) = (g.y(), f32::from(vb.size.height));
    for (ix, row) in g.rows.iter().enumerate().skip(g.row_at(y)) {
        if g.tops[ix] >= y + view - 1. {
            break;
        }
        if let Row::Cards(c) = row {
            seen.extend(c.iter().copied());
        }
    }
    let pos = |i: Option<&usize>| i.and_then(|i| g.order.iter().position(|x| x == i));
    ScrollProbe {
        content: f32::from(vb.size.height + g.scroll.max_offset().y),
        view: f32::from(vb.size.height),
        offset: g.y(),
        right: f32::from(vb.right()),
        top: f32::from(vb.top()),
        waiting: seen
            .iter()
            .filter_map(|&i| m.items.get(i))
            .filter(|it| matches!(g.thumbs.get(&thumb_key(it, m.gen)), None | Some(Thumb::Loading(_))))
            .count(),
        first: pos(seen.first()),
        last: pos(seen.last()),
        images: g.order.len(),
        rows: g.rows.len(),
        band: g.spots.get(g.row_at(y)).map_or(0, |s| s.band),
        bar: !g.unknown,
    }
}

/// 行 ix の高さ（描いていなければ None）と、行 ix へ送る（測るとき）。
pub fn row_height_probe(ix: usize, cx: &App) -> Option<f32> {
    views(cx).grid.read(cx).sizes.get(ix).map(|s| f32::from(s.height))
}
pub fn scroll_to_row_probe(ix: usize, cx: &mut App) {
    views(cx).grid.update(cx, |g, cx| {
        g.scroll_y(g.tops.get(ix).copied().unwrap_or(0.0));
        cx.notify();
    });
}

/// まだ名前の分からない CAB に見込む枚数: 分かった CAB の枚数の真ん中（どれも同じ枚数で、最後だけ少ないことが多い）。1 つも分からなければ None。
fn expected(mut known: Vec<usize>) -> Option<usize> {
    known.sort_unstable();
    known.get(known.len() / 2).copied()
}

/// カードに出す項目（画像表示の札の並び）。覚えたカードの幅は、同じ項目のときだけ使う。
fn card_items(cx: &App) -> String {
    let m = model(cx).read(cx);
    m.pins.iter().filter(|p| p["place"] == "card").filter_map(|p| p["label"].as_str()).collect::<Vec<_>>().join("\n")
}

fn api_thumb(it: &Item, lot: &str, cx: &App) -> Task<crate::Res<Arc<Image>>> {
    crate::api(cx).image(cx, "/thumb", it.query(lot))
}

impl Render for GridView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.watch(cx);
        // 一覧の幅を測る（列の数と画像の大きさを決める。ロットを開く前も測り、列のボタンを版 4.14 と同じ数にする）
        let me = cx.entity().downgrade();
        let probe = canvas(
            |b, _, _| b,
            move |b, _, _, cx| {
                // 右の送りの棒の空き（widgets::BAR_GUTTER）を除いた幅で列を決める（カードが棒の下へはみ出さない）
                let w = f32::from(b.size.width) - crate::widgets::BAR_GUTTER;
                let _ = me.update(cx, |g, cx| {
                    if (w - g.width).abs() > 0.5 {
                        g.width = w;
                        cx.notify();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let need = self.need(window, cx);
        let lines = model(cx).read(cx).card_lines();
        let mut resized = lines != self.lines;
        self.lines = lines;
        if self.width > 0.0 {
            let (k, max, ts) = fit::fit(self.width, need, self.cols);
            if k != self.k {
                self.k = k;
                self.dirty = true;
            }
            if (ts - self.ts).abs() > 0.5 {
                self.ts = ts;
                resized = true;
            }
            if max != self.max_cols {
                self.max_cols = max;
                // 列のボタン（見出しの行）を描き直す
                let tb = views(cx).tune;
                cx.defer(move |cx| tb.update(cx, |_, cx| cx.notify()));
            }
        }
        let m = model(cx).read(cx);
        let blank = if m.lot.is_none() {
            Some("左のツリーからロットを選択")
        } else if !m.st.is_null() && m.st["total"].as_u64() == Some(0) {
            Some("このロットには画像がありません（img フォルダに CAB・画像フォルダ・画像ファイルなし）")
        } else {
            None
        };
        if let Some(t) = blank {
            return div().id("grid").relative().flex().size_full().child(probe).child(empty(t)).into_any_element();
        }
        if resized {
            self.relayout();
        }
        if self.dirty {
            self.rebuild(cx);
            // 絞りが変わった: 並べ直した後の位置で、選んでいる画像を見せる（前の送りのまま途中から見せない）
            if std::mem::take(&mut self.show_cur) {
                self.reveal(cx);
            }
        }
        self.drop_passed(cx);
        let narrowed_empty = self.rows.is_empty() && model(cx).read(cx).narrowed();
        let bar = self.select_bar(window, cx);
        let rows = self.rows.clone();
        let pinned = self.pinned(window, cx);
        let drop = crate::views::pins::dragging(cx).is_some_and(|d| crate::views::pins::ok(&d.scope, "card")).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .p(u(8.))
                .bg(rgb(pal::PANE))
                .shadow_lg()
                .child(crate::views::pins::place_zone("card", cx))
        });
        div()
            .id("grid")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(probe)
            .child(pinned)
            .when(narrowed_empty, |d| d.child(empty("当てはまる画像がありません")))
            .child(
                v_virtual_list(cx.entity(), "gridList", self.sizes.clone(), move |g, range, _, cx| {
                    // 高さ 0 の先頭の見出しも、並びの数を合わせるため空の行として返す
                    range
                        .filter_map(|ix| rows.get(ix).map(|r| (ix, r)))
                        .map(|(ix, r)| if ix == 0 && r.is_head() { div().into_any_element() } else { g.render_row(r, cx) })
                        .collect::<Vec<_>>()
                })
                .track_scroll(&self.scroll)
                .pr(px(crate::widgets::BAR_GUTTER)),
            )
            // 送りの棒は止まっていても出す（続きがあると分かるように。木・ブロック・ロット表と同じ widgets の棒）。
            // 長さが決まるまで（全部の名前が分かるか、`NAMES_WAIT` たって見込みを決めるまで）は出さない
            .when(!self.unknown, |d| d.child(crate::widgets::vbar(&self.scroll)))
            .children(bar)
            .children(drop)
            .into_any_element()
    }
}

// ================================================================ 並びのボタン・紙に出す入口
/// カードの段 rows の中で、cur から向き dir へ動いた先の（画像の番号, 覚える列）。page: 1 画面の段の数。
fn next_card(rows: &[&Vec<usize>], cur: Option<usize>, col: Option<usize>, dir: Dir, page: usize) -> Option<(usize, usize)> {
    let first = *rows.first()?.first()?;
    let at = cur.and_then(|c| rows.iter().enumerate().find_map(|(r, v)| v.iter().position(|&i| i == c).map(|k| (r, k))));
    // 選んでいないとき（絞り込みで隠れたとき）は、初めの画像から
    let Some((r, k)) = at else { return Some((first, 0)) };
    let want = col.unwrap_or(k).max(k);
    let row = |r: usize| rows[r].get(want).or(rows[r].last()).map(|&i| (i, want));
    let last = rows.len() - 1;
    match dir {
        Dir::Up => row(r.saturating_sub(1)),
        Dir::Down => row((r + 1).min(last)),
        Dir::PageUp => row(r.saturating_sub(page)),
        Dir::PageDown => row((r + page).min(last)),
        Dir::Left if k > 0 => Some((rows[r][k - 1], k - 1)),
        Dir::Left if r > 0 => rows[r - 1].last().map(|&i| (i, rows[r - 1].len() - 1)),
        Dir::Right if k + 1 < rows[r].len() => Some((rows[r][k + 1], k + 1)),
        Dir::Right if r < last => rows[r + 1].first().map(|&i| (i, 0)),
        Dir::Home => Some((first, 0)),
        Dir::End => rows[last].last().map(|&i| (i, rows[last].len() - 1)),
        _ => Some((rows[r][k], k)),
    }
}

/// 並びを横に並べたボタンで。面積などは、もう一度押すと向きが逆になる（表の見出しと同じ）。
pub fn sort_seg(now: Sort, cx: &App) -> gpui::Div {
    let mut b = vec![("cab", "CAB", Sort::Cab, Sort::Cab, "CAB の順（取り込んだ順）")];
    if classify::has_groups(cx) {
        b.push(("group", "グループ", Sort::Group, Sort::Group, "仕分けのグループごと"));
    }
    b.push(("area", "面積", Sort::By(0, true), Sort::By(0, false), "面積の大きい順。もう一度押すと小さい順"));
    b.push(("y", "長さ位置", Sort::By(1, false), Sort::By(1, true), "長さ位置の順。もう一度押すと末尾から"));
    b.push(("x", "幅位置", Sort::By(2, false), Sort::By(2, true), "幅位置の順（OS から）。もう一度押すと DS から"));
    seg().children(b.into_iter().enumerate().map(|(i, (k, name, first, second, help))| {
        let on = now == first || now == second;
        // 向きの印（▼ 大きい・後ろから、▲ 小さい・手前から）。選んでいない物には、押したときの向きを薄く出す
        let shown = if on { now } else { first };
        let dir = match shown {
            Sort::By(_, desc) => Some(div().text_size(u(fs::XS)).when(!on, |d| d.opacity(0.6)).child(if desc { "▼" } else { "▲" })),
            _ => None,
        };
        let label = div().flex().items_center().gap(u(3.)).child(name).children(dir);
        seg_btn(SharedString::from(format!("sortb-{k}")), label, on)
            .px(u(5.))
            .text_size(u(fs::SM))
            .when(i == 0, |d| d.border_l_0())
            .tooltip(tip(format!("{help}。← → の送り・拡大の窓・印刷も、この順に従います")))
            .on_click(move |_, _, cx| views(cx).grid.update(cx, |g, cx| g.set_sort(if now == first { second } else { first }, cx)))
    }))
}

/// 1 枚まとめの入口（画像の上の段の右端。topbar.rs）。
pub fn summary_button(tight: bool, cx: &App) -> Option<gpui::Stateful<gpui::Div>> {
    model(cx).read(cx).lot.as_ref()?;
    Some(
        crate::views::filters::fbtn("fSummary", if tight { "まとめ" } else { "▤ 1 枚まとめ" })
            .tooltip(tip(
                "1 枚まとめ: このロットの MAP・分類別の件数・転写とピッチの候補・代表画像・所見を、A4 1 枚にまとめて PDF に保存・印刷する",
            ))
            .on_click(|_, w, cx| report::open_summary(w, cx)),
    )
}

/// 選んでいないときも届く印刷の入口（画像の上の段の右端。topbar.rs）。選びに依らず、一覧に見えている画像を全部渡す
/// （選んだ画像だけを渡すのは、選ぶと出る下の選びの帯）。画像一覧のときだけ。
pub fn print_shown_button(tight: bool, cx: &App) -> Option<gpui::Stateful<gpui::Div>> {
    let m = model(cx).read(cx);
    if m.view != View::Grid || m.lot.is_none() {
        return None;
    }
    let label = if tight { "印刷" } else { "⎙ 印刷" };
    let n = m.items.iter().filter(|it| m.shown(it)).count();
    if n == 0 {
        return Some(
            crate::views::filters::fbtn("fPrint", label).text_color(rgb(pal::FAINT)).tooltip(tip("印刷・PDF にする画像がありません")),
        );
    }
    let lot = m.lot.as_ref().map(|l| l.path.clone()).unwrap_or_default();
    Some(
        crate::views::filters::fbtn("fPrint", label)
            .tooltip(tip(format!(
                "印刷・PDF: 表示中の {n} 枚すべてを、ロットの基本情報と一緒に紙に並べ、PDF に保存する・印刷する（選んだ画像だけなら、選ぶと下に出る帯の「印刷・PDF」。Ctrl+P は選んでいれば選んだ画像、無ければ表示中の画像）"
            )))
            .on_click(move |_, w, cx| {
                // 押したときに見えている物を渡す
                let m = model(cx).read(cx);
                let picks: Vec<report::Pick> = m.listed().map(|i| report::Pick::from(&m.items[i])).collect();
                report::open_from(&lot, picks, "表示中の画像", w, cx);
            }),
    )
}

// ================================================================ 撮影の場面
/// 2 枚目から 4 枚目を Ctrl・Shift で選んだ状態（選んだ全部がドラッグで運ばれる）。
fn select_many(_: &mut Window, cx: &mut App) {
    let g = views(cx).grid.clone();
    let keys: Vec<String> = model(cx).read(cx).items.iter().skip(1).take(3).map(Item::mkey).collect();
    if keys.is_empty() {
        return;
    }
    g.update(cx, |g, cx| {
        g.picked = keys.iter().cloned().collect();
        g.anchor = keys.first().cloned();
        g.expect = keys.last().cloned();
        cx.notify();
    });
    model(cx).update(cx, |m, cx| m.select(3, cx));
}

fn three_cols(_: &mut Window, cx: &mut App) {
    views(cx).grid.update(cx, |g, cx| g.set_cols(3, cx));
}

/// 撮影の場面（examples/shoot.rs が撮る）。
pub fn scenes() -> Vec<Scene> {
    vec![
        Scene { name: "grid-select", run: select_many, settle_ms: 600 },
        // 3 枚を選んで Ctrl+P（選んだ画像で印刷・PDF の小窓が開く）
        Scene {
            name: "print-ctrl-p",
            run: |w, cx| {
                select_many(w, cx);
                crate::views::report::open_for_lot(w, cx);
            },
            settle_ms: 1500,
        },
        // 幅位置の順に並べた所
        Scene { name: "grid-sort", run: |_, cx| views(cx).grid.update(cx, |g, cx| g.set_sort(Sort::By(2, false), cx)), settle_ms: 1500 },
        Scene { name: "grid-cols3", run: three_cols, settle_ms: 800 },
        // 選びを解いた（選びの帯が消える）
        Scene {
            name: "grid-unselect",
            run: |_, cx| {
                views(cx).grid.update(cx, |g, cx| {
                    g.picked.clear();
                    cx.notify();
                });
                model(cx).update(cx, |m, cx| m.deselect(cx));
            },
            settle_ms: 600,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 5 列・2 段目は 3 枚で終わり・3 段目からは次の CAB。
    #[test]
    fn arrows_move_over_the_cards() {
        let rows: [Vec<usize>; 4] = [vec![0, 1, 2, 3, 4], vec![5, 6, 7], vec![8, 9, 10, 11, 12], vec![13]];
        let rows: Vec<&Vec<usize>> = rows.iter().collect();
        let go = |cur, col, d| next_card(&rows, Some(cur), col, d, 2).unwrap();
        assert_eq!(go(3, None, Dir::Down), (7, 3), "短い段では近い列へ寄せ、列は覚える");
        assert_eq!(go(7, Some(3), Dir::Down), (11, 3), "元の列へ戻る");
        assert_eq!(go(11, Some(3), Dir::Up), (7, 3));
        assert_eq!(go(1, None, Dir::Up).0, 1, "上の端で止まる");
        assert_eq!(go(13, None, Dir::Down).0, 13, "下の端で止まる");
        assert_eq!(go(4, None, Dir::Right), (5, 0), "段の終わりからは次の段の頭へ");
        assert_eq!(go(5, None, Dir::Left), (4, 4));
        assert_eq!(go(0, None, Dir::Left).0, 0);
        assert_eq!(go(13, None, Dir::Right).0, 13);
        assert_eq!(go(1, None, Dir::PageDown), (9, 1));
        assert_eq!((go(6, None, Dir::Home).0, go(6, None, Dir::End).0), (0, 13));
        assert_eq!(next_card(&rows, None, None, Dir::Down, 2), Some((0, 0)), "選んでいなければ初めから");
        assert_eq!(next_card(&[], None, None, Dir::Down, 2), None);
    }
}
