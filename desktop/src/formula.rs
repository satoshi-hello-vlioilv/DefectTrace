//! 式（版 4.14 の lotscope/list-formula.js を移した物。WaveLog の static/js/list/list-formula.js と同じ書き方・同じ答え）。
//!
//! ロット表の「計算で作る列」・読み替えルールの条件と出す字・作り方の窓が使う。直すときは JS（WaveLog）と答えをそろえる
//! （試験 formula_cases.json は版 4.14 の JS の list-formula.js そのものに計算させて固めた答え。
//! JS は版 5.0 で外したので作り直さない。作った道具は git の履歴の formula_cases.mjs）。
//!
//! 設計の要点（JS の注釈から）
//! - **eval を使わない。** 式は利用者が書く物で、保存して他の PC でも動く。自前で字句解析→構文解析→評価を行い、書ける物を最初から限る
//! - **壊れた式は列ごと落とさず、その行だけ空にする**（表示ルールと同じ方針）。式の誤りは書いている最中に伝える（check）
//!
//! 書ける物:
//!
//! ```text
//!     [列名]              その行のその列の値
//!     数値 / '文字列'     そのまま
//!     + - * / %  ( )      四則（+ は数値どうしなら足し算、片方が文字なら連結）
//!     = <> < <= > >=      比較（真なら 1、偽なら 0）
//!     and / or / not      論理
//!     if(条件, 真, 偽)    条件分岐
//!     ほか関数（SIGS）
//! ```
//!
//! 字の長さ・位置は JS と同じく UTF-16 の単位で数える（len('𠮷') は 2）。

use regex::Regex;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// 長すぎる式は読めないので入口で断る（2000 字。表示ルールを式へ変換すると 400 字を超えることがある）。
pub const MAX_LEN: usize = 2000;
const RE_MAX: usize = 200;
/// 重すぎる正規表現・長すぎる答えを断る（サーバーの services/formula.py の regex_risk・RE_TEXT_MAX・STR_MAX と同じ決まり）
const RE_TEXT_MAX: usize = 2000;
const STR_MAX: usize = 100_000;
const DOT_REPEAT_MAX: usize = 2;
const REPT_MAX: usize = 10_000;

/// 式の値（JS の null・数・字）。
#[derive(Clone, Debug, PartialEq)]
pub enum V {
    Null,
    Num(f64),
    Str(String),
}

impl V {
    pub fn s(t: impl Into<String>) -> V {
        V::Str(t.into())
    }
    pub fn is_null(&self) -> bool {
        matches!(self, V::Null)
    }
    /// JS の String(v)（null は空）。
    pub fn text(&self) -> String {
        text_of(self)
    }
}

impl From<&str> for V {
    fn from(s: &str) -> V {
        V::Str(s.to_string())
    }
}

// ------------------------------------------------------------------ JS の数と字

/// JS の String(数)（Number.prototype.toString。最短の桁で、21 桁からは指数）。
pub fn js_num(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if x == 0.0 {
        return "0".into();
    }
    let neg = x < 0.0;
    // Rust の {:e} は最短で戻せる桁（JS と同じ桁）を出す: "1.2345e3"
    let e = format!("{:e}", x.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let exp: i32 = exp.parse().unwrap_or(0);
    let k = digits.len() as i32;
    let n = exp + 1;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let sign = if n > 0 { "+" } else { "-" };
        let m = if k == 1 { digits.clone() } else { format!("{}.{}", &digits[..1], &digits[1..]) };
        format!("{m}e{sign}{}", (n - 1).abs())
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// JS の parseFloat（前の空白を飛ばし、読める所までを数にする。読めなければ None）。
pub fn parse_float(s: &str) -> Option<f64> {
    let t = s.trim_start_matches(js_space);
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    if t[i..].starts_with("Infinity") {
        return Some(if b.first() == Some(&b'-') { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    let start_digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut seen = i > start_digits;
    if i < b.len() && b[i] == b'.' {
        let j = i + 1;
        let mut k = j;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k > j || seen {
            seen = seen || k > j;
            i = k;
        }
    }
    if !seen {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut k = i + 1;
        if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
            k += 1;
        }
        let d0 = k;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k > d0 {
            i = k;
        }
    }
    t[..i].parse::<f64>().ok()
}

/// JS の空白（trim が落とす字）。
fn js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

pub fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

fn u16s(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn from16(v: &[u16]) -> String {
    String::from_utf16_lossy(v)
}

/// UTF-16 の長さ（JS の length）。
pub fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS の文字の比べ方（UTF-16 の並び）。
pub fn cmp16(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// JS の slice(start, end)（負は後ろから・はみ出しは詰める。数は小数を切る）。
fn slice16(v: &[u16], start: f64, end: Option<f64>) -> String {
    let n = v.len() as f64;
    let rel = |x: f64| -> usize {
        let x = if x.is_nan() { 0.0 } else { x.trunc() };
        (if x < 0.0 { (n + x).max(0.0) } else { x.min(n) }) as usize
    };
    let a = rel(start);
    let b = end.map(rel).unwrap_or(v.len());
    if b <= a {
        String::new()
    } else {
        from16(&v[a..b])
    }
}

pub fn num_of(v: &V) -> Option<f64> {
    match v {
        V::Null => None,
        V::Num(n) => Some(*n),
        V::Str(s) if s.is_empty() => None,
        V::Str(s) => parse_float(&s.replace(',', "")).filter(|n| n.is_finite()),
    }
}

pub fn text_of(v: &V) -> String {
    match v {
        V::Null => String::new(),
        V::Num(n) => js_num(*n),
        V::Str(s) => s.clone(),
    }
}

pub fn truthy(v: &V) -> bool {
    match num_of(v) {
        None => !text_of(v).is_empty(),
        Some(n) => n != 0.0,
    }
}

/// 表示ルールの比べ方の数の読み方（緩い: 前後の空白・3 桁区切り・先頭のゼロ・「+」を許す）。
pub fn loose_num(v: &V) -> Option<f64> {
    let t = js_trim(&text_of(v)).replace(',', "");
    if t.is_empty() {
        return None;
    }
    let b = t.as_bytes();
    let mut i = usize::from(b[0] == b'-' || b[0] == b'+');
    let rest = &b[i..];
    // ^[-+]?(\d+\.?\d*|\.\d+)$
    let ok = if rest.first() == Some(&b'.') {
        rest.len() > 1 && rest[1..].iter().all(u8::is_ascii_digit)
    } else {
        let mut d = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            d += 1;
        }
        if d == 0 {
            false
        } else {
            if i < b.len() && b[i] == b'.' {
                i += 1;
            }
            b[i..].iter().all(u8::is_ascii_digit)
        }
    };
    if !ok {
        return None;
    }
    t.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// 表示ルールの比べ方（両辺が数に読めれば数で、そうでなければ字で。-1・0・1）。表示ルールの判定もこの 1 本を呼ぶ。
pub fn cmp(a: &V, b: &V) -> i32 {
    if let (Some(x), Some(y)) = (loose_num(a), loose_num(b)) {
        return if x < y {
            -1
        } else if x > y {
            1
        } else {
            0
        };
    }
    match cmp16(&text_of(a), &text_of(b)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
    }
}

/// 比べるためだけの「本当に数か」（元の字へ戻して一致するときだけ数。'010' = 10 を真にしない）。
fn strict_num(v: &V) -> Option<f64> {
    match v {
        V::Num(n) => Some(*n),
        _ => {
            let s = text_of(v);
            let s = js_trim(&s);
            if s.is_empty() {
                return None;
            }
            let n: f64 = s.parse().ok()?;
            (n.is_finite() && js_num(n) == s).then_some(n)
        }
    }
}

/// = と同じ比べ方（どちらも本当に数なら数で、ほかは字で）。
fn eq_of(a: &V, b: &V) -> bool {
    match (strict_num(a), strict_num(b)) {
        (Some(x), Some(y)) => x == y,
        _ => text_of(a) == text_of(b),
    }
}

// ------------------------------------------------------------------ 字句解析

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Col(String),
    Str(String),
    Num(f64),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
    Name(String),
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let mut out = vec![];
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let ch = cs[i];
        if ch.is_whitespace() || ch == '\u{feff}' {
            i += 1;
            continue;
        }
        if ch == '[' {
            let Some(end) = cs[i + 1..].iter().position(|c| *c == ']') else {
                return Err("列名の [ ] が閉じていません".into());
            };
            out.push(Tok::Col(cs[i + 1..i + 1 + end].iter().collect()));
            i += end + 2;
            continue;
        }
        if ch == '\'' || ch == '"' {
            let Some(end) = cs[i + 1..].iter().position(|c| *c == ch) else {
                return Err("文字列の引用符が閉じていません".into());
            };
            out.push(Tok::Str(cs[i + 1..i + 1 + end].iter().collect()));
            i += end + 2;
            continue;
        }
        if ch.is_ascii_digit() {
            // ^\d+(\.\d+)?
            let mut j = i;
            while j < cs.len() && cs[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < cs.len() && cs[j] == '.' && cs[j + 1].is_ascii_digit() {
                j += 1;
                while j < cs.len() && cs[j].is_ascii_digit() {
                    j += 1;
                }
            }
            let t: String = cs[i..j].iter().collect();
            out.push(Tok::Num(t.parse().unwrap_or(0.0)));
            i = j;
            continue;
        }
        let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
        let op2 = match two.as_str() {
            "<=" => Some("<="),
            ">=" => Some(">="),
            "<>" | "!=" => Some("<>"),
            _ => None,
        };
        if let Some(op) = op2 {
            out.push(Tok::Op(op));
            i += 2;
            continue;
        }
        let one = match ch {
            '+' => Some(Tok::Op("+")),
            '-' => Some(Tok::Op("-")),
            '*' => Some(Tok::Op("*")),
            '/' => Some(Tok::Op("/")),
            '%' => Some(Tok::Op("%")),
            '(' => Some(Tok::LParen),
            ')' => Some(Tok::RParen),
            ',' => Some(Tok::Comma),
            '=' => Some(Tok::Op("=")),
            '<' => Some(Tok::Op("<")),
            '>' => Some(Tok::Op(">")),
            _ => None,
        };
        if let Some(t) = one {
            out.push(t);
            i += 1;
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let mut j = i;
            while j < cs.len() && (cs[j].is_ascii_alphanumeric() || cs[j] == '_') {
                j += 1;
            }
            out.push(Tok::Name(cs[i..j].iter().collect::<String>().to_lowercase()));
            i = j;
            continue;
        }
        return Err(format!("使えない文字です: {ch}"));
    }
    Ok(out)
}

// ------------------------------------------------------------------ 構文解析（下降型）

#[derive(Clone, Debug)]
enum Node {
    Num(f64),
    Str(String),
    Col(String),
    Neg(Box<Node>),
    Not(Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Cmp(&'static str, Box<Node>, Box<Node>),
    Bin(&'static str, Box<Node>, Box<Node>),
    Call(String, Vec<Node>),
}

struct Parser {
    ts: Vec<Tok>,
    p: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.ts.get(self.p)
    }
    fn is_name(&self, n: &str) -> bool {
        matches!(self.peek(), Some(Tok::Name(x)) if x == n)
    }
    fn is_op(&self, ops: &[&str]) -> Option<&'static str> {
        match self.peek() {
            Some(Tok::Op(o)) if ops.contains(o) => Some(o),
            _ => None,
        }
    }
    fn or_expr(&mut self) -> Result<Node, String> {
        let mut n = self.and_expr()?;
        while self.is_name("or") {
            self.p += 1;
            n = Node::Or(Box::new(n), Box::new(self.and_expr()?));
        }
        Ok(n)
    }
    fn and_expr(&mut self) -> Result<Node, String> {
        let mut n = self.cmp_expr()?;
        while self.is_name("and") {
            self.p += 1;
            n = Node::And(Box::new(n), Box::new(self.cmp_expr()?));
        }
        Ok(n)
    }
    fn cmp_expr(&mut self) -> Result<Node, String> {
        let mut n = self.add_expr()?;
        while let Some(op) = self.is_op(&["=", "<>", "<", "<=", ">", ">="]) {
            self.p += 1;
            n = Node::Cmp(op, Box::new(n), Box::new(self.add_expr()?));
        }
        Ok(n)
    }
    fn add_expr(&mut self) -> Result<Node, String> {
        let mut n = self.mul_expr()?;
        while let Some(op) = self.is_op(&["+", "-"]) {
            self.p += 1;
            n = Node::Bin(op, Box::new(n), Box::new(self.mul_expr()?));
        }
        Ok(n)
    }
    fn mul_expr(&mut self) -> Result<Node, String> {
        let mut n = self.unary()?;
        while let Some(op) = self.is_op(&["*", "/", "%"]) {
            self.p += 1;
            n = Node::Bin(op, Box::new(n), Box::new(self.unary()?));
        }
        Ok(n)
    }
    fn unary(&mut self) -> Result<Node, String> {
        if self.is_op(&["-"]).is_some() {
            self.p += 1;
            return Ok(Node::Neg(Box::new(self.unary()?)));
        }
        if self.is_name("not") {
            self.p += 1;
            return Ok(Node::Not(Box::new(self.unary()?)));
        }
        self.atom()
    }
    fn atom(&mut self) -> Result<Node, String> {
        let Some(x) = self.peek().cloned() else { return Err("式が途中で終わっています".into()) };
        match x {
            Tok::Num(v) => {
                self.p += 1;
                Ok(Node::Num(v))
            }
            Tok::Str(v) => {
                self.p += 1;
                Ok(Node::Str(v))
            }
            Tok::Col(v) => {
                self.p += 1;
                Ok(Node::Col(v))
            }
            Tok::LParen => {
                self.p += 1;
                let n = self.or_expr()?;
                if self.peek() != Some(&Tok::RParen) {
                    return Err(") が必要です".into());
                }
                self.p += 1;
                Ok(n)
            }
            Tok::Name(name) => {
                self.p += 1;
                if self.peek() != Some(&Tok::LParen) {
                    return Err(format!("関数の ( が必要です: {name}"));
                }
                self.p += 1;
                let mut args = vec![];
                if self.peek() == Some(&Tok::RParen) {
                    self.p += 1;
                } else {
                    args.push(self.or_expr()?);
                    while self.peek() == Some(&Tok::Comma) {
                        self.p += 1;
                        args.push(self.or_expr()?);
                    }
                    if self.peek() != Some(&Tok::RParen) {
                        return Err(") が必要です".into());
                    }
                    self.p += 1;
                }
                // 知らない関数はここで断る（評価まで待つと、実データの行が全部空になってから気づく）
                if name != "if" && !FUNC_NAMES.contains(&name.as_str()) {
                    return Err(format!("知らない関数です: {name}"));
                }
                if name == "if" && args.len() < 2 {
                    return Err("if は if(条件, 真のとき, 偽のとき) です".into());
                }
                if let Some(need) = arity(&name) {
                    if args.len() != need {
                        return Err(format!("{name} は引数が{need}個です（{}個でした）", args.len()));
                    }
                }
                if let Some((lo, hi)) = arity_range(&name) {
                    if args.len() < lo || args.len() > hi {
                        return Err(format!("{name} は引数が{lo}〜{hi}個です（{}個でした）", args.len()));
                    }
                }
                // 正規表現を字で書いたときは、書いている最中に確かめる
                if REGEX_FUNCS.contains(&name.as_str()) {
                    if let Some(Node::Str(src)) = args.get(1) {
                        if let Err(e) = re_of(src, false) {
                            return Err(format!("{name} の正規表現として読めません: {e}"));
                        }
                    }
                }
                Ok(Node::Call(name, args))
            }
            _ => Err("式として読めません".into()),
        }
    }
}

fn parse(src: &str) -> Result<Node, String> {
    if len16(src) > MAX_LEN {
        return Err(format!("式が長すぎます({MAX_LEN}文字まで)"));
    }
    let mut p = Parser { ts: lex(src)?, p: 0 };
    let n = p.or_expr()?;
    if p.p < p.ts.len() {
        return Err("式の後ろに余分なものがあります".into());
    }
    Ok(n)
}

// ------------------------------------------------------------------ 関数の表

const FUNC_NAMES: &[&str] = &[
    "num",
    "text",
    "abs",
    "round",
    "len",
    "left",
    "right",
    "trim",
    "upper",
    "lower",
    "concat",
    "coalesce",
    "mid",
    "find",
    "replace",
    "extract",
    "match",
    "regreplace",
    "split",
    "contains",
    "cmp",
    "startswith",
    "endswith",
    "hankaku",
    "conv",
    "padleft",
    "count",
    "regcount",
    "lenb",
    "rept",
    "min",
    "max",
    "sum",
    "avg",
    "int",
    "ceil",
    "roundup",
    "rounddown",
    "sqrt",
    "isnum",
    "isblank",
    "ifs",
    "switch",
    "year",
    "month",
    "day",
    "hour",
    "minute",
    "weekday",
    "date",
    "datediff",
    "kamadate",
];
const REGEX_FUNCS: &[&str] = &["extract", "match", "regreplace", "regcount"];

fn arity(n: &str) -> Option<usize> {
    Some(match n {
        "cmp" | "round" | "left" | "right" | "find" | "match" | "contains" | "startswith" | "endswith" | "count" | "regcount" | "rept" => 2,
        "replace" | "regreplace" | "split" => 3,
        "num" | "text" | "abs" | "len" | "trim" | "upper" | "lower" | "hankaku" | "lenb" | "int" | "ceil" | "sqrt" | "isnum"
        | "isblank" | "year" | "month" | "day" | "hour" | "minute" | "weekday" | "date" => 1,
        _ => return None,
    })
}

fn arity_range(n: &str) -> Option<(usize, usize)> {
    Some(match n {
        "mid" | "extract" | "padleft" => (2, 3),
        "conv" => (2, 9),
        "roundup" | "rounddown" | "kamadate" => (1, 2),
        "datediff" => (2, 3),
        "ifs" => (2, 40),
        "switch" => (3, 41),
        "min" | "max" | "sum" | "avg" => (1, 30),
        _ => return None,
    })
}

/// 関数の名前と引数の形（候補の表示用・書き方の説明と同じ言葉）。
pub const SIGS: &[(&str, &str, &str)] = &[
    ("if", "条件, 真のとき, 偽のとき", "条件で切り替える"),
    ("and", "", "論理（a and b）"),
    ("or", "", "論理（a or b）"),
    ("not", "", "論理（not a）"),
    ("round", "x, 桁", "四捨五入"),
    ("abs", "x", "絶対値"),
    ("num", "x", "数として読む"),
    ("text", "x", "文字として読む"),
    ("len", "x", "文字数"),
    ("left", "x, 文字数", "左から切り出す"),
    ("right", "x, 文字数", "右から切り出す"),
    ("mid", "x, 何文字目, 文字数", "途中を切り出す（位置は1から）"),
    ("find", "x, 字", "字の位置（無ければ0）"),
    ("split", "x, 区切り, 何番目", "区切って何番目か"),
    ("trim", "x", "前後の空白を取る"),
    ("upper", "x", "大文字へ"),
    ("lower", "x", "小文字へ"),
    ("concat", "a, b", "つなぐ"),
    ("coalesce", "a, b", "空ならb"),
    ("replace", "x, 字, 置く字", "字を置き換える"),
    ("regreplace", "x, 正規表現, 置く字", "正規表現で置き換える"),
    ("hankaku", "x", "全角の英数を半角へ"),
    ("padleft", "x, 桁, 字", "左を字で埋める"),
    ("extract", "x, 正規表現, 組", "正規表現で抜き出す"),
    ("match", "x, 正規表現", "正規表現に合うか"),
    ("contains", "x, 字", "字を含むか"),
    ("cmp", "a, b", "比べる（数に読めれば数で・-1／0／1）"),
    ("startswith", "x, 字", "字で始まるか"),
    ("endswith", "x, 字", "字で終わるか"),
    ("conv", "'変換表', 値…", "変換表で読み替える（設定の「変換表」）"),
    ("count", "x, 字", "字が何回出てくるか"),
    ("regcount", "x, 正規表現", "正規表現に合う所の数"),
    ("lenb", "x", "バイト数（全角 2・半角 1）"),
    ("rept", "x, 回数", "字をくり返す"),
    ("min", "a, b, …", "いちばん小さい数"),
    ("max", "a, b, …", "いちばん大きい数"),
    ("sum", "a, b, …", "数の合計"),
    ("avg", "a, b, …", "数の平均"),
    ("int", "x", "小数を切り捨てた整数（小さい側）"),
    ("ceil", "x", "小数を切り上げた整数"),
    ("roundup", "x, 桁", "切り上げ（0 から遠い側）"),
    ("rounddown", "x, 桁", "切り捨て（0 の側）"),
    ("sqrt", "x", "平方根"),
    ("isnum", "x", "数か（1／0）"),
    ("isblank", "x", "空か（1／0）"),
    ("ifs", "条件1, 答え1, …, どれでもない時", "条件を順に見て、最初に合った答え"),
    ("switch", "x, 値1, 答え1, …, どれでもない時", "値で切り替える"),
    ("year", "日時", "年"),
    ("month", "日時", "月"),
    ("day", "日時", "日"),
    ("hour", "日時", "時"),
    ("minute", "日時", "分"),
    ("weekday", "日時", "曜日（1＝日 〜 7＝土）"),
    ("date", "日時", "年月日（2026-10-01 の形）"),
    ("datediff", "始め, 終わり, 'm'", "日時の差（d＝日・h＝時間・m＝分・s＝秒）"),
    (
        "kamadate",
        "釜番, 基準日",
        "釜番（週・曜日・何番目の 3 桁）→ 基準日にいちばん近い日付（前の月・その月・次の月から。基準日を省くと今日）",
    ),
];

/// 書き方の説明（作り方の窓の「書き方」）。
pub const HELP: &[(&str, &str)] = &[
    ("[列名]", "その行のその列の値"),
    ("+ - * / %", "四則。+ は数値どうしなら足し算、片方が文字なら連結"),
    ("= <> < <= > >=", "比較(真なら1・偽なら0)"),
    ("and / or / not", "論理"),
    ("if(条件, 真, 偽)", "条件で切り替える"),
    ("round(x,n) abs(x) num(x)", "数の整え"),
    ("concat(a,b) left(x,n) right(x,n) len(x)", "文字の整え"),
    ("trim(x) upper(x) lower(x) coalesce(a,b)", "その他"),
    ("mid(x,何文字目,文字数) find(x,字) split(x,区切り,何番目)", "切り出す（位置は1から）"),
    ("replace(x,字,置く字) regreplace(x,正規表現,置く字) hankaku(x) padleft(x,桁,字)", "変換する"),
    ("extract(x,正規表現[,組]) match(x,正規表現) contains(x,字)", "抜き出す・合うか"),
    ("conv('変換表', 値…)", "変換表（マスタ）で読み替える"),
    ("count(x,字) regcount(x,正規表現) lenb(x) rept(x,回数)", "数える・くり返す"),
    ("min(…) max(…) sum(…) avg(…) int(x) ceil(x) roundup(x,桁) rounddown(x,桁) sqrt(x)", "数の計算"),
    ("ifs(条件,答え,…) switch(x,値,答え,…) isnum(x) isblank(x)", "切り替える・確かめる"),
    ("year(x) month(x) day(x) hour(x) minute(x) weekday(x) date(x) datediff(始め,終わり,'m')", "日時（作業時間は datediff で分に）"),
];

// ------------------------------------------------------------------ 正規表現

/// 重すぎる正規表現を断る（① 繰り返しを含むかっこを、さらに繰り返す（(a+)+ の形） ② 「.」の繰り返しが 3 つ以上）。空なら使える。
pub fn regex_risk(src: &str) -> String {
    let cs: Vec<char> = src.chars().collect();
    let quant_at = |i: usize| -> Option<usize> {
        // [*+]|\{[0-9]+(?:,[0-9]*)?\}
        match cs.get(i) {
            Some('*') | Some('+') => Some(i + 1),
            Some('{') => {
                let mut j = i + 1;
                let d0 = j;
                while cs.get(j).is_some_and(|c| c.is_ascii_digit()) {
                    j += 1;
                }
                if j == d0 {
                    return None;
                }
                if cs.get(j) == Some(&',') {
                    j += 1;
                    while cs.get(j).is_some_and(|c| c.is_ascii_digit()) {
                        j += 1;
                    }
                }
                (cs.get(j) == Some(&'}')).then_some(j + 1)
            }
            _ => None,
        }
    };
    let mut st = vec![false];
    let (mut i, mut in_class, mut dots) = (0, false, 0);
    while i < cs.len() {
        let c = cs[i];
        if c == '\\' {
            i += 2;
            continue;
        }
        if in_class {
            in_class = c != ']';
            i += 1;
            continue;
        }
        if c == '[' {
            in_class = true;
            i += 1;
            continue;
        }
        if c == '(' {
            st.push(false);
            i += 1;
            continue;
        }
        if c == ')' {
            let inner = if st.len() > 1 { st.pop().unwrap_or(false) } else { false };
            i += 1;
            let q = quant_at(i);
            if q.is_some() && inner {
                return "繰り返しを含むかっこを、さらに繰り返す正規表現は使えません（とても重くなるため）".into();
            }
            if q.is_some() || inner {
                if let Some(l) = st.last_mut() {
                    *l = true;
                }
            }
            continue;
        }
        if let Some(q) = quant_at(i) {
            if let Some(l) = st.last_mut() {
                *l = true;
            }
            if i > 0 && cs[i - 1] == '.' && (i < 2 || cs[i - 2] != '\\') {
                dots += 1;
            }
            i = q;
            continue;
        }
        i += 1;
    }
    if dots > DOT_REPEAT_MAX {
        format!("「.*」「.+」は {DOT_REPEAT_MAX} つまでです（とても重くなるため）")
    } else {
        String::new()
    }
}

thread_local! {
    static RE_CACHE: RefCell<HashMap<String, Arc<Regex>>> = RefCell::new(HashMap::new());
}

/// 正規表現を作る（使い回す。行ごとに作り直すと 200 行×列で効いてくる）。
/// JS と Rust の正規表現は書き方がほぼ同じ（先読み・後方参照など Rust に無い書き方は「読めません」になる）。
fn re_of(src: &str, _global: bool) -> Result<Arc<Regex>, String> {
    if let Some(r) = RE_CACHE.with(|c| c.borrow().get(src).cloned()) {
        return Ok(r);
    }
    if len16(src) > RE_MAX {
        return Err(format!("正規表現は{RE_MAX}文字までです"));
    }
    let why = regex_risk(src);
    if !why.is_empty() {
        return Err(why);
    }
    let re = Arc::new(Regex::new(src).map_err(|e| e.to_string().lines().last().unwrap_or("").trim().to_string())?);
    RE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 200 {
            c.clear();
        }
        c.insert(src.to_string(), re.clone());
    });
    Ok(re)
}

/// 正規表現が JS と同じく読めるか（読み替えルールの「正規表現に一致」）。
pub fn regex_ok(src: &str) -> bool {
    re_of(src, false).is_ok()
}

/// 正規表現に合うか（読み替えルールの比べ方。重い・読めない書き方は合わない）。
pub fn regex_test(src: &str, text: &str) -> bool {
    re_of(src, false).map(|r| r.is_match(text)).unwrap_or(false)
}

fn re_text(v: &V) -> Result<String, String> {
    let t = text_of(v);
    if len16(&t) > RE_TEXT_MAX {
        return Err(format!("正規表現で調べる字は{RE_TEXT_MAX}文字までです"));
    }
    Ok(t)
}

/// JS の置く字（$1・$&・$$・$<名>）を、合った所から組み立てる。
fn expand_js(r: &str, caps: &regex::Captures) -> String {
    let cs: Vec<char> = r.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let ngroups = caps.len();
    while i < cs.len() {
        if cs[i] == '$' && i + 1 < cs.len() {
            let n = cs[i + 1];
            if n == '$' {
                out.push('$');
                i += 2;
                continue;
            }
            if n == '&' {
                out.push_str(caps.get(0).map(|m| m.as_str()).unwrap_or(""));
                i += 2;
                continue;
            }
            if n.is_ascii_digit() {
                // 2 桁の組があればそれ、無ければ 1 桁
                if i + 2 < cs.len() && cs[i + 2].is_ascii_digit() {
                    let k = (n as usize - 48) * 10 + (cs[i + 2] as usize - 48);
                    if k >= 1 && k < ngroups {
                        out.push_str(caps.get(k).map(|m| m.as_str()).unwrap_or(""));
                        i += 3;
                        continue;
                    }
                }
                let k = n as usize - 48;
                if k >= 1 && k < ngroups {
                    out.push_str(caps.get(k).map(|m| m.as_str()).unwrap_or(""));
                    i += 2;
                    continue;
                }
            }
            if n == '<' {
                if let Some(end) = cs[i + 2..].iter().position(|c| *c == '>') {
                    let name: String = cs[i + 2..i + 2 + end].iter().collect();
                    out.push_str(caps.name(&name).map(|m| m.as_str()).unwrap_or(""));
                    i += end + 3;
                    continue;
                }
            }
        }
        out.push(cs[i]);
        i += 1;
    }
    out
}

// ------------------------------------------------------------------ 日時

/// 1970-01-01 からの日数（days_from_civil。整数だけで計算する）。
fn days_of(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

const DIM: [i64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

struct DateRes {
    ymd: Regex,
    yy: Regex,
    d8: Regex,
    t: Regex,
}

fn date_res() -> &'static DateRes {
    static R: std::sync::OnceLock<DateRes> = std::sync::OnceLock::new();
    R.get_or_init(|| DateRes {
        ymd: Regex::new(r"^([0-9]{4})[-/.年]([0-9]{1,2})[-/.月]([0-9]{1,2})日?(?:[T \x{3000}]+([0-9]{1,2})[:時]([0-9]{1,2})(?:[:分]([0-9]{1,2})(?:\.[0-9]+)?秒?)?)?$").unwrap(),
        yy: Regex::new(r"^([0-9]{2})/([0-9]{1,2})/([0-9]{1,2})(?:[T \x{3000}]+([0-9]{1,2}):([0-9]{1,2})(?::([0-9]{1,2}))?)?$").unwrap(),
        d8: Regex::new(r"^([0-9]{4})([0-9]{2})([0-9]{2})$").unwrap(),
        t: Regex::new(r"^([0-9]{1,2}):([0-9]{2})(?::([0-9]{2}))?$").unwrap(),
    })
}

/// 値 → [年,月,日,時,分,秒] と日付があるか。読めなければ None（時刻だけは 1970-01-01 の時刻）。
fn when(v: &V) -> Option<([i64; 6], bool)> {
    let s = text_of(v);
    let t = js_trim(&s);
    let r = date_res();
    let grab = |c: &regex::Captures, n: usize| -> Vec<i64> {
        (1..=n).map(|i| c.get(i).and_then(|m| m.as_str().parse().ok()).unwrap_or(0)).collect()
    };
    let (g, has) = if let Some(c) = r.ymd.captures(t) {
        (grab(&c, 6), true)
    } else if let Some(c) = r.yy.captures(t) {
        let mut g = grab(&c, 6);
        g[0] += 2000;
        (g, true)
    } else if let Some(c) = r.d8.captures(t) {
        let mut g = grab(&c, 3);
        g.extend([0, 0, 0]);
        (g, true)
    } else {
        let c = r.t.captures(t)?;
        let mut g = vec![1970, 1, 1];
        g.extend(grab(&c, 3));
        (g, false)
    };
    let (y, mo, d, h, mi, sec) = (g[0], g[1], g[2], g[3], g[4], g[5]);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let dim = if mo == 2 && leap {
        29
    } else if (1..=12).contains(&mo) {
        DIM[(mo - 1) as usize]
    } else {
        0
    };
    if !(d >= 1 && d <= dim && h <= 23 && mi <= 59 && sec <= 59) {
        return None;
    }
    Some(([y, mo, d, h, mi, sec], has))
}

fn sec_of(w: &[i64; 6]) -> i64 {
    days_of(w[0], w[1], w[2]) * 86400 + w[3] * 3600 + w[4] * 60 + w[5]
}

/// y 年 m 月の第 wk 週・曜日 wd（日＝1〜土＝7）の日（無ければ None）。月初を第 1 週として日曜日で進み、第 6 週は第 1 週に戻す。
fn kama_day(y: i64, m: i64, wk: i64, wd: i64) -> Option<i64> {
    let first = days_of(y, m, 1);
    let last = if m == 12 { days_of(y + 1, 1, 1) } else { days_of(y, m + 1, 1) } - first;
    let sw = ((first % 7) + 7 + 4) % 7;
    let mut n = 0;
    for d in 1..=last {
        let dw = (sw + d - 1) % 7 + 1;
        if n == 0 || dw == 1 {
            n = if n == 5 { 1 } else { n + 1 };
        }
        if n == wk && dw == wd {
            return Some(d);
        }
    }
    None
}

fn ymd(y: i64, m: i64, d: i64) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

// ------------------------------------------------------------------ 関数

fn pos_of(v: &V) -> f64 {
    num_of(v).map(|n| n.floor().max(1.0)).unwrap_or(1.0)
}

fn nums(a: &[V]) -> Vec<f64> {
    a.iter().filter_map(num_of).collect()
}

fn digits_of(v: &V) -> f64 {
    num_of(v).unwrap_or(0.0).clamp(0.0, 8.0).trunc()
}

/// JS の Math.round（.5 は +∞ の側）。
fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// Excel の ROUNDUP（0 から遠い側）・ROUNDDOWN（0 の側）。x×10^桁 の小さな誤差は 15 桁で丸めてから切る。
fn round_dir(a: &[V], up: bool) -> V {
    let Some(n) = num_of(&a[0]) else { return V::Null };
    let p = 10f64.powf(if a.len() > 1 { digits_of(&a[1]) } else { 0.0 });
    let t: f64 = format!("{:.14e}", n.abs() * p).parse().unwrap_or(0.0);
    let s = if n < 0.0 { -1.0 } else { 1.0 };
    V::Num(s * (if up { t.ceil() } else { t.floor() }) / p)
}

fn bool_v(b: bool) -> V {
    V::Num(if b { 1.0 } else { 0.0 })
}

fn too_long() -> String {
    format!("答えが長すぎます（{STR_MAX}文字まで）")
}

/// 全角の英数記号・空白を半角へ（NFKC の決まりのうち、検査の値に出る物: 全角の英数記号・全角の空白は半角へ、半角カナは全角カナへ）。
pub fn hankaku(s: &str) -> String {
    const KANA: &str =
        "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";
    let kana: Vec<char> = KANA.chars().collect();
    let mut out: Vec<char> = vec![];
    for c in s.chars() {
        let u = c as u32;
        match u {
            0xff01..=0xff5e => out.push(char::from_u32(u - 0xfee0).unwrap_or(c)),
            0x3000 => out.push(' '),
            0xff61..=0xff9d => out.push(kana[(u - 0xff61) as usize]),
            // 濁点・半濁点（ﾞ ﾟ）は前のカナと合わせる（ｶﾞ → ガ）。合わせられなければ結合用の字（NFKC と同じ）
            0xff9e | 0xff9f => {
                let voiced = u == 0xff9e;
                let joined = out.last().and_then(|p| {
                    if voiced && *p == 'ウ' {
                        Some('ヴ')
                    } else if voiced && "カキクケコサシスセソタチツテトハヒフヘホ".contains(*p) {
                        char::from_u32(*p as u32 + 1)
                    } else if !voiced && "ハヒフヘホ".contains(*p) {
                        char::from_u32(*p as u32 + 2)
                    } else {
                        None
                    }
                });
                match joined {
                    Some(j) => {
                        out.pop();
                        out.push(j);
                    }
                    None => out.push(if voiced { '\u{3099}' } else { '\u{309a}' }),
                }
            }
            _ => out.push(c),
        }
    }
    out.into_iter().collect()
}

fn call(name: &str, a: &[V]) -> Result<V, String> {
    let t0 = || text_of(&a[0]);
    let n0 = || num_of(&a[0]);
    let v = match name {
        "num" => n0().map(V::Num).unwrap_or(V::Null),
        "text" => V::Str(t0()),
        "abs" => n0().map(|n| V::Num(n.abs())).unwrap_or(V::Null),
        "round" => match n0() {
            None => V::Null,
            Some(n) => {
                let d = num_of(&a[1]).unwrap_or(0.0).clamp(0.0, 8.0);
                let p = 10f64.powf(d);
                V::Num(js_round(n * p) / p)
            }
        },
        "len" => V::Num(len16(&t0()) as f64),
        "left" => V::Str(slice16(&u16s(&t0()), 0.0, Some(num_of(&a[1]).unwrap_or(0.0).max(0.0)))),
        "right" => {
            let n = num_of(&a[1]).unwrap_or(0.0).max(0.0);
            if n == 0.0 {
                V::s("")
            } else {
                V::Str(slice16(&u16s(&t0()), -n, None))
            }
        }
        "trim" => V::Str(js_trim(&t0()).to_string()),
        "upper" => V::Str(t0().to_uppercase()),
        "lower" => V::Str(t0().to_lowercase()),
        "concat" => V::Str(a.iter().map(text_of).collect()),
        "conv" => crate::conversions::conv(a),
        "coalesce" => a.iter().find(|v| !matches!(v, V::Null) && **v != V::s("")).cloned().unwrap_or(V::s("")),
        "mid" => {
            let t = u16s(&t0());
            let st = pos_of(&a[1]) - 1.0;
            let n = if a.len() > 2 { num_of(&a[2]).unwrap_or(0.0).max(0.0) } else { t.len() as f64 };
            V::Str(slice16(&t, st, Some(st + n)))
        }
        "find" => {
            let (t, s) = (u16s(&t0()), u16s(&text_of(&a[1])));
            V::Num(find16(&t, &s, 0).map(|i| i as f64 + 1.0).unwrap_or(0.0))
        }
        "replace" => {
            let (t, sub, r) = (t0(), text_of(&a[1]), text_of(&a[2]));
            let (tl, sl, rl) = (len16(&t) as i64, len16(&sub) as i64, len16(&r) as i64);
            let parts = split16(&t, &sub);
            let hits = if sub.is_empty() { tl + 1 } else { parts.len() as i64 - 1 };
            if tl + hits * (rl - sl) > STR_MAX as i64 {
                return Err(too_long());
            }
            V::Str(parts.join(&r))
        }
        "extract" => {
            let t = re_text(&a[0])?;
            let re = re_of(&text_of(&a[1]), false)?;
            match re.captures(&t) {
                None => V::s(""),
                Some(c) => {
                    let g = if a.len() > 2 { num_of(&a[2]).unwrap_or(0.0).max(0.0) } else { 0.0 };
                    // JS の m[g]（小数の組は無い = 空）
                    if g.fract() != 0.0 {
                        V::s("")
                    } else {
                        V::Str(c.get(g as usize).map(|m| m.as_str().to_string()).unwrap_or_default())
                    }
                }
            }
        }
        "match" => {
            let re = re_of(&text_of(&a[1]), false)?;
            bool_v(re.is_match(&re_text(&a[0])?))
        }
        "regreplace" => {
            let t = re_text(&a[0])?;
            let r = text_of(&a[2]);
            if len16(&r) * (len16(&t) + 1) + len16(&t) > STR_MAX {
                return Err(too_long());
            }
            let re = re_of(&text_of(&a[1]), true)?;
            V::Str(re.replace_all(&t, |c: &regex::Captures| expand_js(&r, c)).into_owned())
        }
        "split" => {
            let sep = text_of(&a[1]);
            let t = t0();
            let parts: Vec<String> = if sep.is_empty() { vec![t] } else { split16(&t, &sep) };
            let i = pos_of(&a[2]) as usize - 1;
            V::Str(parts.get(i).cloned().unwrap_or_default())
        }
        "contains" => bool_v(find16(&u16s(&t0()), &u16s(&text_of(&a[1])), 0).is_some()),
        "cmp" => V::Num(cmp(&a[0], &a[1]) as f64),
        "startswith" => bool_v(u16s(&t0()).starts_with(&u16s(&text_of(&a[1])))),
        "endswith" => bool_v(u16s(&t0()).ends_with(&u16s(&text_of(&a[1])))),
        "hankaku" => V::Str(hankaku(&t0())),
        // 変換表（マスタ）は DefectTrace には無い（LotScope だけ）。表が無いときは空（その行だけ空にする決まりと同じ）
        "padleft" => {
            let t = u16s(&t0());
            let n = num_of(&a[1]).unwrap_or(0.0).clamp(0.0, 64.0).trunc() as usize;
            let fill = if a.len() > 2 {
                let f = text_of(&a[2]);
                if f.is_empty() {
                    "0".to_string()
                } else {
                    f
                }
            } else {
                "0".to_string()
            };
            if n <= t.len() {
                V::Str(from16(&t))
            } else {
                let f = u16s(&fill);
                let pad: Vec<u16> = f.iter().cycle().take(n - t.len()).copied().collect();
                V::Str(from16(&[pad, t].concat()))
            }
        }
        "count" => {
            let w = text_of(&a[1]);
            if w.is_empty() {
                V::Num(0.0)
            } else {
                V::Num((split16(&t0(), &w).len() - 1) as f64)
            }
        }
        "regcount" => {
            let t = re_text(&a[0])?;
            V::Num(re_of(&text_of(&a[1]), true)?.find_iter(&t).count() as f64)
        }
        "lenb" => V::Num(t0().encode_utf16().map(|c| if c <= 0x7f || (0xff61..=0xff9f).contains(&c) { 1.0 } else { 2.0 }).sum()),
        "rept" => {
            let t = t0();
            let tl = len16(&t);
            let mut n = num_of(&a[1]).unwrap_or(0.0).clamp(0.0, 1000.0).trunc() as usize;
            if tl > 0 && tl * n > REPT_MAX {
                n = REPT_MAX / tl;
            }
            V::Str(t.repeat(n))
        }
        "min" => nums(a).into_iter().reduce(f64::min).map(V::Num).unwrap_or(V::Null),
        "max" => nums(a).into_iter().reduce(f64::max).map(V::Num).unwrap_or(V::Null),
        "sum" => {
            let x = nums(a);
            if x.is_empty() {
                V::Null
            } else {
                V::Num(x.iter().fold(0.0, |s, v| s + v))
            }
        }
        "avg" => {
            let x = nums(a);
            if x.is_empty() {
                V::Null
            } else {
                V::Num(x.iter().fold(0.0, |s, v| s + v) / x.len() as f64)
            }
        }
        "int" => n0().map(|n| V::Num(n.floor())).unwrap_or(V::Null),
        "ceil" => n0().map(|n| V::Num(n.ceil())).unwrap_or(V::Null),
        "roundup" => round_dir(a, true),
        "rounddown" => round_dir(a, false),
        "sqrt" => match n0() {
            Some(n) if n >= 0.0 => V::Num(n.sqrt()),
            _ => V::Null,
        },
        "isnum" => bool_v(strict_num(&a[0]).is_some()),
        "isblank" => bool_v(js_trim(&t0()).is_empty()),
        "ifs" => {
            let mut i = 0;
            while i + 1 < a.len() {
                if truthy(&a[i]) {
                    return Ok(a[i + 1].clone());
                }
                i += 2;
            }
            if a.len() % 2 == 1 {
                a[a.len() - 1].clone()
            } else {
                V::s("")
            }
        }
        "switch" => {
            let mut i = 1;
            while i + 1 < a.len() {
                if eq_of(&a[0], &a[i]) {
                    return Ok(a[i + 1].clone());
                }
                i += 2;
            }
            if a.len().is_multiple_of(2) {
                a[a.len() - 1].clone()
            } else {
                V::s("")
            }
        }
        "year" | "month" | "day" | "hour" | "minute" => {
            let (i, need_date) = match name {
                "year" => (0, true),
                "month" => (1, true),
                "day" => (2, true),
                "hour" => (3, false),
                _ => (4, false),
            };
            match when(&a[0]) {
                Some((w, has)) if has || !need_date => V::Num(w[i] as f64),
                _ => V::Null,
            }
        }
        "weekday" => match when(&a[0]) {
            Some((w, true)) => V::Num((((days_of(w[0], w[1], w[2]) % 7) + 7 + 4) % 7 + 1) as f64),
            _ => V::Null,
        },
        "date" => match when(&a[0]) {
            Some((w, true)) => V::Str(ymd(w[0], w[1], w[2])),
            _ => V::Null,
        },
        "datediff" => {
            let unit = if a.len() > 2 { js_trim(&text_of(&a[2])).to_lowercase() } else { "d".into() };
            let u = match unit.as_str() {
                "d" | "日" => 86400.0,
                "h" | "時" | "時間" => 3600.0,
                "m" | "分" => 60.0,
                "s" | "秒" => 1.0,
                _ => 0.0,
            };
            match (when(&a[0]), when(&a[1])) {
                (Some((x, _)), Some((y, _))) if u > 0.0 => V::Num((sec_of(&y) - sec_of(&x)) as f64 / u),
                _ => V::Null,
            }
        }
        "kamadate" => {
            let k = js_trim(&t0()).to_string();
            let kb = k.as_bytes();
            if kb.len() != 3 || !kb.iter().all(u8::is_ascii_digit) {
                return Ok(V::Null);
            }
            let (wk, wd) = ((kb[0] - b'0') as i64, (kb[1] - b'0') as i64);
            if !(1..=5).contains(&wk) || !(1..=7).contains(&wd) {
                return Ok(V::Null);
            }
            let (y, m, d0) = if a.len() > 1 {
                match when(&a[1]) {
                    Some((w, true)) => (w[0], w[1], w[2]),
                    _ => return Ok(V::Null),
                }
            } else {
                use chrono::Datelike;
                let t = chrono::Local::now();
                (t.year() as i64, t.month() as i64, t.day() as i64)
            };
            let base = days_of(y, m, d0);
            let mut best: Option<(i64, i64, i64, i64)> = None;
            for dm in [-1, 0, 1] {
                let (yy, mm) = match m + dm {
                    0 => (y - 1, 12),
                    13 => (y + 1, 1),
                    x => (y, x),
                };
                if let Some(d) = kama_day(yy, mm, wk, wd) {
                    let gap = (days_of(yy, mm, d) - base).abs();
                    if best.is_none_or(|b| gap < b.0) {
                        best = Some((gap, yy, mm, d));
                    }
                }
            }
            best.map(|b| V::Str(ymd(b.1, b.2, b.3))).unwrap_or(V::Null)
        }
        _ => return Err(format!("知らない関数です: {name}")),
    };
    Ok(v)
}

fn find16(t: &[u16], s: &[u16], from: usize) -> Option<usize> {
    if s.is_empty() {
        return Some(from.min(t.len()));
    }
    if s.len() > t.len() {
        return None;
    }
    (from..=t.len() - s.len()).find(|&i| &t[i..i + s.len()] == s)
}

/// JS の split（区切りが空なら 1 単位ずつ）。
fn split16(t: &str, sep: &str) -> Vec<String> {
    let (t, s) = (u16s(t), u16s(sep));
    if s.is_empty() {
        return t.iter().map(|c| from16(&[*c])).collect();
    }
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = find16(&t, &s, at) {
        out.push(from16(&t[at..i]));
        at = i + s.len();
    }
    out.push(from16(&t[at..]));
    out
}

// ------------------------------------------------------------------ 評価

fn eval(n: &Node, row: &dyn Fn(&str) -> V) -> Result<V, String> {
    Ok(match n {
        Node::Num(v) => V::Num(*v),
        Node::Str(s) => V::Str(s.clone()),
        Node::Col(c) => row(c),
        Node::Neg(a) => num_of(&eval(a, row)?).map(|x| V::Num(-x)).unwrap_or(V::Null),
        Node::Not(a) => bool_v(!truthy(&eval(a, row)?)),
        Node::And(a, b) => bool_v(truthy(&eval(a, row)?) && truthy(&eval(b, row)?)),
        Node::Or(a, b) => bool_v(truthy(&eval(a, row)?) || truthy(&eval(b, row)?)),
        Node::Cmp(op, a, b) => {
            let (a, b) = (eval(a, row)?, eval(b, row)?);
            // どちらも「本当に数」のときだけ数で比べる（緩く読むと '010' = 10 が真になり、先頭ゼロのコードの照合が壊れる）
            let o = match (strict_num(&a), strict_num(&b)) {
                (Some(x), Some(y)) => x.partial_cmp(&y),
                _ => Some(cmp16(&text_of(&a), &text_of(&b))),
            };
            use std::cmp::Ordering::*;
            bool_v(match *op {
                "=" => o == Some(Equal),
                "<>" => o != Some(Equal),
                "<" => o == Some(Less),
                "<=" => matches!(o, Some(Less | Equal)),
                ">" => o == Some(Greater),
                _ => matches!(o, Some(Greater | Equal)),
            })
        }
        Node::Bin(op, a, b) => {
            let (a, b) = (eval(a, row)?, eval(b, row)?);
            let (x, y) = (num_of(&a), num_of(&b));
            if *op == "+" {
                // 片方でも数でなければ連結（「品番+枝番」の使い方がいちばん多い）
                if let (Some(x), Some(y)) = (x, y) {
                    return Ok(V::Num(x + y));
                }
                let (ta, tb) = (text_of(&a), text_of(&b));
                if len16(&ta) + len16(&tb) > STR_MAX {
                    return Err(too_long());
                }
                return Ok(V::Str(ta + &tb));
            }
            let (Some(x), Some(y)) = (x, y) else { return Ok(V::Null) };
            match *op {
                "-" => V::Num(x - y),
                "*" => V::Num(x * y),
                // 0 除算は空にする（エラーにしない）
                "/" if y == 0.0 => V::Null,
                "/" => V::Num(x / y),
                _ if y == 0.0 => V::Null,
                _ => V::Num(x % y),
            }
        }
        Node::Call(name, args) => {
            if name == "if" {
                return if truthy(&eval(&args[0], row)?) {
                    eval(&args[1], row)
                } else if args.len() > 2 {
                    eval(&args[2], row)
                } else {
                    Ok(V::s(""))
                };
            }
            let vs = args.iter().map(|a| eval(a, row)).collect::<Result<Vec<_>, _>>()?;
            let v = call(name, &vs)?;
            if let V::Str(s) = &v {
                if len16(s) > STR_MAX {
                    return Err(too_long());
                }
            }
            v
        }
    })
}

fn columns_used(n: &Node, out: &mut Vec<String>) {
    match n {
        Node::Col(c) => {
            if !out.contains(c) {
                out.push(c.clone());
            }
        }
        Node::Neg(a) | Node::Not(a) => columns_used(a, out),
        Node::And(a, b) | Node::Or(a, b) | Node::Cmp(_, a, b) | Node::Bin(_, a, b) => {
            columns_used(a, out);
            columns_used(b, out);
        }
        Node::Call(_, args) => args.iter().for_each(|a| columns_used(a, out)),
        Node::Num(_) | Node::Str(_) => {}
    }
}

/// 読み解いた式（1 度だけ解いて使い回す）。
#[derive(Clone, Debug)]
pub struct Compiled {
    node: Node,
    pub columns: Vec<String>,
}

impl Compiled {
    /// 行に当てる。誤りはその行だけ空（null）にする（列ごと落とさない）。
    pub fn run(&self, row: &dyn Fn(&str) -> V) -> V {
        eval(&self.node, row).unwrap_or(V::Null)
    }
}

pub fn compile(src: &str) -> Result<Compiled, String> {
    let node = parse(src)?;
    let mut columns = vec![];
    columns_used(&node, &mut columns);
    Ok(Compiled { node, columns })
}

/// 書いている最中の確かめ（使える式なら使っている列、だめなら利用者に見せる言葉）。
pub fn check(src: &str) -> Result<Vec<String>, String> {
    if js_trim(src).is_empty() {
        return Err("式を入力してください".into());
    }
    compile(src).map(|c| c.columns)
}

thread_local! {
    static COMPILED: RefCell<HashMap<String, Option<Arc<Compiled>>>> = RefCell::new(HashMap::new());
}

/// 読み解いた式を覚えて返す（読めない式は None）。表示列・読み替えルールの全部がこの 1 箇所を使う。
pub fn compiled(src: &str) -> Option<Arc<Compiled>> {
    if let Some(c) = COMPILED.with(|m| m.borrow().get(src).cloned()) {
        return c;
    }
    let c = compile(src).ok().map(Arc::new);
    COMPILED.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 400 {
            m.clear();
        }
        m.insert(src.to_string(), c.clone());
    });
    c
}

// ------------------------------------------------------------------ 書いている最中の候補

/// 候補の 1 つ（入れる字・名前・引数の形・説明）。
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub ins: String,
    pub label: String,
    pub args: String,
    pub note: String,
}

/// カーソルの前の語（関数の名前か、[ の後の列名）から候補を作る。(置き換える範囲〈字の位置〉, 候補)。
/// 英字を打つと関数（頭が合う物が先）、[ を打つと列名。候補が無い・打ち終えた関数 1 つだけなら None。
pub fn suggest(text: &str, cursor: usize, columns: &[String]) -> Option<(std::ops::Range<usize>, Vec<Suggestion>)> {
    let head = &text[..cursor.min(text.len())];
    let open = head.rfind('[');
    let close = head.rfind(']');
    if open.is_some() && (close.is_none() || open > close) {
        let from = open? + 1;
        let q = head[from..].to_lowercase();
        let items: Vec<Suggestion> = columns
            .iter()
            .filter(|n| n.to_lowercase().contains(&q))
            .take(40)
            .map(|n| Suggestion { ins: format!("{n}]"), label: n.clone(), args: String::new(), note: "列".into() })
            .collect();
        return (!items.is_empty()).then_some((from..cursor, items));
    }
    let start = head.char_indices().rev().take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '_').last().map(|(i, _)| i)?;
    let word = &head[start..];
    if !word.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    // 字の中（'…' の中）は候補を出さない
    if head[..start].ends_with(['\'', '"']) {
        return None;
    }
    let q = word.to_lowercase();
    let all: Vec<&(&str, &str, &str)> = SIGS.iter().filter(|s| s.0.contains(&q)).collect();
    let mut items: Vec<Suggestion> = all
        .iter()
        .filter(|s| s.0.starts_with(&q))
        .chain(all.iter().filter(|s| !s.0.starts_with(&q)))
        .map(|s| Suggestion {
            ins: if ["and", "or", "not"].contains(&s.0) { format!("{} ", s.0) } else { format!("{}(", s.0) },
            label: s.0.to_string(),
            args: s.1.to_string(),
            note: s.2.to_string(),
        })
        .collect();
    items.truncate(12);
    if items.is_empty() || (items.len() == 1 && items[0].label == q) {
        return None;
    }
    Some((start..cursor, items))
}

/// 候補を入れた後の字とカーソル（列名は、すでに ] があれば二重にしない）。
pub fn apply_suggestion(text: &str, range: std::ops::Range<usize>, s: &Suggestion) -> (String, usize) {
    let rest = &text[range.end..];
    let ins = if s.ins.ends_with(']') && rest.starts_with(']') { &s.ins[..s.ins.len() - 1] } else { s.ins.as_str() };
    let out = format!("{}{}{}", &text[..range.start], ins, rest);
    let at = range.start + ins.len() + if ins.len() != s.ins.len() { 1 } else { 0 };
    (out, at)
}

// ------------------------------------------------------------------ 計算列の引き方（表示列の設定の式と表示名から）

/// 式で「この列」の値を指す名前（読み替えルールの条件・作り方の窓でも使う）。
pub const SELF_KEY: &str = "この列";

/// 計算列の引き方（版 4.14 の lotlist-columns.js の baseRow と同じ）。画面の表（ui の columns::Table）と、
/// 品質データの SQL の関数（並べ替え・絞り込みを計算列でする。quality::sql）が、この 1 か所を通る（同じ行は同じ答え）。
/// - [名前] は 元の列 → 表示名 → 式を持つ列（その式を元の値で 1 段だけ計算。輪にならないように）の順に引く
/// - 式を持つ列そのもの（selfc）は元の値のまま: 元の列を作り替える式の [その列] と [この列] は、作り替える前の値
/// - 変換表が自動で読み替えた列（veiled）は、見せる値だけが変わる: ほかの式の [その列] は元の値
#[derive(Clone, Debug, Default)]
pub struct Calc {
    formulas: HashMap<String, String>,
    by_name: HashMap<String, String>,
    veiled: HashSet<String>,
}

/// 行の値を引く口（その列が行に無ければ None。無い列は表示名として引き直す）。
pub type Get<'a> = &'a dyn Fn(&str) -> Option<V>;

impl Calc {
    /// formulas: 列 → 式。names: 列 → 表示名。
    pub fn new<'a>(
        formulas: impl IntoIterator<Item = (&'a String, &'a String)>,
        names: impl IntoIterator<Item = (&'a String, &'a String)>,
    ) -> Calc {
        Calc {
            formulas: formulas.into_iter().map(|(c, f)| (c.clone(), f.clone())).collect(),
            by_name: names.into_iter().map(|(c, n)| (n.clone(), c.clone())).collect(),
            veiled: HashSet::new(),
        }
    }
    /// 変換表が自動で当たる列を足す。
    pub fn dress(mut self, auto: &[crate::conversions::Dress]) -> Calc {
        for d in auto {
            self.formulas.insert(d.column.clone(), d.formula.clone());
            if d.add.is_none() {
                self.veiled.insert(d.column.clone());
            }
        }
        self
    }
    pub fn formula(&self, c: &str) -> &str {
        self.formulas.get(c).map(String::as_str).unwrap_or("")
    }
    /// 式を持つか（空白だけの式は持たない）。
    pub fn has(&self, c: &str) -> bool {
        !js_trim(self.formula(c)).is_empty()
    }
    /// 表示名 → 元の列（表示名でなければそのまま）。
    pub fn resolve<'a>(&'a self, k: &'a str) -> &'a str {
        self.by_name.get(k).map(String::as_str).unwrap_or(k)
    }
    /// 式が見る行。
    pub fn base<'a>(&'a self, get: Get<'a>, selfc: Option<&'a str>) -> impl Fn(&str) -> V + 'a {
        move |k: &str| {
            if let Some(s) = selfc {
                if k == SELF_KEY {
                    return get(s).unwrap_or(V::Null);
                }
            }
            let key = if get(k).is_some() { k } else { self.resolve(k) };
            if Some(key) == selfc {
                return get(key).unwrap_or(V::Null);
            }
            if self.has(key) && !self.veiled.contains(key) {
                if let Some(c) = compiled(self.formula(key)) {
                    return c.run(&|k2: &str| get(k2).unwrap_or(V::Null));
                }
            }
            get(key).unwrap_or(V::Null)
        }
    }
    /// 列 c の元の値（式の列は式の答え。読めない式は空）。
    pub fn raw(&self, c: &str, get: Get) -> V {
        if self.has(c) {
            return match compiled(self.formula(c)) {
                Some(cc) => cc.run(&self.base(get, Some(c))),
                None => V::Null,
            };
        }
        get(c).unwrap_or(V::Null)
    }
    /// 列 c の式が使う元の列（表示名は元の名前へ・式を持つ列はその式の列へ 1 段たどる）。src は元の列。
    /// 読めない式・元に無い列を使う式は None。
    pub fn sources(&self, c: &str, src: &[String]) -> Option<Vec<String>> {
        let used = |f: &str| if js_trim(f).is_empty() { None } else { check(f).ok() };
        let top = used(self.formula(c))?;
        let resolve = |n: &str| if src.iter().any(|s| s == n) { n.to_string() } else { self.resolve(n).to_string() };
        let mut out: Vec<String> = vec![];
        let push = |out: &mut Vec<String>, k: String| {
            if !out.contains(&k) {
                out.push(k)
            }
        };
        for name in top {
            if name == SELF_KEY {
                if src.iter().any(|s| s == c) {
                    push(&mut out, c.to_string());
                }
                continue;
            }
            let k = resolve(&name);
            if src.contains(&k) && (!self.has(&k) || k == c || self.veiled.contains(&k)) {
                push(&mut out, k);
                continue;
            }
            let inner = if k != c && self.formulas.contains_key(&k) { used(self.formula(&k)) } else { None };
            for n2 in inner? {
                let k2 = resolve(&n2);
                if !src.contains(&k2) {
                    return None;
                }
                push(&mut out, k2);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn to_v(v: &Value) -> V {
        match v {
            Value::Null => V::Null,
            Value::Number(n) => V::Num(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => V::Str(s.clone()),
            Value::Bool(b) => V::Num(if *b { 1.0 } else { 0.0 }),
            _ => V::Null,
        }
    }

    /// 版 4.14 の JS の list-formula.js に計算させて固めた答え（formula_cases.json）と、同じ答えになる。
    #[test]
    fn answers_like_the_js_formula() {
        let cases: Value = serde_json::from_str(include_str!("formula_cases.json")).unwrap();
        let mut bad = vec![];
        for c in cases.as_array().unwrap() {
            let src = c["src"].as_str().unwrap();
            let row = c["row"].as_object().cloned().unwrap_or_default();
            let get = |k: &str| row.get(k).map(to_v).unwrap_or(V::Null);
            let got = match check(src) {
                Err(e) => Value::String(format!("ERR:{e}")),
                Ok(_) => match compile(src).unwrap().run(&get) {
                    V::Null => Value::Null,
                    V::Num(n) => Value::String(format!("N:{}", js_num(n))),
                    V::Str(s) => Value::String(format!("S:{s}")),
                },
            };
            if got != c["out"] {
                bad.push(format!("{src}  JS={}  Rust={}", c["out"], got));
            }
        }
        assert!(bad.is_empty(), "JS と違う答え:\n{}", bad.join("\n"));
    }

    #[test]
    fn numbers_print_like_js() {
        for (x, s) in [
            (0.1 + 0.2, "0.30000000000000004"),
            (1e21, "1e+21"),
            (123456789012345680000.0, "123456789012345680000"),
            (1e-7, "1e-7"),
            (0.000001, "0.000001"),
            (-2.5, "-2.5"),
            (100.0, "100"),
            (1.5e-10, "1.5e-10"),
        ] {
            assert_eq!(js_num(x), s);
        }
        assert_eq!(parse_float(" 12abc"), Some(12.0));
        assert_eq!(parse_float(".5"), Some(0.5));
        assert_eq!(parse_float("abc"), None);
        assert_eq!(parse_float("1e3x"), Some(1000.0));
    }

    #[test]
    fn suggests_functions_and_columns() {
        let cols = vec!["品名".to_string(), "板厚".to_string()];
        let (r, items) = suggest("rou", 3, &cols).unwrap();
        assert_eq!((r, items[0].label.as_str()), (0..3, "round"));
        assert!(items.iter().any(|s| s.label == "roundup"));
        let t = "[板";
        let (r, items) = suggest(t, t.len(), &cols).unwrap();
        assert_eq!(items[0].label, "板厚");
        assert_eq!(apply_suggestion(t, r, &items[0]).0, "[板厚]");
        assert!(suggest("'abc", 4, &cols).is_none());
    }

    #[test]
    fn regex_risk_like_the_server() {
        assert!(!regex_risk("(a+)+").is_empty());
        assert!(!regex_risk(".*.*.*").is_empty());
        assert!(regex_risk("[0-9]+").is_empty());
        assert!(regex_risk(r"\.*\.*\.*").is_empty());
    }
}
