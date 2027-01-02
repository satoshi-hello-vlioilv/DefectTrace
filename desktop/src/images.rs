//! ロットの画像: 画像フォルダの見分け・名前の一覧・縮小画像づくり（裏・並べて）・原寸の取り出し。
//!
//! 決め方: 7 案を同じロットで測って、別のエージェントが採点した（program/tools/proposals/2026-10-26-image-loading.*。v7 に決めた）。
//! - 名前は CAB の頭だけを読んで先に出す（開いた瞬間に、カードの枠と数を全部並べられる）
//! - 作業場所には縮小画像だけを書く（原寸を展開してディスクへ書かない。書く量は版 3.8 の約 1/20）
//! - 裏の仕事は画面の並びの順（前ほど先）。いま開いたロットを先にし、画面が欲しがった縮小画像はその CAB を最優先へ割り込ませる
//! - 縮小は 1 枚ずつ PC の芯へ配る。CAB は 1 回で読み、伸ばしながら縮める（読み直さない）
//! - 原寸は開いたときに CAB をメモリで伸ばし、最近の CAB は覚えておく（同じ CAB の続きはすぐ出る）
//! - 開く（/api/open）は待たせない: 塊の一覧（フォルダを 1 度見るだけ）で返し、名前（CAB の頭）は裏で並べて読む。
//!   画面は /api/status の done/total（名前を読めた塊）と thumbs/thumbs_total（縮小画像）で、何がどこまで進んだかを出す
//!
//! 画像の置き方（設備ごと）: CAB（img/0000.cab …）・フォルダ（img/0000/*.bmp）・直下（img/*.bmp）。後の 2 つは共有から直に読む。

use crate::cab::Cab;
use crate::config::Config;
use crate::guard::{guard, rest, Hold};
use crate::housekeep;
use crate::lot::{is_image, name_of};
use crate::pool::Pool;
use crate::pyfmt::natcmp;
use crate::thumb;
use crate::xml;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 画像フォルダの中の 1 つの塊。
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub stem: String,
    /// cab・dir・loose
    pub kind: &'static str,
    pub path: PathBuf,
}

const SKIP_DIRS: [&str; 3] = ["cond", "option", "wavedata"];

fn is_dir(e: &std::fs::DirEntry) -> bool {
    e.file_type().map(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir())).unwrap_or(false)
}

fn has_images(p: &Path) -> bool {
    std::fs::read_dir(p).map(|rd| rd.flatten().any(|e| e.path().is_file() && is_image(&e.file_name().to_string_lossy()))).unwrap_or(false)
}

/// {画像フォルダの名前: [塊]}（img が先、ほかは名前の順）。画像の無いフォルダは入れない。
pub fn image_groups(lot: &Path) -> Vec<(String, Vec<Unit>)> {
    let mut groups = vec![];
    let Ok(rd) = std::fs::read_dir(lot) else { return groups };
    for c in rd.flatten() {
        let name = c.file_name().to_string_lossy().into_owned();
        if !is_dir(&c) || SKIP_DIRS.contains(&name.to_lowercase().as_str()) {
            continue;
        }
        let Ok(ents) = std::fs::read_dir(c.path()) else { continue };
        // 種類は一覧と一緒に来る物を使う（ファイルごとに問い合わせない。CAB が数百ある共有で効く）
        let ents: Vec<(PathBuf, bool)> = ents.flatten().map(|e| (e.path(), is_dir(&e))).collect();
        let sorted = |mut v: Vec<PathBuf>| {
            v.sort_by(|a, b| natcmp(&name_of(a), &name_of(b)));
            v
        };
        let cabs = sorted(ents.iter().filter(|(p, d)| !d && name_of(p).to_lowercase().ends_with(".cab")).map(|(p, _)| p.clone()).collect());
        let subs = sorted(ents.iter().filter(|(p, d)| *d && has_images(p)).map(|(p, _)| p.clone()).collect());
        let mut units: Vec<Unit> = cabs
            .into_iter()
            .map(|p| Unit { stem: p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), kind: "cab", path: p })
            .collect();
        units.extend(subs.into_iter().map(|p| Unit { stem: name_of(&p), kind: "dir", path: p }));
        if ents.iter().any(|(p, d)| !d && is_image(&name_of(p))) {
            units.push(Unit { stem: "_".into(), kind: "loose", path: c.path() });
        }
        if !units.is_empty() {
            groups.push((name, units));
        }
    }
    groups.sort_by_key(|(n, _)| (n.to_lowercase() != "img", n.to_lowercase()));
    groups
}

/// ロット情報の「画像フォルダ」の書き方（CAB3・フォルダ1・直下）。
pub fn units_label(units: &[Unit]) -> String {
    let mut order: Vec<(&str, usize)> = vec![];
    for u in units {
        match order.iter_mut().find(|(k, _)| *k == u.kind) {
            Some(x) => x.1 += 1,
            None => order.push((u.kind, 1)),
        }
    }
    order
        .iter()
        .map(|(k, n)| match *k {
            "cab" => format!("CAB{n}"),
            "dir" => format!("フォルダ{n}"),
            _ => "直下".to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 重ならない短い名前（表示項目の id など）。
pub fn new_id(prefix: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) as u64;
    let x = t ^ (std::process::id() as u64).rotate_left(32) ^ N.fetch_add(1, Ordering::SeqCst).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    format!("{prefix}{:08x}", (x ^ (x >> 29)) as u32)
}

fn list_images(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| is_image(n))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| natcmp(a, b));
    v
}

// ------------------------------------------------------------------ 最近伸ばした CAB（原寸を出すため）
/// 伸ばした CAB の中身（名前 → バイト列）。
type Unpacked = Arc<HashMap<String, Arc<Vec<u8>>>>;

/// 最近伸ばした CAB を覚える（合わせて budget バイトまで。古い物から捨てる）。
struct Recent {
    items: VecDeque<(String, Unpacked, usize)>,
    budget: usize,
}

impl Recent {
    fn get(&mut self, key: &str) -> Option<Unpacked> {
        let i = self.items.iter().position(|x| x.0 == key)?;
        let it = self.items.remove(i)?;
        let v = it.1.clone();
        self.items.push_front(it);
        Some(v)
    }
    fn put(&mut self, key: String, v: Unpacked) {
        let size: usize = v.values().map(|b| b.len()).sum();
        self.items.retain(|x| x.0 != key);
        self.items.push_front((key, v, size));
        let mut total: usize = self.items.iter().map(|x| x.2).sum();
        while total > self.budget && self.items.len() > 1 {
            total -= self.items.pop_back().map(|x| x.2).unwrap_or(0);
        }
    }
}

// ------------------------------------------------------------------ ロットの仕事
#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Pending,
    Running,
    Done,
    Error,
}

#[derive(Debug)]
struct UnitState {
    unit: Unit,
    group: String,
    /// 画像の名前（名前の数の順）。CAB は頭から、フォルダは一覧から
    images: Vec<String>,
    /// 名前を読めたか（読めなければ error）
    named: State,
    /// 縮小画像づくり（裏の仕事）
    work: State,
    /// 済んだ縮小画像の数（作れなかった物も入れる。status が毎回数え直さない）
    ready: usize,
    error: Option<String>,
}

#[derive(Default)]
struct Thumbs {
    /// "g/stem/name" → 済んだ（Ok）・作れなかった（Err）
    done: HashMap<String, Result<(), String>>,
    /// 原寸の頭（幅・高さ・ビット数）
    heads: HashMap<String, (i64, i64, i64)>,
}

pub struct Job {
    pub lot: PathBuf,
    cache: PathBuf,
    units: Mutex<Vec<UnitState>>,
    thumbs: Mutex<Thumbs>,
    cv: Condvar,
    /// 名前を読めた塊が増えた知らせ（units と組で使う）
    named_cv: Condvar,
    started: Instant,
    /// 開いた順の番号（新しく開いたロットほど大きい。裏の仕事の優先度に使う）
    pub generation: AtomicU64,
    /// 全部の塊の名前を読み終えた（縮小画像づくりを並べてよい）
    names_read: std::sync::atomic::AtomicBool,
    /// BMP の行をファイルに並んだ順（上から）として描く（設定 bmp_rows_as_stored。thumb::rows_as_stored）
    rows_as_stored: bool,
    /// 最後に開いた時刻（秒）。片付けは、この 2 時間に開いたロットを消さない
    opened: AtomicU64,
}

/// 優先度: いま開いたロット（世代）を先に、その中は画面の並びの順。画面が欲しがった CAB は最優先へ。
/// order は塊の並び（塊ごとに 100_000 ずつ空け、塊の中の画像の並びを引く）。
fn priority(generation: u64, order: usize) -> i64 {
    (generation as i64) * 1_000_000_000_000 - order as i64
}
const URGENT: i64 = i64::MAX / 2;

fn key(g: &str, stem: &str, name: &str) -> String {
    format!("{g}/{stem}/{name}")
}

impl Job {
    /// 塊の一覧だけで作る（名前はまだ。Images::name_units が裏で読む）。
    fn new(lot: &Path, cache: PathBuf, rows_as_stored: bool) -> Job {
        let units = image_groups(lot)
            .into_iter()
            .flat_map(|(g, us)| {
                us.into_iter().map(move |unit| UnitState {
                    unit,
                    group: g.clone(),
                    images: vec![],
                    named: State::Pending,
                    work: State::Pending,
                    ready: 0,
                    error: None,
                })
            })
            .collect();
        Job {
            lot: lot.to_path_buf(),
            cache,
            units: Mutex::new(units),
            thumbs: Mutex::new(Thumbs::default()),
            cv: Condvar::new(),
            named_cv: Condvar::new(),
            started: Instant::now(),
            generation: AtomicU64::new(0),
            names_read: Default::default(),
            rows_as_stored,
            opened: AtomicU64::new(0),
        }
    }

    /// 使った印を付ける（片付けで消さない・古い物から消すための時刻と回数）。画像ごとに呼ばれるので、10 分に 1 度だけ書く
    fn mark_open(&self) {
        let now = housekeep::now_secs();
        let was = self.opened.load(Ordering::SeqCst);
        if now >= was + 600 && self.opened.compare_exchange(was, now, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            housekeep::touch(&self.cache, now);
        }
    }

    /// 縮小画像のファイル名の終わり。向きを変えると名前が変わり、前の向きで作った物を使い回さない
    fn thumb_ext(&self) -> &'static str {
        if self.rows_as_stored {
            ".r.jpg"
        } else {
            ".jpg"
        }
    }

    /// 画像のバイトを、表示する向きにする（BMP の行の並びの扱い。原寸・縮小画像・計測・仕分けで同じ向き）
    fn orient<'a>(&self, b: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        if self.rows_as_stored {
            thumb::rows_as_stored(b)
        } else {
            std::borrow::Cow::Borrowed(b)
        }
    }

    /// 1 つの塊の名前を読む（CAB は頭だけ・フォルダは一覧）。前に作った縮小画像（作業場所に残っている物）も 1 度の一覧で拾う。
    fn read_names(&self, g: &str, u: &Unit) -> (Result<Vec<String>, String>, Vec<String>) {
        let r = match u.kind {
            "cab" => Cab::list(&u.path).map_err(|e| e.to_string()).map(|c| {
                let mut n: Vec<String> = c.names().into_iter().filter(|n| is_image(n)).collect();
                n.sort_by(|a, b| natcmp(a, b));
                n
            }),
            _ => Ok(list_images(&u.path)),
        };
        let made: Vec<String> = std::fs::read_dir(self.cache.join(g).join(&u.stem))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(self.thumb_ext()).map(str::to_string))
            .collect();
        (r, made)
    }

    /// 読んだ名前を入れる。
    fn set_names(&self, i: usize, r: Result<Vec<String>, String>, made: Vec<String>) {
        let mut us = self.units.hold();
        let u = &mut us[i];
        match r {
            Ok(v) => {
                let made: std::collections::HashSet<String> = made.into_iter().collect();
                let have: Vec<&String> = v.iter().filter(|n| made.contains(n.as_str())).collect();
                let mut th = self.thumbs.hold();
                for n in &have {
                    th.done.insert(key(&u.group, &u.unit.stem, n), Ok(()));
                }
                drop(th);
                u.ready = have.len();
                if u.ready == v.len() {
                    u.work = State::Done;
                }
                u.images = v;
                u.named = State::Done;
            }
            Err(e) => {
                u.named = State::Error;
                u.error = Some(e);
            }
        }
        drop(us);
        self.named_cv.notify_all();
    }

    /// 全部の塊の名前が分かるまで待つ（limit まで）。対応付け（欠陥データ）は全部の名前がそろってから作る。
    pub fn wait_named(&self, limit: Duration) {
        let end = Instant::now() + limit;
        let mut us = self.units.hold();
        while us.iter().any(|u| u.named == State::Pending) {
            let now = Instant::now();
            if now >= end {
                return;
            }
            us = rest(self.named_cv.wait_timeout(us, end - now)).0;
        }
    }

    /// 縮小画像が 1 枚済んだ（作れなかった物も）。初めてなら塊の数を進める。
    fn mark(&self, g: &str, stem: &str, name: &str, r: Result<(), String>) {
        let first = self.thumbs.hold().done.insert(key(g, stem, name), r).is_none();
        if first {
            if let Some(u) = self.units.hold().iter_mut().find(|u| u.group == g && u.unit.stem == stem) {
                u.ready += 1;
            }
        }
    }

    fn thumb_path(&self, g: &str, stem: &str, name: &str) -> PathBuf {
        self.cache.join(g).join(stem).join(format!("{name}{}", self.thumb_ext()))
    }

    fn unit(&self, g: &str, stem: &str) -> Option<Unit> {
        self.units.hold().iter().find(|u| u.group == g && u.unit.stem == stem).map(|u| u.unit.clone())
    }

    /// 画像フォルダ g の [(塊, 名前)] と、全部の名前が分かったか。
    pub fn names(&self, g: &str) -> (Vec<(String, Vec<String>)>, bool) {
        let us = self.units.hold();
        let v = us.iter().filter(|u| u.group == g).map(|u| (u.unit.stem.clone(), u.images.clone())).collect();
        (v, us.iter().filter(|u| u.group == g).all(|u| u.named != State::Pending))
    }

    /// 画面へ（GET /api/status）。版 3.8 と同じ形に、縮小画像の進み（thumbs・thumbs_total）と名前が分かったか（named）を足した。
    /// brief なら画像の名前（images）を省いて数（n）だけにする（名前を受け取り済みの画面が、読み込み中に何度も問う。2 万枚で約 250KB → 数 KB）。
    pub fn status(&self, brief: bool) -> Value {
        let us = self.units.hold();
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        let mut cabs = vec![];
        let (mut thumbs_ready, mut total_images) = (0, 0);
        for u in us.iter() {
            *kinds.entry(u.unit.kind).or_default() += 1;
            thumbs_ready += u.ready;
            total_images += u.images.len();
            let state = match u.named {
                State::Error => "error",
                State::Done => "done",
                _ => "pending",
            };
            let mut c = json!({"group": u.group, "cab": u.unit.stem, "kind": u.unit.kind, "state": state, "error": u.error,
                               "thumbs": u.ready, "working": u.work == State::Running});
            if brief {
                c["n"] = json!(u.images.len());
            } else {
                c["images"] = json!(u.images);
            }
            cabs.push(c);
        }
        let total = us.len();
        let named = us.iter().all(|u| u.named != State::Pending);
        let done = us.iter().filter(|u| u.named != State::Pending).count();
        let finished = named && us.iter().all(|u| matches!(u.work, State::Done | State::Error) || u.named == State::Error);
        json!({"cabs": cabs, "total": total, "done": done, "named": named, "finished": finished, "kinds": kinds,
               "thumbs": thumbs_ready, "thumbs_total": total_images, "elapsed": (self.started.elapsed().as_secs_f64() * 10.0).round() / 10.0})
    }

    /// 縮小画像を 1 枚作って書き、済んだことを知らせる。
    fn store_thumb(&self, g: &str, stem: &str, name: &str, src: &[u8], size: usize) {
        let src = &*self.orient(src);
        let r = guard("縮小画像づくり", || thumb::thumb_bytes(src, size))
            .and_then(|r| r)
            .and_then(|j| thumb::write_atomic(&self.thumb_path(g, stem, name), &j).map_err(|e| e.to_string()));
        self.thumbs.hold().heads.insert(key(g, stem, name), thumb::bmp_size(src));
        self.mark(g, stem, name, r);
        self.cv.notify_all();
    }

    fn set_work(&self, g: &str, stem: &str, s: State, err: Option<String>) {
        let mut us = self.units.hold();
        if let Some(u) = us.iter_mut().find(|u| u.group == g && u.unit.stem == stem) {
            u.work = s;
            if err.is_some() {
                u.error = err;
            }
        }
    }

    /// 塊の画像の名前。
    fn names_of(&self, g: &str, stem: &str) -> Vec<String> {
        self.units.hold().iter().find(|x| x.group == g && x.unit.stem == stem).map(|x| x.images.clone()).unwrap_or_default()
    }

    /// まだの塊を「走っている」にする（できたら true）。
    fn claim(&self, g: &str, stem: &str) -> bool {
        let mut us = self.units.hold();
        match us.iter_mut().find(|u| u.group == g && u.unit.stem == stem) {
            Some(u) if u.work == State::Pending => {
                u.work = State::Running;
                true
            }
            _ => false,
        }
    }

    /// 縮小画像が済むまで待つ（limit まで）。
    fn wait_thumb(&self, k: &str, limit: Duration) -> Option<Result<(), String>> {
        let end = Instant::now() + limit;
        let mut th = self.thumbs.hold();
        loop {
            if let Some(r) = th.done.get(k) {
                return Some(r.clone());
            }
            let now = Instant::now();
            if now >= end {
                return None;
            }
            th = rest(self.cv.wait_timeout(th, end - now)).0;
        }
    }
}

/// CAB を伸ばす。exe の中で読めない形（Quantum など）は、Windows の expand（ほかは cabextract）で展開して読む。
pub fn unpack_cab(data: &[u8], path: &Path, each: &mut dyn FnMut(&str, &[u8])) -> Result<(), String> {
    let inner = Cab::parse(data).and_then(|c| {
        c.extract(data, &mut |e, b| {
            each(&e.name, b);
            Ok(())
        })
    });
    let Err(e) = inner else { return Ok(()) };
    let tmp = std::env::temp_dir().join(format!("dt-cab-{}", new_id("")));
    std::fs::create_dir_all(&tmp).map_err(|x| x.to_string())?;
    let out = if cfg!(windows) {
        let mut c = std::process::Command::new("expand");
        c.arg(path).arg("-F:*").arg(&tmp);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        c.output()
    } else {
        std::process::Command::new("cabextract").arg("-q").arg("-d").arg(&tmp).arg(path).output()
    };
    let r = match out {
        Ok(o) if o.status.success() => {
            for f in std::fs::read_dir(&tmp).into_iter().flatten().flatten() {
                if let Ok(b) = std::fs::read(f.path()) {
                    each(&f.file_name().to_string_lossy(), &b);
                }
            }
            Ok(())
        }
        _ => Err(format!("CAB を展開できません: {e}")),
    };
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// 全部のロットの画像の仕事。
pub struct Images {
    cfg: Arc<Config>,
    pool: Arc<Pool>,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    generation: AtomicU64,
    recent: Mutex<Recent>,
    /// 同じ CAB を 2 か所で同時に伸ばさない
    unpacking: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// 片付け（housekeep）: 最後の結果と、片付けを同時に 2 つ走らせない鍵
    swept: Mutex<Option<housekeep::Report>>,
    sweeping: Mutex<()>,
}

/// 片付けの間（秒）: 開いたときはこれより前に片付けていれば見送る
const SWEEP_GAP: u64 = 600;
/// 片付けで消さない、最近開いたロット（秒）
const IN_USE: u64 = 2 * 3600;
/// 決まった間の片付け（起動の後と、その後の間）
const SWEEP_FIRST: Duration = Duration::from_secs(60);
const SWEEP_EVERY: Duration = Duration::from_secs(3600);
/// 利用者が設定の画面で選んだ片付けの決まり（作業場所の housekeep.json。設定 config.json より先に効く）
pub const HOUSEKEEP_FILE: &str = "housekeep.json";
pub const HOUSEKEEP_WHAT: &str = "片付けの決まり";

impl Images {
    pub fn new(cfg: Arc<Config>) -> Arc<Images> {
        let pool = Arc::new(Pool::new(cfg.workers(), "images"));
        // 覚えておく伸ばした CAB の量（既定 160MB ≒ 100 枚の CAB 12 個）。裏の縮小で伸ばした CAB も入れ、古い物から捨てる
        let budget = (cfg.v["memory_mb"].as_u64().unwrap_or(160) as usize) << 20;
        Arc::new(Images {
            cfg,
            pool,
            jobs: Mutex::default(),
            generation: AtomicU64::new(0),
            recent: Mutex::new(Recent { items: VecDeque::new(), budget }),
            unpacking: Mutex::default(),
            swept: Mutex::default(),
            sweeping: Mutex::default(),
        })
    }

    /// 決まった間に片付ける糸を回す（窓が呼ぶ。試験・測る道具は呼ばない）
    pub fn start_housekeeping(self: &Arc<Self>) {
        let me = Arc::downgrade(self);
        std::thread::spawn(move || {
            std::thread::sleep(SWEEP_FIRST);
            while let Some(i) = me.upgrade() {
                let _ = guard("作業場所の片付け", || i.housekeep(true));
                drop(i);
                std::thread::sleep(SWEEP_EVERY);
            }
        });
    }

    /// 片付けの決まり（設定 config.json に、利用者が選んだ housekeep.json を重ねる）
    pub fn policy(&self) -> housekeep::Policy {
        let mut v = self.cfg.v.clone();
        let mine = crate::keep::load(&self.cfg.home.join(HOUSEKEEP_FILE), HOUSEKEEP_WHAT, crate::keep::By::App, crate::keep::object);
        if let Some(Value::Object(m)) = mine.value {
            for (k, x) in m {
                v[k] = x;
            }
        }
        housekeep::Policy::from_cfg(&v)
    }

    /// 片付ける（force でなければ、前の片付けから SWEEP_GAP 秒より前は見送る）。この 2 時間に開いたロットは消さない
    pub fn housekeep(&self, force: bool) -> Option<housekeep::Report> {
        let _g = self.sweeping.try_lock().ok()?;
        let now = housekeep::now_secs();
        if !force && self.swept.hold().as_ref().is_some_and(|r| now < r.at + SWEEP_GAP) {
            return None;
        }
        let busy: Vec<PathBuf> =
            self.jobs.hold().values().filter(|j| now < j.opened.load(Ordering::SeqCst) + IN_USE).map(|j| j.cache.clone()).collect();
        let r = housekeep::sweep(&self.cfg.cache_dir(), &self.policy(), now, &|p| busy.iter().any(|b| b == p));
        housekeep::sweep_temp(&std::env::temp_dir(), "dt-cab-", now);
        *self.swept.hold() = Some(r.clone());
        Some(r)
    }

    /// 片付けの様子（設定の画面）: いまの量・ロットの数・決まり・最後の片付け
    pub fn housekeep_status(&self) -> Value {
        let items = housekeep::scan(&self.cfg.cache_dir());
        let p = self.policy();
        json!({
            "dir": self.cfg.cache_dir().display().to_string(),
            "bytes": items.iter().map(|x| x.bytes).sum::<u64>(),
            "lots": items.len(),
            "reused": items.iter().filter(|x| x.opens >= 2).count(),
            "maxMb": p.max_bytes >> 20,
            "maxDays": p.max_days,
            "maxLots": p.max_lots,
            "last": self.swept.hold().as_ref().map(housekeep::Report::json),
        })
    }

    fn cache_of(&self, lot: &Path) -> PathBuf {
        let parts: Vec<String> = lot.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let eq = if parts.len() >= 5 { parts[parts.len() - 5].clone() } else { "x".into() };
        let eq: String = eq.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
        self.cfg.cache_dir().join(format!("{eq}_{}", name_of(lot)))
    }

    /// ロットの仕事（無ければ作る。start なら裏の仕事を並べる）。
    pub fn job(self: &Arc<Self>, lot: &Path, start: bool) -> Result<Arc<Job>, String> {
        let k = lot.display().to_string();
        if let Some(j) = self.jobs.hold().get(&k) {
            if start && j.generation.load(Ordering::SeqCst) == 0 {
                self.start(j);
            }
            if start {
                j.mark_open();
            }
            return Ok(j.clone());
        }
        if !lot.is_dir() {
            return Err("lot not found".into());
        }
        let fresh = Arc::new(Job::new(lot, self.cache_of(lot), self.cfg.v["bmp_rows_as_stored"].as_bool().unwrap_or(true)));
        let j = self.jobs.hold().entry(k).or_insert(fresh.clone()).clone();
        if Arc::ptr_eq(&j, &fresh) {
            let (me, j2) = (self.clone(), j.clone());
            std::thread::spawn(move || me.name_units(&j2));
        }
        if start {
            self.start(&j);
            j.mark_open();
        }
        Ok(j)
    }

    /// 開く（POST /api/open）: いちばん新しい世代として、裏の仕事を並べ直す。
    pub fn open(self: &Arc<Self>, lot: &Path) -> Result<(), String> {
        let j = self.job(lot, false)?;
        self.start(&j);
        j.mark_open();
        let me = self.clone();
        std::thread::spawn(move || me.housekeep(false));
        Ok(())
    }

    /// 名前を裏で読む（共有の遅れを重ねないよう、16 本で並べて）。縮小画像づくりは、全部の名前を読み終えてから並べる
    /// （CAB を丸ごと読む縮小画像づくりと並べると、名前が待たされ、一覧の長さがなかなか決まらない）。
    /// 画面が欲しがった縮小画像（最優先）は待たない。
    fn name_units(self: &Arc<Self>, j: &Arc<Job>) {
        let todo: Vec<(String, Unit)> = j.units.hold().iter().map(|u| (u.group.clone(), u.unit.clone())).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..todo.len().min(16) {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some((g, u)) = todo.get(i) else { break };
                    let (r, made) = guard("画像の名前の読み取り", || j.read_names(g, u)).unwrap_or_else(|e| (Err(e), vec![]));
                    j.set_names(i, r, made);
                });
            }
        });
        j.names_read.store(true, Ordering::SeqCst);
        let generation = j.generation.load(Ordering::SeqCst);
        if generation > 0 {
            self.submit_job(j, generation);
        }
    }

    fn start(self: &Arc<Self>, j: &Arc<Job>) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        j.generation.store(generation, Ordering::SeqCst);
        // まだ名前を読んでいるなら、読み終えた所（name_units）で並べる
        if j.names_read.load(Ordering::SeqCst) {
            self.submit_job(j, generation);
        }
    }

    /// まだ縮小画像の無い塊を、画面の並びの順に全部並べる。
    fn submit_job(self: &Arc<Self>, j: &Arc<Job>, generation: u64) {
        let todo: Vec<(usize, String, Unit)> = j
            .units
            .hold()
            .iter()
            .enumerate()
            .filter(|(_, u)| u.named == State::Done && u.work == State::Pending)
            .map(|(i, u)| (i, u.group.clone(), u.unit.clone()))
            .collect();
        for (i, g, u) in todo {
            self.submit_unit(j, &g, &u, priority(generation, i * 100_000));
        }
    }

    /// 1 つの塊の縮小画像を作る仕事を並べる（もう走っている・済んだ塊は何もしない）。
    fn submit_unit(self: &Arc<Self>, j: &Arc<Job>, g: &str, u: &Unit, pri: i64) {
        let (me, j, g, u) = (self.clone(), j.clone(), g.to_string(), u.clone());
        self.pool.submit(pri, move || {
            // 先に済んだ・走っている（割り込みの写し）なら何もしない
            if !j.claim(&g, &u.stem) {
                return;
            }
            // 古いロット（2 つ以上前に開いた）の残りはしない（もう一度開いたら並べ直す）
            if me.generation.load(Ordering::SeqCst).saturating_sub(j.generation.load(Ordering::SeqCst)) >= 2 && pri != URGENT {
                j.set_work(&g, &u.stem, State::Pending, None);
                return;
            }
            // 途中で止まったら、その塊だけを「読めない」にする（画面を待たせ続けない）
            if let Err(e) = guard("画像の展開", || me.run_unit(&j, &g, &u, pri)) {
                j.set_work(&g, &u.stem, State::Error, Some(e.clone()));
                me.fail_unit(&j, &g, &u.stem, &j.names_of(&g, &u.stem), &e);
            }
        });
    }

    fn run_unit(self: &Arc<Self>, j: &Arc<Job>, g: &str, u: &Unit, pri: i64) {
        let size = self.cfg.v["thumb_size"].as_u64().unwrap_or(256) as usize;
        let names = j.names_of(g, &u.stem);
        let order: HashMap<String, usize> = names.iter().enumerate().map(|(i, n)| (n.clone(), i)).collect();
        let pending = |n: &str| !j.thumbs.hold().done.contains_key(&key(g, &u.stem, n));
        // 配った縮小の数＋1（伸ばしている間の分）。伸ばし終える前に配った分が全部済んでも、塊を「済んだ」にしない
        let left = Arc::new(AtomicU64::new(1));
        let finish = {
            let (j, g, stem) = (j.clone(), g.to_string(), u.stem.clone());
            move || {
                j.set_work(&g, &stem, State::Done, None);
                j.cv.notify_all();
            }
        };
        let finish = Arc::new(finish);
        let spawn_thumb = |name: String, bytes: Arc<Vec<u8>>| {
            left.fetch_add(1, Ordering::SeqCst);
            let (j2, g2, stem, left2, fin) = (j.clone(), g.to_string(), u.stem.clone(), left.clone(), finish.clone());
            let p = if pri == URGENT {
                URGENT - 1 - *order.get(&name).unwrap_or(&0) as i64
            } else {
                pri - 1 - *order.get(&name).unwrap_or(&0) as i64
            };
            self.pool.submit(p, move || {
                j2.store_thumb(&g2, &stem, &name, &bytes, size);
                if left2.fetch_sub(1, Ordering::SeqCst) == 1 {
                    fin();
                }
            });
        };
        match u.kind {
            "cab" => {
                // 伸ばすのは 1 か所（原寸を開いたときと同じ道。覚えた CAB があれば共有から読み直さない）
                let have = match self.unpacked(j, g, u) {
                    Ok(v) => v,
                    Err(e) => {
                        j.set_work(g, &u.stem, State::Error, Some(e.clone()));
                        return self.fail_unit(j, g, &u.stem, &names, &e);
                    }
                };
                for n in names.iter().filter(|n| pending(n)) {
                    if let Some(b) = have.get(n) {
                        spawn_thumb(n.clone(), b.clone());
                    }
                }
            }
            _ => {
                for n in names.iter().filter(|n| pending(n)) {
                    match std::fs::read(u.path.join(n)) {
                        Ok(b) => spawn_thumb(n.clone(), Arc::new(b)),
                        Err(e) => j.mark(g, &u.stem, n, Err(format!("画像を読めません: {e}"))),
                    }
                }
            }
        }
        if left.fetch_sub(1, Ordering::SeqCst) == 1 {
            finish();
        }
    }

    fn fail_unit(&self, j: &Job, g: &str, stem: &str, names: &[String], why: &str) {
        for n in names {
            j.mark(g, stem, n, Err(why.to_string()));
        }
        j.cv.notify_all();
    }

    /// CAB を伸ばして画像を返す（最近伸ばした CAB はそのまま）。画像ごとの XML（画像情報に出す・小さい）は作業場所に書く。
    fn unpacked(&self, j: &Job, g: &str, u: &Unit) -> Result<Unpacked, String> {
        let k = format!("{}|{g}|{}", j.lot.display(), u.stem);
        if let Some(v) = self.recent.hold().get(&k) {
            return Ok(v);
        }
        let lock = self.unpacking.hold().entry(k.clone()).or_default().clone();
        let _g = lock.hold();
        if let Some(v) = self.recent.hold().get(&k) {
            return Ok(v);
        }
        let data = std::fs::read(&u.path).map_err(|e| format!("CAB を読めません: {e}"))?;
        let mut m = HashMap::new();
        let dir = j.cache.join(g).join(&u.stem);
        unpack_cab(&data, &u.path, &mut |n, b| {
            if is_image(n) {
                m.insert(n.to_string(), Arc::new(b.to_vec()));
            } else if n.to_lowercase().ends_with(".xml") {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(dir.join(n), b);
            }
        })?;
        let v: Unpacked = Arc::new(m);
        self.recent.hold().put(k, v.clone());
        Ok(v)
    }

    /// 原寸のバイト列（GET /img）。
    pub fn original(&self, j: &Job, g: &str, stem: &str, name: &str) -> Result<(String, Vec<u8>), String> {
        let u = j.unit(g, stem).ok_or("ありません")?;
        let bytes = match u.kind {
            "cab" => self.unpacked(j, g, &u)?.get(name).map(|b| b.to_vec()).ok_or("ありません")?,
            _ => std::fs::read(u.path.join(name)).map_err(|_| "ありません".to_string())?,
        };
        Ok((image_mime(name).into(), j.orient(&bytes).into_owned()))
    }

    /// 縮小画像（GET /thumb）。まだなら、その塊を最優先にして待つ。
    pub fn thumb(self: &Arc<Self>, j: &Arc<Job>, g: &str, stem: &str, name: &str) -> Result<(String, Vec<u8>), String> {
        let p = j.thumb_path(g, stem, name);
        if let Ok(b) = std::fs::read(&p) {
            return Ok(("image/jpeg".into(), b));
        }
        let u = j.unit(g, stem).ok_or("ありません")?;
        let k = key(g, stem, name);
        j.wait_named(Duration::from_secs(60));
        if j.wait_thumb(&k, Duration::ZERO).is_none() {
            match u.kind {
                // フォルダ・直下はその 1 枚をすぐ作る
                "dir" | "loose" => {
                    let b = std::fs::read(u.path.join(name)).map_err(|_| "ありません".to_string())?;
                    let size = self.cfg.v["thumb_size"].as_u64().unwrap_or(256) as usize;
                    j.store_thumb(g, stem, name, &b, size);
                }
                _ => self.submit_unit(j, g, &u, URGENT),
            }
        }
        match j.wait_thumb(&k, Duration::from_secs(120)) {
            Some(Ok(())) => std::fs::read(&p).map(|b| ("image/jpeg".to_string(), b)).map_err(|e| e.to_string()),
            Some(Err(e)) => Err(e),
            None => Err("縮小画像が間に合いません".into()),
        }
    }

    /// 原寸の幅・高さ・ビット数（画像情報）。縮小画像を作ったときに控えた物、無ければ原寸の頭を読む。
    pub fn image_head(&self, j: &Job, g: &str, stem: &str, name: &str) -> (i64, i64, i64) {
        if let Some(h) = j.thumbs.hold().heads.get(&key(g, stem, name)) {
            return *h;
        }
        self.original(j, g, stem, name).map(|(_, b)| thumb::bmp_size(&b)).unwrap_or((0, 0, 0))
    }

    /// 画像ごとの XML（CAB の中の物は書いておいた物・フォルダは隣の物・設定の image_xml_patterns）。
    pub fn image_xml(&self, j: &Job, g: &str, stem: &str, name: &str) -> Vec<(String, xml::Pairs)> {
        let istem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut out = vec![];
        let Some(u) = j.unit(g, stem) else { return out };
        let (dir, label) = match u.kind {
            "cab" => (j.cache.join(g).join(stem), format!("{stem}.cab")),
            _ => (u.path.clone(), stem.to_string()),
        };
        let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = name_of(p);
                let st = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                n.to_lowercase().ends_with(".xml") && (st == istem || st.starts_with(&format!("{istem}_")))
            })
            .collect();
        found.sort();
        out.extend(found.into_iter().map(|p| (format!("{label}/{}", name_of(&p)), xml::pairs(&p))));
        for pat in self.cfg.strs("image_xml_patterns") {
            let rel = pat.replace("{group}", g).replace("{cab}", stem).replace("{idx}", &istem).replace("{name}", name);
            let p = j.lot.join(rel);
            if p.exists() {
                out.push((pat.clone(), xml::pairs(&p)));
            }
        }
        out
    }
}

impl Job {
    /// 画面の問い合わせのための入口（Images と組で使う）。
    pub fn with<'a>(self: &'a Arc<Self>, images: &'a Arc<Images>) -> JobRef<'a> {
        JobRef { job: self, images }
    }
}

/// 仕事と画像の係の組（app.rs が使う）。
pub struct JobRef<'a> {
    job: &'a Arc<Job>,
    images: &'a Arc<Images>,
}

impl JobRef<'_> {
    pub fn thumb(&self, g: &str, stem: &str, name: &str) -> Result<(String, Vec<u8>), String> {
        self.images.thumb(self.job, g, stem, name)
    }
    pub fn original(&self, g: &str, stem: &str, name: &str) -> Result<(String, Vec<u8>), String> {
        self.images.original(self.job, g, stem, name)
    }
    /// 画像を何枚もほどいて f に渡す（keys: "塊/名前"。答えも同じ並び。読めない画像は None）。
    /// 塊ごとに 1 つの作業者へ割り振る（同じ CAB を何度も展開しない）
    pub fn each<T: Send>(&self, g: &str, keys: &[&str], f: impl Fn(&crate::thumb::Raster) -> T + Sync) -> Vec<Option<T>> {
        let mut units: BTreeMap<&str, Vec<(usize, &str)>> = BTreeMap::new();
        for (i, k) in keys.iter().enumerate() {
            if let Some((stem, name)) = k.split_once('/') {
                units.entry(stem).or_default().push((i, name));
            }
        }
        let units: Vec<_> = units.into_iter().collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8).min(units.len());
        let mut out: Vec<Option<T>> = (0..keys.len()).map(|_| None).collect();
        std::thread::scope(|sc| {
            let work = || {
                let mut got = vec![];
                while let Some((stem, names)) = units.get(next.fetch_add(1, Ordering::SeqCst)) {
                    for (i, name) in names {
                        let r = self.original(g, stem, name).ok().and_then(|(_, b)| crate::thumb::decode(&b).ok());
                        got.push((*i, r.map(|r| f(&r))));
                    }
                }
                got
            };
            let hs: Vec<_> = (0..workers).map(|_| sc.spawn(work)).collect();
            for (i, t) in hs.into_iter().flat_map(|h| h.join().unwrap_or_default()) {
                out[i] = t;
            }
        });
        out
    }
    pub fn image_head(&self, g: &str, stem: &str, name: &str) -> (i64, i64, i64) {
        self.images.image_head(self.job, g, stem, name)
    }
    pub fn image_xml(&self, g: &str, stem: &str, name: &str) -> Vec<(String, xml::Pairs)> {
        self.images.image_xml(self.job, g, stem, name)
    }
}

pub fn image_mime(name: &str) -> &'static str {
    match Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("tif" | "tiff") => "image/tiff",
        _ => "image/bmp",
    }
}
