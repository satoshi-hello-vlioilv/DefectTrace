//! 改良案の評価関数（採点の記録 `program/tools/proposals/*.json` の合計と判定）。`cargo xtask score <採点.json>`。
//! 決め方は CLAUDE.md の「改良するときは、別のエージェントが現物を撮って採点し、合格点以上の案に決める」。
//!
//! 採点は、案を作った者ではない別のエージェントが付ける。採点する者は自分で画面を撮り（desktop/ui/examples/shoot.rs。案ごとに作業ツリーの枝で撮る）、
//! 画像を直接見てから付ける（画面に出ない改良は、動かして測った数を見てから）。採点のファイル（JSON）:
//!
//! ```text
//! {"title": "…", "rule": "2026-10-17", "evaluator": "だれが・どう撮って採点したか",
//!  "rounds": [
//!   {"name": "1 回目", "images": "撮った画像のフォルダ",
//!    "self_check": "案を作った者が、採点に渡す前に自分で画像を見て確かめたこと（直した所）",
//!    "proposals": {"A 案の名前": {"score": {"order": 8, …（11 項目。0〜10）},
//!                                  "minus": [{"kind": "cut", "where": "どの画像のどこで"}],
//!                                  "seen": "画像で見えたこと（良い所・悪い所）"}, …},
//!    "baseline": {"今": {同じ形}}},
//!   {"name": "2 回目", …}],
//!  "built": {"name": "作った後", "images": "…", "result": {同じ形}}}
//! ```
//!
//! - "baseline" は比べるための今の画面（案ではないので順位に入れない。どれだけ良くなるかを見る）。
//! - "built" は、決めた案を作った後の本物の画面を、同じ物差しで採点した結果（作る前の画像の再現と本物の差を見る）。
//! - "applies": "決めた採点のファイル名" … ほかの比較で決めた形を、別の画面にそろえて当てただけのとき（案出しの回は持たず、
//!   "rounds" は空）。決めたファイルの判定を引き、"baseline"（今）と "built"（作った後）だけを同じ物差しで採点する。
//!
//! 点の付け方: 100 点満点の加点（4 分類・11 項目を 0〜10 で付け、重みを掛けて足す）から、減点（見つけた数だけ引く）を引く。
//! 決め方: 1 回の案は 5 案以上。1 位が合格点以上なら 1 位に決める（同じ点なら、重い分類の点が高い方）。
//! 合格点は回によらず 80 点（利用者が決めた。2026-10-17。"rule": "2026-10-17"）。案を作った者は、採点に渡す前に自分で画像を見て確かめ、
//! 確かめたことを回の "self_check" に書く（無ければ判定しない）。"rule" が無いファイルは受け付けない（決まりの日付を書く）。
//! 合格点に届かなければ決めず、案出しからやり直す（前の回で効いた所は持ち越してよいが、新しい案を 3 案以上入れる）。
//! 3 回やり直しても届かなければ、いちばん高い案に決め、足りない点とその理由を利用者に伝える。
//!
//! 版 5.0.0 までは Python の `program/tools/ui_score.py` だった。出す字は同じ（33 の記録で突き合わせた）。

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::Value;
use std::fmt::Write as _;
use std::path::Path;

/// 加点（4 分類・11 項目。重みの合計 100）。並びは重い分類の順（同じ点のとき、前の分類の点が高い方を上にする）
const CRITERIA: [(&str, &str, u32); 11] = [
    ("わかりやすさ", "order", 8),
    ("わかりやすさ", "chunk", 8),
    ("わかりやすさ", "hierarchy", 8),
    ("わかりやすさ", "visual", 8),
    ("使いやすさ", "steps", 10),
    ("使いやすさ", "effortless", 10),
    ("使いやすさ", "intuitive", 10),
    ("統一感", "form", 10),
    ("統一感", "place", 10),
    ("美しさ", "layout", 9),
    ("美しさ", "tone", 9),
];
const GROUPS: [&str; 4] = ["わかりやすさ", "使いやすさ", "統一感", "美しさ"];

/// 減点（1 か所ごとに引く）。どの画像のどこで見たかを "where" に書く
const DEDUCTIONS: [(&str, &str, u32); 9] = [
    ("lost", "機能が消える・届かなくなる", 10),
    ("cut", "見切れ・はみ出し（字・ボタンが切れる、枠から出る）", 5),
    ("overlap", "重なり（部品・字が被る）", 5),
    ("wrap", "想定外の折り返し（1 段のはずが 2 段、ボタンの字が折れる）", 3),
    ("unreadable", "読みにくい字（11px 未満・コントラスト 4.5 未満の本文）", 3),
    ("scroll", "要らないスクロール（横に送る・二重のスクロール）", 3),
    ("hidden_state", "状態が見えない（何が効いているか・待っているか）", 3),
    ("more_steps", "前より手が増える（1 手ごと）", 2),
    ("color_only", "色だけで区別している", 2),
];

/// 決まりの名前ごとの、決めてよい点の下限（回ごと。最後の値が以降も続く）と、採点に渡す前の自分の確かめが要るか
struct Rule {
    pass: &'static [u32],
    self_check: bool,
}
const RULES: [(&str, Rule); 1] = [("2026-10-17", Rule { pass: &[80], self_check: true })];
const MIN_PROPOSALS: usize = 5;
const MIN_NEW: usize = 3;
const MAX_ROUNDS: usize = 3;

/// 書いた順を保つ名前つきの並び（案・今の画面は、ファイルに書いた順で出す。serde_json の Map は名前の順に並べ替えるため）
#[derive(Default)]
struct Named(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Named {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Named;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("名前つきの並び（JSON の {…}）")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Named, A::Error> {
                let mut v = vec![];
                while let Some(kv) = m.next_entry::<String, Value>()? {
                    v.push(kv);
                }
                Ok(Named(v))
            }
        }
        d.deserialize_map(V)
    }
}

#[derive(Deserialize)]
struct Round {
    name: String,
    #[serde(default)]
    images: Option<String>,
    #[serde(default)]
    self_check: Option<Value>,
    proposals: Named,
    #[serde(default)]
    baseline: Named,
}

#[derive(Deserialize)]
struct Built {
    #[serde(default)]
    name: String,
    #[serde(default)]
    result: Option<Value>,
}

#[derive(Deserialize)]
struct Record {
    title: String,
    #[serde(default)]
    rule: Option<String>,
    #[serde(default)]
    evaluator: Option<String>,
    #[serde(default)]
    applies: Option<String>,
    #[serde(default)]
    rounds: Vec<Round>,
    #[serde(default)]
    baseline: Named,
    #[serde(default)]
    built: Option<Built>,
}

type R<T> = Result<T, String>;

/// 小数 1 桁に丸める（表に出す点と、合格点との比べに同じ値を使う）
fn round1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

fn score_of(e: &Value, key: &str) -> Option<f64> {
    e["score"][key].as_f64()
}

/// 加点（100 点満点）
fn plus(e: &Value) -> R<f64> {
    let missing: Vec<&str> = CRITERIA.iter().map(|c| c.1).filter(|k| score_of(e, k).is_none()).collect();
    if !missing.is_empty() || !CRITERIA.iter().all(|c| score_of(e, c.1).is_some_and(|v| (0.0..=10.0).contains(&v))) {
        return Err(format!("加点は {} 項目を 0〜10 で（足りない: {missing:?}）: {}", CRITERIA.len(), e["score"]));
    }
    Ok(py_sum(CRITERIA.iter().map(|&(_, k, w)| w as f64 * score_of(e, k).unwrap_or(0.0) / 10.0)))
}

/// Python（3.12 から）の sum() と同じ足し方（補正付き〈Neumaier〉）。素朴に足すと最後の 1 ビットが違い、同じ点の並べ方が変わる
fn py_sum(xs: impl Iterator<Item = f64>) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for x in xs {
        let t = s + x;
        c += if s.abs() >= x.abs() { (s - t) + x } else { (x - t) + s };
        s = t;
    }
    if c != 0.0 && c.is_finite() {
        s + c
    } else {
        s
    }
}

fn deduction(kind: &str) -> Option<&'static (&'static str, &'static str, u32)> {
    DEDUCTIONS.iter().find(|d| d.0 == kind)
}

/// 減点（見つけた所ごと）
fn minus(e: &Value) -> R<f64> {
    let mut total = 0;
    for m in e["minus"].as_array().into_iter().flatten() {
        let kind = m["kind"].as_str().unwrap_or("");
        let Some(d) = deduction(kind) else {
            let all: Vec<&str> = DEDUCTIONS.iter().map(|d| d.0).collect();
            return Err(format!("減点の種類が無い: {kind}（{} のどれか）", all.join("・")));
        };
        if m["where"].as_str().is_none_or(str::is_empty) {
            return Err(format!("減点「{}」に、どの画像のどこで見たか（where）が無い", d.1));
        }
        total += d.2;
    }
    Ok(total as f64)
}

/// 加点 − 減点（0〜100 点）
fn total(e: &Value) -> R<f64> {
    Ok(round1((plus(e)? - minus(e)?).max(0.0)))
}

/// 分類ごとの加点（重い分類の順）。同じ点のときの並べ替えに使う
fn group_points(e: &Value) -> Vec<f64> {
    GROUPS
        .iter()
        .map(|g| py_sum(CRITERIA.iter().filter(|c| c.0 == *g).map(|&(_, k, w)| w as f64 * score_of(e, k).unwrap_or(0.0) / 10.0)))
        .collect()
}

/// (合計, 名前, 案) の並び
type Ranked = Vec<(f64, String, Value)>;

/// (合計, 名前, 案) を高い順に（同じ点なら、重い分類の点が高い方。それも同じなら名前の順）
fn rank(ps: &Named) -> R<Ranked> {
    let mut rows = ps.0.iter().map(|(n, e)| Ok((total(e)?, n.clone(), e.clone()))).collect::<R<Vec<_>>>()?;
    rows.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| {
                let (ga, gb) = (group_points(&a.2), group_points(&b.2));
                gb.iter().zip(&ga).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.1.cmp(&b.1))
    });
    Ok(rows)
}

fn rule_of(d: &Record) -> R<&'static Rule> {
    let name = d.rule.as_deref().unwrap_or("None");
    RULES.iter().find(|r| r.0 == name).map(|r| &r.1).ok_or_else(|| {
        let all: Vec<&str> = RULES.iter().map(|r| r.0).collect();
        format!("決まりの名前が無い: {name}（{} のどれか）", all.join("・"))
    })
}

/// i 回目（0 から）の合格点
fn pass_mark(i: usize, rule: &Rule) -> u32 {
    rule.pass[i.min(rule.pass.len() - 1)]
}

/// 回の組み方が決まりどおりか（違えば理由の文）。before: 前の回までに出た案の名前
fn check_round(i: usize, rnd: &Round, before: &[String], rule: &Rule) -> Option<String> {
    let ps = &rnd.proposals.0;
    if ps.len() < MIN_PROPOSALS {
        return Some(format!("案は {MIN_PROPOSALS} 案以上（いま {} 案）", ps.len()));
    }
    let blind: Vec<&str> = ps.iter().filter(|(_, e)| e["seen"].as_str().is_none_or(str::is_empty)).map(|(n, _)| n.as_str()).collect();
    if !blind.is_empty() {
        return Some(format!("画像で見えたこと（seen）が無い案: {}", blind.join("・")));
    }
    if rule.self_check && text(rnd.self_check.as_ref()).trim().is_empty() {
        return Some("採点に渡す前に、案を作った者が自分で画像を見て確かめたこと（self_check）が無い".into());
    }
    let new = ps.iter().filter(|(n, _)| !before.contains(n)).count();
    if i > 0 && new < MIN_NEW {
        return Some(format!("やり直しの回は、案出しからやり直す（新しい案を {MIN_NEW} 案以上。いま {new} 案）"));
    }
    None
}

/// 文字の値（文字でなければ JSON の字）
fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}

#[derive(Debug, PartialEq)]
enum Kind {
    Pick,
    PickShort,
    Again,
}

/// 回を順に判定する。
fn decide(d: &Record) -> R<(Kind, String, Ranked)> {
    if d.evaluator.as_deref().is_none_or(str::is_empty) {
        return Err("採点した者（evaluator）が無い。採点は、案を作った者ではない別のエージェントが、自分で撮った画像を見て付ける".into());
    }
    if d.rounds.len() > MAX_ROUNDS {
        return Err(format!("回は {MAX_ROUNDS} 回まで（{MAX_ROUNDS} 回目で必ず決める。いま {} 回）", d.rounds.len()));
    }
    let rule = rule_of(d)?;
    let mut before: Vec<String> = vec![];
    let mut rows = vec![];
    for (i, rnd) in d.rounds.iter().enumerate() {
        if let Some(p) = check_round(i, rnd, &before, rule) {
            return Err(format!("{}: {p}", rnd.name));
        }
        rows = rank(&rnd.proposals)?;
        if rows[0].0 >= pass_mark(i, rule) as f64 {
            if i < d.rounds.len() - 1 {
                return Err(format!("{} で {} 点に届いて決まっているのに、後の回がある", rnd.name, pass_mark(i, rule)));
            }
            let who = rows[0].1.clone();
            return Ok((Kind::Pick, who, rows));
        }
        if i == MAX_ROUNDS - 1 {
            let who = rows[0].1.clone();
            return Ok((Kind::PickShort, who, rows));
        }
        before.extend(rnd.proposals.0.iter().map(|(n, _)| n.clone()));
    }
    let who = rows.first().map(|r| r.1.clone()).ok_or("回が無い")?;
    Ok((Kind::Again, who, rows))
}

/// 1 案の点の内訳（分類ごとの加点と減点）
fn describe(e: &Value) -> String {
    let parts: Vec<String> = GROUPS.iter().zip(group_points(e)).map(|(g, p)| format!("{g} {p:.1}")).collect();
    let cuts: Vec<String> = e["minus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let d = deduction(m["kind"].as_str()?)?;
            Some(format!("{} −{}（{}）", d.1.split('（').next().unwrap_or(d.1), d.2, m["where"].as_str().unwrap_or("")))
        })
        .collect();
    let mut s = parts.join("・");
    if !cuts.is_empty() {
        let _ = write!(s, "／減点: {}", cuts.join("、"));
    }
    s
}

fn line_of(out: &mut String, name: &str, e: &Value, bracket: bool) -> R<()> {
    let n = if bracket { format!("（{name}）") } else { name.to_string() };
    let _ = writeln!(out, "  {n}\n      {:5.1} 点  {}\n      見えたこと: {}", total(e)?, describe(e), e["seen"].as_str().unwrap_or(""));
    Ok(())
}

fn built_line(out: &mut String, b: &Built) -> R<f64> {
    let r = b.result.as_ref().ok_or("作った後（built）の result が無い")?;
    let t = total(r)?;
    let _ = writeln!(
        out,
        "== {}（作った後の本物の画面）  {t:.1} 点  {}\n      見えたこと: {}",
        b.name,
        describe(r),
        r["seen"].as_str().unwrap_or("")
    );
    Ok(t)
}

/// 採点のファイルの報告（出す字）。合否は字で出す（決めるのは読む者。終了コードは読めたかだけ）。
pub fn report(path: &Path) -> R<String> {
    let d = read(path)?;
    let mut out = format!("# {}\n", d.title);
    if let Some(src) = &d.applies {
        return report_applied(path, &d, src, out);
    }
    let (kind, who, rows) = decide(&d)?;
    let rule = rule_of(&d)?;
    let _ = writeln!(out, "採点: {}", d.evaluator.as_deref().unwrap_or(""));
    let marks = rule.pass;
    let when = if marks.len() == 1 {
        format!("回によらず {}", marks[0])
    } else {
        let each: Vec<String> = marks.iter().enumerate().map(|(i, p)| format!("{} 回目 {p}", i + 1)).collect();
        format!("{} 点（以降も {}）", each.join("・"), marks[marks.len() - 1])
    };
    let _ = writeln!(
        out,
        "決めてよい点 {when} 点・1 回 {MIN_PROPOSALS} 案以上・{MAX_ROUNDS} 回まで{}",
        if rule.self_check { "・渡す前に自分で画像を確かめる" } else { "（前の決まり）" }
    );
    let mark = pass_mark(d.rounds.len().saturating_sub(1), rule);
    for rnd in &d.rounds {
        let _ = writeln!(
            out,
            "== {}（{} 案）{}",
            rnd.name,
            rnd.proposals.0.len(),
            rnd.images.as_deref().filter(|s| !s.is_empty()).map(|s| format!("  画像: {s}")).unwrap_or_default()
        );
        let sc = text(rnd.self_check.as_ref());
        if !sc.is_empty() {
            let _ = writeln!(out, "  渡す前の自分の確かめ: {sc}");
        }
        for (_, name, e) in rank(&rnd.proposals)? {
            line_of(&mut out, &name, &e, false)?;
        }
        for (name, e) in &rnd.baseline.0 {
            line_of(&mut out, name, e, true)?;
        }
    }
    let top = rows[0].0;
    match kind {
        Kind::Pick => {
            let _ = writeln!(out, "→ 選ぶ: {who}（{top:.1} 点）");
        }
        Kind::PickShort => {
            let _ = writeln!(
                out,
                "→ {MAX_ROUNDS} 回で合格点 {mark} 点に届かなかった。いちばん高い {who}（{top:.1} 点）に決め、足りない {:.1} 点とその理由（減点・低い項目）を利用者に伝える",
                mark as f64 - top
            );
        }
        Kind::Again => {
            let _ = writeln!(
                out,
                "→ まだ選ばない（1 位 {top:.1} 点 < この回の合格点 {mark} 点。次の回は {} 点）。低い項目と減点を見直し、案出しからやり直す（{MIN_PROPOSALS} 案以上・新しい案 {MIN_NEW} 案以上）。採点はまた別のエージェントが、撮り直した画像で付ける",
                pass_mark(d.rounds.len(), rule)
            );
        }
    }
    if let Some(b) = &d.built {
        let t = built_line(&mut out, b)?;
        let ok = t >= mark as f64;
        let _ = writeln!(
            out,
            "→ 作った後も {}",
            if ok {
                format!("{mark} 点以上（決めた回の合格点）")
            } else {
                format!("{mark} 点（決めた回の合格点）に届かない。減点の所を直して撮り直し、採点し直す")
            }
        );
    }
    Ok(out)
}

fn read(path: &Path) -> R<Record> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("読めません（{}）: {e}", path.display()))?;
    serde_json::from_str(&s).map_err(|e| format!("採点のファイルの形が違います（{}）: {e}", path.display()))
}

/// ほかの比較で決めた形を当てた記録: 決めたファイルの判定を引き、今と作った後だけを採点する
fn report_applied(path: &Path, d: &Record, src: &str, mut out: String) -> R<String> {
    if d.evaluator.as_deref().is_none_or(str::is_empty) {
        return Err("採点した者（evaluator）が無い".into());
    }
    let from = path.parent().unwrap_or(Path::new(".")).join(src);
    let (kind, who, rows) = decide(&read(&from)?)?;
    if kind == Kind::Again {
        return Err(format!("{src} はまだ決まっていない（出し直す）"));
    }
    let _ = writeln!(out, "採点: {}\n当てた形: {src} で決めた {who}（{:.1} 点）", d.evaluator.as_deref().unwrap_or(""), rows[0].0);
    let rule = rule_of(d)?;
    let mark = rule.pass[rule.pass.len() - 1];
    for (name, e) in &d.baseline.0 {
        line_of(&mut out, name, e, true)?;
    }
    let b = d.built.as_ref().ok_or("作った後（built）が無い")?;
    let t = built_line(&mut out, b)?;
    let ok = t >= mark as f64;
    let _ = writeln!(
        out,
        "→ 作った後も {}",
        if ok {
            format!("{mark} 点以上")
        } else {
            format!("{mark} 点に届かない。減点の所を直して撮り直し、採点し直す")
        }
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_like_the_table() {
        assert_eq!(round1(79.95), 80.0);
        assert_eq!(round1(82.04), 82.0);
        let e = serde_json::json!({"score": {"order": 8, "chunk": 8, "hierarchy": 7, "visual": 9, "steps": 8, "effortless": 8,
            "intuitive": 8, "form": 9, "place": 9, "layout": 8, "tone": 8}, "minus": [{"kind": "cut", "where": "lot-1280 の木"}]});
        assert_eq!(plus(&e).unwrap(), 82.0);
        assert_eq!(total(&e).unwrap(), 77.0);
        assert_eq!(group_points(&e), vec![25.6, 24.0, 18.0, 14.4]);
        assert!(describe(&e).ends_with("／減点: 見切れ・はみ出し −5（lot-1280 の木）"));
    }

    #[test]
    fn refuses_missing_items_and_places() {
        assert!(plus(&serde_json::json!({"score": {"order": 8}})).is_err());
        assert!(minus(&serde_json::json!({"minus": [{"kind": "cut"}]})).is_err());
        assert!(minus(&serde_json::json!({"minus": [{"kind": "nope", "where": "x"}]})).is_err());
    }

    #[test]
    fn every_record_in_the_repository_is_read() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../program/tools/proposals");
        let mut n = 0;
        for f in std::fs::read_dir(&dir).unwrap().flatten() {
            if f.path().extension().is_some_and(|x| x == "json") {
                report(&f.path()).unwrap_or_else(|e| panic!("{}: {e}", f.path().display()));
                n += 1;
            }
        }
        assert!(n > 0);
    }
}
