//! 品質異常（品質データの一覧。LotScope の「品質異常」の表示の仕組みを移した物。版 5.3.0）。
//!
//! 品質データ（共有の .sqlite3。設定 `quality.source`。既定は LotScope と同じ元）を手元へ写し（mirror.rs）、写しだけを SQL で引く（sql.rs）。
//! 絞り込み（検索・条件・値を選ぶ）・並べ替え・頁は SQL で行う（数万行でも、画面には 1 頁ずつ）。
//! 計算列（表示列の設定の式）は SQL の関数にし、並べ替え・条件にも使える（式の計算は中身の `formula::Calc` の 1 か所）。
//!
//! 問い合わせ（答えは JSON。失敗は {error, kind}）:
//! - `POST /api/quality {table, page, page_size, search, filters, sorts, calc}` → 1 頁
//!   `{table, tables, columns, lotColumn, dateColumns, rows: [[字|null…]…], count, page, page_size, range, sorts, dateHints, calcColumns, source}`
//! - `POST /api/quality/values {…同じ…, column, key, find}` → 列の値（重複なし）と件数 `{values: [{value, count, all}], truncated}`
//! - `POST /api/quality/refresh` → 元をすぐ確かめる（変わっていれば写す）→ `{source}`
//! - `GET /api/quality/source` → 元の様子（設定の元ファイル・元の更新時刻・写した時刻・写せなかった理由・古いか）

pub mod mirror;
pub mod sample;
pub mod sql;

use crate::app::Reply;
use crate::config::Config;
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

/// 設定の既定（LotScope の lot_list と同じ元・同じ間）
pub fn default_settings() -> Value {
    json!({
        "source": r"\\Nlmsrvngy03\Read\【New】仕掛\台帳\SIKADEF.sqlite3",
        "table": "",
        "refresh_seconds": 60,
        "stale_hours": 36,
        "page_size": 500,
    })
}

pub struct Quality {
    mirror: mirror::Mirror,
}

/// 設定（元ファイル・表・確かめる間・古さのしきい・頁の行数）
struct Conf {
    source: String,
    table: String,
    interval: Duration,
    stale_hours: f64,
    page_size: i64,
}

fn conf(cfg: &Config) -> Conf {
    let d = default_settings();
    let q = &cfg.v["quality"];
    let pick = |k: &str| if q[k].is_null() { d[k].clone() } else { q[k].clone() };
    let s = |k: &str| sql::strip(pick(k).as_str().unwrap_or("")).trim_matches('"').to_string();
    let n = |k: &str| pick(k).as_f64().unwrap_or_else(|| d[k].as_f64().unwrap_or(0.));
    Conf {
        source: s("source"),
        table: s("table"),
        interval: Duration::from_secs_f64(n("refresh_seconds").clamp(10., 86_400.)),
        stale_hours: n("stale_hours"),
        page_size: n("page_size") as i64,
    }
}

fn fail(status: u16, msg: &str, kind: &str) -> Reply {
    Reply { status, ..Reply::json(&json!({"error": msg, "kind": kind})) }
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

impl Quality {
    /// home … 作業場所（写しは home/quality に置く）
    pub fn new(home: &std::path::Path) -> Quality {
        Quality { mirror: mirror::Mirror::new(home.join("quality")) }
    }

    /// 元の様子（古いか: 元の更新時刻が stale_hours より前）
    fn source(&self, c: &Conf) -> Value {
        let mut v = self.mirror.info();
        v["configured"] = json!(c.source);
        let now = chrono::Local::now().timestamp() as f64;
        v["stale"] = json!(c.stale_hours > 0. && v["modified"].as_f64().is_some_and(|m| now - m > c.stale_hours * 3600.));
        v["staleHours"] = json!(c.stale_hours);
        v
    }

    fn path(&self, c: &Conf, force: bool) -> Result<PathBuf, Reply> {
        if c.source.is_empty() {
            return Err(fail(
                503,
                "品質データの元ファイルが決まっていません。「設定」の quality.source に共有の .sqlite3 の場所を入れてください。",
                "no_source",
            ));
        }
        self.mirror.ensure(&c.source, c.interval, force).map_err(|e| fail(503, &e, "unreachable"))
    }

    pub fn handle(&self, method: &str, path: &str, body: &Value, cfg: &Config) -> Option<Reply> {
        let c = conf(cfg);
        let r = match (method, path) {
            ("POST", "/api/quality") => self.path(&c, false).and_then(|p| {
                let a = sql::Ask::of(body, c.page_size);
                let mut v = sql::query(&p, &a, &c.table, today()).map_err(|e| fail(503, &e, "query"))?;
                v["source"] = self.source(&c);
                Ok(Reply::json(&v))
            }),
            ("POST", "/api/quality/values") => self.path(&c, false).and_then(|p| {
                let a = sql::Ask::of(body, c.page_size);
                let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
                sql::values(&p, &a, &s("column"), &s("key"), &s("find"), &c.table, today())
                    .map(|v| Reply::json(&v))
                    .map_err(|e| fail(400, &e, "query"))
            }),
            ("POST", "/api/quality/refresh") => {
                let r = self.path(&c, true);
                let mut v = json!({"source": self.source(&c)});
                if let Err(e) = r {
                    v["error"] = serde_json::from_slice::<Value>(&e.body).unwrap_or(Value::Null)["error"].clone();
                }
                Ok(Reply::json(&v))
            }
            ("GET", "/api/quality/source") => Ok(Reply::json(&json!({"source": self.source(&c)}))),
            _ => return None,
        };
        Some(r.unwrap_or_else(|e| e))
    }
}
