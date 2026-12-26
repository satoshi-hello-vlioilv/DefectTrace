//! 値と字の小さな部品（中身・画面・印刷のどれも同じ書き方にする所。書き方はここだけで決める）。
//!
//! Python と同じ書き方は `pyfmt`、JavaScript の数の字は `formula::js_num`、書式コードは `numfmt`。

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// 値の字（字はそのまま・null は空・ほかは JSON の字）。
pub fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// 字か数（読み込んだ設定に数が入っていても字として読む。serde の deserialize_with に使う）。
pub fn de_text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Value::deserialize(d).map(|v| text_of(&v))
}

/// 値の字（`text_of` と同じ。数だけは `num_text` の書き方: 2.0 は「2」）。
pub fn plain_of(v: &Value) -> String {
    match v {
        Value::Number(n) => n.as_f64().map(num_text).unwrap_or_else(|| n.to_string()),
        v => text_of(v),
    }
}

/// 数を字に（整数は小数点なし）。
pub fn num_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// Excel が CSV を開くとき、式として動かす字か（`=`・`@` で始まる、`+`・`-` で始まって字か括弧を含み、数でない）。
/// くくっていても式になる。負の数（-3.5・-1,234）・日付・「-」だけの欄は、そのまま。
fn runs_as_formula(v: &str) -> bool {
    match v.trim_start().chars().next() {
        Some('=' | '@' | '＝' | '＠') => true,
        Some('+' | '-') => v.contains(|c: char| c.is_alphabetic() || c == '(') && v.trim().parse::<f64>().is_err(),
        _ => false,
    }
}

/// CSV（BOM 付き・どの欄も "…" でくくる・行は CRLF）。式として動く字は、頭に「'」を付けて字のまま出す
/// （中身は品質データなど外から来た字。xlsx は字の型で書くので要らない）。
pub fn csv(rows: &[Vec<String>]) -> Vec<u8> {
    let cell = |v: &String| format!("\"{}{}\"", if runs_as_formula(v) { "'" } else { "" }, v.replace('"', "\"\""));
    let body = rows.iter().map(|r| r.iter().map(cell).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("\r\n");
    format!("\u{feff}{body}").into_bytes()
}

/// 繰り返しの番号 [n] を [*] にしたキー（繰り返しをまとめた表示項目と見比べる）。
pub fn repeat_all(k: &str) -> String {
    let mut out = String::new();
    let mut rest = k;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let n = after.bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 && after[n..].starts_with(']') {
            out.push_str(&rest[..i]);
            out.push_str("[*]");
            rest = &after[n + 1..];
        } else {
            out.push_str(&rest[..=i]);
            rest = after;
        }
    }
    out + rest
}

/// ファイルの名前に使えない字（\ / : * ? " < > | と制御の字）を _ にする。
pub fn file_chars(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_become_text() {
        assert_eq!([json!("a"), json!(null), json!(2.0), json!(true)].map(|v| text_of(&v)), ["a", "", "2.0", "true"]);
        assert_eq!([json!("a"), json!(null), json!(2.0), json!(0.505)].map(|v| plain_of(&v)), ["a", "", "2", "0.505"]);
        assert_eq!([7.0, 3.25, 0.505].map(num_text), ["7", "3.25", "0.505"]);
    }

    #[test]
    fn csv_quotes_every_cell_with_bom_and_crlf() {
        let b = csv(&[vec!["a".into(), "b\"c".into()], vec!["1".into(), "".into()]]);
        assert_eq!(b, "\u{feff}\"a\",\"b\"\"c\"\r\n\"1\",\"\"".as_bytes());
    }

    /// Excel で式として動く字は字のまま出し、数・日付・ふつうの字は変えない（2026-12 のセキュリティの確かめ）
    #[test]
    fn csv_never_carries_a_formula() {
        for v in ["=1+1", "@SUM(A1)", "+cmd|' /C calc'!A0", "-SUM(A1)", " =1", "\t=1", "＝1"] {
            assert_eq!(csv(&[vec![v.into()]]), format!("\u{feff}\"'{v}\"").into_bytes(), "{v}");
        }
        for v in ["-3.5", "-1,234", "+0.2", "1e-5", "-1E+3", "-", "---", "2026-12-26", "L7150C0", "a=b", "'x", ""] {
            assert_eq!(csv(&[vec![v.into()]]), format!("\u{feff}\"{v}\"").into_bytes(), "{v}");
        }
    }

    #[test]
    fn repeated_keys_can_be_shown_together() {
        assert_eq!(repeat_all("Root/幅[2]/値[10]"), "Root/幅[*]/値[*]");
        assert_eq!([repeat_all("a[b]c"), repeat_all("a[b]")], ["a[b]c", "a[b]"]);
    }
}
