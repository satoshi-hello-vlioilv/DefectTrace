//! ロットの 1 枚まとめ: 欠陥 MAP・分類別の件数・転写とピッチの候補・代表画像と所見を、紙 1 枚に自動で並べる。
//!
//! 頭（ロットの基本情報・書き込み）・下の帯・画像の升目は、選んだ画像を並べる紙面（layout.rs）と同じ物を使う。
//! 数は画面と同じ所から取る: 件数はロット情報の分類別（lot::class_summary）、位置は place.rs、候補は /api/pairs・/api/pitch
//! （画面で選んだ条件をそのまま渡す）、ロールは rolls::rolls_of。
//!
//! 代表画像（画面が選んで渡さないとき）: 所見を書いた画像が先、次に、多い分類から順に面積のいちばん大きい欠陥を 1 枚ずつ。
//! 分類が少なければ 2 周目（2 番目に大きい欠陥）へ。

use super::layout::*;
use super::{hex, Align, Doc, Input, Item, Opts, Page, Pick};
use crate::app::{App, Reply};
use crate::dat::V;
use crate::lot::{self, LotRes};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// 分類 1 つの行。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub mark: String,
    pub color: String,
    /// 表・裏の件数
    pub sides: [i64; 2],
    pub total: i64,
}

/// MAP の点（表 0・裏 1、OS からの mm、m、kinds の位置）。
pub type Dot = (usize, f64, f64, usize);

/// 候補の 1 行（見出しと中身）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Find {
    pub label: String,
    pub text: String,
    /// 右の端にそろえて出す字（ロールの径。名前が長くても切らさない）
    pub end: String,
}

/// 1 枚まとめの中身。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// 分類（多い順）
    pub kinds: Vec<Row>,
    pub dots: Vec<Dot>,
    /// 検査幅（mm）・検査長（m）
    pub width: f64,
    pub len_m: f64,
    pub finds: Vec<Find>,
    /// 代表画像の選び方（見出しに添える）
    pub how: String,
}

/// 1 枚に載せる代表画像の数の上限（これより多いと、画像が小さすぎて見えない）。
pub const MAX_IMAGES: usize = 8;
/// ピッチ候補を載せる数・1 つの候補に添えるロールの数。
const PITCHES: usize = 3;
const ROLLS: usize = 2;

/// 問い合わせ 1 つの答え（画面と同じ道で聞く）。
fn ask(app: &App, method: &str, path: &str, query: &str, body: &Value) -> Value {
    app.handle(method, path, query, body.to_string().as_bytes())
        .filter(|r| r.status < 400)
        .and_then(|r| serde_json::from_slice(&r.body).ok())
        .unwrap_or(Value::Null)
}

/// ロットからまとめの中身を集める。picks が空なら、代表画像を選んで入れる。
pub(super) fn gather(app: &App, b: &Value, lot: &str, res: &LotRes, opts: &Opts, picks: &mut Vec<Pick>) -> Result<Summary, Reply> {
    let det = res.dat("DETECT_INFO");
    let at: Vec<crate::place::At> = crate::place::defects(res, &det).collect();
    // 件数（ロット情報の分類別と同じ数）。面ごとの数は名前で表・裏に寄せる
    let cs = lot::class_summary(res);
    let mut kinds: Vec<(i64, Row)> = vec![];
    for r in cs["rows"].as_array().into_iter().flatten() {
        let mut sides = [0i64; 2];
        for (g, n) in r["sides"].as_object().into_iter().flatten() {
            let back = cs["sides"][g]["name"].as_str().unwrap_or("").contains('裏') as usize;
            sides[back] += n.as_i64().unwrap_or(0);
        }
        let total = r["total"].as_i64().unwrap_or(sides[0] + sides[1]);
        let t = |k: &str| r[k].as_str().unwrap_or("").to_string();
        if total > 0 {
            let row = Row { name: t("name"), mark: t("mark"), color: hex(&t("color")), sides, total };
            kinds.push((r["kind"].as_str().and_then(|k| k.parse().ok()).unwrap_or(-1), row));
        }
    }
    kinds.sort_by_key(|k| std::cmp::Reverse(k.1.total));
    let order: HashMap<i64, usize> = kinds.iter().enumerate().map(|(i, k)| (k.0, i)).collect();
    let dots = at.iter().map(|d| (d.side as usize, d.x, d.y, order.get(&d.kind).copied().unwrap_or(usize::MAX))).collect();
    let insp = res.dat("INSP_INFO");
    let n = |k: &str, s: f64| insp.first().and_then(|r| lot::to_num(lot::rec_get(res, &insp, r, k).as_ref(), Some(s))).unwrap_or(0.0);
    let g = b["g"].as_str().filter(|g| !g.is_empty()).unwrap_or("img");
    let base = format!("lot={}&g={}", crate::app::quote(lot), crate::app::quote(g));
    let cond = |k: &str| b[k].as_str().filter(|s| !s.is_empty()).map(|s| format!("{base}&{s}")).unwrap_or_else(|| base.clone());
    let one = b["pairs"].as_str().is_some_and(|q| q.split('&').any(|x| x == "one=1"));
    let mut how = "選んだ画像".to_string();
    if picks.is_empty() {
        // 1 つの欠陥が何枚にも写っていれば、代表の 1 枚だけから選ぶ（似た絵で埋めない）
        let joined = if one { crate::likeness::bursts(app, lot, g)? } else { Default::default() };
        let rest: HashSet<usize> = joined.iter().flat_map(|v| v[1..].iter().copied()).collect();
        let lone: Vec<_> = at.iter().filter(|d| !rest.contains(&d.i)).cloned().collect();
        *picks = pick(app, lot, g, res, &lone, &order, opts.per_page.min(MAX_IMAGES))?;
        how = "所見のある画像・分類ごとに面積の大きい欠陥".into();
    }
    picks.truncate(MAX_IMAGES);
    let pitch = ask(app, "GET", "/api/pitch", &cond("pitch"), &Value::Null);
    let pairs = ask(app, "GET", "/api/pairs", &cond("pairs"), &Value::Null);
    let chains = pitch["chains"].as_array().cloned().unwrap_or_default();
    let dias: Vec<Value> = chains.iter().take(PITCHES).map(|c| c["dia"].clone()).collect();
    let eq = app.cfg.eq_of(std::path::Path::new(lot));
    let rolls = ask(app, "POST", "/api/calc/rolls", "", &json!({"dias": dias, "eq": eq}));
    Ok(Summary {
        kinds: kinds.into_iter().map(|k| k.1).collect(),
        dots,
        width: n("@insp_width", 1.0),
        len_m: n("insp_end_y", 0.001),
        finds: finds(&pairs, &chains, &rolls["rolls"], cs["unread"] == true),
        how,
    })
}

/// 代表画像を n 枚まで選ぶ。
fn pick(
    app: &App,
    lot: &str,
    g: &str,
    res: &LotRes,
    at: &[crate::place::At],
    order: &HashMap<i64, usize>,
    n: usize,
) -> Result<Vec<Pick>, Reply> {
    let m = app.image_map(lot, g)?;
    let rev = m.rev();
    let p = std::path::Path::new(lot);
    let id = crate::marks::id(&app.cfg.eq_of(p), &lot::name_of(p));
    // 所見のある画像（いまの画像の種類の物。鍵は 種類|塊/名前）
    let mut keys: Vec<String> = app
        .marks
        .notes(&id)
        .into_iter()
        .filter_map(|(k, _)| k.strip_prefix(&format!("{g}|")).map(str::to_string))
        .filter(|k| m.map.contains_key(k))
        .collect();
    let det = res.dat("DETECT_INFO");
    let area = |i: usize| det.get(&det.records[i], "area_mm").and_then(V::num).unwrap_or(0.0);
    let mut by: BTreeMap<usize, Vec<(f64, &String)>> = BTreeMap::new();
    for d in at {
        if let Some(k) = rev.get(&d.i) {
            by.entry(order.get(&d.kind).copied().unwrap_or(usize::MAX)).or_default().push((area(d.i), k));
        }
    }
    for v in by.values_mut() {
        v.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
    }
    let rounds = by.values().map(Vec::len).max().unwrap_or(0).min(n);
    for r in 0..rounds {
        keys.extend(by.values().filter_map(|v| v.get(r)).map(|x| x.1.clone()));
    }
    let mut seen = HashSet::new();
    keys.retain(|k| seen.insert(k.clone()));
    keys.truncate(n);
    Ok(keys.iter().filter_map(|k| k.split_once('/')).map(|(c, f)| (g.to_string(), c.to_string(), f.to_string())).collect())
}

/// 転写とピッチの候補の行。無いことも書く（調べていないのか、無かったのかを迷わせない）。
fn finds(pairs: &Value, chains: &[Value], rolls: &Value, unread: bool) -> Vec<Find> {
    let row = |label: &str, text: String| Find { label: label.into(), text, end: String::new() };
    if unread {
        return vec![row("候補", "欠陥データを読めないため、調べていません".into())];
    }
    let np = pairs["pairs"].as_array().map(Vec::len).unwrap_or(0);
    let mut out = vec![row("転写候補", if np > 0 { format!("{np} 組（表と裏の同じ幅位置）") } else { "なし".into() })];
    if chains.is_empty() {
        out.push(row("ピッチ候補", "なし".into()));
    }
    for (i, c) in chains.iter().take(PITCHES).enumerate() {
        let f = |k: &str| c[k].as_f64().unwrap_or(0.0);
        let place = format!("幅 {:.0} mm・{:.0}〜{:.0} m", f("x"), f("y0"), f("y1"));
        out.push(row(&format!("ピッチ候補 {}", i + 1), format!("{:.3} m・{} 点・推定径 φ{:.0} mm", f("pitch"), c["n"], f("dia"))));
        out.push(row("", place));
        // ロールは 1 行に 1 本（長い名前も切らない）
        let names = roll_names(&rolls[i], ROLLS);
        for (j, (text, end)) in names.into_iter().enumerate() {
            out.push(Find { label: if j == 0 { "径の近いロール" } else { "" }.into(), text, end });
        }
    }
    if chains.len() > PITCHES {
        out.push(row("", format!("ほか {} 件", chains.len() - PITCHES)));
    }
    out
}

/// ロールの候補（設備と名前・径。1 本ずつ。多ければ最後に「ほか n 本」、無ければ「なし」）。
fn roll_names(rolls: &Value, take: usize) -> Vec<(String, String)> {
    let all: Vec<(String, String)> = rolls
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let max = r["max"].as_f64().unwrap_or(0.0);
            let dia = r["min"].as_f64().filter(|m| *m < max).map_or(format!("φ{max:.0}"), |m| format!("φ{m:.0}〜{max:.0}"));
            (format!("{} {}", r["equipment"].as_str().unwrap_or(""), r["name"].as_str().unwrap_or("")), dia)
        })
        .collect();
    let mut s: Vec<(String, String)> = all.iter().take(take).cloned().collect();
    if all.len() > take {
        s.push((format!("ほか {} 本", all.len() - take), String::new()));
    }
    if s.is_empty() {
        s.push(("登録の中になし".into(), String::new()));
    }
    s
}

// ---------------------------------------------------------------- 紙面

/// 見出しの字・行の高さ（mm）
const HEADING: f32 = 3.2;
const HEADING_H: f32 = 5.2;
const LINE_H: f32 = 4.4;
/// 分類の表に出す行の数（それより少ない分類は「ほか」にまとめる）
const KINDS: usize = 8;

/// 枠（mm）。
#[derive(Clone, Copy)]
struct Bx {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// 記号（● ▲ ▼ ■ ◆ ★）を頂点の並びにする（MAP と同じ形の決め方）。
fn shape(mark: &str, x: f32, y: f32, r: f32) -> Vec<[f32; 2]> {
    let round = |n: usize, k: &dyn Fn(usize) -> f32| -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / n as f32;
                [x + k(i) * a.cos(), y + k(i) * a.sin()]
            })
            .collect()
    };
    match mark {
        "▲" | "△" => vec![[x, y - r * 1.15], [x + r, y + r * 0.85], [x - r, y + r * 0.85]],
        "▼" => vec![[x, y + r * 1.15], [x + r, y - r * 0.85], [x - r, y - r * 0.85]],
        "■" | "□" => {
            vec![[x - r * 0.9, y - r * 0.9], [x + r * 0.9, y - r * 0.9], [x + r * 0.9, y + r * 0.9], [x - r * 0.9, y + r * 0.9]]
        }
        "◆" | "◇" => round(4, &|_| r * 1.2),
        "★" | "☆" => round(10, &|i| if i % 2 == 1 { r * 0.5 } else { r * 1.25 }),
        _ => round(12, &|_| r),
    }
}

/// 見出し（左の太字と、右の添え書き）。→ 中身の上の端
fn heading(it: &mut Vec<Item>, b: Bx, t: &str, sub: &str) -> f32 {
    let used = text(it, b.x, b.y, b.w, HEADING, t, true, Align::Left, INK);
    text(it, b.x + used + 3.0, b.y + (HEADING - SMALL) * ASCENT, (b.w - used - 3.0).max(0.0), SMALL, sub, false, Align::Left, SUB);
    line(it, b.x, b.y + HEADING + 0.9, b.x + b.w, b.y + HEADING + 0.9, 0.2, LINE);
    b.y + HEADING_H
}

/// 欠陥 MAP（表・裏の帯。横は OS からの幅位置、縦は長さ）。
fn map(it: &mut Vec<Item>, b: Bx, s: &Summary) {
    let top = heading(it, b, "欠陥 MAP", "横: OS からの幅 mm・縦: 長さ m");
    let (axis, foot, gap, name) = (11.0, 3.6, 3.0, 3.6);
    let (y0, h) = (top + name, b.y + b.h - top - name - foot);
    let lw = (b.w - axis - gap) / 2.0;
    if h <= 5.0 || lw <= 5.0 {
        return;
    }
    let wide = s.dots.iter().map(|d| d.1).fold(s.width, f64::max).max(1.0);
    let long = s.dots.iter().map(|d| d.2).fold(s.len_m, f64::max).max(1.0);
    for k in 0..=4 {
        let y = y0 + h * k as f32 / 4.0;
        let label = format!("{:.0}", long * k as f64 / 4.0);
        text(it, b.x, y - SMALL * 0.5, axis - 1.2, SMALL, &label, false, Align::Right, SUB);
    }
    let r = match s.dots.len() {
        0..=200 => 0.85,
        201..=2000 => 0.6,
        _ => 0.4,
    };
    let mut by: BTreeMap<usize, Vec<Vec<[f32; 2]>>> = BTreeMap::new();
    // 同じ所（記号の半分より近い）の同じ分類は 1 つだけ描く（何万点でも紙の上の見え方は同じ）
    let mut seen = HashSet::new();
    for (side, label) in ["表面", "裏面"].iter().enumerate() {
        let x0 = b.x + axis + side as f32 * (lw + gap);
        let n = s.dots.iter().filter(|d| d.0 == side).count();
        text(it, x0, top, lw, SMALL, &format!("{label}　{n} 件"), true, Align::Left, INK);
        it.push(Item::Rect { x: x0, y: y0, w: lw, h, width: 0.25, color: NO_SIDE.into(), fill: None });
        for k in 1..4 {
            line(it, x0, y0 + h * k as f32 / 4.0, x0 + lw, y0 + h * k as f32 / 4.0, 0.1, LINE2);
        }
        text(it, x0, y0 + h + 0.8, lw / 2.0, SMALL, "0", false, Align::Left, SUB);
        text(it, x0 + lw / 2.0, y0 + h + 0.8, lw / 2.0, SMALL, &format!("{wide:.0}"), false, Align::Right, SUB);
        let (iw, ih) = (lw - 2.0 * r - 0.6, h - 2.0 * r - 0.6);
        for d in s.dots.iter().filter(|d| d.0 == side) {
            let x = x0 + r + 0.3 + (d.1.max(0.0) / wide) as f32 * iw;
            let y = y0 + r + 0.3 + (d.2.max(0.0) / long) as f32 * ih;
            if seen.insert((side, d.3, (x / r * 2.0) as i32, (y / r * 2.0) as i32)) {
                by.entry(d.3).or_default().push(shape(s.kinds.get(d.3).map(|k| k.mark.as_str()).unwrap_or("●"), x, y, r));
            }
        }
    }
    // 少ない分類を上に描く（多い分類に隠れない）
    for (k, polys) in by {
        it.push(Item::Polys { polys, color: color_of(s.kinds.get(k)) });
    }
}

fn color_of(k: Option<&Row>) -> String {
    k.map(|k| k.color.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| INK.into())
}

/// 分類別の件数（記号・名前・表・裏・計。多い順、9 種類目からは「ほか」）。→ 下の端
fn counts(it: &mut Vec<Item>, b: Bx, s: &Summary) -> f32 {
    let total: i64 = s.kinds.iter().map(|k| k.total).sum();
    let mut y = heading(it, b, "分類別の件数", &format!("計 {total} 件・{} 種類", s.kinds.len()));
    let nw = 12.0;
    let cols = [b.x + b.w - 3.0 * nw, b.x + b.w - 2.0 * nw, b.x + b.w - nw];
    let nums = |it: &mut Vec<Item>, y: f32, v: [String; 3], size: f32, color: &str| {
        for (i, t) in v.iter().enumerate() {
            text(it, cols[i], y, nw, size, t, i == 2 && size == VALUE, Align::Right, color);
        }
    };
    nums(it, y, ["表".into(), "裏".into(), "計".into()], LABEL, SUB);
    y += LINE_H - 0.6;
    let mut rows: Vec<Row> = s.kinds.iter().take(KINDS).cloned().collect();
    if s.kinds.len() > KINDS {
        let mut rest = Row { name: format!("ほか {} 種類", s.kinds.len() - KINDS), ..Default::default() };
        for k in &s.kinds[KINDS..] {
            rest.sides = [rest.sides[0] + k.sides[0], rest.sides[1] + k.sides[1]];
            rest.total += k.total;
        }
        rows.push(rest);
    }
    for k in &rows {
        if !k.mark.is_empty() {
            it.push(Item::Polys { polys: vec![shape(&k.mark, b.x + 1.6, y + VALUE / 2.0, 1.1)], color: color_of(Some(k)) });
        }
        text(it, b.x + 4.4, y, b.w - 4.4 - 3.0 * nw, VALUE, &k.name, false, Align::Left, INK);
        nums(it, y, [k.sides[0].to_string(), k.sides[1].to_string(), k.total.to_string()], VALUE, INK);
        line(it, b.x, y + LINE_H - 0.9, b.x + b.w, y + LINE_H - 0.9, 0.1, LINE2);
        y += LINE_H;
    }
    if rows.is_empty() {
        text(it, b.x, y, b.w, VALUE, "欠陥はありません", false, Align::Left, SUB);
        y += LINE_H;
    }
    y
}

/// 転写・ピッチの候補（入る行まで）。
fn found(it: &mut Vec<Item>, b: Bx, s: &Summary) {
    if b.h < HEADING_H + LINE_H {
        return;
    }
    let mut y = heading(it, b, "転写・ピッチの候補", "");
    let lab = 19.0;
    for f in &s.finds {
        if y + VALUE > b.y + b.h {
            break;
        }
        text(it, b.x, y + (VALUE - LABEL) * ASCENT, lab - 1.0, LABEL, &f.label, false, Align::Left, SUB);
        // 右の字（径）の場所を先に取り、残りに名前を入れる。入らなければ字を小さくする
        let end = if f.end.is_empty() { 0.0 } else { text(it, b.x + lab, y, b.w - lab, VALUE, &f.end, false, Align::Right, INK) + 2.0 };
        let w = (b.w - lab - end).max(0.0);
        let size = if (f.label.is_empty() && f.end.is_empty()) || text_w(&f.text, VALUE) > w { LABEL } else { VALUE };
        text(it, b.x + lab, y, w, size, &f.text, false, Align::Left, INK);
        y += LINE_H;
    }
}

/// 1 枚まとめの紙面（縦置き: 上に MAP と数、下に代表画像。横置き: 左に MAP と数、右に代表画像）。
pub(super) fn layout(inp: &Input, s: &Summary) -> Doc {
    let p = paper(inp);
    let (mut items, top) = head(inp, &p);
    let (x0, cw, area) = (MARGIN, p.w - 2.0 * MARGIN, p.h - MARGIN - FOOTER - 3.4 - top);
    let (a, pics) = if inp.opts.landscape {
        let w = (cw - 2.0 * GAP) * 0.6;
        (Bx { x: x0, y: top, w, h: area }, Bx { x: x0 + w + 2.0 * GAP, y: top, w: cw - w - 2.0 * GAP, h: area })
    } else {
        // 上（MAP と数）は数の列に要る高さまで。残りは画像を大きく
        let rows = s.kinds.len().clamp(1, KINDS + 1) + s.finds.len() + 1;
        let h = (2.0 * HEADING_H + 2.0 + rows as f32 * LINE_H).clamp(area * 0.36, area * 0.5);
        (Bx { x: x0, y: top, w: cw, h }, Bx { x: x0, y: top + h + GAP, w: cw, h: area - h - GAP })
    };
    let left = (a.w - 2.0 * GAP) * 0.5;
    map(&mut items, Bx { w: left, ..a }, s);
    let right = Bx { x: a.x + left + 2.0 * GAP, w: a.w - left - 2.0 * GAP, ..a };
    let y = counts(&mut items, right, s) + 2.0;
    found(&mut items, Bx { y, h: a.y + a.h - y, ..right }, s);
    let y = heading(&mut items, pics, "代表画像", &s.how);
    if inp.images.is_empty() {
        text(&mut items, pics.x, y, pics.w, VALUE, "画像はありません", false, Align::Left, SUB);
    } else {
        let h = pics.y + pics.h - y;
        // 1 枚に何枚も並べるので、情報の行は付けない（題〈欠陥No・分類・面〉と所見だけ）
        let g = grid_of(inp, inp.images.len(), pics.w, h, 0);
        for (i, img) in inp.images.iter().enumerate() {
            let (x, y) = (pics.x + (i % g.cols) as f32 * (g.cw + GAP), y + (i / g.cols) as f32 * (g.ch + GAP));
            cell(&mut items, &g, x, y, &inp.cells[i], img, i);
        }
    }
    items.extend(foot(inp, &p, 1, 1));
    Doc { paper: p, pages: vec![Page { items }], images: inp.images.clone(), title: title_of(inp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_say_when_there_is_nothing() {
        let f = finds(&json!({"pairs": []}), &[], &Value::Null, false);
        assert_eq!((f[0].text.as_str(), f[1].text.as_str()), ("なし", "なし"));
        let ch = [json!({"pitch": 1.948, "n": 6, "x": 412.0, "y0": 100.0, "y1": 900.0, "dia": 620.1})];
        let rolls = json!([[{"equipment": "LS3", "name": "デフレクタ", "max": 640, "min": 600}, {"equipment": "CAL", "name": "A", "max": 620, "min": null}, {"equipment": "CAL", "name": "B"}]]);
        let f = finds(&json!({"pairs": [[1, 2]]}), &ch, &rolls, false);
        assert_eq!(f[0].text, "1 組（表と裏の同じ幅位置）");
        assert_eq!(f[1].text, "1.948 m・6 点・推定径 φ620 mm");
        assert_eq!(f[2].text, "幅 412 mm・100〜900 m");
        let rows: Vec<[&str; 3]> = f[3..].iter().map(|x| [x.label.as_str(), &x.text, &x.end]).collect();
        assert_eq!(rows, [["径の近いロール", "LS3 デフレクタ", "φ600〜640"], ["", "CAL A", "φ620"], ["", "ほか 1 本", ""]]);
        assert!(finds(&Value::Null, &[], &Value::Null, true)[0].text.contains("読めない"));
    }
}
