//! Parquet のデータ元（実績・品質の主力の形）。Parquet のファイルを、アプリが SQLite の行として扱う値に写す
//! （型の写し方は LotScope の desktop/src/parquet_src.rs と同じ。同じファイルが 2 つのアプリで同じ字に見える）。
//!
//! - 一覧に出す設備は、手元へ写した `.parquet` を SQLite に変えてから（to_sqlite）、いまの SQL の道（sql.rs）で引く
//! - ロットの横断履歴（history.rs）は変えずに、要る列だけを読む（scan。Parquet は列ごとに詰めてあるので、数本の列なら速い）。
//!   行の番号は「何行目か（1 から）」で、SQLite に変えた表の rowid と同じになる
//!
//! 型の写し方（SQLite の 5 つの型へ。宣言型は付けない〈型の寄せで '007' が 7 に変わらないよう〉）:
//! - 整数 → 整数（i64 に入らない符号なしは字）・真偽 → 1・0・小数 → 小数（16・32 ビットは短い 10 進の字を経る: 0.1f32 → 0.1。NaN は空）
//! - 10 進 → 小数点以下があれば小数、無ければ整数（入らなければ桁の字）・字と辞書（pandas の category）→ 字・バイナリ → BLOB
//! - 日付 → 「YYYY-MM-DD」・日時 → 「YYYY-MM-DD HH:MM:SS」（秒未満があれば続ける。時差の付いた日時はこの PC の時刻に直す）
//! - 時刻 → 「HH:MM:SS」・期間 → 秒の小数・入れ子 → JSON の字・そのほか → Arrow の見せ方の字
//! - 列の名前: 空は「列n」。ASCII の大文字小文字を同じと見て重なる名前と、SQLite が行の番号に使う名前（rowid など）は「_2」…を足す

use super::sql::{qi, sql_err};
use ::parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use ::parquet::arrow::ProjectionMask;
use arrow_array::cast::AsArray;
use arrow_array::types::*;
use arrow_array::{Array, ArrayRef, RecordBatchReader};
use arrow_schema::{DataType, TimeUnit};
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

/// 一度に読む行の数
const BATCH: usize = 8192;
/// 列の種類を見分けるための、先頭の行の数
const HEAD_ROWS: usize = 200;
/// SQLite の表の列の上限（SQLITE_MAX_COLUMN の既定）
const MAX_COLUMNS: usize = 2000;
/// SQLite が行の番号に使う名（列の名に使うと、行の番号でなく列の値を引く）
const ROWID_NAMES: [&str; 3] = ["rowid", "oid", "_rowid_"];

/// .parquet のファイルか（拡張子で見る。大文字小文字を見ない）
pub fn is_parquet(path: &Path) -> bool {
    path.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("parquet"))
}

/// 書き終えた Parquet か（末尾の情報が読めるか。書いている途中のファイルは末尾が欠ける）。だめなら理由
pub fn check(path: &Path) -> Option<String> {
    open(path).and_then(|b| column_names(b.schema())).err()
}

fn open(path: &Path) -> Result<ParquetRecordBatchReaderBuilder<std::fs::File>, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    ParquetRecordBatchReaderBuilder::try_new(f).map_err(|e| format!("Parquet として読めません: {e}"))
}

/// 写しの表の列の名前。列が 1 本も無い・SQLite の上限を超える Parquet は写せない
fn column_names(schema: &arrow_schema::Schema) -> Result<Vec<String>, String> {
    let n = schema.fields().len();
    if n == 0 {
        return Err("列が 1 本もありません".into());
    }
    if n > MAX_COLUMNS {
        return Err(format!("列が多すぎます（{n} 本。読めるのは {MAX_COLUMNS} 本まで）"));
    }
    Ok(unique_names(schema.fields().iter().map(|f| f.name().as_str())))
}

fn unique_names<'a>(fields: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen: std::collections::HashSet<String> = ROWID_NAMES.iter().map(|x| x.to_string()).collect();
    fields
        .enumerate()
        .map(|(i, f)| {
            let base = if f.trim().is_empty() { format!("列{}", i + 1) } else { f.to_string() };
            let mut name = base.clone();
            let mut k = 2;
            while !seen.insert(name.to_ascii_lowercase()) {
                name = format!("{base}_{k}");
                k += 1;
            }
            name
        })
        .collect()
}

/// 全部の列の名前（末尾の情報だけを読む）
pub fn columns(path: &Path) -> Result<Vec<String>, String> {
    column_names(open(path)?.schema())
}

/// want の列（名前）だけを読み、1 行ずつ each（行の番号〈1 から〉, want の順の値）へ渡す
pub fn scan(path: &Path, want: &[String], mut each: impl FnMut(i64, &[Sql]) -> Result<(), String>) -> Result<(), String> {
    let b = open(path)?;
    let names = column_names(b.schema())?;
    let at: Vec<usize> =
        want.iter().map(|w| names.iter().position(|n| n == w).ok_or(format!("列「{w}」がありません"))).collect::<Result<_, _>>()?;
    // 読む列はファイルの順に並ぶので、want の何番目がどこに来るかを引いておく
    let mut order = at.clone();
    order.sort_unstable();
    order.dedup();
    let place: Vec<usize> = at.iter().map(|i| order.iter().position(|o| o == i).unwrap_or(0)).collect();
    let mask = ProjectionMask::roots(b.parquet_schema(), order);
    let reader = b.with_projection(mask).with_batch_size(BATCH).build().map_err(|e| e.to_string())?;
    let mut n = 0i64;
    let mut row = Vec::with_capacity(want.len());
    for batch in reader {
        let batch = batch.map_err(|e| e.to_string())?;
        for i in 0..batch.num_rows() {
            n += 1;
            row.clear();
            row.extend(place.iter().map(|&k| cell(batch.column(k).as_ref(), i)));
            each(n, &row)?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ 値の写し方

/// 1 つのセルを SQLite の値へ（写し方は冒頭の説明）
fn cell(a: &dyn Array, i: usize) -> Sql {
    if a.is_null(i) {
        return Sql::Null;
    }
    macro_rules! int {
        ($t:ty) => {
            Sql::Integer(a.as_primitive::<$t>().value(i) as i64)
        };
    }
    match a.data_type() {
        DataType::Null => Sql::Null,
        DataType::Boolean => Sql::Integer(a.as_boolean().value(i) as i64),
        DataType::Int8 => int!(Int8Type),
        DataType::Int16 => int!(Int16Type),
        DataType::Int32 => int!(Int32Type),
        DataType::Int64 => int!(Int64Type),
        DataType::UInt8 => int!(UInt8Type),
        DataType::UInt16 => int!(UInt16Type),
        DataType::UInt32 => int!(UInt32Type),
        DataType::UInt64 => {
            let v = a.as_primitive::<UInt64Type>().value(i);
            i64::try_from(v).map(Sql::Integer).unwrap_or_else(|_| Sql::Text(v.to_string()))
        }
        DataType::Float16 => real(short_f16(a.as_primitive::<Float16Type>().value(i).to_f32())),
        DataType::Float32 => real(short_f64(a.as_primitive::<Float32Type>().value(i))),
        DataType::Float64 => real(a.as_primitive::<Float64Type>().value(i)),
        DataType::Decimal32(_, s) => decimal(a.as_primitive::<Decimal32Type>().value(i) as i128, *s),
        DataType::Decimal64(_, s) => decimal(a.as_primitive::<Decimal64Type>().value(i) as i128, *s),
        DataType::Decimal128(_, s) => decimal(a.as_primitive::<Decimal128Type>().value(i), *s),
        DataType::Decimal256(_, s) => {
            let v = a.as_primitive::<Decimal256Type>().value(i);
            match v.to_i128() {
                Some(x) => decimal(x, *s),
                None => decimal_text(&v.to_string(), *s),
            }
        }
        DataType::Utf8 => Sql::Text(a.as_string::<i32>().value(i).to_string()),
        DataType::LargeUtf8 => Sql::Text(a.as_string::<i64>().value(i).to_string()),
        DataType::Utf8View => Sql::Text(a.as_string_view().value(i).to_string()),
        DataType::Binary => Sql::Blob(a.as_binary::<i32>().value(i).to_vec()),
        DataType::LargeBinary => Sql::Blob(a.as_binary::<i64>().value(i).to_vec()),
        DataType::BinaryView => Sql::Blob(a.as_binary_view().value(i).to_vec()),
        DataType::FixedSizeBinary(_) => Sql::Blob(a.as_fixed_size_binary().value(i).to_vec()),
        DataType::Date32 => Sql::Text(date_text(a.as_primitive::<Date32Type>().value(i) as i64)),
        DataType::Date64 => Sql::Text(date_text(a.as_primitive::<Date64Type>().value(i).div_euclid(86_400_000))),
        DataType::Timestamp(u, tz) => {
            let (v, per) = match u {
                TimeUnit::Second => (a.as_primitive::<TimestampSecondType>().value(i), 1),
                TimeUnit::Millisecond => (a.as_primitive::<TimestampMillisecondType>().value(i), 1_000),
                TimeUnit::Microsecond => (a.as_primitive::<TimestampMicrosecondType>().value(i), 1_000_000),
                TimeUnit::Nanosecond => (a.as_primitive::<TimestampNanosecondType>().value(i), 1_000_000_000),
            };
            Sql::Text(stamp_text(v, per, tz.is_some()))
        }
        DataType::Time32(u) => {
            let (v, per) = match u {
                TimeUnit::Millisecond => (a.as_primitive::<Time32MillisecondType>().value(i) as i64, 1_000),
                _ => (a.as_primitive::<Time32SecondType>().value(i) as i64, 1),
            };
            Sql::Text(clock_text(v, per))
        }
        DataType::Time64(u) => {
            let (v, per) = match u {
                TimeUnit::Nanosecond => (a.as_primitive::<Time64NanosecondType>().value(i), 1_000_000_000),
                _ => (a.as_primitive::<Time64MicrosecondType>().value(i), 1_000_000),
            };
            Sql::Text(clock_text(v, per))
        }
        DataType::Duration(u) => {
            let (v, per) = match u {
                TimeUnit::Second => (a.as_primitive::<DurationSecondType>().value(i), 1.0),
                TimeUnit::Millisecond => (a.as_primitive::<DurationMillisecondType>().value(i), 1e3),
                TimeUnit::Microsecond => (a.as_primitive::<DurationMicrosecondType>().value(i), 1e6),
                TimeUnit::Nanosecond => (a.as_primitive::<DurationNanosecondType>().value(i), 1e9),
            };
            Sql::Real(v as f64 / per)
        }
        DataType::Dictionary(k, _) => {
            macro_rules! dict {
                ($t:ty) => {{
                    let d = a.as_dictionary::<$t>();
                    match d.key(i) {
                        Some(k) => cell(d.values().as_ref(), k),
                        None => Sql::Null,
                    }
                }};
            }
            match k.as_ref() {
                DataType::Int8 => dict!(Int8Type),
                DataType::Int16 => dict!(Int16Type),
                DataType::Int32 => dict!(Int32Type),
                DataType::Int64 => dict!(Int64Type),
                DataType::UInt8 => dict!(UInt8Type),
                DataType::UInt16 => dict!(UInt16Type),
                DataType::UInt32 => dict!(UInt32Type),
                _ => dict!(UInt64Type),
            }
        }
        DataType::List(_)
        | DataType::LargeList(_)
        | DataType::FixedSizeList(..)
        | DataType::ListView(_)
        | DataType::LargeListView(_)
        | DataType::Struct(_)
        | DataType::Map(..) => Sql::Text(json_of(a, i).to_string()),
        _ => Sql::Text(shown(a, i)),
    }
}

fn real(v: f64) -> Sql {
    if v.is_nan() {
        Sql::Null
    } else {
        Sql::Real(v)
    }
}

/// 32 ビット以下の小数を、短い 10 進の字を経て 64 ビットに（0.1f32 → 0.1。f32 as f64 は 0.10000000149011612 になる）
fn short_f64(v: f32) -> f64 {
    if v.is_finite() && v.fract() == 0.0 {
        v as f64 // 整数の値はそのまま（短い字は 123456792 を 123456790 にする）
    } else if v.is_finite() {
        v.to_string().parse().unwrap_or(v as f64)
    } else {
        v as f64
    }
}

/// 16 ビットの小数（の値を f32 にした物）を、16 ビットで同じ値に戻るいちばん短い 10 進の字を経て 64 ビットに
/// （16 ビットの 0.1 は 0.0999755859375。f32 の短い字は 0.099975586 になる）
fn short_f16(v: f32) -> f64 {
    type F16 = <Float16Type as arrow_array::ArrowPrimitiveType>::Native;
    if v.is_finite() && v.fract() != 0.0 {
        for p in 0..5 {
            let s = format!("{v:.p$e}");
            if s.parse::<f32>().is_ok_and(|x| F16::from_f32(x).to_f32() == v) {
                return s.parse().unwrap_or(v as f64);
            }
        }
    }
    short_f64(v)
}

fn decimal(v: i128, scale: i8) -> Sql {
    if scale <= 0 {
        let m = 10i128.checked_pow((-scale) as u32).and_then(|m| v.checked_mul(m));
        return match m.and_then(|x| i64::try_from(x).ok()) {
            Some(x) => Sql::Integer(x),
            None => decimal_text(&v.to_string(), scale),
        };
    }
    decimal_text(&v.to_string(), scale)
}

/// 10 進の字（符号つきの整数の桁と scale）→ 小数点以下があれば小数、無ければ字（桁のまま）
fn decimal_text(digits: &str, scale: i8) -> Sql {
    let (neg, d) = match digits.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, digits),
    };
    let sign = if neg { "-" } else { "" };
    if scale <= 0 {
        return Sql::Text(format!("{sign}{d}{}", "0".repeat((-scale) as usize)));
    }
    let s = scale as usize;
    let d = format!("{d:0>width$}", width = s + 1);
    let text = format!("{sign}{}.{}", &d[..d.len() - s], &d[d.len() - s..]);
    real(text.parse().unwrap_or(f64::NAN))
}

/// 1970-01-01 からの日数 → (年, 月, 日)（先発グレゴリオ暦。chrono の範囲の外でも答える）
fn ymd(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

fn date_text(days: i64) -> String {
    let (y, m, d) = ymd(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 秒未満の字（無ければ空。マイクロ秒までは 6 桁、ナノ秒は 9 桁）
fn frac_text(frac: i64, per: i64) -> String {
    if frac == 0 {
        return String::new();
    }
    if per > 1_000_000 {
        format!(".{frac:09}")
    } else {
        format!(".{:06}", frac * (1_000_000 / per))
    }
}

/// 日時の字。local は UTC に合わせた日時（時差の付いた型）で、この PC の時刻に直す
fn stamp_text(v: i64, per: i64, local: bool) -> String {
    let secs = v.div_euclid(per);
    let frac = v.rem_euclid(per);
    let secs = if local { secs + local_offset(secs) } else { secs };
    let (y, m, d) = ymd(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}{}", s / 3600, s / 60 % 60, s % 60, frac_text(frac, per))
}

/// その時点のこの PC の時差（秒。夏時間も）。chrono の範囲の外は 0
fn local_offset(utc_secs: i64) -> i64 {
    use chrono::{Offset, TimeZone};
    chrono::DateTime::from_timestamp(utc_secs, 0)
        .map(|t| chrono::Local.offset_from_utc_datetime(&t.naive_utc()).fix().local_minus_utc() as i64)
        .unwrap_or(0)
}

fn clock_text(v: i64, per: i64) -> String {
    let secs = v.div_euclid(per);
    let frac = v.rem_euclid(per);
    format!("{:02}:{:02}:{:02}{}", secs / 3600, secs / 60 % 60, secs % 60, frac_text(frac, per))
}

/// Arrow の見せ方の字（まれな型のため）
fn shown(a: &dyn Array, i: usize) -> String {
    arrow_cast::display::ArrayFormatter::try_new(a, &arrow_cast::display::FormatOptions::default())
        .map(|f| f.value(i).to_string())
        .unwrap_or_else(|e| format!("（読めない値: {e}）"))
}

/// 入れ子の値の JSON（中の値も cell と同じ写し方。バイナリは 16 進の字）
fn json_of(a: &dyn Array, i: usize) -> Value {
    if a.is_null(i) {
        return Value::Null;
    }
    let list = |v: ArrayRef| Value::Array((0..v.len()).map(|k| json_of(v.as_ref(), k)).collect());
    match a.data_type() {
        DataType::List(_) => list(a.as_list::<i32>().value(i)),
        DataType::LargeList(_) => list(a.as_list::<i64>().value(i)),
        DataType::FixedSizeList(..) => list(a.as_fixed_size_list().value(i)),
        DataType::ListView(_) => list(a.as_list_view::<i32>().value(i)),
        DataType::LargeListView(_) => list(a.as_list_view::<i64>().value(i)),
        DataType::Struct(fs) => {
            let s = a.as_struct();
            let mut m = serde_json::Map::new();
            for (k, f) in fs.iter().enumerate() {
                m.insert(f.name().clone(), json_of(s.column(k).as_ref(), i));
            }
            Value::Object(m)
        }
        DataType::Map(..) => {
            let e = a.as_map().value(i);
            let (k, v) = (e.column(0), e.column(1));
            let mut m = serde_json::Map::new();
            for r in 0..e.len() {
                let key = match cell(k.as_ref(), r) {
                    Sql::Text(t) => t,
                    other => sql_json(other).to_string(),
                };
                m.insert(key, json_of(v.as_ref(), r));
            }
            Value::Object(m)
        }
        _ => sql_json(cell(a, i)),
    }
}

fn sql_json(v: Sql) -> Value {
    match v {
        Sql::Null => Value::Null,
        Sql::Integer(n) => json!(n),
        Sql::Real(f) => serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null),
        Sql::Text(t) => Value::String(t),
        Sql::Blob(b) => Value::String(b.iter().map(|x| format!("{x:02x}")).collect()),
    }
}

// ------------------------------------------------------------------ SQLite へ

/// 表を作り、読み手の行を入れる（max_rows があればそこまで）
fn fill(c: &mut Connection, table: &str, reader: impl RecordBatchReader, max_rows: usize) -> Result<(), String> {
    let cols = column_names(&reader.schema())?;
    c.execute_batch(&format!("CREATE TABLE {} ({})", qi(table), cols.iter().map(|n| qi(n)).collect::<Vec<_>>().join(", ")))
        .map_err(sql_err)?;
    let tx = c.transaction().map_err(sql_err)?;
    {
        let marks = vec!["?"; cols.len()].join(", ");
        let mut st = tx.prepare(&format!("INSERT INTO {} VALUES ({marks})", qi(table))).map_err(sql_err)?;
        let mut left = max_rows;
        for b in reader {
            let b = b.map_err(|e| e.to_string())?;
            let take = b.num_rows().min(left);
            for i in 0..take {
                st.execute(rusqlite::params_from_iter(b.columns().iter().map(|a| cell(a.as_ref(), i)))).map_err(sql_err)?;
            }
            left -= take;
            if left == 0 {
                break;
            }
        }
    }
    tx.commit().map_err(sql_err)
}

/// Parquet の全部の行を、新しい SQLite のファイル dst（表は table）へ写す
pub fn to_sqlite(src: &Path, dst: &Path, table: &str) -> Result<(), String> {
    let _ = std::fs::remove_file(dst);
    let reader = open(src)?.with_batch_size(BATCH).build().map_err(|e| e.to_string())?;
    let mut c = Connection::open(dst).map_err(sql_err)?;
    c.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;").map_err(sql_err)?;
    fill(&mut c, table, reader, usize::MAX)
}

/// 先頭の行だけをメモリの SQLite に写す（列の種類の見分け・設定の「確かめる」の値の例）
pub fn head_db(src: &Path, table: &str) -> Result<Connection, String> {
    let reader = open(src)?.with_batch_size(HEAD_ROWS).build().map_err(|e| e.to_string())?;
    let mut c = Connection::open_in_memory().map_err(sql_err)?;
    super::sql::add_functions(&c)?;
    fill(&mut c, table, reader, HEAD_ROWS)?;
    Ok(c)
}

#[cfg(test)]
mod tests;
