//! 数の書式（Excel の「セルの書式設定 → 表示形式」と同じ書式コード）。版 4.14 の lotscope/num-format.js を移した物
//! （画像情報・ロット情報・サマリ・一覧の札の書式と、ロット表の列の書式が使う）。答えは num-format.js と同じ（試験は JS の答えから）。
//!
//! 読めるコード（Excel と同じ決まり）:
//!   - 区分は ; で 4 つまで: 正;負;0;文字。1 つなら全部（負は − を付ける）・2 つなら 0 以上;負・3 つなら 正;負;0。負の区分は − を付けない
//!   - [>=100] などの条件（区分の頭）。条件がある区分は、条件に当たれば使う（Excel と同じく上から）
//!   - [赤] [Red] [青] [Blue] [緑] [Green] [黄] [Yellow] [紫] [Magenta] [水] [Cyan] [黒] [Black] [白] [White]: その区分の字の色
//!   - 0（0 を埋める）・#（要らない 0 は出さない）・?（空白で桁をそろえる）・.（小数点）・,（桁区切り。数の欄の後ろに置くと 1,000 で割る）
//!   - %（100 倍して % を付ける）・E+00 E-00（指数）・"字" と \字（そのままの字）・_x（x の幅の空白）・*x（読み飛ばす）・@（文字の値）
//!   - General・G/標準・標準: 既定の形（要らない 0 を出さない）。日付・時刻のコード（yyyy・mm・dd・h・ss）は使えない（check が知らせる）
//!
//! 読めない字（引用符で囲んでいない英字など）も、そのままの字として出す（check で知らせる）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// 書式を当てた字と色（書式の [赤] などの色。無ければ空）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Formatted {
    pub text: String,
    pub color: String,
}

/// 書式の色の名前 → 色（画面の赤・青などと同じ値）。
pub const COLORS: [(&str, &str); 16] = [
    ("red", "#c62828"),
    ("赤", "#c62828"),
    ("blue", "#1f5fbf"),
    ("青", "#1f5fbf"),
    ("green", "#2e7d32"),
    ("緑", "#2e7d32"),
    ("yellow", "#8a6d00"),
    ("黄", "#8a6d00"),
    ("magenta", "#a3218e"),
    ("紫", "#a3218e"),
    ("cyan", "#00838f"),
    ("水", "#00838f"),
    ("black", "#1f2933"),
    ("黒", "#1f2933"),
    ("white", "#ffffff"),
    ("白", "#ffffff"),
];

fn color_of(name: &str) -> Option<&'static str> {
    let low = name.to_lowercase();
    COLORS.iter().find(|(k, _)| *k == low || *k == name).map(|(_, v)| *v)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Ne,
}

#[derive(Clone, Copy, Debug)]
struct Cond {
    op: Op,
    v: f64,
}

impl Cond {
    fn test(&self, v: f64) -> bool {
        match self.op {
            Op::Gt => v > self.v,
            Op::Ge => v >= self.v,
            Op::Lt => v < self.v,
            Op::Le => v <= self.v,
            Op::Eq => v == self.v,
            Op::Ne => v != self.v,
        }
    }
}

/// 書式の 1 字分の働き。
#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Lit(String),
    /// 数の欄（0・#・?）。frac: 小数の所・exp: 指数の所
    D {
        c: char,
        frac: bool,
        exp: bool,
    },
    Dot,
    Comma,
    Pct,
    Exp {
        plus: bool,
    },
    At,
    Gen,
    Skip,
}

#[derive(Clone, Debug)]
struct Section {
    cond: Option<Cond>,
    color: String,
    toks: Vec<Tok>,
    group: bool,
    scale: i32,
    warn: Vec<String>,
}

/// 読んだ書式（区分の並びと、知らせ）。
#[derive(Debug)]
struct Compiled {
    secs: Vec<Section>,
    warn: Vec<String>,
}

/// 区分に分ける（"…"・\x・[…] の中の ; は区切りでない）。
fn split(code: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![];
    let mut cur: Vec<char> = vec![];
    let mut q = false;
    let mut i = 0;
    while i < code.len() {
        let ch = code[i];
        if q {
            cur.push(ch);
            if ch == '"' {
                q = false;
            }
        } else if ch == '"' {
            q = true;
            cur.push(ch);
        } else if ch == '\\' || ch == '_' || ch == '*' {
            cur.push(ch);
            if let Some(n) = code.get(i + 1) {
                cur.push(*n);
            }
            i += 1;
        } else if ch == '[' && code[i..].iter().position(|c| *c == ']').is_some_and(|j| j > 0) {
            let j = i + code[i..].iter().position(|c| *c == ']').unwrap_or(0);
            cur.extend_from_slice(&code[i..=j]);
            i = j;
        } else if ch == ';' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
        i += 1;
    }
    out.push(cur);
    out.truncate(4);
    out
}

/// "…" と \x をほどく（General の前後の字）。
fn unquote(s: &[char]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            '"' => match s[i + 1..].iter().position(|c| *c == '"') {
                Some(j) => {
                    out.extend(&s[i + 1..i + 1 + j]);
                    i += j + 2;
                    continue;
                }
                None => out.push('"'),
            },
            '\\' if i + 1 < s.len() => {
                out.push(s[i + 1]);
                i += 2;
                continue;
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// 頭の [ … ] を 1 つ読む → (中身, 読んだ字数)。
fn bracket(s: &[char]) -> Option<(String, usize)> {
    let ws = s.iter().take_while(|c| c.is_whitespace()).count();
    if s.get(ws) != Some(&'[') {
        return None;
    }
    let close = s[ws + 1..].iter().position(|c| *c == ']')?;
    Some((s[ws + 1..ws + 1 + close].iter().collect(), ws + close + 2))
}

/// 条件の [ ] の中（>=100 など）。
fn cond_of(b: &str) -> Option<Cond> {
    let ops = [("<=", Op::Le), (">=", Op::Ge), ("<>", Op::Ne), ("<", Op::Lt), (">", Op::Gt), ("=", Op::Eq)];
    let (op, rest) = ops.iter().find_map(|(k, op)| b.strip_prefix(k).map(|r| (*op, r)))?;
    let num = rest.trim_start();
    // -?[\d.]+(?:e[+-]?\d+)?
    let cs: Vec<char> = num.chars().collect();
    let mut i = 0;
    if cs.first() == Some(&'-') {
        i += 1;
    }
    let st = i;
    while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
        i += 1;
    }
    if i == st {
        return None;
    }
    if i < cs.len() && (cs[i] == 'e' || cs[i] == 'E') {
        let mut j = i + 1;
        if j < cs.len() && (cs[j] == '+' || cs[j] == '-') {
            j += 1;
        }
        let ds = j;
        while j < cs.len() && cs[j].is_ascii_digit() {
            j += 1;
        }
        if j == ds {
            return None;
        }
        i = j;
    }
    if i != cs.len() {
        return None;
    }
    Some(Cond { op, v: num.parse().unwrap_or(f64::NAN) })
}

fn find_general(s: &[char]) -> Option<(usize, usize)> {
    let low: Vec<char> = s.iter().flat_map(|c| c.to_lowercase()).collect();
    if low.len() != s.len() {
        return None;
    }
    let pats: [&[char]; 2] = [&['g', 'e', 'n', 'e', 'r', 'a', 'l'], &['g', '/', '標', '準']];
    (0..s.len()).find_map(|i| pats.iter().find(|p| low[i..].starts_with(p)).map(|p| (i, p.len())))
}

/// 1 つの区分を読む。
fn section(src: &[char]) -> Section {
    let mut s: &[char] = src;
    let mut cond = None;
    let mut color = String::new();
    let mut warn = vec![];
    while let Some((b, n)) = bracket(s) {
        let b = b.trim().to_string();
        if let Some(c) = cond_of(&b) {
            cond = Some(c);
        } else if let Some(c) = color_of(&b) {
            color = c.to_string();
        } else if b.get(..5).is_some_and(|h| h.eq_ignore_ascii_case("color"))
            && b.get(5..).is_some_and(|d| !d.is_empty() && d.bytes().all(|x| x.is_ascii_digit()))
        {
            color.clear();
        } else {
            warn.push(format!("[{b}] は使えません"));
        }
        s = &s[n..];
    }
    let mut toks: Vec<Tok> = vec![];
    fn lit(toks: &mut Vec<Tok>, x: &str) {
        if let Some(Tok::Lit(v)) = toks.last_mut() {
            v.push_str(x);
        } else {
            toks.push(Tok::Lit(x.to_string()));
        }
    }
    let trimmed: String = s.iter().collect::<String>().trim().to_string();
    let general = ["general", "g/標準", "標準"].contains(&trimmed.to_lowercase().as_str());
    let found = find_general(s);
    if general || found.is_some() {
        let (at, len) = found.unwrap_or((0, s.len()));
        if at > 0 {
            lit(&mut toks, &unquote(&s[..at]));
        }
        toks.push(Tok::Gen);
        if at + len < s.len() {
            lit(&mut toks, &unquote(&s[at + len..]));
        }
        return Section { cond, color, toks, group: false, scale: 0, warn };
    }
    let (mut after_dot, mut saw_exp) = (false, false);
    let mut i = 0;
    while i < s.len() {
        let ch = s[i];
        match ch {
            '"' => match s[i + 1..].iter().position(|c| *c == '"') {
                Some(j) => {
                    lit(&mut toks, &s[i + 1..i + 1 + j].iter().collect::<String>());
                    i += j + 1;
                }
                None => {
                    lit(&mut toks, &s[i + 1..].iter().collect::<String>());
                    i = s.len();
                }
            },
            '\\' => {
                lit(&mut toks, &s.get(i + 1).map(|c| c.to_string()).unwrap_or_default());
                i += 1;
            }
            '_' => {
                lit(&mut toks, " ");
                i += 1;
            }
            '*' => i += 1,
            '0' | '#' | '?' => toks.push(Tok::D { c: ch, frac: after_dot, exp: saw_exp }),
            '.' if !after_dot && !saw_exp => {
                after_dot = true;
                toks.push(Tok::Dot);
            }
            ',' => toks.push(Tok::Comma),
            '%' => toks.push(Tok::Pct),
            'E' | 'e' if matches!(s.get(i + 1), Some('+') | Some('-')) && !saw_exp => {
                saw_exp = true;
                toks.push(Tok::Exp { plus: s[i + 1] == '+' });
                i += 1;
            }
            '@' => toks.push(Tok::At),
            _ => {
                if ch.is_ascii_alphabetic() {
                    warn.push(if "ymdhsYMDHS".contains(ch) {
                        "日付・時刻の書式は使えません（数に使う書式です）".to_string()
                    } else {
                        format!("「{ch}」は \"\" で囲んでください")
                    });
                }
                lit(&mut toks, &ch.to_string());
            }
        }
        i += 1;
    }
    // , の意味: 数の欄の間なら桁区切り、数の欄の後ろ（小数点・指数より前に数の欄が無い所）なら 1,000 で割る
    let (mut group, mut scale) = (false, 0);
    let n = toks.len();
    for k in 0..n {
        if toks[k] != Tok::Comma {
            continue;
        }
        let before = toks[..k].iter().any(|x| matches!(x, Tok::D { frac: false, exp: false, .. }));
        let after = toks[k + 1..].iter().find(|x| matches!(x, Tok::D { .. } | Tok::Dot | Tok::Exp { .. }));
        if before && matches!(after, Some(Tok::D { frac: false, exp: false, .. })) {
            group = true;
        } else if before {
            scale += 1;
        } else {
            // 数の欄より前の , はそのままの字（版 4.14 と同じく、区分の末尾に足す）
            lit(&mut toks, ",");
        }
        toks[k] = Tok::Skip;
    }
    toks.retain(|t| *t != Tok::Skip);
    Section { cond, color, toks, group, scale, warn }
}

thread_local! {
    static CACHE: RefCell<HashMap<String, Rc<Compiled>>> = RefCell::new(HashMap::new());
}

/// 書式を読む（読んだ物は覚えておく。表の数千のマスでも読み直さない）。
fn compile(code: &str) -> Rc<Compiled> {
    if let Some(c) = CACHE.with(|m| m.borrow().get(code).cloned()) {
        return c;
    }
    let chars: Vec<char> = code.chars().collect();
    let secs: Vec<Section> = split(&chars).iter().map(|s| section(s)).collect();
    let mut warn: Vec<String> = vec![];
    for w in secs.iter().flat_map(|s| s.warn.iter()) {
        if !warn.contains(w) {
            warn.push(w.clone());
        }
    }
    let c = Rc::new(Compiled { secs, warn });
    CACHE.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 300 {
            m.clear();
        }
        m.insert(code.to_string(), c.clone());
    });
    c
}

/// 値に使う区分と、− を付けるか。
fn choose(secs: &[Section], v: f64) -> (Option<&Section>, bool) {
    let nums = &secs[..secs.len().min(3)];
    if nums.iter().any(|x| x.cond.is_some()) {
        // 条件付き: 1 つ目・2 つ目の条件を順に見て、どちらにも当たらなければ残りの区分（Excel と同じ）
        // 負の数を受け持つ条件（[<0]・[<=-1] など）の区分では − を付けない（区分の字で負を表す）
        let neg = |x: &Section| x.cond.is_some_and(|c| matches!(c.op, Op::Lt | Op::Le) && c.v <= 0.0);
        for x in nums.iter().take(2) {
            if x.cond.is_some_and(|c| c.test(v)) {
                return (Some(x), v < 0.0 && !neg(x));
            }
        }
        let rest = nums.iter().enumerate().find(|(i, x)| *i >= 1 && x.cond.is_none()).map(|(_, x)| x).or(nums.last());
        return (rest, v < 0.0);
    }
    match nums.len() {
        1 => (Some(&nums[0]), v < 0.0),
        _ if v < 0.0 => (Some(&nums[1]), false),
        n if v == 0.0 && n >= 3 => (Some(&nums[2]), false),
        _ => (Some(&nums[0]), false),
    }
}

/// JS の Number → 字（String(x)。1e-7 未満・1e21 以上は指数の形）。
fn js_str(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if x == 0.0 {
        return "0".into();
    }
    let a = x.abs();
    if (1e-6..1e21).contains(&a) {
        return format!("{x}");
    }
    exp_js(&format!("{x:e}"))
}

/// Rust の指数の字（1.5e-8・1e21）を JS の形（1.5e-8・1e+21）にする。
fn exp_js(s: &str) -> String {
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => s.to_string(),
    }
}

/// x.toFixed(n)（JS と同じ: 小数 n 桁）。
fn to_fixed(x: f64, n: usize) -> String {
    format!("{x:.n$}")
}

/// 丸め（0.1 + 0.2 の誤差を出さない）→ 小数 n 桁の字。10 進の字のまま桁をずらして丸める（JS の fixed と同じ）。
fn fixed(x: f64, n: usize) -> String {
    let shifted: f64 = format!("{}e{n}", js_str(x)).parse().unwrap_or(f64::NAN);
    let r: f64 = format!("{}e-{n}", js_str((shifted + 0.5).floor())).parse().unwrap_or(f64::NAN);
    to_fixed(if r.is_finite() { r } else { x }, n)
}

fn group_digits(s: &str) -> String {
    // 数字だけの字に 3 桁ごとの , を入れる（JS の \B(?=(\d{3})+(?!\d)) と同じ）
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, c) in cs.iter().enumerate() {
        if i > 0 && (cs.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*c);
    }
    out
}

/// 既定の形（General）。
fn general(x: f64) -> String {
    if !x.is_finite() {
        return js_str(x);
    }
    let a = x.abs();
    if a != 0.0 && (a >= 1e11 || a < 1e-9) {
        // x.toExponential(5) から、e の前の要らない 0 を除く（JS と同じ置き換え）
        let s = exp_js(&format!("{x:.5e}"));
        let (m, e) = s.split_once('e').unwrap_or((&s, ""));
        let t = m.trim_end_matches('0');
        return if t.len() < m.len() { format!("{}E{e}", t.strip_suffix('.').unwrap_or(t)) } else { s };
    }
    let p: f64 = format!("{x:.9e}").parse().unwrap_or(x);
    js_str(p)
}

/// 数を 1 つの区分で書く（v は符号を除いた値）。
fn number(sec: &Section, v: f64) -> String {
    let toks = &sec.toks;
    if toks.contains(&Tok::Gen) {
        return toks
            .iter()
            .map(|t| match t {
                Tok::Gen => general(v),
                Tok::Lit(s) => s.clone(),
                _ => String::new(),
            })
            .collect();
    }
    let pct = toks.iter().filter(|t| **t == Tok::Pct).count() as i32;
    let mut x = v * 100f64.powi(pct) / 1000f64.powi(sec.scale);
    let idx = |f: &dyn Fn(bool, bool) -> bool| -> Vec<usize> {
        (0..toks.len()).filter(|&i| matches!(toks[i], Tok::D { frac, exp, .. } if f(frac, exp))).collect()
    };
    let int_t = idx(&|f, e| !f && !e);
    let frac_t = idx(&|f, e| f && !e);
    let exp_t = idx(&|_, e| e);
    let ch = |i: usize| match toks[i] {
        Tok::D { c, .. } => c,
        _ => ' ',
    };
    let has_exp = toks.iter().any(|t| matches!(t, Tok::Exp { .. }));
    let mut e: i32 = 0;
    if has_exp && x != 0.0 {
        let zeros = int_t.iter().filter(|&&i| ch(i) == '0').count();
        let lead = (if zeros > 0 { zeros } else { int_t.len() }).max(1) as i32;
        let l = x.log10().floor() as i32;
        e = l - (lead - 1);
        if int_t.len() > 1 && int_t.iter().any(|&i| ch(i) == '#') {
            // ##0.0E+0: 3 桁ずつ
            let n = int_t.len() as i32;
            e = (l as f64 / n as f64).floor() as i32 * n;
        }
        x /= 10f64.powi(e);
        if fixed(x, frac_t.len()).parse::<f64>().unwrap_or(0.0) >= 10f64.powi(int_t.len().max(1) as i32) {
            x /= 10.0;
            e += 1;
        }
    }
    let fx = fixed(x, frac_t.len());
    let (ip, fp) = fx.split_once('.').unwrap_or((&fx, ""));
    // 整数の所: 右から埋める。0 は 0 を埋め・? は空白・# は何も。数の欄より多い桁は左端の欄にまとめて出す
    let any0 = int_t.iter().any(|&i| ch(i) == '0');
    let mut int_digits = if ip == "0" && !any0 { String::new() } else { ip.to_string() };
    if any0 {
        let first0 = int_t.iter().position(|&i| ch(i) == '0').unwrap_or(0);
        let min_len = int_t.len() - first0;
        let len = int_digits.chars().count();
        if len < min_len {
            int_digits = "0".repeat(min_len - len) + &int_digits;
        }
    }
    let mut out: HashMap<usize, String> = HashMap::new();
    if sec.group {
        // 桁区切りの形（#,##0）は全部の桁を頭の欄に
        for (k, &t) in int_t.iter().enumerate() {
            out.insert(t, if k == 0 { group_digits(&int_digits) } else { String::new() });
        }
    } else {
        let mut rest: Vec<char> = int_digits.chars().collect();
        for k in (0..int_t.len()).rev() {
            let t = int_t[k];
            let blank = if ch(t) == '?' { " ".to_string() } else { String::new() };
            if k == 0 {
                out.insert(t, if rest.is_empty() { blank } else { rest.iter().collect() });
            } else if let Some(c) = rest.pop() {
                out.insert(t, c.to_string());
            } else {
                out.insert(t, blank);
            }
        }
    }
    // 小数の所: 左から。# は後ろの 0 を出さない・? は後ろの 0 を空白
    let mut fd: Vec<String> = fp.chars().map(|c| c.to_string()).collect();
    for k in (0..frac_t.len()).rev() {
        if fd.get(k).map(String::as_str) != Some("0") || ch(frac_t[k]) == '0' {
            break;
        }
        fd[k] = if ch(frac_t[k]) == '?' { " ".into() } else { String::new() };
    }
    for (k, &t) in frac_t.iter().enumerate() {
        out.insert(t, fd.get(k).cloned().unwrap_or_default());
    }
    let ez = exp_t.iter().filter(|&&i| ch(i) == '0').count();
    let ed = e.unsigned_abs().to_string();
    let ed = if ed.len() < ez { "0".repeat(ez - ed.len()) + &ed } else { ed };
    for (k, &t) in exp_t.iter().enumerate() {
        out.insert(t, if k == 0 { ed.clone() } else { String::new() });
    }
    let show_dot = !frac_t.is_empty() || toks.contains(&Tok::Dot);
    toks.iter()
        .enumerate()
        .map(|(i, t)| match t {
            Tok::Lit(s) => s.clone(),
            Tok::Pct => "%".into(),
            Tok::Dot if show_dot => ".".into(),
            Tok::Exp { plus } => format!(
                "E{}",
                if e < 0 {
                    "-"
                } else if *plus {
                    "+"
                } else {
                    ""
                }
            ),
            Tok::D { .. } => out.remove(&i).unwrap_or_default(),
            _ => String::new(),
        })
        .collect()
}

/// 書式コード code で数 v を書く（v が None なら空）。
pub fn format(v: Option<f64>, code: &str) -> Formatted {
    let Some(v) = v else { return Formatted::default() };
    if !v.is_finite() {
        return format_text(&js_str(v), code);
    }
    let c = compile(code);
    let (s, minus) = choose(&c.secs, v);
    let Some(s) = s.filter(|s| !s.toks.is_empty() || !s.color.is_empty()) else { return Formatted::default() };
    let body = number(s, v.abs());
    // 丸めて 0 になった負の数は − を付けない（Excel と同じ）
    let zeroish = minus && !body.chars().any(|c| ('1'..='9').contains(&c));
    Formatted { text: format!("{}{body}", if minus && !zeroish { "-" } else { "" }), color: s.color.clone() }
}

/// 数でない値（文字）を書く: 4 つ目の区分（@）か、そのままの字。空なら空。
pub fn format_text(v: &str, code: &str) -> Formatted {
    if v.is_empty() {
        return Formatted::default();
    }
    let c = compile(code);
    let t = c.secs.get(3).or_else(|| (c.secs.len() == 1 && c.secs[0].toks.contains(&Tok::At)).then(|| &c.secs[0]));
    match t {
        Some(t) => Formatted {
            text: t
                .toks
                .iter()
                .map(|x| match x {
                    Tok::At => v.to_string(),
                    Tok::Lit(s) => s.clone(),
                    _ => String::new(),
                })
                .collect(),
            color: t.color.clone(),
        },
        None => Formatted { text: v.to_string(), color: String::new() },
    }
}

/// 書式を当てた字だけ。
pub fn text(v: f64, code: &str) -> String {
    format(Some(v), code).text
}

/// 書式コードの誤り（利用者に見せる言葉。空なら使える）。
pub fn check(code: &str) -> Vec<String> {
    compile(code).warn.clone()
}

/// そのままの字（単位など）を含むか（数字の自動の単位「本・件」を出さない決め手）。
pub fn has_literal(code: &str) -> bool {
    compile(code).secs.first().is_some_and(|s| {
        s.toks
            .iter()
            .any(|t| matches!(t, Tok::Lit(v) if !v.trim().is_empty() && !v.chars().all(|c| c.is_whitespace() || "-+()".contains(c))))
    })
}

/// 画面の選び（分類・桁・桁区切り・負の数・前後の字）。
#[derive(Clone, Debug, Default)]
pub struct Ui {
    /// ""（標準）・num・cur・pct・sci・custom
    pub cat: String,
    pub dec: i32,
    /// 桁区切り（None は付ける）
    pub sep: Option<bool>,
    /// minus・tri・paren・red・redtri
    pub neg: String,
    /// 前の字（通貨は None で ¥）
    pub pre: Option<String>,
    pub suf: String,
    /// ユーザー定義のコード
    pub code: String,
}

/// 分類の選び。
pub const CATS: [(&str, &str); 6] =
    [("", "標準"), ("num", "数値"), ("cur", "通貨"), ("pct", "パーセンテージ"), ("sci", "指数"), ("custom", "ユーザー定義")];
/// 負の数の形の選び。
pub const NEGS: [(&str, &str); 5] =
    [("minus", "-1,234"), ("tri", "▲1,234"), ("paren", "(1,234)"), ("red", "-1,234（赤）"), ("redtri", "▲1,234（赤）")];

/// 画面の選び → 書式コード（標準は ""）。
pub fn build(u: &Ui) -> String {
    let q = |s: &str| if s.is_empty() { String::new() } else { format!("\"{}\"", s.replace('"', "")) };
    let dec = u.dec.clamp(0, 6) as usize;
    let frac = if dec > 0 { format!(".{}", "0".repeat(dec)) } else { String::new() };
    let pre = u.pre.clone().unwrap_or_default();
    match u.cat.as_str() {
        "" => String::new(),
        "custom" => u.code.clone(),
        "pct" => format!("{}0{frac}%{}", q(&pre), q(&u.suf)),
        "sci" => format!("{}0{}E+00{}", q(&pre), if frac.is_empty() { ".00" } else { &frac }, q(&u.suf)),
        cat => {
            let pre = if cat == "cur" { u.pre.clone().unwrap_or_else(|| "¥".into()) } else { pre };
            let body = format!("{}{}{frac}{}", q(&pre), if u.sep == Some(false) { "0" } else { "#,##0" }, q(&u.suf));
            match u.neg.as_str() {
                "tri" => format!("{body};\"▲\"{body}"),
                "paren" => format!("{body};({body})"),
                "red" => format!("{body};[赤]-{body}"),
                "redtri" => format!("{body};[赤]\"▲\"{body}"),
                _ => body,
            }
        }
    }
}

// ---------------------------------------------------------------- 値の計算（÷1000・x×100 など）

/// 読んだ式（値 x を使う四則演算・累乗・かっこ）。
#[derive(Clone, Debug)]
enum Ex {
    N(f64),
    X,
    Neg(Box<Ex>),
    Bin(char, Box<Ex>, Box<Ex>),
}

impl Ex {
    fn eval(&self, x: f64) -> f64 {
        match self {
            Ex::N(n) => *n,
            Ex::X => x,
            Ex::Neg(a) => -a.eval(x),
            Ex::Bin(o, a, b) => {
                let (a, b) = (a.eval(x), b.eval(x));
                match o {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    '/' => a / b,
                    _ => a.powf(b),
                }
            }
        }
    }
}

/// 値の計算の式。fn の代わりに `eval`。
#[derive(Clone, Debug, Default)]
pub struct Expr {
    ex: Option<Ex>,
    /// 読めないときの言葉
    pub error: String,
    /// 読んだ式（値 ÷ 1000 など）
    pub text: String,
}

impl Expr {
    /// 式があるか。
    pub fn ok(&self) -> bool {
        self.ex.is_some()
    }
    /// 値 x を計算する（数にならなければ None）。
    pub fn eval(&self, x: f64) -> Option<f64> {
        let v = self.ex.as_ref()?.eval(x);
        v.is_finite().then_some(v)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ET {
    N(f64),
    O(char),
}

/// 値の計算（版 3.45.0: 数に四則演算を足す）。値は x（「値」「X」も同じ）。演算子から書けば前に値を置く（「÷1000」＝x÷1000）。
/// 使える物: 数・小数点・＋ − × ÷ ^（累乗）・かっこ・全角の字。式は読むだけ（eval を使わない）。
pub fn expr(src: &str) -> Expr {
    let mut s: String = src
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' | '．' | '（' | '）' | '＋' | '－' | '＊' | '／' | '＾' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '×' | '✕' => '*',
            '÷' => '/',
            '−' | '–' => '-',
            'ｘ' | 'Ｘ' | 'X' | '値' => 'x',
            c => c,
        })
        .filter(|c| !c.is_whitespace())
        .collect();
    if s.is_empty() {
        return Expr::default();
    }
    if s.starts_with(['*', '/', '+', '^']) || (s.starts_with('-') && !s.contains('x')) {
        s = format!("x{s}");
    }
    // 字を数と演算子に分ける（数: \d+\.?\d* か \.\d+）
    let cs: Vec<char> = s.chars().collect();
    let (mut toks, mut bad) = (vec![], String::new());
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            if c == '.' {
                i += 1;
                while i < cs.len() && cs[i].is_ascii_digit() {
                    i += 1;
                }
            } else {
                while i < cs.len() && cs[i].is_ascii_digit() {
                    i += 1;
                }
                if i < cs.len() && cs[i] == '.' {
                    i += 1;
                    while i < cs.len() && cs[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let t: String = cs[st..i].iter().collect();
            toks.push(ET::N(t.parse().unwrap_or(0.0)));
            continue;
        }
        if "x+-*/^()".contains(c) {
            toks.push(ET::O(c));
        } else if !bad.contains(c) {
            bad.push(c);
        }
        i += 1;
    }
    if !bad.is_empty() {
        let b: Vec<String> = bad.chars().map(|c| c.to_string()).collect();
        return Expr { ex: None, error: format!("使えない字です: {}", b.join(" ")), text: String::new() };
    }
    struct P {
        t: Vec<ET>,
        i: usize,
        x: bool,
    }
    impl P {
        fn eat(&mut self, o: char) -> bool {
            if self.t.get(self.i) == Some(&ET::O(o)) {
                self.i += 1;
                true
            } else {
                false
            }
        }
        fn sum(&mut self) -> Result<Ex, String> {
            let mut a = self.prod()?;
            loop {
                if self.eat('+') {
                    a = Ex::Bin('+', Box::new(a), Box::new(self.prod()?));
                } else if self.eat('-') {
                    a = Ex::Bin('-', Box::new(a), Box::new(self.prod()?));
                } else {
                    return Ok(a);
                }
            }
        }
        fn prod(&mut self) -> Result<Ex, String> {
            let mut a = self.pow()?;
            loop {
                if self.eat('*') {
                    a = Ex::Bin('*', Box::new(a), Box::new(self.pow()?));
                } else if self.eat('/') {
                    a = Ex::Bin('/', Box::new(a), Box::new(self.pow()?));
                } else {
                    return Ok(a);
                }
            }
        }
        fn pow(&mut self) -> Result<Ex, String> {
            let a = self.unary()?;
            if self.eat('^') {
                return Ok(Ex::Bin('^', Box::new(a), Box::new(self.pow()?)));
            }
            Ok(a)
        }
        fn unary(&mut self) -> Result<Ex, String> {
            if self.eat('-') {
                return Ok(Ex::Neg(Box::new(self.unary()?)));
            }
            if self.eat('+') {
                return self.unary();
            }
            self.atom()
        }
        fn atom(&mut self) -> Result<Ex, String> {
            let Some(t) = self.t.get(self.i).cloned() else { return Err("式が途中で終わっています".into()) };
            if let ET::N(n) = t {
                self.i += 1;
                return Ok(Ex::N(n));
            }
            if self.eat('x') {
                self.x = true;
                return Ok(Ex::X);
            }
            if self.eat('(') {
                let a = self.sum()?;
                if !self.eat(')') {
                    return Err("かっこが閉じていません".into());
                }
                return Ok(a);
            }
            let ET::O(o) = t else { unreachable!() };
            Err(format!("「{o}」の前に数か値がありません"))
        }
    }
    let mut p = P { t: toks, i: 0, x: false };
    let r = p.sum().and_then(|a| {
        if let Some(t) = p.t.get(p.i) {
            let s = match t {
                ET::N(n) => js_str(*n),
                ET::O(o) => o.to_string(),
            };
            return Err(format!("「{s}」の前に演算子がありません"));
        }
        if !p.x {
            return Err("値（x）を使っていません。例: ÷1000・x×100".into());
        }
        Ok(a)
    });
    match r {
        Ok(a) => Expr { ex: Some(a), error: String::new(), text: s.replace('*', "×").replace('/', "÷").replace('x', "値") },
        Err(e) => Expr { ex: None, error: e, text: String::new() },
    }
}

#[cfg(test)]
mod tests;
