//! num-format.js と同じ答えになるか。js-answers.json は版 4.14 の lotscope/num-format.js に同じ書式・値を渡した答え
//! （作り方: node で num-format.js を読み、format・check・hasLiteral・build・expr の答えを書き出した）。

use super::*;
use serde_json::Value;

fn answers() -> Value {
    serde_json::from_str(include_str!("js-answers.json")).unwrap()
}

#[test]
fn numbers_are_written_like_num_format_js() {
    let a = answers();
    let mut bad = vec![];
    for r in a["fmt"].as_array().unwrap() {
        let (code, v) = (r[0].as_str().unwrap(), r[1].as_f64().unwrap());
        let got = format(Some(v), code);
        if got.text != r[2].as_str().unwrap() || got.color != r[3].as_str().unwrap() {
            bad.push(format!("{code:?} {v}: {:?} / JS {:?} {:?}", got, r[2], r[3]));
        }
    }
    assert!(bad.is_empty(), "{} 件違う:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn text_values_use_the_text_section() {
    for r in answers()["text"].as_array().unwrap() {
        let got = format_text(r[1].as_str().unwrap(), r[0].as_str().unwrap());
        assert_eq!((got.text.as_str(), got.color.as_str()), (r[2].as_str().unwrap(), r[3].as_str().unwrap()), "{r}");
    }
    assert_eq!(format(None, "0.00"), Formatted::default());
}

#[test]
fn checks_and_literals_match() {
    let a = answers();
    for r in a["check"].as_array().unwrap() {
        let want: Vec<String> = serde_json::from_value(r[1].clone()).unwrap();
        assert_eq!(check(r[0].as_str().unwrap()), want, "{r}");
    }
    for r in a["lit"].as_array().unwrap() {
        assert_eq!(has_literal(r[0].as_str().unwrap()), r[1].as_bool().unwrap(), "{r}");
    }
}

#[test]
fn picks_build_the_same_codes() {
    for r in answers()["build"].as_array().unwrap() {
        let u = &r[0];
        let s = |k: &str| u[k].as_str().map(str::to_string);
        let ui = Ui {
            cat: s("cat").unwrap_or_default(),
            dec: u["dec"].as_i64().unwrap_or(0) as i32,
            sep: u["sep"].as_bool(),
            neg: s("neg").unwrap_or_default(),
            pre: s("pre"),
            suf: s("suf").unwrap_or_default(),
            code: s("code").unwrap_or_default(),
        };
        assert_eq!(build(&ui), r[1].as_str().unwrap(), "{r}");
    }
}

#[test]
fn expressions_read_and_compute_the_same() {
    for r in answers()["expr"].as_array().unwrap() {
        let e = expr(r[0].as_str().unwrap());
        assert_eq!(e.error, r[1].as_str().unwrap(), "{r}");
        assert_eq!(e.text, r[2].as_str().unwrap(), "{r}");
        match r[3].as_array() {
            None => assert!(!e.ok(), "{r}"),
            Some(want) => {
                for (x, w) in [2.0, -3.0, 0.5].iter().zip(want) {
                    let got = e.eval(*x);
                    match w.as_f64() {
                        Some(w) => assert!(got.is_some_and(|g| (g - w).abs() < 1e-12), "{r}: {got:?}"),
                        None => assert!(got.is_none(), "{r}: {got:?}"),
                    }
                }
            }
        }
    }
}
