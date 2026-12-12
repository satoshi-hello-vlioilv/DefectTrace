//! フィルタの条件の形と字（窓の作る所・帯の札・登録した条件の並びで同じ言葉）。画面に依らないので試験で確かめる。

use serde_json::{json, Value};

/// 置き場の短い名前と長い名前（版 4.14 の SC・SC_LONG）。
pub const SCOPES: [(&str, &str, &str); 3] = [("def", "既定", "開発者が決めた"), ("share", "共有", "だれでも"), ("mine", "自分", "この PC")];

/// 比べ方（値・見せる字）。
pub const OPS: [(&str, &str); 6] = [(">=", "≥"), ("<=", "≤"), ("=", "="), ("!=", "≠"), ("between", "範囲"), ("in", "のどれか")];

pub fn scope_short(sc: &str) -> &'static str {
    SCOPES.iter().find(|s| s.0 == sc).map(|s| s.1).unwrap_or("今だけ")
}

pub fn op_text(op: &str) -> String {
    OPS.iter().find(|o| o.0 == op).map(|o| o.1.to_string()).unwrap_or_else(|| op.to_string())
}

/// 登録した条件の鍵（置き場:id）。
pub fn key_of(f: &Value) -> String {
    format!("{}:{}", f["scope"].as_str().unwrap_or(""), f["id"].as_str().unwrap_or(""))
}

/// 数を JavaScript と同じ見た目で（2 を 2.0 にしない）。
pub fn js_num(v: &Value) -> String {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(x) if x.fract() == 0.0 && x.abs() < 1e15 => format!("{}", x as i64),
            Some(x) => format!("{x}"),
            None => n.to_string(),
        },
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// 分布の目盛りの数（版 4.14 の fmt: 100 以上は整数・1 以上は 1 桁・それ未満は 3 桁）。
pub fn fmt_axis(x: f64) -> String {
    if x.abs() >= 100.0 {
        format!("{x:.0}")
    } else if x.abs() >= 1.0 {
        format!("{x:.1}")
    } else {
        format!("{x:.3}")
    }
}

/// 条件の字を作るのに要る物（項目の表示名・分類と面の名前）。
pub struct Names<'a> {
    pub fields: &'a [(String, String)],
    pub kinds: &'a Value,
    pub sides: &'a Value,
}

impl Names<'_> {
    pub fn field(&self, name: &str) -> String {
        self.fields.iter().find(|f| f.0 == name).map(|f| f.1.clone()).unwrap_or_else(|| name.to_string())
    }
    /// 分類（kindID）・面（group）は名前で、ほかは数のまま。
    pub fn value(&self, field: &str, v: &Value) -> String {
        let one = |x: &Value| {
            let k = js_num(x);
            let names = match field {
                "kindID" => self.kinds,
                "group" => self.sides,
                _ => &Value::Null,
            };
            names[&k]["name"].as_str().map(str::to_string).unwrap_or(k)
        };
        match v {
            Value::Array(a) => a.iter().map(one).collect::<Vec<_>>().join("・"),
            x => one(x),
        }
    }
    pub fn cond(&self, c: &Value) -> String {
        let field = c["field"].as_str().unwrap_or("");
        let (op, v) = (c["op"].as_str().unwrap_or(""), &c["v"]);
        match op {
            "in" => {
                let many = v.as_array().is_some_and(|a| a.len() > 1);
                format!("{}が {}{}", self.field(field), self.value(field, v), if many { " のどれか" } else { "" })
            }
            "between" => format!("{} {}〜{}", self.field(field), js_num(v), js_num(&c["v2"])),
            _ => format!("{} {} {}", self.field(field), op_text(op), self.value(field, v)),
        }
    }
    pub fn filter(&self, f: &Value) -> String {
        let join = if f["all"] == false { " または " } else { " かつ " };
        f["conds"].as_array().map(|a| a.iter().map(|c| self.cond(c)).collect::<Vec<_>>().join(join)).unwrap_or_default()
    }
}

/// 作っている条件 1 つ。v・v2 は数か ""（まだ入れていない）、in は数の並び。
#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    pub field: String,
    pub op: String,
    pub v: Value,
    pub v2: Value,
}

impl Cond {
    pub fn new(field: &str, op: &str) -> Cond {
        Cond { field: field.into(), op: op.into(), v: if op == "in" { json!([]) } else { json!("") }, v2: json!("") }
    }
    pub fn ready(&self) -> bool {
        if self.field.is_empty() {
            return false;
        }
        if self.op == "in" {
            return self.v.as_array().is_some_and(|a| !a.is_empty());
        }
        self.v != "" && (self.op != "between" || self.v2 != "")
    }
    pub fn to_json(&self) -> Value {
        let mut o = json!({"field": self.field, "op": self.op, "v": self.v});
        if self.op == "between" {
            o["v2"] = self.v2.clone();
        }
        o
    }
    /// 分布の棒 x が当てはまるか（w は棒の幅。= と ≠ は棒 1 本の幅で見る）。
    pub fn covers(&self, x: f64, w: f64) -> bool {
        let (Some(v), v2) = (self.v.as_f64(), self.v2.as_f64()) else { return false };
        match self.op.as_str() {
            ">=" => x >= v,
            "<=" => x <= v,
            ">" => x > v,
            "<" => x < v,
            "between" => v2.is_some_and(|v2| x >= v && x <= v2),
            "=" => (x - v).abs() < w,
            "!=" => (x - v).abs() >= w,
            _ => false,
        }
    }
}

/// 作っている条件（窓の真ん中）。
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub id: String,
    pub name: String,
    pub all: bool,
    pub conds: Vec<Cond>,
}

impl Edit {
    /// 新しく（長さがあれば長さ ≥、無ければ 1 つ目の項目）。
    pub fn blank(fields: &[(String, String)]) -> Edit {
        let f = if fields.iter().any(|f| f.0 == "length_mm") { "length_mm" } else { fields.first().map(|f| f.0.as_str()).unwrap_or("") };
        Edit { id: String::new(), name: String::new(), all: true, conds: vec![Cond::new(f, ">=")] }
    }
    /// 登録した条件を直す。
    pub fn from_json(f: &Value) -> Edit {
        let conds = f["conds"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| Cond {
                        field: c["field"].as_str().unwrap_or("").into(),
                        op: c["op"].as_str().unwrap_or(">=").into(),
                        v: if c["v"].is_null() { json!("") } else { c["v"].clone() },
                        v2: if c["v2"].is_null() { json!("") } else { c["v2"].clone() },
                    })
                    .collect()
            })
            .unwrap_or_default();
        Edit { id: f["id"].as_str().unwrap_or("").into(), name: f["name"].as_str().unwrap_or("").into(), all: f["all"] != false, conds }
    }
    pub fn ready(&self) -> bool {
        !self.conds.is_empty() && self.conds.iter().all(Cond::ready)
    }
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "name": self.name, "all": self.all, "conds": self.conds.iter().map(Cond::to_json).collect::<Vec<_>>()})
    }
}

/// 入れた字を値にする（空は ""・数でなければ ""）。
pub fn parse_num(s: &str) -> Value {
    s.trim().parse::<f64>().ok().filter(|x| x.is_finite()).map(|x| json!(x)).unwrap_or(json!(""))
}

/// 「1,2,3」を数の並びに。
pub fn parse_list(s: &str) -> Value {
    json!(s.split([',', ' ', '、']).filter_map(|x| x.trim().parse::<f64>().ok()).collect::<Vec<_>>())
}

/// 例から作る（押すと作る所に条件の形が入り、値を入れるだけにする。このロットにある項目だけを出す）。
pub const EXAMPLES: [(&str, &str, &str, &str); 6] = [
    ("長さ ≥ ○ mm（長い欠陥）", "長い欠陥", "length_mm", ">="),
    ("面積 ≥ ○ mm²（大きい欠陥）", "大きい欠陥", "area_mm", ">="),
    ("幅 ≥ ○ mm（幅の広い欠陥）", "幅の広い欠陥", "width_mm", ">="),
    ("分類で選ぶ（穴・キズ など）", "分類", "kindID", "in"),
    ("表面だけ・裏面だけ", "面", "group", "in"),
    ("幅方向の場所 ○〜○ mm", "場所", "x_mm", "between"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn names<'a>(fields: &'a [(String, String)], kinds: &'a Value, sides: &'a Value) -> Names<'a> {
        Names { fields, kinds, sides }
    }

    #[test]
    fn conditions_read_like_before() {
        let fields = vec![("length_mm".to_string(), "長さ".to_string())];
        let (kinds, sides) = (json!({"1": {"name": "穴"}, "2": {"name": "キズ"}}), json!({"0": {"name": "表面"}}));
        let n = names(&fields, &kinds, &sides);
        assert_eq!(n.cond(&json!({"field": "length_mm", "op": ">=", "v": 2.0})), "長さ ≥ 2", "2 を 2.0 にしない");
        assert_eq!(n.cond(&json!({"field": "length_mm", "op": "between", "v": 1.5, "v2": 3})), "長さ 1.5〜3");
        assert_eq!(n.cond(&json!({"field": "kindID", "op": "in", "v": [1, 2]})), "kindIDが 穴・キズ のどれか");
        assert_eq!(n.cond(&json!({"field": "group", "op": "in", "v": [0]})), "groupが 表面");
        let f = json!({"all": false, "conds": [{"field": "length_mm", "op": "<=", "v": 1}, {"field": "x", "op": "!=", "v": 0}]});
        assert_eq!(n.filter(&f), "長さ ≤ 1 または x ≠ 0");
    }

    #[test]
    fn a_condition_is_ready_once_its_values_are_in() {
        let mut c = Cond::new("length_mm", "between");
        assert!(!c.ready());
        c.v = parse_num("1");
        assert!(!c.ready(), "範囲は 2 つとも");
        c.v2 = parse_num(" 5 ");
        assert!(c.ready());
        assert_eq!(c.to_json(), json!({"field": "length_mm", "op": "between", "v": 1.0, "v2": 5.0}));
        assert_eq!(parse_num("abc"), json!(""));
        assert_eq!(parse_list("1, 2 3"), json!([1.0, 2.0, 3.0]));
        let e = Edit::blank(&[("a".into(), "A".into()), ("length_mm".into(), "長さ".into())]);
        assert_eq!(e.conds[0].field, "length_mm", "長さがあれば長さから");
    }

    #[test]
    fn the_histogram_shades_what_matches() {
        let mut c = Cond::new("x", ">=");
        c.v = json!(5);
        assert!(c.covers(6.0, 1.0) && !c.covers(4.0, 1.0));
        c.op = "=".into();
        assert!(c.covers(5.5, 1.0) && !c.covers(7.0, 1.0));
        assert_eq!((fmt_axis(250.0), fmt_axis(2.5), fmt_axis(0.25)), ("250".into(), "2.5".into(), "0.250".into()));
    }
}
