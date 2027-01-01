//! 巻姿: 巻き終わったコイルを次の設備にかけるとき、水平に回すか（OS と DS が入れ替わるか）。転写計算の「側」が使う。
//!
//! 利用者が現場の巻き方と合うことを確かめた決まり（2027-01-01）:
//! 1. 前工程の巻姿: そのまま上から出すと、操作側から見て板が右へ出るか左へ出るか（上巻き・← と 下巻き・→ が右）
//! 2. 次の設備が要る巻姿: 上出し・→ と 下出し・← が右。1 と違えば、コイルを水平に 180° 回してかける
//! 3. 回してかけると OS と DS が入れ替わる（前工程までの入れ替わりに重ねる）
//!
//! 焼鈍は無い設備として飛ばし、その前の工程の巻姿を次の設備が受け取る（飛ばすのは、工程をたどる側）。
//! 立体で追った答えとの突き合わせは tests/lotscope_calc.rs。LotScope の calc.rs も同じ決まり（版 3.224.0）。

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
}
