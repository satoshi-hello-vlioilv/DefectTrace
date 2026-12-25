use super::*;

fn t(name: &str, input: &str, rows: &[(&str, &str)]) -> Table {
    let mut t = Table::for_column(input);
    t.name = name.into();
    t.rows = rows.iter().map(|(a, b)| Row { when: [(input.to_string(), vec![Test::eq(a)])].into(), out: b.to_string() }).collect();
    t
}
fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dt-conv-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// LotScope の list-formula.js の convWith に計算させて固めた答え（作り物の表 60 個・480 通り）と同じ。
#[test]
fn answers_like_lotscope() {
    let cases: Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    let mut bad = vec![];
    for c in cases.as_array().unwrap() {
        let table: Table = serde_json::from_value(c["t"].clone()).unwrap();
        let r = Ready::new(&table);
        for x in c["tries"].as_array().unwrap() {
            let vals: Vec<V> = x[0].as_array().unwrap().iter().map(|v| V::s(v.as_str().unwrap())).collect();
            let (_, got) = r.find(&vals);
            if text_of(&got) != x[1].as_str().unwrap_or("") {
                bad.push(format!("{} {:?}: LotScope={} ここ={:?}", table.name, vals, x[1], got));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn loose_tables_see_wide_and_narrow_letters_as_the_same() {
    let mut x = t("区分", "区分", &[("a1", "当たり")]);
    let find = |x: &Table, v: &str| text_of(&Ready::new(x).find(&[V::s(v)]).1);
    assert_eq!(find(&x, "Ａ１"), "当たり");
    x.loose = false;
    assert_eq!(find(&x, "Ａ１"), "Ａ１");
}

/// 自動で当てる: 元の列は読み替え、足す表は置き場の決まりで足し、無い項目は別の表の答えを使う。
#[test]
fn tables_dress_the_columns_they_know() {
    let code = t("地取", "地取区分", &[("0", "一般")]);
    let mut shape = t("形状区分", "表面", &[("1", "HOT")]);
    shape.apply = Apply { mode: "add".into(), place: "after".into(), ..Default::default() };
    let mut kind = t("管理分類", "形状区分", &[("HOT", "熱延")]);
    kind.apply = Apply { mode: "add".into(), place: "left".into(), ..Default::default() };
    let b = Book::new(vec![code.clone(), kind, shape], 1);
    let cols = strs(&["ロット", "地取区分", "表面"]);
    let d = b.dress(&cols, &|_| false);
    let see: Vec<(&str, &str)> = d.iter().map(|d| (d.column.as_str(), d.formula.as_str())).collect();
    assert_eq!(
        see,
        [
            ("地取区分", "conv('地取', [地取区分])"),
            ("管理分類", "conv('管理分類', conv('形状区分', [表面]))"),
            ("形状区分", "conv('形状区分', [表面])"),
        ]
    );
    assert_eq!(d[2].add, Some(("after".into(), "表面".into())));
    // 利用者が式を決めた列には当てない・切った表は当てない
    assert!(!b.dress(&cols, &|c| c == "地取区分").iter().any(|d| d.column == "地取区分"));
    let mut off = code;
    off.apply.auto = Some(false);
    assert!(Book::new(vec![off], 1).dress(&cols, &|_| false).is_empty());
}

/// 読み替えた列を、ほかの式・判定は元の値で読む。
#[test]
fn other_formulas_keep_seeing_the_original_value() {
    publish(vec![t("試験の地取", "地取区分", &[("0", "一般")])]);
    let f: HashMap<String, String> = [("新品か".to_string(), "if([地取区分] = '0', 'はい', 'いいえ')".to_string())].into();
    let calc = formula::Calc::new(&f, &HashMap::new()).dress(&current().dress(&strs(&["地取区分"]), &|c| f.contains_key(c)));
    let get = |k: &str| (k == "地取区分").then(|| V::s("0"));
    assert_eq!(text_of(&calc.raw("地取区分", &get)), "一般");
    assert_eq!(text_of(&calc.raw("新品か", &get)), "はい");
    assert_eq!(calc.sources("新品か", &strs(&["地取区分"])), Some(strs(&["地取区分"])));
    assert_eq!(current().show(&["何か", "地取区分"], "0").as_deref(), Some("一般"));
    assert_eq!(current().show(&["何か"], "0"), None);
}

#[test]
fn saving_keeps_history_and_going_back_works() {
    let d = dir("save");
    let st = Store { home: &d.join("home"), shared: Some(d.join("shared")) };
    let (all, id) = st.save(&t("区分", "区分", &[("0", "一般")]), "", "ひとり").unwrap();
    assert_eq!((all.len(), all[0].by.as_str()), (1, "ひとり"));
    let base = all[0].at.clone();
    let mut x = all[0].clone();
    x.rows[0].out = "ふつう".into();
    st.save(&x, &base, "ふたり").unwrap();
    // 前の形を開いたままの人の保存は断る
    let e = st.save(&x, &base, "ひとり").unwrap_err();
    assert!(e.contains("ふたり") && e.contains("先に直しています"), "{e}");
    // 同じ名前は足せない
    assert!(st.save(&t("区分", "区分", &[]), "", "ひとり").unwrap_err().contains("もうあります"));
    let h = st.history(&id).unwrap();
    assert_eq!(h.iter().map(|p| p["why"].as_str().unwrap()).collect::<Vec<_>>(), ["直した", "足した"]);
    let all = st.back(h[0]["no"].as_str().unwrap(), "ひとり").unwrap();
    assert_eq!(all[0].rows[0].out, "一般");
    // 消しても、履歴から戻せる
    assert!(st.delete(&id, "ひとり").unwrap().is_empty());
    let no = st.history("").unwrap()[0]["no"].as_str().unwrap().to_string();
    assert_eq!(st.back(&no, "ひとり").unwrap()[0].name, "区分");
    // 起動してすぐは、この PC の写しで
    assert_eq!(st.copy().len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn history_says_what_changed() {
    let a = t("処置", "処置", &[("保留", "保"), ("手入れ", "手")]);
    let mut b = a.clone();
    b.rows[0].out = "留".into();
    b.apply.auto = Some(false);
    assert_eq!(b.changes_from(&a), "保留: 保 ⇒ 留／自動で当てる: 切");
    let mut c = a.clone();
    c.rows.swap(0, 1);
    assert_eq!(c.changes_from(&a), "行の順");
    let e = t("処置", "処置", &[("保留", "保"), ("廃却", "廃")]);
    assert_eq!(e.changes_from(&a), "消した行: 手入れ → 手／足した行: 廃却 → 廃");
    let mut d = a.clone();
    d.loose = !d.loose;
    assert_eq!(d.changes_from(&a), "読む項目・出し方");
}

#[test]
fn rings_and_mistakes_are_told_in_words() {
    let d = dir("ring");
    let st = Store { home: &d, shared: None };
    st.save(&t("甲", "乙", &[]), "", "人").unwrap();
    assert!(st.save(&t("乙", "甲", &[]), "", "人").unwrap_err().contains("乙 → 甲 → 乙"));
    // 自分と同じ名前の項目を読むのは、ふつうの形
    st.save(&t("丙", "丙", &[]), "", "人").unwrap();
    let mut x = t("丁", "丁", &[("1", "=[丁")]);
    assert!(x.clean().unwrap_err().starts_with("1 行目の出す値"));
    x.rows[0].out = "可".into();
    x.rows[0].when.get_mut("丁").unwrap()[0] = Test { op: "range".into(), min: json!("厚い"), ..Default::default() };
    assert!(x.clean().unwrap_err().contains("数で入れてください"));
    let _ = std::fs::remove_dir_all(&d);
}

/// LotScope の書き出し（{kind, version, items}）も、この exe の書き出しも取り込める。同じ名前は置き換え・無い名前は足す。
#[test]
fn files_from_lotscope_come_in() {
    let file = r#"{"kind":"x","version":1,"items":[{"id":3,"name":"区分","inputs":[{"name":"区分","type":"text","columns":["区分"]}],
        "rows":[{"when":{"区分":[{"op":"eq","v":["0"]}]},"out":"0:一般"}],"other":"=[区分]","apply":{"mode":"replace"}},
        {"name":"厚み","inputs":[{"name":"板厚","type":"num"}],"rows":[{"when":{"板厚":[{"op":"range","min":8,"max":10}]},"out":"厚"}],
        "other":"","apply":{"mode":"add","column":"","place":"left"}}]}"#;
    let list = parse_file(&file.replace("\"id\":3,", "")).unwrap();
    assert_eq!(parse_file(file).unwrap(), list, "数の id でも読む");
    assert_eq!((list.len(), list[1].inputs[0].columns[0].as_str()), (2, "板厚"));
    let d = dir("import");
    let st = Store { home: &d, shared: None };
    st.save(&t("区分", "区分", &[]), "", "人").unwrap();
    let all = st.import(&list, "人").unwrap();
    assert_eq!((all.len(), all[0].rows[0].out.as_str()), (2, "0:一般"));
    assert!(parse_file("{}").unwrap_err().contains("変換表のファイルではありません"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn pasted_cells_become_rows_and_real_values_are_counted() {
    let mut x = Table::for_column("区分");
    x.rows = parse_paste("0\t一般\r\n1\t約\r\n\r\n2\t特", &x.inputs);
    assert_eq!(x.rows.len(), 3);
    assert_eq!(x.rows[2].when["区分"], [Test::eq("2")]);
    let got = try_on(&x, &[(strs(&["0"]), 5), (strs(&["9"]), 2), (strs(&["1"]), 1)]);
    assert_eq!((got.hits, got.missed, got.total), (vec![5, 1, 0], 2, 8));
    assert_eq!(got.samples[1], (strs(&["9"]), 2, None, "9".into()));
}
