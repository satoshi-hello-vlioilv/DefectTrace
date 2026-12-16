//! 品質データの見本（画面の撮影 `ui/examples/shoot.rs` と試験が使う。中身は決まった並びで、何度作っても同じ）。
//!
//! 形は LotScope の品質データ（SIKADEF）に寄せた表「品質」: ロット番号・設備・品種・板厚・重量・発生日・不良名・不良区分・枚数・処置・備考。

use chrono::{Duration, NaiveDate};
use rusqlite::{params, Connection};
use std::path::Path;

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
