//! ロールマスタとピッチの突き合わせ（設備ごとの比較・候補ロール）と、マスタの登録の点検。
//!
//! 決まりはここに 1 つだけ置く（ピッチ候補の「径の近いロール」・ピッチ計算の候補ロールと比較の表が同じ答えになる）:
//! - ロールは新しいとき（MAX）から削って使い、MIN まで細くなる。だから比べる相手は **MIN〜MAX の範囲**（`span`）。MIN が無ければ MAX の
//!   1 点。MAX と MIN が逆に登録されていれば、小さい方から大きい方までとみて比べ、点検で知らせる
//! - 範囲から外れた量は、近い端からの差（`miss`）。それが、計算した径の ±誤差% の中なら「合う」（`fits`。LotScope の候補ロールと同じ基準）
//! - 入側のロールは工程の入側のピッチ、ほかは出側のピッチと比べる（LotScope の候補ロールと同じ）
//!
//! LotScope の候補ロール（calc.rs の candidates）は MAX の ±誤差% だけを見るので、削って細くなったロールを落とす。calc.rs は LotScope と
//! 同じ答えのまま残し、画面へ返すとき（`attach`）に、ここの答えで置き替える。
//!
//! 点検（`check`）はマスタを書かない（直すのは LotScope のマスタ）。登録だけを見て分かる物を 2 段に分ける:
//! 「直す」= そのままでは比べられない・値が食い違う、「確かめる」= 実物を見ないと分からない（正しいこともある）。

use crate::calc::num;
use crate::masters::{norm, strip, text, Masters, Resolver, Row};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::f64::consts::PI;

/// 上下の組のロールの径が、この倍より違えば確かめる（組のロールはふつう同じ径）
const PAIR_RATIO: f64 = 1.3;
/// MIN が MAX のこの割合より小さければ確かめる（登録のある物の削り代は、ほとんどが 2 割まで）
const DEEP_CUT: f64 = 0.7;

fn field(r: &Row, k: &str) -> String {
    strip(&text(r.get(k))).to_string()
}

/// 数の欄（正の数だけ。「―」や空は None）
fn dia(r: &Row, k: &str) -> Option<f64> {
    num(r.get(k)).filter(|d| d.is_finite() && *d > 0.0)
}

/// 登録した径の範囲（小さい方, 大きい方）。MAX が無ければ None（比べられない）
pub fn span(r: &Row) -> Option<(f64, f64)> {
    let max = dia(r, "ロール径MAX")?;
    let min = dia(r, "ロール径MIN").unwrap_or(max);
    Some((min.min(max), min.max(max)))
}

/// 範囲 (lo, hi) が径 d からどれだけ外れているか（範囲の中は 0・範囲が大きい側なら正・小さい側なら負）
pub fn miss(d: f64, (lo, hi): (f64, f64)) -> f64 {
    if d < lo {
        lo - d
    } else if d > hi {
        hi - d
    } else {
        0.0
    }
}

/// 登録の範囲が、計算した径 d の ±tol% にかかるか
pub fn fits(d: f64, (lo, hi): (f64, f64), tol: f64) -> bool {
    d.is_finite() && lo <= d * (1.0 + tol / 100.0) && d * (1.0 - tol / 100.0) <= hi
}

/// 入出位置（「ー」は空に）
fn place(r: &Row) -> String {
    let p = field(r, "入出位置");
    if matches!(p.as_str(), "ー" | "―" | "-") {
        String::new()
    } else {
        p
    }
}

/// 径の近いロール（ピッチ候補の推定径から、設備を決めずに引く）。並び: 検査した設備のロールが先、次に差の小さい順。
/// ここから先の圧延・伸びでピッチが変わることは見ていない（見るのはピッチ計算）。
pub fn rolls_of(d: f64, eq: &str, m: &Masters, tol: f64) -> Vec<Value> {
    let res = m.resolver();
    let mut out: Vec<(bool, f64, Value)> = m
        .rolls
        .iter()
        .filter_map(|r| {
            let s = span(r).filter(|s| fits(d, *s, tol))?;
            let off = miss(d, s).abs();
            let at = field(r, "設備");
            let here = !eq.is_empty() && res.same(&at, eq);
            let v = json!({"equipment": at, "here": here, "name": field(r, "ロール名"), "location": place(r), "max": s.1,
                           "min": (s.0 < s.1).then_some(s.0), "off": crate::pyfmt::round_to(off, 1)});
            Some((here, off, v))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
    out.into_iter().map(|x| x.2).collect()
}

// ---------------------------------------------------------------- 点検

/// 知らせの並び（値の食い違いを先に。「径なし」は数が多く、ほかを埋もれさせるので「直す」の最後）
const ORDER: [&str; 7] = ["MAX＜MIN", "名前と面", "重複", "設備なし", "径なし", "上下で径が違う", "削り代が大"];

/// 点検で見つけた事 1 つ
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    /// 直す（true）か、確かめる（false）か
    pub fix: bool,
    /// 短い名前（表の札）
    pub label: &'static str,
    /// 何がどう変か（その行の値を入れて言う）
    pub why: String,
}

/// 名前の「上」「下」の 1 字を除いた形と、その字（組の相手を探す。上下のどちらも無い・両方ある名前は None）
fn pair_name(name: &str) -> Option<(String, char)> {
    let n = norm(name);
    let (up, down) = (n.contains('上'), n.contains('下'));
    let c = match (up, down) {
        (true, false) => '上',
        (false, true) => '下',
        _ => return None,
    };
    Some((n.replacen(c, "", 1), c))
}

/// マスタの登録を点検する（答えはロールの行ごと。何も無い行は空）
pub fn check(m: &Masters) -> Vec<Vec<Issue>> {
    let res = m.resolver();
    let mut out: Vec<Vec<Issue>> = vec![vec![]; m.rolls.len()];
    let mut same: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let mut pairs: HashMap<(String, String), Vec<(char, usize)>> = HashMap::new();
    for (i, r) in m.rolls.iter().enumerate() {
        let (eq, name) = (norm(&field(r, "設備")), field(r, "ロール名"));
        if !name.is_empty() {
            same.entry((eq.clone(), norm(&name))).or_default().push(i);
        }
        if let Some((n, c)) = pair_name(&name) {
            pairs.entry((eq, n)).or_default().push((c, i));
        }
        let mut add = |fix, label, why| out[i].push(Issue { fix, label, why });
        if res.resolve(&field(r, "設備")).is_none() {
            add(true, "設備なし", format!("設備マスタに「{}」がなく、工程と結び付きません", field(r, "設備")));
        }
        let (max, min) = (dia(r, "ロール径MAX"), dia(r, "ロール径MIN"));
        match (max, min) {
            (None, _) => {
                let raw = field(r, "ロール径MAX");
                let how = if raw.is_empty() { "空".to_string() } else { format!("「{raw}」") };
                add(true, "径なし", format!("径 MAX が{how}。ピッチと比べられません"));
            }
            (Some(a), Some(b)) if a < b => {
                add(true, "MAX＜MIN", format!("MAX と MIN が逆（{a}〜{b} とみて比較）"));
            }
            (Some(a), Some(b)) if b < a * DEEP_CUT => {
                add(false, "削り代が大", format!("MIN が MAX の {:.0}%。ほかのロールは 7 割より上です", b / a * 100.0));
            }
            _ => {}
        }
    }
    let id = |i: usize| text(m.rolls[i].get("id"));
    for list in same.into_values().filter(|l| l.len() > 1) {
        for (k, &i) in list.iter().enumerate() {
            let r = &m.rolls[i];
            let twin = |f: &dyn Fn(&Row) -> bool| list.iter().copied().find(|&j| j != i && f(&m.rolls[j]));
            let but_id = |r: &Row| {
                r.iter().filter(|(k, _)| !matches!(k.as_str(), "id" | "rev")).map(|(k, v)| (k.clone(), text(Some(v)))).collect::<Vec<_>>()
            };
            if let Some(j) = twin(&|o| but_id(o) == but_id(r)) {
                // 重複は後の行だけ（消すのは 1 本でよい）
                if j < i {
                    let first = list[..k].iter().copied().find(|&j| but_id(&m.rolls[j]) == but_id(r)).unwrap_or(j);
                    out[i].push(Issue {
                        fix: true, label: "重複", why: format!("番号 {} と、番号のほかは全部同じです", id(first))
                    });
                }
            } else if let Some(j) = twin(&|o| {
                // 径も備考も同じで、面だけが違う: どちらかの名前の写し間違い
                pair_name(&field(r, "ロール名")).is_some()
                    && span(o) == span(r)
                    && field(o, "備考") == field(r, "備考")
                    && !field(o, "接触面").is_empty()
                    && !field(r, "接触面").is_empty()
                    && field(o, "接触面") != field(r, "接触面")
            }) {
                let (_, c) = pair_name(&field(r, "ロール名")).unwrap_or_default();
                if field(r, "接触面") != c.to_string() {
                    let why = format!("名前は「{c}」、面は「{}」（番号 {} と同名）", field(r, "接触面"), id(j));
                    out[i].push(Issue { fix: true, label: "名前と面", why });
                }
            }
        }
    }
    for list in pairs.into_values() {
        let of = |c: char| list.iter().find(|x| x.0 == c).map(|x| x.1);
        let (Some(up), Some(down)) = (of('上'), of('下')) else { continue };
        let (Some(a), Some(b)) = (span(&m.rolls[up]), span(&m.rolls[down])) else { continue };
        if a.1.max(b.1) >= a.1.min(b.1) * PAIR_RATIO {
            for (i, mine, other, side) in [(up, a.1, b.1, "下"), (down, b.1, a.1, "上")] {
                let why = format!("{side}の組（番号 {}）は φ{other}、こちらは φ{mine}", id(if i == up { down } else { up }));
                out[i].push(Issue { fix: false, label: "上下で径が違う", why });
            }
        }
    }
    out
}

// ---------------------------------------------------------------- 比較

/// 比べる工程（ロットの工程か、設備だけ）
struct Target {
    key: String,
    no: String,
    equipment: String,
    in_lot: bool,
    pitch_in: f64,
    pitch_out: f64,
    thickness: f64,
}

/// 設備 → そのロールの行（設備名は代表の名前にそろえて引く。工程ごとに全部の行の名前を比べ直さない）
struct At<'a> {
    res: Resolver<'a>,
    by: HashMap<String, Vec<usize>>,
}

impl<'a> At<'a> {
    fn new(m: &'a Masters) -> At<'a> {
        let mut at = At { res: m.resolver(), by: HashMap::new() };
        for (i, r) in m.rolls.iter().enumerate() {
            let k = at.key(&field(r, "設備"));
            at.by.entry(k).or_default().push(i);
        }
        at
    }
    fn key(&self, eq: &str) -> String {
        norm(&self.res.canonical(eq))
    }
    fn rolls(&self, eq: &str) -> impl Iterator<Item = usize> + '_ {
        self.by.get(&self.key(eq)).into_iter().flatten().copied()
    }
}

/// 工程 1 つと、その設備のロール全部を比べる
fn group(t: &Target, m: &Masters, at: &At, issues: &[Vec<Issue>], pitch: f64, tol: f64) -> Value {
    let (mut hits, mut near, mut fix, mut look) = (0, None::<f64>, 0, 0);
    let mut rolls = vec![];
    for i in at.rolls(&t.equipment) {
        let r = &m.rolls[i];
        fix += usize::from(issues[i].iter().any(|x| x.fix));
        look += usize::from(!issues[i].is_empty() && issues[i].iter().all(|x| !x.fix));
        let side = place(r);
        // この工程でのピッチと、その径
        let here = if side == "入側" { t.pitch_in } else { t.pitch_out };
        let d = here / PI;
        let s = span(r);
        let cmp = s.filter(|_| d > 0.0);
        let hit = cmp.is_some_and(|s| fits(d, s, tol));
        // 差（%）: 登録の範囲の、近い端が、計算の径からどれだけ違うか（登録が大きければ正）
        let gap = cmp.map(|s| miss(d, s) / d * 100.0);
        hits += usize::from(hit);
        if let Some(g) = gap {
            near = Some(near.map_or(g, |n| if g.abs() < n.abs() { g } else { n }));
        }
        // 登録の径のロールが付ける傷が、発見の所で何 mm ごとに見えるか（工程のピッチと発見ピッチの比で戻す）
        let seen = |d: f64| if here > 0.0 { json!(PI * d * pitch / here) } else { Value::Null };
        rolls.push(json!({
            "index": i, "id": text(r.get("id")), "name": field(r, "ロール名"), "location": side, "face": field(r, "接触面"),
            "max": field(r, "ロール径MAX"), "min": field(r, "ロール径MIN"), "count": field(r, "本数"), "reference": field(r, "基準番号"),
            "condition": field(r, "ロール使用条件"), "material": field(r, "材質"), "hardness": field(r, "硬度"), "note": field(r, "備考"),
            "hit": hit, "gap": gap,
            "low": cmp.map(|s| (s.0 / d - 1.0) * 100.0), "high": cmp.map(|s| (s.1 / d - 1.0) * 100.0),
            "seen_low": s.map(|s| seen(s.0)), "seen_high": s.map(|s| seen(s.1)),
            "issues": issues[i].iter().map(|x| json!({"fix": x.fix, "label": x.label, "why": x.why,
                                                         "rank": ORDER.iter().position(|l| *l == x.label)})).collect::<Vec<_>>(),
        }));
    }
    json!({
        "key": t.key, "no": t.no, "equipment": t.equipment, "in_lot": t.in_lot, "thickness": t.thickness,
        "pitch_in": t.pitch_in, "pitch_out": t.pitch_out, "hits": hits, "near": near, "fix": fix, "look": look, "rolls": rolls,
    })
}

/// 設備ごとの比較: ロットの工程（計算の答えの processes。工程のピッチで比べる）と、ロットに無い設備（発見ピッチのまま比べる）。
pub fn compare(processes: &[Value], pitch: f64, tol: f64, m: &Masters) -> Value {
    let (at, issues) = (At::new(m), check(m));
    let f = |p: &Value, k: &str| num(p.get(k)).unwrap_or(0.0);
    let mut targets: Vec<Target> = processes
        .iter()
        .map(|p| {
            let (no, equipment) = (text(p.get("no")), strip(&text(p.get("equipment"))).to_string());
            Target {
                key: format!("{no}:{equipment}"),
                no,
                in_lot: true,
                pitch_in: f(p, "pitch_in_mm"),
                pitch_out: f(p, "pitch_out_mm"),
                thickness: f(p, "thickness"),
                equipment,
            }
        })
        .collect();
    // 設備マスタの並び → ロールマスタにだけある設備
    let names = m.equipment.iter().map(|r| field(r, "設備名")).chain(m.rolls.iter().map(|r| field(r, "設備")));
    for eq in names.filter(|n| !n.is_empty()) {
        let k = at.key(&eq);
        if at.by.contains_key(&k) && !targets.iter().any(|t| at.key(&t.equipment) == k) {
            targets.push(Target {
                key: format!(":{eq}"),
                no: String::new(),
                equipment: eq,
                in_lot: false,
                pitch_in: pitch,
                pitch_out: pitch,
                thickness: 0.0,
            });
        }
    }
    let groups: Vec<Value> = targets.iter().map(|t| group(t, m, &at, &issues, pitch, tol)).collect();
    let fix = issues.iter().filter(|x| x.iter().any(|i| i.fix)).count();
    let any = issues.iter().filter(|x| !x.is_empty()).count();
    json!({"source": m.source, "pitch": pitch, "tolerance": tol, "total": m.rolls.len(), "fix": fix, "look": any - fix, "groups": groups})
}

/// 計算の答え（calc::calculate）に比較を足し、工程ごとの候補ロールを比較の答えで置き替える
pub fn attach(answer: &mut Value, pitch: f64, tol: f64, m: &Masters) {
    let cmp = compare(answer["processes"].as_array().map(Vec::as_slice).unwrap_or_default(), pitch, tol, m);
    for (p, g) in answer["processes"].as_array_mut().into_iter().flatten().zip(cmp["groups"].as_array().into_iter().flatten()) {
        let mut hits: Vec<&Value> = g["rolls"].as_array().into_iter().flatten().filter(|r| r["hit"] == true).collect();
        hits.sort_by(|a, b| {
            let off = |r: &Value| r["gap"].as_f64().unwrap_or(0.0).abs();
            off(a).total_cmp(&off(b))
        });
        p["roll_candidates"] = hits
            .into_iter()
            .map(|r| {
                json!({"name": r["name"], "location": if r["location"] == "" { json!("ー") } else { r["location"].clone() },
                       "diameter_max_mm": r["max"], "diameter_min_mm": r["min"], "reference": r["reference"], "condition": r["condition"]})
            })
            .collect();
    }
    answer["roll_compare"] = cmp;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn masters(rolls: Value) -> Masters {
        let rows = |v: Value| v.as_array().unwrap().iter().map(|r| r.as_object().unwrap().clone()).collect::<Vec<Row>>();
        Masters { equipment: rows(json!([{"設備名": "TLV"}, {"設備名": "L-3"}])), rolls: rows(rolls), ..Default::default() }
    }

    fn labels(m: &Masters) -> Vec<Vec<&'static str>> {
        check(m).iter().map(|l| l.iter().map(|i| i.label).collect()).collect()
    }

    #[test]
    fn worn_and_swapped_rolls_fit_inside_their_range() {
        let r = |a: &str, b: &str| json!({"ロール径MAX": a, "ロール径MIN": b}).as_object().unwrap().clone();
        // 削って細くなったロール（MAX だけを見ると落とす）
        assert!(fits(200.0, span(&r("230", "170")).unwrap(), 5.0));
        assert_eq!(miss(200.0, (170.0, 230.0)), 0.0);
        assert_eq!((miss(100.0, (110.0, 120.0)), miss(100.0, (80.0, 90.0))), (10.0, -10.0));
        // 逆に登録された範囲・MIN の無い物・径の無い物
        assert_eq!(span(&r("500", "533")), Some((500.0, 533.0)));
        assert_eq!(span(&r("200", "")), Some((200.0, 200.0)));
        assert_eq!((span(&r("―", "")), span(&r("", "100"))), (None, None));
        // 誤差は計算した径が基準（LotScope の候補ロールと同じ。φ200 の −5% は 190）
        assert!(fits(200.0, (190.0, 190.0), 5.0) && !fits(200.0, (189.9, 189.9), 5.0));
        assert!(!fits(f64::NAN, (1.0, 2.0), 5.0));
    }

    #[test]
    fn check_finds_what_the_table_alone_can_tell() {
        let m = masters(json!([
            {"id": 1, "設備": "TLV", "ロール名": "ピンチ", "ロール径MAX": "152", "ロール径MIN": "139", "接触面": "上"},
            {"id": 2, "設備": "TLV", "ロール名": "ベンド", "ロール径MAX": "―"},
            {"id": 3, "設備": "L-3", "ロール名": "ワーク", "ロール径MAX": "500", "ロール径MIN": "533"},
            {"id": 4, "設備": "2HI", "ロール名": "ワーク", "ロール径MAX": "965", "ロール径MIN": "910"},
            {"id": 5, "設備": "TLV", "ロール名": "ピンチ", "ロール径MAX": "152", "ロール径MIN": "139", "接触面": "上"},
            {"id": 6, "設備": "L-3", "ロール名": "前上ﾋﾟﾝﾁ", "ロール径MAX": "200", "接触面": "上"},
            {"id": 7, "設備": "L-3", "ロール名": "前上ピンチ", "ロール径MAX": "200", "接触面": "下"},
            {"id": 8, "設備": "TLV", "ロール名": "入側上ピンチ", "ロール径MAX": "200"},
            {"id": 9, "設備": "TLV", "ロール名": "入側下ピンチ", "ロール径MAX": "60"},
            {"id": 10, "設備": "TLV", "ロール名": "細い", "ロール径MAX": "38.5", "ロール径MIN": "24.6"},
            // 同じ名前でも径か備考が違えば別の物（知らせない）
            {"id": 11, "設備": "TLV", "ロール名": "デフレクター", "ロール径MAX": "250", "備考": "5突"},
            {"id": 12, "設備": "TLV", "ロール名": "デフレクター", "ロール径MAX": "250", "備考": "8押"},
        ]));
        let none: Vec<&str> = vec![];
        assert!(check(&m).iter().flatten().all(|i| ORDER.contains(&i.label)), "知らせは並びの表に載せる");
        assert_eq!(
            labels(&m),
            vec![
                none.clone(),
                vec!["径なし"],
                vec!["MAX＜MIN"],
                vec!["設備なし"],
                vec!["重複"],
                none.clone(),
                vec!["名前と面"],
                vec!["上下で径が違う"],
                vec!["上下で径が違う"],
                vec!["削り代が大"],
                none.clone(),
                none,
            ]
        );
    }

    #[test]
    fn compares_each_process_with_the_rolls_of_its_equipment() {
        let m = masters(json!([
            {"id": 1, "設備": "TLV", "ロール名": "リンガー", "入出位置": "ー", "ロール径MAX": "230", "ロール径MIN": "170"},
            {"id": 2, "設備": "TLV", "ロール名": "入側", "入出位置": "入側", "ロール径MAX": "100"},
            {"id": 3, "設備": "TLV", "ロール名": "径なし", "ロール径MAX": ""},
            {"id": 4, "設備": "L-3", "ロール名": "ワーク", "ロール径MAX": "210"},
        ]));
        // 入側 φ100・出側 φ200 の工程。発見の所のピッチは出側と同じ
        let ps = vec![json!({"no": 8, "equipment": "TLV", "thickness": 0.5, "pitch_in_mm": 100.0 * PI, "pitch_out_mm": 200.0 * PI})];
        let mut a = json!({"processes": ps});
        attach(&mut a, 200.0 * PI, 5.0, &m);
        let g = &a["roll_compare"]["groups"];
        assert_eq!((g[0]["key"].as_str(), g[0]["hits"].as_i64(), g[0]["fix"].as_i64()), (Some("8:TLV"), Some(2), Some(1)));
        assert_eq!(a["processes"][0]["roll_candidates"].as_array().unwrap().len(), 2, "表の候補も同じ答え");
        let r = &g[0]["rolls"];
        assert!((r[0]["low"].as_f64().unwrap() + 15.0).abs() < 1e-9 && (r[0]["high"].as_f64().unwrap() - 15.0).abs() < 1e-9);
        assert!((r[1]["seen_low"].as_f64().unwrap() - 200.0 * PI).abs() < 1e-9, "入側のロールの傷は、伸びた後の長さで見える");
        assert_eq!((r[2]["hit"].as_bool(), &r[2]["gap"]), (Some(false), &Value::Null));
        // ロットに無い設備は、発見ピッチのまま比べる（+5% ちょうどは合う）
        assert_eq!((g[1]["key"].as_str(), g[1]["in_lot"].as_bool(), g[1]["hits"].as_i64()), (Some(":L-3"), Some(false), Some(1)));
        // ロットが無くても比べられる
        assert_eq!(compare(&[], 610.0, 5.0, &m)["groups"].as_array().unwrap().len(), 2);
    }
}
