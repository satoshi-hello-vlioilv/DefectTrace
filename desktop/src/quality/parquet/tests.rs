use super::*;
use arrow_array::*;
use std::sync::Arc;

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("dt-pq-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(p: &Path, cols: Vec<(&str, ArrayRef)>) {
    let b = RecordBatch::try_from_iter_with_nullable(cols.into_iter().map(|(n, a)| (n, a, true))).unwrap();
    let props = ::parquet::file::properties::WriterProperties::builder()
        .set_compression(::parquet::basic::Compression::ZSTD(Default::default()))
        .set_max_row_group_row_count(Some(2))
        .build();
    let mut w = ::parquet::arrow::ArrowWriter::try_new(std::fs::File::create(p).unwrap(), b.schema(), Some(props)).unwrap();
    w.write(&b).unwrap();
    w.close().unwrap();
}

/// 型の写し方（LotScope の parquet_cases.json と同じ決まり）と、SQLite へ変えた後も同じ字に見えること
#[test]
fn values_look_the_same_as_in_lotscope() {
    let d = tmp("types");
    let p = d.join("a.parquet");
    let dict: DictionaryArray<Int32Type> = vec![Some("CR1"), None, Some("CR2")].into_iter().collect();
    write(
        &p,
        vec![
            ("ロット番号", Arc::new(StringArray::from(vec![Some("007"), None, Some("日本語")])) as ArrayRef),
            ("整数", Arc::new(Int64Array::from(vec![Some(1), None, Some(-5)]))),
            ("小数", Arc::new(Float32Array::from(vec![0.1, f32::NAN, 2.0]))),
            ("真偽", Arc::new(BooleanArray::from(vec![true, false, true]))),
            ("日付", Arc::new(Date32Array::from(vec![Some(19723), None, Some(-1)]))),
            (
                "日時",
                Arc::new(TimestampNanosecondArray::from(vec![Some(1_704_067_200_000_000_000), None, Some(1_704_070_861_500_000_000)])),
            ),
            ("設備", Arc::new(dict)),
            ("十進", Arc::new(Decimal128Array::from(vec![Some(1250), None, Some(-5)]).with_precision_and_scale(10, 2).unwrap())),
            ("rowid", Arc::new(Int64Array::from(vec![9, 8, 7]))),
        ],
    );
    let names = columns(&p).unwrap();
    assert_eq!(names.last().map(String::as_str), Some("rowid_2"), "行の番号の名前は使わない");
    let mut got = vec![];
    let want: Vec<String> = ["設備", "ロット番号", "日時", "小数", "日付", "十進", "真偽"].map(String::from).to_vec();
    scan(&p, &want, |n, row| {
        got.push((n, row.iter().map(|v| crate::quality::sql::cell_text(v.into()).unwrap_or("∅".into())).collect::<Vec<_>>().join("|")));
        Ok(())
    })
    .unwrap();
    let text = [
        (1, "CR1|007|2024-01-01 00:00:00|0.1|2024-01-01|12.5|1"),
        (2, "∅|∅|∅|∅|∅|∅|0"),
        (3, "CR2|日本語|2024-01-01 01:01:01.500000000|2|1969-12-31|-0.05|1"),
    ];
    assert_eq!(got, text.map(|(n, s)| (n, s.to_string())), "頼んだ列の順に、塊（row group）をまたいで 1 行目から");
    let q = d.join("a.sqlite3");
    to_sqlite(&p, &q, "実績").unwrap();
    let c = crate::quality::sql::connect_ro(&q).unwrap();
    let lot: String = c.query_row(r#"SELECT "ロット番号" FROM "実績" WHERE rowid=3"#, [], |r| r.get(0)).unwrap();
    assert_eq!(lot, "日本語", "行の番号は scan と同じ");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_half_written_file_is_refused() {
    let d = tmp("half");
    let p = d.join("a.parquet");
    write(&p, vec![("a", Arc::new(Int64Array::from(vec![1, 2, 3])) as ArrayRef)]);
    assert_eq!(check(&p), None);
    let b = std::fs::read(&p).unwrap();
    std::fs::write(&p, &b[..b.len() - 9]).unwrap();
    assert!(check(&p).is_some());
    assert!(scan(&p, &["a".into()], |_, _| Ok(())).is_err());
    let _ = std::fs::remove_dir_all(d);
}
