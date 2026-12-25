//! 品質・実績のデータ（共有の Parquet・SQLite を手元へ写し、一覧・絞り込み・ロットの横断履歴に使う）。
//!
//! 読み込むデータは「データ元」として登録し、1 つずつ扱い（品質・実績）を選ぶ（source.rs。設備ごとの数十のファイルは、名前の決まり 1 つで登録）。
//! 手元へ写し（mirror.rs。Parquet は parquet.rs）、一覧は写しだけを SQL で引く（sql.rs。絞り込み・並べ替え・頁は SQL、計算列は SQL の関数）。
//! 実績は、ロットごとの設備の横断履歴の索引にもする（history.rs。検査の傾向・絞り込み・並びに使う）。
//!
//! 問い合わせ（答えは JSON。失敗は {error, kind}）:
//! - `POST /api/quality {src?, role?, part?, table, page, page_size, search, filters, sorts, calc}` → 1 頁
//!   `{src, part, table, tables, columns, lotColumn, dateColumns, rows: [[字|null…]…], count, page, page_size, range, sorts, dateHints, calcColumns, source}`
//!   （src が無ければその扱いの最初の元・part〈設備〉が無ければ最初のファイル）
//! - `POST /api/quality/values {…同じ…, column, key, find}` → 列の値（重複なし）と件数 `{values: [{value, count, all}], truncated}`
//! - `POST /api/quality/refresh {src?, role?, part?}` → 元をすぐ確かめる（変わっていれば写す）→ `{source}`
//! - `GET /api/sources` → `{sources: [登録 + {parts, groups: [{name, equips: [{name, file, modified, size}]}], others, error}], custom}`
//! - `POST /api/sources {sources, shared?}` … 保存（shared: 全 PC の初期値にも。開発者だけ）・`POST /api/sources/reset` … 初期値に戻す
//! - `POST /api/sources/check {source}` → 保存する前に当ててみる `{parts, groups, others, sample: {file, table, tables, columns, cols}, error}`
//! - `POST /api/history {lots: [{id, no, at: "2026_10_25_22_03_53"}], value?: {equips, column}, fresh?: true〈元を今すぐ確かめ直す〉}` →
//!   （hold: true〈共有は見に行かず、手元の索引で答える。表を先に出すため〉）
//!   `{groups: [{name, equips}], lots: {id: [[設備, 開始秒, 終了秒|null, 値?]…]}, building: {n, total}|null, notes, any,
//!   ver〈索引の版。変わったら前の答えは古い〉, checking〈裏で確かめている途中〉, after〈読み直しの続き: 次の問い合わせにそのまま添える〉}`
//! - `POST /api/quality/samples {inputs: [[項目の名前の候補…]…]}` → 変換表が読む値の組と件数（手元の写しだけを見る。共有は待たない）
//!   `{samples: [[[値…], 件数]…]〈多い順〉, columns: [全部の元の列], sources: 見たファイルの数, cut: 途中でやめたか}`
//! - `POST /api/history/columns {equip}` → その設備の実績の列 `{columns}`

pub mod history;
pub mod mirror;
pub mod parquet;
pub mod sample;
pub mod source;
pub mod sql;

use crate::app::Reply;
use crate::config::Config;
use crate::guard::Hold;
use crate::keep;
use chrono::NaiveDate;
use mirror::Mirror;
use serde_json::{json, Value};
use source::{Role, Scan, Source};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// フォルダの中を見直す間
const SCAN_TTL: Duration = Duration::from_secs(10);
/// 共有に届かず、全 PC の初期値があるか分からないとき、また見に行くまでの間
const UNSURE_TTL: Duration = Duration::from_secs(60);
/// 共有から同時に写す数
const COPIES: usize = 4;
/// 変換表の値を集める長さの上限（超えたら、そこまでの分で答える）・値の組の上限
const SAMPLE_TIME: Duration = Duration::from_millis(2500);
const SAMPLE_MAX: usize = 2000;

/// 設定の既定（LotScope の lot_list・work_log と同じ元・同じ間）
pub fn default_settings() -> Value {
    json!({
        "source": r"\\Nlmsrvngy03\Read\【New】仕掛\台帳\SIKADEF.sqlite3",
        "work_folder": r"\\Nlmsrvngy03\Read\【New】実績",
        "table": "",
        "refresh_seconds": 60,
        "stale_hours": 36,
        "page_size": 500,
    })
}

/// 既定に、書いてある項目だけを重ねた設定
fn settings(cfg: &Config) -> Value {
    let mut d = default_settings();
    for (k, v) in cfg.v["quality"].as_object().into_iter().flatten().filter(|x| !x.1.is_null()) {
        d[k] = v.clone();
    }
    d
}

/// 利用者を待たせている読み（ロットの値・画像など）。その間、裏の写しと索引作りは止まって、共有の線・ディスク・CPU を譲る。
/// 始める前だけでなく途中でも止まる: 大きなファイルを写し始めてから、利用者が別の日を選ぶことがある
#[derive(Default)]
pub struct Front {
    st: Mutex<Busy>,
    free: Condvar,
}

#[derive(Default)]
struct Busy {
    n: usize,
    /// 最後に済んだ時刻
    last: Option<Instant>,
}

/// 読みと読みの間（表は、列の目録 → 覚え → 値 と続けて聞く）に、裏の仕事が割り込まないように待つ間
const QUIET: Duration = Duration::from_millis(700);
/// 読みがずっと続いていても、裏の仕事を 1 歩だけ進めるまでの間（届かない共有を待つ読みが、いつまでも済まないことがある）
const MOST: Duration = Duration::from_secs(20);

/// 待たせている読みの印（落とすと済み）
pub struct Waiting(Arc<Front>);

impl Front {
    pub fn enter(self: &Arc<Self>) -> Waiting {
        self.st.hold().n += 1;
        Waiting(self.clone())
    }

    /// 裏の仕事が 1 歩ごとに呼ぶ: 待たせている読みが済んで、少し静かになるまで待つ
    fn rest(&self) {
        let until = Instant::now() + MOST;
        let mut g = self.st.hold();
        loop {
            let now = Instant::now();
            let quiet = if g.n > 0 { until } else { g.last.map_or(now, |t| t + QUIET) };
            let left = quiet.min(until).saturating_duration_since(now);
            if left.is_zero() {
                return;
            }
            g = self.free.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut g = self.0.st.hold();
        g.n -= 1;
        g.last = Some(Instant::now());
        self.0.free.notify_all();
    }
}

/// 履歴の索引を作っている様子
#[derive(Default)]
struct Build {
    running: bool,
    n: usize,
    total: usize,
    /// 登録を替えた回数（作っている間に替わったら、その回は済んだことにしない）
    gen: u64,
    /// 始めた回・済んだ回の番号（「読み直す」が、その回の済むのを待つ）
    started: u64,
    done: u64,
    /// 済んだ時刻（None: まだ・登録が替わった）
    at: Option<Instant>,
    /// 届かなかった元と訳
    notes: Vec<String>,
}

/// 決めた登録（読んだ物）と、いつまで使うか（None: 替えるまで）
type Chosen = (Option<Vec<Source>>, Option<Instant>);
/// 場所と名前の決まり
type Rule = (String, String);
/// 見た時刻と、見えた物
type Seen = (Instant, Result<Scan, String>);

struct Inner {
    home: PathBuf,
    dir: PathBuf,
    mirrors: Mutex<HashMap<String, Arc<Mirror>>>,
    /// None はまだ読んでいない
    sources: Mutex<Option<Chosen>>,
    scans: Mutex<HashMap<Rule, Seen>>,
    /// 最後に見えた設備とファイル（共有に届かないとき、写しで出し続ける）
    seen: Mutex<HashMap<Rule, Vec<(String, String)>>>,
    index: history::Index,
    build: Mutex<Build>,
    front: Arc<Front>,
}

pub struct Quality(Arc<Inner>);

fn fail(status: u16, msg: &str, kind: &str) -> Reply {
    Reply { status, ..Reply::json(&json!({"error": msg, "kind": kind})) }
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// 問い合わせの相手（元・その 1 ファイル・全部のファイル）
struct Target {
    src: Source,
    part: source::Part,
}

/// 写しの名前の幹（元の道から決まる）
fn stem_of(path: &str) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(path.as_bytes());
    std::iter::once("s".to_string()).chain(h.iter().take(8).map(|b| format!("{b:02x}"))).collect()
}

impl Inner {
    fn mirror(&self, path: &str) -> Arc<Mirror> {
        let mut m = self.mirrors.hold();
        let made = || {
            let stem = stem_of(path);
            mirror::adopt(&self.dir, "quality", &stem, path);
            Arc::new(Mirror::new(self.dir.clone(), &stem))
        };
        m.entry(path.into()).or_insert_with(made).clone()
    }

    /// もう登録に無い元の写しを消す（登録を替えた後・品質だけだった頃の写し）。paths … 今の元の全部のファイル
    fn drop_unused(&self, paths: &[String]) {
        let mine: Vec<String> = paths.iter().map(|p| stem_of(p)).collect();
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            // 写しと台帳だけ（<幹>.json・<幹>.g<世代>.…）。索引 history.sqlite3 には触らない
            let stem = n.split('.').next().unwrap_or("");
            let ours = stem == "quality" || (stem.len() == 17 && stem.starts_with('s'));
            if ours && !mine.iter().any(|m| m == stem) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// 元のファイルの並び（SCAN_TTL の間は覚えを使う）
    fn scan(&self, s: &Source, fresh: bool) -> Result<Scan, String> {
        let k = rule_of(s);
        if let Some((_, r)) = self.scans.hold().get(&k).filter(|x| !fresh && x.0.elapsed() < SCAN_TTL) {
            return r.clone();
        }
        let r = source::scan(s);
        if let Some(got) = r.as_ref().ok().filter(|x| !x.cut && s.folder()) {
            let now: Vec<(String, String)> = got.parts.iter().map(|p| (p.name.clone(), p.path.clone())).collect();
            if self.known(s).as_ref() != Some(&now) {
                let _ = std::fs::create_dir_all(&self.dir);
                let _ = keep::write_json(&self.seen_file(&k), &json!(now));
                self.seen.hold().insert(k.clone(), now);
            }
        }
        self.scans.hold().insert(k, (Instant::now(), r.clone()));
        r
    }

    fn seen_file(&self, k: &Rule) -> PathBuf {
        self.dir.join(format!("seen-{}.json", stem_of(&format!("{}\n{}", k.0, k.1))))
    }

    /// 最後に見えた (設備, ファイル)（共有は見に行かない）
    fn known(&self, s: &Source) -> Option<Vec<(String, String)>> {
        let k = rule_of(s);
        let mut m = self.seen.hold();
        if !m.contains_key(&k) {
            m.insert(k.clone(), serde_json::from_value(keep::read_json(&self.seen_file(&k))?).ok()?);
        }
        m.get(&k).cloned()
    }

    /// 1 ファイルを手元へ写し、変わっていれば索引に入れる（どのファイルで異常終了しても、ほかのファイルは続ける）
    fn index_one(&self, s: &Source, p: &source::Part, force: bool) -> Result<(), String> {
        let m = self.mirror(&p.path);
        let rest = || self.front.rest();
        let copy = m.ensure(&p.path, s.interval(), force, &rest)?;
        let put = || self.index.put(&history::Job { src: s, name: &p.name, path: &p.path, copy: &copy, rest: &rest }).map(|_| ());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(put));
        // 前の写しを消す（索引に入れられなかったときは、索引がまだ指している写しを残す）
        m.tidy(&self.index.used(&p.path)?.unwrap_or(copy));
        r.unwrap_or_else(|_| Err("読んでいる途中で異常終了しました".into()))
    }

    /// 実績の全部のファイルを手元へ写し、変わった分を索引に入れる（裏の糸で。COPIES 本を同時に写す）
    /// force: 間を置かずに、元が変わったかを今すぐ確かめる。gen: この登録の番号（途中で登録が替わったらやめる）
    fn build(&self, sources: &[Source], gen: u64, force: bool) {
        let stale = || self.build.hold().gen != gen;
        let mut notes = vec![];
        let mut keep: Vec<String> = vec![];
        let mut jobs: Vec<(&Source, source::Part)> = vec![];
        // 届かなかった元: 前に見えたファイルの分は、履歴も写しも残す。実績ならその場所・見えたことが無ければ何も片付けない
        let mut held: Vec<&str> = vec![];
        let mut sure = true;
        for s in sources.iter().filter(|s| !s.place.is_empty()) {
            let got = self.scan(s, true);
            let why = match &got {
                Ok(g) if g.cut => Some("フォルダを終わりまで見られませんでした".to_string()),
                Ok(_) => None,
                Err(e) => Some(e.clone()),
            };
            if let Some(e) = why {
                match (s.folder(), self.known(s)) {
                    (false, _) => keep.push(s.place.clone()),
                    (_, Some(l)) => keep.extend(l.into_iter().map(|x| x.1)),
                    _ => sure = false,
                }
                if s.role == Role::Work {
                    held.push(&s.place);
                    notes.push(format!("{}: {e}", s.name));
                }
            }
            let parts = got.unwrap_or_default().parts;
            keep.extend(parts.iter().map(|p| p.path.clone()));
            if s.role == Role::Work {
                jobs.extend(parts.into_iter().map(|p| (s, p)));
            }
        }
        self.build.hold().total = jobs.len();
        let next = AtomicUsize::new(0);
        let found = Mutex::new(&mut notes);
        std::thread::scope(|sc| {
            for _ in 0..COPIES.min(jobs.len()) {
                sc.spawn(|| {
                    while let Some((s, p)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        self.front.rest();
                        if stale() {
                            return;
                        }
                        if let Err(e) = self.index_one(s, p, force) {
                            found.hold().push(format!("{}: {e}", p.name));
                        }
                        self.build.hold().n += 1;
                    }
                });
            }
        });
        // 登録から外した・元から消えたファイルの分を片付ける
        if !stale() {
            if let Err(e) =
                self.index.keep_only(|path| jobs.iter().any(|j| j.1.path == path) || held.iter().any(|h| Path::new(path).starts_with(h)))
            {
                notes.push(e);
            }
            if sure {
                self.drop_unused(&keep);
            }
        }
        // 変わっていないファイルの「読めない」訳は索引が覚えている
        for (p, e) in self.index.notes().unwrap_or_default() {
            let name = jobs.iter().find(|j| j.1.path == p).map_or(p.clone(), |j| j.1.name.clone());
            let line = format!("{name}: {e}");
            if !notes.contains(&line) {
                notes.push(line);
            }
        }
        let mut b = self.build.hold();
        if b.gen == gen {
            (b.at, b.notes) = (Some(Instant::now()), notes);
        }
    }
}

fn rule_of(s: &Source) -> Rule {
    (s.place.clone(), s.pattern.clone())
}

impl Quality {
    /// home … 作業場所（写しと索引は home/quality に置く）
    pub fn new(home: &Path) -> Quality {
        let dir = home.join("quality");
        Quality(Arc::new(Inner {
            home: home.into(),
            index: history::Index::new(dir.join("history.sqlite3")),
            dir,
            mirrors: Mutex::default(),
            sources: Mutex::default(),
            scans: Mutex::default(),
            seen: Mutex::default(),
            build: Mutex::default(),
            front: Arc::default(),
        }))
    }

    /// 利用者を待たせている読みを始めた（返した物を落とすまで、裏の写しと索引作りは止まる）
    pub fn front(&self) -> Waiting {
        self.0.front.enter()
    }

    /// 登録したデータ元（決めた物が無ければ既定）と、決めた物か
    fn sources(&self, cfg: &Config, shared: &dyn Fn() -> Option<PathBuf>) -> (Vec<Source>, bool) {
        let mut g = self.0.sources.hold();
        let old = g.take_if(|x| x.1.is_some_and(|t| t < Instant::now()));
        let mine = g.get_or_insert_with(|| {
            let (l, sure) = source::load(&self.0.home, shared().as_deref());
            (l, (!sure).then(|| Instant::now() + UNSURE_TTL))
        });
        // 共有に届いて、登録が既定から替わった: 前の登録で作った索引を、済んだことにしない
        if old.is_some_and(|x| x.0 != mine.0) {
            self.renew();
        }
        match &mine.0 {
            Some(l) => (l.clone(), true),
            None => (source::defaults(&settings(cfg)), false),
        }
    }

    /// 問い合わせの元と設備（ファイル）を決める
    fn target(&self, list: &[Source], b: &Value) -> Result<Target, Reply> {
        let s = |k: &str| b[k].as_str().unwrap_or("");
        let role = Role::of(s("role"));
        let src = list.iter().find(|x| x.key == s("src") && x.role == role).or_else(|| list.iter().find(|x| x.role == role));
        let Some(src) = src.filter(|x| !x.place.is_empty()).cloned() else {
            return Err(fail(503, "データ元が決まっていません。「設定」の「データ元」で場所を入れてください。", "no_source"));
        };
        if !src.folder() {
            let part = source::Part { name: src.name.clone(), path: src.place.clone(), size: 0, modified: None };
            return Ok(Target { src, part });
        }
        // 届かない・途中までしか見えないときは、最後に見えた設備で（中身は写しを出す）
        let parts = match (self.0.scan(&src, false), self.0.known(&src)) {
            (Ok(s), None) => s.parts,
            (Ok(s), _) if !s.cut => s.parts,
            (_, Some(l)) => l.into_iter().map(|(name, path)| source::Part { name, path, size: 0, modified: None }).collect(),
            (Err(e), None) => return Err(fail(503, &e, "unreachable")),
        };
        // 工程の並びの最初の設備（どれも選んでいないとき、一覧のいちばん上の物を出す）
        let names: Vec<String> = parts.iter().map(|p| p.name.clone()).collect();
        let first = source::grouped(&names, &src.groups).into_iter().next().and_then(|g| g.1.into_iter().next()).unwrap_or_default();
        let find = |n: &str| parts.iter().find(|p| p.name == n).cloned();
        match find(s("part")).or_else(|| find(&first)) {
            Some(part) => Ok(Target { src, part }),
            None => {
                Err(fail(503, &format!("ファイル名の決まり「{}」に当たるファイルがありません: {}", src.pattern, src.place), "no_source"))
            }
        }
    }

    /// SQL で引く写し
    fn path(&self, t: &Target, force: bool) -> Result<PathBuf, Reply> {
        let m = self.0.mirror(&t.part.path);
        let copy = m.ensure(&t.part.path, t.src.interval(), force, &|| ()).map_err(|e| fail(503, &e, "unreachable"))?;
        // 実績の前の写しは、履歴の索引がまだ指しているので、索引を新しくした後に片付ける（index_one）
        if t.src.role == Role::Quality {
            m.tidy(&copy);
        }
        m.db(&copy, t.src.role.table()).map_err(|e| fail(503, &e, "unreachable"))
    }

    /// 元の様子（古いか: 元の更新時刻が stale_hours より前）
    fn state(&self, t: &Target) -> Value {
        let mut v = self.0.mirror(&t.part.path).info();
        v["configured"] = json!(t.part.path);
        let now = chrono::Local::now().timestamp() as f64;
        let h = t.src.stale_hours;
        v["stale"] = json!(h > 0. && v["modified"].as_f64().is_some_and(|m| now - m > h * 3600.));
        v["staleHours"] = json!(h);
        v
    }

    /// 問い合わせ 1 つ。shared … 共有の置き場（全 PC の初期値）・developer … 開発者か
    pub fn handle(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        cfg: &Config,
        shared: &dyn Fn() -> Option<PathBuf>,
        developer: &dyn Fn() -> bool,
    ) -> Option<Reply> {
        let gen = self.0.build.hold().gen;
        let (list, custom) = self.sources(cfg, shared);
        let size = settings(cfg)["page_size"].as_i64().unwrap_or(0);
        let r = match (method, path) {
            ("POST", "/api/quality") => self.target(&list, body).and_then(|t| {
                let p = self.path(&t, false)?;
                let mut a = sql::Ask::of(body, size);
                // 実績は、並びを決めていなければ作業の新しい順（ファイルの中の順は設備や書き出しで違うため）
                if t.src.role == Role::Work && a.sorts.as_array().is_none_or(|s| s.is_empty()) {
                    if let Ok(s) = history::shape(&p, &t.src) {
                        let by = [s.cols.start, s.cols.start_clock].into_iter().filter(|c| !c.is_empty());
                        a.sorts = by.map(|c| json!({"column": c, "dir": "desc"})).collect();
                    }
                }
                let mut v = sql::query(&p, &a, &t.src.table, today()).map_err(|e| fail(503, &e, "query"))?;
                if v["columns"].as_array().is_some_and(|c| c.iter().any(|c| *c == t.src.lot)) {
                    v["lotColumn"] = json!(t.src.lot);
                }
                (v["source"], v["src"], v["part"]) = (self.state(&t), json!(t.src.key), json!(t.part.name));
                Ok(Reply::json(&v))
            }),
            ("POST", "/api/quality/values") => self.target(&list, body).and_then(|t| {
                let p = self.path(&t, false)?;
                let a = sql::Ask::of(body, size);
                let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
                sql::values(&p, &a, &s("column"), &s("key"), &s("find"), &t.src.table, today())
                    .map(|v| Reply::json(&v))
                    .map_err(|e| fail(400, &e, "query"))
            }),
            ("POST", "/api/quality/refresh") => self.target(&list, body).map(|t| {
                let r = self.path(&t, true);
                let mut v = json!({"source": self.state(&t)});
                if let Err(e) = r {
                    v["error"] = serde_json::from_slice::<Value>(&e.body).unwrap_or(Value::Null)["error"].clone();
                }
                Reply::json(&v)
            }),
            ("POST", "/api/quality/samples") => Ok(self.samples(&list, body)),
            ("GET", "/api/sources") => {
                let l: Vec<Value> = list.iter().map(|s| self.listed(s, false)).collect();
                Ok(Reply::json(&json!({"sources": l, "custom": custom})))
            }
            ("POST", "/api/sources") => self.save(body, shared, developer),
            ("POST", "/api/sources/reset") => {
                let f = self.0.home.join(source::FILE);
                match keep::known(&f) {
                    true => {
                        let d = shared();
                        match source::shared(d.as_deref()) {
                            // 届かないまま戻すと、全 PC の初期値と違う物に固まってしまう
                            None if !d.as_deref().is_some_and(keep::reachable) => Err(fail(
                                503,
                                "共有の置き場に届かないので、全 PC の初期値を確かめられません。届くときに戻してください",
                                "unreachable",
                            )),
                            first => source::save(&self.0.home, &first.unwrap_or_else(|| source::defaults(&settings(cfg))))
                                .map_err(|e| fail(500, &e, "save")),
                        }
                    }
                    false => Ok(()),
                }
                .map(|_| {
                    self.forget();
                    Reply::json(&json!({"ok": true}))
                })
            }
            ("POST", "/api/sources/check") => source::parse(&json!([body["source"]]))
                .map_err(|e| fail(400, &e, "invalid"))
                .map(|l| Reply::json(&l.first().map(|s| self.listed(s, true)).unwrap_or(Value::Null))),
            ("POST", "/api/history") => self.history(&list, gen, body),
            ("POST", "/api/history/columns") => self.work_columns(&list, body["equip"].as_str().unwrap_or("")),
            _ => return None,
        };
        Some(r.unwrap_or_else(|e| e))
    }

    /// 登録が替わった: 履歴の索引を、新しい登録で作り直してもらう
    fn renew(&self) {
        let mut b = self.0.build.hold();
        (b.at, b.gen) = (None, b.gen + 1);
    }

    /// 登録を替えた後: 覚えを捨てて、次の問い合わせで読み直す
    fn forget(&self) {
        *self.0.sources.hold() = None;
        self.0.scans.hold().clear();
        self.renew();
    }

    fn save(&self, body: &Value, shared: &dyn Fn() -> Option<PathBuf>, developer: &dyn Fn() -> bool) -> Result<Reply, Reply> {
        let list = source::parse(&body["sources"]).and_then(|l| source::check(&l).map(|_| l)).map_err(|e| fail(400, &e, "invalid"))?;
        // 断るときは、この PC の分も変えない
        if body["shared"] == true && !developer() {
            return Err(fail(403, "全 PC の初期値を決められるのは開発者だけです", "denied"));
        }
        // 共有を先に（届かなければ、この PC の分も変えずに断る）
        if body["shared"] == true {
            let d = shared().ok_or_else(|| fail(503, "共有の置き場に届きません。何も保存していません", "unreachable"))?;
            source::save(&d, &list).map_err(|e| fail(500, &format!("共有の置き場に書けません。何も保存していません: {e}"), "save"))?;
        }
        source::save(&self.0.home, &list).map_err(|e| fail(500, &e, "save"))?;
        self.forget();
        Ok(Reply::json(&json!({"ok": true})))
    }

    /// 登録 1 つと、いま当たるファイル（まとまりごと）。look … 1 ファイルの中身を見て、列の見分けも返す
    fn listed(&self, s: &Source, look: bool) -> Value {
        let mut v = json!(s);
        let scan = self.0.scan(s, look);
        v["error"] = json!(scan.as_ref().err());
        let scan = scan.unwrap_or_default();
        let names: Vec<String> = scan.parts.iter().map(|p| p.name.clone()).collect();
        let groups = if s.folder() { source::grouped(&names, &s.groups) } else { vec![(String::new(), names)] };
        v["parts"] = json!(scan.parts.len());
        v["others"] = json!(scan.others);
        v["found"] = json!(groups
            .iter()
            .map(|(g, es)| {
                let es: Vec<Value> = es
                    .iter()
                    .filter_map(|e| scan.parts.iter().find(|p| &p.name == e))
                    .map(|p| {
                        let file = p.path.rsplit(['/', '\\']).next().unwrap_or("");
                        json!({"name": p.name, "file": file, "size": p.size, "modified": p.modified})
                    })
                    .collect();
                json!({"name": g, "equips": es})
            })
            .collect::<Vec<_>>());
        if look {
            let mut by_size: Vec<&source::Part> = scan.parts.iter().collect();
            by_size.sort_by_key(|p| p.size);
            // 見本は小さいファイルから（写すのが速い）。まだ 1 行も無い設備なら、中身のありそうな大きい物も見る
            let mut tried: Vec<&source::Part> =
                [0, by_size.len() / 2, by_size.len().saturating_sub(1)].iter().filter_map(|&i| by_size.get(i).copied()).collect();
            tried.dedup();
            for p in tried {
                let got = self.0.mirror(&p.path).ensure(&p.path, s.interval(), false, &|| ()).and_then(|copy| history::shape(&copy, s));
                match got {
                    Ok(h) => {
                        v["sample"] = json!({"file": p.path.rsplit(['/', '\\']).next(), "table": h.table, "tables": h.tables, "columns": h.columns,
                            "lot": h.cols.lot, "lotNo": h.lot, "insp_no": h.cols.marks[0], "material": h.cols.marks[1], "temper": h.cols.marks[2], "equip": h.cols.equip, "start": h.cols.start, "end": h.cols.end});
                        if !h.lot.is_empty() {
                            break;
                        }
                    }
                    Err(e) => {
                        v["error"] = json!(format!("{}: {e}", p.name));
                        break;
                    }
                }
            }
        }
        v
    }

    /// 履歴の索引を新しくする（要れば裏の糸を起こす）→ (待ってもらうなら〈済んだ数, 全部の数〉, 読み直しの続きの番号)。
    /// fresh: 読み直し（元が変わったかを今すぐ確かめる）・after: 前の答えの after（その回が済むまで待ってもらう）
    /// hold: 見直しを始めない（いまの索引で答える）
    fn refresh_history(
        &self,
        all: &[Source],
        gen: u64,
        fresh: bool,
        after: Option<u64>,
        hold: bool,
    ) -> (Option<(usize, usize)>, Option<u64>) {
        let every = all.iter().filter(|s| s.role == Role::Work).map(Source::interval).min().unwrap_or(SCAN_TTL);
        let mut b = self.0.build.hold();
        // いま走っている回は、頼まれる前に見終えたファイルがあるかもしれないので、その次の回を待つ
        let after = if fresh { Some(b.started + 1) } else { after.map(|n| n.min(b.started + 1)) }.filter(|n| *n > b.done);
        if b.gen != gen {
            // 登録を読んだ後に替わった（次の問い合わせで、新しい登録で始める）
            return (Some((0, 0)), after);
        }
        if !hold && !b.running && (after.is_some() || b.at.is_none_or(|t| t.elapsed() > every)) {
            (b.running, b.n, b.total, b.started) = (true, 0, 0, b.started + 1);
            let (me, all, force) = (self.0.clone(), all.to_vec(), after.is_some());
            std::thread::spawn(move || {
                // 途中で異常終了しても「作っている途中」のままにしない
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| me.build(&all, gen, force)));
                let mut b = me.build.hold();
                (b.running, b.done) = (false, b.started);
                if r.is_err() {
                    b.at = Some(Instant::now());
                }
            });
        }
        // 2 度目からの見直しは裏で済ませる（いまの索引で答える）
        ((b.at.is_none() || after.is_some()).then_some((b.n, b.total)), after)
    }

    fn history(&self, list: &[Source], gen: u64, body: &Value) -> Result<Reply, Reply> {
        let work: Vec<Source> = list.iter().filter(|s| s.role == Role::Work && !s.place.is_empty()).cloned().collect();
        if work.is_empty() {
            return Ok(Reply::json(&json!({"any": false, "groups": [], "lots": {}, "building": null, "notes": []})));
        }
        let (building, after) = self.refresh_history(list, gen, body["fresh"] == true, body["after"].as_u64(), body["hold"] == true);
        // 引く前に見る（引いている間に変わったら、次の問い合わせで版が違うと分かる）
        let (checking, ver) = (self.0.build.hold().running, self.0.index.ver());
        let bad = |e: String| fail(500, &e, "query");
        let lots = body["lots"].as_array().cloned().unwrap_or_default();
        let ask: Vec<(history::Key, i64)> = lots
            .iter()
            .map(|l| {
                let at = l["at"].as_str().unwrap_or("").get(..19).unwrap_or("");
                let at = chrono::NaiveDateTime::parse_from_str(at, "%Y_%m_%d_%H_%M_%S").map_or(0, |t| t.and_utc().timestamp());
                (serde_json::from_value(l["key"].clone()).unwrap_or_default(), at)
            })
            .collect();
        let found = self.0.index.find(&ask).map_err(bad)?;
        // 実績の値（指定した設備の、指定した列）
        let (eqs, col) = (&body["value"]["equips"], body["value"]["column"].as_str().unwrap_or(""));
        let eqs: Vec<&str> = eqs.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let mut vals: HashMap<(i64, i64), String> = HashMap::new();
        if !col.is_empty() {
            let ops: Vec<(i64, i64)> =
                found.iter().flat_map(|w| &w.ops).filter(|o| eqs.contains(&o.eq.as_str())).map(|o| (o.part, o.row)).collect();
            let got = self.0.index.values(&ops, col).map_err(bad)?;
            vals = ops.into_iter().zip(got).collect();
        }
        let mut out = serde_json::Map::new();
        let mut apart = serde_json::Map::new();
        for (l, w) in lots.iter().zip(&found) {
            if let Some(a) = &w.apart {
                apart.insert(l["id"].as_str().unwrap_or("").into(), json!(a));
            }
            let v: Vec<Value> = w.ops.iter().map(|o| json!([o.eq, o.start, o.end, vals.get(&(o.part, o.row))])).collect();
            out.insert(l["id"].as_str().unwrap_or("").into(), json!(v));
        }
        let mut names: Vec<String> = self.0.index.equips().map_err(bad)?.into_iter().map(|e| e.0).collect();
        // 作業の無い設備も、登録の一覧・作業実績と同じ台数になるように出す（0 と分かる）
        let blank = self.0.index.blank().map_err(bad)?;
        let parts = work.iter().filter_map(|s| self.0.known(s)).flatten();
        names.extend(parts.filter(|p| blank.contains(&p.1)).map(|p| p.0));
        names.sort_by(|a, b| crate::pyfmt::natcmp(a, b));
        names.dedup();
        let rules: Vec<source::Group> = work.iter().flat_map(|s| s.groups.clone()).collect();
        let groups: Vec<Value> = source::grouped(&names, &rules).into_iter().map(|(g, es)| json!({"name": g, "equips": es})).collect();
        let notes = self.0.build.hold().notes.clone();
        Ok(Reply::json(&json!({
            "any": true, "groups": groups, "lots": out, "apart": apart, "notes": notes, "ver": ver, "checking": checking, "after": after,
            "building": building.map(|(n, total)| json!({"n": n, "total": total})),
        })))
    }

    /// 変換表が読む値の組と件数（どのデータ元でも。1 つ目の項目がある元だけ・ほかの項目が無ければ空の字）
    fn samples(&self, list: &[Source], body: &Value) -> Reply {
        let inputs: Vec<Vec<String>> = body["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| c.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect())
            .collect();
        let mut jobs: Vec<(&Source, String)> = vec![];
        for s in list.iter().filter(|s| !s.place.is_empty()) {
            match s.folder() {
                true => jobs.extend(self.0.known(s).unwrap_or_default().into_iter().map(|x| (s, x.1))),
                false => jobs.push((s, s.place.clone())),
            }
        }
        let end = Instant::now() + SAMPLE_TIME;
        let (next, seen, cut) = (AtomicUsize::new(0), AtomicUsize::new(0), std::sync::atomic::AtomicBool::new(false));
        // 値の組ごとの件数と、見つけた項目の名前
        type Found = (HashMap<Vec<String>, u64>, Vec<String>);
        let found: Mutex<Found> = Mutex::default();
        let one = |s: &Source, path: &str| -> Result<(), String> {
            let Some(copy) = self.0.mirror(path).local() else { return Ok(()) };
            let sh = history::shape(&copy, s)?;
            {
                let mut f = found.hold();
                for c in &sh.columns {
                    if !f.1.contains(c) {
                        f.1.push(c.clone())
                    }
                }
            }
            let at: Vec<Option<&String>> = inputs.iter().map(|c| crate::conversions::match_column(c, &sh.columns)).collect();
            let want: Vec<String> = at.iter().flatten().map(|c| c.to_string()).collect();
            if !matches!(at.first(), Some(Some(_))) {
                return Ok(());
            }
            let mut mine: HashMap<Vec<String>, u64> = HashMap::new();
            // 時間切れは、そこまでの分を使う
            let _ = history::read(&copy, &sh.table, &want, |row, v| {
                if row % 1024 == 0 && Instant::now() > end {
                    cut.store(true, Ordering::Relaxed);
                    return Err(String::new());
                }
                let mut v = v.iter();
                let key: Vec<String> = at.iter().map(|c| c.and_then(|_| v.next()).map(history::text_of).unwrap_or_default()).collect();
                *mine.entry(key).or_default() += 1;
                Ok(())
            });
            seen.fetch_add(1, Ordering::Relaxed);
            let mut f = found.hold();
            for (k, n) in mine {
                *f.0.entry(k).or_default() += n;
            }
            Ok(())
        };
        std::thread::scope(|sc| {
            for _ in 0..COPIES.min(jobs.len()) {
                sc.spawn(|| {
                    while let Some((s, p)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if Instant::now() > end {
                            cut.store(true, Ordering::Relaxed);
                            return;
                        }
                        // 読めない元は飛ばす（ここは実例を見せるだけ。読めない理由は、その元の一覧で出る）
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(s, p)));
                    }
                });
            }
        });
        let (rows, mut columns) = found.into_inner().unwrap_or_else(|e| e.into_inner());
        let mut rows: Vec<(Vec<String>, u64)> = rows.into_iter().collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        rows.truncate(SAMPLE_MAX);
        columns.sort();
        Reply::json(&json!({"samples": rows, "columns": columns, "sources": seen.into_inner(), "cut": cut.into_inner()}))
    }

    fn work_columns(&self, list: &[Source], eq: &str) -> Result<Reply, Reply> {
        let bad = |e: String| fail(500, &e, "query");
        let Some((copy, src)) = self.0.index.copy_of(eq).map_err(bad)? else {
            return Ok(Reply::json(&json!({"columns": []})));
        };
        let s = list.iter().find(|s| s.key == src).cloned().unwrap_or_default();
        let h = history::shape(Path::new(&copy), &s).map_err(bad)?;
        Ok(Reply::json(&json!({"columns": h.columns, "lot": h.cols.lot})))
    }
}

#[cfg(test)]
mod tests;
