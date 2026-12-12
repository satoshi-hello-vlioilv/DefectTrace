//! 式ビルダー（版 4.14 の lotscope/formula-builder.js の組み立て。式の書き方に慣れていない人のための、組み立てて作る入口）。
//!
//! 作り方の窓の「式を書く」の「部品から作る」で、文のように選んで組み立て、「式にする」で式の欄へ入れる。
//! 組み立てた物は式の字（formula.rs の書き方）に変えるだけで、式の決まりは増やさない（計算・確かめは formula.rs の 1 か所）。
//! 条件で分ける式は、同じ窓の「組み立てる」（表示ルールと同じ組み立て）で作るので、ここでは出さない。

/// 組み立ての形（名前・言葉・説明）。
pub const KINDS: [(&str, &str, &str); 7] = [
    ("calc", "計算する", "列や数を ＋ − × ÷ でつなぎます（例: 重量 ÷ 板幅）"),
    ("join", "文字をつなぐ", "列や文字を、区切りを挟んでつなぎます（例: 合金-調質）"),
    ("cut", "文字を取り出す", "左から・右から・途中から、何文字かを取り出します"),
    ("fill", "空なら別の値", "空欄のときだけ、別の列や文字を出します"),
    ("round", "数を丸める", "小数の桁を決めて四捨五入します"),
    ("count", "文字を数える", "文字数・ある字が何回出てくるか・バイト数（全角 2・半角 1）を数えます"),
    ("span", "時間の差", "2 つの日時の差を、分・時間・日で出します（例: 作業開始から作業終了までの分）"),
];
pub const OPS: [(&str, &str); 4] = [("+", "＋"), ("-", "−"), ("*", "×"), ("/", "÷")];
pub const CUTS: [(&str, &str); 3] = [("left", "左から"), ("right", "右から"), ("mid", "途中（何文字目から）")];
pub const COUNTS: [(&str, &str); 3] = [("len", "の文字数"), ("count", "の中の字の数"), ("lenb", "のバイト数")];
pub const SPANS: [(&str, &str); 3] = [("m", "分"), ("h", "時間"), ("d", "日")];

/// 項（列か、打った値）。calc の 2 つ目からは前とのつなぎ（op）を持つ。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Term {
    pub col: Option<String>,
    pub val: String,
    pub op: String,
}

impl Term {
    pub fn col(c: &str) -> Term {
        Term { col: Some(c.into()), ..Default::default() }
    }
    pub fn val(v: &str) -> Term {
        Term { val: v.into(), ..Default::default() }
    }
}

/// 組み立て（形ごとに使う欄だけを見る）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    pub kind: String,
    pub terms: Vec<Term>,
    pub decimals: String,
    pub sep: String,
    pub from: Term,
    pub how: String,
    pub count: String,
    pub start: String,
    pub alt: Term,
    pub what: Term,
    pub to: Term,
    pub unit: String,
}

/// 文字 → 式の文字の書き方（' を含めば "…"、両方を含めば ' の所で分けて concat でつなぐ）。
fn quote(v: &str) -> String {
    if !v.contains('\'') {
        return format!("'{v}'");
    }
    if !v.contains('"') {
        return format!("\"{v}\"");
    }
    format!("concat({})", v.split('\'').map(|x| format!("'{x}'")).collect::<Vec<_>>().join(", \"'\", "))
}

fn is_num(v: &str) -> bool {
    // ^-?\d+(\.\d+)?$
    let t = v.strip_prefix('-').unwrap_or(v);
    let (a, b) = t.split_once('.').map(|(a, b)| (a, Some(b))).unwrap_or((t, None));
    !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.is_none_or(|b| !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()))
}

/// 項 → 式の字。列は [名前]。値は数に読めれば数、ほかは文字。
pub fn term(t: &Term) -> String {
    if let Some(c) = &t.col {
        return format!("[{c}]");
    }
    let v = t.val.trim();
    if !v.is_empty() && is_num(v) {
        return v.to_string();
    }
    quote(&t.val)
}

fn int_of(s: &str) -> i64 {
    s.trim().parse::<f64>().map(|x| x as i64).unwrap_or(0)
}

/// 組み立て → 式の字（足りなければ空）。
pub fn build(s: &Spec) -> String {
    match s.kind.as_str() {
        "calc" => {
            if s.terms.is_empty() {
                return String::new();
            }
            let body: String = s
                .terms
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let op = if OPS.iter().any(|o| o.0 == t.op) { t.op.as_str() } else { "+" };
                    if i > 0 {
                        format!(" {op} {}", term(t))
                    } else {
                        term(t)
                    }
                })
                .collect();
            if s.decimals.is_empty() {
                body
            } else {
                format!("round({body}, {})", int_of(&s.decimals).clamp(0, 8))
            }
        }
        "join" => {
            if s.terms.is_empty() {
                return String::new();
            }
            let parts: Vec<String> = if s.sep.is_empty() {
                s.terms.iter().map(term).collect()
            } else {
                s.terms
                    .iter()
                    .enumerate()
                    .flat_map(|(i, t)| if i > 0 { vec![term(&Term::val(&s.sep)), term(t)] } else { vec![term(t)] })
                    .collect()
            };
            if parts.len() == 1 {
                format!("text({})", parts[0])
            } else {
                format!("concat({})", parts.join(", "))
            }
        }
        "cut" => {
            let (x, n) = (term(&s.from), int_of(&s.count).max(0));
            match s.how.as_str() {
                "right" => format!("right({x}, {n})"),
                "mid" => format!("mid({x}, {}, {n})", int_of(&s.start).max(1)),
                _ => format!("left({x}, {n})"),
            }
        }
        "fill" => format!("coalesce({}, {})", term(&s.from), term(&s.alt)),
        "round" => format!("round({}, {})", term(&s.from), int_of(&s.decimals).clamp(0, 8)),
        "count" => match s.how.as_str() {
            "count" => format!("count({}, {})", term(&s.from), term(&s.what)),
            "lenb" => format!("lenb({})", term(&s.from)),
            _ => format!("len({})", term(&s.from)),
        },
        "span" => {
            let u = if SPANS.iter().any(|x| x.0 == s.unit) { s.unit.as_str() } else { "m" };
            format!("datediff({}, {}, '{u}')", term(&s.from), term(&s.to))
        }
        _ => String::new(),
    }
}

/// 形ごとの最初の組み立て（列は 1 つ目・2 つ目の列で埋める＝何も選ばなくても式の形が見える）。
pub fn blank(kind: &str, cols: &[String]) -> Spec {
    let a = Term::col(cols.first().map(String::as_str).unwrap_or(""));
    let b = cols.get(1).map(|c| Term::col(c)).unwrap_or_default();
    let base = Spec { kind: kind.into(), ..Default::default() };
    match kind {
        "calc" => Spec { terms: vec![a, Term { op: "+".into(), ..b }], ..base },
        "join" => Spec { terms: vec![a, b], sep: "-".into(), ..base },
        "cut" => Spec { from: a, how: "left".into(), count: "2".into(), start: "1".into(), ..base },
        "fill" => Spec { from: a, alt: Term::val("-"), ..base },
        "round" => Spec { from: a, decimals: "1".into(), ..base },
        "count" => Spec { from: a, how: "len".into(), what: Term::val("、"), ..base },
        "span" => Spec { from: a, to: b, unit: "m".into(), ..base },
        _ => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// formula-builder.js の build と同じ式になる。
    #[test]
    fn builds_the_same_formulas() {
        let cols = vec!["重量".to_string(), "板幅".to_string()];
        let mut s = blank("calc", &cols);
        s.terms[1].op = "/".into();
        assert_eq!(build(&s), "[重量] / [板幅]");
        s.decimals = "2".into();
        assert_eq!(build(&s), "round([重量] / [板幅], 2)");
        assert_eq!(build(&blank("join", &cols)), "concat([重量], '-', [板幅])");
        assert_eq!(build(&blank("cut", &cols)), "left([重量], 2)");
        assert_eq!(build(&blank("fill", &cols)), "coalesce([重量], '-')");
        assert_eq!(build(&blank("round", &cols)), "round([重量], 1)");
        assert_eq!(build(&blank("count", &cols)), "len([重量])");
        assert_eq!(build(&blank("span", &cols)), "datediff([重量], [板幅], 'm')");
        assert_eq!(term(&Term::val("12.5")), "12.5");
        assert_eq!(term(&Term::val("it's")), "\"it's\"");
        assert_eq!(term(&Term::val("a'b\"c")), "concat('a', \"'\", 'b\"c')");
    }
}
