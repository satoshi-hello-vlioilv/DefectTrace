//! 品質データと作業実績の見本（画面の撮影 `ui/examples/shoot.rs` と試験が使う。中身は決まった並びで、何度作っても同じ）。
//!
//! 形は LotScope の品質データ（SIKADEF）に寄せた表「品質」: ロット番号・設備・品種・板厚・重量・発生日・不良名・不良区分・枚数・処置・備考。
//!
//! 作業実績は設備ごとの Parquet（`実績_<設備>.parquet`。38 設備）。試験のロット（xtask/src/fixture.rs）と、傾向の撮影の作り物のロット
//! （`L26-0000`〜。前の工程によって欠陥の数が違う）の、鋳造から検査までの流れが入っている。

use arrow_array::{ArrayRef, Float64Array, Int64Array, RecordBatch, StringArray, TimestampMicrosecondArray};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use rusqlite::{params, Connection};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const EQS: [&str; 4] = ["CR1", "CR2", "L-1", "L-2"];
const KINDS: [&str; 5] = ["SUS304", "SUS430", "SPCC", "A5052", "C1020"];
const DEFECTS: [(&str, &str); 8] = [
    ("キズ", "表面"),
    ("ヘゲ", "表面"),
    ("押し疵", "表面"),
    ("耳割れ", "形状"),
    ("反り", "形状"),
    ("板厚外れ", "寸法"),
    ("幅外れ", "寸法"),
    ("汚れ", "表面"),
];
const ACTS: [&str; 4] = ["保留", "手入れ", "格下げ", "廃却"];

/// path に見本の品質データ（n 行。発生日は today から遡る）を作る（あれば作り直す）。
pub fn write(path: &Path, n: usize, today: NaiveDate) -> Result<(), String> {
    let _ = std::fs::remove_file(path);
    let mut c = Connection::open(path).map_err(|e| e.to_string())?;
    c.execute_batch(
        "CREATE TABLE 品質 (ロット番号 TEXT, 設備 TEXT, 品種 TEXT, 板厚 REAL, 重量 REAL, 発生日 TEXT,
                            不良名 TEXT, 不良区分 TEXT, 枚数 INTEGER, 処置 TEXT, 備考 TEXT);",
    )
    .map_err(|e| e.to_string())?;
    let tx = c.transaction().map_err(|e| e.to_string())?;
    {
        let mut st = tx.prepare("INSERT INTO 品質 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)").map_err(|e| e.to_string())?;
        // 乱数でなく決まった混ぜ方（同じ見本を作る）
        let mut s: u64 = 0x5eed;
        let mut next = |m: u64| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) % m
        };
        for i in 0..n {
            let day = today - Duration::days((i as i64 * 97 / n.max(1) as i64) + next(3) as i64);
            let eq = EQS[next(4) as usize];
            let (df, kind) = DEFECTS[next(8) as usize];
            let lot = format!("L{}{:03}{}0", 7 + (i / 400), 100 + (n - i) % 900, (b'A' + next(4) as u8) as char);
            let thick = [0.3, 0.5, 0.8, 1.0, 1.2, 2.0][next(6) as usize];
            let weight = 800. + next(1600) as f64 + next(10) as f64 / 10.;
            let at = day.and_hms_opt(8 + next(10) as u32, 15 * next(4) as u32, 0).unwrap_or_default();
            let date = if i % 3 == 0 { at.format("%Y/%m/%d %H:%M").to_string() } else { day.format("%Y/%m/%d").to_string() };
            let note = match next(6) {
                0 => "再発",
                1 => "客先指摘",
                _ => "",
            };
            st.execute(params![
                lot,
                eq,
                KINDS[next(5) as usize],
                thick,
                weight,
                date,
                df,
                kind,
                1 + next(12) as i64,
                ACTS[next(4) as usize],
                note
            ])
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())
}

/// 見本の設備のまとまり（工程）と、その設備
pub const PLANT: [(&str, &[&str]); 10] = [
    ("鋳造", &["DC1", "DC2", "DC3"]),
    ("面削・均熱", &["SC1", "SC2", "SP1", "SP2", "SP3", "SP4"]),
    ("熱間圧延", &["HOT"]),
    ("冷間圧延", &["CM1", "CM2", "CM3", "CM4", "CM5"]),
    ("焼鈍", &["CAL", "ANF1", "ANF2", "ANF3", "ANI1", "ANI2"]),
    ("矯正", &["TLV1", "TLV2", "L-1", "L-2", "L-3"]),
    ("表面処理", &["AP3", "APC"]),
    ("スリット", &["LS3", "LS4", "NS1", "FS3", "FS4", "DL1", "DL2"]),
    ("検査", &["KEN"]),
    ("梱包", &["PK1", "PK2"]),
];

/// 傾向の作り物のロット i が通る、まとまり g の設備（決まった混ぜ方）
pub fn passed(i: u64, g: usize) -> &'static str {
    let es = PLANT[g].1;
    match PLANT[g].0 {
        // 冷間圧延は 3 台だけを使う・スリットは範囲の設備
        "冷間圧延" => es[(i * 7 % 11 % 3) as usize],
        "スリット" => es[0],
        _ => es[((i * 13 + g as u64 * 5) % es.len() as u64) as usize],
    }
}

/// 傾向の作り物のロット i の検査の時刻（3 か月に 150 ロット）
pub fn inspected(i: u64) -> NaiveDateTime {
    let day = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap_or_default() + chrono::Days::new(i * 86 / 150);
    let min = (i * 7919 + 9 * 104_729 + 13) % 17 * 3;
    day.and_hms_opt(6 + (i % 3) as u32 * 5, min as u32, 0).unwrap_or_default()
}

/// folder に見本の作業実績（設備ごとの Parquet）を作る。
pub fn write_work(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    // 設備 → (ロット番号, 作業開始, 分, 何番目のロットか)
    let mut works: BTreeMap<&str, Vec<Work>> = BTreeMap::new();
    let mut flow = |lot: &str, i: u64, last: NaiveDateTime, slit: &'static str| {
        // 検査のスリットから遡って、1 工程ずつ前へ（スリットの後ろは、検査・梱包へ進む）
        let at = PLANT.iter().position(|p| p.0 == "スリット").unwrap_or(0);
        for g in 0..PLANT.len() {
            // 面削・均熱と矯正は、通らないロットもある
            if (g == 5 && i.is_multiple_of(3)) || (g == 6 && i % 4 == 1) {
                continue;
            }
            let k = g as i64 - at as i64;
            let start = last + Duration::hours(k * 34 + if k == 0 { 0 } else { (i * 31 + g as u64 * 17) as i64 % 20 });
            let min = 40 + ((i * 53 + g as u64 * 29) % 90) as i64;
            works.entry(if k == 0 { slit } else { passed(i, g) }).or_default().push((lot.to_string(), start, min, i));
        }
    };
    for i in 0..150u64 {
        flow(&format!("L26-{i:04}"), i, inspected(i), "LS3");
    }
    let day = |h, m| NaiveDate::from_ymd_opt(2026, 10, 25).and_then(|d| d.and_hms_opt(h, m, 0)).unwrap_or_default();
    flow("L2610-0042", 4, day(8, 0), "LS3");
    flow("D-7781", 7, day(9, 0), "DL2");
    for (_, es) in PLANT {
        for eq in es {
            // 検査に結び付くロットの通らない設備にも、ほかの製品の実績が入っている（NS1 だけは、まだ 1 行も無い）
            let other = |i: u64| (format!("N26-{i:04}"), inspected(i) + Duration::hours((i * 5 % 13) as i64), 45 + (i * 31 % 80) as i64, i);
            let mut rows = works.remove(eq).unwrap_or_else(|| if *eq == "NS1" { vec![] } else { (0..60).map(other).collect() });
            rows.sort_by_key(|r| r.1);
            write_parquet(&folder.join(format!("実績_{eq}.parquet")), eq, &rows)?;
        }
    }
    Ok(())
}

/// 見本のロットの、検査番号・材質・調質（history::MATCH の順）。作り物のロット（`L26-…`・`N26-…`）は何番目かで決まり、
/// ほかは試験のロット（xtask/src/fixture.rs の COMMENTS）と同じ
pub fn marks(lot: &str, i: u64) -> [String; 3] {
    if !lot.starts_with("L26-") && !lot.starts_with("N26-") {
        return ["K-88", "A5182", "H19"].map(String::from);
    }
    let m = (i % 7 % 3) as usize;
    [format!("K-{:02}", 10 + i % 90), ["A5182", "A3104", "A1050"][m].into(), ["H19", "H19", "O"][m].into()]
}

/// 傾向の作り物のロット i の、突き合わせの鍵
pub fn key(i: u64) -> super::history::Key {
    let no = format!("L26-{i:04}");
    super::history::Key { marks: marks(&no, i), no }
}

/// 作業 1 件: ロット番号・作業開始・かかった分・何番目のロットか（材質などの値の元）
pub type Work = (String, NaiveDateTime, i64, u64);

/// 1 つの設備の実績（Parquet）を書く
pub fn write_parquet(path: &Path, eq: &str, rows: &[Work]) -> Result<(), String> {
    let us = |t: NaiveDateTime| t.and_utc().timestamp_micros();
    let mark = |k: usize| Arc::new(rows.iter().map(|r| Some(marks(&r.0, r.3)[k].clone())).collect::<StringArray>()) as ArrayRef;
    let text = |f: &dyn Fn(u64) -> &'static str| Arc::new(rows.iter().map(|r| Some(f(r.3))).collect::<StringArray>()) as ArrayRef;
    let num = |f: &dyn Fn(u64) -> f64| Arc::new(rows.iter().map(|r| Some(f(r.3))).collect::<Float64Array>()) as ArrayRef;
    let cols: Vec<(&str, ArrayRef)> = vec![
        ("ロット番号", Arc::new(rows.iter().map(|r| Some(r.0.as_str())).collect::<StringArray>())),
        ("設備", Arc::new(rows.iter().map(|_| Some(eq)).collect::<StringArray>())),
        ("BOX実績_作業開始_日付", Arc::new(rows.iter().map(|r| Some(us(r.1))).collect::<TimestampMicrosecondArray>())),
        (
            "BOX実績_作業終了_日付",
            Arc::new(rows.iter().map(|r| Some(us(r.1 + Duration::minutes(r.2)))).collect::<TimestampMicrosecondArray>()),
        ),
        ("班", text(&|i| ["甲", "乙", "丙", "丁"][(i % 4) as usize])),
        ("検査番号", mark(0)),
        ("製造材質", mark(1)),
        ("製造調質", mark(2)),
        ("板厚", num(&|i| [0.245, 0.27, 0.3, 0.5][(i % 9 % 4) as usize])),
        ("通板速度", num(&|i| 200. + (i * 37 % 160) as f64)),
        ("BOX実績_良品重量", Arc::new(rows.iter().map(|r| Some(6000 + (r.3 * 97 % 1900) as i64)).collect::<Int64Array>())),
    ];
    let b = RecordBatch::try_from_iter(cols).map_err(|e| e.to_string())?;
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let opts = ::parquet::file::properties::WriterProperties::builder().set_compression(::parquet::basic::Compression::SNAPPY).build();
    let mut w = ::parquet::arrow::ArrowWriter::try_new(f, b.schema(), Some(opts)).map_err(|e| e.to_string())?;
    w.write(&b).and_then(|_| w.close()).map(|_| ()).map_err(|e| e.to_string())
}
