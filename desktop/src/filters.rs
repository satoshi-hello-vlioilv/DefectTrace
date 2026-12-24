//! 欠陥のフィルタ（ロットの画像一覧を、DETECT_INFO の項目〈長さ・幅・面積・縦横比・分類・面 など〉で絞る）。
//!
//! フィルタ 1 つ = 名前と条件の並び（{field, op, v, v2}）と、条件のつなぎ方（all: すべて満たす／どれか）。
//! 使うときは、選んだフィルタを全部重ねる（どれも満たす欠陥の画像だけを出す）。
//! 置き場は 3 つ（scope）:
//! - 既定（def）: 共有の置き場 <更新の置き場のアプリのフォルダ>\shared\filters-default.json。書けるのは開発者（Config::who）だけ
//! - 共有（share）: 同じ所の filters-shared.json。だれでも書ける
//! - 自分（mine）: この PC の作業場所の filters.json
//!
//! 書くときは、書く直前に読み直して 1 つだけ入れ替え（ほかの人が同じ時に保存した物を消さない）、一時ファイルに書いてから置き換える。

use crate::dat::{Dat, Rec};
use crate::keep;
use crate::shelf::Shelf;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::Mutex;

/// 登録した条件の鍵（置き場:id）。
pub fn key_of(f: &Value) -> String {
    format!("{}:{}", f["scope"].as_str().unwrap_or(""), f["id"].as_str().unwrap_or(""))
}

pub const SCOPES: [&str; 3] = ["def", "share", "mine"];
const OPS: [&str; 8] = [">=", "<=", ">", "<", "=", "!=", "between", "in"];

/// 読む → 直す → 書く の間の鍵（同時に来た保存・消すが、互いの分を消さないように）。
static EDIT: Mutex<()> = Mutex::new(());

/// 置き場ごとのファイル。
pub struct Store {
    /// 作業場所（自分の条件）
    pub home: PathBuf,
    /// 共有の置き場（届かなければ None。既定・共有は読めず、書けない）
    pub shared: Option<PathBuf>,
}

fn shape(v: &Value) -> Result<(), String> {
    keep::objects(&v["filters"])
}

impl Store {
    fn file(&self, scope: &str) -> Result<PathBuf, String> {
        match scope {
            "mine" => Ok(self.home.join("filters.json")),
            "def" | "share" => self
                .shared
                .as_ref()
                .map(|d| d.join(if scope == "def" { "filters-default.json" } else { "filters-shared.json" }))
                .ok_or_else(|| "共有の置き場に届きません（既定・共有のフィルタは、更新の置き場〈BOX〉に置きます）".into()),
            _ => Err(format!("置き場 {scope} は知りません（def・share・mine）")),
        }
    }

    fn read(&self, scope: &str) -> Result<Vec<Value>, String> {
        let f = self.file(scope)?;
        let list = |v: &Value| v["filters"].as_array().cloned().unwrap_or_default();
        if scope == "mine" {
            // 自分の物は控えで守る（共有の物は、壊れたら上書きを断り、フィルタの窓で言う）
            let got = keep::load(&f, "自分のフィルタ", keep::By::App, shape);
            return match got.writable {
                true => Ok(got.value.as_ref().map(list).unwrap_or_default()),
                false => Err(format!("{}: 開けません", f.display())),
            };
        }
        self.shelf(scope)?.read()
    }

    /// 既定・共有の一覧（共有から消えたら、この PC の写しで続ける: shelf.rs）。
    fn shelf(&self, scope: &str) -> Result<Shelf<'static>, String> {
        let (what, fix, copy) = match scope {
            "def" => ("既定のフィルタ", "開発者が既定のフィルタを保存すると、共有へ戻ります", "shared-filters-default.json"),
            _ => ("共有のフィルタ", "だれかが共有のフィルタを保存すると、共有へ戻ります", "shared-filters.json"),
        };
        Ok(Shelf { file: self.file(scope)?, key: "filters", what, fix, copy: self.home.join(keep::BACKUP).join(copy) })
    }

    fn write(&self, scope: &str, list: &[Value]) -> Result<(), String> {
        if scope == "mine" {
            keep::save(&self.file(scope)?, &json!({"schema": 1, "filters": list}))
        } else {
            self.shelf(scope)?.write(list)
        }
    }

    /// 全部の置き場のフィルタ（scope を付ける）と、読めなかった理由。
    pub fn list(&self) -> Value {
        let (mut all, mut problems) = (vec![], vec![]);
        for sc in SCOPES {
            match self.read(sc) {
                Ok(v) => all.extend(v.into_iter().map(|mut f| {
                    f["scope"] = json!(sc);
                    f
                })),
                Err(e) if sc != "mine" && self.shared.is_none() => {
                    if !problems.contains(&e) {
                        problems.push(e)
                    }
                }
                Err(e) => problems.push(e),
            }
        }
        json!({"filters": all, "problems": problems, "shared": self.shared})
    }

    /// 保存する（id が同じ物を置き換える。無ければ足す）。既定は開発者だけ。→ 保存したフィルタ
    pub fn save(&self, scope: &str, f: &Value, by: &str, developer: bool) -> Result<Value, String> {
        if scope == "def" && !developer {
            return Err("既定のフィルタを決められるのは開発者だけです（共有か自分に保存してください）".into());
        }
        let mut f = check(f)?;
        let id = match f["id"].as_str() {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => format!("f{}", chrono::Local::now().format("%Y%m%d%H%M%S%3f")),
        };
        f["id"] = json!(id);
        f["by"] = json!(by);
        f["at"] = json!(chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string());
        let _edit = EDIT.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = self.read(scope)?;
        list.retain(|x| x["id"].as_str() != Some(id.as_str()));
        list.push(f.clone());
        self.write(scope, &list)?;
        f["scope"] = json!(scope);
        Ok(f)
    }

    /// 消す。既定は開発者だけ。
    pub fn delete(&self, scope: &str, id: &str, developer: bool) -> Result<Value, String> {
        if scope == "def" && !developer {
            return Err("既定のフィルタを消せるのは開発者だけです".into());
        }
        let _edit = EDIT.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = self.read(scope)?;
        let n = list.len();
        list.retain(|x| x["id"].as_str() != Some(id));
        if list.len() == n {
            return Err("そのフィルタはありません（もう消したかもしれません）".into());
        }
        self.write(scope, &list)?;
        Ok(json!({"deleted": id}))
    }
}

/// 形を確かめて、要る所だけにする（名前・つなぎ方・条件）。
pub fn check(f: &Value) -> Result<Value, String> {
    let name = f["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return Err("フィルタの名前を入れてください".into());
    }
    let conds = f["conds"].as_array().cloned().unwrap_or_default();
    if conds.is_empty() {
        return Err("条件を 1 つ以上入れてください".into());
    }
    let mut out = vec![];
    for c in conds {
        let field = c["field"].as_str().unwrap_or("").trim();
        let op = c["op"].as_str().unwrap_or("");
        if field.is_empty() || !OPS.contains(&op) {
            return Err(format!("条件の項目か比べ方が正しくありません（{c}）"));
        }
        let num = |k: &str| c[k].as_f64().or_else(|| c[k].as_str().and_then(|s| s.trim().parse().ok()));
        let mut o = Map::new();
        o.insert("field".into(), json!(field));
        o.insert("op".into(), json!(op));
        match op {
            "in" => {
                let vs: Vec<f64> = c["v"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                if vs.is_empty() {
                    return Err(format!("「{field}」の選ぶ値がありません"));
                }
                o.insert("v".into(), json!(vs));
            }
            "between" => {
                let (Some(a), Some(b)) = (num("v"), num("v2")) else {
                    return Err(format!("「{field}」の範囲の数を入れてください"));
                };
                o.insert("v".into(), json!(a.min(b)));
                o.insert("v2".into(), json!(a.max(b)));
            }
            _ => {
                let Some(a) = num("v") else { return Err(format!("「{field}」の数を入れてください")) };
                o.insert("v".into(), json!(a));
            }
        }
        out.push(Value::Object(o));
    }
    Ok(json!({"id": f["id"], "name": name, "all": f["all"] != false, "conds": out, "note": f["note"].as_str().unwrap_or("")}))
}

/// 欠陥 1 つが条件 1 つを満たすか（値の無い・数でない欠陥は満たさない）。
fn meets(det: &Dat, r: &Rec, c: &Value) -> bool {
    let Some(x) = det.get(r, c["field"].as_str().unwrap_or("")).and_then(|v| v.num()) else { return false };
    let v = c["v"].as_f64().unwrap_or(f64::NAN);
    match c["op"].as_str().unwrap_or("") {
        ">=" => x >= v,
        "<=" => x <= v,
        ">" => x > v,
        "<" => x < v,
        "=" => (x - v).abs() < 1e-9,
        "!=" => (x - v).abs() >= 1e-9,
        "between" => x >= v && x <= c["v2"].as_f64().unwrap_or(f64::NAN),
        "in" => c["v"].as_array().is_some_and(|a| a.iter().filter_map(Value::as_f64).any(|y| (x - y).abs() < 1e-9)),
        _ => false,
    }
}

/// 欠陥 1 つがフィルタ 1 つを満たすか。
pub fn passes(det: &Dat, r: &Rec, f: &Value) -> bool {
    let conds = f["conds"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if f["all"] == false {
        conds.iter().any(|c| meets(det, r, c))
    } else {
        conds.iter().all(|c| meets(det, r, c))
    }
}

/// 重ねたフィルタを全部満たす欠陥の番号（DETECT_INFO の並びの位置）。
pub fn select(det: &Dat, filters: &[Value]) -> Vec<usize> {
    det.records.iter().enumerate().filter(|(_, r)| filters.iter().all(|f| passes(det, r, f))).map(|(i, _)| i).collect()
}

/// 項目 1 つの分布（このロット。最小・最大と、間を bins 個に分けた数）。値の無い欠陥は数えない。
pub fn hist(det: &Dat, field: &str, bins: usize) -> Value {
    let xs: Vec<f64> = det.records.iter().filter_map(|r| det.get(r, field).and_then(|v| v.num())).filter(|x| x.is_finite()).collect();
    let (lo, hi) = xs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
    if xs.is_empty() {
        return json!({"n": 0, "min": null, "max": null, "bins": []});
    }
    let w = if hi > lo { (hi - lo) / bins as f64 } else { 1.0 };
    let mut c = vec![0usize; bins.max(1)];
    for x in &xs {
        c[(((x - lo) / w) as usize).min(bins.max(1) - 1)] += 1;
    }
    json!({"n": xs.len(), "min": lo, "max": hi, "bins": c})
}

/// 条件に使える項目（数の項目。名前と表示名）。
pub fn fields(det: &Dat) -> Vec<Value> {
    det.fields
        .iter()
        .filter(|f| {
            let t = f.typ.to_ascii_lowercase();
            f.cnt <= 1 && ["int", "single", "double", "float", "decimal", "byte", "short", "long"].iter().any(|k| t.contains(k))
        })
        .map(|f| json!({"name": f.name, "label": if f.label.is_empty() { f.name.clone() } else { f.label.clone() }}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_keeps_only_what_a_filter_needs() {
        assert!(check(&json!({"name": "", "conds": [{"field": "a", "op": ">=", "v": 1}]})).unwrap_err().contains("名前"));
        assert!(check(&json!({"name": "x", "conds": []})).unwrap_err().contains("条件"));
        assert!(check(&json!({"name": "x", "conds": [{"field": "a", "op": "~", "v": 1}]})).is_err(), "知らない比べ方");
        assert!(check(&json!({"name": "x", "conds": [{"field": "a", "op": ">=", "v": "abc"}]})).unwrap_err().contains("数"));
        let f =
            check(&json!({"name": " 長い ", "junk": 1, "conds": [{"field": "length_mm", "op": "between", "v": "20", "v2": 5}]})).unwrap();
        assert_eq!(f["name"], "長い");
        assert_eq!(f["conds"][0], json!({"field": "length_mm", "op": "between", "v": 5.0, "v2": 20.0}), "字の数も読み、範囲は小さい順に");
        assert_eq!(f["all"], true, "つなぎ方の既定は「すべて満たす」");
        assert!(f.get("junk").is_none());
    }

    /// 自分のフィルタが壊れた・消えたとき: 控えで続ける（黙って上書きしない）
    #[test]
    fn my_filters_come_back_from_the_copy() {
        let d = std::env::temp_dir().join(format!("dt-filters-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let s = Store { home: d.clone(), shared: None };
        let f = |n: &str| json!({"name": n, "conds": [{"field": "length_mm", "op": ">=", "v": 10}]});
        s.save("mine", &f("a"), "u", false).unwrap();
        let p = d.join("filters.json");
        for bad in [None, Some("{\"filters\": ["), Some("{}"), Some("{\"filters\": [1]}")] {
            match bad {
                None => std::fs::remove_file(&p).unwrap(),
                Some(b) => std::fs::write(&p, b).unwrap(),
            }
            let names: Vec<Value> = s.read("mine").unwrap().iter().map(|x| x["name"].clone()).collect();
            assert_eq!(names, vec![json!("a")], "{bad:?}");
        }
        s.save("mine", &f("b"), "u", false).unwrap();
        assert_eq!(s.read("mine").unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(d);
    }

    /// 共有のフィルタのファイルが消えたとき: 写しで続け、次の保存で全部戻る。置き場を変えたときは持ち込まない
    #[test]
    fn shared_filters_that_vanish_come_back_with_the_next_save() {
        let d = std::env::temp_dir().join(format!("dt-filters-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let s = Store { home: d.join("home"), shared: Some(d.join("shared")) };
        let f = |n: &str| json!({"name": n, "conds": [{"field": "length_mm", "op": ">=", "v": 10}]});
        assert!(s.read("share").unwrap().is_empty(), "初めては空");
        s.save("share", &f("a"), "u", false).unwrap();
        s.list();
        let p = d.join("shared").join("filters-shared.json");
        let told = || keep::problems().as_array().unwrap().iter().any(|x| x["what"] == "共有のフィルタ");
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap(); // フォルダごと
        assert_eq!(s.read("share").unwrap().len(), 1);
        assert!(told());
        s.save("share", &f("b"), "u", false).unwrap();
        assert_eq!(s.read("share").unwrap().len(), 2);
        assert!(!told());
        assert!(Store { home: d.join("home"), shared: Some(d.join("other")) }.read("share").unwrap().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn three_places_and_only_developers_write_the_defaults() {
        let d = std::env::temp_dir().join(format!("dt-filters-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let s = Store { home: d.join("home"), shared: Some(d.join("box").join("shared")) };
        let f = json!({"name": "大きい欠陥", "conds": [{"field": "length_mm", "op": ">=", "v": 10}]});
        assert!(s.save("def", &f, "u1", false).unwrap_err().contains("開発者"), "開発者でなければ既定は書けない");
        let a = s.save("def", &f, "dev", true).unwrap();
        s.save("share", &json!({"name": "面積", "conds": [{"field": "area_mm", "op": ">=", "v": 5}]}), "u1", false).unwrap();
        s.save("mine", &json!({"name": "細い", "conds": [{"field": "vh_rate", "op": ">=", "v": 3}]}), "u1", false).unwrap();
        let l = s.list();
        let names: Vec<(String, String)> = l["filters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| (x["scope"].as_str().unwrap().into(), x["name"].as_str().unwrap().into()))
            .collect();
        assert_eq!(names, [("def".into(), "大きい欠陥".into()), ("share".into(), "面積".into()), ("mine".into(), "細い".into())]);
        // 同じ id で保存すると置き換える（増えない）
        let mut b = a.clone();
        b["name"] = json!("大きい欠陥 2");
        s.save("def", &b, "dev", true).unwrap();
        assert_eq!(s.read("def").unwrap().len(), 1);
        assert_eq!(s.read("def").unwrap()[0]["name"], "大きい欠陥 2");
        assert!(s.delete("def", a["id"].as_str().unwrap(), false).is_err(), "開発者でなければ既定は消せない");
        s.delete("def", a["id"].as_str().unwrap(), true).unwrap();
        assert!(s.read("def").unwrap().is_empty());
        // 共有の置き場に届かない PC: 自分のは使え、既定・共有は理由を 1 つだけ添える
        let off = Store { home: d.join("home"), shared: None };
        let l = off.list();
        assert_eq!((l["filters"].as_array().unwrap().len(), l["problems"].as_array().unwrap().len()), (1, 1), "{l}");
        assert!(off.save("share", &f, "u1", false).unwrap_err().contains("届きません"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 続けて保存した 2 件が同時に走っても、どちらも残る（読む → 足す → 書く の間に割り込ませない）。
    #[test]
    fn saves_at_the_same_time_all_stay() {
        let d = std::env::temp_dir().join(format!("dt-filters-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let st = Store { home: d.clone(), shared: None };
        std::thread::scope(|s| {
            for i in 0..8 {
                let st = &st;
                s.spawn(move || {
                    let f = json!({"id": format!("s{i}"), "name": format!("条件 {i}"), "all": true, "conds": [{"field": "area_mm", "op": ">=", "v": "2"}]});
                    st.save("mine", &f, "", false).unwrap();
                });
            }
        });
        assert_eq!(st.list()["filters"].as_array().map(Vec::len), Some(8));
        let _ = std::fs::remove_dir_all(&d);
    }
}
