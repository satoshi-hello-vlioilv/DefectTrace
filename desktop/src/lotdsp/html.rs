//! LotDsp の画面（HTML）の表を読む。読み方は LotScope（lotdsp_html.rs）と同じ: Python の html.parser の HTMLParser
//! （convert_charrefs）に表を集める係を載せた形。保存した画面・見えない Edge が返した画面のどちらも、この読み方で表にする。
//!
//! 写した決まり（CPython 3.13 の Lib/html/parser.py の goahead と、1 回の feed のあとの close）:
//! - 地の字は「<」までをまとめて html.unescape（字の参照の表は entities.rs）
//! - script・style・xmp・iframe・noembed・noframes の中は生の字、textarea・title の中は字の参照だけ読み替える、plaintext の後は全部が字
//! - 閉じない開きタグ（引用符が閉じない属性など）・閉じない注釈・閉じない宣言は、そこから後ろを読まない
//! - 表を集める係: script・style の中は読まない・br は空白・入れ子の表は別の表・空白は Python の \s で縮める・
//!   終わりまで閉じなかった欄も読む・空の行と、入れ子を持つ表は出さない
//!
//! LotScope と違う所は 1 つ: 4300 桁を超える 10 進の参照（Python の int() の上限で止まる）を、ほかの大きすぎる番号と同じく U+FFFD に読む。
//! 答えは事例の表（tests/fixtures/lotdsp/html_cases.json。Python の答えと Chromium の DOM の答え）で確かめる。

use super::entities;
use crate::masters::is_space;

/// 表の 3 段（表 → 行 → 欄の字）
pub type Tables = Vec<Vec<Vec<String>>>;

// ------------------------------------------------------------------ 字の参照（html.unescape）
fn charref(num: u128) -> String {
    if let Ok(n) = u32::try_from(num) {
        if let Ok(i) = entities::CHARREFS.binary_search_by_key(&n, |x| x.0) {
            return entities::CHARREFS[i].1.to_string();
        }
        if entities::DROPPED.binary_search(&n).is_ok() {
            return String::new();
        }
        if !(0xD800..=0xDFFF).contains(&n) {
            if let Some(c) = char::from_u32(n) {
                return c.to_string();
            }
        }
    }
    "\u{FFFD}".into()
}

fn named(name: &str) -> Option<&'static str> {
    entities::NAMES.binary_search_by_key(&name, |x| x.0).ok().map(|i| entities::NAMES[i].1)
}

/// html.unescape と同じ（10 進・16 進・名前の参照。後ろの「;」は 1 つまで。知らない名前は前から最も長く当たる古い名前）
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < cs.len() {
        if cs[i] != '&' {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        let rest = &cs[i + 1..];
        let digits = |from: usize, hex: bool| {
            rest[from.min(rest.len())..].iter().take_while(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }).count()
        };
        let semi = |at: usize| usize::from(rest.get(at) == Some(&';'));
        let (len, rep) = if rest.first() == Some(&'#') && digits(1, false) > 0 {
            let n = digits(1, false);
            let txt: String = rest[1..1 + n].iter().collect();
            (1 + n + semi(1 + n), charref(txt.parse::<u128>().unwrap_or(u128::MAX)))
        } else if rest.first() == Some(&'#') && matches!(rest.get(1), Some('x' | 'X')) && digits(2, true) > 0 {
            let n = digits(2, true);
            let txt: String = rest[2..2 + n].iter().collect();
            let t = txt.trim_start_matches('0');
            (2 + n + semi(2 + n), charref(if t.len() > 32 { u128::MAX } else { u128::from_str_radix(t, 16).unwrap_or(0) }))
        } else {
            let n = rest.iter().take(32).take_while(|c| !matches!(c, '\t' | '\n' | '\x0c' | ' ' | '<' | '&' | '#' | ';')).count();
            if n == 0 {
                out.push('&');
                i += 1;
                continue;
            }
            let len = n + semi(n);
            let name: String = rest[..len].iter().collect();
            let rep = match named(&name) {
                Some(v) => v.to_string(),
                None => {
                    let nc: Vec<char> = name.chars().collect();
                    (2..nc.len())
                        .rev()
                        .find_map(|x| {
                            named(&nc[..x].iter().collect::<String>()).map(|v| format!("{v}{}", nc[x..].iter().collect::<String>()))
                        })
                        .unwrap_or_else(|| format!("&{name}"))
                }
            };
            (len, rep)
        };
        out.push_str(&rep);
        i += 1 + len;
    }
    out
}

// ------------------------------------------------------------------ 表を集める係（_TableCollector）
#[derive(Default)]
struct Table {
    rows: Vec<Vec<String>>,
    has_child: bool,
    cell: Option<String>,
}

#[derive(Default)]
struct Collector {
    tables: Vec<Table>,
    stack: Vec<usize>,
    skip: usize,
}

impl Collector {
    fn start(&mut self, tag: &str) {
        if tag == "script" || tag == "style" {
            self.skip += 1;
            return;
        }
        if tag == "table" {
            if let Some(&top) = self.stack.last() {
                self.tables[top].has_child = true;
            }
            self.tables.push(Table::default());
            self.stack.push(self.tables.len() - 1);
            return;
        }
        let Some(&top) = self.stack.last() else { return };
        match tag {
            "tr" => {
                self.close_cell();
                self.tables[top].rows.push(vec![]);
            }
            "td" | "th" => {
                self.close_cell();
                let t = &mut self.tables[top];
                if t.rows.is_empty() {
                    t.rows.push(vec![]);
                }
                t.cell = Some(String::new());
            }
            "br" => self.data(" "),
            _ => {}
        }
    }

    fn end(&mut self, tag: &str) {
        if tag == "script" || tag == "style" {
            self.skip = self.skip.saturating_sub(1);
            return;
        }
        if self.stack.is_empty() {
            return;
        }
        match tag {
            "table" => {
                self.close_cell();
                self.stack.pop();
            }
            "td" | "th" | "tr" => self.close_cell(),
            _ => {}
        }
    }

    fn data(&mut self, d: &str) {
        if self.skip > 0 {
            return;
        }
        let Some(&top) = self.stack.last() else { return };
        if let Some(c) = self.tables[top].cell.as_mut() {
            c.push_str(d);
        }
    }

    fn close_cell(&mut self) {
        let Some(&top) = self.stack.last() else { return };
        let t = &mut self.tables[top];
        let Some(cell) = t.cell.take() else { return };
        t.rows.last_mut().unwrap().push(squeeze(&cell));
    }
}

/// re.sub(r"\s+", " ", s).strip()
pub fn squeeze(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut sp = false;
    for c in s.chars() {
        if is_space(c) {
            sp = true;
        } else {
            if sp && !out.is_empty() {
                out.push(' ');
            }
            sp = false;
            out.push(c);
        }
    }
    out
}

// ------------------------------------------------------------------ html.parser の読み方
const CDATA: [&str; 6] = ["script", "style", "xmp", "iframe", "noembed", "noframes"];
const RCDATA: [&str; 2] = ["textarea", "title"];

fn is_tag_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\x0c' | ' ')
}

/// タグの名前・属性を区切る字
fn is_tag_end(c: char) -> bool {
    is_tag_ws(c) || c == '/' || c == '>'
}

/// 入力は字の並び（添字は Python の str の添字と同じ＝コードポイント）
struct Parser<'a> {
    s: &'a [char],
    out: &'a mut Collector,
    cdata: Option<String>,
    escapable: bool,
}

impl Parser<'_> {
    fn n(&self) -> usize {
        self.s.len()
    }

    fn starts(&self, i: usize, w: &str) -> bool {
        w.chars().enumerate().all(|(x, c)| self.s.get(i + x) == Some(&c))
    }

    fn find(&self, from: usize, c: char) -> Option<usize> {
        (from..self.n()).find(|&k| self.s[k] == c)
    }

    fn find_str(&self, from: usize, w: &str) -> Option<usize> {
        (from..self.n()).find(|&k| self.starts(k, w))
    }

    fn text(&self, a: usize, b: usize) -> String {
        self.s[a..b].iter().collect()
    }

    fn data(&mut self, a: usize, b: usize, escape: bool) {
        let t = self.text(a, b);
        let t = if escape { unescape(&t) } else { t };
        self.out.data(&t);
    }

    /// 属性の名前を読める所か（前の字が引用符・空白・/ で、いまの字が区切りでない）
    fn attr_starts(&self, k: usize) -> bool {
        k > 0 && k < self.n() && matches!(self.s[k - 1], '\'' | '"' | '\t' | '\n' | '\r' | '\x0c' | ' ' | '/') && !is_tag_end(self.s[k])
    }

    /// 属性の名前の終わり
    fn attr_name_end(&self, mut k: usize) -> usize {
        k += 1;
        while k < self.n() && !(is_tag_end(self.s[k]) || self.s[k] == '=') {
            k += 1;
        }
        k
    }

    /// locatetagend.match(rawdata, at).end()
    fn locate_tag_end(&self, at: usize) -> usize {
        let (s, n) = (self.s, self.n());
        if !(at < n && s[at].is_ascii_alphabetic()) {
            return at;
        }
        let mut j = at + 1;
        while j < n && !is_tag_end(s[j]) {
            j += 1;
        }
        loop {
            while j < n && (is_tag_ws(s[j]) || s[j] == '/') {
                j += 1;
            }
            if !self.attr_starts(j) {
                break;
            }
            j = self.attr_value(self.attr_name_end(j));
        }
        if j < n && s[j] == '>' {
            j += 1;
        }
        j
    }

    /// 属性の値の部分（[\t\n\r\f ]*=[\t\n\r\f ]*(…)）。合わなければ元の位置
    fn attr_value(&self, at: usize) -> usize {
        let (s, n) = (self.s, self.n());
        let mut j = at;
        while j < n && is_tag_ws(s[j]) {
            j += 1;
        }
        if j >= n || s[j] != '=' {
            return at;
        }
        j += 1;
        while j < n && is_tag_ws(s[j]) {
            j += 1;
        }
        if j < n && (s[j] == '\'' || s[j] == '"') {
            match self.find(j + 1, s[j]) {
                Some(e) => e + 1,
                None => at,
            }
        } else {
            while j < n && !(s[j] == '>' || is_tag_ws(s[j])) {
                j += 1;
            }
            j
        }
    }

    /// 名前の後ろの空白と、「/>」でない「/」を飛ばす
    fn skip_ws_slash(&self, mut j: usize) -> usize {
        while j < self.n() && (is_tag_ws(self.s[j]) || (self.s[j] == '/' && self.s.get(j + 1) != Some(&'>'))) {
            j += 1;
        }
        j
    }

    /// tagfind_tolerant: (名前, 終わり)
    fn tagfind(&self, at: usize) -> (String, usize) {
        let mut j = at + 1;
        while j < self.n() && !is_tag_end(self.s[j]) {
            j += 1;
        }
        let name: String = self.s[at..j].iter().collect::<String>().to_lowercase();
        (name, self.skip_ws_slash(j))
    }

    /// attrfind_tolerant を繰り返した後の位置
    fn attrs_end(&self, mut k: usize, endpos: usize) -> usize {
        while k < endpos && self.attr_starts(k) {
            k = self.skip_ws_slash(self.attr_value(self.attr_name_end(k)));
        }
        k
    }

    /// parse_starttag。閉じなければ None
    fn starttag(&mut self, i: usize) -> Option<usize> {
        let endpos = self.locate_tag_end(i + 1);
        if endpos == 0 || self.s[endpos - 1] != '>' {
            return None;
        }
        let (tag, k) = self.tagfind(i + 1);
        let k = self.attrs_end(k, endpos);
        let rest = self.text(k.min(endpos), endpos);
        let rest = crate::masters::strip(&rest);
        if rest != ">" && rest != "/>" {
            self.data(i, endpos, false);
            return Some(endpos);
        }
        self.out.start(&tag);
        if rest.ends_with("/>") {
            self.out.end(&tag);
        } else if CDATA.contains(&tag.as_str()) || tag == "plaintext" {
            self.cdata = Some(tag);
            self.escapable = false;
        } else if RCDATA.contains(&tag.as_str()) {
            self.cdata = Some(tag);
            self.escapable = true;
        }
        Some(endpos)
    }

    /// parse_endtag。閉じなければ None
    fn endtag(&mut self, i: usize) -> Option<usize> {
        self.find(i + 2, '>')?;
        if !self.s.get(i + 2).is_some_and(char::is_ascii_alphabetic) {
            if self.s.get(i + 2) == Some(&'>') {
                return Some(i + 3);
            }
            return self.find(i + 2, '>').map(|p| p + 1); // 偽の注釈
        }
        let j = self.locate_tag_end(i + 2);
        if self.s[j - 1] != '>' {
            return None;
        }
        let (tag, _) = self.tagfind(i + 2);
        self.out.end(&tag);
        self.cdata = None;
        self.escapable = true;
        Some(j)
    }

    /// parse_comment（<!--）
    fn comment(&self, i: usize) -> Option<usize> {
        let a = i + 4;
        if self.s.get(a) == Some(&'>') {
            return Some(a + 1);
        }
        if self.starts(a, "->") {
            return Some(a + 2);
        }
        (a..self.n()).find_map(|p| {
            if self.starts(p, "-->") {
                Some(p + 3)
            } else if self.starts(p, "--!>") {
                Some(p + 4)
            } else {
                None
            }
        })
    }

    /// parse_html_declaration（<! のうち <!-- でない物）
    fn declaration(&self, i: usize) -> Option<usize> {
        if self.starts(i, "<![CDATA[") {
            return self.find_str(i + 9, "]]>").map(|j| j + 3);
        }
        let head: String = self.s[i..(i + 9).min(self.n())].iter().collect();
        if head.eq_ignore_ascii_case("<!doctype") {
            return self.find(i + 9, '>').map(|g| g + 1);
        }
        self.find(i + 2, '>').map(|p| p + 1)
    }

    /// cdata の中の終わりの印（</名前 の後に空白・/・>）。ASCII の大文字小文字は同じ
    fn cdata_end(&self, from: usize, elem: &str) -> Option<usize> {
        if elem == "plaintext" {
            return Some(self.n());
        }
        let e: Vec<char> = elem.chars().collect();
        (from..(self.n() + 1).saturating_sub(2 + e.len())).find(|&k| {
            self.s[k] == '<'
                && self.s.get(k + 1) == Some(&'/')
                && e.iter().enumerate().all(|(x, c)| self.s.get(k + 2 + x).is_some_and(|d| d.to_ascii_lowercase() == *c))
                && self.s.get(k + 2 + e.len()).is_some_and(|c| is_tag_end(*c))
        })
    }

    /// goahead(1)
    fn run(&mut self) {
        let n = self.n();
        let mut i = 0;
        while i < n {
            let j = match self.cdata.clone() {
                None => self.find(i, '<').unwrap_or(n),
                Some(elem) => match self.cdata_end(i, &elem) {
                    Some(j) => j,
                    None => break,
                },
            };
            if i < j {
                let esc = self.escapable;
                self.data(i, j, esc);
            }
            i = j;
            if i == n {
                break;
            }
            // ここでは rawdata[i] は「<」
            let k = if self.s.get(i + 1).is_some_and(char::is_ascii_alphabetic) {
                self.starttag(i)
            } else if self.starts(i, "</") {
                self.endtag(i)
            } else if self.starts(i, "<!--") {
                self.comment(i)
            } else if self.starts(i, "<?") {
                self.find(i + 2, '>').map(|p| p + 1)
            } else if self.starts(i, "<!") {
                self.declaration(i)
            } else {
                self.out.data("<");
                Some(i + 1)
            };
            i = match k {
                Some(k) => k,
                None => {
                    // 終わりまで閉じない: 「</」だけで終わるときは字、ほかは（注釈・宣言・閉じないタグ）そこから後ろを読まない
                    if self.starts(i, "</") && i + 2 == n {
                        self.out.data("</");
                    }
                    n
                }
            };
        }
        if i < n {
            let esc = self.escapable;
            self.data(i, n, esc);
        }
    }
}

/// 入れ子を持たない表だけを、空行を除いた行で
pub fn inner_tables(html: &str) -> Tables {
    let chars: Vec<char> = html.chars().collect();
    let mut c = Collector::default();
    Parser { s: &chars, out: &mut c, cdata: None, escapable: true }.run();
    while !c.stack.is_empty() {
        c.close_cell();
        c.stack.pop();
    }
    c.tables
        .into_iter()
        .filter(|t| !t.has_child)
        .map(|t| t.rows.into_iter().filter(|r| r.iter().any(|x| !x.is_empty())).collect::<Vec<_>>())
        .filter(|rows| !rows.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tables_and_references() {
        let t = inner_tables("<table><tr><th>A</th><td> 1 &amp; 2 </td></tr><tr><td></td></tr></table>");
        assert_eq!(t, vec![vec![vec!["A".to_string(), "1 & 2".to_string()]]]);
        for (raw, want) in [
            ("&amp;x", "&x"),
            ("&ampx", "&x"),
            ("&notit;", "¬it;"),
            ("&#128;", "€"),
            ("&#1;", ""),
            ("&#xD800;", "\u{FFFD}"),
            ("&#x3000", "\u{3000}"),
            ("&#;", "&#;"),
            ("&zz;", "&zz;"),
        ] {
            assert_eq!(unescape(raw), want, "{raw}");
        }
        assert_eq!(unescape(&format!("&#{};", "1".repeat(4301))), "\u{FFFD}", "大きすぎる番号は U+FFFD（LotScope は止まる）");
    }
}
