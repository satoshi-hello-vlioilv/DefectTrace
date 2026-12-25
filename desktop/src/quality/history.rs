//! ロットの横断履歴: 実績のデータ元（設備ごとに分かれた数十のファイルでも）から、ロット番号ごとに「どの設備を・いつ通ったか」を引く。
//!
//! - 索引（作業場所の `quality/history.sqlite3`）に、実績の行ごとの ロット番号・設備・作業開始・作業終了・行の番号 だけを写す。
//!   元が変わったファイルの分だけ作り直す（40 設備でも、ふだんの確かめは更新時刻を見るだけ）。裏の糸で作り、できた分から引ける
//! - Parquet は SQLite に変えず、要る列だけを読む（parquet::scan）
//! - 列は設定（source.rs）で決めた物。空なら名前と中身から見分ける（detect）
//! - 1 つの検査のロットに合わせる履歴は、同じ番号の作業のうち検査の時刻に近いひと続き（chain）。番号は年で一周することがあるので、
//!   `SPLIT_DAYS` 日より離れた作業は別のロットと見る（LotScope の「ロットの流れ」と同じ決まり）
//! - 同じ設備で作業開始が同じ行は、1 つの作業（明細が何行あっても 1 回と数える）

use super::parquet;
use super::source::Source;
use super::sql::{self, qi, sql_err};
use crate::guard::Hold;
use crate::masters::norm;
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// 作業がこの日数より離れたら、同じ番号の別のロット
pub const SPLIT_DAYS: i64 = 30;
/// 索引の形の版（変えたら作り直す）
const VERSION: i64 = 3;

// ------------------------------------------------------------------ 日時

/// 日時の字 → 秒（時差は見ない）と、時刻まで読めたか。「2026/10/25 8:05」「2026-10-25 08:05:00.123」「202610250805」「2026年10月25日」
pub fn when(s: &str) -> Option<(i64, bool)> {
    let s = crate::masters::strip(s);
    // 時刻まで続けて書いた数字（12・14 桁）
    if s.is_ascii() && (s.len() == 12 || s.len() == 14) && s.bytes().all(|b| b.is_ascii_digit()) {
        let full = format!("{s:0<14}");
        return NaiveDateTime::parse_from_str(&full, "%Y%m%d%H%M%S").ok().map(|t| (t.and_utc().timestamp(), true));
    }
    let d = NaiveDate::parse_from_str(&sql::to_date(s)?, "%Y-%m-%d").ok()?;
    let t = clock(s);
    Some((d.and_time(t.unwrap_or_default()).and_utc().timestamp(), t.is_some()))
}

/// 字の中の時刻（「8:05」「08:05:30」）。無ければ None
fn clock(s: &str) -> Option<NaiveTime> {
    let word = s.split([' ', 'T', '　']).find(|w| w.contains(':'))?;
    let mut n = word.split(':').map(|x| x.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>());
    NaiveTime::from_hms_opt(n.next()?.ok()?, n.next()?.ok()?, n.next().and_then(Result::ok).unwrap_or(0))
}

/// 数字だけの時刻なら、その字（「805」「80500」「0805」。表計算を通った「805.0」も）
fn clock_digits(s: &str) -> Option<&str> {
    let s = crate::masters::strip(s);
    let s = s.strip_suffix(".0").unwrap_or(s);
    ((1..=6).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
}

/// 時刻の列の値（「8:05」のほか、数字だけの物も）。secs … その列の数字は秒まである（頭の 0 は落ちていることがある）
fn clock_cell(s: &str, secs: bool) -> Option<NaiveTime> {
    let Some(d) = clock_digits(s) else { return clock(s) };
    let n: u32 = d.parse().ok()?;
    let n = if secs { n } else { n * 100 };
    NaiveTime::from_hms_opt(n / 10_000, n / 100 % 100, n % 100)
}

/// 秒 → 「2026/10/25 08:05」
pub fn stamp(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.format("%Y/%m/%d %H:%M").to_string()).unwrap_or_default()
}

fn text_of(v: &Sql) -> String {
    sql::cell_text(v.into()).unwrap_or_default()
}

// ------------------------------------------------------------------ 列の見分け

/// 履歴に使う列（空は「無い」）。start_clock … 作業開始が日付だけのとき、時刻を持つ列
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cols {
    pub lot: String,
    pub equip: String,
    pub start: String,
    pub start_clock: String,
    pub end: String,
    pub end_clock: String,
}

/// 列の中から履歴に使う物を決める（設定で決めた物が先。cs … 全部の列・dates … 日付と読める列）
pub fn detect(cs: &[String], dates: &[String], s: &Source) -> Cols {
    let set = |want: &str| cs.iter().find(|c| *c == want).cloned();
    let n: Vec<String> = cs.iter().map(|c| norm(c)).collect();
    // 名前に words のどれかを含む日付の列（前の言葉ほど強い）
    let dated = |words: &[&str], not: &str| {
        words
            .iter()
            .find_map(|w| (0..cs.len()).find(|&i| dates.contains(&cs[i]) && n[i].contains(w) && cs[i] != not).map(|i| cs[i].clone()))
    };
    // 「…_日付」と対の「…_時刻」（日付の列に時刻が入っていないとき）
    let pair = |c: &str| {
        ["日付", "年月日", "日"]
            .iter()
            .filter_map(|d| c.strip_suffix(d))
            .find_map(|head| ["時刻", "時間", "時分"].iter().find_map(|t| set(&format!("{head}{t}"))))
            .unwrap_or_default()
    };
    let start = set(&s.start)
        .or_else(|| dated(&["作業開始", "開始"], ""))
        .or_else(|| dated(&["作業日", "実績日", "日時", "日付"], ""))
        .or_else(|| dates.first().cloned())
        .unwrap_or_default();
    let end = set(&s.end)
        .or_else(|| set(&start.replace("開始", "終了")).filter(|c| *c != start))
        .or_else(|| dated(&["作業終了", "終了", "完了"], &start))
        .unwrap_or_default();
    let equip = set(&s.equip).or_else(|| (!s.folder()).then(|| set("設備").or_else(|| set("設備名"))).flatten()).unwrap_or_default();
    Cols {
        lot: set(&s.lot).unwrap_or_else(|| sql::lot_column(cs)),
        equip,
        start_clock: pair(&start),
        end_clock: if end.is_empty() { String::new() } else { pair(&end) },
        start,
        end,
    }
}

/// 写し（Parquet か SQLite）の 表・列・日付の列・履歴に使う列
pub struct Shape {
    pub table: String,
    pub tables: Vec<String>,
    pub columns: Vec<String>,
    pub cols: Cols,
    /// ロット番号の実例（突き合わせの形。合わせる字数を選ぶ手がかりに見せる）
    pub lot: String,
}

pub fn shape(copy: &Path, s: &Source) -> Result<Shape, String> {
    let c = if parquet::is_parquet(copy) { parquet::head_db(copy, s.role.table())? } else { sql::connect_ro(copy)? };
    let tables = sql::tables(&c)?;
    let table = sql::pick_table(&tables, "", if s.table.is_empty() { s.role.table() } else { &s.table });
    let columns = sql::columns(&c, &table)?;
    let mut dates = sql::date_columns(&c, &table, &columns)?;
    // まだ 1 行も無い設備は、中身で見分けられないので名前だけで（行が入ればまた見る）
    let any = c.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {})", qi(&table)), [], |r| r.get::<_, bool>(0)).map_err(sql_err)?;
    if !any {
        dates.clone_from(&columns);
    }
    // 「作業開始」の列の見本が全部空（まだ始めていない行が続く）でも、別の日付の列を作業開始と取り違えない
    for col in columns.iter().filter(|x| norm(x).contains("作業開始") && !norm(x).contains("時刻")) {
        if !dates.contains(col) {
            let q = qi(col);
            let full = format!("SELECT EXISTS (SELECT 1 FROM {} WHERE {q} IS NOT NULL AND {q}<>'')", qi(&table));
            if !c.query_row(&full, [], |r| r.get::<_, bool>(0)).map_err(sql_err)? {
                dates.push(col.clone());
            }
        }
    }
    let cols = detect(&columns, &dates, s);
    let lot = if columns.contains(&cols.lot) {
        let q = qi(&cols.lot);
        let one = format!("SELECT {q} FROM {} WHERE {q} IS NOT NULL AND {q}<>'' LIMIT 1", qi(&table));
        c.query_row(&one, [], |r| r.get::<_, Sql>(0)).optional().map_err(sql_err)?.map_or_else(String::new, |v| lot_key(&text_of(&v), 0))
    } else {
        String::new()
    };
    Ok(Shape { table, tables, columns, cols, lot })
}

/// 列の値を 1 行ずつ（行の番号・want の順の値）。Parquet は要る列だけを読む。無い列は Err
fn read(copy: &Path, table: &str, want: &[String], mut each: impl FnMut(i64, &[Sql]) -> Result<(), String>) -> Result<(), String> {
    if parquet::is_parquet(copy) {
        return parquet::scan(copy, want, each);
    }
    let c = sql::connect_ro(copy)?;
    // SQLite は、無い列を " " で囲むと、その名前の字を値として返してしまう
    let have = sql::columns(&c, table)?;
    if let Some(w) = want.iter().find(|w| !have.contains(w)) {
        return Err(format!("列「{w}」がありません"));
    }
    let list = want.iter().map(|w| qi(w)).collect::<Vec<_>>().join(", ");
    let mut st = c.prepare(&format!("SELECT rowid, {list} FROM {}", qi(table))).map_err(sql_err)?;
    let mut rows = st.query([]).map_err(sql_err)?;
    let mut row = vec![];
    while let Some(r) = rows.next().map_err(sql_err)? {
        row.clear();
        for i in 0..want.len() {
            row.push(r.get::<_, Sql>(i + 1).map_err(sql_err)?);
        }
        each(r.get(0).map_err(sql_err)?, &row)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ 索引

/// 1 つの作業。
#[derive(Clone, Debug, PartialEq)]
pub struct Op {
    pub eq: String,
    pub start: i64,
    pub end: Option<i64>,
    /// 元のファイル（part の番号）と行の番号（実績の値を引くのに使う）
    pub part: i64,
    pub row: i64,
}

/// ロット番号の突き合わせの形（NFKC・空白なし・大文字。chars が 0 でなければ先頭の chars 文字）
pub fn lot_key(no: &str, chars: usize) -> String {
    let k = norm(no);
    if chars == 0 {
        k
    } else {
        k.chars().take(chars).collect()
    }
}

/// 索引に入れる 1 ファイル
pub struct Job<'a> {
    pub src: &'a Source,
    /// 設備の名前（列に設備があればそちら）
    pub name: &'a str,
    pub path: &'a str,
    pub copy: &'a Path,
}

impl Job<'_> {
    /// 作り直すかを決める印（写しの世代と、読み方に関わる設定）
    fn sig(&self) -> String {
        let s = self.src;
        let at = std::fs::metadata(self.copy).and_then(|m| m.modified()).ok();
        let at = at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        let copy = self.copy.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        [&copy, &at.to_string(), self.name, &s.table, &s.lot, &s.equip, &s.start, &s.end, &s.lot_chars.to_string()]
            .map(|x| x as &str)
            .join("\u{1f}")
    }
}

pub struct Index {
    c: Mutex<Option<Connection>>,
    path: std::path::PathBuf,
    /// 中身が変わるたびに増える（前に引いた答えが、もう古いかを見分ける）
    ver: AtomicU64,
}

impl Index {
    pub fn new(path: std::path::PathBuf) -> Index {
        Index { c: Mutex::default(), path, ver: AtomicU64::new(0) }
    }

    pub fn ver(&self) -> u64 {
        self.ver.load(Ordering::SeqCst)
    }

    fn touched(&self) {
        self.ver.fetch_add(1, Ordering::SeqCst);
    }

    /// 索引のファイルを捨てる
    fn drop_file(&self) {
        for tail in ["", "-wal", "-shm"] {
            let mut p = self.path.clone().into_os_string();
            p.push(tail);
            let _ = std::fs::remove_file(p);
        }
    }

    /// 索引を開いて使う（無ければ作る。壊れていたら作り直す: 元はいつでも読み直せる）
    fn with<T>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let mut g = self.c.hold();
        if g.is_none() {
            let open = || -> rusqlite::Result<Connection> {
                let c = Connection::open(&self.path)?;
                c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=OFF;")?;
                if c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != VERSION {
                    c.execute_batch(&format!(
                        "DROP TABLE IF EXISTS part; DROP TABLE IF EXISTS op; DROP TABLE IF EXISTS equip;
                         CREATE TABLE part (id INTEGER PRIMARY KEY AUTOINCREMENT, src TEXT, path TEXT UNIQUE, copy TEXT, tbl TEXT, sig TEXT, chars INTEGER, note TEXT);
                         CREATE TABLE op (part INTEGER, eq TEXT, lot TEXT, t0 INTEGER, t1 INTEGER, row INTEGER);
                         CREATE TABLE equip (part INTEGER, eq TEXT, n INTEGER);
                         CREATE INDEX op_lot ON op (lot); CREATE INDEX op_part ON op (part);
                         PRAGMA user_version={VERSION};"
                    ))?;
                }
                Ok(c)
            };
            let _ = std::fs::create_dir_all(self.path.parent().unwrap_or(Path::new(".")));
            *g = Some(open().or_else(|_| {
                self.drop_file();
                open().map_err(sql_err)
            })?);
        }
        let r = f(g.as_mut().ok_or("履歴の索引を開けません")?);
        // 開いた後で壊れていると分かった（停電など）: 捨てて、次の確かめで作り直す
        if let Err(rusqlite::Error::SqliteFailure(e, _)) = &r {
            if matches!(e.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) {
                *g = None;
                self.drop_file();
                self.touched();
            }
        }
        r.map_err(sql_err)
    }

    /// 1 ファイルを索引に入れる（変わっていなければ何もしない）。読めなければ訳を残し、前の分で引き続ける（次の確かめでまた試す）
    pub fn put(&self, j: &Job) -> Result<bool, String> {
        let sig = j.sig();
        let old: Option<String> = self.with(|c| {
            let mut st = c.prepare("SELECT sig FROM part WHERE path=?1")?;
            let mut r = st.query([j.path])?;
            r.next()?.map(|r| r.get(0)).transpose()
        })?;
        if old.as_deref() == Some(sig.as_str()) {
            return Ok(false);
        }
        let copy = j.copy.to_string_lossy();
        let (table, ops) = match self.ops_of(j) {
            Ok(x) => x,
            Err(e) => {
                self.with(|c| {
                    if c.execute("UPDATE part SET note=?2, sig='' WHERE path=?1", params![j.path, e])? == 0 {
                        c.execute(
                            "INSERT INTO part (src, path, copy, tbl, sig, chars, note) VALUES (?1, ?2, ?3, '', '', ?4, ?5)",
                            params![j.src.key, j.path, copy, j.src.lot_chars as i64, e],
                        )?;
                    }
                    Ok(())
                })?;
                return Err(e);
            }
        };
        self.with(|c| {
            let tx = c.transaction()?;
            let old: Vec<i64> =
                tx.prepare("SELECT id FROM part WHERE path=?1")?.query_map([j.path], |r| r.get(0))?.collect::<Result<_, _>>()?;
            old.into_iter().try_for_each(|id| forget(&tx, id))?;
            tx.execute(
                "INSERT INTO part (src, path, copy, tbl, sig, chars, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6, '')",
                params![j.src.key, j.path, copy, table, sig, j.src.lot_chars as i64],
            )?;
            let id = tx.last_insert_rowid();
            {
                let mut st = tx.prepare("INSERT INTO op VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
                for (lot, eq, t0, t1, row) in &ops {
                    st.execute(params![id, eq, lot, t0, t1, row])?;
                }
            }
            // 設備の一覧は何度も引くので、作業（数百万行）から数え直さずに済むように持っておく
            tx.execute("INSERT INTO equip SELECT part, eq, COUNT(*) FROM op WHERE part=?1 GROUP BY eq", [id])?;
            tx.commit()
        })?;
        self.touched();
        Ok(true)
    }

    /// 元のファイルから作業を読む → (表, (ロット, 設備, 開始, 終了, 行)…)。同じロット・設備・開始の行は 1 つに（終了は遅い方）
    #[allow(clippy::type_complexity)]
    fn ops_of(&self, j: &Job) -> Result<(String, Vec<(String, String, i64, Option<i64>, i64)>), String> {
        let sh = shape(j.copy, j.src)?;
        let k = sh.cols;
        if k.lot.is_empty() {
            return Err("ロット番号の列が見つかりません".into());
        }
        if k.start.is_empty() {
            return Err("作業開始の日時の列が見つかりません".into());
        }
        let want: Vec<String> =
            [&k.lot, &k.start, &k.equip, &k.start_clock, &k.end, &k.end_clock].into_iter().filter(|c| !c.is_empty()).cloned().collect();
        let at = |c: &str| want.iter().position(|w| w == c);
        let (eq, sc, end, ec) = (at(&k.equip), at(&k.start_clock), at(&k.end), at(&k.end_clock));
        // 時刻の列が数字だけのとき、時分か時分秒かは列の中のいちばん長い物で決める（1 つずつ見ると、0 時台が読み分けられない）
        let clocks: Vec<String> = [&k.start_clock, &k.end_clock].into_iter().filter(|c| !c.is_empty()).cloned().collect();
        let mut secs = false;
        if !clocks.is_empty() {
            read(j.copy, &sh.table, &clocks, |_, row| {
                secs |= row.iter().any(|v| clock_digits(&text_of(v)).is_some_and(|d| d.len() > 4));
                Ok(())
            })?;
        }
        let time = |row: &[Sql], d: usize, clk: Option<usize>| -> Option<i64> {
            let (t, full) = when(&text_of(&row[d]))?;
            // 日付だけ（日時の型で書き出した日付は 0 時になる）なら、対の時刻の列を足す
            let add = clk.filter(|_| !full || t % 86_400 == 0).and_then(|i| clock_cell(&text_of(&row[i]), secs));
            Some(t + add.map_or(0, |c| (c - NaiveTime::MIN).num_seconds()))
        };
        let mut seen: HashMap<(String, String, i64), usize> = HashMap::new();
        let mut ops: Vec<(String, String, i64, Option<i64>, i64)> = vec![];
        read(j.copy, &sh.table, &want, |n, row| {
            let lot = lot_key(&text_of(&row[0]), j.src.lot_chars);
            let Some(t0) = time(row, 1, sc).filter(|_| !lot.is_empty()) else { return Ok(()) };
            let t1 = end.and_then(|i| time(row, i, ec)).filter(|t| *t >= t0);
            let who =
                eq.map(|i| crate::masters::strip(&text_of(&row[i])).to_string()).filter(|s| !s.is_empty()).unwrap_or(j.name.to_string());
            match seen.entry((lot.clone(), who.clone(), t0)) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    let o = &mut ops[*e.get()];
                    o.3 = o.3.max(t1);
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(ops.len());
                    ops.push((lot, who, t0, t1, n));
                }
            }
            Ok(())
        })?;
        Ok((sh.table, ops))
    }

    /// 索引が指している、元 path の写し
    pub fn used(&self, path: &str) -> Result<Option<std::path::PathBuf>, String> {
        self.with(|c| c.query_row("SELECT copy FROM part WHERE path=?1", [path], |r| r.get::<_, String>(0)).optional())
            .map(|p| p.map(Into::into))
    }

    /// 今の実績の元に無いファイルの分を消す（live … 元の道が、今もあるか）
    pub fn keep_only(&self, live: impl Fn(&str) -> bool) -> Result<(), String> {
        self.with(|c| {
            let old: Vec<(i64, String)> =
                c.prepare("SELECT id, path FROM part")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            let gone: Vec<i64> = old.into_iter().filter(|o| !live(&o.1)).map(|o| o.0).collect();
            gone.iter().try_for_each(|id| forget(c, *id))?;
            Ok(!gone.is_empty())
        })
        .map(|gone| {
            if gone {
                self.touched()
            }
        })
    }

    /// 索引に入っている設備の名前と、作業の数
    pub fn equips(&self) -> Result<Vec<(String, i64)>, String> {
        self.with(|c| {
            let mut st = c.prepare("SELECT eq, SUM(n) FROM equip GROUP BY eq")?;
            let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
            r
        })
    }

    /// 作業が 1 つも入っていないファイル
    pub fn blank(&self) -> Result<Vec<String>, String> {
        self.with(|c| {
            let mut st = c.prepare("SELECT path FROM part WHERE id NOT IN (SELECT part FROM equip)")?;
            let r = st.query_map([], |r| r.get(0))?.collect();
            r
        })
    }

    /// ロット番号ごとの、検査の時刻 at に合う履歴（作業開始の順）。lots の順に返す（見つからなければ空）
    pub fn find(&self, lots: &[(String, i64)]) -> Result<Vec<Vec<Op>>, String> {
        self.with(|c| {
            let chars: Vec<i64> = c.prepare("SELECT DISTINCT chars FROM part")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            let mut st =
                c.prepare("SELECT o.eq, o.t0, o.t1, o.part, o.row FROM op o JOIN part p ON p.id=o.part WHERE o.lot=?1 AND p.chars=?2")?;
            // 同じ番号を何度も検査するので、番号ごとに 1 度だけ引く
            let mut memo: HashMap<&str, Vec<Op>> = HashMap::new();
            let mut out = Vec::with_capacity(lots.len());
            for (no, at) in lots {
                if !memo.contains_key(no.as_str()) {
                    let mut ops: Vec<Op> = vec![];
                    for n in &chars {
                        let key = lot_key(no, *n as usize);
                        if key.is_empty() {
                            continue;
                        }
                        let rows = st.query_map(params![key, n], |r| {
                            Ok(Op { eq: r.get(0)?, start: r.get(1)?, end: r.get(2)?, part: r.get(3)?, row: r.get(4)? })
                        })?;
                        for o in rows {
                            ops.push(o?);
                        }
                    }
                    ops.sort_by(|a, b| (a.start, a.end, &a.eq).cmp(&(b.start, b.end, &b.eq)));
                    memo.insert(no, ops);
                }
                out.push(chain(&memo[no.as_str()], *at));
            }
            Ok(out)
        })
    }

    /// 作業の行の、実績の列 col の値（ops の順。列が無い設備は空）
    pub fn values(&self, ops: &[(i64, i64)], col: &str) -> Result<Vec<String>, String> {
        let mut by: HashMap<i64, HashMap<i64, Vec<usize>>> = HashMap::new();
        for (i, (part, row)) in ops.iter().enumerate() {
            by.entry(*part).or_default().entry(*row).or_default().push(i);
        }
        let mut out = vec![String::new(); ops.len()];
        for (part, rows) in by {
            // 引いた後に入れ替わったファイルの分は空（版 ver が変わるので、画面が聞き直す）
            let at = self.with(|c| {
                c.query_row("SELECT copy, tbl FROM part WHERE id=?1", [part], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                    .optional()
            })?;
            let Some((copy, table)) = at else { continue };
            let got = read(Path::new(&copy), &table, &[col.to_string()], |n, v| {
                for &i in rows.get(&n).into_iter().flatten() {
                    out[i] = crate::masters::strip(&text_of(&v[0])).to_string();
                }
                Ok(())
            });
            // 列が無い設備は、値が無いだけ
            if let Some(e) = got.err().filter(|e| !e.ends_with("がありません")) {
                crate::guard::log(&format!("実績の列「{col}」を読めません: {copy}: {e}"));
            }
        }
        Ok(out)
    }

    /// 設備 eq の実績が入っている元のファイルの写し（列を並べるため。いちばん作業の多い物）
    pub fn copy_of(&self, eq: &str) -> Result<Option<(String, String)>, String> {
        self.with(|c| {
            let mut st =
                c.prepare("SELECT p.copy, p.src FROM equip e JOIN part p ON p.id=e.part WHERE e.eq=?1 ORDER BY e.n DESC LIMIT 1")?;
            let mut r = st.query([eq])?;
            r.next()?.map(|r| Ok((r.get(0)?, r.get(1)?))).transpose()
        })
    }

    /// 読めなかったファイルと訳
    pub fn notes(&self) -> Result<Vec<(String, String)>, String> {
        self.with(|c| {
            let mut st = c.prepare("SELECT path, note FROM part WHERE note<>'' ORDER BY path")?;
            let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
            r
        })
    }
}

/// 1 ファイルの分を消す
fn forget(c: &Connection, part: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM op WHERE part=?1", [part])?;
    c.execute("DELETE FROM equip WHERE part=?1", [part])?;
    c.execute("DELETE FROM part WHERE id=?1", [part])?;
    Ok(())
}

/// 時刻の順の作業から、at に近いひと続きを採る（作業どうし・at との間が SPLIT_DAYS 日より離れたら別のロット）
fn chain(ops: &[Op], at: i64) -> Vec<Op> {
    let gap = SPLIT_DAYS * 86_400;
    let mut runs: Vec<(i64, i64, usize, usize)> = vec![]; // 始まり・終わり・何番目から・何番目まで
    for (i, o) in ops.iter().enumerate() {
        let end = o.end.unwrap_or(o.start).max(o.start);
        match runs.last_mut().filter(|r| o.start - r.1 <= gap) {
            Some(r) => (r.1, r.3) = (r.1.max(end), i + 1),
            None => runs.push((o.start, end, i, i + 1)),
        }
    }
    let far = |r: &(i64, i64, usize, usize)| (r.0 - at).max(at - r.1).max(0);
    runs.into_iter().filter(|r| far(r) <= gap).min_by_key(far).map(|r| ops[r.2..r.3].to_vec()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> i64 {
        when(s).unwrap().0
    }

    fn op(eq: &str, a: &str, b: &str) -> Op {
        Op { eq: eq.into(), start: t(a), end: when(b).map(|x| x.0), part: 1, row: 0 }
    }

    #[test]
    fn reads_the_ways_a_time_is_written() {
        for s in ["2026/10/25 8:05", "2026-10-25 08:05:00", "2026-10-25T08:05:00.123", "202610250805", "20261025080500", "20261025 08:05"] {
            assert_eq!(when(s).map(|x| (stamp(x.0), x.1)), Some(("2026/10/25 08:05".into(), true)), "{s}");
        }
        assert_eq!(when("2026年10月25日").map(|x| (stamp(x.0), x.1)), Some(("2026/10/25 00:00".into(), false)));
        assert_eq!((when(""), when("CR1"), when("2026/13/01")), (None, None, None));
    }

    #[test]
    fn a_time_column_may_be_plain_digits() {
        let c = |s: &str, secs| clock_cell(s, secs).map(|t| t.format("%H:%M:%S").to_string()).unwrap_or_default();
        let hm = ["8:05", "805", "0805", "805.0", "45", "2570", ""].map(|s| c(s, false));
        assert_eq!(hm, ["08:05:00", "08:05:00", "08:05:00", "08:05:00", "00:45:00", "", ""]);
        let hms = ["8:05", "80500", "080530", "1530", "530", "0"].map(|s| c(s, true));
        assert_eq!(hms, ["08:05:00", "08:05:00", "08:05:30", "00:15:30", "00:05:30", "00:00:00"], "0 時台の頭の 0 が落ちた物");
    }

    #[test]
    fn finds_the_columns_by_name_and_by_content() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let all = s(&["ロット番号", "設備", "受注日", "BOX実績_作業開始_日付", "BOX実績_作業開始_時刻", "BOX実績_作業終了_日付", "重量"]);
        let dates = s(&["受注日", "BOX実績_作業開始_日付", "BOX実績_作業終了_日付"]);
        let folder = Source { pattern: "実績_*".into(), ..Default::default() };
        let c = detect(&all, &dates, &folder);
        assert_eq!((c.lot.as_str(), c.start.as_str(), c.end.as_str()), ("ロット番号", "BOX実績_作業開始_日付", "BOX実績_作業終了_日付"));
        assert_eq!((c.start_clock.as_str(), c.end_clock.as_str(), c.equip.as_str()), ("BOX実績_作業開始_時刻", "", ""));
        assert_eq!(detect(&all, &dates, &Source::default()).equip, "設備", "1 つのファイルなら設備の列を使う");
        let mine = Source { start: "受注日".into(), end: "無い列".into(), ..folder };
        assert_eq!(
            (detect(&all, &dates, &mine).start.as_str(), detect(&all, &dates, &mine).end.as_str()),
            ("受注日", "BOX実績_作業終了_日付")
        );
    }

    #[test]
    fn the_history_is_the_run_near_the_inspection() {
        let ops = [
            op("HOT", "2025/10/01 08:00", "2025/10/01 09:00"),
            op("HOT", "2026/10/01 08:00", "2026/10/01 09:00"),
            op("CR1", "2026/10/20 08:00", ""),
            op("LS3", "2026/10/25 08:00", "2026/10/25 09:00"),
        ];
        let got = chain(&ops, t("2026/10/25 08:15"));
        assert_eq!(got.iter().map(|o| o.eq.as_str()).collect::<Vec<_>>(), ["HOT", "CR1", "LS3"]);
        assert_eq!(chain(&ops, t("2025/10/05")).len(), 1, "1 年前に検査した同じ番号のロット");
        assert!(chain(&ops, t("2026/05/01")).is_empty(), "どの作業からも離れた検査");
    }
}
