//! 表示列（版 4.14 の lotscope/lotlist-columns.js の中身: 列の出し入れ・並び・表示名・幅・揃え・値の整え方・計算で作る列・読み替え）。
//!
//! 画面（見出しの操作・表示列の窓）は panel.rs と lottable.rs。ここは画面に依らない決まりだけを置く（試験で確かめる）。
//!
//! 層（saved / draft / live）: 保存した設定（この PC の覚え）・表示列の窓で触っている途中（保存するまで）・見出しの取っ手で動かしている途中。
//! 見るときは saved → draft → live の順に上から重ねる（鍵〈order・hidden …〉ごとに、上の層にあればそれを使う）。
//! 値の段取り（WaveLog の cellFormat と同じ）: 作り方の式 → 読み替え（当たればその言葉で確定）→ 当たらなければ値の整え方。

use super::formula::{self, js_trim, text_of, V};
use super::rules::{self, RuleBook, RuleRow};
use dt_core::conversions::{self, Dress};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// 層の鍵（JS の KEYS と同じ順）。
pub const KEYS: [&str; 10] = ["order", "hidden", "widths", "locks", "names", "formats", "aligns", "formulas", "rules", "builds"];
pub const W_MIN: f32 = 20.;
pub const W_MAX: f32 = 900.;
pub const AUTO_MIN: f32 = 30.;
pub const AUTO_MAX: f32 = 320.;
/// 取っ手を離してから保存するまでの待ち（ms。すぐ描き直すと手の下の列が跳ぶ）。
pub const GRIP_SETTLE_MS: u64 = 300;
/// 表の見せ方の「列と文字」（LotScope lotlist-columns.js の cellPad・overflow・freeze・rowGap と同じ決まり）。
/// この PC の覚え（`tableLook`）で、ロット表と品質異常の表で同じ物を使う。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// セルの左右の余白（px。0〜PAD_MAX）
    pub pad: f32,
    /// 入り切らない字（OVERFLOWS の鍵）
    pub overflow: Overflow,
    /// 左に固定する列の数（先頭から。0〜FREEZE_MAX）
    pub freeze: usize,
    /// 行間（GAPS の番号 1〜5）
    pub gap: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Overflow {
    #[default]
    Ellipsis,
    Clip,
    Wrap,
}

pub const PAD_MAX: f32 = 14.;
pub const PAD_DEFAULT: f32 = 10.;
pub const FREEZE_MAX: usize = 4;
/// 行間: [名前, 行の上下の余白 px]（LotScope の GAP と同じ）。
pub const GAPS: [(&str, f32); 5] = [("いちばん詰める", 1.), ("詰める", 2.), ("ふつう", 4.), ("広め", 7.), ("いちばん広い", 11.)];
/// 入り切らない字: [鍵, 名前, 説明]。
pub const OVERFLOWS: [(Overflow, &str, &str); 3] = [
    (Overflow::Ellipsis, "「…」で切る", "入り切らない字を「…」に替えます（元の値はマウスを乗せると出ます）"),
    (Overflow::Clip, "記号なしで切る", "「…」を出さずに列の端で切ります（記号のぶん1〜2字多く見えます）"),
    (Overflow::Wrap, "折り返して全部出す", "入り切らない字を次の行へ折り返します（行が高くなります）"),
];
/// 詰め具合のおすすめ（余白と入り切らない字の組。1 押しで決まる）: [名前, 余白, 入り切らない字]。
pub const PACKS: [(&str, f32, Overflow); 4] = [
    ("ゆったり", 12., Overflow::Ellipsis),
    ("ふつう", 10., Overflow::Ellipsis),
    ("詰める", 4., Overflow::Ellipsis),
    ("最も詰める", 1., Overflow::Clip),
];
/// 字の行の高さ（13px の字 × 1.4）。
pub const LINE_H: f32 = 18.;
/// 折り返すときの行の段の数の上限（表の行は同じ高さで並べるので、いちばん多い行に合わせる）。
pub const WRAP_MAX: usize = 4;

impl Default for Look {
    fn default() -> Self {
        Look { pad: PAD_DEFAULT, overflow: Overflow::Ellipsis, freeze: 1, gap: 3 }
    }
}

impl Look {
    /// 覚えから読んだ値を、決まりの範囲に収める（壊れた覚えでも表が崩れない）。
    pub fn clean(self) -> Self {
        let pad = if self.pad.is_finite() { self.pad.round().clamp(0., PAD_MAX) } else { PAD_DEFAULT };
        Look { pad, overflow: self.overflow, freeze: self.freeze.min(FREEZE_MAX), gap: self.gap.clamp(1, GAPS.len()) }
    }
    /// 行の上下の余白（px）。
    pub fn row_pad(&self) -> f32 {
        GAPS[self.gap.clamp(1, GAPS.len()) - 1].1
    }
    /// 行の高さ（字の段 × lines ＋ 上下の余白 ＋ 線 1px）。
    pub fn row_h(&self, lines: usize) -> f32 {
        LINE_H * lines.max(1) as f32 + self.row_pad() * 2. + 1.
    }
    /// 見出しの段の高さ（行と同じ余白。印の下線のぶん 2px 足す）。
    pub fn head_h(&self) -> f32 {
        (self.row_h(1) + 2.).max(24.)
    }
    /// いまの余白と入り切らない字が、どの詰め具合のおすすめに当たるか。
    pub fn pack(&self) -> Option<usize> {
        PACKS.iter().position(|(_, p, o)| *p == self.pad && *o == self.overflow)
    }
}

/// 数の列か（入っている値の 8 割以上が数）。数の列は数を途中で切らない（いちばん長い数に合わせる）。
pub fn numeric_texts(texts: &[String]) -> bool {
    static R: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = R.get_or_init(|| regex::Regex::new(r"(?i)^[-+]?[\d,]*\.?\d+(e[-+]?\d+)?$").unwrap());
    let filled: Vec<&str> = texts.iter().map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
    !filled.is_empty() && filled.iter().filter(|x| re.is_match(x)).count() as f32 >= filled.len() as f32 * 0.8
}

/// 列の色（この端末だけ・一時的。列を動かすときの目印）: [鍵, 名前, 色, 意味]
pub const TINTS: [(&str, &str, u32, &str); 14] = [
    ("gray", "灰", 0x8a96a0, "目立たせない"),
    ("stone", "石", 0xa39585, "参考"),
    ("teal", "青緑", 0x2f7d78, "転写・注目"),
    ("aqua", "水", 0x3aa6b9, "確認中"),
    ("blue", "青", 0x3a78c2, "情報"),
    ("indigo", "藍", 0x3f5a91, "入力"),
    ("green", "緑", 0x3f8d55, "良い・完了"),
    ("lime", "黄緑", 0x86a83a, "軽い"),
    ("yellow", "黄", 0xd1a92b, "注意"),
    ("orange", "橙", 0xdc7f2a, "要対応"),
    ("brown", "茶", 0x8b5e3c, "保留"),
    ("red", "赤", 0xc0392b, "停止・異常"),
    ("pink", "桃", 0xd35d8e, "特記"),
    ("purple", "紫", 0x7b5ab5, "別扱い"),
];
pub const DATE_PRESETS: [&str; 8] =
    ["yyyy/MM/dd", "yyyy/MM/dd HH:mm", "yyyy/MM/dd HH:mm:ss", "yy/MM/dd HH:mm", "MM/dd", "M月d日", "yyyy年M月d日(ddd)", "HH:mm"];
pub const WIDTH_MODE_NOTE: [(&str, &str); 3] = [
    ("auto", "見出しと実データの先頭40行から幅を決め直します。"),
    ("manual", "入れた幅にします。入り切らない文字は「…」で切り、元の値はマウスを乗せると出ます。"),
    ("locked", "幅を動かしません。見出しの右端の取っ手も掴めなくなります。"),
];
/// 読み替えのルールの色（rules.rs の COLORS）。字のまま見た目に使うので、決まった色だけを通す。
const CELL_COLORS: [&str; 4] = ["ok", "ng", "warn", "muted"];

// ---------------------------------------------------------------- 設定の形

/// 値の整え方（kind: number・datetime・text。無ければそのまま）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Format {
    #[serde(default, deserialize_with = "rules::de_text")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "rules::de_text")]
    pub decimals: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not", deserialize_with = "de_bool")]
    pub thousands: bool,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "rules::de_text")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "rules::de_text")]
    pub suffix: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "rules::de_text")]
    pub pattern: String,
}

fn de_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(b) => b,
        Value::Null => false,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.),
        Value::String(s) => !s.is_empty(),
        _ => true,
    })
}

/// 揃え（data: left・center・right／head: ""・follow・left・center・right）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Align {
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "rules::de_text")]
    pub data: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "rules::de_text")]
    pub head: String,
}

/// 1 つの表の列の設定（形は版 4.14 と同じ JSON。書き出した設定をそのまま読み込める）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
    pub widths: BTreeMap<String, Value>,
    pub locks: Vec<String>,
    pub names: BTreeMap<String, String>,
    pub formats: BTreeMap<String, Format>,
    pub aligns: BTreeMap<String, Align>,
    pub formulas: BTreeMap<String, String>,
    pub rules: BTreeMap<String, String>,
    pub builds: BTreeMap<String, Vec<RuleRow>>,
}

impl Layout {
    /// 幅（設定してあれば px）。
    pub fn width(&self, c: &str) -> Option<f32> {
        self.widths.get(c).and_then(Value::as_f64).map(|w| w as f32)
    }
    pub fn set_width(&mut self, c: &str, w: f32) {
        self.widths.insert(c.into(), Value::from(w.clamp(W_MIN, W_MAX).round() as i64));
    }
    pub fn formula(&self, c: &str) -> &str {
        self.formulas.get(c).map(String::as_str).unwrap_or("")
    }
    pub fn has_formula(&self, c: &str) -> bool {
        !js_trim(self.formula(c)).is_empty()
    }
}

/// 読み込んだ値を、決まった形だけに直す（版 3.52.1: 揃えは決まった言葉、幅は数〈W_MIN〜W_MAX〉）。
fn safe(mut l: Layout) -> Layout {
    l.aligns = l
        .aligns
        .into_iter()
        .filter_map(|(c, a)| {
            let x = Align {
                data: if ["left", "center", "right"].contains(&a.data.as_str()) { a.data } else { String::new() },
                head: if ["", "follow", "left", "center", "right"].contains(&a.head.as_str()) { a.head } else { String::new() },
            };
            (!x.data.is_empty() || !x.head.is_empty()).then_some((c, x))
        })
        .collect();
    l.widths = l
        .widths
        .into_iter()
        .filter_map(|(c, v)| {
            let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))?;
            (n.is_finite() && n > 0.).then(|| (c, Value::from(n.clamp(W_MIN as f64, W_MAX as f64).round() as i64)))
        })
        .collect();
    l
}

/// JSON の物 → 設定（読めない鍵は既定）。
pub fn norm(v: &Value) -> Layout {
    let mut out = Layout::default();
    let Some(o) = v.as_object() else { return out };
    let mut m = Map::new();
    for k in KEYS {
        if let Some(x) = o.get(k).filter(|x| !x.is_null()) {
            m.insert(k.into(), x.clone());
        }
    }
    // 鍵ごとに読む（1 つ壊れていても、ほかは残す）
    for (k, x) in m {
        let mut one = Map::new();
        one.insert(k, x);
        if let Ok(l) = serde_json::from_value::<Layout>(Value::Object(one)) {
            merge(&mut out, &l, &[]);
        }
    }
    out
}

/// b の鍵（keys が空なら、既定でない鍵の全部）を a に写す。
fn merge(a: &mut Layout, b: &Layout, keys: &[&str]) {
    let d = Layout::default();
    let take = |k: &str, differs: bool| if keys.is_empty() { differs } else { keys.contains(&k) };
    if take("order", b.order != d.order) {
        a.order = b.order.clone();
    }
    if take("hidden", b.hidden != d.hidden) {
        a.hidden = b.hidden.clone();
    }
    if take("widths", b.widths != d.widths) {
        a.widths = b.widths.clone();
    }
    if take("locks", b.locks != d.locks) {
        a.locks = b.locks.clone();
    }
    if take("names", b.names != d.names) {
        a.names = b.names.clone();
    }
    if take("formats", b.formats != d.formats) {
        a.formats = b.formats.clone();
    }
    if take("aligns", b.aligns != d.aligns) {
        a.aligns = b.aligns.clone();
    }
    if take("formulas", b.formulas != d.formulas) {
        a.formulas = b.formulas.clone();
    }
    if take("rules", b.rules != d.rules) {
        a.rules = b.rules.clone();
    }
    if take("builds", b.builds != d.builds) {
        a.builds = b.builds.clone();
    }
}

/// 下書き・動かしている途中の層（触った鍵と、その値）。
#[derive(Clone, Debug, Default)]
struct Layer {
    keys: Vec<&'static str>,
    l: Layout,
}

impl Layer {
    fn put(&mut self, src: &Layout, keys: &[&'static str]) {
        merge(&mut self.l, src, keys);
        for k in keys {
            if !self.keys.contains(k) {
                self.keys.push(k);
            }
        }
    }
}

/// 表示列の設定の置き場（ロット表は表が 1 つ: 対象は TARGET。ほかの対象も読み込み・書き出しのために持つ）。
#[derive(Default)]
pub struct Store {
    /// 保存した設定（対象 → JSON。この PC の覚え lotlist.layout）
    pub saved: BTreeMap<String, Value>,
    draft: HashMap<String, Layer>,
    live: HashMap<String, Layer>,
    memo: HashMap<String, (u64, Arc<Layout>)>,
    ver: u64,
    /// 保存した設定が変わった（呼ぶ側が覚えに書く）
    pub saved_changed: bool,
    /// 読み替えルール（名前 → ルール。この PC の覚え lotlist.rules）
    pub rules: RuleBook,
    /// 列の色（対象 → 列 → 鍵。この端末だけ・一時的）
    pub tints: HashMap<String, HashMap<String, String>>,
}

impl Store {
    pub fn new(saved: BTreeMap<String, Value>, rules: RuleBook) -> Store {
        Store { saved, rules, ..Default::default() }
    }

    /// いまの設定（saved → draft → live。変わるまで同じ物を使い回す: 版 4.3.0 の高速化と同じ）。
    pub fn get(&mut self, t: &str) -> Arc<Layout> {
        if let Some((v, l)) = self.memo.get(t) {
            if *v == self.ver {
                return l.clone();
            }
        }
        let mut out = norm(self.saved.get(t).unwrap_or(&Value::Null));
        for layer in [self.draft.get(t), self.live.get(t)].into_iter().flatten() {
            merge(&mut out, &layer.l, &layer.keys);
        }
        let l = Arc::new(safe(out));
        self.memo.insert(t.into(), (self.ver, l.clone()));
        l
    }

    /// 下書きへ（f がいまの設定の写しを直し、keys の鍵だけを下書きに入れる）。
    pub fn stage(&mut self, t: &str, keys: &[&'static str], f: impl FnOnce(&mut Layout)) {
        let mut l = (*self.get(t)).clone();
        f(&mut l);
        self.ver += 1;
        self.draft.entry(t.into()).or_default().put(&l, keys);
    }
    pub fn discard(&mut self, t: &str) {
        self.ver += 1;
        self.draft.remove(t);
    }
    pub fn is_dirty(&self, t: &str) -> bool {
        self.draft.get(t).is_some_and(|d| !d.keys.is_empty())
    }
    /// 保存した設定と本当に違うか（同じ値を入れ直しただけなら違わない。版 3.43.0）。
    pub fn changed_from(&self, t: &str) -> bool {
        let Some(d) = self.draft.get(t) else { return false };
        let base = norm(self.saved.get(t).unwrap_or(&Value::Null));
        let mut x = base.clone();
        merge(&mut x, &d.l, &d.keys);
        x != base
    }
    pub fn save(&mut self, t: &str) {
        let l = (*self.get(t)).clone();
        self.saved.insert(t.into(), serde_json::to_value(l).unwrap_or(Value::Null));
        self.draft.remove(t);
        self.write_saved();
    }
    /// 保存した設定を直に直す（見出しの操作。窓の下書きとは別）。
    pub fn patch(&mut self, t: &str, keys: &[&'static str], f: impl FnOnce(&mut Layout)) {
        let mut cur = (*self.get(t)).clone();
        f(&mut cur);
        let mut base = norm(self.saved.get(t).unwrap_or(&Value::Null));
        merge(&mut base, &cur, keys);
        self.saved.insert(t.into(), serde_json::to_value(base).unwrap_or(Value::Null));
        self.write_saved();
    }
    pub fn hold(&mut self, t: &str, keys: &[&'static str], f: impl FnOnce(&mut Layout)) {
        let mut l = (*self.get(t)).clone();
        f(&mut l);
        self.ver += 1;
        self.live.entry(t.into()).or_default().put(&l, keys);
    }
    pub fn release(&mut self, t: &str) {
        self.ver += 1;
        self.live.remove(t);
    }
    /// 保存した設定を置き換える（初めての表の並び・新しく出た列を隠して足す）。
    pub fn replace(&mut self, t: &str, l: &Layout) {
        self.saved.insert(t.into(), serde_json::to_value(l).unwrap_or(Value::Null));
        self.draft.remove(t);
        self.live.remove(t);
        self.write_saved();
    }
    /// 保存した設定（触っている途中は入れない）。
    pub fn layout_of(&self, t: &str) -> Layout {
        norm(self.saved.get(t).unwrap_or(&Value::Null))
    }
    fn write_saved(&mut self) {
        self.ver += 1;
        self.saved_changed = true;
    }
    /// ルールを変えた（セルの見え方が変わる）。
    pub fn touch(&mut self) {
        self.ver += 1;
    }
    pub fn ver(&self) -> u64 {
        self.ver
    }

    pub fn tint(&self, t: &str, c: &str) -> Option<u32> {
        let k = self.tints.get(t)?.get(c)?;
        TINTS.iter().find(|x| x.0 == k).map(|x| x.2)
    }
    pub fn set_tint(&mut self, t: &str, c: &str, key: &str) {
        let m = self.tints.entry(t.into()).or_default();
        if key.is_empty() {
            m.remove(c);
        } else {
            m.insert(c.into(), key.into());
        }
    }
}

// ---------------------------------------------------------------- 行と値

/// 1 行（ロット）。値は届いた列だけ（無い列はまだ読んでいない）。
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub path: String,
    pub vals: HashMap<String, String>,
    pub error: Option<String>,
}

/// 1 つの表の「いま」（設定と、元のデータの列）。セルを作る道はすべてここを通る（一覧・窓・書き出しで同じ見え方）。
pub struct Table {
    pub l: Arc<Layout>,
    /// 元のデータの列
    pub src: Vec<String>,
    /// 計算列の引き方（中身の 1 か所。品質データの SQL の関数も同じ物を使う）。変換表の列も入れてある
    calc: Arc<formula::Calc>,
    /// 変換表が自動で当たる列（利用者の設定 l には入れない: 保存する設定に混ぜない・表を直せばすぐ替わる）
    auto: Arc<Vec<Dress>>,
    pub rules: Arc<RuleBook>,
}

/// セル（元の値の字・出す字・読み替えの色）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub raw: String,
    pub text: String,
    pub color: &'static str,
}

impl Table {
    pub fn new(l: Arc<Layout>, src: Vec<String>, rules: Arc<RuleBook>) -> Table {
        let (calc, auto) = dressed(&l, &src);
        Table { l, src, calc, auto, rules }
    }

    /// 列 c に自動で当たっている変換表。
    pub fn conv_of(&self, c: &str) -> Option<&Dress> {
        self.auto.iter().find(|d| d.column == c)
    }
    fn added(&self) -> impl Iterator<Item = (&String, &(String, String))> {
        self.auto.iter().filter_map(|d| d.add.as_ref().map(|p| (&d.column, p)))
    }

    /// 元の列と、元に無い作った列（式だけの列）。
    pub fn all_columns(&self) -> Vec<String> {
        let mut out = self.src.clone();
        out.extend(self.l.formulas.keys().filter(|c| !self.src.contains(c)).cloned());
        out.extend(self.added().map(|x| x.0.clone()));
        out
    }
    pub fn is_computed(&self, c: &str) -> bool {
        (self.l.formulas.contains_key(c) && !self.src.iter().any(|s| s == c)) || self.conv_of(c).is_some_and(|d| d.add.is_some())
    }
    pub fn label<'a>(&'a self, c: &'a str) -> &'a str {
        self.l.names.get(c).map(String::as_str).unwrap_or(c)
    }

    /// 式が見る行: 元の値に計算列の値を足し、表示名でも引ける（[表示名] でも [元の名前] でも書ける）。
    /// self（式を持つ列そのもの）は元の値のまま返す: 元の列を作り替える式の [その列] と [この列] は、作り替える前の値。
    pub fn base_row<'a>(&'a self, row: &'a Row, selfc: Option<&'a str>) -> impl Fn(&str) -> V + 'a {
        move |k: &str| self.calc.base(&|k2: &str| row.vals.get(k2).map(|s| V::Str(s.clone())), selfc)(k)
    }

    /// 列 c の元の値（式の列は式の答え）。
    pub fn raw_of(&self, c: &str, row: &Row) -> V {
        self.calc.raw(c, &|k: &str| row.vals.get(k).map(|s| V::Str(s.clone())))
    }

    pub fn format(&self, c: &str, v: &V) -> String {
        format_value(self.l.formats.get(c), v)
    }

    /// 読み替えの条件が見る行。shown は値の整え方の後。[この列] はこの列の値。
    pub fn rule_row<'a>(&'a self, row: &'a Row, c: &'a str, shown: bool) -> impl Fn(&str) -> V + 'a {
        move |k: &str| {
            let k = if k == formula::SELF_KEY {
                c
            } else if row.vals.contains_key(k) || self.calc.has(k) {
                k
            } else {
                self.calc.resolve(k)
            };
            let v = self.raw_of(k, row);
            if shown {
                V::Str(self.format(k, &v))
            } else {
                v
            }
        }
    }

    /// セル（draft: 窓の下書きの読み替え〈行・条件が整え方の後の値を見るか〉。無ければこの列に付けたルール）。
    pub fn cell_with(&self, c: &str, row: &Row, draft: Option<(&[RuleRow], bool)>) -> Cell {
        let raw = self.raw_of(c, row);
        let raw_text = text_of(&raw);
        let (rows, mode): (&[RuleRow], bool) = match draft {
            Some(d) => d,
            None => match self.l.rules.get(c).and_then(|n| self.rules.get(n)) {
                Some(r) => (&r.rows, r.mode == "shown"),
                None => (&[], false),
            },
        };
        if !rows.is_empty() {
            let rr = self.rule_row(row, c, mode);
            if let Some((_, hit)) = rules::match_rows(rows, &rr, c) {
                let txt = rules::text_of(hit, &rr);
                let color = hit.color.as_deref().and_then(|k| CELL_COLORS.iter().find(|x| **x == k)).copied().unwrap_or("");
                return Cell { text: if txt.is_empty() { self.format(c, &raw) } else { txt }, raw: raw_text, color };
            }
        }
        Cell { text: self.format(c, &raw), raw: raw_text, color: "" }
    }
    pub fn cell(&self, c: &str, row: &Row) -> Cell {
        self.cell_with(c, row, None)
    }

    /// 計算列 c の式が使う元の列（表示名は元の名前へ・計算列はその式の列へ 1 段たどる）。読めない式・表に無い列を使う式は None。
    pub fn sources_of(&self, c: &str) -> Option<Vec<String>> {
        self.calc.sources(c, &self.src)
    }

    /// 列の並び（並べた列 → 新しい列は後ろへ。ロット番号は、まだ並べていないときだけ先頭へ）。
    pub fn ordered(&self, cols: &[String], lot: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::with_capacity(cols.len());
        for c in self.l.order.iter().filter(|c| cols.contains(c)).chain(cols) {
            if !out.contains(c) {
                out.push(c.clone());
            }
        }
        // 変換表が足した列は、利用者が並べるまで、変換表の置き場の決まりの所に
        for (c, (place, right_of)) in self.added().filter(|x| !self.l.order.contains(x.0)) {
            let Some(from) = out.iter().position(|x| x == c) else { continue };
            let to = match place.as_str() {
                "left" => Some(0),
                "after" => out.iter().position(|x| x == right_of).map(|i| i + 1),
                _ => None,
            };
            if let Some(to) = to {
                let x = out.remove(from);
                out.insert(to.min(out.len()), x);
            }
        }
        if !lot.is_empty() && !self.l.order.iter().any(|c| c == lot) {
            if let Some(i) = out.iter().position(|c| c == lot) {
                let x = out.remove(i);
                out.insert(0, x);
            }
        }
        out
    }
    pub fn visible(&self, cols: &[String], lot: &str) -> Vec<String> {
        self.ordered(cols, lot).into_iter().filter(|c| c == lot || !self.l.hidden.contains(c)).collect()
    }

    /// 揃え（データ: 決めていなければ数の書式は右・ほかは左。見出し: 既定は中央）。
    pub fn align_of(&self, c: &str) -> (&str, &str) {
        let a = self.l.aligns.get(c);
        let data = match a.map(|a| a.data.as_str()).filter(|s| !s.is_empty()) {
            Some(d) => d,
            None if self.l.formats.get(c).is_some_and(|f| f.kind == "number") => "right",
            None => "left",
        };
        let head = match a.map(|a| a.head.as_str()).unwrap_or("") {
            "follow" => data,
            "" => "center",
            h => h,
        };
        (data, head)
    }

    // ---- 段ごとの「いまの値」（表示列の窓の段の見出し。既定のままなら set=false）
    pub fn step_look(&self, c: &str) -> (String, bool) {
        let name = |k: &str| match k {
            "left" => "左",
            "center" => "中央",
            "right" => "右",
            "follow" => "データに合わせる",
            _ => "",
        };
        let mut parts = vec![];
        if let Some(n) = self.l.names.get(c) {
            parts.push(format!("表示名「{n}」"));
        }
        if self.l.locks.iter().any(|k| k == c) {
            parts.push(format!("幅 固定 {}px", self.l.width(c).map(|w| w.to_string()).unwrap_or_default()));
        } else if let Some(w) = self.l.width(c) {
            parts.push(format!("幅 {w}px"));
        }
        if let Some(a) = self.l.aligns.get(c) {
            if !a.data.is_empty() {
                parts.push(format!("揃え {}", name(&a.data)));
            }
            if !a.head.is_empty() {
                parts.push(format!("見出し {}", name(&a.head)));
            }
        }
        let set = !parts.is_empty();
        (if set { parts.join("・") } else { "自動".into() }, set)
    }
    pub fn step_fx(&self, c: &str) -> (String, bool) {
        let src = js_trim(self.l.formula(c));
        if let Some(d) = self.conv_of(c) {
            return (format!("変換表「{}」", d.table), true);
        }
        if self.is_computed(c) {
            let t = if src.is_empty() {
                "式を入れてください"
            } else if formula::check(src).is_ok() {
                "式で作る列"
            } else {
                "式に誤り"
            };
            return (t.into(), true);
        }
        if src.is_empty() {
            ("元の値のまま".into(), false)
        } else {
            ("式で作り替え".into(), true)
        }
    }
    pub fn step_fmt(&self, c: &str) -> (String, bool) {
        let s = format_summary(self.l.formats.get(c));
        let set = !s.is_empty();
        (if set { s } else { "そのまま".into() }, set)
    }
    pub fn step_rule(&self, c: &str) -> (String, bool) {
        match self.l.rules.get(c) {
            Some(r) => (format!("「{r}」"), true),
            None => ("しない".into(), false),
        }
    }
    /// 既定から変えたこと（一覧の「変えた列」の点と、その説明）。
    pub fn changes(&self, c: &str) -> Vec<String> {
        let mut steps = vec![("見せ方", self.step_look(c))];
        if !self.is_computed(c) {
            steps.push(("作り方", self.step_fx(c)));
        }
        steps.push(("値の整え方", self.step_fmt(c)));
        steps.push(("読み替え", self.step_rule(c)));
        steps.into_iter().filter(|(_, (_, set))| *set).map(|(n, (t, _))| format!("{n}（{t}）")).collect()
    }

    /// 列 c の式が、保存してある組み立てから作った物か（そうなら作り方の窓を「組み立てる」で開く）。
    pub fn is_built(&self, c: &str) -> bool {
        self.l.builds.get(c).is_some_and(|b| !b.is_empty() && rules::formula_of(b, c, self.is_computed(c)).0 == self.l.formula(c))
    }

    /// 内容に合わせた幅（見出しと実データの先頭 40 行の 90% 点。measure(字, 見出しか) は字の幅 px）。
    /// mark: 見出しの並べ替えの印に空ける幅（向きだけなら 10。並べ替えを重ねる表は「▲2」のぶん広く）
    pub fn estimate(&self, c: &str, rows: &[Arc<Row>], pad: f32, mark: f32, measure: &dyn Fn(&str, bool) -> f32) -> f32 {
        let texts: Vec<String> = rows.iter().take(40).map(|r| self.cell(c, r).text).collect();
        let mut ws: Vec<f32> = texts.iter().map(|t| measure(t, false)).collect();
        ws.sort_by(f32::total_cmp);
        // 数の列は数を途中で切らない（いちばん長い数に合わせる）。字の列は長い 1 割を「…」に任せる
        let at = if numeric_texts(&texts) {
            ws.len().saturating_sub(1)
        } else {
            (ws.len().saturating_sub(1)).min((ws.len() as f32 * 0.9).floor() as usize)
        };
        let p90 = ws.get(at).copied().unwrap_or(0.);
        // 余白はいまのセルの余白（左右）。見出しは並べ替えの印のぶん少し足す。+4 は字の端の丸め（ここを詰めると「…」が出やすい）
        let pad = pad * 2.;
        let head = measure(self.label(c), true) + pad + mark;
        (p90 + pad + 4.).max(head).clamp(AUTO_MIN, AUTO_MAX).round()
    }
}

/// 列の引き方と、変換表が当たる列（利用者の設定・元の列・変換表が同じ間は、同じ物を使い回す。表は描くたびに作るため）。
fn dressed(l: &Arc<Layout>, src: &[String]) -> (Arc<formula::Calc>, Arc<Vec<Dress>>) {
    type Kept = (Arc<Layout>, Vec<String>, u64, Arc<formula::Calc>, Arc<Vec<Dress>>);
    thread_local!(static KEPT: std::cell::RefCell<Vec<Kept>> = const { std::cell::RefCell::new(vec![]) });
    let book = conversions::current();
    KEPT.with_borrow_mut(|kept| {
        if let Some(k) = kept.iter().find(|k| Arc::ptr_eq(&k.0, l) && k.2 == book.ver && k.1 == src) {
            return (k.3.clone(), k.4.clone());
        }
        let auto = Arc::new(book.dress(src, &|c| l.has_formula(c)));
        let calc = Arc::new(formula::Calc::new(&l.formulas, &l.names).dress(&auto));
        kept.insert(0, (l.clone(), src.to_vec(), book.ver, calc.clone(), auto.clone()));
        kept.truncate(6);
        (calc, auto)
    })
}

// ---------------------------------------------------------------- 値の整え方

const DOW: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

/// 日時（年・月・日・時・分・秒）と、時刻があったか・時刻だけか。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DateTime {
    pub ymdhms: [i64; 6],
    pub time: bool,
    pub time_only: bool,
}

fn date_res() -> &'static [regex::Regex; 4] {
    static R: std::sync::OnceLock<[regex::Regex; 4]> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        [
            regex::Regex::new(r"^(\d{4})[/\-.年](\d{1,2})[/\-.月](\d{1,2})日?(?:[ T]+(\d{1,2}):(\d{2})(?::(\d{2}))?)?").unwrap(),
            regex::Regex::new(r"^(\d{2})[/\-.](\d{1,2})[/\-.](\d{1,2})(?:[ T]+(\d{1,2}):(\d{2})(?::(\d{2}))?)?$").unwrap(),
            regex::Regex::new(r"^(\d{4})(\d{2})(\d{2})(?:\s+(\d{1,2}):(\d{2})(?::(\d{2}))?)?$").unwrap(),
            regex::Regex::new(r"^(\d{1,2}):(\d{2})(?::(\d{2}))?$").unwrap(),
        ]
    })
}

fn days_from(y: i64, m: i64, d: i64) -> i64 {
    // 月の溢れ（13 月 → 翌年 1 月）は JS の Date と同じに繰り上げる
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    let y2 = y - i64::from(m <= 2);
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// JS の new Date(y, m-1, d, H, M, S)（溢れは繰り上げ）→ 年月日時分秒と曜日（0=日）。
fn js_date(y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> ([i64; 6], usize) {
    let secs = days_from(y, m, 1) * 86400 + (d - 1) * 86400 + h * 3600 + mi * 60 + s;
    let days = secs.div_euclid(86400);
    let r = secs.rem_euclid(86400);
    let (yy, mm, dd) = civil(days);
    ([yy, mm, dd, r / 3600, r / 60 % 60, r % 60], (days + 4).rem_euclid(7) as usize)
}

pub fn parse_date_time(v: &str) -> Option<DateTime> {
    let s = js_trim(v);
    let r = date_res();
    let m = r[0].captures(s).or_else(|| r[1].captures(s)).or_else(|| r[2].captures(s));
    if let Some(m) = m {
        let g = |i: usize| m.get(i).and_then(|x| x.as_str().parse::<i64>().ok());
        let mut y = g(1).unwrap_or(0);
        if y < 100 {
            y += 2000;
        }
        let (mo, d) = (g(2).unwrap_or(0), g(3).unwrap_or(0));
        let (w, _) = js_date(y, mo, d, g(4).unwrap_or(0), g(5).unwrap_or(0), g(6).unwrap_or(0));
        // 日の溢れ（2/30 → 3/2）は読めない日付にする（月が変わったら外す。JS と同じ確かめ）
        return (w[1] == mo).then_some(DateTime { ymdhms: w, time: m.get(4).is_some(), time_only: false });
    }
    let tm = r[3].captures(s)?;
    let g = |i: usize| tm.get(i).and_then(|x| x.as_str().parse::<i64>().ok()).unwrap_or(0);
    let (w, _) = js_date(2000, 1, 1, g(1), g(2), g(3));
    Some(DateTime { ymdhms: w, time: true, time_only: true })
}

/// 日時を形（yyyy/MM/dd など。'…' はそのままの字）で書く。
pub fn format_date(d: &DateTime, pattern: &str) -> String {
    let [y, mo, da, h, mi, s] = d.ymdhms;
    let (_, wd) = js_date(y, mo, da, 0, 0, 0);
    let p2 = |n: i64| format!("{n:02}");
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let pat = if pattern.is_empty() { "yyyy/MM/dd" } else { pattern };
    let toks = ["yyyy", "yy", "MM", "M", "dddd", "ddd", "dd", "d", "HH", "H", "hh", "h", "mm", "m", "ss", "s", "tt"];
    let mut out = String::new();
    let mut rest = pat;
    while let Some(ch) = rest.chars().next() {
        if ch == '\'' {
            if let Some(end) = rest[1..].find('\'') {
                out.push_str(&rest[1..1 + end]);
                rest = &rest[end + 2..];
                continue;
            }
        }
        if let Some(t) = toks.iter().find(|t| rest.starts_with(**t)) {
            out += &match *t {
                "yyyy" => y.to_string(),
                "yy" => p2(y % 100),
                "MM" => p2(mo),
                "M" => mo.to_string(),
                "dddd" => format!("{}曜日", DOW[wd]),
                "ddd" => DOW[wd].to_string(),
                "dd" => p2(da),
                "d" => da.to_string(),
                "HH" => p2(h),
                "H" => h.to_string(),
                "hh" => p2(h12),
                "h" => h12.to_string(),
                "mm" => p2(mi),
                "m" => mi.to_string(),
                "ss" => p2(s),
                "s" => s.to_string(),
                _ => (if h < 12 { "午前" } else { "午後" }).to_string(),
            };
            rest = &rest[t.len()..];
            continue;
        }
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// JS の Number(字)（前後の空白・0x/0o/0b・Infinity・指数を読む。読めなければ None）。
pub fn js_number(s: &str) -> Option<f64> {
    let t = js_trim(s);
    if t.is_empty() {
        return Some(0.);
    }
    for (p, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(h) = t.strip_prefix(p) {
            return (!h.is_empty()).then(|| u64::from_str_radix(h, radix).ok().map(|n| n as f64)).flatten();
        }
    }
    let body = t.strip_prefix(['+', '-']).unwrap_or(t);
    if body == "Infinity" {
        return Some(if t.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    // ^(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$
    let b = body.as_bytes();
    let mut i = 0;
    let int = b.iter().take_while(|c| c.is_ascii_digit()).count();
    i += int;
    let mut frac = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        frac = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        i += frac;
    }
    if int == 0 && frac == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let e = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if e == 0 {
            return None;
        }
        i += e;
    }
    if i != b.len() {
        return None;
    }
    t.parse::<f64>().ok().or_else(|| format!("{}0", t.trim_end_matches('.')).parse().ok())
}

/// n.toLocaleString("ja-JP", …) と同じ字（桁は最短の 10 進の字で四捨五入〈ICU と同じ〉・3 桁区切り）。
pub fn locale_num(n: f64, decimals: Option<usize>, grouping: bool) -> String {
    let (min, max) = match decimals {
        Some(d) => (d, d),
        None => (0, 20),
    };
    let s = format!("{}", n.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes()).map(|c| c - b'0').collect();
    let ilen = int.len();
    let keep = ilen + max.min(frac.len());
    if frac.len() > max {
        let up = digits[keep] >= 5;
        digits.truncate(keep);
        if up {
            let mut i = keep;
            loop {
                if i == 0 {
                    digits.insert(0, 1);
                    break;
                }
                i -= 1;
                if digits[i] == 9 {
                    digits[i] = 0;
                } else {
                    digits[i] += 1;
                    break;
                }
            }
        }
    }
    let ilen = digits.len() - (keep - ilen);
    let mut ip: String = digits[..ilen].iter().map(|d| (b'0' + d) as char).collect();
    let mut fp: String = digits[ilen..].iter().map(|d| (b'0' + d) as char).collect();
    while fp.len() > min && fp.ends_with('0') {
        fp.pop();
    }
    while fp.len() < min {
        fp.push('0');
    }
    let ip2 = ip.trim_start_matches('0');
    ip = if ip2.is_empty() { "0".into() } else { ip2.into() };
    if grouping && ip.len() > 3 {
        let b = ip.as_bytes();
        let mut g = String::new();
        for (i, c) in b.iter().enumerate() {
            if i > 0 && (b.len() - i).is_multiple_of(3) {
                g.push(',');
            }
            g.push(*c as char);
        }
        ip = g;
    }
    let sign = if n.is_sign_negative() { "-" } else { "" };
    if fp.is_empty() {
        format!("{sign}{ip}")
    } else {
        format!("{sign}{ip}.{fp}")
    }
}

/// 値の整え方（書式 → だめなら元の値）。
pub fn format_value(f: Option<&Format>, v: &V) -> String {
    let raw = text_of(v);
    let Some(f) = f.filter(|f| !f.kind.is_empty()) else { return raw };
    if v.is_null() || js_trim(&raw).is_empty() {
        return raw;
    }
    let wrap = |x: String| format!("{}{x}{}", f.prefix, f.suffix);
    match f.kind.as_str() {
        "number" => {
            let Some(n) = js_number(&raw.replace(',', "")).filter(|n| n.is_finite()) else { return raw };
            let dec = js_trim(&f.decimals);
            let dec =
                if dec.is_empty() { None } else { js_number(dec).filter(|d| d.is_finite() && *d >= 0.).map(|d| (d as usize).min(20)) };
            wrap(locale_num(n, dec, f.thousands))
        }
        "datetime" => match parse_date_time(&raw) {
            Some(p) => wrap(format_date(&p, if f.pattern.is_empty() { "yyyy/MM/dd" } else { &f.pattern })),
            None => raw,
        },
        "text" => wrap(js_trim(&raw).to_string()),
        _ => raw,
    }
}

pub fn format_summary(f: Option<&Format>) -> String {
    let Some(f) = f.filter(|f| !f.kind.is_empty()) else { return String::new() };
    let unit = |sep: &str| {
        if f.prefix.is_empty() && f.suffix.is_empty() {
            String::new()
        } else {
            format!("{sep}{}〜{}", f.prefix, f.suffix)
        }
    };
    match f.kind.as_str() {
        "number" => format!(
            "数値{}{}{}",
            if f.decimals.is_empty() { String::new() } else { format!("・小数{}桁", f.decimals) },
            if f.thousands { "・3桁区切り" } else { "" },
            unit("・単位 ")
        ),
        "datetime" => format!("日付・時刻（{}）", if f.pattern.is_empty() { "yyyy/MM/dd" } else { &f.pattern }),
        _ => {
            let u = unit("");
            if u.is_empty() {
                "文字".into()
            } else {
                format!("文字（{u}）")
            }
        }
    }
}

// ---------------------------------------------------------------- 保存した設定・書き出し

/// 保存した設定（名前を付けて登録した列の設定。この PC の覚え lotlist.colPresets）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    #[serde(default)]
    pub table: String,
    pub name: String,
    #[serde(default)]
    pub body: Value,
    #[serde(default, rename = "savedAt")]
    pub saved_at: String,
}

/// 書き出す形（WaveLog と同じ {kind, version, savedAt, items:[{target, body}]}）。
pub fn export_json(items: Vec<(String, Value)>) -> Value {
    serde_json::json!({
        "kind": "tpa-lotlist-column-layouts",
        "version": 1,
        "savedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "items": items.into_iter().map(|(t, b)| serde_json::json!({"target": t, "body": b})).collect::<Vec<_>>(),
    })
}

/// 読み込んだ JSON → [(対象, 中身)]（種類は問わない。前から読めていた形を読めなくしない）。
pub fn import_json(v: &Value) -> Result<Vec<(String, Value)>, String> {
    let items = v.get("items").and_then(Value::as_array).or_else(|| v.as_array()).ok_or("表示列の設定ではありません")?;
    Ok(items
        .iter()
        .map(|x| (x.get("target").and_then(Value::as_str).unwrap_or("").to_string(), x.get("body").cloned().unwrap_or(Value::Null)))
        .collect())
}

/// 設定の中身を今の表に当てる（今の表に無い列は飛ばす。計算列は式そのものが元なので、いつも持ち込める）。
/// → (下書きに入れる設定, 飛ばした列の数)
pub fn apply_body(body: &Value, cur: &Layout, columns: &[String]) -> (Layout, usize) {
    let b = norm(body);
    let mut have: Vec<String> = columns.to_vec();
    let mut mentioned: Vec<String> = vec![];
    let mut note = |c: &String| {
        if !mentioned.contains(c) {
            mentioned.push(c.clone())
        }
    };
    b.order.iter().chain(&b.hidden).chain(&b.locks).for_each(&mut note);
    b.widths.keys().chain(b.names.keys()).chain(b.formats.keys()).chain(b.aligns.keys()).for_each(&mut note);
    b.formulas.keys().chain(b.rules.keys()).chain(b.builds.keys()).for_each(&mut note);
    have.extend(b.formulas.keys().cloned());
    let ok = |c: &String| have.contains(c);
    let mut l = cur.clone();
    l.formulas = b.formulas.clone();
    l.order = b.order.iter().filter(|c| ok(c)).cloned().collect();
    l.hidden = b.hidden.iter().filter(|c| ok(c)).cloned().collect();
    l.locks = b.locks.iter().filter(|c| ok(c)).cloned().collect();
    l.widths = b.widths.into_iter().filter(|(c, _)| ok(c)).collect();
    l.names = b.names.into_iter().filter(|(c, _)| ok(c)).collect();
    l.formats = b.formats.into_iter().filter(|(c, _)| ok(c)).collect();
    l.aligns = b.aligns.into_iter().filter(|(c, _)| ok(c)).collect();
    l.rules = b.rules.into_iter().filter(|(c, _)| ok(c)).collect();
    let skipped = mentioned.iter().filter(|c| !ok(c)).count();
    (l, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表の見せ方（列と文字）の決まりが LotScope（lotlist-columns.js）と同じ: 既定・範囲・行の高さ・詰め具合。
    #[test]
    fn look_rules() {
        let d = Look::default();
        assert_eq!((d.pad, d.overflow, d.freeze, d.gap), (10., Overflow::Ellipsis, 1, 3));
        assert_eq!(d.row_pad(), 4.);
        // 行の高さ: 字の段 18 ＋ 上下の余白 ＋ 線 1
        assert_eq!(d.row_h(1), 27.);
        assert_eq!(Look { gap: 1, ..d }.row_h(1), 21.);
        assert_eq!(Look { gap: 5, ..d }.row_h(2), 59.);
        // 壊れた覚えでも範囲に収める
        let bad = Look { pad: f32::NAN, overflow: Overflow::Clip, freeze: 9, gap: 0 }.clean();
        assert_eq!((bad.pad, bad.freeze, bad.gap), (PAD_DEFAULT, FREEZE_MAX, 1));
        assert_eq!(Look { pad: 99.4, ..d }.clean().pad, PAD_MAX);
        // 詰め具合: いまの組がどのおすすめか
        assert_eq!(d.pack(), Some(1));
        assert_eq!(Look { pad: 1., overflow: Overflow::Clip, ..d }.pack(), Some(3));
        assert_eq!(Look { pad: 5., ..d }.pack(), None);
        // 覚えの形（JSON）: 足りない鍵は既定で埋める
        let l: Look = serde_json::from_str(r#"{"pad":4,"overflow":"wrap"}"#).unwrap();
        assert_eq!((l.pad, l.overflow, l.freeze, l.gap), (4., Overflow::Wrap, 1, 3));
    }

    /// 数の列（8 割以上が数）はいちばん長い数に合わせ、字の列は長い 1 割を「…」に任せる。
    #[test]
    fn estimate_numbers_whole() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(numeric_texts(&s(&["1", "2.5", "-3", "1,234", "1e-05", ""])));
        assert!(!numeric_texts(&s(&["1", "abc", "x", "2"])));
        assert!(!numeric_texts(&s(&["", " "])));
        let mk = |vals: Vec<String>| {
            let rows: Vec<Arc<Row>> = vals
                .into_iter()
                .enumerate()
                .map(|(i, v)| {
                    Arc::new(Row { path: format!("p{i}"), vals: [("c".to_string(), v)].into_iter().collect(), ..Default::default() })
                })
                .collect();
            rows
        };
        let t = Table::new(Arc::new(Layout::default()), vec!["c".into()], Arc::new(RuleBook::default()));
        let w = |s: &str, _h: bool| s.chars().count() as f32 * 8.;
        // 数: 9 行が 1 桁・1 行が 10 桁 → 10 桁に合わせる（80 + 余白 20 + 4）
        let mut v: Vec<String> = (0..9).map(|i| i.to_string()).collect();
        v.push("1234567890".into());
        assert_eq!(t.estimate("c", &mk(v), 10., 10., &w), 104.);
        // 字: 19 行が 2 字・1 行が 20 字 → 長い 1 割は「…」に任せる（2 字 16 ＋ 余白 20 ＋ 4）
        let mut v: Vec<String> = (0..19).map(|_| "ab".to_string()).collect();
        v.push("abcdefghijabcdefghij".into());
        assert_eq!(t.estimate("c", &mk(v), 10., 10., &w), 40.);
        // 余白を詰めると幅も詰まる
        let v: Vec<String> = (0..10).map(|_| "12345".to_string()).collect();
        assert_eq!(t.estimate("c", &mk(v.clone()), 1., 10., &w), 46.);
        assert_eq!(t.estimate("c", &mk(v), 10., 10., &w), 64.);
    }

    /// 値の整え方が版 4.14 の JS と同じになる（columns_cases.json は JS に計算させて固めた答え。作った道具は git の履歴の columns_cases.mjs）。
    #[test]
    fn formats_like_the_js() {
        let cases: Vec<(Value, Value, String)> = serde_json::from_str(include_str!("columns_cases.json")).unwrap();
        let mut bad = vec![];
        for (f, v, want) in &cases {
            let f: Format = serde_json::from_value(f.clone()).unwrap();
            let v = v.as_str().map(V::s).unwrap_or(V::Null);
            let got = format_value(Some(&f), &v);
            if &got != want {
                bad.push(format!("{f:?} {v:?}: {got} ≠ {want}"));
            }
        }
        assert!(bad.is_empty(), "{} 件が違う:\n{}", bad.len(), bad.join("\n"));
    }

    fn row(vals: &[(&str, &str)]) -> Row {
        Row { path: "p".into(), vals: vals.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), error: None }
    }

    /// 層（下書き・保存）と、作った列・表示名・読み替え。
    #[test]
    fn layers_cells_and_rules() {
        let mut st = Store::default();
        let t = "defecttrace:lots";
        st.replace(t, &Layout { order: vec!["b".into(), "a".into()], ..Default::default() });
        st.stage(t, &["names", "formulas", "formats"], |l| {
            l.names.insert("a".into(), "重量".into());
            l.formulas.insert("倍".into(), "[重量] * 2".into());
            l.formats.insert("倍".into(), Format { kind: "number".into(), decimals: "1".into(), ..Default::default() });
        });
        assert!(st.is_dirty(t) && st.changed_from(t));
        let mut book = RuleBook::new();
        book.insert(
            "大小".into(),
            serde_json::from_value(serde_json::json!({"rows": [
                {"conditions": [{"left": {"kind": "self"}, "op": "gt", "right": {"kind": "value", "value": "10"}}], "text": "大", "color": "ng"},
                {"conditions": [], "text": ""}]})).unwrap(),
        );
        st.stage(t, &["rules"], |l| {
            l.rules.insert("b".into(), "大小".into());
        });
        let tb = Table::new(st.get(t), vec!["a".into(), "b".into(), "lot".into()], Arc::new(book));
        assert_eq!(tb.all_columns(), vec!["a", "b", "lot", "倍"]);
        assert_eq!(tb.visible(&tb.all_columns(), "lot"), vec!["lot", "b", "a", "倍"]);
        let r = row(&[("a", "1.25"), ("b", "12"), ("lot", "L1")]);
        assert_eq!(tb.cell("倍", &r).text, "2.5");
        assert_eq!(tb.cell("b", &r), Cell { raw: "12".into(), text: "大".into(), color: "ng" });
        assert_eq!(tb.cell("b", &row(&[("b", "3")])).text, "3");
        assert_eq!(tb.sources_of("倍"), Some(vec!["a".to_string()]));
        assert_eq!(tb.align_of("倍"), ("right", "center"));
        assert!(tb.is_computed("倍") && !tb.is_computed("a"));
        st.discard(t);
        assert!(!st.is_dirty(t));
        assert_eq!(st.get(t).names.len(), 0);
        // 取っ手で動かしている途中は上に重なり、離すと戻る
        st.hold(t, &["widths"], |l| l.set_width("a", 5000.));
        assert_eq!(st.get(t).width("a"), Some(900.));
        st.release(t);
        assert_eq!(st.get(t).width("a"), None);
    }

    #[test]
    fn numbers_like_to_locale_string() {
        assert_eq!(locale_num(1234567.891, Some(2), true), "1,234,567.89");
        assert_eq!(locale_num(0.245, Some(2), false), "0.25");
        assert_eq!(locale_num(999.995, Some(2), false), "1000.00");
        assert_eq!(locale_num(-0.001, Some(2), false), "-0.00");
        assert_eq!(js_number("0x1A"), Some(26.));
        assert_eq!(js_number("5."), Some(5.));
        assert_eq!(js_number("1e"), None);
    }
}
