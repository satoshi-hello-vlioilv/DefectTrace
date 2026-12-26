//! 使用の禁止と許可（開発者が、PC・人の使用を止める・許す）。LotScope の「切断」（program/docs/APP-MANAGEMENT.md 6 章）を元にした物。
//!
//! LotScope の切断は「マスタの書き込みを 5 分止める」。DefectTrace は共有のマスタを書かないので、同じ仕組み（1 つの相手に 1 つの印・
//! 理由・止めた人・期限・解く）で、使うこと自体を止める。止められた PC は画面の代わりに断りの面を出し、心拍と更新は続ける
//! （許可されたら、開いていた所にそのまま戻る）。
//!
//! - 置き場は使用状況の block/<印の名>.json。1 つの相手に 1 つのファイルなので、ほかの相手への書き込みとぶつからない
//!   （使用状況の now/ は古い版が掃除し、roles.json・settings.json は古い版が書き直すので、別のフォルダに置く）
//! - 相手は 3 通り: here＝その PC のその人・person＝その人のどの PC でも・pc＝その PC のだれでも
//! - 期限は 5 分（LotScope の切断と同じ）・1 時間・今日中・許可するまで。過ぎれば自然に使えるようになる
//! - 許可しても印は残し、だれがいつ許したか（allowedBy・allowedAt）を足す
//! - 開発者は止められない（名簿に開発者を決めるまでは全員が開発者なので、だれも止められない）
//! - 止められた PC は写しを作業場所に置く。共有に届かない間は写しに従う（回線を抜いて使い続けられないように）。届けば共有に従う
//! - 壊れた印・読めない期限は「止めていない」とみなす（仕事を止める側へは倒さない）

use crate::config::Who;
use crate::keep::{read_json as read, write_json as write};
use crate::presence::{key, parse, safe_key, ts, Now};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// この PC の作業場所に置く写し
pub const COPY: &str = "blocked.json";
/// この版から、禁止に従う（これより古い版の PC は、印を読まずに使い続けられる）
const SINCE: (u64, u64, u64) = (5, 14, 0);
/// 理由の長さ
pub const REASON_MAX: usize = 200;

/// だれを止めるか
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Here,
    Person,
    Pc,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Scope> {
        Some(match s {
            "here" => Scope::Here,
            "person" => Scope::Person,
            "pc" => Scope::Pc,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Scope::Here => "here",
            Scope::Person => "person",
            Scope::Pc => "pc",
        }
    }
    /// 印の名（使用状況の鍵と同じ決まり。決めない側は空）
    fn id(self, login: &str, pc: &str) -> String {
        match self {
            Scope::Here => key(login, pc),
            Scope::Person => key(login, ""),
            Scope::Pc => key("", pc),
        }
    }
}

/// いつまで止めるか → 期限（open は無し）
pub fn until(term: &str, t: Now) -> Result<Option<Now>, String> {
    Ok(Some(match term {
        "5m" => t + chrono::Duration::minutes(5),
        "1h" => t + chrono::Duration::hours(1),
        "today" => t.date().and_hms_opt(23, 59, 59).unwrap_or(t),
        "open" => return Ok(None),
        _ => return Err("いつまで禁止するかを選んでください".into()),
    }))
}

fn file(dir: &Path, id: &str) -> PathBuf {
    dir.join("block").join(format!("{id}.json"))
}

/// 禁止に従う版か（版の分からない記録は、従うとみなす）
pub fn obeys(version: &str) -> bool {
    crate::release::parse_version(version).is_none_or(|v| v >= SINCE)
}

/// いま効いている印か（許可していない・期限の中）
pub fn active(b: &Value, t: Now) -> bool {
    b["id"].is_string()
        && !b["allowedAt"].is_string()
        && match &b["until"] {
            Value::Null => true,
            u => parse(u).is_some_and(|u| t < u),
        }
}

/// 印がその人・その PC に当たるか（Windows のログイン名・PC 名は大文字小文字を区別しない）
fn hits(b: &Value, login: &str, pc: &str) -> bool {
    let same = |k: &str, v: &str| b[k].as_str().is_some_and(|x| x.trim().to_lowercase() == v.trim().to_lowercase());
    match b["scope"].as_str().and_then(Scope::parse) {
        Some(Scope::Here) => same("login", login) && same("pc", pc),
        Some(Scope::Person) => same("login", login),
        Some(Scope::Pc) => same("pc", pc),
        None => false,
    }
}

/// 印の全部（読めない物は除く）。フォルダはあるのに開けないときは Err。
pub fn blocks(dir: &Path) -> Result<Vec<Value>, String> {
    match std::fs::read_dir(dir.join("block")) {
        Ok(rd) => Ok(rd.flatten().filter_map(|e| read(&e.path())).filter(|b| b["id"].as_str().is_some_and(safe_key)).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
    }
}

/// その人・その PC に効いている印（重なっていれば、終わりのいちばん遅い物）
pub fn find<'a>(all: &'a [Value], login: &str, pc: &str, t: Now) -> Option<&'a Value> {
    all.iter()
        .filter(|b| active(b, t) && hits(b, login, pc))
        .max_by(|a, b| (a["until"].is_null(), a["until"].as_str()).cmp(&(b["until"].is_null(), b["until"].as_str())))
}

/// 止める。相手は使用の記録（history/<鍵>.json）から取る（画面の字は信じない）。→ 書いた印
pub fn block(dir: &Path, b: &Value, who: &Who, t: Now) -> Result<Value, (u16, String)> {
    let k = b["key"].as_str().unwrap_or("");
    if !safe_key(k) {
        return Err((400, "鍵の形が違います".into()));
    }
    let h = read(&dir.join("history").join(format!("{k}.json")))
        .filter(Value::is_object)
        .ok_or((404, "その PC の記録がありません".to_string()))?;
    let s = |v: &Value| v.as_str().unwrap_or("").trim().to_string();
    let (login, pc) = (s(&h["login"]), s(&h["pc"]));
    let scope = Scope::parse(b["scope"].as_str().unwrap_or("here")).ok_or((400, "だれを禁止するかを選んでください".to_string()))?;
    if who.users.is_empty() {
        return Err((400, "先に「権限」の頁で開発者を決めてください（決めるまでは全員が開発者なので、使用を禁止できません）".into()));
    }
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    if scope != Scope::Pc && who.users.iter().any(|u| same(u, &login)) {
        return Err((
            400,
            if same(&login, &who.login) {
                "自分の使用は禁止できません".into()
            } else {
                "開発者の使用は禁止できません（禁止するときは、先に「権限」の頁で開発者から外してください）".into()
            },
        ));
    }
    if (scope != Scope::Pc && login.is_empty()) || (scope != Scope::Person && pc.is_empty()) {
        return Err((400, "ログイン名か PC 名の無い記録は禁止できません".into()));
    }
    let until = until(b["term"].as_str().unwrap_or(""), t).map_err(|e| (400, e))?;
    let reason: String = b["reason"].as_str().unwrap_or("").trim().chars().take(REASON_MAX).collect();
    let id = scope.id(&login, &pc);
    let v = json!({"id": id, "scope": scope.name(), "login": login, "pc": pc, "reason": reason, "by": who.login, "byPc": who.pc,
                   "at": ts(t), "until": until.map(ts)});
    write(&file(dir, &id), &v).map_err(|e| (503, format!("使用を禁止する指示を書けませんでした（{e}）")))?;
    Ok(v)
}

/// 許可する（印に、許した人と時刻を足す）。
pub fn allow(dir: &Path, id: &str, who: &Who, t: Now) -> Result<Value, (u16, String)> {
    if !safe_key(id) {
        return Err((400, "鍵の形が違います".into()));
    }
    let f = file(dir, id);
    let mut v = read(&f).filter(Value::is_object).ok_or((404, "使用を禁止した記録がありません（もう許可されています）".to_string()))?;
    v["allowedBy"] = json!(who.login);
    v["allowedAt"] = json!(ts(t));
    write(&f, &v).map_err(|e| (503, format!("許可を書けませんでした（{e}）")))?;
    Ok(v)
}

/// この PC のこの人は止められているか。dir: 共有の使用状況の置き場（届かなければ None）。写しをそろえる。
/// 共有に届かず写しで決めたときは copy: true を付ける。
pub fn mine(home: &Path, dir: Option<&Path>, who: &Who, t: Now) -> Option<Value> {
    let copy = home.join(COPY);
    if who.developer {
        let _ = std::fs::remove_file(&copy);
        return None;
    }
    match dir.map(blocks) {
        Some(Ok(all)) => {
            let b = find(&all, &who.login, &who.pc, t).cloned();
            match &b {
                Some(b) if read(&copy).as_ref() != Some(b) => {
                    let _ = write(&copy, b);
                }
                None => {
                    let _ = std::fs::remove_file(&copy);
                }
                _ => {}
            }
            b
        }
        _ => from_copy(home, &who.login, &who.pc, t),
    }
}

/// 写しだけで決める（起動した瞬間。共有へは見に行かない）
pub fn from_copy(home: &Path, login: &str, pc: &str, t: Now) -> Option<Value> {
    read(&home.join(COPY)).filter(|b| active(b, t) && hits(b, login, pc)).map(|mut b| {
        b["copy"] = json!(true);
        b
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Now {
        parse(&json!(s)).unwrap()
    }
    fn who(login: &str, pc: &str, developer: bool) -> Who {
        Who { login: login.into(), pc: pc.into(), developer, users: vec!["Dev".into(), "dev2".into()], ..Default::default() }
    }

    /// 使用の記録のある置き場と、作業場所
    fn place(tag: &str) -> (PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("dt-access-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (l, p) in [("sato", "PC1"), ("sato", "PC2"), ("ito", "PC1"), ("Dev", "PC9"), ("dev2", "PC8")] {
            write(&d.join("p/history").join(format!("{}.json", key(l, p))), &json!({"key": key(l, p), "login": l, "pc": p})).unwrap();
        }
        (d.join("p"), d.join("home"))
    }

    #[test]
    fn stops_the_chosen_person_or_pc_until_allowed_or_expired() {
        let (dir, home) = place("scope");
        let dev = who("dev", "PC9", true);
        let t = at("2026-12-26T09:00:00");
        let ask = |scope: &str, term: &str| json!({"key": "PC1@sato", "scope": scope, "term": term, "reason": " 版が古い "});
        let on = |l: &str, p: &str, t: Now| mine(&home, Some(&dir), &who(l, p, false), t).is_some();
        // その PC のその人だけ・その人のどの PC でも・その PC のだれでも（大文字小文字は区別しない）
        for (scope, want) in [("here", [true, false, false]), ("person", [true, true, false]), ("pc", [true, false, true])] {
            let b = block(&dir, &ask(scope, "open"), &dev, t).unwrap();
            assert_eq!((b["reason"].as_str(), b["by"].as_str(), b["until"].is_null()), (Some("版が古い"), Some("dev"), true));
            assert_eq!([on("SATO", "pc1", t), on("sato", "PC2", t), on("ito", "PC1", t)], want, "{scope}");
            let id = b["id"].as_str().unwrap();
            assert!(!on("dev2", "PC1", t) || scope == "pc");
            assert_eq!(allow(&dir, id, &dev, t).unwrap()["allowedBy"], "dev");
            assert!(!on("sato", "PC1", t), "許可したら使える");
        }
        // 期限: 過ぎた瞬間から使える
        for (term, last, end) in [
            ("5m", "2026-12-26T09:04:59", "2026-12-26T09:05:00"),
            ("1h", "2026-12-26T09:59:59", "2026-12-26T10:00:00"),
            ("today", "2026-12-26T23:59:58", "2026-12-26T23:59:59"),
        ] {
            block(&dir, &ask("here", term), &dev, t).unwrap();
            assert!(on("sato", "PC1", at(last)) && !on("sato", "PC1", at(end)), "{term}");
        }
        // 2 つ重なれば、終わりの遅い方を見せる
        block(&dir, &ask("here", "5m"), &dev, t).unwrap();
        block(&dir, &ask("person", "open"), &dev, t).unwrap();
        assert_eq!(find(&blocks(&dir).unwrap(), "sato", "PC1", t).unwrap()["scope"], "person");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn never_locks_out_developers_and_refuses_odd_requests() {
        let (dir, home) = place("odd");
        let dev = who("dev", "PC9", true);
        let t = at("2026-12-26T09:00:00");
        let ask = |key: &str, scope: &str, term: &str| block(&dir, &json!({"key": key, "scope": scope, "term": term}), &dev, t);
        assert!(ask("PC9@Dev", "here", "open").unwrap_err().1.contains("自分"));
        assert!(ask("PC8@dev2", "person", "open").unwrap_err().1.contains("開発者"));
        assert_eq!(ask("PC7@nobody", "here", "open").unwrap_err().0, 404);
        for k in ["../x", "", "a/b", "a\\b"] {
            assert_eq!(ask(k, "here", "open").unwrap_err().0, 400, "{k}");
            assert_eq!(allow(&dir, k, &dev, t).unwrap_err().0, 400, "{k}");
        }
        assert_eq!((ask("PC1@sato", "all", "open").unwrap_err().0, ask("PC1@sato", "here", "9y").unwrap_err().0), (400, 400));
        assert_eq!(allow(&dir, "PC1@sato", &dev, t).unwrap_err().0, 404, "止めていない相手");
        // 名簿が空（全員が開発者）の間は、だれも止められない
        assert!(block(&dir, &json!({"key": "PC1@sato", "term": "open"}), &Who { users: vec![], ..who("dev", "PC9", true) }, t).is_err());
        // 開発者の PC ごと止めても、開発者は使える
        ask("PC1@ito", "pc", "open").unwrap();
        assert!(mine(&home, Some(&dir), &who("dev2", "PC1", true), t).is_none());
        // 理由は 200 字まで・字でない理由は空
        let long = block(&dir, &json!({"key": "PC1@sato", "term": "open", "reason": "あ".repeat(300)}), &dev, t).unwrap();
        assert_eq!(long["reason"].as_str().unwrap().chars().count(), REASON_MAX);
        assert_eq!(block(&dir, &json!({"key": "PC1@sato", "term": "open", "reason": 12}), &dev, t).unwrap()["reason"], "");
        // 壊れた印・読めない期限は、止めていない
        for bad in ["{", "[]", "{\"id\":\"@ito\"}", "{\"id\":\"@ito\",\"scope\":\"person\",\"login\":\"ito\",\"until\":\"あした\"}"] {
            std::fs::write(file(&dir, "@ito"), bad).unwrap();
            assert!(mine(&home, Some(&dir), &who("ito", "PC5", false), t).is_none(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn the_fleet_tells_held_pcs_from_ones_too_old_to_obey() {
        let (dir, _) = place("held");
        let dev = who("dev", "PC9", true);
        let t = at("2026-12-26T09:00:00");
        for (k, v) in [("PC1@sato", "5.14.0"), ("PC2@sato", "5.13.0"), ("PC1@ito", "5.14.0")] {
            write(&dir.join("now").join(format!("{k}.json")), &json!({"key": k, "version": v, "at": ts(t)})).unwrap();
        }
        block(&dir, &json!({"key": "PC1@sato", "scope": "person", "term": "open"}), &dev, t).unwrap();
        let f = crate::presence::fleet(&dir, None, t);
        let row = |k: &str| f["rows"].as_array().unwrap().iter().find(|r| r["key"] == k).unwrap();
        let of = |k: &str| (row(k)["held"] == true, row(k)["obeys"] == true, row(k)["blocked"].is_object());
        assert_eq!(of("PC1@sato"), (true, true, true), "禁止の画面で止まっている");
        assert_eq!(of("PC2@sato"), (false, false, true), "古い版は印を読まないので、使い続けている");
        assert_eq!(of("PC1@ito"), (false, true, false));
        assert_eq!((&f["counts"]["active"], &f["counts"]["blocked"]), (&json!(2), &json!(2)), "止まっている PC は使用中に数えない");
        assert!(obeys("6.0.0") && obeys("") && !obeys("5.9.9"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn follows_its_copy_while_the_share_is_away() {
        let (dir, home) = place("copy");
        let dev = who("dev", "PC9", true);
        let t = at("2026-12-26T09:00:00");
        let me = who("sato", "PC1", false);
        assert!(mine(&home, None, &me, t).is_none(), "止められたことの無い PC は、届かなくても使える");
        block(&dir, &json!({"key": "PC1@sato", "term": "1h"}), &dev, t).unwrap();
        assert!(mine(&home, None, &me, t).is_none(), "まだ知らない");
        assert_eq!(mine(&home, Some(&dir), &me, t).unwrap()["copy"], Value::Null);
        // 届かなくなっても写しに従う。期限は過ぎれば効かない。ほかの人には効かない
        assert_eq!(mine(&home, None, &me, t).unwrap()["copy"], true);
        assert!(mine(&home, None, &who("ito", "PC1", false), t).is_none());
        assert!(mine(&home, None, &me, at("2026-12-26T10:00:00")).is_none());
        assert!(from_copy(&home, "sato", "PC1", t).is_some());
        // 許可が届けば写しも消える。開発者になったときも消える
        allow(&dir, "PC1@sato", &dev, t).unwrap();
        assert!(mine(&home, Some(&dir), &me, t).is_none() && !home.join(COPY).exists());
        block(&dir, &json!({"key": "PC1@sato", "term": "open"}), &dev, t).unwrap();
        assert!(mine(&home, Some(&dir), &me, t).is_some() && home.join(COPY).exists());
        assert!(mine(&home, Some(&dir), &who("sato", "PC1", true), t).is_none() && !home.join(COPY).exists());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
