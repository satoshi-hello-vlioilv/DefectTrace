//! 並び・まとめの画面（LotScope の lotlist.js と同じ形）: まとまりの見出し行・件数の行の段の帯・
//! 「表の見せ方」の小窓の「並び・まとめ」の段・見出しの右クリックの「この列でまとめる」。
//! 行の並べ直しとまとまりの一覧（画面に依らない計算）は `arrange`。
//!
//! 色は LotScope と同じ: 見出し行は藍の淡い面（段が深いほど淡い）、段の札は藍の濃さで段の深さ、
//! 繰り返しを省いた面は段が浅いほど濃い（見出しの札と同じ並び）。件数の行の段の札は青緑（並べ替えの札と同じ形）。

use super::arrange::{self, Arrange, Deco, Ent, Kind, Level, LOOKS, LOT_ORDER, MAX_COLLAPSED, MAX_LEVELS};
use super::*;
use crate::keys::{KeySpot, Spot};

/// 段の深さ 1 つぶんの字下げ（px。LotScope の --ind × 16px）
pub(super) const IND: f32 = 16.;
/// まとまりの中の行の左の細い線（この見出しの下）
pub(super) const CHILD_BAR: u32 = 0xa9bfd6;
/// まとまりの最後の行の下の線
pub(super) const LAST_LINE: u32 = 0xc9d8e8;
/// 見出し行の面（段の深さ 0・1・2 以上）と、指を乗せたとき
const HEAD_BG: [u32; 3] = [0xe3ecf5, 0xeef3f9, 0xf5f8fb];
const HEAD_HOVER: u32 = 0xd9e5f1;
/// 段の札（地・字。段の深さ 0・1・2 以上）
const CHIP: [(u32, u32); 3] = [(pal::H_INPUT, 0xffffff), (0xc9d8ea, 0x244569), (0xe3ebf4, 0x3f6591)];
/// 件数の行の段の札（青緑）
const LV_LINE: u32 = 0xbfe3de;
const LV_BG: u32 = 0xf1faf8;
const LV_INK: u32 = 0x1d5f5a;
const LV_SEP: u32 = 0x7fbfb7;
const LV_HOVER: u32 = 0xd8f1ee;
/// 番号の丸（その中の並び）
const CIRCLED: [&str; 4] = ["①", "②", "③", "④"];

/// 繰り返しを省いた面の色（段が浅いほど濃い）。
pub(super) fn blk(d: usize) -> u32 {
    [0xe8eff7, 0xf0f5fa, 0xf6f9fc][d.min(2)]
}

/// 先頭の列の左の細い線（at: 何段目の位置に）。
pub(super) fn ind_bar(at: usize, color: u32) -> Div {
    div().absolute().top_0().bottom_0().left(px(at as f32 * IND)).w(px(3.)).bg(rgb(color))
}

/// 見出しを付けないときの、まとまりの切れ目の線（上の段ほど濃い・太い）。
pub(super) fn cut_line(d: usize) -> Div {
    let (h, c) = match d {
        0 => (2., 0x9fb4c8),
        1 => (1., 0xc3d3e2),
        _ => (1., 0xd3dfe9),
    };
    div().absolute().top_0().left_0().right_0().h(px(h)).bg(rgb(c))
}

/// 件数の丸い札（白地・藍の字）。
pub(super) fn count_pill(text: String, why: &'static str) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("pill:{text}:{why}")))
        .flex_none()
        .px(u(7.))
        .rounded(u(999.))
        .bg(rgb(pal::PANE))
        .text_color(rgb(pal::H_INPUT))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::EXTRA_BOLD)
        .tooltip(tip(why))
        .child(text)
}

impl LotTable {
    // ---------------------------------------------------------------- 覚え

    /// 描く前に覚えから読む（表ごと）。
    pub(super) fn read_arrange(&mut self, cx: &App) {
        let all: HashMap<String, Arrange> = pref(cx, arrange::ARRANGE_KEY).unwrap_or_default();
        self.arr = all.get(&self.tgt).cloned().unwrap_or_default().clean();
        let shut: HashMap<String, Vec<String>> = pref(cx, arrange::COLLAPSED_KEY).unwrap_or_default();
        self.shut = shut.get(&self.tgt).map(|v| v.iter().cloned().collect()).unwrap_or_default();
        if let Some(q) = self.qs.as_mut() {
            q.arr = self.arr.clone();
        }
    }

    /// 描くための「いま」の鍵に入れる（段・見せ方が変われば作り直す）。
    pub(super) fn arrange_sig(&self) -> String {
        serde_json::to_string(&self.arr).unwrap_or_default()
    }

    /// 品質異常: ロットを「並べ替えの順」で集めるのは中身がロットを 1 か所に集められるときだけ（いまはロット表だけ）。
    fn lot_order_ok(&self) -> bool {
        self.qs.is_none()
    }

    /// 効いている段（この表にある列だけ）。
    pub(super) fn levels(&mut self) -> Vec<Level> {
        let t = self.table();
        self.levels_in(&t)
    }

    pub(super) fn levels_in(&self, t: &Table) -> Vec<Level> {
        let all = t.all_columns();
        self.arr.active(|c| all.iter().any(|x| x == c))
    }

    /// 並び・まとめを変える。reload: 並びが変わる（品質異常は中身に並べさせて 1 頁目から読み直す）。
    pub(super) fn put_arrange(&mut self, a: Arrange, reload: bool, cx: &mut Context<Self>) {
        let a = a.clean();
        let mut all: HashMap<String, Arrange> = pref(cx, arrange::ARRANGE_KEY).unwrap_or_default();
        if a == Arrange::default() {
            all.remove(&self.tgt);
        } else {
            all.insert(self.tgt.clone(), a.clone());
        }
        set_pref(cx, arrange::ARRANGE_KEY, &all);
        self.arr = a;
        if let Some(q) = self.qs.as_mut() {
            q.arr = self.arr.clone();
        }
        self.view = None;
        if reload && self.qs.is_some() {
            self.q_reload(cx);
        }
        cx.notify();
    }

    fn set_levels(&mut self, levels: Vec<Level>, cx: &mut Context<Self>) {
        let a = Arrange { levels, ..self.arr.clone() };
        self.put_arrange(a, true, cx);
    }

    /// この列でまとめる（いまの段の下に足す）・外す。
    /// 列の値でまとめているか（下の案内）。
    /// 品質異常・作業実績で、当たる行が 0 件か
    pub fn no_hits(&self) -> bool {
        self.qs.as_ref().is_some_and(|q| q.count == Some(0))
    }

    pub fn grouped(&self) -> bool {
        !self.arr.levels.is_empty()
    }

    pub(super) fn group_by(&mut self, c: &str, on: bool, cx: &mut Context<Self>) {
        let mut lv = self.arr.levels.clone();
        if on {
            if lv.len() >= MAX_LEVELS {
                model(cx).update(cx, |m, cx| m.set_status(format!("まとめる段は{MAX_LEVELS}つまでです"), true, cx));
                return;
            }
            if !lv.iter().any(|l| l.column == c) {
                lv.push(Level::new(c, c == self.lot_col));
            }
            let name = self.table().label(c).to_string();
            model(cx).update(cx, |m, cx| m.set_status(format!("「{name}」でまとめました（表の見せ方で段の順を変えられます）"), false, cx));
        } else {
            lv.retain(|l| l.column != c);
        }
        self.set_levels(lv, cx);
    }

    fn set_level_dir(&mut self, c: &str, dir: &str, cx: &mut Context<Self>) {
        let lv = self.arr.levels.iter().map(|l| if l.column == c { Level { dir: dir.into(), ..l.clone() } } else { l.clone() }).collect();
        self.set_levels(lv, cx);
    }

    /// 段を、別の段の前（after: 後ろ）へ動かす。
    fn move_level(&mut self, c: &str, to: &str, after: bool, cx: &mut Context<Self>) {
        if c == to {
            return;
        }
        let mut lv = self.arr.levels.clone();
        let Some(from) = lv.iter().position(|l| l.column == c) else { return };
        let item = lv.remove(from);
        let at = lv.iter().position(|l| l.column == to).map_or(lv.len(), |i| i + usize::from(after));
        lv.insert(at, item);
        self.set_levels(lv, cx);
    }

    /// 見せ方だけ（並びは変わらないので読み直さない）。
    fn set_look_kind(&mut self, heads: bool, suppress: bool, cx: &mut Context<Self>) {
        let a = Arrange { heads, suppress, ..self.arr.clone() };
        self.put_arrange(a, false, cx);
    }

    /// 撮影の場面: 設備 › 不良名 でまとめる（heads・suppress: 見せ方、shut: 先頭のまとまりを畳む、look: 小窓を開く）。
    pub(super) fn group_demo(&mut self, heads: bool, suppress: bool, shut: bool, look: bool, cx: &mut Context<Self>) {
        let levels = ["設備", "不良名"].iter().map(|c| Level::new(c, false)).collect();
        self.put_arrange(Arrange { levels, heads, suppress }, true, cx);
        if shut {
            self.save_shut(cx, |l| l.push("0:CR1".into()));
        }
        if look {
            self.toggle_look(cx);
        }
    }

    // ---------------------------------------------------------------- 行の並べ直し

    /// 段の値が同じ行を隣り合わせ、描く物（見出し行・行）の一覧を作る。返すのは（並べ直した行・描く物・段の列）。
    /// ロット表は手元で段の列を先頭のキーにして並べ直す（中の順は見出しで決めた並べ替え）。品質異常は中身が段の列から並べて
    /// 返すので、読んである行の中で同じ値をまとめるだけ（読み替えで字を変えた列など、中身が同じ鍵で並べられない列でも 1 つに）。
    pub(super) fn group_rows(&self, t: &Table, rows: Vec<Arc<Row>>) -> (Vec<Arc<Row>>, Vec<Ent>, Vec<String>) {
        let lv = self.levels_in(t);
        if lv.is_empty() || rows.is_empty() {
            return (rows, vec![], vec![]);
        }
        let cols: Vec<String> = lv.iter().map(|l| l.column.clone()).collect();
        let lot = self.lot_col.clone();
        let paths = |rows: &[Arc<Row>]| -> Vec<Vec<String>> {
            rows.iter()
                .enumerate()
                .map(|(i, r)| cols.iter().map(|c| arrange::path_key(&t.cell(c, r).text, *c == lot, i)).collect())
                .collect()
        };
        let p = paths(&rows);
        let order = if self.qs.is_some() {
            arrange::cluster(&p)
        } else {
            let keys: Vec<Vec<SortVal>> = rows.iter().map(|r| cols.iter().map(|c| sort_val(t, c, r)).collect()).collect();
            let dirs: Vec<&str> = lv.iter().enumerate().map(|(d, l)| arrange::dir_of(l, d, &lot, self.lot_order_ok())).collect();
            arrange::order_by_levels(&keys, &p, &dirs, sort_cmp)
        };
        let rows: Vec<Arc<Row>> = order.iter().map(|&i| rows[i].clone()).collect();
        let ents = arrange::entries(&paths(&rows), self.arr.heads, self.arr.suppress);
        (rows, ents, cols)
    }

    /// 品質異常の中身へ渡す並べ替え: 段の列（上から。書式が丸める列は同じ丸め方の鍵）→ 見出しで決めた並べ替え（段の列は除く）。
    /// 合わせて MAX_SORTS まで（LotScope の effectiveSorts）。
    pub(super) fn effective_sorts(&mut self) -> Vec<Value> {
        let t = self.table();
        let lv = self.levels_in(&t);
        let mut out: Vec<Value> = lv
            .iter()
            .enumerate()
            .map(|(d, l)| {
                let mut v = json!({ "column": l.column, "dir": arrange::dir_of(l, d, &self.lot_col, false) });
                let k = arrange::level_key_kind(t.l.formats.get(&l.column));
                if !k.is_empty() {
                    v["key"] = json!(k);
                }
                v
            })
            .collect();
        if let Some(q) = self.qs.as_ref() {
            out.extend(
                q.sorts.iter().filter(|s| !lv.iter().any(|l| l.column == s.column)).map(|s| json!({ "column": s.column, "dir": s.dir })),
            );
        }
        out.truncate(quality::MAX_SORTS);
        out
    }

    /// まとめているときの列の幅（内容に合わせる列だけ。手で決めた幅は動かさない）:
    /// - 先頭の列: 行は段の深さぶん字下げするので、その分を足す。見出し行の札（▾・段の名前・値・件数）が入る幅も取る。
    /// - 見出しを付けずに繰り返しを省くとき: 段の列は面の始まりに値と件数を並べるので、件数の札のぶんを足す。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fit_group_widths(
        &mut self,
        t: &Table,
        cols: &[String],
        widths: &mut [f32],
        rows: &[Arc<Row>],
        ents: &[Ent],
        lv: &[String],
        window: &mut Window,
    ) {
        if ents.is_empty() || cols.is_empty() {
            return;
        }
        let pad = self.look.pad;
        let ind = (lv.len() as f32) * IND + 4.;
        let most = |w: f32| w.min(columns::W_MAX);
        // 先頭の列は、手で幅を決めていても見出し行の札（▾・段の名前・値・件数）が切れない幅まで広げる（まとめている間だけ）
        {
            let mut need = if t.l.width(&cols[0]).is_none() { widths[0] + ind } else { widths[0] };
            if self.arr.heads {
                for e in ents.iter().take(400) {
                    let Kind::Head { depth: d, start, end } = e.kind else { continue };
                    let Some(r) = rows.get(start) else { continue };
                    let lc = &lv[d];
                    let chip = self.measure(t.label(lc), true, window) * 0.9 + 12. + 6.;
                    let v = t.cell(lc, r).text;
                    // 値は 13px の極太で描く（測るのは 12.5px の太字）。字の大きさと太さの差を見込む
                    let val =
                        self.measure(if v.trim().is_empty() { "（空欄）" } else { v.as_str() }, true, window) * (13. / 12.5) * 1.08 + 4.;
                    let pill = self.measure(&format!("{}件", end - start), true, window) * 0.9 + 14. + 8.;
                    need = need.max(pad * 2. + d as f32 * IND + 4. + 18. + chip + val + pill);
                }
            }
            widths[0] = most(need.ceil()).max(widths[0]);
        }
        // ほかの列の見出し行には「n通り」が出る。内容に合わせる列は、いちばん大きいまとまりの「n通り」が入る幅にする
        if self.arr.heads {
            let big = ents
                .iter()
                .filter_map(|e| match e.kind {
                    Kind::Head { start, end, .. } => Some(end - start),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            if big > 1 {
                let w = (self.measure(&format!("{big}通り"), false, window) + pad * 2. + 2.).ceil();
                for (j, c) in cols.iter().enumerate().skip(1) {
                    if t.l.width(c).is_none() {
                        widths[j] = most(widths[j].max(w));
                    }
                }
            }
        }
        if self.arr.suppress && !self.arr.heads {
            for (j, c) in cols.iter().enumerate() {
                if lv.contains(c) && t.l.width(c).is_none() {
                    let pill = self.measure(&format!("{}件", rows.len()), true, window) * 0.9 + 14. + 6.;
                    widths[j] = most((widths[j] + pill).ceil());
                }
            }
        }
    }

    // ---------------------------------------------------------------- 畳む

    fn save_shut(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Vec<String>)) {
        let mut all: HashMap<String, Vec<String>> = pref(cx, arrange::COLLAPSED_KEY).unwrap_or_default();
        let mut list = all.remove(&self.tgt).unwrap_or_default();
        change(&mut list);
        if list.len() > MAX_COLLAPSED {
            list.drain(..list.len() - MAX_COLLAPSED);
        }
        self.shut = list.iter().cloned().collect();
        if !list.is_empty() {
            all.insert(self.tgt.clone(), list);
        }
        set_pref(cx, arrange::COLLAPSED_KEY, &all);
        if let Some(v) = self.view.as_mut() {
            v.shown = arrange::shown(&v.ents, &self.shut);
        }
        cx.notify();
    }

    /// まとまりを開く・畳む（覚えるのは段の値。読み直しても畳んだまま）。
    fn toggle_group(&mut self, key: &str, cx: &mut Context<Self>) {
        let close = !self.shut.contains(key);
        let key = key.to_string();
        self.save_shut(cx, |l| {
            l.retain(|k| *k != key);
            if close {
                l.push(key);
            }
        });
    }

    /// 全部開く・全部畳む（いま読んである行の中のまとまり）。
    fn set_all_groups(&mut self, open: bool, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .view
            .as_ref()
            .map(|v| v.ents.iter().filter(|e| matches!(e.kind, Kind::Head { .. })).map(|e| e.key.clone()).collect())
            .unwrap_or_default();
        self.save_shut(cx, |l| {
            l.retain(|k| !keys.contains(k));
            if !open {
                l.extend(keys);
            }
        });
    }

    // ---------------------------------------------------------------- 見出し行

    /// まとまりの見出し行: 先頭の列に ▾・段の札・値・件数（段が深いほど字下げ）。ほかの列は、まとまりの中で同じ値ならその値、
    /// 違えば「n通り」を淡く（畳んでも共通の値は読める）。列の数・幅・固定は行と同じ。どこを押しても畳む・開く。
    pub(super) fn render_head(&self, e: &Ent, grid: &Grid, cx: &mut Context<Self>) -> AnyElement {
        let Grid { t, cols, widths, aligns, sx, .. } = *grid;
        let Kind::Head { depth: d, start, end } = e.kind else { return div().into_any_element() };
        let Some(v) = self.view.as_ref() else { return div().into_any_element() };
        let rs = &v.rows[start.min(v.rows.len())..end.min(v.rows.len())];
        let Some(first) = rs.first() else { return div().into_any_element() };
        let lc = v.lv[d].clone();
        let open = !self.shut.contains(&e.key);
        let f = self.look.freeze.min(cols.len());
        let fw: f32 = widths[..f].iter().sum();
        let row_w = (widths.iter().sum::<f32>() - sx).max(fw);
        let bg = HEAD_BG[d.min(2)];
        let value = t.cell(&lc, first).text;
        let len = rs.len();
        let mut rest = div().absolute().top_0().left(px(fw - sx)).flex().h_full();
        let mut frozen = div().absolute().top_0().left_0().flex().h_full().bg(rgb(bg)).group_hover("lghead", |s| s.bg(rgb(HEAD_HOVER)));
        for (j, c) in cols.iter().enumerate() {
            let mut td = div()
                .id(j)
                .flex_none()
                .w(px(widths[j]))
                .h_full()
                .flex()
                .items_center()
                .px(px(self.look.pad))
                .overflow_hidden()
                .whitespace_nowrap()
                .border_b_1()
                .border_color(rgb(pal::LINE2));
            if j == 0 {
                let (cbg, cink) = CHIP[d.min(2)];
                let shown = if value.trim().is_empty() { "（空欄）".to_string() } else { value.clone() };
                let hidden_col = !cols.contains(&lc);
                td = td
                    .relative()
                    .pl(px(self.look.pad + d as f32 * IND + 4.))
                    .child(ind_bar(d, pal::H_INPUT))
                    .tooltip(tip(format!(
                        "{}: {}（{len}件）\nこのまとまりの行を{}ます",
                        t.label(&lc),
                        shown,
                        if open { "畳み" } else { "開き" }
                    )))
                    .child(div().w(u(18.)).flex_none().text_color(rgb(pal::H_INPUT)).text_size(u(fs::SM)).child(if open {
                        "▾"
                    } else {
                        "▸"
                    }))
                    .child(
                        div()
                            .flex_none()
                            .mr(u(6.))
                            .px(u(6.))
                            .rounded(u(4.))
                            .bg(rgb(cbg))
                            .text_color(rgb(cink))
                            .text_size(u(fs::XS))
                            .font_weight(FontWeight::BOLD)
                            .when(hidden_col, |d| d.italic())
                            .child(t.label(&lc).to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_color(rgb(if value.trim().is_empty() { pal::FAINT } else { pal::TXT }))
                            .child(shown),
                    )
                    .child(count_pill(format!("{len}件"), "このまとまりの行（読んである行の中）").ml(u(8.)));
            } else if let Some(Deco::Rep(ld)) = v.lv.iter().position(|x| x == c).and_then(|k| e.deco.get(k).copied()) {
                // 外側の段の値は外側の見出しにある（面にする）
                td = td.bg(rgb(blk(ld))).border_color(rgb(blk(ld)));
            } else {
                let mut texts: Vec<String> = rs.iter().map(|r| t.cell(c, r).text).collect();
                if *c == self.lot_col {
                    texts.iter_mut().for_each(|x| *x = x.trim().to_uppercase());
                }
                texts.sort();
                texts.dedup();
                let mut txt = div().w_full().truncate();
                txt = match aligns[j].0.as_str() {
                    "right" => txt.text_right(),
                    "center" => txt.text_center(),
                    _ => txt,
                };
                td = if texts.len() == 1 {
                    let x = t.cell(c, first);
                    td.child(txt.font_weight(FontWeight::BOLD).text_color(rgb(pal::RO_INK)).child(x.text))
                } else {
                    let n = texts.len();
                    td.tooltip(tip(format!("このまとまりの中で {n}通りの値があります（開くと1行ずつ見られます）")))
                        .child(txt.text_color(rgb(pal::FAINT)).child(format!("{n}通り")))
                };
            }
            if j < f {
                frozen = frozen.child(td);
            } else {
                rest = rest.child(td);
            }
        }
        let key = e.key.clone();
        // Enter はたたむ・開く（木の行と違い、← → は表を横に送るのに使う）
        let (me, k2) = (cx.entity().downgrade(), e.key.clone());
        let spot = Spot::default().within(&self.list).run(move |_, cx| {
            let _ = me.update(cx, |this, cx| this.toggle_group(&k2, cx));
        });
        div()
            .id(SharedString::from(format!("lg:{}", e.key)))
            .group("lghead")
            .relative()
            .h(px(self.look.row_h(v.lines)))
            .w(px(row_w))
            .overflow_hidden()
            .bg(rgb(bg))
            .hover(|s| s.bg(rgb(HEAD_HOVER)))
            .text_size(u(fs::MD))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(&key, cx)))
            .child(rest)
            .child(frozen.when(f > 0, |d| {
                d.shadow(vec![gpui::BoxShadow {
                    color: rgb(pal::LINE).into(),
                    offset: point(px(1.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            }))
            .child(div().absolute().top_0().left_0().right_0().h(px(1.)).bg(rgb(LAST_LINE)))
            .key_spot(SharedString::from(format!("lg:{}", e.key)), spot)
            .into_any_element()
    }

    // ---------------------------------------------------------------- 件数の行の段の帯

    /// まとめているあいだ、件数の横にいつも段を出し、その場で直せるようにする（▲▼ を押して入れ替え・× で外す・＋ で足す）。
    pub(super) fn group_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lv = self.levels();
        if lv.is_empty() {
            return None;
        }
        let t = self.table();
        let heads = self.view.as_ref().is_some_and(|v| v.ents.iter().any(|e| matches!(e.kind, Kind::Head { .. })));
        let mut bar = div().flex().flex_none().items_center().gap(u(6.)).child(
            div()
                .id("lgChip")
                .flex_none()
                .px(u(10.))
                .py(u(2.))
                .rounded(u(999.))
                .bg(rgb(0xe3ecf5))
                .text_color(rgb(pal::H_INPUT))
                .text_size(u(fs::SM))
                .font_weight(FontWeight::EXTRA_BOLD)
                .whitespace_nowrap()
                .tooltip(tip("上の段から順に並べ、値が同じ行をまとめています"))
                .child("まとめて表示中"),
        );
        let small_btn = |id: String, label: String, why: String| {
            div()
                .id(SharedString::from(id))
                .flex_none()
                .min_w(u(20.))
                .h(u(20.))
                .px(u(4.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(999.))
                .text_color(rgb(LV_INK))
                .text_size(u(fs::SM))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(LV_HOVER)))
                .tooltip(tip(why))
                .child(label)
        };
        for (k, l) in lv.iter().enumerate() {
            if k > 0 {
                bar = bar.child(div().text_color(rgb(LV_SEP)).font_weight(FontWeight::EXTRA_BOLD).child("›"));
            }
            let name = t.label(&l.column).to_string();
            let dir = arrange::dir_of(l, k, &self.lot_col, self.lot_order_ok()).to_string();
            let (c1, c2) = (l.column.clone(), l.column.clone());
            let next = if dir == "desc" { "asc" } else { "desc" };
            bar = bar.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(3.))
                    .h(u(26.))
                    .pl(u(4.))
                    .pr(u(3.))
                    .border_1()
                    .border_color(rgb(LV_LINE))
                    .rounded(u(999.))
                    .bg(rgb(LV_BG))
                    .text_color(rgb(LV_INK))
                    .text_size(u(fs::SM))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .whitespace_nowrap()
                    .child(
                        div()
                            .size(u(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(u(5.))
                            .bg(rgb(pal::XFER))
                            .text_color(rgb(pal::PANE))
                            .text_size(u(fs::XS))
                            .child((k + 1).to_string()),
                    )
                    .child(name.clone())
                    .child(
                        small_btn(
                            format!("lgDir{k}"),
                            match dir.as_str() {
                                LOT_ORDER => "≡",
                                "desc" => "▼",
                                _ => "▲",
                            }
                            .into(),
                            "押すと ▲ 小さい順／▼ 大きい順 を入れ替えます".into(),
                        )
                        .on_click(cx.listener(move |me, _, _, cx| me.set_level_dir(&c1, next, cx))),
                    )
                    .child(
                        small_btn(format!("lgX{k}"), "×".into(), format!("「{name}」の段を外します"))
                            .on_click(cx.listener(move |me, _, _, cx| me.group_by(&c2, false, cx))),
                    ),
            );
        }
        bar = bar
            .child(
                btn("lgEdit", "＋ 段・見せ方")
                    .border_dashed()
                    .border_color(rgb(LV_SEP))
                    .text_color(rgb(LV_INK))
                    .font_weight(FontWeight::BOLD)
                    .tooltip(tip("段を足す・順を変える・見せ方を変える（表の見せ方を開きます）"))
                    .on_click(cx.listener(|me, _, _, cx| {
                        if !me.look_open {
                            me.toggle_look(cx);
                        }
                    })),
            )
            .when(heads, |d| {
                d.child(btn("lgOpenAll", "全部開く").on_click(cx.listener(|me, _, _, cx| me.set_all_groups(true, cx))))
                    .child(btn("lgShutAll", "全部畳む").on_click(cx.listener(|me, _, _, cx| me.set_all_groups(false, cx))))
            })
            .child(
                btn("lgOff", "まとめない")
                    .tooltip(tip("まとめずに1行ずつ並べます"))
                    .on_click(cx.listener(|me, _, _, cx| me.set_levels(vec![], cx))),
            );
        Some(bar.into_any_element())
    }

    // ---------------------------------------------------------------- 表の見せ方の小窓の「並び・まとめ」

    /// 小窓のいちばん上: 何を・どの順で並べてまとめるか（段の一覧・足す・見せ方・その中の並び）。
    pub(super) fn arrange_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.table();
        let lv = self.levels();
        let set: HashSet<String> = lv.iter().map(|l| l.column.clone()).collect();
        let lot_ok = self.lot_order_ok();
        let mut list = div().flex().flex_col().gap(u(4.));
        if lv.is_empty() {
            list = list.child(
                div()
                    .px(u(10.))
                    .py(u(8.))
                    .rounded(u(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(pal::LINE))
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::SUB))
                    .child("まだまとめていません。下で列を選ぶと、その列の値ごとに並べてまとめます（いくつでも重ねられます）"),
            );
        }
        for (i, l) in lv.iter().enumerate() {
            let name = t.label(&l.column).to_string();
            let dir = arrange::dir_of(l, i, &self.lot_col, lot_ok).to_string();
            let mut dirs: Vec<(&str, &str, &str)> =
                vec![("asc", "▲ 小さい順", "値の小さい順（文字は五十音・ABC 順）"), ("desc", "▼ 大きい順", "値の大きい順")];
            if l.column == self.lot_col && i == 0 && lot_ok {
                dirs.push((
                    LOT_ORDER,
                    "≡ 並べ替えの順",
                    "ロットを、下の「その中の並べ替え」でそのロットのいちばん上に来る行の順に並べます（以前の「ロット番号でまとめる」と同じ）",
                ));
            }
            let mut seg = crate::widgets::seg();
            for (k, (v, txt, why)) in dirs.into_iter().enumerate() {
                let c = l.column.clone();
                seg = seg.child(
                    crate::widgets::seg_btn(SharedString::from(format!("lvDir{i}:{k}")), txt, dir == v)
                        .px(u(8.))
                        .tooltip(tip(why))
                        .on_click(cx.listener(move |me, _, _, cx| me.set_level_dir(&c, v, cx))),
                );
            }
            let (c_drag, c_drop, c_x) = (l.column.clone(), l.column.clone(), l.column.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!("lvLv{i}")))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .ml(px(i as f32 * 14.))
                    .px(u(6.))
                    .py(u(3.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::PANE))
                    .on_drag(DragLevel { col: c_drag, label: name.clone() }, |d, _, _, cx| cx.new(|_| DragLabel(d.label.clone().into())))
                    .drag_over::<DragLevel>(|s, _, _, _| s.border_color(rgb(pal::ACC)).bg(rgb(pal::ACCBG)))
                    .on_drop(cx.listener(move |me, d: &DragLevel, _, cx| {
                        // 上から運んだら後ろへ、下から運んだら前へ
                        let from = me.arr.levels.iter().position(|l| l.column == d.col);
                        let to = me.arr.levels.iter().position(|l| l.column == c_drop);
                        let after = matches!((from, to), (Some(f), Some(t)) if f < t);
                        me.move_level(&d.col, &c_drop, after, cx);
                    }))
                    .child(div().text_color(rgb(pal::FAINT)).cursor_grab().child("⠿"))
                    .child(
                        div()
                            .size(u(20.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .rounded(u(5.))
                            .bg(rgb(pal::XFER))
                            .text_color(rgb(pal::PANE))
                            .text_size(u(fs::XS))
                            .font_weight(FontWeight::BOLD)
                            .child((i + 1).to_string()),
                    )
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::BOLD).child(name.clone()))
                    .child(seg)
                    .child(
                        crate::widgets::btn_mini(SharedString::from(format!("lvLvX{i}")), "×")
                            .tooltip(tip(format!("「{name}」の段を外します")))
                            .on_click(cx.listener(move |me, _, _, cx| me.group_by(&c_x, false, cx))),
                    ),
            );
        }
        // 足す: 押すと、まとめられる列の一覧（表の並びの順）
        let full = lv.len() >= MAX_LEVELS;
        let add_label = if lv.is_empty() {
            "＋ まとめる列を足す… ▾".to_string()
        } else {
            format!("＋ {}段目にまとめる列を足す… ▾", lv.len() + 1)
        };
        let add = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .child(if full {
                crate::widgets::btn_off("lvAdd", add_label).tooltip(tip(format!("まとめる段は{MAX_LEVELS}つまでです"))).into_any_element()
            } else {
                btn("lvAdd", add_label)
                    .on_click(cx.listener(|me, _, _, cx| {
                        me.lv_pick = !me.lv_pick;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .when(!lv.is_empty(), |d| {
                d.child(
                    btn("lvClear", "まとめない")
                        .tooltip(tip("まとめるのをやめ、1行ずつ並べます"))
                        .on_click(cx.listener(|me, _, _, cx| me.set_levels(vec![], cx))),
                )
            });
        let pick = (self.lv_pick && !full).then(|| {
            let cols: Vec<String> = t.ordered(&t.all_columns(), &self.lot_col).into_iter().filter(|c| !set.contains(c)).collect();
            let mut p = div()
                .id("lvPick")
                .key_spot("lvPick", Spot::default())
                .flex()
                .flex_wrap()
                .gap(u(4.))
                .max_h(u(132.))
                .overflow_y_scroll()
                .p(u(6.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .rounded(u(6.))
                .bg(rgb(pal::SURFACE_2));
            for (k, c) in cols.into_iter().enumerate() {
                let label = format!("{}{}", t.label(&c), if c == self.lot_col { "（ロット番号）" } else { "" });
                p = p.child(btn_mini_pick(k, label).on_click(cx.listener(move |me, _, _, cx| {
                    me.lv_pick = false;
                    me.group_by(&c, true, cx);
                })));
            }
            p
        });
        // 見せ方: 小さな表の絵で、押す前に結果が分かる
        let mut looks = div().flex().gap(u(6.));
        let cur = self.arr.look();
        for (k, name, why, heads, sup) in LOOKS {
            let on = !lv.is_empty() && cur == k;
            looks = looks.child(
                div()
                    .id(SharedString::from(format!("lvLook:{k}")))
                    .key_spot(SharedString::from(format!("lvLook:{k}")), Spot::default())
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(u(3.))
                    .p(u(4.))
                    .rounded(u(8.))
                    .border_color(rgb(if on { pal::H_INPUT } else { pal::LINE }))
                    .map(|d| if on { d.border_2().bg(rgb(0xe3ecf5)) } else { d.border_1().bg(rgb(pal::PANE)) })
                    .tooltip(tip(why))
                    .when(lv.is_empty(), |d| d.opacity(0.45))
                    .when(!lv.is_empty(), |d| {
                        d.cursor_pointer()
                            .hover(|s| s.border_color(rgb(pal::H_INPUT)))
                            .on_click(cx.listener(move |me, _, _, cx| me.set_look_kind(heads, sup, cx)))
                    })
                    .child(look_picture(k))
                    .child(
                        div().text_size(u(fs::SM)).font_weight(if on { FontWeight::EXTRA_BOLD } else { FontWeight::NORMAL }).child(name),
                    ),
            );
        }
        // その中の並び: 見出しで決めた並べ替え（段の列は除く。番号はサーバーへ渡す順）
        let inner: Vec<(String, String)> = if self.qs.is_some() {
            self.qs.as_ref().map_or(vec![], |q| {
                q.sorts.iter().filter(|s| !set.contains(&s.column)).map(|s| (s.column.clone(), s.dir.clone())).collect()
            })
        } else if self.sort.0.is_empty() || set.contains(&self.sort.0) {
            vec![]
        } else {
            vec![(self.sort.0.clone(), if self.sort.1 < 0 { "desc".into() } else { "asc".into() })]
        };
        let mut inner_row = div().flex().flex_wrap().items_center().gap(u(6.));
        if inner.is_empty() {
            inner_row = inner_row.child(div().text_size(u(fs::SM)).text_color(rgb(pal::FAINT)).child(if self.qs.is_some() {
                "見出しを押すと並べ替えます（Shift＋クリックで足す）"
            } else {
                "見出しを押すと並べ替えます"
            }));
        }
        for (k, (c, d)) in inner.iter().enumerate() {
            let n = lv.len() + k;
            let on = n < quality::MAX_SORTS;
            inner_row = inner_row.child(
                div()
                    .id(SharedString::from(format!("lvIn{k}")))
                    .key_spot(SharedString::from(format!("lvIn{k}")), Spot::default())
                    .text_size(u(fs::SM))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(if on { pal::TXT } else { pal::FAINT }))
                    .when(!on, |d| {
                        d.tooltip(tip(format!("並べ替えのキーは段と合わせて{}つまでなので、効いていません", quality::MAX_SORTS)))
                    })
                    .child(format!("{} {} {}", if on { CIRCLED[n] } else { "－" }, t.label(c), if d == "desc" { "▼" } else { "▲" })),
            );
        }
        if !inner.is_empty() {
            inner_row = inner_row.child(btn_mini_named("lvSortClear", "並べ替えを外す").on_click(cx.listener(|me, _, _, cx| {
                if me.qs.is_some() {
                    me.q_set_sorts(vec![], cx);
                } else {
                    me.sort = (String::new(), 1);
                    me.view = None;
                    cx.notify();
                }
            })));
        }
        let sub = |s: &str, small: &str| {
            div()
                .flex()
                .items_baseline()
                .gap(u(8.))
                .pt(u(8.))
                .pb(u(4.))
                .child(div().text_size(u(fs::SM)).font_weight(FontWeight::BOLD).text_color(rgb(pal::SUB)).child(s.to_string()))
                .child(div().text_size(u(fs::XS)).text_color(rgb(pal::FAINT)).child(small.to_string()))
        };
        div()
            .flex()
            .flex_col()
            .pb(u(10.))
            .mb(u(8.))
            .border_b_1()
            .border_color(rgb(pal::LINE2))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(8.))
                    .pb(u(6.))
                    .child(div().font_weight(FontWeight::EXTRA_BOLD).child("並び・まとめ"))
                    .child(div().text_size(u(fs::SM)).text_color(rgb(pal::SUB)).child("上の段から順に並べ、値が同じ行をまとめます")),
            )
            .child(list)
            .child(div().pt(u(6.)).child(add))
            .children(pick.map(|p| div().pt(u(6.)).child(p)))
            .child(sub("見せ方", "押すと、すぐ一覧がこの形になります"))
            .child(looks)
            // その中の並び: 名前と中身（いまの並べ替え・その決め方）を 1 行に（節の見出しにしない: 押す物はここに無く、見出しで決める）
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .pt(u(8.))
                    .child(
                        div()
                            .flex_none()
                            .text_size(u(fs::SM))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(pal::SUB))
                            .child("その中の並び"),
                    )
                    .child(inner_row.flex_1().min_w_0()),
            )
            .into_any_element()
    }
}

/// 段のドラッグ（小窓の段の一覧で順を入れ替える）。
#[derive(Clone)]
pub(super) struct DragLevel {
    col: String,
    label: String,
}

fn btn_mini_pick(k: usize, label: String) -> Stateful<Div> {
    crate::widgets::btn_mini(SharedString::from(format!("lvPick{k}")), label).text_color(rgb(pal::TXT)).bg(rgb(pal::PANE))
}

fn btn_mini_named(id: &'static str, label: &'static str) -> Stateful<Div> {
    crate::widgets::btn_mini(id, label)
}

/// 見せ方の札の絵（小さな 3 行の表。押す前に結果が分かる: 再認 > 想起。LotScope の lookPicture と同じ中身）。
fn look_picture(k: &str) -> Div {
    // 1 行: [セル（字・地・太字）]
    type C = (&'static str, Option<u32>, bool);
    let cell = |(i, (s, bg, bold)): (usize, C)| {
        div()
            .w(u(if i == 0 { 48. } else { 30. }))
            .h(u(14.))
            .px(u(2.))
            .flex()
            .items_center()
            .text_size(u(9.5))
            .line_height(px(12.))
            .overflow_hidden()
            .whitespace_nowrap()
            .when_some(bg, |d, c| d.bg(rgb(c)))
            .when(bold, |d| d.font_weight(FontWeight::EXTRA_BOLD))
            .child(s)
    };
    let row = |cs: [C; 3], head: bool, cut: bool| {
        div()
            .flex()
            .when(head, |d| d.bg(rgb(HEAD_BG[0])).font_weight(FontWeight::BOLD))
            .when(cut, |d| d.border_t_1().border_color(rgb(0x9fb4c8)))
            .children(cs.into_iter().enumerate().map(cell))
    };
    let n = |s| (s, None, false);
    let b0 = blk(0);
    let b1 = blk(1);
    let rows = match k {
        "plain" => vec![
            row([n("L01"), n("CR1"), n("キズ")], false, false),
            row([n("L02"), n("CR1"), n("キズ")], false, false),
            row([n("L03"), n("L-1"), n("汚れ")], false, true),
        ],
        "heads" => vec![
            row([n("▾CR1 2件"), n("CR1"), n("キズ")], true, false),
            row([n(" L01"), n("CR1"), n("キズ")], false, false),
            row([n(" L02"), n("CR1"), n("キズ")], false, false),
        ],
        "merge" => vec![
            row([n("L01"), ("CR1", Some(b0), true), ("キズ", Some(b1), true)], false, false),
            row([n("L02"), ("", Some(b0), false), ("", Some(b1), false)], false, false),
            row([n("L03"), ("L-1", Some(b0), true), ("汚れ", Some(b1), true)], false, true),
        ],
        _ => vec![
            row([n("▾CR1 2件"), n("CR1"), n("キズ")], true, false),
            row([n(" L01"), ("", Some(b0), false), ("", Some(b1), false)], false, false),
            row([n(" L02"), ("", Some(b0), false), ("", Some(b1), false)], false, false),
        ],
    };
    div().flex().flex_col().border_1().border_color(rgb(pal::LINE)).bg(rgb(pal::PANE)).text_color(rgb(pal::RO_INK)).children(rows)
}
