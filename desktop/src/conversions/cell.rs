//! 判定表のセル 1 つの字 ↔ 条件。画面のセルは字をそのまま打て、出る字もそのまま打ち直せる（読む字と書く字が同じ）。
//!
//! | 書き方 | 意味 |
//! |---|---|
//! | （空） | 問わない |
//! | `A`・`A・B` | と同じ（どれか） |
//! | `≠ A` | と違う |
//! | `A で始まる`・`A*` | 始まり（`*A` は終わり・`*A*` は含む。否定は「で始まらない」など） |
//! | `≦ 30`・`＜ 30`・`8 〜 10`・`8 ＜ 〜 10` | 範囲（＜ は端を含まない） |
//! | `空欄`・`空欄でない` | |
//! | `… または …` | どれか |
//! | `「A・B」` | 書き方の記号を含む字は「」で囲む |

use super::{Test, OPS};
use serde_json::{json, Value};

const OR: &str = "または";

/// 「」の外だけを切る（「」の中は字のまま）。
fn cut<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
    let (mut out, mut from, mut quoted) = (vec![], 0, false);
    let mut skip = 0;
    for (i, c) in s.char_indices() {
        if i < skip {
            continue;
        }
        match c {
            '「' => quoted = true,
            '」' => quoted = false,
            _ if !quoted && s[i..].starts_with(sep) => {
                out.push(&s[from..i]);
                skip = i + sep.len();
                from = skip;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

fn literal(s: &str) -> Option<&str> {
    let x = s.strip_prefix('「')?.strip_suffix('」')?;
    (!x.contains(['「', '」'])).then_some(x)
}

fn num(s: &str) -> Option<Value> {
    let v = Value::from(super::formula::hankaku(s.trim()));
    Test::end(&v).map(|_| v)
}

fn values(s: &str) -> Vec<Value> {
    cut(s, "・").into_iter().map(str::trim).filter(|x| !x.is_empty()).map(|x| json!(literal(x).unwrap_or(x))).collect()
}

fn one(s: &str) -> Result<Test, String> {
    let op = |op: &str, v: &str| {
        let t = Test { op: op.into(), v: values(v), ..Default::default() };
        if t.v.is_empty() {
            Err(format!("「{}」に比べる字を入れてください。", s.trim()))
        } else {
            Ok(t)
        }
    };
    match s {
        "空欄" => return Ok(Test { op: "empty".into(), ..Default::default() }),
        "空欄でない" => return Ok(Test { op: "filled".into(), ..Default::default() }),
        _ => {}
    }
    for p in ["≠", "!=", "<>", "＜＞"] {
        if let Some(v) = s.strip_prefix(p) {
            return op("ne", v);
        }
    }
    for (p, upper, inc) in [
        ("≦", true, true),
        ("<=", true, true),
        ("≤", true, true),
        ("＜＝", true, true),
        ("≧", false, true),
        (">=", false, true),
        ("≥", false, true),
        ("＞＝", false, true),
        ("＜", true, false),
        ("<", true, false),
        ("＞", false, false),
        (">", false, false),
    ] {
        if let Some(v) = s.strip_prefix(p) {
            let v = num(v).ok_or_else(|| format!("「{p}」の後には数を入れてください。"))?;
            let shut = (!inc).then_some(false);
            return Ok(match upper {
                true => Test { op: "range".into(), max: v, max_inc: shut, ..Default::default() },
                false => Test { op: "range".into(), min: v, min_inc: shut, ..Default::default() },
            });
        }
    }
    for p in ["＝", "="] {
        if let Some(v) = s.strip_prefix(p) {
            return op("eq", v);
        }
    }
    for wave in ["〜", "～", "~"] {
        if let [a, b] = cut(s, wave)[..] {
            let (a, b) = (a.trim(), b.trim());
            let (lo, open_lo) = a.strip_suffix(['＜', '<']).map_or((a, false), |x| (x, true));
            let (hi, open_hi) = b.strip_prefix(['＜', '<']).map_or((b, false), |x| (x, true));
            if let (Some(min), Some(max)) = (num(lo), num(hi)) {
                return Ok(Test {
                    op: "range".into(),
                    min,
                    max,
                    min_inc: open_lo.then_some(false),
                    max_inc: open_hi.then_some(false),
                    ..Default::default()
                });
            }
        }
    }
    for (key, word) in OPS.iter().filter(|x| !matches!(x.0, "range" | "empty" | "filled")) {
        // 「と同じ」だけは、字の終わりにあり得る並びなので、前に空きがあるときだけ
        if let Some(v) = s.strip_suffix(word).filter(|v| v.ends_with([' ', '　', '」'])) {
            return op(key, v);
        }
    }
    if literal(s).is_none() && s.chars().count() > 1 {
        let (l, r) = (s.strip_prefix(['*', '＊']), s.strip_suffix(['*', '＊']));
        match (l, r) {
            (Some(l), Some(_)) if l.chars().count() > 1 => return op("contains", l.strip_suffix(['*', '＊']).unwrap_or(l)),
            (Some(l), None) => return op("ends", l),
            (None, Some(r)) => return op("starts", r),
            _ => {}
        }
    }
    op("eq", s)
}

/// セルの字 → 条件の並び（空なら問わない）。
pub fn parse(text: &str) -> Result<Vec<Test>, String> {
    let s = text.trim();
    if s.is_empty() || s == "–" || s == "問わない" {
        return Ok(vec![]);
    }
    let sep = format!(" {OR} ");
    let parts = if s.contains(&sep) { cut(s, &sep) } else { cut(s, "|") };
    parts.into_iter().map(str::trim).filter(|x| !x.is_empty()).map(one).collect()
}

fn write(t: &Test, quote: bool) -> String {
    let v = t.values().iter().map(|x| if quote { format!("「{x}」") } else { x.clone() }).collect::<Vec<_>>().join("・");
    match t.op.as_str() {
        "eq" => v,
        "ne" => format!("≠ {v}"),
        "empty" | "filled" | "range" => t.label(),
        op => format!("{v} {}", OPS.iter().find(|x| x.0 == op).map_or("", |x| x.1)),
    }
}

fn alike(a: &Test, b: &Test) -> bool {
    let ends = |t: &Test| (Test::end(&t.min), Test::end(&t.max), t.min_inc != Some(false), t.max_inc != Some(false));
    a.op == b.op && a.values() == b.values() && ends(a) == ends(b)
}

/// 条件の並び → セルの字（`parse` で同じ条件に戻る）。
pub fn show(tests: &[Test]) -> String {
    let one = |t: &Test| {
        let plain = write(t, false);
        match parse(&plain) {
            Ok(x) if x.len() == 1 && alike(&x[0], t) => plain,
            _ => write(t, true),
        }
    };
    tests.iter().map(one).collect::<Vec<_>>().join(&format!(" {OR} "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_reads_what_it_shows() {
        for (text, op, vals, shown) in [
            ("A", "eq", &["A"][..], "A"),
            ("A・B", "eq", &["A", "B"], "A・B"),
            ("＝ A", "eq", &["A"], "A"),
            ("≠ A・B", "ne", &["A", "B"], "≠ A・B"),
            ("T*", "starts", &["T"], "T で始まる"),
            ("*T", "ends", &["T"], "T で終わる"),
            ("*T*", "contains", &["T"], "T を含む"),
            ("T で始まらない", "nstarts", &["T"], "T で始まらない"),
            ("「A・B」", "eq", &["A・B"], "「A・B」"),
            ("「空欄」", "eq", &["空欄"], "「空欄」"),
            ("空欄", "empty", &[], "空欄"),
            ("≦ 30", "range", &[], "≦ 30"),
            (">=1.5", "range", &[], "≧ 1.5"),
            ("８〜１０", "range", &[], "8 〜 10"),
            ("8 ＜ 〜 ＜ 10", "range", &[], "8 ＜ 〜 ＜ 10"),
            ("*", "eq", &["*"], "*"),
            ("A-1", "eq", &["A-1"], "A-1"),
        ] {
            let got = parse(text).unwrap();
            assert_eq!((got.len(), got[0].op.as_str(), got[0].values()), (1, op, vals.iter().map(|x| x.to_string()).collect()), "{text}");
            assert_eq!(show(&got), shown, "{text}");
            assert!(alike(&parse(&show(&got)).unwrap()[0], &got[0]), "{text}");
        }
        assert_eq!(show(&parse("A | T* | 空欄").unwrap()), "A または T で始まる または 空欄");
        assert!(parse("").unwrap().is_empty() && parse("–").unwrap().is_empty());
        assert!(parse("≦ x").unwrap_err().contains("数"));
        assert!(parse("≠").is_err());
    }

    /// LotScope と突き合わせた作り物の表の条件も、字にして読み直すと同じ条件。
    #[test]
    fn every_condition_survives_the_text() {
        let v: Value = serde_json::from_str(include_str!("cases.json")).unwrap();
        let mut n = 0;
        for case in v.as_array().unwrap() {
            let t: super::super::Table = serde_json::from_value(case["t"].clone()).unwrap();
            let Ok(t) = t.clean() else { continue };
            for tests in t.rows.iter().flat_map(|r| r.when.values()) {
                let back = parse(&show(tests)).unwrap();
                assert!(back.len() == tests.len() && back.iter().zip(tests).all(|(a, b)| alike(a, b)), "{:?} → {}", tests, show(tests));
                n += 1;
            }
        }
        assert!(n > 50, "{n}");
    }
}
