//! 巻姿: 巻き終わったコイルを次の設備にかけるとき、水平に回すか（OS と DS が入れ替わるか）。転写計算の「側」が使う。
//!
//! 利用者が現場の巻き方と合うことを確かめた決まり（2027-01-01）:
//! 1. 前工程の巻姿: そのまま上から出すと、操作側から見て板が右へ出るか左へ出るか（上巻き・← と 下巻き・→ が右）
//! 2. 次の設備が要る巻姿: 上出し・→ と 下出し・← が右。1 と違えば、コイルを水平に 180° 回してかける
//! 3. 回してかけると OS と DS が入れ替わる（前工程までの入れ替わりに重ねる）
//!
//! 焼鈍は無い設備として飛ばし、その前の工程の巻姿を次の設備が受け取る（飛ばすのは、工程をたどる側）。
//! 立体で追った答えとの突き合わせは tests/lotscope_calc.rs。LotScope の calc.rs も同じ決まり（版 3.224.0）。

use crate::masters::{norm, strip, text, Masters};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 上（上巻き・上出し）か。上・下でなければ None
fn upper(v: &str) -> Option<bool> {
    ["下", "上"].iter().position(|x| *x == v).map(|i| i == 1)
}

/// ライン方向が右（→）か。← と → でなければ None（「-」は向きが無い）
fn rightward(v: &str) -> Option<bool> {
    ["←", "→"].iter().position(|x| *x == v).map(|i| i == 1)
}

/// 巻き終わったコイルの巻姿: そのまま上から出すと、板が右へ出るか（巻取方向かライン方向が分からなければ None）
pub fn coil(rewind: &str, line: &str) -> Option<bool> {
    Some(upper(rewind)? != rightward(line)?)
}

/// 巻姿 have のコイルを、巻出し unwind・ライン方向 line の設備に、水平に回してかけるか（分からなければ None）
pub fn turned(have: Option<bool>, unwind: &str, line: &str) -> Option<bool> {
    Some(have? != (upper(unwind)? == rightward(line)?))
}

/// 設備 1 台のかけ方（設備マスタの巻取方向・ライン方向と、巻出しの向き）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// 設備マスタの名前（同じ設備かは、これで見る）
    pub eq: String,
    pub unwind: String,
    /// 巻出しを人が確かめた（false は、設備マスタに無いので仮に「上」とした）
    #[serde(default)]
    pub sure: bool,
    pub rewind: String,
    pub line: String,
    /// 焼鈍（無い設備として数える）
    pub anneal: bool,
}

impl Line {
    /// 巻き替えない設備（巻取もライン方向も「-」。検査場など）。巻姿はそのまま次へ渡る
    pub fn still(&self) -> bool {
        self.rewind == "-" && self.line == "-"
    }
}

/// 2 つの設備の間で、板の置かれ方がどう変わったか
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pose {
    /// OS と DS が入れ替わる
    pub turned: bool,
    /// 上の面が入れ替わる
    pub flipped: bool,
}

/// 置かれ方を決められない理由
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Why {
    /// その設備の作業が実績に無い
    NoWork(String),
    /// 設備マスタに、巻取方向・ライン方向が無い
    NoRule(String),
    /// 巻いて渡さない設備（切板など）の後は、向きを追えない
    NoCoil(String),
    /// 板をラインに通さない設備（焼鈍・検査場）なので、位置が無い
    NoStrip(String),
}

impl Why {
    pub fn text(&self) -> String {
        match self {
            Why::NoWork(e) => format!("{e} の作業が実績にありません"),
            Why::NoRule(e) => format!("{e} の巻取方向・ライン方向が設備マスタにありません"),
            Why::NoCoil(e) => format!("{e} の後は巻いていないので、向きを追えません"),
            Why::NoStrip(e) => format!("{e} は板をラインに通さないので、位置がありません"),
        }
    }
}

/// 通った設備の並び ops（名前・かけ方。時刻の順）の、from 番目にかけたときと to 番目にかけたときの違い（どちらが先でもよい）。
///
/// - OS/DS: 間の設備で、コイルを水平に回してかけた回数が奇数なら入れ替わる（`turned`）
/// - 上の面: 前の設備の巻取と、次の設備の巻出しが同じなら変わらず、違えば裏返る
pub fn between(ops: &[(&str, Option<&Line>)], from: usize, to: usize) -> Result<Pose, Why> {
    let name = |i: usize| ops[i].0.to_string();
    // 端の 2 つは、板をラインに通す設備でなければ位置が無い
    for i in [from, to] {
        let l = ops[i].1.ok_or_else(|| Why::NoRule(name(i)))?;
        if l.anneal || l.still() {
            return Err(Why::NoStrip(name(i)));
        }
        if upper(&l.unwind).is_none() || rightward(&l.line).is_none() {
            return Err(Why::NoRule(name(i)));
        }
    }
    let (a, b) = (from.min(to), from.max(to));
    let (mut pose, mut last) = (Pose::default(), a);
    for i in a + 1..=b {
        let l = ops[i].1.ok_or_else(|| Why::NoRule(name(i)))?;
        if l.anneal || l.still() {
            continue;
        }
        let Some(had) = ops[last].1 else { return Err(Why::NoRule(name(last))) };
        let Some(wound) = upper(&had.rewind) else {
            return Err(if had.rewind == "-" { Why::NoCoil(name(last)) } else { Why::NoRule(name(last)) });
        };
        let unwound = upper(&l.unwind).ok_or_else(|| Why::NoRule(name(i)))?;
        pose.turned ^= turned(coil(&had.rewind, &had.line), &l.unwind, &l.line).ok_or_else(|| Why::NoRule(name(i)))?;
        pose.flipped ^= wound != unwound;
        last = i;
    }
    Ok(pose)
}

/// ロットの履歴 ops（設備の名前・作業開始。時刻の順）の key 番目の作業と、検査したときとの違い。
/// inspected … 検査した設備・at … 検査の時刻（同じ設備を 2 度通っていれば、検査に近い方の作業で検査した）
pub fn since(ops: &[(&str, i64)], lines: &BTreeMap<String, Line>, inspected: &str, at: i64, key: usize) -> Result<Pose, Why> {
    let eq = |name: &str| lines.get(name).map_or(name.to_string(), |l| l.eq.clone());
    let here = eq(inspected);
    let near = (0..ops.len()).filter(|&i| eq(ops[i].0) == here).min_by_key(|&i| (ops[i].1 - at).abs());
    let all: Vec<(&str, Option<&Line>)> = ops.iter().map(|o| (o.0, lines.get(o.0))).collect();
    between(&all, key, near.ok_or_else(|| Why::NoWork(inspected.to_string()))?)
}

/// 設備の名前 → かけ方（名前は設備マスタの別名・形でも引く。マスタに無い設備は入らない）。
/// unwind … 巻出しの向きを直した設備（マスタの名前 → 上・下）。無ければ「上」とみなす
pub fn lines<'a>(names: impl IntoIterator<Item = &'a str>, m: &Masters, unwind: &Value) -> BTreeMap<String, Line> {
    let r = m.resolver();
    let of = |name: &str| {
        let Some(row) = r.resolve(name) else {
            // 焼鈍は、設備マスタに無くても名前で分かる（転写計算と同じ決まり）
            return norm(name).starts_with("AN").then(|| Line { eq: name.into(), anneal: true, ..Default::default() });
        };
        let t = |k: &str| strip(&text(row.get(k))).to_string();
        let eq = t("設備名");
        let u = unwind[&eq].as_str().filter(|u| upper(u).is_some());
        Some(Line {
            sure: u.is_some(),
            unwind: u.unwrap_or("上").to_string(),
            rewind: t("巻取方向"),
            line: t("ライン方向"),
            anneal: eq.starts_with("AN"),
            eq,
        })
    };
    names.into_iter().filter_map(|n| Some((n.to_string(), of(n)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirmed_table() {
        // 列: 上出し ←・上出し →・下出し ←・下出し →
        let needs = [("上", "←"), ("上", "→"), ("下", "←"), ("下", "→")];
        for (rewind, line, want) in [
            ("上", "←", [true, false, false, true]),
            ("下", "→", [true, false, false, true]),
            ("上", "→", [false, true, true, false]),
            ("下", "←", [false, true, true, false]),
        ] {
            let got = needs.map(|(u, l)| turned(coil(rewind, line), u, l).unwrap());
            assert_eq!(got, want, "{rewind}巻き {line}");
        }
        assert_eq!((coil("-", "←"), coil("上", "-")), (None, None));
        assert_eq!((turned(None, "上", "←"), turned(Some(true), "", "←")), (None, None), "分からないときは答えない");
    }

    fn l(unwind: &str, rewind: &str, line: &str) -> Line {
        Line { unwind: unwind.into(), rewind: rewind.into(), line: line.into(), ..Default::default() }
    }

    #[test]
    fn the_way_back_to_a_machine_is_counted() {
        // 利用者が確かめた例: HOT, L-1, L-3, ANF, TLV, LS4 の側は 0 0 1 1 0 0
        let an = Line { anneal: true, ..l("上", "-", "-") };
        let (down_l, down_r, up_l, up_r) = (l("上", "下", "←"), l("上", "下", "→"), l("上", "上", "←"), l("上", "上", "→"));
        let ops = [
            ("HOT", Some(&down_l)),
            ("L-1", Some(&down_l)),
            ("L-3", Some(&down_r)),
            ("ANF", Some(&an)),
            ("TLV", Some(&up_l)),
            ("LS4", Some(&up_r)),
        ];
        let side = [false, false, true, true, false, false];
        for a in [0, 1, 2, 4, 5] {
            for b in [0, 1, 2, 4, 5] {
                assert_eq!(between(&ops, a, b).unwrap().turned, side[a] != side[b], "{} → {}", ops[a].0, ops[b].0);
                assert_eq!(between(&ops, a, b), between(&ops, b, a));
            }
        }
        // 上の面: 下巻き → 上出しで裏返る（HOT→L-1→L-3→TLV の 3 回）。上巻き → 上出しは変わらない
        assert_eq!([1, 2, 4, 5].map(|b| between(&ops, 0, b).unwrap().flipped), [true, false, true, true]);
        assert_eq!(between(&ops, 5, 3), Err(Why::NoStrip("ANF".into())));
    }

    #[test]
    fn what_can_not_be_followed_is_told() {
        let (a, still, cut) = (l("上", "上", "←"), l("上", "-", "-"), l("上", "-", "←"));
        let ops =
            [("A", Some(&a)), ("KEN", Some(&still)), ("B", Some(&a)), ("X", None), ("C", Some(&a)), ("FS", Some(&cut)), ("D", Some(&a))];
        assert!(between(&ops, 0, 2).is_ok(), "巻き替えない設備は、巻姿をそのまま渡す");
        assert_eq!(between(&ops, 0, 4), Err(Why::NoRule("X".into())));
        assert!(between(&ops, 4, 5).is_ok(), "切板の設備にかけたときの向きまでは分かる");
        assert_eq!(between(&ops, 4, 6), Err(Why::NoCoil("FS".into())));
        assert_eq!(between(&ops, 1, 2), Err(Why::NoStrip("KEN".into())));
        // 巻出しの違いは、回すか（OS/DS）と上の面の両方に効く
        let d = l("下", "上", "←");
        assert_eq!(between(&[("A", Some(&a)), ("D", Some(&d))], 0, 1), Ok(Pose { turned: false, flipped: true }));
        assert_eq!(between(&[("A", Some(&a)), ("A", Some(&a))], 0, 1), Ok(Pose { turned: true, flipped: false }));
    }

    #[test]
    fn the_inspected_machine_is_found_in_the_history() {
        let m = Masters {
            equipment: serde_json::from_value(serde_json::json!([
                {"設備名": "L-3", "巻取方向": "下", "ライン方向": "→"}, {"設備名": "LS3", "巻取方向": "上", "ライン方向": "←", "同一工程": "スリット3"}
            ]))
            .unwrap(),
            ..Default::default()
        };
        let set = serde_json::json!({"LS3": "下", "L-3": "？"});
        let lines = lines(["L-3", "LS3", "スリット3", "無い", "ANF9"], &m, &set);
        assert!(lines["ANF9"].anneal);
        assert_eq!(
            (lines.len(), lines["スリット3"].eq.as_str(), lines["LS3"].unwind.as_str(), lines["L-3"].unwind.as_str()),
            (4, "LS3", "下", "上")
        );
        // LS3 を 2 度通った: 検査（時刻 50）は 2 度目。1 度目の下巻き〈上巻きは裏返る〉を挟むかで答えが変わる
        let ops = [("L-3", 10), ("スリット3", 30), ("スリット3", 49)];
        let all: Vec<(&str, Option<&Line>)> = ops.iter().map(|o| (o.0, lines.get(o.0))).collect();
        assert_eq!(since(&ops, &lines, "LS3", 50, 0), between(&all, 0, 2));
        assert_eq!(since(&ops, &lines, "LS3", 31, 0), between(&all, 0, 1));
        assert_ne!(between(&all, 0, 1), between(&all, 0, 2));
        assert_eq!(since(&ops[..1], &lines, "LS3", 50, 0), Err(Why::NoWork("LS3".into())));
    }
}
