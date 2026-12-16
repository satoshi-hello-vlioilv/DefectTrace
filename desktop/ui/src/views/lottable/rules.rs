//! 読み替えルール（版 4.14 の lotscope/lotlist-rules.js の判定と式への変換。WaveLog の表示ルール＝ core/base.js displayRules と同じ作り）。
//!
//! 「00」を「なし」と見せる類の置き換えを、利用者が名前を付けて登録し、複数の列から使い回す。
//!   上から順に見て、最初に当てはまったものを表示する。
//!   行＝上から順に試す。行の中の条件は「かつ（AND）」か「または（OR）」でつなぐ（join。無ければかつ）。
//!   かつ は または より先に結ぶ（ふつうの論理式と同じ）: A かつ B または C ＝（A かつ B）または C。
//!   かっこ＝まとまり { join, items: [...] }（中は条件かまた別のかっこ。3 段まで）。かっこの中を先に決める。
//!   条件の無い行＝「どれにも当てはまらないとき」（既定）。
//! 条件の左辺: この列／他の列／式。右辺: 固定値／他の列／式。出す字: 空欄なら元の値のまま、= で始めると式。
//! 同じ組み立てで、表示列の「この列の作り方」も作る（formula_of で式にして当てる）。
//!
//! 形（JSON）は版 4.14 と同じ（書き出した表示列の設定・保存した組み立てをそのまま読める）。

use super::formula::{self, cmp, truthy, V};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

/// 式で「この列」の値を指す名前（中身の式と同じ字）。
pub use super::formula::SELF_KEY;
/// かっこの入れ子は 3 段まで（読み取れる深さ）。
pub const PAREN_MAX: usize = 3;

/// 字か数（読み込んだ設定に数が入っていても読む）。
pub fn de_text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Null => String::new(),
        serde_json::Value::Bool(b) => b.to_string(),
        v => v.to_string(),
    })
}

/// 条件の片側（この列・他の列・固定値・式）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Side {
    #[serde(default, deserialize_with = "de_text")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_text")]
    pub column: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_text")]
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_text")]
    pub expr: String,
}

impl Side {
    pub fn this() -> Side {
        Side { kind: "self".into(), ..Default::default() }
    }
    pub fn column(c: &str) -> Side {
        Side { kind: "column".into(), column: c.into(), ..Default::default() }
    }
    pub fn value(v: &str) -> Side {
        Side { kind: "value".into(), value: v.into(), ..Default::default() }
    }
    pub fn calc(e: &str) -> Side {
        Side { kind: "calc".into(), expr: e.into(), ..Default::default() }
    }
}

/// 1 つの条件。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cond {
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_text")]
    pub join: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Side>,
    #[serde(default, deserialize_with = "de_text")]
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<Side>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right2: Option<Side>,
}

/// かっこ（中を先に決める）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_text")]
    pub join: String,
    pub items: Vec<Item>,
}

/// 条件かかっこ。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)]
pub enum Item {
    Group(Group),
    Cond(Cond),
}

impl Item {
    pub fn join(&self) -> &str {
        match self {
            Item::Group(g) => &g.join,
            Item::Cond(c) => &c.join,
        }
    }
    pub fn set_join(&mut self, j: &str) {
        match self {
            Item::Group(g) => g.join = j.into(),
            Item::Cond(c) => c.join = j.into(),
        }
    }
}

/// 行（条件の並びと、当たったときに出す字・色）。条件が無い行は「どれにも当てはまらないとき」。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleRow {
    #[serde(default)]
    pub conditions: Vec<Item>,
    #[serde(default, deserialize_with = "de_text")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl RuleRow {
    pub fn is_default(&self) -> bool {
        self.conditions.is_empty()
    }
}

/// 名前を付けたルール（行と、条件が見る列の値: raw＝元のデータ／shown＝表示の値）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub rows: Vec<RuleRow>,
    #[serde(rename = "self", default, deserialize_with = "de_text")]
    pub mode: String,
}

/// 登録したルール（名前 → ルール。この PC の覚え lotlist.rules）。
pub type RuleBook = BTreeMap<String, Rule>;

/// 比べ方（画面の言葉）。
pub const OPS: [(&str, &str); 14] = [
    ("eq", "＝ と等しい"),
    ("ne", "≠ と違う"),
    ("contains", "を含む"),
    ("startsWith", "で始まる"),
    ("endsWith", "で終わる"),
    ("empty", "が空欄"),
    ("notEmpty", "が空欄でない"),
    ("gt", "＞ より大きい"),
    ("ge", "≧ 以上"),
    ("lt", "＜ より小さい"),
    ("le", "≦ 以下"),
    ("between", "～ の範囲内"),
    ("regex", "正規表現に一致"),
    ("formula", "（式が真なら）"),
];
/// 右辺の無い比べ方。
pub fn no_right(op: &str) -> bool {
    matches!(op, "empty" | "notEmpty" | "formula")
}
/// 色（読み替えの当たった行の字の色）。
pub const COLORS: [(&str, &str); 5] = [("", "色なし"), ("ok", "● 良い"), ("ng", "● 悪い"), ("warn", "● 注意"), ("muted", "● 目立たせない")];

// ------------------------------------------------------------------ 判定

fn run_calc(src: &str, row: &dyn Fn(&str) -> V) -> V {
    match formula::compiled(src) {
        None => V::Null,
        Some(c) => match c.run(row) {
            V::Null => V::s(""),
            v => v,
        },
    }
}

fn operand(side: Option<&Side>, row: &dyn Fn(&str) -> V, self_col: &str) -> V {
    let Some(s) = side else { return V::s("") };
    match s.kind.as_str() {
        "self" => row(self_col),
        "column" => row(&s.column),
        "calc" => match run_calc(&s.expr, row) {
            V::Null => V::s(""),
            v => v,
        },
        _ => V::Str(s.value.clone()),
    }
}

/// 条件が当てはまるか。
pub fn test(c: &Cond, row: &dyn Fn(&str) -> V, self_col: &str) -> bool {
    let l = operand(c.left.as_ref(), row, self_col);
    let ls = l.text();
    match c.op.as_str() {
        "empty" => return formula::js_trim(&ls).is_empty(),
        "notEmpty" => return !formula::js_trim(&ls).is_empty(),
        "formula" => {
            return c.left.as_ref().is_some_and(|s| s.kind == "calc" && formula::compiled(&s.expr).is_some()) && truthy(&l);
        }
        _ => {}
    }
    let r = operand(c.right.as_ref(), row, self_col);
    let rs = r.text();
    let contains16 = |a: &str, b: &str| a.contains(b);
    match c.op.as_str() {
        "eq" => ls == rs || cmp(&l, &r) == 0,
        "ne" => !(ls == rs || cmp(&l, &r) == 0),
        "contains" => !rs.is_empty() && contains16(&ls, &rs),
        "startsWith" => !rs.is_empty() && ls.starts_with(&rs),
        "endsWith" => !rs.is_empty() && ls.ends_with(&rs),
        "gt" => cmp(&l, &r) > 0,
        "ge" => cmp(&l, &r) >= 0,
        "lt" => cmp(&l, &r) < 0,
        "le" => cmp(&l, &r) <= 0,
        "between" => {
            let r2 = operand(c.right2.as_ref(), row, self_col);
            cmp(&l, &r) >= 0 && cmp(&l, &r2) <= 0
        }
        "regex" => formula::regex_risk(&rs).is_empty() && formula::regex_test(&rs, &ls),
        _ => false,
    }
}

/// 行の中の条件を「または」で区切ったまとまり（それぞれの中は かつ）。先頭の条件の join は見ない。
pub fn or_groups(items: &[Item]) -> Vec<Vec<&Item>> {
    let mut out: Vec<Vec<&Item>> = vec![];
    for (i, it) in items.iter().enumerate() {
        if i == 0 || it.join() == "or" {
            out.push(vec![it]);
        } else if let Some(last) = out.last_mut() {
            last.push(it);
        }
    }
    out
}

/// 条件とかっこの並びが当てはまるか（かっこは中を先に決める。空のかっこは当てはまる扱い）。
pub fn holds(items: &[Item], row: &dyn Fn(&str) -> V, self_col: &str) -> bool {
    if items.is_empty() {
        return true;
    }
    or_groups(items).iter().any(|g| {
        g.iter().all(|it| match it {
            Item::Group(gr) => holds(&gr.items, row, self_col),
            Item::Cond(c) => test(c, row, self_col),
        })
    })
}

/// 当たった行（番号と行。色も使うので行ごと）。
pub fn match_rows<'a>(rows: &'a [RuleRow], row: &dyn Fn(&str) -> V, self_col: &str) -> Option<(usize, &'a RuleRow)> {
    rows.iter().enumerate().find(|(_, r)| r.conditions.is_empty() || holds(&r.conditions, row, self_col))
}

/// 当たった行の出す字（= で始まれば式の答え）。
pub fn text_of(hit: &RuleRow, row: &dyn Fn(&str) -> V) -> String {
    match hit.text.strip_prefix('=') {
        Some(e) => run_calc(e, row).text(),
        None => hit.text.clone(),
    }
}

// ------------------------------------------------------------------ 式へ

fn is_num_lit(t: &str) -> bool {
    // ^-?(0|[1-9]\d*)(\.\d+)?$
    let t = t.strip_prefix('-').unwrap_or(t);
    let (int, frac) = match t.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (t, None),
    };
    let int_ok = int == "0" || (!int.is_empty() && !int.starts_with('0') && int.bytes().all(|b| b.is_ascii_digit()));
    int_ok && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

/// 覚えの順を保つ重なり無しの並び（JS の Set）。
#[derive(Default)]
struct Notes(Vec<String>);
impl Notes {
    fn add(&mut self, s: String) {
        if !self.0.contains(&s) {
            self.0.push(s);
        }
    }
}

fn lit(v: &str, notes: &mut Notes, as_text: bool) -> String {
    if !as_text && is_num_lit(v) {
        return v.to_string();
    }
    if !v.contains('\'') {
        return format!("'{v}'");
    }
    if !v.contains('"') {
        return format!("\"{v}\"");
    }
    notes.add(format!("「{v}」は ' と \" を両方含むので式にできません（' を外しました）"));
    format!("'{}'", v.replace('\'', ""))
}

/// ルールを同じ意味の式へ（行＝if の入れ子・条件＝and／or・既定＝最後の値）。WaveLog の toFormula と同じ。→ (式, 注意)
/// self_expr: 「この列」を指す式（省くと [列]。計算列は ''）。shown: 「表示の値」で見ているルール。
pub fn to_formula(rows: &[RuleRow], column: &str, self_expr: Option<&str>, shown: bool) -> (String, Vec<String>) {
    let mut notes = Notes::default();
    let selfx = self_expr.map(str::to_string).unwrap_or_else(|| format!("[{column}]"));
    let fix_expr = |e: &str| format!("({})", e.split("[この列]").collect::<Vec<_>>().join(&selfx));
    fn side(sd: Option<&Side>, as_text: bool, selfx: &str, fix: &dyn Fn(&str) -> String, notes: &mut Notes) -> String {
        let Some(sd) = sd else { return "''".into() };
        match sd.kind.as_str() {
            "self" => selfx.to_string(),
            "column" => format!("[{}]", sd.column),
            "calc" => fix(&sd.expr),
            _ => lit(&sd.value, notes, as_text),
        }
    }
    fn cond(c: &Cond, selfx: &str, fix: &dyn Fn(&str) -> String, notes: &mut Notes) -> String {
        let l = side(c.left.as_ref(), false, selfx, fix, notes);
        let r = |s: Option<&Side>, notes: &mut Notes| side(s, true, selfx, fix, notes);
        match c.op.as_str() {
            "formula" => l,
            "empty" => format!("trim({l}) = ''"),
            "notEmpty" => format!("trim({l}) <> ''"),
            "eq" => format!("cmp({l}, {}) = 0", r(c.right.as_ref(), notes)),
            "ne" => format!("cmp({l}, {}) <> 0", r(c.right.as_ref(), notes)),
            "gt" => format!("cmp({l}, {}) > 0", r(c.right.as_ref(), notes)),
            "ge" => format!("cmp({l}, {}) >= 0", r(c.right.as_ref(), notes)),
            "lt" => format!("cmp({l}, {}) < 0", r(c.right.as_ref(), notes)),
            "le" => format!("cmp({l}, {}) <= 0", r(c.right.as_ref(), notes)),
            "between" => {
                let a = r(c.right.as_ref(), notes);
                let b = r(c.right2.as_ref(), notes);
                format!("(cmp({l}, {a}) >= 0 and cmp({l}, {b}) <= 0)")
            }
            "contains" | "startsWith" | "endsWith" | "regex" => {
                let f = match c.op.as_str() {
                    "contains" => "contains",
                    "startsWith" => "startswith",
                    "endsWith" => "endswith",
                    _ => "match",
                };
                let rs = c.right.clone().unwrap_or_default();
                if rs.kind == "value" {
                    let v = rs.value.clone();
                    if v.is_empty() && c.op != "regex" {
                        return "0".into();
                    }
                    if c.op == "regex" {
                        if !formula::regex_ok(&v) && formula::regex_risk(&v).is_empty() {
                            notes.add(format!("正規表現「{v}」は読めないので、この条件は「当たらない」にしました"));
                            return "0".into();
                        }
                        let why = formula::regex_risk(&v);
                        if !why.is_empty() {
                            notes.add(format!("正規表現「{v}」: {why}。この条件は「当たらない」にしました"));
                            return "0".into();
                        }
                    }
                    return format!("{f}({l}, {})", r(Some(&rs), notes));
                }
                let rr = r(Some(&rs), notes);
                if c.op == "regex" {
                    format!("{f}({l}, {rr})")
                } else {
                    format!("(len({rr}) > 0 and {f}({l}, {rr}))")
                }
            }
            op => {
                notes.add(format!("知らない比べ方（{op}）は式にできません"));
                "0".into()
            }
        }
    }
    fn logic(items: &[Item], selfx: &str, fix: &dyn Fn(&str) -> String, notes: &mut Notes) -> String {
        let gs: Vec<String> = or_groups(items)
            .iter()
            .map(|g| {
                g.iter()
                    .map(|it| match it {
                        Item::Group(gr) => {
                            format!("({})", if gr.items.is_empty() { "1".to_string() } else { logic(&gr.items, selfx, fix, notes) })
                        }
                        Item::Cond(c) => cond(c, selfx, fix, notes),
                    })
                    .collect::<Vec<_>>()
                    .join(" and ")
            })
            .collect();
        if gs.len() > 1 {
            gs.iter().map(|g| format!("({g})")).collect::<Vec<_>>().join(" or ")
        } else {
            gs.into_iter().next().unwrap_or_default()
        }
    }
    let out = |r: &RuleRow, notes: &mut Notes| -> String {
        if let Some(e) = r.text.strip_prefix('=') {
            return fix_expr(e);
        }
        if r.text.is_empty() {
            return selfx.clone();
        }
        lit(&r.text, notes, false)
    };
    let mut tail = selfx.clone();
    let mut body: Vec<(String, String)> = vec![];
    for r in rows {
        if r.color.as_deref().is_some_and(|c| !c.is_empty()) {
            notes.add("色（●良い・悪い…）は式にできません。色が要るなら、式の列にも同じルールを付けてください".into());
        }
        if r.conditions.is_empty() {
            tail = out(r, &mut notes);
            break;
        }
        let l = logic(&r.conditions, &selfx, &fix_expr, &mut notes);
        let o = out(r, &mut notes);
        body.push((l, o));
    }
    let mut expr = tail;
    for (c, o) in body.into_iter().rev() {
        expr = format!("if({c}, {o}, {expr})");
    }
    if shown {
        notes.add("「表示の値」で見ているルールです。式は元のデータで比べます（作り方の式は元のデータから作るため）".into());
    }
    (expr, notes.0)
}

/// 組み立て（行の並び）→ 式。この列の作り方で、計算列（元の値が無い列）は「この列」を空欄として扱う。
pub fn formula_of(rows: &[RuleRow], column: &str, computed: bool) -> (String, Vec<String>) {
    to_formula(rows, column, computed.then_some("''"), false)
}

// ------------------------------------------------------------------ 読み方（ことばで 1 行）

fn op_read(op: &str) -> &str {
    match op {
        "eq" => "＝",
        "ne" => "≠",
        "gt" => "＞",
        "ge" => "≧",
        "lt" => "＜",
        "le" => "≦",
        "contains" => "を含む",
        "startsWith" => "で始まる",
        "endsWith" => "で終わる",
        "empty" => "が空欄",
        "notEmpty" => "が空欄でない",
        "between" => "が範囲内",
        "regex" => "が正規表現に一致",
        "formula" => "",
        o => o,
    }
}

fn side_read(sd: Option<&Side>, self_label: &str, label_of: &dyn Fn(&str) -> String) -> String {
    let Some(sd) = sd else { return String::new() };
    match sd.kind.as_str() {
        "self" => self_label.to_string(),
        "column" => label_of(&sd.column),
        "calc" => format!("式〔{}〕", sd.expr.chars().take(24).collect::<String>()),
        _ => format!("「{}」", sd.value),
    }
}

fn cond_read(c: &Cond, self_label: &str, label_of: &dyn Fn(&str) -> String) -> String {
    let l = side_read(c.left.as_ref(), self_label, label_of);
    let w = op_read(&c.op);
    if c.op == "formula" {
        return format!("{l} が真");
    }
    if no_right(&c.op) {
        return format!("{l} {w}");
    }
    let r = side_read(c.right.as_ref(), self_label, label_of);
    if c.op == "between" {
        return format!("{l} が {r}〜{}", side_read(c.right2.as_ref(), self_label, label_of));
    }
    if ["＝", "≠", "＞", "≧", "＜", "≦"].contains(&w) {
        format!("{l} {w} {r}")
    } else {
        format!("{l} が {r} {w}")
    }
}

/// 読み方。明示のかっこは（ ）、かつ が先に結ぶ所は［ ］で示す（同じ段に かつ と または が混ざるときだけ）。
pub fn read_of(items: &[Item], self_label: &str, label_of: &dyn Fn(&str) -> String) -> String {
    let groups = or_groups(items);
    let gs: Vec<String> = groups
        .iter()
        .map(|g| {
            g.iter()
                .map(|it| match it {
                    Item::Group(gr) => format!("（{}）", read_of(&gr.items, self_label, label_of)),
                    Item::Cond(c) => cond_read(c, self_label, label_of),
                })
                .collect::<Vec<_>>()
                .join(" かつ ")
        })
        .collect();
    let mixed = gs.len() > 1 && groups.iter().any(|g| g.len() > 1);
    gs.iter()
        .enumerate()
        .map(|(i, g)| if mixed && groups[i].len() > 1 { format!("［{g}］") } else { g.clone() })
        .collect::<Vec<_>>()
        .join(" または ")
}

// ------------------------------------------------------------------ 場所（"行.位置.位置…"）で組み立てをたどる

/// path の場所の並び（行そのもの か、かっこの中）。path は "行" か "行.位置.位置…"。
pub fn list_at<'a>(rows: &'a mut [RuleRow], path: &str) -> Option<&'a mut Vec<Item>> {
    let p: Vec<usize> = path.split('.').filter_map(|x| x.parse().ok()).collect();
    let mut list = &mut rows.get_mut(*p.first()?)?.conditions;
    for &k in &p[1..] {
        match list.get_mut(k)? {
            Item::Group(g) => list = &mut g.items,
            Item::Cond(_) => return None,
        }
    }
    Some(list)
}

/// path の項目を持つ並びと、その位置。
pub fn locate<'a>(rows: &'a mut [RuleRow], path: &str) -> Option<(&'a mut Vec<Item>, usize)> {
    let (parent, last) = path.rsplit_once('.')?;
    let i: usize = last.parse().ok()?;
    let list = list_at(rows, parent)?;
    (i < list.len()).then_some((list, i))
}

/// 「この列」を列 col に置き換える（保存したルールで別の列を作るとき。「この列」は作る列そのものになってしまうため）。
/// 置き換えた所があれば true
pub fn bind_self(rows: &mut [RuleRow], col: &str) -> bool {
    fn side(s: &mut Option<Side>, col: &str) -> bool {
        match s {
            Some(x) if x.kind == "self" => {
                *x = Side::column(col);
                true
            }
            _ => false,
        }
    }
    fn items(list: &mut [Item], col: &str) -> bool {
        let mut hit = false;
        for it in list {
            hit |= match it {
                Item::Group(g) => items(&mut g.items, col),
                Item::Cond(c) => side(&mut c.left, col) | side(&mut c.right, col) | side(&mut c.right2, col),
            };
        }
        hit
    }
    let mut hit = false;
    for r in rows {
        hit |= items(&mut r.conditions, col);
    }
    hit
}

/// 「この列」を見ているか
pub fn uses_self(rows: &[RuleRow]) -> bool {
    bind_self(&mut rows.to_vec(), "")
}

/// 行のすぐ下の深さを 0 とした、かっこの深さ。
pub fn depth_of(path: &str) -> usize {
    path.split('.').count().saturating_sub(2)
}

/// 中が空になったかっこを消す（消した結果また空になった外側も）。
pub fn prune(items: &mut Vec<Item>) {
    for i in (0..items.len()).rev() {
        if let Item::Group(g) = &mut items[i] {
            prune(&mut g.items);
            if g.items.is_empty() {
                items.remove(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_self_replaces_this_column_everywhere() {
        let mut rows: Vec<RuleRow> = serde_json::from_value(serde_json::json!([
            {"conditions": [{"left": {"kind": "self"}, "op": "eq", "right": {"kind": "value", "value": "A"}},
                            {"join": "or", "items": [{"left": {"kind": "column", "column": "X"}, "op": "eq", "right": {"kind": "self"}}]}],
             "text": "a"},
            {"conditions": [], "text": "b"}
        ]))
        .unwrap();
        assert!(uses_self(&rows));
        assert!(bind_self(&mut rows, "材質"));
        assert!(!uses_self(&rows));
        let s = serde_json::to_string(&rows).unwrap();
        assert!(!s.contains("\"self\""));
        assert_eq!(s.matches("材質").count(), 2);
    }

    fn row(k: &str) -> V {
        match k {
            "区分" => V::s("00"),
            "量" => V::s("120"),
            "名" => V::s("A5182"),
            _ => V::Null,
        }
    }

    fn c(left: Side, op: &str, right: Option<Side>) -> Item {
        Item::Cond(Cond { join: String::new(), left: Some(left), op: op.into(), right, right2: None })
    }

    #[test]
    fn rules_pick_the_first_row_that_holds() {
        let rows = vec![
            RuleRow { conditions: vec![c(Side::this(), "eq", Some(Side::value("0")))], text: "なし".into(), color: Some("muted".into()) },
            RuleRow { conditions: vec![], text: "=[この列] + '!'".into(), color: None },
        ];
        let (i, hit) = match_rows(&rows, &row, "区分").unwrap();
        assert_eq!((i, hit.text.as_str()), (0, "なし"));
        let (i, _) = match_rows(&rows, &row, "名").unwrap();
        assert_eq!(i, 1);
        // かつ が先に結ぶ: 偽 かつ 真 または 真 ＝ 真
        let mut b = c(Side::column("名"), "contains", Some(Side::value("A")));
        b.set_join("and");
        let mut d = c(Side::column("量"), "gt", Some(Side::value("100")));
        d.set_join("or");
        let items = vec![c(Side::column("量"), "lt", Some(Side::value("10"))), b, d];
        assert!(holds(&items, &row, "区分"));
    }

    /// ルールを式にすると、同じ答えになる（JS の toFormula と同じ形の式）。
    #[test]
    fn rules_become_the_same_formula() {
        let rows = vec![
            RuleRow { conditions: vec![c(Side::this(), "eq", Some(Side::value("00")))], text: "なし".into(), color: None },
            RuleRow { conditions: vec![c(Side::this(), "empty", None)], text: "".into(), color: None },
            RuleRow { conditions: vec![], text: "あり".into(), color: None },
        ];
        let (e, notes) = to_formula(&rows, "区分", None, false);
        assert_eq!(e, "if(cmp([区分], '00') = 0, 'なし', if(trim([区分]) = '', [区分], 'あり'))");
        assert!(notes.is_empty());
        let f = formula::compile(&e).unwrap();
        assert_eq!(f.run(&row).text(), "なし");
        let (e2, _) = formula_of(&rows, "区分", true);
        assert!(e2.contains("cmp('', '00')"));
    }

    #[test]
    fn reads_like_words() {
        let mut b = c(Side::column("名"), "contains", Some(Side::value("A")));
        b.set_join("or");
        let mut d = c(Side::column("量"), "gt", Some(Side::value("100")));
        d.set_join("and");
        let items = vec![c(Side::this(), "eq", Some(Side::value("1"))), b, d];
        let s = read_of(&items, "区分", &|k| k.to_string());
        assert_eq!(s, "区分 ＝ 「1」 または ［名 が 「A」 を含む かつ 量 ＞ 「100」］");
    }

    #[test]
    fn reads_the_json_of_4_14() {
        let j = r#"{"rows":[{"conditions":[{"left":{"kind":"self"},"op":"eq","right":{"kind":"value","value":5}},
            {"join":"or","items":[{"left":{"kind":"column","column":"x"},"op":"empty"}]}],"text":"五","color":"ok"}],"self":"shown"}"#;
        let r: Rule = serde_json::from_str(j).unwrap();
        assert_eq!(r.mode, "shown");
        assert!(matches!(&r.rows[0].conditions[1], Item::Group(g) if g.join == "or"));
        assert!(matches!(&r.rows[0].conditions[0], Item::Cond(c) if c.right.as_ref().unwrap().value == "5"));
    }
}
