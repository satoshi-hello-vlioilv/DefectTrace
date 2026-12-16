//! ロット検索（dt_core::lotdsp）の突き合わせの答えを、LotScope の焼いた表（desktop/tests/baked/lotdsp.json。3 MB 余り）から抜き出す
//! （cargo xtask lotdsp-cases <焼いた表> <進度情報の見本> <出力>）。出力は desktop/tests/fixtures/lotdsp/answers.json で、tests/lotdsp.rs が読む。
//!
//! 抜き出す物: 作り物の LotDsp の API に当てた場面（oracle.api）のうち、DefectTrace に移した道の歩みと答えだけ
//! - 保存した画面から取り込む（import-lotdsp）・API で読む（fetch-lotdsp-api）・学びの様子（lotdsp-api/status）
//! - 移さなかった道（項目名の調査 survey・手での紐づけ link・見えない Edge の作り物のブラウザ）は落とす。紐づけは学びの覚えを変えるので、
//!   場面の中で最初の紐づけから後の歩みも落とす
//!
//! 小さくする: 焼いた表の {"@same": 印} を parts で戻し、画面の HTML は見本（tests/fixtures/lotdsp/progress_L7150C0.html）との
//! 行の違い（替える行の塊）だけを持つ。

use serde_json::{json, Map, Value};
use std::path::Path;

/// {"@same": 印} を parts の中身に戻す
fn resolve(v: &Value, parts: &Map<String, Value>) -> Value {
    match v {
        Value::Object(m) if m.len() == 1 && m.contains_key("@same") => {
            let k = m["@same"].as_str().unwrap_or("");
            parts.get(k).map(|p| resolve(p, parts)).unwrap_or(Value::Null)
        }
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), resolve(x, parts))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(|x| resolve(x, parts)).collect()),
        x => x.clone(),
    }
}

/// 行に分ける（改行を残す）
fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// 見本 → 新しい字の違い: [[見本の行の始め, 消す行の数, 入れる字], …]（後ろから当てても前から当てても同じになるよう、見本の行の番号で持つ）
pub fn diff(base: &str, new: &str) -> Value {
    let (a, b) = (lines(base), lines(new));
    // 前後の同じ行を除いてから、残りを最長共通部分列（LCS）で比べる
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let (n, m) = (x.len(), y.len());
    let mut t = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * (m + 1) + j] =
                if x[i] == y[j] { t[(i + 1) * (m + 1) + j + 1] + 1 } else { t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1]) };
        }
    }
    let mut hunks: Vec<Value> = vec![];
    let (mut i, mut j) = (0, 0);
    let mut cur: Option<(usize, usize, String)> = None;
    let flush = |c: &mut Option<(usize, usize, String)>, hunks: &mut Vec<Value>| {
        if let Some((at, del, ins)) = c.take() {
            hunks.push(json!([at, del, ins]));
        }
    };
    while i < n || j < m {
        if i < n && j < m && x[i] == y[j] {
            flush(&mut cur, &mut hunks);
            i += 1;
            j += 1;
        } else if j < m && (i == n || t[i * (m + 1) + j + 1] >= t[(i + 1) * (m + 1) + j]) {
            cur.get_or_insert((pre + i, 0, String::new())).2.push_str(y[j]);
            j += 1;
        } else {
            cur.get_or_insert((pre + i, 0, String::new())).1 += 1;
            i += 1;
        }
    }
    flush(&mut cur, &mut hunks);
    Value::Array(hunks)
}

/// 違いを見本に当てる（tests/lotdsp.rs も同じ物を使う）
pub fn patch(base: &str, hunks: &Value) -> String {
    let a = lines(base);
    let mut out = String::with_capacity(base.len());
    let mut at = 0;
    for h in hunks.as_array().into_iter().flatten() {
        let (start, del) = (h[0].as_u64().unwrap_or(0) as usize, h[1].as_u64().unwrap_or(0) as usize);
        out.extend(a[at..start].iter().copied());
        out.push_str(h[2].as_str().unwrap_or(""));
        at = start + del;
    }
    out.extend(a[at.min(a.len())..].iter().copied());
    out
}

/// 移した道の名前（LotScope の道 → 歩みの種類）
fn kind_of(path: &str) -> Option<&'static str> {
    match path {
        "/api/lots/import-lotdsp" => Some("import"),
        "/api/lots/fetch-lotdsp-api" => Some("api"),
        "/api/lots/lotdsp-api/status" => Some("status"),
        _ => None,
    }
}

/// 抜き出して書く → 一言（場面・歩みの数と大きさ）
pub fn extract(baked: &Path, base_html: &Path, out: &Path) -> Result<String, String> {
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
    let t: Value = serde_json::from_str(&read(baked)?).map_err(|e| format!("{}: {e}", baked.display()))?;
    let base = read(base_html)?;
    let parts = t["parts"].as_object().cloned().unwrap_or_default();
    let oracle = resolve(&t["oracle"], &parts);
    let answers = resolve(&t["answers"], &parts);
    let (mut scenes, mut steps_n, mut dropped) = (vec![], 0, 0);
    for sc in oracle["api"].as_array().ok_or("oracle.api がありません")? {
        let name = sc["name"].as_str().unwrap_or("");
        let mut steps = vec![];
        for (i, st) in sc["steps"].as_array().into_iter().flatten().enumerate() {
            let path = st["path"].as_str().unwrap_or("");
            if path.ends_with("/lotdsp-api/link") {
                dropped += sc["steps"].as_array().map_or(0, |a| a.len()) - i;
                break;
            }
            let Some(kind) = kind_of(path) else {
                dropped += 1;
                continue;
            };
            let key = format!("{name} #{i} {}", st["name"].as_str().unwrap_or(path));
            let want = answers.get(&key).cloned().ok_or_else(|| format!("答えがありません: {key}"))?;
            let mut s = json!({"key": key, "kind": kind, "want": want});
            if let Some(li) = st.get("li") {
                s["li"] = li.clone();
            }
            if let Some(q) = st.get("query") {
                s["query"] = q.clone();
            }
            // 本文: 画面の HTML は見本との違いだけを持つ
            match st["body"].as_str().map(|b| (b, serde_json::from_str::<Value>(b))) {
                Some((_, Ok(Value::Object(mut o)))) if o.get("html").and_then(Value::as_str).is_some_and(|h| h.len() > 4096) => {
                    let h = o.remove("html").and_then(|h| h.as_str().map(str::to_string)).unwrap_or_default();
                    let d = diff(&base, &h);
                    if patch(&base, &d) != h {
                        return Err(format!("{key}: 違いを当てても元に戻りません"));
                    }
                    s["html_patch"] = d;
                    s["body_rest"] = Value::Object(o);
                }
                _ => s["body"] = st["body"].clone(),
            }
            steps.push(s);
            steps_n += 1;
        }
        scenes.push(json!({"name": name, "li": sc["li"], "equipment": sc["equipment"], "setup": sc["setup"], "steps": steps}));
    }
    let doc = json!({
        "about": "ロット検索の突き合わせの答え。LotScope の焼いた表（desktop/tests/baked/lotdsp.json）から cargo xtask lotdsp-cases で抜き出した物（作り直さない。\
                  抜き出し方は xtask/src/lotdsp_cases.rs）。場面ごとに設定（li。@URL(lotdsp) は作り物の LotDsp の場所）・設備マスタ・歩み（本文と LotScope の答え: \
                  状態・本文・学びの覚え）。画面の HTML は progress_L7150C0.html との行の違い（html_patch: [見本の行の始め, 消す行の数, 入れる字]）",
        "scenes": scenes,
    });
    let text = lines_per_step(&doc);
    std::fs::write(out, &text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(format!(
        "{} 場面・{steps_n} 歩（移さなかった道の {dropped} 歩を除く）・{} KB",
        doc["scenes"].as_array().map_or(0, |a| a.len()),
        text.len() / 1024
    ))
}

/// 書く形: 歩み 1 つを 1 行に（小さく保ち、違いを行で見られる）
fn lines_per_step(doc: &Value) -> String {
    let s = |v: &Value| v.to_string();
    let mut out = format!("{{\n\"about\": {},\n\"scenes\": [\n", s(&doc["about"]));
    let scenes = doc["scenes"].as_array().cloned().unwrap_or_default();
    for (k, sc) in scenes.iter().enumerate() {
        let mut head = sc.clone();
        if let Some(o) = head.as_object_mut() {
            o.remove("steps");
        }
        let head = s(&head);
        out += &format!("{},\n\"steps\": [\n", &head[..head.len() - 1]);
        let steps = sc["steps"].as_array().cloned().unwrap_or_default();
        for (i, st) in steps.iter().enumerate() {
            out += &s(st);
            out += if i + 1 < steps.len() { ",\n" } else { "\n" };
        }
        out += if k + 1 < scenes.len() { "]},\n" } else { "]}\n" };
    }
    out + "]\n}\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs_round_trip() {
        let base = "a\nb\nc\nd\ne\n";
        for new in ["a\nb\nc\nd\ne\n", "a\nB\nc\nd\nE\n", "x\na\nc\ne\ny", "", "a\nb\nc\nd\ne\nf\n"] {
            assert_eq!(patch(base, &diff(base, new)), new);
        }
    }
}
