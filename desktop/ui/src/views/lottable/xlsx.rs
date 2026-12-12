//! Excel（.xlsx）を組む（版 4.14 の lotscope/xlsx-writer.js を移した物。ロット表の「Excel に出力」）。
//!
//! .xlsx は XML を zip にまとめた物（Office Open XML）。ここでは要る物だけを書く:
//!   [Content_Types].xml・_rels/.rels・xl/workbook.xml・xl/_rels/workbook.xml.rels・xl/styles.xml・xl/worksheets/sheetN.xml
//! - 字はセルに直に書く（inlineStr。共有の字の表を作らない）。数に読める字（先頭の 0 の無い・15 桁まで）は数で書く（Excel で計算できる）
//! - 見出しの行は太字・淡い地・固定（スクロールしても残る）・オートフィルター。列の幅は字の長さから
//! - zip は縮めずに入れる（stored）。JS は CompressionStream が無い所で同じく stored にしていた。縮める部品を増やさないため
//!   （依存を増やさない決まり）。Excel はどちらも同じに開く
//!
//! 色付け（paint）・桁の書式（digits）はロット表では使わないので移していない（書式の表〈styles.xml〉は JS と同じ物を書く）。

/// シート 1 枚（1 行目が見出し。header=false なら見出しの形にしない）。
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub header: bool,
}

pub const MIME: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

fn xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            // XML に書けない制御文字・U+FFFE・U+FFFF は落とす
            '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {}
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

/// ^-?(0|[1-9]\d{0,14})(\.\d+)?([eE][+-]?\d{1,3})?$
fn is_num(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'-') {
        i += 1;
    }
    let s = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let n = i - s;
    if n == 0 || (b[s] == b'0' && n > 1) || n > 15 {
        return false;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let f = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == f {
            return false;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let e = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == e || i - e > 3 {
            return false;
        }
    }
    i == b.len()
}

/// A1 の列の字（0 → A・26 → AA）。
pub fn col_name(i: usize) -> String {
    let mut s = Vec::new();
    let mut n = i + 1;
    while n > 0 {
        s.push(b'A' + ((n - 1) % 26) as u8);
        n = (n - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// シートの名前: 31 字まで・使えない字（[]:*?/\）を除く・同じ名前は (2) を付ける（字の数は JS と同じ UTF-16 で数える）。
pub fn sheet_names(list: &[&str]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    list.iter()
        .enumerate()
        .map(|(i, n)| {
            let clean: String = n.chars().filter(|c| !"[]:*?/\\".contains(*c)).collect();
            let mut base = cut16(clean.trim(), 31);
            if base.is_empty() {
                base = format!("Sheet{}", i + 1);
            }
            let (mut name, mut k) = (base.clone(), 2);
            while seen.contains(&name.to_lowercase()) {
                name = format!("{}({k})", cut16(&base, 27));
                k += 1;
            }
            seen.insert(name.to_lowercase());
            name
        })
        .collect()
}

fn cut16(s: &str, n: usize) -> String {
    let mut used = 0;
    let mut o = String::new();
    for ch in s.chars() {
        used += ch.len_utf16();
        if used > n {
            break;
        }
        o.push(ch);
    }
    o
}

/// 色付けの色（画面と同じ）: [名前, 地, 字]
pub const TONES: [(&str, &str, &str); 6] = [
    ("red", "FDE4E1", "A52A1F"),
    ("amber", "FFF1CF", "7A5200"),
    ("green", "DDF3E4", "1D6B3A"),
    ("blue", "E1ECFB", "1F4F8A"),
    ("violet", "EFE6FB", "5A3592"),
    ("gray", "EEF1F4", "5F6B77"),
];

fn cell_xml(v: &str, r: usize, c: usize, style: usize, text: bool) -> String {
    let rf = format!("{}{}", col_name(c), r + 1);
    let s = if style > 0 { format!(" s=\"{style}\"") } else { String::new() };
    if v.is_empty() {
        return if style > 0 { format!("<c r=\"{rf}\"{s}/>") } else { String::new() };
    }
    if !text && is_num(v) {
        return format!("<c r=\"{rf}\"{s}><v>{v}</v></c>");
    }
    format!("<c r=\"{rf}\"{s} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", xml(v))
}

/// 字の見た目の幅（全角は 2）。
fn text_width(s: &str) -> usize {
    s.chars().map(|ch| if (ch as u32) <= 0xff || ('\u{FF61}'..='\u{FF9F}').contains(&ch) { 1 } else { 2 }).sum()
}

fn sheet_xml(sh: &Sheet) -> String {
    let rows = &sh.rows;
    let ncol = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let head = sh.header && !rows.is_empty();
    let cols: String = (0..ncol)
        .map(|c| {
            let w =
                rows.iter().take(300).map(|r| text_width(r.get(c).map(String::as_str).unwrap_or("")) + 2).max().unwrap_or(0).clamp(8, 60);
            format!("<col min=\"{0}\" max=\"{0}\" width=\"{w}\" customWidth=\"1\"/>", c + 1)
        })
        .collect();
    let mut data = String::new();
    for (i, r) in rows.iter().enumerate() {
        let top = head && i == 0;
        data.push_str(&format!("<row r=\"{}\">", i + 1));
        for (c, v) in r.iter().enumerate() {
            data.push_str(&cell_xml(v, i, c, if top { 1 } else { 0 }, top));
        }
        data.push_str("</row>");
    }
    let pane = if head {
        "<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>"
    } else {
        "<sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>"
    };
    let filter =
        if head && rows.len() > 1 { format!("<autoFilter ref=\"A1:{}{}\"/>", col_name(ncol - 1), rows.len()) } else { String::new() };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{pane}<sheetFormatPr defaultRowHeight=\"15\"/><cols>{cols}</cols><sheetData>{data}</sheetData>{filter}</worksheet>"
    )
}

const DECS: usize = 7;

fn styles() -> String {
    let font =
        |extra: &str| format!("<font>{extra}<sz val=\"11\"/><name val=\"Yu Gothic\"/><family val=\"3\"/><charset val=\"128\"/></font>");
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">");
    s += &format!("<numFmts count=\"{}\">", DECS - 1);
    for i in 0..DECS - 1 {
        s += &format!("<numFmt numFmtId=\"{}\" formatCode=\"#,##0.{}\"/>", 165 + i, "0".repeat(i + 1));
    }
    s += "</numFmts>";
    s += &format!("<fonts count=\"{}\">{}{}", 2 + TONES.len(), font(""), font("<b/>"));
    for (_, _, ink) in TONES {
        s += &format!(
            "<font><b/><sz val=\"11\"/><color rgb=\"FF{ink}\"/><name val=\"Yu Gothic\"/><family val=\"3\"/><charset val=\"128\"/></font>"
        );
    }
    s += "</fonts>";
    s += &format!("<fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor rgb=\"FFDCE6EE\"/><bgColor indexed=\"64\"/></patternFill></fill>", 3 + TONES.len());
    for (_, bg, _) in TONES {
        s += &format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{bg}\"/><bgColor indexed=\"64\"/></patternFill></fill>");
    }
    s += "</fills>";
    s += "<borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border><left/><right/><top/><bottom style=\"thin\"><color rgb=\"FF8EA3B4\"/></bottom><diagonal/></border></borders>";
    s += "<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>";
    s += &format!("<cellXfs count=\"{}\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"2\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\"/>", 2 + TONES.len() * 2 + DECS);
    for i in 0..TONES.len() {
        s += &format!(
            "<xf numFmtId=\"0\" fontId=\"{}\" fillId=\"{}\" borderId=\"0\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\"/>",
            2 + i,
            3 + i
        );
    }
    for i in 0..TONES.len() {
        s += &format!("<xf numFmtId=\"0\" fontId=\"0\" fillId=\"{}\" borderId=\"0\" xfId=\"0\" applyFill=\"1\"/>", 3 + i);
    }
    for d in 0..DECS {
        let id = if d > 0 { 164 + d } else { 3 };
        s += &format!("<xf numFmtId=\"{id}\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/>");
    }
    s += "</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>";
    s
}

fn files(sheets: &[Sheet]) -> Vec<(String, String)> {
    let names = sheet_names(&sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>());
    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let mut ct = format!("{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>");
    for i in 0..names.len() {
        ct += &format!("<Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>", i + 1);
    }
    ct += "</Types>";
    let rels = format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>");
    let mut wb = format!("{HEAD}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>");
    for (i, n) in names.iter().enumerate() {
        wb += &format!("<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>", xml(n), i + 1, i + 1);
    }
    wb += "</sheets>";
    let filtered = |s: &Sheet| s.header && s.rows.len() > 1;
    if sheets.iter().any(filtered) {
        wb += "<definedNames>";
        for (i, s) in sheets.iter().enumerate().filter(|(_, s)| filtered(s)) {
            let ncol = s.rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
            wb += &format!(
                "<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"{i}\" hidden=\"1\">'{}'!$A$1:${}${}</definedName>",
                xml(&names[i].replace('\'', "''")),
                col_name(ncol - 1),
                s.rows.len()
            );
        }
        wb += "</definedNames>";
    }
    wb += "</workbook>";
    let mut wr = format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    for i in 0..names.len() {
        wr += &format!("<Relationship Id=\"rId{0}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{0}.xml\"/>", i + 1);
    }
    wr += &format!("<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>", names.len() + 1);
    let mut out = vec![
        ("[Content_Types].xml".to_string(), ct),
        ("_rels/.rels".into(), rels),
        ("xl/workbook.xml".into(), wb),
        ("xl/_rels/workbook.xml.rels".into(), wr),
        ("xl/styles.xml".into(), styles()),
    ];
    for (i, s) in sheets.iter().enumerate() {
        out.push((format!("xl/worksheets/sheet{}.xml", i + 1), sheet_xml(s)));
    }
    out
}

// ---------------------------------------------------------------- zip（ローカルヘッダー＋中央ディレクトリ。名前は UTF-8 の印付き）

fn crc32(b: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, x) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *x = c;
        }
        t
    });
    let mut c = 0xFFFF_FFFFu32;
    for &x in b {
        c = t[((c ^ x as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// 縮めずにまとめた zip（dt・dd は MS-DOS の時刻・日付）。
pub fn zip(entries: &[(String, Vec<u8>)], dt: u16, dd: u16) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, body) in entries {
        let (nm, crc, off) = (name.as_bytes(), crc32(body), out.len() as u32);
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, 0x0800);
        le16(&mut out, 0);
        le16(&mut out, dt);
        le16(&mut out, dd);
        le32(&mut out, crc);
        le32(&mut out, body.len() as u32);
        le32(&mut out, body.len() as u32);
        le16(&mut out, nm.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(nm);
        out.extend_from_slice(body);
        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 20);
        le16(&mut central, 20);
        le16(&mut central, 0x0800);
        le16(&mut central, 0);
        le16(&mut central, dt);
        le16(&mut central, dd);
        le32(&mut central, crc);
        le32(&mut central, body.len() as u32);
        le32(&mut central, body.len() as u32);
        le16(&mut central, nm.len() as u16);
        central.extend_from_slice(&[0; 12]);
        le32(&mut central, off);
        central.extend_from_slice(nm);
    }
    let (size, off) = (central.len() as u32, out.len() as u32);
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, entries.len() as u16);
    le16(&mut out, entries.len() as u16);
    le32(&mut out, size);
    le32(&mut out, off);
    le16(&mut out, 0);
    out
}

/// シートの並び → .xlsx のバイト列。
pub fn build(sheets: &[Sheet]) -> Vec<u8> {
    use chrono::{Datelike, Timelike};
    let now = chrono::Local::now();
    let dt = ((now.hour() << 11) | (now.minute() << 5) | (now.second() >> 1)) as u16;
    let dd = ((((now.year() - 1980).max(0) as u32) << 9) | (now.month() << 5) | now.day()) as u16;
    let entries: Vec<(String, Vec<u8>)> = files(sheets).into_iter().map(|(n, t)| (n, t.into_bytes())).collect();
    zip(&entries, dt, dd)
}

/// CSV（BOM 付き・すべての欄を "…" でくくる・行は CRLF。JS と同じ）。
pub fn csv(rows: &[Vec<String>]) -> Vec<u8> {
    let body = rows
        .iter()
        .map(|r| r.iter().map(|v| format!("\"{}\"", v.replace('"', "\"\""))).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\r\n");
    format!("\u{FEFF}{body}").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_numbers_like_the_js() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(701), "ZZ");
        assert_eq!(col_name(702), "AAA");
        assert_eq!(sheet_names(&["ロット表", "a/b", "ロット表", ""]), vec!["ロット表", "ab", "ロット表(2)", "Sheet4"]);
        for (t, ok) in [
            ("12", true),
            ("-0.5", true),
            ("012", false),
            ("1e5", true),
            ("1234567890123456", false),
            ("1.", false),
            ("", false),
            ("a", false),
        ] {
            assert_eq!(is_num(t), ok, "{t}");
        }
    }

    /// zip として読める形（中央ディレクトリの数・CRC）と、シートの XML の形。
    #[test]
    fn builds_a_readable_zip() {
        let sh = Sheet {
            name: "ロット表".into(),
            rows: vec![vec!["ロット".into(), "数".into()], vec!["A&B".into(), "12".into()]],
            header: true,
        };
        let fs = files(&[sh]);
        assert_eq!(fs.len(), 6);
        let s = &fs[5].1;
        assert!(s.contains("<c r=\"A1\" s=\"1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">ロット</t></is></c>"));
        assert!(s.contains("<c r=\"B2\"><v>12</v></c>"));
        assert!(s.contains("A&amp;B"));
        assert!(s.contains("<autoFilter ref=\"A1:B2\"/>"));
        assert!(fs[2].1.contains("'ロット表'!$A$1:$B$2"));
        let entries: Vec<(String, Vec<u8>)> = fs.into_iter().map(|(n, t)| (n, t.into_bytes())).collect();
        let z = zip(&entries, 0, 0);
        let end = &z[z.len() - 22..];
        assert_eq!(&end[..4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([end[10], end[11]]), 6);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(csv(&[vec!["a\"b".into(), "".into()]]), "\u{FEFF}\"a\"\"b\",\"\"".as_bytes());
    }
}
