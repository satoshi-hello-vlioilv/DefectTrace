//! 品質異常（ロット表の部品の出どころを品質データにした物。LotScope の「品質異常」〈lotlist.js〉を移した物）。
//!
//! - 行は中身の `/api/quality`（手元へ写した品質データを SQL で引く）から 1 頁ずつ読む。下まで送ると次の頁を足す
//! - 絞り込みの作りは LotScope と同じ: 効いている条件（genericFilters。「いつも適用（固定）」の印つき）・列で絞り込む（登録しない・
//!   打つとその場で）・条件を作る（適用／登録）・登録した条件とプリセット（組み合わせ・いつも適用）・保存した見方・値で絞る（見出しの下の段）・
//!   並べ替え（Shift で 4 つまで）。条件と並べ替えは表ごとに覚える
//! - 検索・条件・並べ替えは中身の SQL（数万行でも画面には読んだ頁だけ）。計算列の式も中身へ渡し、計算列でも並べ替え・絞り込める
//! - 表示列・計算列・読み替え・書き出しはロット表と同じ部品（表示列の設定は表ごと `quality:<表>`）
//!
//! 描く物は bar.rs（帯・条件・列で絞り込む・条件を作る・件数の行）・vfpop.rs（値で絞る段と面）・presets.rs（プリセット・見方）。

mod bar;
mod presets;
mod vfpop;

pub use vfpop::FROW_H;

use super::vfilter::{self, cond_label, no_value_op, rel_unit};
use super::*;
use serde::{Deserialize, Serialize};

/// 絞り込みの色（青緑。LotScope の --teal。条件の数・絞っている列の見出し・値で絞る段の字）
pub const TEAL: u32 = crate::theme::pal::XFER;
pub const TEAL_BG: u32 = 0xe3f1ef;
pub const TEAL_LINE: u32 = 0x9ccbc5;

/// 1 頁の行の数（中身の上限 5000 の内。送るたびに足す）
const PAGE: i64 = 500;
/// 検索・列で絞り込むの打鍵を待つ間（打ち終えてから引く。LotScope の SEARCH_DEBOUNCE_MS・ADHOC_DEBOUNCE_MS と同じ）
const DEBOUNCE_MS: u64 = 280;
/// 書き出しで 1 度に引く行の数（中身の上限）
const EXPORT_PAGE: i64 = 5000;
/// 並べ替えのキーの数の上限（中身の MAX_SORTS と同じ）
pub const MAX_SORTS: usize = 4;
/// 登録した条件・保存した見方の上限（LotScope と同じ）
const MAX_SAVED: usize = 200;
/// 「以内」の値の候補（REL_PICKS）
fn rel_picks(op: &str) -> &'static [u32] {
    match op {
        "within_days" => &[0, 1, 3, 7, 14, 30],
        "within_weeks" => &[1, 2, 4],
        "within_months" => &[1, 3, 6, 12],
        "within_years" => &[1, 2, 3],
        _ => &[],
    }
}

pub use dt_core::quality::source::Role;

const P_TABLE: &str = "quality.table";
const P_PART: &str = "quality.part";
const P_ACTIVE: &str = "quality.active";
const P_SORTS: &str = "quality.sorts";
const P_PRESETS: &str = "quality.presets";
const P_VIEWS: &str = "quality.views";
const P_PSEL: &str = "quality.presetSel";
const P_ADHOC: &str = "quality.adhoc";
const P_ADHOC_OPEN: &str = "quality.adhocOpen";

// ================================================================ 条件・並べ替え・プリセット・見方（覚える形）

/// 1 つの条件（中身の filters の 1 つ。locked: いつも適用〈固定〉で入った物。覚えるのは固定でない物だけ）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filt {
    pub column: String,
    pub op: String,
    #[serde(default)]
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// 止めている（一覧には当てない。条件 ▾ のチェックで 1 手で止める・戻す）
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

impl Filt {
    pub fn new(column: &str, op: &str, value: &str) -> Filt {
        Filt { column: column.into(), op: op.into(), value: value.into(), key: String::new(), locked: false, off: false }
    }

    /// 中身へ渡す形（vfilter の言葉の材料にも）
    pub fn v(&self) -> Value {
        let mut v = json!({ "column": self.column, "op": self.op, "value": self.value });
        if !self.key.is_empty() {
            v["key"] = json!(self.key);
        }
        v
    }

    /// 同じ条件か（filterKey: 列・比べ方・値・鍵。固定かどうかは見ない）
    pub fn sig(&self) -> String {
        format!("{}\u{1f}{}\u{1f}{}\u{1f}{}", self.column, self.op, self.value, self.key)
    }

    /// 短い字（condLabel: 「設備 「L-1」を含む」・「発生日 7日以内」・「不良名 = キズ・ヘゲ ほか 1」）
    pub fn label(&self) -> String {
        cond_label(&self.v())
    }

    /// condOf: 固定の印を外した写し
    fn plain(&self) -> Filt {
        Filt { locked: false, off: false, ..self.clone() }
    }

    fn from_v(v: &Value) -> Filt {
        let s = |k: &str| v[k].as_str().map(String::from).unwrap_or_else(|| if v[k].is_null() { String::new() } else { v[k].to_string() });
        Filt { column: s("column"), op: s("op"), value: s("value"), key: s("key"), locked: false, off: false }
    }
}

/// 並べ替えの 1 つ（dir: "asc"・"desc"）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sort {
    pub column: String,
    pub dir: String,
}

impl Sort {
    fn arrow(&self) -> &'static str {
        if self.dir == "desc" {
            "▼"
        } else {
            "▲"
        }
    }
}

/// 登録した条件（1 つの条件。group: 組み合わせ〈プリセット〉の名前・always: いつも適用〈固定〉）。表ごと（table）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub table: String,
    pub filters: Vec<Filt>,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub always: bool,
}

/// 保存した見方（条件・並べ替え・検索に名前を付けた物）。表ごと。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub id: String,
    pub name: String,
    pub table: String,
    #[serde(default)]
    pub filters: Vec<Filt>,
    #[serde(default)]
    pub sorts: Vec<Sort>,
    #[serde(default)]
    pub search: String,
    /// 並び・まとめ（まとめていたときだけ。無い見方を当てると、まとめをやめる。LotScope と同じ）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrange: Option<super::arrange::Arrange>,
    #[serde(default)]
    pub saved_at: String,
}

impl SavedView {
    /// 入っている物の札（「条件 1」「並べ替え 2」「検索「…」」）
    pub fn tags(&self) -> Vec<String> {
        let n = |k: &str, x: usize| if x == 0 { format!("{k} なし") } else { format!("{k} {x}") };
        let mut out = vec![n("条件", self.filters.iter().filter(|f| !f.off).count()), n("並べ替え", self.sorts.len())];
        if !self.search.is_empty() {
            out.push(format!("検索「{}」", self.search));
        }
        if let Some(a) = self.arrange.as_ref().filter(|a| !a.levels.is_empty()) {
            out.push(format!("まとめ {}段", a.levels.len()));
        }
        out
    }

    /// 形の比べ（変更ありか）
    fn sig(&self) -> String {
        let f: Vec<String> = self.filters.iter().map(|f| format!("{}{}", f.sig(), if f.off { "\u{1f}off" } else { "" })).collect();
        let s: Vec<String> = self.sorts.iter().map(|x| format!("{}{}", x.column, x.dir)).collect();
        format!("{:?}|{:?}|{}|{:?}", f, s, self.search, self.arrange)
    }
}

/// 列で絞り込む（登録しない・その場だけ。列と比べ方は表ごとに覚え、値は覚えない）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Adhoc {
    pub column: String,
    pub op: String,
    #[serde(skip)]
    pub value: String,
}

/// プリセットの面の 1 行（保存した見方・組み合わせ・1 件ずつの登録した条件）。
#[derive(Clone, Debug)]
pub struct Entry {
    pub kind: EntryKind,
    pub key: String,
    pub name: String,
    pub conds: Vec<Filt>,
    pub view: Option<SavedView>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EntryKind {
    View,
    Combo,
    Single,
}

/// 「なし」の鍵
const PRESET_NONE: &str = "";

/// プリセットの釦の様子（名前・外している数・変更あり）
pub struct PresetState {
    pub name: String,
    pub total: usize,
    pub off: usize,
    pub note: String,
    pub empty: bool,
}

/// 条件を作る（列・比べ方・値。note: 下の 1 行）
#[derive(Clone, Debug, Default)]
pub struct Builder {
    pub column: String,
    pub op: String,
    pub value: String,
    pub note: String,
}

/// 開いている小窓（anchored で押した所の下へ）
#[derive(Clone, Debug, PartialEq)]
pub enum Pop {
    /// 条件 ▾（効いている条件と、足す・作る・登録・外すの入口）
    Cond,
    /// プリセット ▾
    Preset,
    /// 件数の行の「並べ替え」の札
    Sorts,
    /// 値で絞る（列）
    Values(String),
}

impl Pop {
    /// 下に揃えて出すボタン（帯・件数の行の物。値で絞るは押した所）
    fn anchor(&self) -> Option<&'static str> {
        match self {
            Pop::Cond => Some("qCond"),
            Pop::Preset => Some("qPreset"),
            Pop::Sorts => Some("qSorts"),
            Pop::Values(_) => None,
        }
    }
}

/// 小窓を揃えるボタンの置き場（描いたときに覚える。ボタンの左下へ出す）
pub type Anchors = Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>;

/// 選ぶ欄の並び（開いている物）。bcol/bop/bval: 条件を作る・acol/aop/aval: 列で絞り込む・table: 表・vfop<i>: 値で絞るの条件
pub type SelKey = String;

/// 値で絞るの面の状態（列・値の鍵・vfilter の状態・読みの番号）
pub struct VfState {
    pub column: String,
    pub key: String,
    pub vf: vfilter::Vf,
    pub gen: u64,
    pub truncated: bool,
    /// 固定の条件（面の上に「固定」で見せる）
    pub locked: Vec<String>,
}

/// 品質異常の状態（LotTable の qs）。
pub struct QState {
    /// 扱い（品質異常・作業実績）と、見ているデータ元・設備
    role: Role,
    src: String,
    part: String,
    /// 選べる設備（この扱いのデータ元の全部のファイル。工程のまとまりごと）
    pub(super) nodes: Vec<super::machines::Node>,
    /// 表（既定の品質のデータ元では表の名前だけ・ほかは `<データ元>/<表>`。条件・並び・表示列の覚えの鍵。
    /// 設備ごとのファイルは同じ表なので、設備を替えても条件と表示列はそのまま）
    pub table: String,
    tables: Vec<String>,
    pub rows: Vec<Arc<Row>>,
    pub count: Option<usize>,
    page: i64,
    loading: bool,
    search: String,
    /// 効いている条件（固定の物も）
    pub filters: Vec<Filt>,
    pub sorts: Vec<Sort>,
    /// 並びを決めていないときの、中身が付けた並び（実績は作業の新しい順）
    base: Vec<Sort>,
    /// 並び・まとめ（表の覚えの写し。保存した見方に入れる・比べる）
    pub arr: super::arrange::Arrange,
    presets: Vec<Preset>,
    views: Vec<SavedView>,
    psel: HashMap<String, String>,
    adhoc: Adhoc,
    adhoc_open: bool,
    /// 条件・並べ替えを覚えている表（表を替えたら覚え直す）
    ctx: Option<String>,
    dates: Vec<String>,
    source: Value,
    pub error: Option<(String, String)>,
    hints: Vec<Value>,
    calc_sig: String,
    gen: u64,
    started: bool,
    ms: u64,
    pop: Option<(Pop, Point<Pixels>)>,
    sel: Option<SelKey>,
    build: Option<Builder>,
    /// 条件を検索して足す（Some: 欄を出している。中身は打った字）
    token: Option<String>,
    vf: Option<VfState>,
    /// 登録した条件とプリセットの窓
    modal: bool,
    search_gen: u64,
    adhoc_gen: u64,
    exporting: bool,
    anchors: Anchors,
    /// 見積もった列の幅（表ごと。絞り込み・並べ替えで行が替わっても狭めない。表を替えたら忘れる）
    pub auto_w: HashMap<String, f32>,
}

impl QState {
    pub fn load(role: Role, cx: &App) -> QState {
        let at: (String, String) = pref(cx, &pkey(role, P_PART)).unwrap_or_default();
        QState {
            role,
            src: at.0,
            part: at.1,
            nodes: vec![],
            table: pref(cx, &pkey(role, P_TABLE)).unwrap_or_default(),
            tables: vec![],
            rows: vec![],
            count: None,
            page: 0,
            loading: false,
            search: String::new(),
            filters: vec![],
            base: vec![],
            sorts: vec![],
            arr: Default::default(),
            presets: pref(cx, P_PRESETS).unwrap_or_default(),
            views: pref(cx, P_VIEWS).unwrap_or_default(),
            psel: pref(cx, P_PSEL).unwrap_or_default(),
            adhoc: Adhoc { op: "contains".into(), ..Default::default() },
            adhoc_open: pref(cx, P_ADHOC_OPEN).unwrap_or(false),
            ctx: None,
            dates: vec![],
            source: Value::Null,
            error: None,
            hints: vec![],
            calc_sig: String::new(),
            gen: 0,
            started: false,
            ms: 0,
            pop: None,
            sel: None,
            build: None,
            token: None,
            vf: None,
            modal: false,
            search_gen: 0,
            adhoc_gen: 0,
            exporting: false,
            anchors: Anchors::default(),
            auto_w: HashMap::new(),
        }
    }

    /// 条件を足す。同じ条件があれば足さず、止めていれば戻す
    fn put(&mut self, f: &Filt) {
        match self.filters.iter_mut().find(|x| x.sig() == f.sig()) {
            Some(x) => x.off = false,
            None => self.filters.push(f.plain()),
        }
    }

    /// いま効いている並び（決めていなければ、中身が付けた並び）
    fn sorts_now(&self) -> &Vec<Sort> {
        if self.sorts.is_empty() {
            &self.base
        } else {
            &self.sorts
        }
    }

    /// 窓を開いたことがあるか
    pub fn started(&self) -> bool {
        self.started
    }

    /// 窓の名前（書き出しの題・知らせの言葉）
    pub fn title(&self) -> &'static str {
        match self.role {
            Role::Quality => "品質異常",
            Role::Work => "作業実績",
        }
    }

    /// 元のデータの呼び名
    pub fn data_name(&self) -> &'static str {
        match self.role {
            Role::Quality => "品質データ",
            Role::Work => "作業実績",
        }
    }

    pub fn mode(&self) -> Mode {
        match self.role {
            Role::Quality => Mode::Quality,
            Role::Work => Mode::Work,
        }
    }

    /// 見ている設備の鍵（Node の Item::id と同じ形）
    pub fn node_id(&self) -> String {
        node_id(&self.src, &self.part)
    }

    /// 見出し帯に出す道（工程 › 設備。設備に分かれていなければ表）
    pub fn crumbs(&self) -> Vec<String> {
        let id = self.node_id();
        match self.nodes.iter().find_map(|n| n.items.iter().find(|i| i.id == id).map(|i| (n, i))) {
            Some((n, i)) if self.nodes.iter().map(|n| n.items.len()).sum::<usize>() > 1 => vec![n.name.clone(), i.label.clone()],
            _ => vec![self.raw_table(&self.table).to_string()],
        }
    }

    /// 覚えの鍵（table）→ 元の表の名前
    pub fn raw_table<'a>(&self, key: &'a str) -> &'a str {
        // 既定の品質データの表は、元の名前を付けずに覚えている（表の名前に / があることもある）
        if self.src == dt_core::quality::source::QUALITY {
            return key;
        }
        key.split_once('/').map_or(key, |x| x.1)
    }

    /// 表示列の設定の名前（表ごと）
    pub fn target(&self) -> String {
        format!("quality:{}", self.table)
    }

    fn more(&self) -> bool {
        self.count.is_some_and(|n| self.rows.len() < n)
    }

    fn is_date(&self, c: &str) -> bool {
        self.dates.iter().any(|d| d == c)
    }

    // ---------------------------------------------------------------- 登録した条件・プリセット・見方

    fn table_presets(&self) -> impl Iterator<Item = &Preset> {
        self.presets.iter().filter(move |p| p.table == self.table)
    }

    fn table_views(&self) -> impl Iterator<Item = &SavedView> {
        self.views.iter().filter(move |v| v.table == self.table)
    }

    /// その条件を 1 件だけ入れた登録があるか（☆／★）
    pub fn registered(&self, f: &Filt) -> Option<&Preset> {
        let k = f.sig();
        self.table_presets().find(|p| p.filters.len() == 1 && p.filters[0].sig() == k)
    }

    /// その条件を「いつも適用」の登録が持っているか
    fn always_has(&self, f: &Filt) -> bool {
        let k = f.sig();
        self.table_presets().any(|p| p.always && p.filters.iter().any(|g| g.sig() == k))
    }

    /// いつも適用（固定）の条件を入れる（無ければ足し、あれば固定の印）
    fn apply_always(&mut self) {
        let add: Vec<Filt> = self.table_presets().filter(|p| p.always).flat_map(|p| p.filters.clone()).collect();
        for f in add {
            match self.filters.iter_mut().find(|x| x.sig() == f.sig()) {
                Some(x) => x.locked = true,
                None => self.filters.push(Filt { locked: true, ..f }),
            }
        }
    }

    /// プリセットの面に並べる物（保存した見方 → 組み合わせ → 1 件ずつ）
    pub fn entries(&self) -> Vec<Entry> {
        let mut out: Vec<Entry> = self
            .table_views()
            .map(|v| Entry {
                kind: EntryKind::View,
                key: format!("v:{}", v.id),
                name: v.name.clone(),
                conds: v.filters.clone(),
                view: Some(v.clone()),
            })
            .collect();
        let mut groups: Vec<(String, Vec<Filt>)> = vec![];
        for p in self.table_presets().filter(|p| !p.group.is_empty()) {
            match groups.iter_mut().find(|g| g.0 == p.group) {
                Some(g) => g.1.extend(p.filters.clone()),
                None => groups.push((p.group.clone(), p.filters.clone())),
            }
        }
        out.extend(groups.into_iter().map(|(g, conds)| Entry {
            kind: EntryKind::Combo,
            key: format!("g:{g}"),
            name: g,
            conds,
            view: None,
        }));
        out.extend(self.table_presets().map(|p| Entry {
            kind: EntryKind::Single,
            key: format!("p:{}", p.id),
            name: p.name.clone(),
            conds: p.filters.clone(),
            view: None,
        }));
        out
    }

    /// 選んでいるプリセットの鍵（無くなっていれば「なし」）
    pub fn selected(&self) -> String {
        let k = self.psel.get(&self.table).cloned().unwrap_or_default();
        if self.entries().iter().any(|e| e.key == k) {
            k
        } else {
            PRESET_NONE.into()
        }
    }

    /// いまの形（保存した見方に入る物）
    pub fn capture(&self) -> SavedView {
        SavedView {
            id: String::new(),
            name: String::new(),
            table: self.table.clone(),
            filters: self.filters.iter().filter(|f| !f.locked).map(Filt::plain).collect(),
            sorts: self.sorts.clone(),
            search: self.search.clone(),
            arrange: (!self.arr.levels.is_empty()).then(|| self.arr.clone()),
            saved_at: String::new(),
        }
    }

    pub fn preset_state(&self) -> PresetState {
        let entries = self.entries();
        let sel = self.selected();
        let Some(cur) = entries.iter().find(|e| e.key == sel) else {
            return PresetState { name: "なし".into(), total: 0, off: 0, note: String::new(), empty: entries.is_empty() };
        };
        if let Some(v) = &cur.view {
            // 保存した見方に無い部品（以前の版で保存した見方の並び・まとめ）は比べない
            let mut now = self.capture();
            if v.arrange.is_none() {
                now.arrange = None;
            }
            let changed = now.sig() != v.sig();
            return PresetState {
                name: cur.name.clone(),
                total: 1,
                off: changed as usize,
                note: if changed { "変更あり".into() } else { String::new() },
                empty: false,
            };
        }
        let on: HashSet<String> = self.filters.iter().filter(|f| !f.off).map(Filt::sig).collect();
        let off = cur.conds.iter().filter(|f| !on.contains(&f.sig())).count();
        PresetState {
            name: cur.name.clone(),
            total: cur.conds.len(),
            off,
            note: if off > 0 { format!("{off}件外し中") } else { String::new() },
            empty: false,
        }
    }

    // ---------------------------------------------------------------- 列で絞り込む

    fn adhoc_column_ok(&self, cols: &[String]) -> bool {
        !self.adhoc.column.is_empty() && (cols.is_empty() || cols.contains(&self.adhoc.column))
    }

    /// 効いているか（列があり、値の要らない比べ方か、値がある〈以内は 0 以上の整数〉）
    pub fn adhoc_active(&self, cols: &[String]) -> bool {
        let v = self.adhoc.value.trim();
        self.adhoc_column_ok(cols)
            && (no_value_op(&self.adhoc.op)
                || if rel_unit(&self.adhoc.op).is_some() { !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) } else { !v.is_empty() })
    }

    pub fn adhoc_filter(&self, cols: &[String]) -> Option<Filt> {
        self.adhoc_active(cols)
            .then(|| Filt::new(&self.adhoc.column, &self.adhoc.op, if no_value_op(&self.adhoc.op) { "" } else { self.adhoc.value.trim() }))
    }

    pub fn adhoc_label(&self) -> String {
        if self.adhoc.column.is_empty() {
            return String::new();
        }
        Filt::new(&self.adhoc.column, &self.adhoc.op, self.adhoc.value.trim()).label()
    }

    /// 値の候補（読んだ行の値の重複なし 80 まで。以内ならよく使う数）
    pub fn suggestions(&self, col: &str, op: &str) -> Vec<(String, String)> {
        if col.is_empty() || no_value_op(op) {
            return vec![];
        }
        if let Some(u) = rel_unit(op) {
            return rel_picks(op).iter().map(|n| (n.to_string(), format!("{n}{u}以内"))).collect();
        }
        let mut seen = HashSet::new();
        let mut out = vec![];
        for r in &self.rows {
            let v = r.vals.get(col).map(|s| s.trim().to_string()).unwrap_or_default();
            if !v.is_empty() && seen.insert(v.clone()) {
                out.push((v.clone(), v));
                if out.len() >= 80 {
                    break;
                }
            }
        }
        out
    }

    /// その列で絞っている（固定でない）条件
    /// この列で絞り込んでいるか（条件〈固定も〉・列で絞り込む。見出しを青緑にする）
    pub fn filters_column(&self, c: &str, cols: &[String]) -> bool {
        self.filters.iter().any(|f| f.column == c && !f.off) || (self.adhoc.column == c && self.adhoc_active(cols))
    }

    pub fn col_filters(&self, c: &str) -> Vec<&Filt> {
        self.filters.iter().filter(|f| f.column == c && !f.locked && !f.off).collect()
    }
}

/// 設備の鍵（データ元と設備）
const SEP: char = '\u{1f}';
fn node_id(src: &str, part: &str) -> String {
    format!("{src}{SEP}{part}")
}

/// 覚えの名前（扱いごと）
fn pkey(role: Role, name: &str) -> String {
    match role {
        Role::Quality => name.to_string(),
        Role::Work => name.replace("quality.", "work."),
    }
}

/// /api/sources の答え → この扱いの設備の並び（データ元が 2 つ以上あれば、まとまりの頭にデータ元の名前）
fn nodes_of(sources: &Value, role: Role) -> Vec<super::machines::Node> {
    use super::machines::{Item, Node};
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mine: Vec<&Value> = sources.as_array().into_iter().flatten().filter(|x| Role::of(&s(&x["role"])) == role).collect();
    let mut out = vec![];
    for x in &mine {
        for g in x["found"].as_array().into_iter().flatten() {
            let items = g["equips"].as_array().into_iter().flatten().map(|e| {
                let n = s(&e["name"]);
                Item { id: node_id(&s(&x["key"]), &n), label: n, n: None }
            });
            let name = match (mine.len() > 1, s(&g["name"])) {
                (_, n) if n.is_empty() => s(&x["name"]),
                (true, n) => format!("{} {n}", s(&x["name"])),
                (_, n) => n,
            };
            out.push(Node { name, items: items.collect() });
        }
    }
    out.retain(|n| !n.items.is_empty());
    out
}

/// 新しい名前（登録した条件・見方の id）
fn new_id(head: &str) -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{head}{t:x}")
}

impl LotTable {
    fn qs_mut(&mut self) -> &mut QState {
        self.qs.as_mut().expect("品質異常")
    }

    fn qs_ref(&self) -> &QState {
        self.qs.as_ref().expect("品質異常")
    }

    /// 計算列の式（中身へ渡す。式の計算は中身の formula::Calc）
    fn q_calc(&mut self) -> Value {
        let l = self.st.get(&self.tgt);
        json!({ "formulas": l.formulas, "names": l.names })
    }

    /// 当てる条件（効いている条件＋列で絞り込む）
    fn q_filters(&self) -> Vec<Value> {
        let q = self.qs_ref();
        q.filters.iter().filter(|f| !f.off).map(Filt::v).chain(q.adhoc_filter(&self.cols).map(|f| f.v())).collect()
    }

    /// 条件を止める・戻す（外さずに 1 手で。止めている条件は ▾ の中に薄く残る）
    pub(super) fn q_toggle_filter(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(f) = self.qs_mut().filters.get_mut(i) {
            f.off = !f.off;
        }
        self.q_reload(cx);
    }

    /// 中身へ渡す問い合わせ（検索・当てる条件・並び・計算列）
    fn q_body(&mut self, page: i64, size: i64) -> Value {
        let calc = self.q_calc();
        let filters = self.q_filters();
        // 並べ替え: まとめる段の列を先頭に、見出しで決めた並べ替えを続ける（並び・まとめ）
        let sorts = self.effective_sorts();
        let q = self.qs_ref();
        let table = q.raw_table(&q.table);
        json!({ "role": q.role, "src": q.src, "part": q.part, "table": table, "page": page, "page_size": size, "search": q.search, "filters": filters, "sorts": sorts, "calc": calc })
    }

    /// 窓を開いた: 初めてなら覚えている表の条件を戻して 1 頁目を読む
    pub(super) fn q_activate(&mut self, cx: &mut Context<Self>) {
        if !self.qs_ref().started {
            self.q_load_nodes(cx);
            let t = self.qs_ref().table.clone();
            if !t.is_empty() {
                self.q_sync_context(&t, cx);
            }
            self.q_reset(cx);
        }
    }

    /// この扱いのデータ元の、設備の並びを読む
    pub(super) fn q_load_nodes(&mut self, cx: &mut Context<Self>) {
        let t = api(cx).send_long(cx, "GET", "/api/sources", Value::Null);
        cx.spawn(async move |this, cx| {
            let v = t.await.unwrap_or_default();
            let _ = this.update(cx, |me, cx| {
                let q = me.qs_mut();
                q.nodes = nodes_of(&v["sources"], q.role);
                cx.notify();
            });
        })
        .detach();
    }

    /// 設備（ファイル）を選んだ: 条件・並び・表示列はそのまま、その設備の 1 頁目を読む
    pub(super) fn q_pick_node(&mut self, id: &str, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        if q.node_id() == id {
            return;
        }
        let (src, part) = id.split_once(SEP).unwrap_or((id, ""));
        // データ元が替われば、表は中身が選ぶ
        if q.src != src {
            q.table.clear();
        }
        (q.src, q.part) = (src.into(), part.into());
        q.count = None;
        q.auto_w.clear();
        let at = (q.src.clone(), q.part.clone());
        let k = pkey(q.role, P_PART);
        set_pref(cx, &k, &at);
        self.view = None;
        self.q_reset(cx);
    }

    /// 1 頁目から読み直す（検索・条件・並べ替え・表を変えた）
    pub(super) fn q_reset(&mut self, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        q.started = true;
        q.gen += 1;
        q.page = 0;
        q.loading = false;
        self.q_page(cx);
    }

    /// 条件・並べ替えを変えた: 覚えて 1 頁目から（reload）
    pub(super) fn q_reload(&mut self, cx: &mut Context<Self>) {
        self.q_save_active(cx);
        self.q_reset(cx);
        cx.notify();
    }

    /// 次の頁を読む（0 頁目なら最初から）
    fn q_page(&mut self, cx: &mut Context<Self>) {
        if self.qs_ref().loading {
            return;
        }
        let page = self.qs_ref().page + 1;
        let body = self.q_body(page, PAGE);
        let (gen, sig) = (self.qs_ref().gen, body["calc"].to_string());
        self.qs_mut().loading = true;
        let t0 = Instant::now();
        let t = api(cx).send_long(cx, "POST", "/api/quality", body);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.qs_ref().gen != gen {
                    return;
                }
                me.qs_mut().loading = false;
                match r {
                    Ok(v) if v["error"].is_null() => me.q_take(page, &v, sig, t0.elapsed().as_millis() as u64, cx),
                    Ok(v) => {
                        let q = me.qs_mut();
                        q.error = Some((v["error"].as_str().unwrap_or("").into(), v["kind"].as_str().unwrap_or("").into()));
                        q.count = None;
                        q.rows.clear();
                        me.data_ver += 1;
                    }
                    Err(e) => {
                        me.qs_mut().error = Some((e, "query".into()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 届いた 1 頁を入れる（1 頁目なら列と表も入れ替える）
    fn q_take(&mut self, page: i64, v: &Value, sig: String, ms: u64, cx: &mut Context<Self>) {
        let strs = |x: &Value| -> Vec<String> {
            x.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
        };
        let cols = strs(&v["columns"]);
        let src = v["src"].as_str().unwrap_or("").to_string();
        // 既定の品質のデータ元は、表の名前だけで覚える（版 5.9 までの条件・表示列がそのまま使える）
        let key = |t: &str| if src == dt_core::quality::source::QUALITY { t.to_string() } else { format!("{src}/{t}") };
        let table = key(v["table"].as_str().unwrap_or(""));
        let data = self.qs_ref().data_name();
        if page == 1 {
            if cols != self.cols || self.qs_ref().table != table {
                self.cols = cols.clone();
                self.by_name = cols
                    .iter()
                    .map(|c| {
                        (
                            c.clone(),
                            ColSpec { id: c.clone(), label: c.clone(), group: data.into(), file: "@quality".into(), key: c.clone() },
                        )
                    })
                    .collect();
                self.view = None;
            }
            self.lot_col = v["lotColumn"].as_str().unwrap_or("").to_string();
            let q = self.qs_mut();
            (q.src, q.part) = (src.clone(), v["part"].as_str().unwrap_or("").to_string());
            if q.table != table {
                q.table = table.clone();
                set_pref(cx, &pkey(q.role, P_TABLE), &table);
            }
            q.base = serde_json::from_value(v["sorts"].clone()).unwrap_or_default();
            q.tables = strs(&v["tables"]).iter().map(|t| key(t)).collect();
            q.dates = strs(&v["dateColumns"]);
            q.hints = v["dateHints"].as_array().cloned().unwrap_or_default();
            q.calc_sig = sig;
            self.tgt = self.qs_ref().target();
            // 初めて開いた表（覚えていた表が無かった）: その表の覚えを戻して読み直す
            if self.q_sync_context(&table, cx) {
                self.q_reset(cx);
                return;
            }
            self.qs_mut().rows.clear();
        }
        let start = (page - 1) * PAGE;
        let add = rows_of(&cols, &v["rows"], start as usize);
        let q = self.qs_mut();
        q.rows.extend(add);
        q.page = page;
        q.count = v["count"].as_u64().map(|n| n as usize);
        q.source = v["source"].clone();
        q.error = None;
        q.ms = ms;
        self.count = self.qs_ref().count;
        self.data_ver += 1;
    }

    /// 表が決まった（変わった）: 前の表の条件を覚え、その表の覚え（条件・並べ替え・列で絞り込むの列と比べ方）を戻して
    /// 「いつも適用（固定）」を当て直す。戻り値: 入れ替えたか
    fn q_sync_context(&mut self, table: &str, cx: &mut Context<Self>) -> bool {
        if self.qs_ref().ctx.as_deref() == Some(table) {
            return false;
        }
        if self.qs_ref().ctx.is_some() {
            self.q_save_active(cx);
        }
        let active: HashMap<String, Vec<Filt>> = pref(cx, P_ACTIVE).unwrap_or_default();
        let sorts: HashMap<String, Vec<Sort>> = pref(cx, P_SORTS).unwrap_or_default();
        let adhoc: HashMap<String, Adhoc> = pref(cx, P_ADHOC).unwrap_or_default();
        let q = self.qs_mut();
        q.ctx = Some(table.to_string());
        q.table = table.to_string();
        q.filters = active.get(table).cloned().unwrap_or_default();
        q.sorts = sorts.get(table).cloned().unwrap_or_default().into_iter().take(MAX_SORTS).collect();
        let a = adhoc.get(table).cloned().unwrap_or_default();
        q.adhoc = Adhoc {
            column: a.column,
            op: if vfilter::OPS.iter().any(|o| o.0 == a.op) { a.op } else { "contains".into() },
            value: String::new(),
        };
        q.apply_always();
        self.drop_inputs("q:aval");
        true
    }

    /// いまの表の条件（固定でない物）と並べ替えを覚える（saveActive）
    fn q_save_active(&mut self, cx: &mut Context<Self>) {
        let Some(k) = self.qs_ref().ctx.clone() else { return };
        let mut active: HashMap<String, Vec<Filt>> = pref(cx, P_ACTIVE).unwrap_or_default();
        let mut sorts: HashMap<String, Vec<Sort>> = pref(cx, P_SORTS).unwrap_or_default();
        let q = self.qs_ref();
        let keep: Vec<Filt> = q.filters.iter().filter(|f| !f.locked).map(Filt::plain).collect();
        if keep.is_empty() {
            active.remove(&k);
        } else {
            active.insert(k.clone(), keep);
        }
        if q.sorts.is_empty() {
            sorts.remove(&k);
        } else {
            sorts.insert(k, q.sorts.clone());
        }
        set_pref(cx, P_ACTIVE, &active);
        set_pref(cx, P_SORTS, &sorts);
    }

    /// 表を選んだ
    pub(super) fn q_pick_table(&mut self, t: &str, cx: &mut Context<Self>) {
        if t == self.qs_ref().table {
            return;
        }
        self.q_sync_context(t, cx);
        set_pref(cx, &pkey(self.qs_ref().role, P_TABLE), t);
        self.tgt = self.qs_ref().target();
        self.view = None;
        self.qs_mut().auto_w.clear();
        self.q_reset(cx);
    }

    /// 表示列を変えた後: 計算列の式が変わったら 1 頁目から（並び・条件に計算列を使っていれば答えが変わる）
    pub(super) fn q_after_layout(&mut self, cx: &mut Context<Self>) {
        let sig = self.q_calc().to_string();
        if self.qs_ref().started && sig != self.qs_ref().calc_sig {
            self.q_reset(cx);
        }
    }

    /// 元データの札を押した: 元をすぐ確かめて（変わっていれば写し直し）、1 頁目から
    pub(super) fn q_refresh(&mut self, cx: &mut Context<Self>) {
        self.q_load_nodes(cx);
        let q = self.qs_ref();
        let t = api(cx).send_long(cx, "POST", "/api/quality/refresh", json!({"role": q.role, "src": q.src, "part": q.part}));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if let Ok(v) = r {
                    me.qs_mut().source = v["source"].clone();
                    if let Some(e) = v["error"].as_str() {
                        model(cx).update(cx, |m, cx| m.set_status(e, true, cx));
                    }
                }
                me.q_reset(cx);
            });
        })
        .detach();
    }

    /// 見えている行が読んだ行の終わりに近づいたら、次の頁を読む
    pub(super) fn q_near_end(&mut self, end: usize, cx: &mut Context<Self>) {
        let q = self.qs_ref();
        if q.more() && !q.loading && end + 60 >= q.rows.len() {
            self.q_page(cx);
        }
    }

    /// 検索の字が変わった（打ち終えてから引く）
    pub(super) fn q_search(&mut self, v: String, cx: &mut Context<Self>) {
        if self.qs_ref().search == v {
            return;
        }
        let q = self.qs_mut();
        q.search = v;
        q.search_gen += 1;
        let g = q.search_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(DEBOUNCE_MS)).await;
            let _ = this.update(cx, |me, cx| {
                if me.qs_ref().search_gen == g {
                    me.q_reset(cx);
                }
            });
        })
        .detach();
    }

    /// Enter: 待たずに引く
    pub(super) fn q_search_now(&mut self, cx: &mut Context<Self>) {
        self.qs_mut().search_gen += 1;
        self.q_reset(cx);
    }

    // ---------------------------------------------------------------- 並べ替え

    /// 列 c の並べ替えの印（何番目・向き 1／-1・いくつあるか）
    pub(super) fn q_sort_mark(&self, c: &str) -> Option<(usize, i8, usize)> {
        let s = self.qs_ref().sorts_now();
        s.iter().position(|x| x.column == c).map(|i| (i, if s[i].dir == "desc" { -1 } else { 1 }, s.len()))
    }

    /// 見出しを押した: ▲ 小さい順 → ▼ 大きい順 → 外す。Shift で並べ替えのキーを足す（4 つまで）
    pub(super) fn q_click_sort(&mut self, c: &str, shift: bool, cx: &mut Context<Self>) {
        let mut s = self.qs_ref().sorts.clone();
        let next = |dir: &str| match dir {
            "asc" => Some("desc"),
            "desc" => None,
            _ => Some("asc"),
        };
        let cur = s.iter().position(|x| x.column == c);
        if shift {
            match cur {
                Some(i) => match next(&s[i].dir) {
                    Some(d) => s[i].dir = d.into(),
                    None => {
                        s.remove(i);
                    }
                },
                None if s.len() < MAX_SORTS => s.push(Sort { column: c.into(), dir: "asc".into() }),
                None => {
                    model(cx).update(cx, |m, cx| m.set_status(format!("並べ替えのキーは {MAX_SORTS} つまでです"), true, cx));
                    return;
                }
            }
        } else {
            let was = cur.filter(|_| s.len() == 1).map(|i| s[i].dir.clone()).unwrap_or_default();
            s = next(&was).map(|d| vec![Sort { column: c.into(), dir: d.into() }]).unwrap_or_default();
        }
        self.q_set_sorts(s, cx);
    }

    pub(super) fn q_set_sorts(&mut self, s: Vec<Sort>, cx: &mut Context<Self>) {
        self.qs_mut().sorts = s.into_iter().take(MAX_SORTS).collect();
        self.q_reload(cx);
    }

    // ---------------------------------------------------------------- 条件

    /// 条件を足す（同じ条件があれば足さない）
    pub(super) fn q_add_filter(&mut self, f: Filt, cx: &mut Context<Self>) {
        self.qs_mut().put(&f);
        self.q_reload(cx);
    }

    /// i 番目の条件を外す（固定の条件は確かめてから。confirmed: 確かめ済み）
    pub(super) fn q_remove_filter(&mut self, i: usize, confirmed: bool, cx: &mut Context<Self>) {
        let Some(f) = self.qs_ref().filters.get(i).cloned() else { return };
        if f.locked && !confirmed {
            self.q_confirm_locked(vec![f.label()], Some(i), cx);
            return;
        }
        self.qs_mut().filters.remove(i);
        self.q_reload(cx);
    }

    /// 条件を全部外す（固定の条件があれば確かめる。確かめないなら固定は残す）
    pub(super) fn q_drop_all(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let locked: Vec<String> = self.qs_ref().filters.iter().filter(|f| f.locked).map(Filt::label).collect();
        if !locked.is_empty() && !confirmed {
            self.q_confirm_locked(locked, None, cx);
            return;
        }
        self.qs_mut().filters.clear();
        self.q_reload(cx);
    }

    /// 固定の条件を外す前の確かめ（confirmLocked）
    fn q_confirm_locked(&mut self, labels: Vec<String>, at: Option<usize>, cx: &mut Context<Self>) {
        self.q_close_pop();
        self.ask = Some(Ask {
            title: "「いつも適用（固定）」の条件を外します".into(),
            lines: vec![
                format!("固定の条件: {}", labels.join("、")),
                "外すと、この一覧を開き直すまで条件が緩みます。本当に外しますか？".into(),
            ],
            input: None,
            buttons: vec![
                ("外す".into(), "固定の条件も外します".into(), Act::QDropLocked(at), true),
                (
                    "やめる".into(),
                    if at.is_none() { "固定でない条件だけ外します".into() } else { "そのままにします".into() },
                    Act::QKeepLocked(at),
                    false,
                ),
            ],
        });
        cx.notify();
    }

    /// 確かめで「やめる」: 全部外すなら固定でない物だけ外す
    pub(super) fn q_keep_locked(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        if at.is_none() {
            self.qs_mut().filters.retain(|f| f.locked);
            self.q_reload(cx);
        }
    }

    /// 1 つの条件を登録する（saveOne。済みなら false）
    pub(super) fn q_save_one(&mut self, f: &Filt, cx: &mut Context<Self>) -> bool {
        if self.qs_ref().registered(f).is_some() {
            return false;
        }
        let q = self.qs_mut();
        let p = Preset {
            id: new_id("p"),
            name: f.label().chars().take(60).collect(),
            table: q.table.clone(),
            filters: vec![f.plain()],
            group: String::new(),
            always: false,
        };
        q.presets.insert(0, p);
        q.presets.truncate(MAX_SAVED);
        self.q_save_presets(cx);
        true
    }

    fn q_save_presets(&mut self, cx: &mut Context<Self>) {
        let p = self.qs_ref().presets.clone();
        set_pref(cx, P_PRESETS, &p);
        cx.notify();
    }

    fn q_save_views(&mut self, cx: &mut Context<Self>) {
        let v = self.qs_ref().views.clone();
        set_pref(cx, P_VIEWS, &v);
        cx.notify();
    }

    fn q_set_selected(&mut self, key: &str, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        let t = q.table.clone();
        if key.is_empty() {
            q.psel.remove(&t);
        } else {
            q.psel.insert(t, key.to_string());
        }
        let m = q.psel.clone();
        set_pref(cx, P_PSEL, &m);
    }

    /// プリセットを切り替える（入れ替え: 前のプリセットの条件を外し、新しい物を入れる。手で足した条件と固定はそのまま。
    /// 保存した見方はその形にまるごと）
    pub(super) fn q_switch_preset(&mut self, key: &str, cx: &mut Context<Self>) {
        let entries = self.qs_ref().entries();
        let prev = entries.iter().find(|e| e.key == self.qs_ref().selected()).cloned();
        let next = entries.iter().find(|e| e.key == key).cloned();
        if let Some(v) = next.as_ref().and_then(|e| e.view.clone()) {
            self.q_apply_view(&v, cx);
            return;
        }
        let q = self.qs_mut();
        if let Some(p) = prev.filter(|e| e.kind != EntryKind::View) {
            let drop: HashSet<String> = p.conds.iter().map(Filt::sig).collect();
            q.filters.retain(|f| f.locked || !drop.contains(&f.sig()));
        }
        if let Some(n) = &next {
            for f in &n.conds {
                q.put(f);
            }
        }
        self.q_set_selected(if next.is_some() { key } else { PRESET_NONE }, cx);
        self.q_reload(cx);
    }

    /// 保存した見方を当てる（固定の条件はそのまま。列で絞り込むの値は外す）
    pub(super) fn q_apply_view(&mut self, v: &SavedView, cx: &mut Context<Self>) {
        let cols = self.cols.clone();
        let have = |c: &str| cols.is_empty() || cols.iter().any(|x| x == c);
        let q = self.qs_mut();
        let locked: Vec<Filt> = q.filters.iter().filter(|f| f.locked).cloned().collect();
        let seen: HashSet<String> = locked.iter().map(Filt::sig).collect();
        q.filters = locked.into_iter().chain(v.filters.iter().filter(|f| !seen.contains(&f.sig())).map(Filt::plain)).collect();
        q.sorts = v.sorts.iter().filter(|s| have(&s.column)).take(MAX_SORTS).cloned().collect();
        q.search = v.search.clone();
        q.adhoc.value.clear();
        let mut a = v.arrange.clone().unwrap_or_else(|| super::arrange::Arrange { levels: vec![], ..self.arr.clone() });
        a.levels.retain(|l| have(&l.column));
        self.put_arrange(a, false, cx);
        let s = v.search.clone();
        self.drop_inputs("q:aval");
        self.q_set_search_box(s, cx);
        self.q_set_selected(&format!("v:{}", v.id), cx);
        self.q_reload(cx);
    }

    /// 検索の欄の字を入れ替える（見方を当てた）
    fn q_set_search_box(&mut self, s: String, cx: &mut Context<Self>) {
        let e = self.search.clone();
        let w = cx.windows().first().copied();
        if let Some(w) = w {
            let _ = w.update(cx, |_, window, cx| e.update(cx, |st, cx| st.set_value(s, window, cx)));
        }
    }

    /// いまの形を見方として保存する（同じ名前は上書き）
    pub(super) fn q_save_view(&mut self, name: &str, cx: &mut Context<Self>) {
        let name: String = name.trim().chars().take(40).collect();
        if name.is_empty() {
            return;
        }
        let q = self.qs_mut();
        let cur = q.capture();
        let at = chrono::Local::now().to_rfc3339();
        let same = q.views.iter().position(|v| v.table == q.table && v.name == name);
        let v =
            SavedView { id: same.map(|i| q.views[i].id.clone()).unwrap_or_else(|| new_id("v")), name: name.clone(), saved_at: at, ..cur };
        let tags = v.tags().join("・");
        let id = v.id.clone();
        match same {
            Some(i) => q.views[i] = v,
            None => q.views.insert(0, v),
        }
        q.views.truncate(MAX_SAVED);
        self.q_save_views(cx);
        self.q_set_selected(&format!("v:{id}"), cx);
        model(cx).update(cx, |m, cx| m.set_status(format!("「{name}」として保存しました（{tags}）"), false, cx));
    }

    /// 見方を名前を聞いて保存する（尋ねる窓）
    pub(super) fn q_ask_save_view(&mut self, cx: &mut Context<Self>) {
        self.q_close_pop();
        let q = self.qs_ref();
        let sel = q.selected();
        let was = q.table_views().find(|v| format!("v:{}", v.id) == sel).map(|v| v.name.clone()).unwrap_or_default();
        self.ask = Some(Ask {
            title: "いまの条件と並べ替えを名前を付けて保存".into(),
            lines: vec![format!("入る物: {}", q.capture().tags().join("・")), "同じ名前は上書きします".into()],
            input: None,
            buttons: vec![("保存".into(), "プリセットの「保存した見方」に並びます".into(), Act::QSaveView(was), true)],
        });
        cx.notify();
    }

    // ---------------------------------------------------------------- 列で絞り込む

    pub(super) fn q_set_adhoc_open(&mut self, on: bool, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        q.adhoc_open = on;
        if on {
            q.build = None;
        }
        set_pref(cx, P_ADHOC_OPEN, on);
        cx.notify();
    }

    /// 列で絞り込むの列・比べ方を覚える
    fn q_save_adhoc_setup(&mut self, cx: &mut Context<Self>) {
        let Some(k) = self.qs_ref().ctx.clone() else { return };
        let mut all: HashMap<String, Adhoc> = pref(cx, P_ADHOC).unwrap_or_default();
        let a = self.qs_ref().adhoc.clone();
        if a.column.is_empty() {
            all.remove(&k);
        } else {
            all.insert(k, a);
        }
        set_pref(cx, P_ADHOC, &all);
    }

    pub(super) fn q_adhoc_column(&mut self, c: &str, cx: &mut Context<Self>) {
        let date = self.qs_ref().is_date(c);
        let q = self.qs_mut();
        q.adhoc.column = c.into();
        if rel_unit(&q.adhoc.op).is_some() && !date {
            q.adhoc.op = "contains".into();
        }
        self.q_save_adhoc_setup(cx);
        self.q_apply_adhoc(true, cx);
    }

    pub(super) fn q_adhoc_op(&mut self, op: &str, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        q.adhoc.op = op.into();
        if no_value_op(op) {
            q.adhoc.value.clear();
            self.drop_inputs("q:aval");
        }
        self.q_save_adhoc_setup(cx);
        self.q_apply_adhoc(true, cx);
    }

    /// 列で絞り込むの値を変えた（now: すぐ・でなければ打ち終えてから）
    fn q_apply_adhoc(&mut self, now: bool, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        q.adhoc_gen += 1;
        let g = q.adhoc_gen;
        if now {
            self.q_reset(cx);
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(DEBOUNCE_MS)).await;
            let _ = this.update(cx, |me, cx| {
                if me.qs_ref().adhoc_gen == g {
                    me.q_reset(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// 入力を消して解除
    pub(super) fn q_clear_adhoc(&mut self, cx: &mut Context<Self>) {
        self.qs_mut().adhoc.value.clear();
        self.drop_inputs("q:aval");
        self.q_apply_adhoc(true, cx);
    }

    /// 条件に残す（打っている条件を効いている条件へ移す）
    pub(super) fn q_keep_adhoc(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.qs_ref().adhoc_filter(&self.cols) else { return };
        self.qs_mut().adhoc.value.clear();
        self.drop_inputs("q:aval");
        self.q_add_filter(f, cx);
    }

    // ---------------------------------------------------------------- 条件を作る

    /// 条件を作るの欄を開く・閉じる（列を決めて開くこともできる）
    pub(super) fn q_set_body(&mut self, open: bool, column: Option<&str>, cx: &mut Context<Self>) {
        if !open {
            self.qs_mut().build = None;
            self.drop_inputs("q:bval");
            cx.notify();
            return;
        }
        let first = self.table().ordered(&self.table().all_columns(), &self.lot_col).first().cloned().unwrap_or_default();
        let c = column.map(String::from).unwrap_or_else(|| self.qs_ref().build.as_ref().map(|b| b.column.clone()).unwrap_or(first));
        let date = self.qs_ref().is_date(&c);
        let q = self.qs_mut();
        let keep_op = q.build.as_ref().map(|b| b.op.clone()).filter(|o| rel_unit(o).is_none() || date);
        q.build = Some(Builder {
            column: c,
            op: keep_op.unwrap_or_else(|| if date && column.is_some() { "within_days".into() } else { "contains".into() }),
            value: String::new(),
            note: String::new(),
        });
        q.adhoc_open = false;
        set_pref(cx, P_ADHOC_OPEN, false);
        self.drop_inputs("q:bval");
        cx.notify();
    }

    /// 条件を作るの今の条件（足りなければ下の 1 行に言う）
    fn q_builder_filter(&mut self) -> Option<Filt> {
        let b = self.qs_mut().build.as_mut()?;
        let v = b.value.trim().to_string();
        if b.column.is_empty() {
            return None;
        }
        if !no_value_op(&b.op) && v.is_empty() {
            b.note = "値を入れてください".into();
            return None;
        }
        if rel_unit(&b.op).is_some() && !v.chars().all(|c| c.is_ascii_digit()) {
            b.note = "「以内」の値は 0 以上の整数で入れてください（例: 7）".into();
            return None;
        }
        Some(Filt::new(&b.column, &b.op, if no_value_op(&b.op) { "" } else { &v }))
    }

    /// 適用（今だけ効かせる。入力は消さない）
    pub(super) fn q_builder_apply(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.q_builder_filter() else {
            cx.notify();
            return;
        };
        if let Some(b) = self.qs_mut().build.as_mut() {
            b.note = format!("適用しました: {}　続けて「登録」も押せます", f.label());
        }
        self.q_add_filter(f, cx);
    }

    /// 登録（次回も使えるように保存する。一覧へは当てない）
    pub(super) fn q_builder_register(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.q_builder_filter() else {
            cx.notify();
            return;
        };
        let name = f.label();
        let saved = self.q_save_one(&f, cx);
        if let Some(b) = self.qs_mut().build.as_mut() {
            b.note = if saved {
                format!("登録しました: {name}　続けて「適用」も押せます")
            } else {
                format!("すでに登録済みです: {name}")
            };
        }
        cx.notify();
    }

    pub(super) fn q_builder_column(&mut self, c: &str, cx: &mut Context<Self>) {
        let date = self.qs_ref().is_date(c);
        if let Some(b) = self.qs_mut().build.as_mut() {
            b.column = c.into();
            if rel_unit(&b.op).is_some() && !date {
                b.op = "contains".into();
            }
            b.note.clear();
        }
        cx.notify();
    }

    pub(super) fn q_builder_op(&mut self, op: &str, cx: &mut Context<Self>) {
        if let Some(b) = self.qs_mut().build.as_mut() {
            b.op = op.into();
            if no_value_op(op) {
                b.value.clear();
            }
            b.note.clear();
        }
        self.drop_inputs("q:bval");
        cx.notify();
    }

    // ---------------------------------------------------------------- 条件を検索して足す

    pub(super) fn q_open_token(&mut self, cx: &mut Context<Self>) {
        self.q_close_pop();
        self.qs_mut().token = Some(String::new());
        self.drop_inputs("q:token");
        cx.notify();
    }

    /// 候補（登録した条件・列・日付の決まった範囲・候補の値）。(段・字・条件 or 条件を作る列)
    pub(super) fn q_token_items(&mut self) -> Vec<(String, String, Result<Filt, String>)> {
        let t = self.table();
        let cols = t.ordered(&t.all_columns(), &self.lot_col);
        let q = self.qs_ref();
        let text = q.token.clone().unwrap_or_default().trim().to_lowercase();
        let mut out: Vec<(String, String, Result<Filt, String>)> = vec![];
        let presets: Vec<&Preset> = q.table_presets().filter(|p| !p.filters.is_empty()).collect();
        if text.is_empty() {
            for p in presets.iter().take(8) {
                out.push(("登録した条件".into(), p.name.clone(), Ok(p.filters[0].clone())));
            }
            return out;
        }
        for p in presets.iter().filter(|p| p.name.to_lowercase().contains(&text)).take(6) {
            out.push(("登録した条件".into(), p.name.clone(), Ok(p.filters[0].clone())));
        }
        for c in cols.iter().filter(|c| t.label(c).to_lowercase().contains(&text)).take(5) {
            out.push(("列".into(), format!("{} …（比べ方と値を決める）", t.label(c)), Err(c.clone())));
        }
        let rel = ["日", "以内", "今日"].iter().any(|k| text.contains(k));
        for c in q.dates.iter().filter(|c| c.to_lowercase().contains(&text) || rel).take(2) {
            for (op, v) in [("within_days", "7"), ("within_months", "1"), ("within_months", "3")] {
                let f = Filt::new(c, op, v);
                out.push(("日付（今日から）".into(), f.label(), Ok(f)));
            }
        }
        let mut n = 0;
        'cols: for c in &cols {
            let mut seen = HashSet::new();
            for r in &q.rows {
                let v = r.vals.get(c).map(|s| s.trim()).unwrap_or("");
                if v.is_empty() || !seen.insert(v.to_string()) {
                    continue;
                }
                if seen.len() > 80 {
                    break;
                }
                if v.to_lowercase().contains(&text) {
                    out.push(("候補の値".into(), format!("{} ＝ {v}", t.label(c)), Ok(Filt::new(c, "eq", v))));
                    n += 1;
                    if n >= 8 {
                        break 'cols;
                    }
                    break;
                }
            }
        }
        out
    }

    pub(super) fn q_pick_token(&mut self, it: Result<Filt, String>, cx: &mut Context<Self>) {
        self.qs_mut().token = None;
        self.drop_inputs("q:token");
        match it {
            Ok(f) => self.q_add_filter(f, cx),
            Err(c) => self.q_set_body(true, Some(&c), cx),
        }
    }

    // ---------------------------------------------------------------- 入力欄・小窓

    /// 入力欄（鍵 q:…）
    pub(super) fn q_input(&mut self, k: &str, v: &str, done: bool, cx: &mut Context<Self>) {
        match k {
            "bval" => {
                if let Some(b) = self.qs_mut().build.as_mut() {
                    b.value = v.to_string();
                    b.note.clear();
                }
                if done && !v.trim().is_empty() {
                    // Enter は「適用」と同じ（欄を離れただけでは当てない）
                }
            }
            "aval" => {
                if self.qs_ref().adhoc.value != v {
                    self.qs_mut().adhoc.value = v.to_string();
                    self.q_apply_adhoc(done, cx);
                }
            }
            "token" => {
                if let Some(t) = self.qs_mut().token.as_mut() {
                    *t = v.to_string();
                }
            }
            "vfs" => {
                if let Some(s) = self.qs_mut().vf.as_mut() {
                    s.vf.set_search(v);
                }
            }
            x if x.starts_with("vfc") => {
                let i: usize = x[3..].parse().unwrap_or(0);
                if let Some(c) = self.qs_mut().vf.as_mut().and_then(|s| s.vf.conds.get_mut(i)) {
                    c.value = v.to_string();
                }
            }
            x if done && x.starts_with("pmg:") => {
                let id = x[4..].to_string();
                self.q_edit_preset(&id, |p| p.group = v.trim().chars().take(40).collect(), cx);
            }
            x if done && x.starts_with("pmv:") => {
                let (id, n) = (x[4..].to_string(), v.trim().chars().take(40).collect::<String>());
                if !n.is_empty() {
                    let q = self.qs_mut();
                    if let Some(w) = q.views.iter_mut().find(|w| w.id == id) {
                        w.name = n;
                    }
                    self.q_save_views(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Enter を押した入力欄（条件を作るの値は「適用」・条件を検索して足すは最初の候補）
    pub(super) fn q_enter(&mut self, k: &str, cx: &mut Context<Self>) {
        match k {
            "bval" => self.q_builder_apply(cx),
            "token" => {
                if let Some(it) = self.q_token_items().into_iter().next() {
                    self.q_pick_token(it.2, cx);
                }
            }
            _ => {}
        }
    }

    /// 小窓を開く（同じ物を押せば閉じる）
    pub(super) fn q_open(&mut self, kind: Pop, at: Point<Pixels>, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        q.sel = None;
        if q.pop.as_ref().is_some_and(|p| p.0 == kind) {
            q.pop = None;
        } else {
            q.pop = Some((kind, at));
        }
        self.drop_inputs("q:vf");
        cx.notify();
    }

    /// 選ぶ欄の並びを開く・閉じる
    pub(super) fn q_toggle_sel(&mut self, k: &str, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        q.sel = if q.sel.as_deref() == Some(k) { None } else { Some(k.to_string()) };
        cx.notify();
    }

    /// Esc: 1 回で 1 枚だけ閉じる（選ぶ欄 → 小窓 → 窓 → 条件を検索 → 条件を作る → 列で絞り込む）。閉じた物があれば true
    pub(super) fn q_close_pop(&mut self) -> bool {
        let Some(q) = self.qs.as_mut() else { return false };
        if q.sel.take().is_some() {
            return true;
        }
        if q.pop.take().is_some() {
            q.vf = None;
            self.drop_inputs("q:vf");
            return true;
        }
        if std::mem::take(&mut q.modal) {
            self.drop_inputs("q:pm");
            return true;
        }
        if q.token.take().is_some() {
            self.drop_inputs("q:token");
            return true;
        }
        false
    }

    /// Esc の続き（小窓が無ければ、開いている欄を閉じる）
    pub(super) fn q_close_rows(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(q) = self.qs.as_ref() else { return false };
        if q.build.is_some() {
            self.q_set_body(false, None, cx);
            return true;
        }
        if q.adhoc_open {
            if !q.adhoc.value.is_empty() {
                self.q_clear_adhoc(cx);
            } else {
                self.q_set_adhoc_open(false, cx);
            }
            return true;
        }
        false
    }

    // ---------------------------------------------------------------- 登録した条件とプリセットの窓

    pub(super) fn q_open_modal(&mut self, cx: &mut Context<Self>) {
        self.q_close_pop();
        self.qs_mut().modal = true;
        cx.notify();
    }

    fn q_edit_preset(&mut self, id: &str, f: impl FnOnce(&mut Preset), cx: &mut Context<Self>) {
        if let Some(p) = self.qs_mut().presets.iter_mut().find(|p| p.id == id) {
            f(p);
        }
        self.q_save_presets(cx);
    }

    /// いつも適用（固定）を変えた: すぐ当て直す
    pub(super) fn q_set_always(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.q_edit_preset(id, |p| p.always = on, cx);
        let q = self.qs_mut();
        let fs = q.presets.iter().find(|p| p.id == id).map(|p| p.filters.clone()).unwrap_or_default();
        for f in fs {
            let still = q.always_has(&f);
            match q.filters.iter_mut().find(|x| x.sig() == f.sig()) {
                Some(x) => {
                    x.locked = on || still;
                    x.off &= !on;
                }
                None if on => q.filters.push(Filt { locked: true, ..f }),
                None => {}
            }
        }
        self.q_reload(cx);
    }

    /// 登録した条件を当てる（足す）
    pub(super) fn q_apply_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        let fs = q.presets.iter().find(|p| p.id == id).map(|p| p.filters.clone()).unwrap_or_default();
        for f in fs {
            q.put(&f);
        }
        self.q_reload(cx);
    }

    pub(super) fn q_ask_delete(&mut self, id: &str, view: bool, cx: &mut Context<Self>) {
        let q = self.qs_ref();
        let name = if view {
            q.views.iter().find(|v| v.id == id).map(|v| v.name.clone())
        } else {
            q.presets.iter().find(|p| p.id == id).map(|p| p.name.clone())
        }
        .unwrap_or_default();
        let (title, line) = if view {
            (format!("保存した見方「{name}」を削除します"), "いまの条件・並べ替えはそのままです。")
        } else {
            (format!("登録した条件「{name}」を削除します"), "効いている条件からは外しません。")
        };
        self.ask = Some(Ask {
            title,
            lines: vec![line.into()],
            input: None,
            buttons: vec![
                ("削除".into(), String::new(), Act::QDelete(id.to_string(), view), true),
                ("やめる".into(), String::new(), Act::Back, false),
            ],
        });
        cx.notify();
    }

    pub(super) fn q_delete(&mut self, id: &str, view: bool, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        if view {
            q.views.retain(|v| v.id != id);
            self.q_save_views(cx);
            return;
        }
        q.presets.retain(|p| p.id != id);
        // 固定の登録が無くなった条件は、固定の印を外す
        let keep: Vec<bool> = q.filters.iter().map(|f| f.locked && q.always_has(f)).collect();
        for (f, k) in q.filters.iter_mut().zip(keep) {
            f.locked = k;
        }
        self.q_save_presets(cx);
        self.q_save_active(cx);
    }

    /// 保存した見方を、いまの形で上書きする
    pub(super) fn q_overwrite_view(&mut self, id: &str, cx: &mut Context<Self>) {
        let q = self.qs_mut();
        let cur = q.capture();
        if let Some(v) = q.views.iter_mut().find(|v| v.id == id) {
            v.filters = cur.filters;
            v.sorts = cur.sorts;
            v.search = cur.search;
            v.saved_at = chrono::Local::now().to_rfc3339();
        }
        self.q_save_views(cx);
    }

    // ---------------------------------------------------------------- 値で絞る

    /// 列 c の値で絞るの面を開く（いまの選びと条件を入れて。その列の自分の条件は外して数える）
    pub(super) fn q_values_for(&mut self, c: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        let q = self.qs_ref();
        let key = if q.is_date(c) { "date" } else { "" };
        let mine: Vec<Value> = q.col_filters(c).iter().map(|f| f.v()).collect();
        let (picked, conds) = vfilter::from_filters(c, &Value::Array(mine));
        let locked = q.filters.iter().filter(|f| f.column == c && f.locked).map(Filt::label).collect();
        let vf = vfilter::Vf::new(picked, conds, q.is_date(c), false);
        self.q_open(Pop::Values(c.into()), at, cx);
        let q = self.qs_mut();
        if !matches!(q.pop, Some((Pop::Values(_), _))) {
            return;
        }
        q.vf = Some(VfState { column: c.into(), key: key.into(), vf, gen: 0, truncated: false, locked });
        self.q_load_values(cx);
    }

    fn q_load_values(&mut self, cx: &mut Context<Self>) {
        let Some((col, key)) = self.qs_ref().vf.as_ref().map(|s| (s.column.clone(), s.key.clone())) else { return };
        let mut body = self.q_body(1, 1);
        body["column"] = json!(col);
        body["key"] = json!(key);
        body["find"] = json!("");
        let s = self.qs_mut().vf.as_mut().expect("vf");
        s.gen += 1;
        let g = s.gen;
        let t = api(cx).send_long(cx, "POST", "/api/quality/values", body);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                let Some(s) = me.qs_mut().vf.as_mut().filter(|s| s.gen == g) else { return };
                match r {
                    Ok(v) if v["error"].is_null() => {
                        s.vf.values = Some(
                            v["values"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|x| {
                                    let value = x["value"].as_str().unwrap_or("").to_string();
                                    vfilter::Val { label: value.clone(), value, count: x["count"].as_i64() }
                                })
                                .collect(),
                        );
                        s.truncated = v["truncated"].as_bool().unwrap_or(false);
                    }
                    Ok(v) => s.vf.err = v["error"].as_str().unwrap_or("値を読めませんでした").to_string(),
                    Err(e) => s.vf.err = e,
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// OK: 面の答えをその列の条件にする（固定の条件は残す）
    pub(super) fn q_apply_values(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.qs_mut().vf.take() else { return };
        let add: Vec<Filt> = vfilter::to_filters(&s.column, &s.vf.result(), &s.key).iter().map(Filt::from_v).collect();
        let q = self.qs_mut();
        q.pop = None;
        q.sel = None;
        q.filters.retain(|f| f.locked || f.column != s.column);
        q.filters.extend(add);
        self.drop_inputs("q:vf");
        self.q_reload(cx);
    }

    /// 絞り込みを外す（その列の固定でない条件を全部）
    pub(super) fn q_clear_column(&mut self, c: &str, cx: &mut Context<Self>) {
        self.q_close_pop();
        self.qs_mut().filters.retain(|f| f.locked || f.column != c);
        self.q_reload(cx);
    }

    /// 見出しの右押しの「この列で条件を作る…」
    pub(super) fn q_build_for(&mut self, c: &str, cx: &mut Context<Self>) {
        self.q_set_body(true, Some(c), cx);
    }

    // ---------------------------------------------------------------- 書き出し（当たる全件）

    pub(super) fn q_export(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.qs_ref().exporting {
            return;
        }
        let total = self.qs_ref().count.unwrap_or(0);
        if total == 0 {
            model(cx).update(cx, |m, cx| m.set_status("書き出す行がありません（検索・条件を確かめてください）", true, cx));
            return;
        }
        // 読んである行で足りれば、そのまま書く
        if self.qs_ref().rows.len() >= total {
            self.q_write(kind, self.qs_ref().rows.clone(), window, cx);
            return;
        }
        self.qs_mut().exporting = true;
        model(cx).update(cx, |m, cx| m.set_status(format!("書き出す {} 行を読んでいます", fmt_n(total as u64)), false, cx));
        let pages = total.div_ceil(EXPORT_PAGE as usize) as i64;
        let bodies: Vec<Value> = (1..=pages).map(|p| self.q_body(p, EXPORT_PAGE)).collect();
        let a = api(cx);
        let kind = kind.to_string();
        let wh = window.window_handle();
        cx.spawn(async move |this, cx| {
            let mut rows: Vec<Arc<Row>> = vec![];
            let mut err = None;
            // 1 頁ずつ（一度に頼むと、写し直しに当たったときに裏の糸を塞ぐ）
            for b in bodies {
                match cx.update(|cx| a.send_long(cx, "POST", "/api/quality", b)).await {
                    Ok(v) if v["error"].is_null() => {
                        let cols: Vec<String> = v["columns"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
                            .unwrap_or_default();
                        let n = rows.len();
                        rows.extend(rows_of(&cols, &v["rows"], n));
                    }
                    Ok(v) => err = Some(v["error"].as_str().unwrap_or("").to_string()),
                    Err(e) => err = Some(e),
                }
                if err.is_some() {
                    break;
                }
            }
            let _ = cx.update_window(wh, |_, window, cx| {
                let _ = this.update(cx, |me, cx| {
                    me.qs_mut().exporting = false;
                    if let Some(e) = err {
                        model(cx).update(cx, |m, cx| m.set_status(format!("書き出せませんでした: {e}"), true, cx));
                        return;
                    }
                    me.q_write(&kind, rows, window, cx);
                });
            });
        })
        .detach();
    }

    fn q_write(&mut self, kind: &str, rows: Vec<Arc<Row>>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.table();
        let fl: Vec<String> = self.q_filters().iter().map(cond_label).collect();
        let q = self.qs_ref();
        let cond = vec![
            vec!["データ".into(), q.crumbs().join(" › ")],
            vec!["検索".into(), if q.search.is_empty() { "（なし）".into() } else { q.search.clone() }],
            vec!["条件".into(), if fl.is_empty() { "（なし）".into() } else { fl.join(" かつ ") }],
            vec!["並び".into(), self.sort_text(&t)],
        ];
        let tag = q.crumbs().join("_");
        let title = q.title();
        self.write_export(kind, title, &tag, rows, cond, window, cx);
    }

    /// 並べ替えの字（書き出しの「並び」）
    pub(super) fn q_sort_text(&self, t: &Table) -> String {
        let s = self.qs_ref().sorts_now();
        if s.is_empty() {
            return "（元の順）".into();
        }
        s.iter()
            .map(|x| format!("{} {}", t.label(&x.column), if x.dir == "desc" { "▼ 大きい順" } else { "▲ 小さい順" }))
            .collect::<Vec<_>>()
            .join(" › ")
    }
}

// ================================================================ 撮影の場面（lottable.rs の scenes から）

impl LotTable {
    /// 撮る状態を作る（examples/shoot.rs）
    pub(super) fn q_demo(&mut self, what: &str, cx: &mut Context<Self>) {
        let preset = |id: &str, name: &str, f: Filt, group: &str, always: bool| Preset {
            id: id.into(),
            name: name.into(),
            table: self.qs_ref().table.clone(),
            filters: vec![f],
            group: group.into(),
            always,
        };
        let registered = vec![
            preset("d1", "発生日 30日以内", Filt::new("発生日", "within_days", "30"), "", true),
            preset("d2", "設備 = L-1", Filt::new("設備", "eq", "L-1"), "朝の確かめ", false),
            preset("d3", "処置 「保留」を含む", Filt::new("処置", "contains", "保留"), "朝の確かめ", false),
        ];
        let narrowed = |q: &mut QState| {
            q.presets = registered.clone();
            q.filters = vec![Filt::new("不良名", "in", r#"["キズ","ヘゲ","押し疵"]"#), Filt::new("設備", "starts", "L")];
            q.sorts = vec![Sort { column: "発生日".into(), dir: "desc".into() }, Sort { column: "重量".into(), dir: "asc".into() }];
            q.apply_always();
        };
        let at = |x: f32, y: f32| point(px(x), px(y));
        match what {
            "filtered" => {
                narrowed(self.qs_mut());
                self.q_reload(cx);
            }
            "cond" => {
                narrowed(self.qs_mut());
                // 止めている条件（▾ の中に薄く残る）も 1 つ見せる
                self.qs_mut().filters.push(Filt { off: true, ..Filt::new("処置", "contains", "保留") });
                self.q_reload(cx);
                self.q_open(Pop::Cond, at(456., 166.), cx);
            }
            "build" => {
                self.q_set_body(true, Some("不良名"), cx);
                if let Some(b) = self.qs_mut().build.as_mut() {
                    b.value = "キズ".into();
                }
            }
            "adhoc" => {
                let q = self.qs_mut();
                q.adhoc_open = true;
                q.adhoc = Adhoc { column: "不良名".into(), op: "contains".into(), value: "キズ".into() };
                self.drop_inputs("q:aval");
                self.q_reset(cx);
            }
            "values" | "wild" => {
                self.q_values_for("設備", at(330., 240.), cx);
                if let Some(s) = self.qs_mut().vf.as_mut() {
                    s.vf.sel = Some(["CR1", "L-1", "L-2"].iter().map(|x| x.to_string()).collect());
                    s.vf.cond_open = true;
                    s.vf.conds = vec![if what == "wild" {
                        vfilter::Cond { op: "not_starts".into(), value: "C?*".into() }
                    } else {
                        vfilter::Cond { op: "contains".into(), value: String::new() }
                    }];
                }
            }
            "preset" | "modal" => {
                let q = self.qs_mut();
                q.presets = registered.clone();
                q.views = vec![SavedView {
                    id: "dv".into(),
                    name: "今月のキズ".into(),
                    table: q.table.clone(),
                    filters: vec![Filt::new("不良名", "eq", "キズ")],
                    sorts: vec![Sort { column: "重量".into(), dir: "desc".into() }],
                    search: String::new(),
                    arrange: None,
                    saved_at: String::new(),
                }];
                q.apply_always();
                self.q_reload(cx);
                if what == "modal" {
                    self.q_open_modal(cx);
                } else {
                    self.q_open(Pop::Preset, at(330., 166.), cx);
                }
            }
            "empty" => {
                let q = self.qs_mut();
                q.adhoc_open = true;
                q.adhoc = Adhoc { column: "不良名".into(), op: "contains".into(), value: "zzzz".into() };
                self.drop_inputs("q:aval");
                self.q_reset(cx);
            }
            _ => {}
        }
        cx.notify();
    }
}

/// 中身の行（列の並びの字の配列）→ 表の行
fn rows_of(cols: &[String], rows: &Value, start: usize) -> Vec<Arc<Row>> {
    rows.as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, r)| {
            let mut row = Row { path: (start + i).to_string(), ..Default::default() };
            for (j, c) in cols.iter().enumerate() {
                row.vals.insert(c.clone(), r[j].as_str().map(String::from).unwrap_or_default());
            }
            Arc::new(row)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> QState {
        let mut q = QState {
            role: Role::Quality,
            src: String::new(),
            part: String::new(),
            nodes: vec![],
            base: vec![],
            table: "仕掛".into(),
            tables: vec![],
            rows: vec![],
            count: None,
            page: 0,
            loading: false,
            search: String::new(),
            filters: vec![],
            sorts: vec![],
            arr: Default::default(),
            presets: vec![],
            views: vec![],
            psel: HashMap::new(),
            adhoc: Adhoc { op: "contains".into(), ..Default::default() },
            adhoc_open: false,
            ctx: None,
            dates: vec!["発生日".into()],
            source: Value::Null,
            error: None,
            hints: vec![],
            calc_sig: String::new(),
            gen: 0,
            started: false,
            ms: 0,
            pop: None,
            sel: None,
            build: None,
            token: None,
            vf: None,
            modal: false,
            search_gen: 0,
            adhoc_gen: 0,
            exporting: false,
            anchors: Anchors::default(),
            auto_w: HashMap::new(),
        };
        q.presets = vec![
            Preset {
                id: "a".into(),
                name: "L-1".into(),
                table: "仕掛".into(),
                filters: vec![Filt::new("設備", "eq", "L-1")],
                group: "朝".into(),
                always: false,
            },
            Preset {
                id: "b".into(),
                name: "7日".into(),
                table: "仕掛".into(),
                filters: vec![Filt::new("発生日", "within_days", "7")],
                group: "朝".into(),
                always: true,
            },
            Preset {
                id: "c".into(),
                name: "別".into(),
                table: "保留".into(),
                filters: vec![Filt::new("設備", "eq", "X")],
                group: String::new(),
                always: true,
            },
        ];
        q
    }

    #[test]
    fn labels_read_like_lotscope() {
        assert_eq!(Filt::new("設備", "contains", "L-1").label(), "設備 「L-1」を含む");
        assert_eq!(Filt::new("発生日", "within_days", "7").label(), "発生日 7日以内");
        assert_eq!(Filt::new("発生日", "within_days", "0").label(), "発生日 0日以内（今日）");
        assert_eq!(Filt::new("備考", "empty", "").label(), "備考 が空欄");
        assert_eq!(Filt::new("重量", "gte", "1000").label(), "重量 >= 1000");
        assert_eq!(Filt::new("不良名", "in", r#"["キズ","ヘゲ",""]"#).label(), "不良名 = キズ・ヘゲ ほか 1");
    }

    #[test]
    fn saved_views_carry_the_arrangement() {
        use super::super::arrange::{Arrange, Level};
        let mut q = st();
        // まとめていなければ見方に入れない（以前の版の見方と同じ形）
        assert!(q.capture().arrange.is_none());
        q.arr = Arrange { levels: vec![Level::new("設備", false)], heads: true, suppress: false };
        let v = q.capture();
        assert_eq!(v.arrange.as_ref().map(|a| a.levels.len()), Some(1));
        assert!(v.tags().contains(&"まとめ 1段".to_string()));
        // 書いて読んでも同じ・まとめの無い見方は arrange を書かない
        let back: SavedView = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert_eq!(back, v);
        assert!(!serde_json::to_string(&SavedView { arrange: None, ..v.clone() }).unwrap().contains("arrange"));
        // まとめを変えると「変更あり」
        q.arr.suppress = true;
        assert_ne!(q.capture().sig(), v.sig());
    }

    #[test]
    fn paused_conditions_stay_listed_but_do_not_narrow() {
        let mut q = st();
        let cols = vec!["設備".to_string()];
        q.filters = vec![Filt { off: true, ..Filt::new("設備", "eq", "L-1") }];
        assert!(!q.filters_column("設備", &cols), "止めた条件で見出しを青緑にしない");
        assert!(q.col_filters("設備").is_empty());
        // 保存しても止めたことを覚えている（既定の false は書かない）
        let j = serde_json::to_string(&q.filters[0]).unwrap();
        assert!(j.contains("\"off\":true"));
        assert!(!serde_json::to_string(&Filt::new("a", "eq", "b")).unwrap().contains("off"));
        // 同じ条件を足し直すと、2 つにせず戻す
        q.put(&Filt::new("設備", "eq", "L-1"));
        assert_eq!(q.filters.len(), 1);
        assert!(!q.filters[0].off);
        assert!(q.filters_column("設備", &cols));
    }

    #[test]
    fn always_on_presets_lock_only_this_table() {
        let mut q = st();
        q.filters = vec![Filt::new("設備", "eq", "L-1")];
        q.apply_always();
        assert_eq!(q.filters.len(), 2);
        assert!(q.filters[1].locked && q.filters[1].column == "発生日");
        assert!(!q.filters[0].locked);
        // 覚える形には固定の印が入らない
        assert!(q.capture().filters.iter().all(|f| !f.locked));
        assert_eq!(q.capture().filters.len(), 1);
    }

    #[test]
    fn preset_entries_and_state() {
        let mut q = st();
        let e = q.entries();
        assert_eq!(e.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), vec!["g:朝", "p:a", "p:b"]);
        assert_eq!(q.preset_state().name, "なし");
        q.psel.insert("仕掛".into(), "g:朝".into());
        q.filters = vec![Filt::new("設備", "eq", "L-1")];
        let s = q.preset_state();
        assert_eq!((s.total, s.off, s.note.as_str()), (2, 1, "1件外し中"));
        // 1 件だけの登録が ☆／★ の目印
        assert!(q.registered(&Filt::new("設備", "eq", "L-1")).is_some());
        assert!(q.registered(&Filt::new("設備", "eq", "X")).is_none());
    }

    #[test]
    fn adhoc_needs_a_whole_number_for_within() {
        let mut q = st();
        let cols = vec!["発生日".to_string(), "設備".to_string()];
        q.adhoc = Adhoc { column: "発生日".into(), op: "within_days".into(), value: "7日".into() };
        assert!(!q.adhoc_active(&cols));
        q.adhoc.value = "7".into();
        assert_eq!(q.adhoc_filter(&cols).map(|f| f.label()), Some("発生日 7日以内".into()));
        q.adhoc = Adhoc { column: "備考".into(), op: "empty".into(), value: String::new() };
        assert!(!q.adhoc_active(&cols), "一覧に無い列は効かない");
        q.adhoc.column = "設備".into();
        assert!(q.adhoc_active(&cols));
    }

    #[test]
    fn saved_view_detects_changes() {
        let mut q = st();
        q.filters = vec![Filt::new("設備", "eq", "L-1")];
        q.sorts = vec![Sort { column: "重量".into(), dir: "desc".into() }];
        let mut v = q.capture();
        v.id = "v1".into();
        v.name = "見方".into();
        q.views.push(v.clone());
        q.psel.insert("仕掛".into(), "v:v1".into());
        assert_eq!(q.preset_state().note, "");
        q.sorts.clear();
        assert_eq!(q.preset_state().note, "変更あり");
        assert_eq!(v.tags(), vec!["条件 1", "並べ替え 1"]);
    }

    #[test]
    fn every_op_is_known_to_the_core() {
        for (op, _, _) in vfilter::OPS {
            assert!(dt_core::quality::sql::OPS.contains(&op), "{op}");
        }
        assert_eq!(MAX_SORTS, dt_core::quality::sql::MAX_SORTS);
    }
}
