//! 登録したデータ元を、問い合わせ（JSON）の口から通しで確かめる。
use super::*;

struct T {
    q: Quality,
    cfg: Config,
    dir: PathBuf,
}

impl T {
    fn new(name: &str) -> T {
        let dir = std::env::temp_dir().join(format!("dt-qmod-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        sample::write(&dir.join("q.sqlite3"), 40, today()).unwrap();
        sample::write_work(&dir.join("work")).unwrap();
        let cfg = Config::from_value(json!({"quality": {"source": dir.join("q.sqlite3"), "work_folder": dir.join("work")}}), &home);
        T { q: Quality::new(&home), cfg, dir }
    }
    fn ask(&self, m: &str, p: &str, b: Value) -> Value {
        let shared = self.dir.join("shared");
        let _ = std::fs::create_dir_all(&shared);
        let r = self.q.handle(m, p, &b, &self.cfg, &|| Some(shared.clone()), &|| true).expect("道");
        serde_json::from_slice(&r.body).unwrap()
    }
    /// 索引を作り終えるまで待って引く
    fn history(&self, b: Value) -> Value {
        let mut b = b;
        for _ in 0..600 {
            let v = self.ask("POST", "/api/history", b.clone());
            (b["fresh"], b["after"]) = (Value::Null, v["after"].clone());
            if v["building"].is_null() {
                return v;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("索引ができない")
    }
}
impl Drop for T {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn one_rule_registers_every_machine_and_each_opens_as_a_table() {
    let t = T::new("list");
    let v = t.ask("GET", "/api/sources", Value::Null);
    let work = &v["sources"][1];
    assert_eq!((v["custom"].as_bool(), work["role"].as_str(), work["parts"].as_u64()), (Some(false), Some("work"), Some(38)));
    let n: usize = work["found"].as_array().unwrap().iter().map(|g| g["equips"].as_array().unwrap().len()).sum();
    assert_eq!(n, 38, "まとまりに分けても 1 台も落ちない");
    let v = t.ask("POST", "/api/quality", json!({"role": "work", "part": "CM3", "page_size": 5}));
    assert_eq!((v["part"].as_str(), v["table"].as_str(), v["lotColumn"].as_str()), (Some("CM3"), Some("実績"), Some("ロット番号")));
    assert_eq!(v["rows"].as_array().unwrap().len(), 5);
    assert!(v["dateColumns"].as_array().unwrap().contains(&json!("BOX実績_作業開始_日付")));
    // 並びを決めていなければ、作業の新しい順（決めた並びは、それが先）
    let col = |v: &Value, name: &str| -> Vec<String> {
        let i = v["columns"].as_array().unwrap().iter().position(|c| c == name).unwrap();
        v["rows"].as_array().unwrap().iter().map(|r| r[i].as_str().unwrap_or("").to_string()).collect()
    };
    let at = col(&v, "BOX実績_作業開始_日付");
    assert!(at.windows(2).all(|w| w[0] >= w[1]), "{at:?}");
    assert_eq!(v["sorts"], json!([{"column": "BOX実績_作業開始_日付", "dir": "desc"}]));
    let v = t.ask("POST", "/api/quality", json!({"role": "work", "part": "CM3", "sorts": [{"column": "ロット番号", "dir": "asc"}]}));
    let lots = col(&v, "ロット番号");
    assert!(lots.windows(2).all(|w| w[0] <= w[1]), "{lots:?}");
    // 品質はこれまでどおり（src を書かない問い合わせ）
    let v = t.ask("POST", "/api/quality", json!({}));
    assert_eq!((v["src"].as_str(), v["count"].as_u64()), (Some("quality"), Some(40)));
}

#[test]
fn a_lot_is_followed_across_the_machines() {
    let t = T::new("hist");
    let ask = json!({"lots": [{"id": "a", "key": {"no": "Ｌ2610-0042 ", "marks": ["k-88", "A5182", "Ｈ19"]}, "at": "2026_10_25_22_03_53"}, {"id": "b", "key": {"no": "無い"}, "at": "2026_10_25_22_03_53"}],
                     "value": {"equips": ["LS3"], "column": "班"}});
    let v = t.history(ask);
    let a = v["lots"]["a"].as_array().unwrap();
    let eqs: Vec<&str> = a.iter().map(|o| o[0].as_str().unwrap()).collect();
    assert_eq!((eqs.len(), eqs.first().map(|e| &e[..2]), eqs.contains(&"HOT"), eqs.contains(&"LS3")), (10, Some("DC"), true, true));
    assert!(a.windows(2).all(|w| w[0][1].as_i64() <= w[1][1].as_i64()), "作業開始の順");
    let ls3 = a.iter().find(|o| o[0] == "LS3").unwrap();
    assert_eq!((history::stamp(ls3[1].as_i64().unwrap()).as_str(), ls3[3].as_str()), ("2026/10/25 08:00", Some("甲")));
    assert_eq!(v["lots"]["b"], json!([]));
    assert_eq!(v["notes"], json!([]));
    let cols = t.ask("POST", "/api/history/columns", json!({"equip": "LS3"}));
    assert!(cols["columns"].as_array().unwrap().contains(&json!("通板速度")));
}

#[test]
fn the_role_decides_where_the_data_goes() {
    let t = T::new("role");
    let mut l = t.ask("GET", "/api/sources", Value::Null)["sources"].clone();
    // 実績のフォルダを「品質」に替える → 履歴の元ではなくなり、品質の一覧に設備ごとに出る
    l[1]["role"] = json!("quality");
    l[1]["groups"] = json!([{"name": "圧延", "equips": "HOT、CM*"}]);
    let r = t.ask("POST", "/api/sources", json!({"sources": l, "shared": true}));
    assert_eq!(r["ok"], true);
    let v = t.ask("GET", "/api/sources", Value::Null);
    assert_eq!((v["custom"].as_bool(), v["sources"][1]["found"][0]["name"].as_str()), (Some(true), Some("圧延")));
    assert_eq!(t.ask("POST", "/api/history", json!({"lots": []}))["any"], false);
    assert_eq!(t.ask("POST", "/api/quality", json!({"src": "work", "part": "HOT"}))["part"], "HOT");
    // 足りない登録は保存しない
    let bad = t.ask("POST", "/api/sources", json!({"sources": [{"name": "x", "pattern": "実績"}]}));
    assert!(bad["error"].as_str().unwrap().contains('*'));
    // 決めていない別の PC は、共有の初期値で始まる
    let other = Quality::new(&t.dir.join("home2"));
    let r = other.handle("GET", "/api/sources", &Value::Null, &t.cfg, &|| Some(t.dir.join("shared")), &|| false).unwrap();
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(v["sources"][1]["role"], "quality");
}

#[test]
fn a_changed_file_is_indexed_again() {
    let t = T::new("change");
    let ask = json!({"lots": [{"id": "a", "key": {"no": "L26-0010"}, "at": "2026_08_06_11_00_00"}]});
    let n = t.history(ask.clone())["lots"]["a"].as_array().unwrap().len();
    assert!(n > 5);
    // 1 台のファイルが消えたら、その設備の作業は履歴から消える
    std::fs::remove_file(t.dir.join("work").join("実績_HOT.parquet")).unwrap();
    // 「読み直す」は、元を確かめ直すまで待ってもらう（済んだことを聞きに来た問い合わせで、また始めはしない）
    let mut again = ask.clone();
    again["fresh"] = json!(true);
    let v = t.ask("POST", "/api/history", again.clone());
    assert!(v["building"].is_object() && v["after"].is_u64(), "{v}");
    let old = v["ver"].as_u64();
    let v = t.history(again);
    assert_eq!(v["lots"]["a"].as_array().unwrap().len(), n - 1);
    assert!(v["ver"].as_u64() > old, "索引が変わったと分かる");
    let runs = t.q.0.build.hold().started;
    t.history(ask);
    assert_eq!(t.q.0.build.hold().started, runs);
}

#[test]
fn sources_changed_while_indexing_are_not_missed() {
    let t = T::new("midway");
    // 古い登録で作っている途中に登録が替わった形: その回の終わりを「済んだ」にしない
    let (old, _) = t.q.sources(&t.cfg, &|| None);
    t.q.0.build.hold().gen = 1;
    t.q.0.build(&old, 0, false);
    assert!(t.q.0.build.hold().at.is_none());
    let v = t.history(json!({"lots": [{"id": "a", "key": {"no": "L26-0010"}, "at": "2026_08_06_11_00_00"}]}));
    assert!(v["lots"]["a"].as_array().unwrap().len() > 5);
}

#[test]
fn the_table_goes_first_and_the_works_are_read_behind() {
    // 表が先の間（hold）は、設備の並びを答えるだけで、共有の実績は写し始めない
    let t = T::new("hold");
    let copies = || {
        let l = std::fs::read_dir(t.dir.join("home").join("quality")).into_iter().flatten().flatten();
        l.filter(|e| e.path().extension().is_some_and(|x| x == "parquet")).count()
    };
    let v = t.ask("POST", "/api/history", json!({"lots": [], "hold": true}));
    assert_eq!((v["any"].as_bool(), v["checking"].as_bool(), v["building"].is_null()), (Some(true), Some(false), false), "{v}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(copies(), 0);
    t.history(json!({"lots": []}));
    assert_eq!(copies(), 38);

    // 写している途中で利用者が読み始めたら、済んで少し静かになるまで次の 1 塊へ進まない
    let front: Arc<Front> = Arc::default();
    let (steps, go) = (AtomicUsize::new(0), AtomicUsize::new(1));
    std::thread::scope(|s| {
        s.spawn(|| {
            while go.load(Ordering::SeqCst) > 0 {
                front.rest();
                steps.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        std::thread::sleep(Duration::from_millis(50));
        let moved = |ms: u64| {
            let n = steps.load(Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(ms));
            steps.load(Ordering::SeqCst) - n
        };
        assert!(moved(50) > 0, "待たせている読みが無ければ進む");
        let waiting = front.enter();
        moved(50);
        assert_eq!(moved(200), 0);
        drop(waiting);
        assert_eq!(moved(200), 0, "次の読みが続けて来ることがある");
        std::thread::sleep(QUIET);
        assert!(moved(50) > 0, "静かになったら続ける");
        go.store(0, Ordering::SeqCst);
    });
}

#[test]
fn a_lot_meets_only_the_works_of_the_same_inspection_material_and_temper() {
    let t = T::new("marks");
    let at = "2026_08_06_11_00_00";
    let [insp, mat, tmp] = sample::marks("L26-0010", 10);
    let v = t.history(json!({"lots": [
        {"id": "a", "key": {"no": "L26-0010", "marks": [insp, mat, tmp]}, "at": at},
        {"id": "b", "key": {"no": "L26-0010", "marks": ["K-99", mat, tmp]}, "at": at},
        {"id": "c", "key": {"no": "L26-0010"}, "at": at},
    ]}));
    let n = |id: &str| v["lots"][id].as_array().unwrap().len();
    assert!(n("a") > 5 && n("b") == 0 && n("c") == n("a"), "{v}");
    assert_eq!((v["apart"]["b"]["at"].as_u64(), v["apart"]["b"]["theirs"].as_str()), (Some(0), Some("K-20")), "外した訳を答える");
    assert_eq!(v["apart"].as_object().unwrap().len(), 1);
}

#[test]
fn the_copies_are_served_when_the_share_is_gone() {
    let t = T::new("gone");
    let ask = json!({"lots": [{"id": "a", "key": {"no": "L26-0010"}, "at": "2026_08_06_11_00_00"}]});
    let n = t.history(ask.clone())["lots"]["a"].as_array().unwrap().len();
    assert_eq!(t.ask("POST", "/api/quality", json!({"role": "work", "part": "CM3"}))["part"], "CM3");
    std::fs::rename(t.dir.join("work"), t.dir.join("away")).unwrap();
    // 次の起動
    let q = Quality::new(&t.dir.join("home"));
    let t2 = T { q, cfg: t.cfg.clone(), dir: t.dir.clone() };
    let v = t2.ask("POST", "/api/quality", json!({"role": "work", "part": "CM3"}));
    assert_eq!(v["part"], "CM3", "{v}");
    assert!(v["source"]["note"].as_str().unwrap().contains("届きません"));
    let v = t2.history(ask);
    assert_eq!(v["lots"]["a"].as_array().unwrap().len(), n, "前の履歴を出し続ける");
    assert!(v["notes"][0].as_str().unwrap().contains("届きません"));
}

#[test]
fn values_stay_readable_while_a_newer_copy_waits_for_the_index() {
    let t = T::new("newer");
    let ask = json!({"lots": [{"id": "a", "key": {"no": "Ｌ2610-0042 "}, "at": "2026_10_25_22_03_53"}], "value": {"equips": ["LS3"], "column": "班"}});
    let val = |v: &Value| v["lots"]["a"].as_array().unwrap().iter().find(|o| o[0] == "LS3").unwrap()[3].clone();
    assert_eq!(val(&t.history(ask.clone())), "甲");
    // 元が書き換わり、一覧の側が先に新しい写しを作った
    let f = t.dir.join("work").join("実績_LS3.parquet");
    let b = std::fs::read(&f).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&f, b).unwrap();
    t.ask("POST", "/api/quality/refresh", json!({"role": "work", "part": "LS3"}));
    assert_eq!(val(&t.ask("POST", "/api/history", ask.clone())), "甲", "索引が指す写しは残っている");
    let mut again = ask;
    again["fresh"] = json!(true);
    assert_eq!(val(&t.history(again)), "甲");
    let ls3 = stem_of(&f.to_string_lossy());
    let left = std::fs::read_dir(t.dir.join("home/quality")).unwrap().flatten();
    let gens: Vec<String> =
        left.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(&format!("{ls3}.g"))).collect();
    assert!(!gens.iter().any(|n| n.contains(".g1.")), "索引を新しくしたら、前の写しは片付ける: {gens:?}");
}

#[test]
fn a_date_column_with_a_separate_clock_and_a_missing_column() {
    let t = T::new("clock");
    let d = t.dir.join("w2");
    std::fs::create_dir_all(&d).unwrap();
    for (eq, extra) in [("A1", ", 速度 TEXT"), ("A2", "")] {
        let c = rusqlite::Connection::open(d.join(format!("実績_{eq}.sqlite3"))).unwrap();
        c.execute_batch(&format!("CREATE TABLE 実績 (ロット番号 TEXT, 作業開始_日付 TEXT, 作業開始_時刻 TEXT{extra})")).unwrap();
        let vals = if extra.is_empty() { "('L1', '2026-10-25 00:00:00', '0930')" } else { "('L1', '2026-10-25 00:00:00', '80500', '320')" };
        c.execute_batch(&format!("INSERT INTO 実績 VALUES {vals}")).unwrap();
    }
    let l = json!([{"key": "work", "name": "実績", "role": "work", "place": d, "pattern": "実績_*"}]);
    assert_eq!(t.ask("POST", "/api/sources", json!({"sources": l}))["ok"], true);
    let v = t.history(
        json!({"lots": [{"id": "a", "key": {"no": "L1"}, "at": "2026_10_25_22_03_53"}], "value": {"equips": ["A1", "A2"], "column": "速度"}}),
    );
    let got: Vec<(String, String, String)> = v["lots"]["a"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| (o[0].as_str().unwrap().into(), history::stamp(o[1].as_i64().unwrap()), o[3].as_str().unwrap().into()))
        .collect();
    let want = [("A1", "2026/10/25 08:05", "320"), ("A2", "2026/10/25 09:30", "")].map(|x| (x.0.into(), x.1.into(), x.2.into()));
    assert_eq!(got, want, "時刻の列を足す・無い列の値は空");
}

#[test]
fn what_left_the_list_leaves_the_history_even_if_the_quality_file_is_out_of_reach() {
    let t = T::new("moved");
    let ask = json!({"lots": [{"id": "a", "key": {"no": "L26-0010"}, "at": "2026_08_06_11_00_00"}]});
    let n = t.history(ask.clone())["lots"]["a"].as_array().unwrap().len();
    // 品質の元に届かないまま、実績のフォルダを移して登録し直す
    std::fs::remove_file(t.dir.join("q.sqlite3")).unwrap();
    std::fs::rename(t.dir.join("work"), t.dir.join("moved")).unwrap();
    let mut l = t.ask("GET", "/api/sources", Value::Null)["sources"].clone();
    l[1]["place"] = json!(t.dir.join("moved"));
    assert_eq!(t.ask("POST", "/api/sources", json!({"sources": l}))["ok"], true);
    assert_eq!(t.history(ask)["lots"]["a"].as_array().unwrap().len(), n, "古い場所の分が重ならない");
    // 道は 1 段ずつつなぐ（"a/b" と書くと、Windows では製品の道と字が違い、写しの名前が合わない）
    let copied = |dir: &str| {
        let src = t.dir.join(dir).join("実績_HOT.parquet");
        t.dir.join("home/quality").join(format!("{}.json", stem_of(&src.to_string_lossy()))).exists()
    };
    assert_eq!((copied("moved"), copied("work")), (true, false), "古い場所の写しも残らない");
}

#[test]
fn a_file_that_cannot_be_indexed_does_not_pile_up_copies() {
    let t = T::new("pile");
    let f = t.dir.join("work").join("実績_X1.sqlite3");
    let again = json!({"lots": [], "fresh": true});
    for i in 0..4 {
        let _ = std::fs::remove_file(&f);
        let c = rusqlite::Connection::open(&f).unwrap();
        c.execute_batch(&format!("CREATE TABLE 別物 (a TEXT); INSERT INTO 別物 VALUES ('{}')", "x".repeat(5000 * (i + 1)))).unwrap();
        drop(c);
        let v = t.history(again.clone());
        assert!(v["notes"].to_string().contains("X1: ロット番号の列が見つかりません"), "{}", v["notes"]);
    }
    let stem = format!("{}.g", stem_of(&f.to_string_lossy()));
    let left = std::fs::read_dir(t.dir.join("home/quality")).unwrap().flatten();
    let n = left.filter(|e| e.file_name().to_string_lossy().starts_with(&stem)).count();
    assert!((1..=2).contains(&n), "残すのは、索引が指す写しと今の写しだけ: {n}");
}

#[test]
fn sources_found_later_on_the_share_start_the_index_again() {
    let t = T::new("late");
    // 共有に届かないまま始めた
    let r = |s: Option<PathBuf>| {
        let b = json!({"lots": [{"id": "a", "key": {"no": "L26-0010"}, "at": "2026_08_06_11_00_00"}]});
        let r = t.q.handle("POST", "/api/history", &b, &t.cfg, &|| s.clone(), &|| false).unwrap();
        serde_json::from_slice::<Value>(&r.body).unwrap()
    };
    while !r(None)["building"].is_null() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let gen = t.q.0.build.hold().gen;
    // 届いたら、全 PC の初期値に別の登録があった
    let d = t.dir.join("shared");
    std::fs::create_dir_all(&d).unwrap();
    let l =
        source::parse(&json!([{"key": "w", "name": "実績", "role": "work", "place": t.dir.join("work"), "pattern": "実績_C*"}])).unwrap();
    source::save(&d, &l).unwrap();
    t.q.0.sources.hold().as_mut().unwrap().1 = Instant::now().checked_sub(Duration::from_secs(1));
    assert!(r(Some(d.clone()))["building"].is_object(), "新しい登録で作り直すまで待ってもらう");
    assert_eq!(t.q.0.build.hold().gen, gen + 1);
}

#[test]
fn lots_that_differ_only_in_the_branch_number_meet_when_fewer_letters_are_compared() {
    let t = T::new("branch");
    let ask = json!({"lots": [{"id": "a", "key": {"no": "L26-0010-01"}, "at": "2026_08_06_11_00_00"}]});
    let n = |t: &T| t.history(ask.clone())["lots"]["a"].as_array().map_or(0, Vec::len);
    assert_eq!(n(&t), 0, "全部の字で合わせると、枝番の付いた番号は合わない");
    let mut l = t.ask("GET", "/api/sources", Value::Null)["sources"].clone();
    assert!(t.ask("POST", "/api/sources/check", json!({"source": l[1]}))["sample"]["lotNo"].as_str().unwrap().starts_with("L26-"));
    l[1]["lot_chars"] = json!(8);
    assert_eq!(t.ask("POST", "/api/sources", json!({"sources": l}))["ok"], true);
    assert!(n(&t) > 0, "先頭の 8 文字で合わせる");
}

#[test]
fn the_values_a_table_reads_are_counted_from_every_source() {
    let t = T::new("samples");
    let ask = |b: Value| t.ask("POST", "/api/quality/samples", b);
    // 写しがまだ無い間は空（共有を待たない）
    assert_eq!(ask(json!({"inputs": [["処置"]]}))["samples"], json!([]));
    t.ask("POST", "/api/quality", json!({}));
    let v = ask(json!({"inputs": [["無い名前", "処置"], ["品種"]]}));
    let rows = v["samples"].as_array().unwrap();
    let n: u64 = rows.iter().map(|r| r[1].as_u64().unwrap()).sum();
    assert_eq!((n, v["sources"].as_u64(), v["cut"].as_bool()), (40, Some(1), Some(false)), "{v}");
    assert!(rows.windows(2).all(|w| w[0][1].as_u64() >= w[1][1].as_u64()), "多い順");
    assert!(rows.iter().all(|r| r[0].as_array().unwrap().len() == 2));
    assert!(v["columns"].as_array().unwrap().contains(&json!("処置")));
    // 1 つ目の項目が無い元は数えない
    assert_eq!(ask(json!({"inputs": [["どこにも無い"]]}))["sources"], json!(0));
}
