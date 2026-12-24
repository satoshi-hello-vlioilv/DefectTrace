//! 選んだ欠陥の画像を、ロットの基本情報と一緒に紙に組む（印刷・PDF・画面の見本）。
//!
//! 流れ: 問い合わせの本文（Request）→ ロットと画像から集めた入力（Input。gather）→ 紙面（Doc。layout.rs）→ PDF（pdf.rs）・印刷（print.rs）・JSON。
//! 紙面は 1 つだけ組み、PDF も印刷も画面の見本も同じ紙面から描く（組み立てを 2 つ持たない）。
//!
//! 決めたこと:
//! - 紙面の単位は mm（左上が原点・下へ正）。字の大きさも mm（字の高さ = 字の枠の高さ。下の線〈ベースライン〉は上から ASCENT）。
//! - 字の幅は、字のファイルに依らない見積もり（text_w。全角 1 字 = 1、半角 0.6）で組む。どの字のファイルでも、画面の見本・PDF・
//!   印刷で同じ置き場になる。見積もりより実際の幅が広いとき（字によっては半角の m・W）は、描く側が枠の幅に縮める。
//! - 項目と値の書き方は画面と同じ: ロットの基本情報はサマリ → ロット情報の表示項目（初期の項目が先・足した物が後。画面の grouped と同じ）、
//!   画像の情報の行はカード（card）の表示項目。値は表示項目の書式を当てる（pins::value_text。画面の札と同じ）。
//! - 画像は元の画素のまま（原寸の /img と同じ物。BMP の上下の向きも画面と同じ: images の orient）。枠に縦横比を保って置く。

pub mod font;
mod layout;
pub mod pdf;
#[cfg(windows)]
pub mod print;
pub mod raster;
mod summary;

pub use summary::Summary;

pub use layout::{clip_layout, layout, text_w, ASCENT, CLIP_SCALE};

use crate::app::{App, Reply};
use crate::lot::name_of;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::Path;

/// 用紙。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PaperSize {
    A4,
    A3,
}

impl PaperSize {
    /// 縦置きの幅・高さ（mm）。
    pub fn mm(self) -> (f32, f32) {
        match self {
            PaperSize::A4 => (210.0, 297.0),
            PaperSize::A3 => (297.0, 420.0),
        }
    }
}

/// 1 枚あたりの画像の数の上限（これより多いと、画像が小さすぎて見えない）。
pub const MAX_PER_PAGE: usize = 24;

/// 組み方の選び。
#[derive(Clone, Debug, PartialEq)]
pub struct Opts {
    pub paper: PaperSize,
    pub landscape: bool,
    /// 1 枚あたりの画像の数（1〜MAX_PER_PAGE）
    pub per_page: usize,
    /// 画像ごとに情報の行（カードの表示項目）を付けるか
    pub info: bool,
    /// ロットの 1 枚まとめ（MAP・分類別の件数・候補・代表画像を 1 ページに）
    pub summary: bool,
    pub title: String,
    /// 書き込み（ページの頭の基本情報の下に出す。改行で段を分ける）
    pub note: String,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { paper: PaperSize::A4, landscape: false, per_page: 4, info: true, summary: false, title: String::new(), note: String::new() }
    }
}

/// 画像の在りか（ロットの中の画像の種類 g〈img・fm_img〉・塊 cab・名前）と原寸の画素の数（分からなければ 0）。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImgRef {
    pub g: String,
    pub cab: String,
    pub name: String,
    pub px_w: u32,
    pub px_h: u32,
}

/// 画像 1 枚の題と情報（カードと同じ物）。
#[derive(Clone, Debug, Default)]
pub struct Cell {
    /// 欠陥データがあれば「欠陥No:12」、無ければ「cab/name」
    pub title: String,
    /// 分類（名前・記号・記号の色）。欠陥データが無ければ None
    pub kind: Option<(String, String, String)>,
    /// 面（名前・色）
    pub side: Option<(String, String)>,
    /// 情報の行（名前・値。値は書式を当てた字）
    pub rows: Vec<(String, String)>,
    /// この PC の所見（書いてあるときだけ、情報の行の下に出す）
    pub note: String,
}

/// 紙面を組む入力（ロットと画像から集めた物。layout はこれだけを見る）。
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub opts: Opts,
    /// ロット（右上・下の帯）: ロットNo。無ければフォルダの名前
    pub lot: String,
    /// ロットの基本情報（名前・値）
    pub head: Vec<(String, String)>,
    pub images: Vec<ImgRef>,
    /// images と同じ順
    pub cells: Vec<Cell>,
    /// 作った日時（下の帯）
    pub made: String,
    /// 1 枚まとめの中身（opts.summary のときだけ）
    pub summary: Option<Summary>,
}

/// 字の揃え。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    Center,
    Right,
}

/// 紙面に置く物（mm）。色は "#rrggbb"。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Item {
    /// 字（1 行）: 枠の左上 (x, y)・幅 w・字の大きさ size（枠の高さ）。枠に入らない字は組むときに … で切ってある
    Text {
        x: f32,
        y: f32,
        w: f32,
        size: f32,
        text: String,
        bold: bool,
        align: Align,
        color: String,
    },
    /// 画像（Doc.images の番号 src）を枠 (x, y, w, h) に描く（枠は縦横比を合わせてある）
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        src: usize,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: String,
    },
    /// 四角（width > 0 なら線を引く。fill があれば塗る）
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        width: f32,
        color: String,
        fill: Option<String>,
    },
    /// 同じ色で塗る図形の集まり（MAP の点・記号。頂点の並び。数千個でも 1 つの物として描く）
    Polys {
        polys: Vec<Vec<[f32; 2]>>,
        color: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Page {
    pub items: Vec<Item>,
}

/// 用紙の向きを当てた大きさ（mm）。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Paper {
    pub size: PaperSize,
    pub landscape: bool,
    pub w: f32,
    pub h: f32,
}

/// 紙面（ページの並び）。画面の見本・PDF・印刷が描く物。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Doc {
    pub paper: Paper,
    pub pages: Vec<Page>,
    pub images: Vec<ImgRef>,
    pub title: String,
}

impl Doc {
    /// 紙面に出る字（PDF が埋める字を集める）。
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.pages.iter().flat_map(|p| &p.items).filter_map(|it| match it {
            Item::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
    }
}

/// 色の字（"#rgb"・"#rrggbb"・"rgb(r,g,b)"。ロットの面と分類の色は rgb() の形）→ (r, g, b)。
pub fn parse_color(c: &str) -> Option<(u8, u8, u8)> {
    let c = c.trim();
    if let Some(h) = c.strip_prefix('#') {
        let n = |s: &str| u8::from_str_radix(s, 16).ok();
        return match h.len() {
            3 => Some((n(&h[0..1].repeat(2))?, n(&h[1..2].repeat(2))?, n(&h[2..3].repeat(2))?)),
            6 => Some((n(&h[0..2])?, n(&h[2..4])?, n(&h[4..6])?)),
            _ => None,
        };
    }
    let inner = c.strip_prefix("rgba(").or_else(|| c.strip_prefix("rgb("))?.strip_suffix(')')?;
    let v: Vec<u8> = inner.split(',').take(3).filter_map(|x| x.trim().parse::<f32>().ok()).map(|x| x.clamp(0.0, 255.0) as u8).collect();
    (v.len() == 3).then(|| (v[0], v[1], v[2]))
}

/// 紙面の色（"#rrggbb"）→ (r, g, b)。読めなければ黒。
pub fn rgb(c: &str) -> (u8, u8, u8) {
    parse_color(c).unwrap_or((0, 0, 0))
}

/// 色の字を紙面の形（"#rrggbb"）にそろえる。読めなければ空（組むときに既定の色）。
fn hex(c: &str) -> String {
    parse_color(c).map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}")).unwrap_or_default()
}

// ---------------------------------------------------------------- 問い合わせ

/// 選んだ画像 1 つ（画像の種類 g・塊・名前）。
pub type Pick = (String, String, String);

/// 本文（POST /api/report/layout・pdf・print で同じ）:
/// `{lot, g?, images: [{cab, name, g?} | "cab/name"], paper?: "A4"|"A3", landscape?, per_page?, info?, title?, note?, hwnd?, summary?, pitch?, pairs?}`
/// - g: 画像の種類の既定（"img"。画像ごとの g が先）。images は紙に並べる順
/// - summary: true なら 1 枚まとめ（images が空なら、代表画像を選ぶ。per_page は代表画像の数）。pitch・pairs は画面と同じ条件（問い合わせの字）
/// - hwnd: 印刷の小窓の持ち主の窓（Windows。無ければ前にある窓）
pub fn parse(b: &Value) -> Result<(String, Vec<Pick>, Opts), String> {
    let lot = b["lot"].as_str().filter(|s| !s.is_empty()).ok_or("lot がありません")?.to_string();
    let g0 = b["g"].as_str().filter(|s| !s.is_empty()).unwrap_or("img");
    let mut picks = vec![];
    for v in b["images"].as_array().into_iter().flatten() {
        let (g, cab, name) = match v {
            Value::String(k) => {
                let (c, n) = k.split_once('/').ok_or_else(|| format!("画像の名前が正しくありません: {k}"))?;
                (g0, c, n)
            }
            o => (o["g"].as_str().unwrap_or(g0), o["cab"].as_str().unwrap_or(""), o["name"].as_str().unwrap_or("")),
        };
        let ok = |x: &str| !x.is_empty() && x != "." && x != ".." && !x.contains(['/', '\\']);
        if !(ok(g) && ok(cab) && ok(name)) {
            return Err(format!("画像の名前が正しくありません: {v}"));
        }
        picks.push((g.to_string(), cab.to_string(), name.to_string()));
    }
    let d = Opts::default();
    let opts = Opts {
        paper: match b["paper"].as_str().unwrap_or("A4") {
            "A3" | "a3" => PaperSize::A3,
            "A4" | "a4" => PaperSize::A4,
            p => return Err(format!("用紙 {p} は使えません（A4・A3）")),
        },
        landscape: b["landscape"].as_bool().unwrap_or(d.landscape),
        per_page: b["per_page"].as_u64().map(|n| n as usize).unwrap_or(d.per_page).clamp(1, MAX_PER_PAGE),
        info: b["info"].as_bool().unwrap_or(d.info),
        summary: b["summary"] == true,
        title: b["title"].as_str().unwrap_or("").trim().to_string(),
        note: b["note"].as_str().unwrap_or("").trim_end().to_string(),
    };
    Ok((lot, picks, opts))
}

/// 表示項目の行（ロット情報の pinned の 1 つ）を、名前と書式を当てた値にする。
fn pin_pair(p: &Value, pins: &[Value]) -> (String, String) {
    let s = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let def = pins.iter().find(|x| x["id"] == p["id"]).cloned().unwrap_or(Value::Null);
    (s(&p["label"]), crate::pins::value_text(&def, &s(&p["value"]), p["num"].as_f64()))
}

/// 初期の項目を先に、足した項目を後に（画面の grouped と同じ並び）。
fn grouped(list: Vec<Value>, ini: &[Value]) -> Vec<Value> {
    let (a, b): (Vec<Value>, Vec<Value>) = list.into_iter().partition(|p| ini.iter().any(|q| q["id"] == p["id"]));
    a.into_iter().chain(b).collect()
}

/// 本文 → 紙面を組む入力（ロットの基本情報・画像ごとの題と情報・画素の数）。
pub fn gather(app: &App, b: &Value) -> Result<Input, Reply> {
    let bad = |e: String| Reply::error(400, &e);
    let (lot, mut picks, opts) = parse(b).map_err(bad)?;
    let info = app.lot_info(&lot)?;
    let res = app.lots.get(&lot, &app.cfg, app.program.as_ref()).map_err(|e| Reply::error(404, &e))?;
    let summary = if opts.summary { Some(summary::gather(app, b, &lot, &res, &opts, &mut picks)?) } else { None };
    let pins = app.pins.snapshot();
    let ini_v = app.handle("GET", "/api/pins/default", "", &[]).and_then(|r| serde_json::from_slice::<Value>(&r.body).ok());
    let ini: Vec<Value> = ini_v.as_ref().and_then(|v| v["pins"].as_array().cloned()).unwrap_or_default();
    // 頭: 設備・作業日時（画面のロット情報の始めと同じ）→ サマリ → ロット情報
    let eq = app.cfg.eq_of(Path::new(&lot));
    let mark = crate::marks::id(&eq, &name_of(Path::new(&lot)));
    let s = |k: &str| info[k].as_str().unwrap_or("").to_string();
    let mut head = vec![("設備".to_string(), eq), ("作業日時".to_string(), format!("{} {}", s("date"), s("time")).trim().to_string())];
    let pinned: Vec<Value> = info["pinned"].as_array().cloned().unwrap_or_default();
    for place in ["summary", "lot"] {
        let these: Vec<Value> = pinned.iter().filter(|p| p["place"] == place).cloned().collect();
        head.extend(grouped(these, &ini).iter().map(|p| pin_pair(p, &pins)));
    }
    let state = app.marks.state(&mark);
    if !state.is_empty() {
        head.push(("確認の印".into(), crate::marks::label(&state).into()));
    }
    // 画像: カードと同じ題（欠陥No・分類・面）と情報の行（card の表示項目）
    let cpins: Vec<Value> = grouped(pins.iter().filter(|p| p["place"] == "card").cloned().collect(), &ini);
    let det = res.dat("DETECT_INFO");
    let (mut images, mut cells) = (vec![], vec![]);
    let job = app.images.job(Path::new(&lot), true).map_err(|e| Reply::error(404, &e))?;
    let jr = job.with(&app.images);
    let mut maps: Vec<(String, std::sync::Arc<crate::app::ImgMap>)> = vec![];
    for (g, cab, name) in picks {
        let m = match maps.iter().find(|(k, _)| *k == g) {
            Some((_, m)) => m.clone(),
            None => {
                let m = app.image_map(&lot, &g)?;
                maps.push((g.clone(), m.clone()));
                m
            }
        };
        let key = format!("{cab}/{name}");
        let mut cell = Cell { title: key.clone(), ..Default::default() };
        if let Some(&di) = m.map.get(&key) {
            let c = app.card_of(&res, &det, di, &cpins);
            let t = |k: &str| c[k].as_str().unwrap_or("").to_string();
            if !c["no"].is_null() {
                cell.title = format!("欠陥No:{}", pin_value(&c["no"]));
            }
            cell.kind = Some((t("kname"), if t("kmark").is_empty() { "●".into() } else { t("kmark") }, hex(&t("kcolor"))));
            cell.side = Some((t("sname"), hex(&t("scolor"))));
            cell.rows = cpins
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let v = pin_value(&c["vals"][i]);
                    (p["label"].as_str().unwrap_or("").to_string(), crate::pins::value_text(p, &v, c["nums"][i].as_f64()))
                })
                .collect();
        }
        // この PC の所見（その画像に書いた物）
        cell.note = app.marks.note(&mark, &g, &key);
        let (w, h) = match jr.image_head(&g, &cab, &name) {
            (w, h, _) if w > 0 && h > 0 => (w as u32, h as u32),
            // BMP でない画像（JPEG・PNG など）は頭を読む
            _ => jr
                .original(&g, &cab, &name)
                .ok()
                .and_then(|(_, b)| image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?.into_dimensions().ok())
                .unwrap_or((0, 0)),
        };
        images.push(ImgRef { g, cab, name, px_w: w, px_h: h });
        cells.push(cell);
    }
    let made = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    // 紙のロットは、人が呼ぶロットNo（条件の XML）。無いロットだけ、フォルダの名前
    let lot_label = lot_no(&info).unwrap_or_else(|| s("lot"));
    Ok(Input { opts, lot: lot_label, head, images, cells, made, summary })
}

/// ロットの情報（/api/info の答え）からロットNo を取る: 条件の XML（cond/COND*.xml）の roll_info の最初のコメント
/// （既定の表示項目「ロットNo」と同じ所）。無ければ表示項目の「ロットNo」。紙・画面（転写・ピッチ計算の検索）で同じ物を使う。
pub fn lot_no(info: &Value) -> Option<String> {
    let text = |v: Option<&Value>| match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(x) => x.to_string(),
    };
    let from_xml = info.get("xml").and_then(Value::as_array).and_then(|xs| {
        xs.iter().filter(|x| text(x.get("name")).to_lowercase().starts_with("cond/cond")).find_map(|x| {
            x.get("items")?.as_array()?.iter().find_map(|it| {
                let k = text(it.get(0));
                (k.ends_with("roll_info/comments/comment[0]@value") || k.ends_with("roll_info/comments/comment@value"))
                    .then(|| text(it.get(1)).trim().to_string())
                    .filter(|v| !v.is_empty())
            })
        })
    });
    from_xml.or_else(|| {
        info.get("pinned")?.as_array()?.iter().find_map(|p| {
            (text(p.get("label")).replace(['.', '．', ' '], "") == "ロットNo")
                .then(|| text(p.get("value")).trim().to_string())
                .filter(|v| !v.is_empty())
        })
    })
}

/// 値の字（JSON の字・数。null は空）。
fn pin_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// 紙面の画像を読む（原寸。BMP の向きは画面と同じ）。読めなければ None（描く側が「画像を読めません」の枠にする）。
pub fn loader<'a>(app: &'a App, lot: &str) -> impl Fn(&ImgRef) -> Option<crate::thumb::Raster> + 'a {
    let job = app.images.job(Path::new(lot), true).ok();
    move |r: &ImgRef| {
        let jr = job.as_ref()?.with(&app.images);
        jr.original(&r.g, &r.cab, &r.name).ok().and_then(|(_, b)| crate::thumb::decode(&b).ok())
    }
}

/// 印刷・PDF の問い合わせ:
/// - POST /api/report/layout → 紙面（Doc の JSON）
/// - POST /api/report/pdf → PDF のバイト（application/pdf）
/// - POST /api/report/print → 印刷の小窓で印刷先を選んで印刷する（Windows だけ）。{ok, pages, printer} か {ok: false, cancelled: true}
pub fn api(app: &App, method: &str, path: &str, b: &Value) -> Result<Reply, Reply> {
    if method != "POST" {
        return Err(Reply::error(405, "POST で問い合わせてください"));
    }
    match path {
        "/api/report/layout" => Ok(Reply::json(&json!(layout(&gather(app, b)?)))),
        "/api/report/pdf" => {
            let (doc, f) = (layout(&gather(app, b)?), font_of(app)?);
            let bytes = pdf::write(&doc, &f, &loader(app, b["lot"].as_str().unwrap_or(""))).map_err(|e| Reply::error(500, &e))?;
            Ok(Reply::bytes("application/pdf", bytes, "no-store"))
        }
        "/api/report/print" => print_api(app, b),
        _ => Err(Reply::error(404, "知らない問い合わせです")),
    }
}

/// 画像のコピー・保存の絵（POST /api/clip。本文は印刷と同じ {lot, g?, images}）→ PNG。
/// info（既定）: 上にロットの 1 行、画像の下に情報の行と所見。info: false で 1 枚なら、検査の画像そのまま（原寸）。
pub fn clip(app: &App, b: &Value) -> Result<Reply, Reply> {
    let fail = |e: String| Reply::error(500, &e);
    let (lot, picks, _) = parse(b).map_err(|e| Reply::error(400, &e))?;
    if picks.is_empty() || picks.len() > MAX_PER_PAGE {
        return Err(Reply::error(400, &format!("1 度に写せるのは {MAX_PER_PAGE} 枚までです（いま {} 枚）", picks.len())));
    }
    let load = loader(app, &lot);
    let png = |r: &crate::thumb::Raster| raster::png(r).map(|b| Reply::bytes("image/png", b, "no-store")).map_err(fail);
    if let ([(g, cab, name)], Some(false)) = (picks.as_slice(), b["info"].as_bool()) {
        let one = ImgRef { g: g.clone(), cab: cab.clone(), name: name.clone(), px_w: 0, px_h: 0 };
        return png(&load(&one).ok_or_else(|| fail("画像を読めません".into()))?);
    }
    let mut inp = gather(app, b)?;
    if inp.opts.title.is_empty() {
        let v = |k: &str| inp.head.iter().find(|h| h.0 == k).map(|h| h.1.as_str()).unwrap_or("");
        inp.opts.title = format!("{}　{}　{}", v("設備"), inp.lot, v("作業日時")).trim().to_string();
    }
    let doc = clip_layout(&inp);
    let font = font_of(app)?;
    png(&raster::draw(&doc, 0, CLIP_SCALE, &font, &load).map_err(fail)?)
}

fn font_of(app: &App) -> Result<std::sync::Arc<font::FontFile>, Reply> {
    font::find(&app.cfg.str("report_font")).map_err(|e| Reply::error(500, &e))
}

#[cfg(windows)]
fn print_api(app: &App, b: &Value) -> Result<Reply, Reply> {
    let doc = layout(&gather(app, b)?);
    let f = font_of(app)?;
    let hwnd = b["hwnd"].as_i64().unwrap_or(0) as isize;
    match print::print(&doc, &f.family, hwnd, &loader(app, b["lot"].as_str().unwrap_or(""))) {
        Ok(Some(printer)) => Ok(Reply::json(&json!({"ok": true, "pages": doc.pages.len(), "printer": printer}))),
        Ok(None) => Ok(Reply::json(&json!({"ok": false, "cancelled": true}))),
        Err(e) => Err(Reply::error(500, &e)),
    }
}

#[cfg(not(windows))]
fn print_api(_app: &App, _b: &Value) -> Result<Reply, Reply> {
    Err(Reply::error(501, NO_PRINT))
}

/// Windows 以外の答え。
pub const NO_PRINT: &str = "この PC では印刷できません（PDF に保存してください）";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_is_read() {
        let (lot, picks, o) = parse(&json!({"lot": "/x", "images": ["0001/3.bmp", {"cab": "0002", "name": "4.bmp", "g": "fm_img"}],
            "paper": "A3", "landscape": true, "per_page": 99, "title": " 題 "}))
        .unwrap();
        assert_eq!(lot, "/x");
        assert_eq!(picks[0], ("img".into(), "0001".into(), "3.bmp".into()));
        assert_eq!(picks[1], ("fm_img".into(), "0002".into(), "4.bmp".into()));
        assert_eq!((o.paper, o.landscape, o.per_page, o.info, o.title.as_str()), (PaperSize::A3, true, MAX_PER_PAGE, true, "題"));
        assert!(parse(&json!({"lot": "/x", "images": ["../a"]})).is_err(), "名前の外へ出られない");
        assert!(parse(&json!({"lot": "/x", "images": [{"cab": "..", "name": "a"}]})).is_err());
        assert!(parse(&json!({"lot": "/x", "paper": "B5"})).is_err());
        assert!(parse(&json!({})).is_err());
    }

    #[test]
    fn colors_are_read() {
        assert_eq!(rgb("#c62828"), (0xc6, 0x28, 0x28));
        assert_eq!(rgb("#333"), (0x33, 0x33, 0x33));
        assert_eq!(rgb("red"), (0, 0, 0));
        assert_eq!(hex("rgb(30,90,168)"), "#1e5aa8", "ロットの面の色の形");
        assert_eq!(hex("#333"), "#333333");
        assert_eq!(hex("x"), "");
    }
}
