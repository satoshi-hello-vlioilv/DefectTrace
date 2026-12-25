use super::*;
use serde_json::json;

/// 試しの品質データ（ロット番号・設備・重量・発生日・不良名）
fn db(dir: &Path) -> std::path::PathBuf {
    let p = dir.join("q.sqlite3");
    let c = Connection::open(&p).unwrap();
    c.execute_batch(
        "CREATE TABLE 品質 (ロット番号 TEXT, 設備 TEXT, 重量 REAL, 発生日 TEXT, 不良名 TEXT, 枚数 INTEGER);
         INSERT INTO 品質 VALUES ('L7150C0', 'CR1', 1200.5, '2026/12/10', 'キズ', 3);
         INSERT INTO 品質 VALUES ('l7150c1', 'CR1', 980, '2026/12/01 08:15', 'ヘゲ', 10);
         INSERT INTO 品質 VALUES ('L7151A0', 'L-1', 2.0, '2026-11-02', ' キズ ', 2);
         INSERT INTO 品質 VALUES ('L7152B0', 'L-1', NULL, '', NULL, NULL);
         INSERT INTO 品質 VALUES ('L7153D0', 'CR2', 50, '2025年3月4日', '50%品', 1);
         CREATE TABLE 保留 (a TEXT);",
    )
    .unwrap();
    p
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("dt-quality-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()
}

fn ask(v: Value) -> Ask {
    Ask::of(&v, 0)
}

fn lots(v: &Value) -> Vec<String> {
    v["rows"].as_array().unwrap().iter().map(|r| r[0].as_str().unwrap_or("").to_string()).collect()
}

#[test]
fn picks_the_quality_table_and_answers_text_like_the_screen() {
    let d = tmp("pick");
    let p = db(&d);
    let v = query(&p, &ask(json!({})), "", today()).unwrap();
    assert_eq!(v["table"], "品質", "候補の並び（仕掛 → 品質情報 → 品質 → 保留）");
    assert_eq!(v["tables"], json!(["保留", "品質"]));
    assert_eq!(v["lotColumn"], "ロット番号");
    assert_eq!(v["count"], 5);
    // 数は JavaScript と同じ字（2.0 は「2」）・NULL は null
    assert_eq!(v["rows"][2][2], "2");
    assert_eq!(v["rows"][1][2], "980");
    assert_eq!(v["rows"][3][2], Value::Null);
    assert_eq!(v["dateColumns"], json!(["発生日"]), "空でない値の 8 割が日付と読める列");
    let v = query(&p, &ask(json!({"table": "保留"})), "", today()).unwrap();
    assert_eq!(v["table"], "保留");
}

#[test]
fn filters_follow_lotscope_rules() {
    let d = tmp("filters");
    let p = db(&d);
    let q = |f: Value| lots(&query(&p, &ask(json!({"filters": f})), "", today()).unwrap());
    // 含む・* ?・否定は空欄も
    assert_eq!(q(json!([{"column": "設備", "op": "contains", "value": "CR"}])), ["L7150C0", "l7150c1", "L7153D0"]);
    assert_eq!(q(json!([{"column": "ロット番号", "op": "eq", "value": "L715?A0"}])), ["L7151A0"]);
    assert_eq!(q(json!([{"column": "不良名", "op": "not_contains", "value": "キズ"}])), ["l7150c1", "L7152B0", "L7153D0"]);
    // ＝ は前後の空白を除いて比べる・% はその字
    assert_eq!(q(json!([{"column": "不良名", "op": "eq", "value": "キズ"}])), ["L7150C0", "L7151A0"]);
    assert_eq!(q(json!([{"column": "不良名", "op": "contains", "value": "50%"}])), ["L7153D0"]);
    // 数の大小（Val で読む）・空欄
    assert_eq!(q(json!([{"column": "重量", "op": "gte", "value": "980"}])), ["L7150C0", "l7150c1"]);
    assert_eq!(q(json!([{"column": "不良名", "op": "empty"}])), ["L7152B0"]);
    // 以内（今日 2026-12-16 から 7 日 → 12/09 以降）・2 つの条件は かつ
    assert_eq!(q(json!([{"column": "発生日", "op": "within_days", "value": "7"}])), ["L7150C0"]);
    assert_eq!(
        q(json!([{"column": "設備", "op": "starts", "value": "CR"}, {"column": "枚数", "op": "lt", "value": "5"}])),
        ["L7150C0", "L7153D0"]
    );
    // 値を選ぶ（"" は空欄）・知らない列と比べ方は外す
    assert_eq!(q(json!([{"column": "不良名", "op": "in", "value": "[\"キズ\",\"\"]"}])), ["L7150C0", "L7151A0", "L7152B0"]);
    assert_eq!(q(json!([{"column": "無い列", "op": "eq", "value": "x"}, {"column": "設備", "op": "drop", "value": "x"}])).len(), 5);
    // 頭がどれか（, 区切り）
    assert_eq!(q(json!([{"column": "設備", "op": "starts_any", "value": "L-, CR2"}])), ["L7151A0", "L7152B0", "L7153D0"]);
}

#[test]
fn search_sort_and_pages() {
    let d = tmp("sort");
    let p = db(&d);
    let v = query(&p, &ask(json!({"search": "ｷｽﾞ"})), "", today()).unwrap();
    assert_eq!(v["count"], 0, "検索は字のまま（半角は別の字）");
    let v = query(&p, &ask(json!({"search": "キズ"})), "", today()).unwrap();
    assert_eq!(lots(&v), ["L7150C0", "L7151A0"]);
    // 数の列は数で並ぶ・空欄はどちらの向きでも後ろ
    let s = |sorts: Value| lots(&query(&p, &ask(json!({"sorts": sorts})), "", today()).unwrap());
    assert_eq!(s(json!([{"column": "重量", "dir": "asc"}])), ["L7151A0", "L7153D0", "l7150c1", "L7150C0", "L7152B0"]);
    assert_eq!(s(json!([{"column": "重量", "dir": "desc"}])), ["L7150C0", "l7150c1", "L7153D0", "L7151A0", "L7152B0"]);
    // ロット番号は大小を同じに
    assert_eq!(s(json!([{"column": "ロット番号", "dir": "asc"}])), ["L7150C0", "l7150c1", "L7151A0", "L7152B0", "L7153D0"]);
    // 日付の鍵（形の違う日付も日付で並ぶ）
    assert_eq!(s(json!([{"column": "発生日", "dir": "asc", "key": "date"}]))[..4], ["L7153D0", "L7151A0", "l7150c1", "L7150C0"]);
    // 頁
    let v = query(&p, &ask(json!({"page": 2, "page_size": 2, "sorts": [{"column": "ロット番号"}]})), "", today()).unwrap();
    assert_eq!(
        (lots(&v), v["range"].clone(), v["count"].clone()),
        (vec!["L7151A0".to_string(), "L7152B0".into()], json!([3, 4]), json!(5))
    );
}

#[test]
fn computed_columns_sort_and_filter_with_the_same_formula_as_the_screen() {
    let d = tmp("calc");
    let p = db(&d);
    // 計算列「1枚重量」= [重量] / [枚数]（表示名「枚」でも引ける）・元の列を作り替える式
    let calc = json!({"formulas": {"1枚重量": "[重量] / [枚]", "設備": "[設備] + '号'"}, "names": {"枚数": "枚"}});
    let v = query(&p, &ask(json!({"calc": calc, "sorts": [{"column": "1枚重量", "dir": "desc"}]})), "", today()).unwrap();
    // 1200.5/3=400.17・980/10=98・2/2=1・50/1=50・空欄（0 除算でなく値が無い）は後ろ
    assert_eq!(lots(&v), ["L7150C0", "l7150c1", "L7153D0", "L7151A0", "L7152B0"]);
    assert_eq!(v["calcColumns"], json!(["1枚重量", "設備"]));
    let f = |filters: Value| lots(&query(&p, &ask(json!({"calc": calc, "filters": filters})), "", today()).unwrap());
    assert_eq!(f(json!([{"column": "1枚重量", "op": "gt", "value": "60"}])), ["L7150C0", "l7150c1"]);
    assert_eq!(f(json!([{"column": "設備", "op": "eq", "value": "CR1号"}])), ["L7150C0", "l7150c1"], "作り替えた列は作り替えた値で絞る");
    // 画面の表（Calc::raw）と同じ答え
    let c = calc_of(&calc).unwrap();
    let row: HashMap<&str, &str> = [("重量", "1200.5"), ("枚数", "3")].into();
    let get = |k: &str| row.get(k).map(|s| V::Str(s.to_string()));
    assert_eq!(formula::text_of(&c.raw("1枚重量", &get)), formula::js_num(1200.5 / 3.));
}

#[test]
fn values_list_counts_under_the_other_filters() {
    let d = tmp("values");
    let p = db(&d);
    let a =
        ask(json!({"filters": [{"column": "設備", "op": "eq", "value": "CR1"}, {"column": "不良名", "op": "in", "value": "[\"キズ\"]"}]}));
    let v = values(&p, &a, "不良名", "", "", "", today()).unwrap();
    // その列の選びは外して数える（ほかの条件〈設備 CR1〉のもとでの数 count と、全部の数 all）
    let got: Vec<(String, i64, i64)> = v["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["value"].as_str().unwrap().into(), x["count"].as_i64().unwrap(), x["all"].as_i64().unwrap()))
        .collect();
    assert_eq!(got, vec![("50%品".into(), 0, 1), ("キズ".into(), 1, 2), ("ヘゲ".into(), 1, 1), ("".into(), 0, 1)]);
    let v = values(&p, &ask(json!({})), "発生日", "month", "", "", today()).unwrap();
    assert_eq!(v["values"][0]["value"], "2025-03");
    let v = values(&p, &ask(json!({})), "不良名", "", "キ", "", today()).unwrap();
    assert_eq!(v["values"].as_array().unwrap().len(), 1, "値の中を探す");
    assert!(values(&p, &ask(json!({})), "無い列", "", "", "", today()).is_err());
}

#[test]
fn zero_rows_give_date_hints() {
    let d = tmp("hints");
    let p = db(&d);
    let v = query(&p, &ask(json!({"filters": [{"column": "発生日", "op": "within_days", "value": "1"}]})), "", today()).unwrap();
    assert_eq!(v["count"], 0);
    assert_eq!(v["dateHints"][0]["newest"], "2026-12-10");
    assert_eq!(v["dateHints"][0]["cutoff"], "2026-12-15");
}

#[test]
fn date_and_number_readers() {
    for (s, want) in [
        ("2026/9/28", Some("2026-09-28")),
        ("2026-09-28 08:15", Some("2026-09-28")),
        ("2026年 9月28日(月)", Some("2026-09-28")),
        ("20260928", Some("2026-09-28")),
        ("26/9/28", Some("2026-09-28")),
        ("2026/2/30", None),
        ("abc", None),
    ] {
        assert_eq!(to_date(s).as_deref(), want, "{s}");
    }
    assert_eq!(val(" 12.5kg"), 12.5);
    assert_eq!(val("-３"), -3.0);
    assert_eq!(val("x1"), 0.0);
    assert_eq!(like_pattern("a~*b*", "contains"), ("%a*b%%".into(), true));
    assert_eq!(cutoff_date("within_months", "1", NaiveDate::from_ymd_opt(2026, 3, 31).unwrap()).unwrap(), "2026-02-28");
}

#[test]
fn mirror_copies_once_and_keeps_the_copy_when_the_share_is_gone() {
    let d = tmp("mirror");
    let src = db(&d);
    let m = super::super::mirror::Mirror::new(d.join("cache"), "q");
    let remote = src.to_string_lossy().to_string();
    let a = m.ensure(&remote, std::time::Duration::from_secs(60), false, &|| ()).unwrap();
    assert!(a.starts_with(d.join("cache")) && a.is_file());
    // 変わっていなければ写さない（同じ写し）
    assert_eq!(m.ensure(&remote, std::time::Duration::ZERO, true, &|| ()).unwrap(), a);
    // 書き手の作業中の印があれば写さず、前の写しを出す
    let c = Connection::open(&src).unwrap();
    c.execute("INSERT INTO 品質 VALUES ('L9', 'X', 1, '', '', 1)", []).unwrap();
    drop(c);
    std::fs::write(d.join("q.sqlite3-journal"), b"x").unwrap();
    assert_eq!(m.ensure(&remote, std::time::Duration::ZERO, true, &|| ()).unwrap(), a);
    assert!(m.info()["note"].as_str().unwrap().contains("書いている最中"));
    std::fs::remove_file(d.join("q.sqlite3-journal")).unwrap();
    let b = m.ensure(&remote, std::time::Duration::ZERO, true, &|| ()).unwrap();
    assert_ne!(a, b, "変わった元は新しい世代に写す");
    m.tidy(&a);
    assert!(a.exists(), "履歴の索引がまだ指している写しは、残す");
    m.tidy(&b);
    assert!(!a.exists() && b.exists(), "前の世代は消す");
    // 元に届かなくなっても、前の写しを出す（理由を添えて）・台帳から読み直せる
    std::fs::remove_file(&src).unwrap();
    assert_eq!(m.ensure(&remote, std::time::Duration::ZERO, true, &|| ()).unwrap(), b);
    assert!(m.info()["note"].as_str().unwrap().contains("届きません"));
    let again = super::super::mirror::Mirror::new(d.join("cache"), "q");
    assert_eq!(again.ensure(&remote, std::time::Duration::from_secs(60), false, &|| ()).unwrap(), b);
    // 前の版の名前の写しは、同じ元なら引き継ぐ
    super::super::mirror::adopt(&d.join("cache"), "q", "s1", "別の元");
    assert!(!d.join("cache/s1.json").exists());
    super::super::mirror::adopt(&d.join("cache"), "q", "s1", &remote);
    let kept = super::super::mirror::Mirror::new(d.join("cache"), "s1").ensure(&remote, std::time::Duration::ZERO, true, &|| ()).unwrap();
    assert!(kept.is_file() && kept.file_name().unwrap().to_string_lossy().starts_with("s1.g"));
}

#[test]
fn sample_data_is_readable_and_stable() {
    let d = tmp("sample");
    let p = d.join("s.sqlite3");
    super::super::sample::write(&p, 300, today()).unwrap();
    let v = query(&p, &ask(json!({"page_size": 5})), "", today()).unwrap();
    assert_eq!(v["table"], "品質");
    assert_eq!(v["count"], 300);
    assert_eq!(v["lotColumn"], "ロット番号");
    assert_eq!(v["dateColumns"], json!(["発生日"]));
    let first = v["rows"][0].clone();
    super::super::sample::write(&p, 300, today()).unwrap();
    let w = query(&p, &ask(json!({"page_size": 5})), "", today()).unwrap();
    assert_eq!(w["rows"][0], first, "何度作っても同じ見本");
}
