//! num-format.js と同じ答えになるか。js-answers.json は版 4.14 の lotscope/num-format.js に同じ書式・値を渡した答え
//! （作り方: node で num-format.js を読み、format・check の答えを書き出した。画面が使うのは text・check だけ）。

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
fn checks_match() {
    for r in answers()["check"].as_array().unwrap() {
        let want: Vec<String> = serde_json::from_value(r[1].clone()).unwrap();
        assert_eq!(check(r[0].as_str().unwrap()), want, "{r}");
    }
}
