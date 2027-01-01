//! 画面の問い合わせに答える（版 3.8 の Flask の答えと同じ形）。
//! 画面（ui/。GPUI）は HTTP ではなく関数で直接呼ぶ（ui/src/api.rs の Backend。窓は ui/src/exe/native.rs、撮影の道具は ui/examples/shoot.rs）。

use crate::analysis::{self, PitchCond};
use crate::cache::Lru;
use crate::config::Config;
use crate::dat::{Dat, V};
use crate::guard::Hold;
use crate::images::{self, Images};
use crate::lot::{self, fmt_num, fmt_val, name_of, py_str, rec_get, rec_value, resolve_lot_pin, side_info, LotCache, LotRes};
use crate::pins::Pins;
use crate::pyfmt::{natcmp, round_to};
use crate::xml;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 答え。
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(v: &Value) -> Reply {
        Reply {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: serde_json::to_vec(v).unwrap_or_default(),
        }
    }
    pub fn error(status: u16, msg: &str) -> Reply {
        Reply { status, ..Reply::json(&json!({"error": msg})) }
    }
    pub fn bytes(ctype: &str, body: Vec<u8>, cache: &str) -> Reply {
        Reply { status: 200, headers: vec![("Content-Type".into(), ctype.into()), ("Cache-Control".into(), cache.into())], body }
    }
}

type R = Result<Reply, Reply>;

/// 覚えの上限（バイト）。木の札の値は小さく、画像と欠陥の対応は 2 万枚で数 MB
const LOTSUM_BYTES: usize = 16 << 20;
const IMGMAP_BYTES: usize = 128 << 20;

/// MAP とロットの比較に出す欠陥の数の上限（これより多いと、描くのが遅くなる）。
const MAP_POINTS: usize = 50_000;

/// アプリの状態（設定・表示項目・ロットの覚え・画像の仕事）。
pub struct App {
    pub cfg: Arc<Config>,
    /// 配る物の program フォルダ（画面の static・定義の defs）
    pub program: Option<PathBuf>,
    pub pins: Pins,
    pub lots: LotCache,
    /// ロット表の値の覚え（作業場所の lotvalues.json。1 度読んだロットは読み直さない）
    pub lotstore: Arc<crate::lotstore::LotStore>,
    pub images: Arc<Images>,
    /// 木の札の値（ロットごと）・画像と欠陥の対応（ロット・画像の組ごと）。どちらも大きさに上限のある覚え（cache::Lru）
    lotsum: Lru<String, Value>,
    imgmap: Lru<(String, String), Arc<ImgMap>>,
    lot_re: Regex,
    /// 共有のフィルタの置き場（たどるのは遅い〈BOX〉ので 1 分覚える）
    shared_dir: std::sync::Mutex<Option<(std::time::Instant, Option<PathBuf>)>>,
    /// 新しいロットの見張りが読んだときの、ファイルの印（lotstore::lot_sig）
    fresh_sigs: Mutex<HashMap<String, String>>,
    /// この PC の使い始め（使用状況の心拍）
    session: crate::presence::Session,
    /// 画像の特徴（仕分け・物差しの推定。ロット・画像の組ごとに最近の 3 つ）
    feats: Mutex<Vec<(LotKey, Arc<LotFeats>)>>,
    /// 確認の印と所見（この PC だけ。src/marks.rs）
    pub marks: crate::marks::Marks,
    /// 転写・ピッチ計算のマスタ（10 秒覚える。src/calc.rs）
    calc: crate::calc::MasterCache,
    /// ロット検索（LotDsp。src/lotdsp）
    pub lotdsp: Arc<crate::lotdsp::LotDsp>,
    /// 品質・実績のデータ（データ元・写しと SQL・横断履歴。src/quality）
    pub quality: crate::quality::Quality,
    /// ロット表の、いまの範囲（前の範囲の読みをやめる）
    pub turn: crate::lotlist::Turn,
}

/// ロット・画像の組（覚えの鍵）
type LotKey = (String, String);

/// ロットの画像の特徴（classify.rs）。keys の順に vals・blobs
pub struct LotFeats {
    pub defs: Vec<crate::classify::FeatDef>,
    pub keys: Vec<String>,
    pub vals: Vec<Vec<Option<f64>>>,
    pub blobs: Vec<Option<crate::classify::Blob>>,
    /// 物差しの推定（欠陥データの幅・長さと画像の上の欠陥の大きさから）
    pub scale: Option<Value>,
    /// 分類の欄の値 → 名前（分類名・面の名前・カメラ・明暗）
    pub cat_names: HashMap<(String, i64), String>,
}

/// 画像 → 欠陥の対応（"cab/name" → DETECT_INFO の番号）。
#[derive(Debug, Default)]
pub struct ImgMap {
    pub map: HashMap<String, usize>,
    /// 対応を付けた順＝画像一覧の CAB 順（同じ欠陥に画像が 2 枚以上あるとき、後の画像を欠陥の画像とする。版 3.8 と同じ）
    pub order: Vec<(String, usize)>,
    pub n: usize,
    pub fin: bool,
    pub info: Value,
}

impl ImgMap {
    /// メモリのだいたいの大きさ（覚えの重さ）。
    pub fn bytes(&self) -> usize {
        1024 + self.order.iter().map(|(k, _)| 2 * (k.capacity() + 64)).sum::<usize>()
    }

    pub fn rev(&self) -> HashMap<usize, String> {
        self.order.iter().map(|(k, v)| (*v, k.clone())).collect()
    }
}

/// 問い合わせの文字（a=1&b=%E3%81%82）を読む。
pub fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (unquote(k), unquote(v))
        })
        .collect()
}

/// 問い合わせの字に入れられる形にする（unquote の逆）。
pub fn quote(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

pub fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let h = |c: u8| (c as char).to_digit(16);
                match (h(b[i + 1]), h(b[i + 2])) {
                    (Some(x), Some(y)) => {
                        out.push((x * 16 + y) as u8);
                        i += 3;
                        continue;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

struct Args(Vec<(String, String)>);

impl Args {
    fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    fn req(&self, k: &str) -> Result<&str, Reply> {
        self.get(k).ok_or_else(|| Reply::error(400, &format!("{k} がありません")))
    }
}

/// JSON の字の並び（無ければ空）。
fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// 1 つの名前か（区切り・.. を含まない）。
fn safe_part(x: &str) -> Result<&str, Reply> {
    if x.is_empty() || x == "." || x == ".." || x.contains(['/', '\\']) {
        return Err(Reply::error(400, "名前が正しくありません"));
    }
    Ok(x)
}

/// Python の float(s)（前後の空白を許す）。
fn pyfloat(s: &str) -> Option<f64> {
    let t = s.trim().to_ascii_lowercase();
    match t.as_str() {
        "inf" | "+inf" | "infinity" => Some(f64::INFINITY),
        "-inf" | "-infinity" => Some(f64::NEG_INFINITY),
        "nan" | "+nan" | "-nan" => Some(f64::NAN),
        _ => t.replace('_', "").parse().ok(),
    }
}

/// この PC に置く、利用者の決めた物の呼び名（知らせの帯にも出す）。
const CLASSES: &str = "仕分けのグループ";
const SCALES: &str = "物差し";

/// この PC の、利用者の決めた物（仕分けのグループ・物差し など）を読む。壊れていれば控えで続ける（keep.rs）。
fn my_file(p: &Path, what: &'static str) -> crate::keep::Loaded {
    let shape: crate::keep::Shape = match what {
        CLASSES => |v| crate::keep::objects(&v["groups"]),
        SCALES => |v| crate::keep::object(v).and_then(|()| crate::keep::objects(&v.as_object().unwrap().values().cloned().collect())),
        _ => crate::keep::object,
    };
    crate::keep::load(p, what, crate::keep::By::App, shape)
}

/// 書く前に読む（中身が無ければ None）。よけられない物は上書きせず断る。
fn writable(p: &Path, what: &'static str) -> Result<Option<Value>, Reply> {
    let got = my_file(p, what);
    match got.writable {
        true => Ok(got.value),
        false => Err(Reply::error(500, &format!("{} を開けないので、上書きしないように書くのをやめました", p.display()))),
    }
}

fn os_err(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// 共有の置き場（src/roles.rs の shared_dir。権限の名簿と同じ所）。
fn shared_dir_of(cfg: &Config) -> Option<PathBuf> {
    crate::roles::shared_dir(cfg)
}

impl App {
    pub fn new(cfg: Config, program: Option<PathBuf>) -> Arc<App> {
        let cfg = Arc::new(cfg);
        // 変換表は、まずこの PC の写しで（共有を待たずに、初めの 1 枚から効かせる。新しい中身は画面が聞きに来たとき）
        let copy = crate::conversions::Store { home: &cfg.home, shared: None }.copy();
        if !copy.is_empty() {
            crate::conversions::publish(copy);
        }
        let lot_re = Regex::new(&cfg.str("lot_regex")).unwrap_or_else(|_| Regex::new(r"^\d{4}_\d{2}_\d{2}_\d{2}_\d{2}_\d{2}$").unwrap());
        // 新しい PC（pins.json が無い）だけ、表示の初期値を共有の置き場まで見に行く
        let pins = Pins::load(&cfg.home, || crate::pins::Initial { home: &cfg.home, shared: shared_dir_of(&cfg).as_deref() }.pins());
        let images = Images::new(cfg.clone());
        // 値の作り方の印: アプリの版と設定（時差・多量の名前・時刻の差の許容などで値が変わる）。設備の一覧は値に関わらないので外す
        let mut how = cfg.v.clone();
        if let Some(o) = how.as_object_mut() {
            o.remove("equipments");
        }
        let lotdsp = crate::lotdsp::LotDsp::new(&cfg.home, crate::masters::lotscope_homes());
        let quality = crate::quality::Quality::new(&cfg.home);
        let lotstore = crate::lotstore::LotStore::open(&cfg.home, &format!("{}|{how}", env!("CARGO_PKG_VERSION")));
        let marks = crate::marks::Marks::new(&cfg.home);
        Arc::new(App {
            cfg,
            marks,
            program,
            pins,
            lots: LotCache::default(),
            lotstore,
            images,
            lotsum: Lru::new(LOTSUM_BYTES),
            turn: Default::default(),
            imgmap: Lru::new(IMGMAP_BYTES),
            lot_re,
            shared_dir: Default::default(),
            fresh_sigs: Default::default(),
            session: Default::default(),
            feats: Default::default(),
            calc: Default::default(),
            lotdsp,
            quality,
        })
    }

    /// だれか・開発者か（共有の権限の名簿と設定の release_users。src/roles.rs）。
    pub fn who(&self) -> crate::config::Who {
        crate::roles::who(&self.cfg)
    }

    /// 権限（開発者の名簿）。GET: いまの名簿と、だれか。POST {developers: [ログイン名]}: 決める（開発者だけ）。
    fn roles_api(&self, method: &str, b: &Value) -> R {
        let shared = self.shared_dir();
        let r = crate::roles::Roles { home: &self.cfg.home, shared: shared.as_deref() };
        let mut v = match method {
            "POST" => {
                let names: Vec<String> = strs(&b["developers"]);
                r.set(&names, &self.who()).map_err(|e| Reply::error(403, &e))?
            }
            _ => r.get(),
        };
        let who = self.who();
        v["me"] = json!({"login": who.login, "developer": who.developer});
        v["configUsers"] = json!(self.cfg.strs("release_users"));
        v["everyone"] = json!(who.users.is_empty() && who.developer);
        Ok(Reply::json(&v))
    }

    /// 共有の置き場（既定・共有のフィルタ・表示の初期値）。探すのは 60 秒に 1 度（shared_dir_of）。
    fn shared_dir(&self) -> Option<PathBuf> {
        let mut m = self.shared_dir.hold();
        if let Some((at, d)) = m.as_ref() {
            if at.elapsed() < Duration::from_secs(60) {
                return d.clone();
            }
        }
        let d = shared_dir_of(&self.cfg);
        *m = Some((std::time::Instant::now(), d.clone()));
        d
    }

    pub(crate) fn filter_store(&self) -> crate::filters::Store {
        crate::filters::Store { home: self.cfg.home.clone(), shared: self.shared_dir() }
    }

    /// ロットの画像の特徴を計算する（覚えがあれば使う）。CAB ごとに 1 つの作業者へ割り振る（同じ CAB を何度も展開しない）
    pub fn lot_feats(&self, lot: &str, g: &str) -> Result<Arc<LotFeats>, Reply> {
        use crate::classify::{data_feature_kind, estimate_scale, image_features, FeatDef, IMG_FEATS};
        let job = self.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
        job.wait_named(Duration::from_secs(60));
        let (units, _) = job.names(g);
        let keys: Vec<String> = units.iter().flat_map(|(stem, ns)| ns.iter().map(move |n| format!("{stem}/{n}"))).collect();
        let ck = (lot.to_string(), g.to_string());
        if let Some((_, f)) = self.feats.hold().iter().find(|(k, f)| *k == ck && f.keys.len() == keys.len()) {
            return Ok(f.clone());
        }
        let jr = job.with(&self.images);
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
        let mut img: Vec<Option<crate::classify::ImageFeat>> = (0..keys.len()).map(|_| None).collect();
        let starts: Vec<usize> = units
            .iter()
            .scan(0, |s, (_, ns)| {
                let at = *s;
                *s += ns.len();
                Some(at)
            })
            .collect();
        std::thread::scope(|sc| {
            let hs: Vec<_> = (0..workers)
                .map(|w| {
                    let (units, starts, jr) = (&units, &starts, &jr);
                    sc.spawn(move || {
                        let mut out = vec![];
                        for (u, (stem, ns)) in units.iter().enumerate().filter(|(u, _)| u % workers == w) {
                            for (k, n) in ns.iter().enumerate() {
                                let f = jr
                                    .original(g, stem, n)
                                    .ok()
                                    .and_then(|(_, b)| crate::thumb::decode(&b).ok())
                                    .map(|r| image_features(&r));
                                out.push((starts[u] + k, f));
                            }
                        }
                        out
                    })
                })
                .collect();
            for h in hs {
                for (i, f) in h.join().unwrap_or_default() {
                    img[i] = f;
                }
            }
        });
        // 欠陥データの欄（数の欄。番号・どの件も同じ欄は除く）
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        let m = self.image_map(lot, safe_part(g)?)?;
        let mut defs: Vec<FeatDef> =
            IMG_FEATS.iter().map(|(k, l)| FeatDef { key: k.to_string(), label: l.to_string(), cat: *k == "img:polarity" }).collect();
        let mut dcols = vec![];
        for (ci, f) in det.value_fields().enumerate() {
            let all: Vec<Option<f64>> = det.records.iter().map(|r| r.vals.get(ci).and_then(V::num)).collect();
            if let Some(cat) = data_feature_kind(&all) {
                let label = if f.label.is_empty() { f.name.clone() } else { f.label.clone() };
                defs.push(FeatDef { key: format!("dat:{}", f.name), label, cat });
                dcols.push((ci, f.name.clone()));
            }
        }
        let mut cat_names: HashMap<(String, i64), String> = HashMap::new();
        cat_names.insert(("img:polarity".into(), -1), "暗い".into());
        cat_names.insert(("img:polarity".into(), 1), "明るい".into());
        let (mut vals, mut blobs, mut pairs) = (vec![], vec![], vec![]);
        for (i, k) in keys.iter().enumerate() {
            let f = img[i].take();
            let mut v = f.as_ref().map(|f| f.vals.clone()).unwrap_or_else(|| vec![None; IMG_FEATS.len()]);
            let rec = m.map.get(k).map(|&d| &det.records[d]);
            for (ci, name) in &dcols {
                let x = rec.and_then(|r| r.vals.get(*ci));
                if let (Some(x), Some(n)) = (x, x.and_then(V::num)) {
                    cat_names.entry((format!("dat:{name}"), n as i64)).or_insert_with(|| match name.as_str() {
                        "group" => side_info(res.sides(), x).name,
                        "camera" => res.cam_label(x),
                        k if lot::KIND_KEYS.contains(&k) => res.kind_info(Some(x)).name,
                        _ => py_str(x),
                    });
                }
                v.push(x.and_then(V::num));
            }
            let blob = f.and_then(|f| f.blob);
            if let (Some(b), Some(r)) = (&blob, rec) {
                let num = |n: &str| det.get(r, n).and_then(V::num).unwrap_or(0.0);
                pairs.push((num("width_mm"), num("length_mm"), b.w() as f64, b.h() as f64));
            }
            vals.push(v);
            blobs.push(blob);
        }
        let out = Arc::new(LotFeats { defs, keys, vals, blobs, scale: estimate_scale(&pairs), cat_names });
        let mut c = self.feats.hold();
        c.retain(|(k, _)| *k != ck);
        c.push((ck, out.clone()));
        if c.len() > 3 {
            c.remove(0);
        }
        Ok(out)
    }

    /// 物差しの推定（拡大の窓を開くたびに使うので速く）。仕分けで全部の画像の特徴を計算済みならそれを使い、
    /// まだなら欠陥データのある画像を最大 SCALE_SAMPLE 枚だけ読んで推定する（何万枚のロットでも待たせない）
    fn scale_estimate(&self, lot: &str, g: &str) -> Result<Option<Value>, Reply> {
        const SCALE_SAMPLE: usize = 120;
        let ck = (lot.to_string(), g.to_string());
        if let Some((_, f)) = self.feats.hold().iter().find(|(k, _)| *k == ck) {
            return Ok(f.scale.clone());
        }
        let job = self.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        let m = self.image_map(lot, g)?;
        let jr = job.with(&self.images);
        let mut picked: Vec<(&String, usize)> = m.order.iter().map(|(k, d)| (k, *d)).collect();
        let step = (picked.len() / SCALE_SAMPLE).max(1);
        picked = picked.into_iter().step_by(step).take(SCALE_SAMPLE).collect();
        let mut pairs = vec![];
        for (k, d) in picked {
            let Some((stem, name)) = k.split_once('/') else { continue };
            let Some(r) = jr.original(g, stem, name).ok().and_then(|(_, b)| crate::thumb::decode(&b).ok()) else { continue };
            if let Some(b) = crate::classify::image_features(&r).blob {
                let rec = &det.records[d];
                let num = |n: &str| det.get(rec, n).and_then(V::num).unwrap_or(0.0);
                pairs.push((num("width_mm"), num("length_mm"), b.w() as f64, b.h() as f64));
            }
        }
        Ok(crate::classify::estimate_scale(&pairs))
    }

    /// 仕分けと物差し:
    /// - GET /api/classes: この PC のグループ（作業場所の classes.json。共有を待たない）
    /// - GET /api/classes/share: 共有のグループ（{groups}。届かない・読めないときは null と、読めない訳 error）
    /// - POST /api/classes {groups}: この PC のグループを残す・POST /api/classes/share: 共有のグループを変える（class_share）
    /// - GET /api/classify/feat?lot&g&cab&name: 1 枚の特徴（見本として残す。ほかのロットでも使えるように値で持つ）と欠陥の枠
    /// - POST /api/classify {lot, g, groups: [{id, examples: [{feat: {特徴: 値}}]}]}: 条件を割り出し、ロットの画像を振り分ける
    /// - GET /api/scale?lot&g&eq: 物差し（合わせた値が先・無ければ推定）・POST /api/scale {eq, x, y}（null で消す）
    fn class_shelf(&self) -> Option<crate::shelf::Shelf<'static>> {
        Some(crate::shelf::Shelf {
            file: self.shared_dir()?.join("classes-shared.json"),
            key: "groups",
            what: "共有の仕分けグループ",
            fix: "だれかが共有のグループを保存すると、共有へ戻ります",
            copy: self.cfg.home.join(crate::keep::BACKUP).join("shared-classes.json"),
        })
    }

    /// 共有のグループを 1 つ変える（POST /api/classes/share）。答えは共有のグループの一覧。
    /// {group}: 共有へ出す・{id, name?, look?, add?: [見本], remove?: [{lot, g, key}]}: 直す・{id, delete: true}: 消す。
    /// 直すときは変えた所だけを受け取り、書く直前に読み直した物へ当てる（同じ時にほかの人が足した見本を消さない）
    fn class_share(&self, b: &Value) -> R {
        let bad = |e: &str| Reply::error(400, e);
        let sh = self.class_shelf().ok_or_else(|| bad("共有の置き場に届きません（共有のグループは、更新の置き場〈BOX〉に置きます）"))?;
        // 読んで直して書く間に、同じ PC・ほかの PC の直しを割り込ませない
        static TURN: Mutex<()> = Mutex::new(());
        let _turn = TURN.hold();
        let _lock = sh.lock();
        let mut all = sh.read().map_err(|e| bad(&e))?;
        let id = b["group"]["id"].as_str().or(b["id"].as_str()).filter(|s| !s.is_empty()).ok_or_else(|| bad("グループがありません"))?;
        let same = |x: &Value, y: &Value| ["lot", "g", "key"].iter().all(|k| x[*k] == y[*k]);
        let at = all.iter().position(|g| g["id"] == id);
        // 消した物も返す（自分だけに戻すとき、ほかの人が足した見本ごと受け取る）
        let was = at.map(|i| all[i].clone());
        match at {
            _ if b["delete"] == true => all.retain(|g| g["id"] != id),
            _ if b["group"].is_object() => {
                all.retain(|g| g["id"] != id);
                all.push(b["group"].clone());
            }
            Some(i) => {
                let g = &mut all[i];
                for k in ["name", "look"] {
                    if !b[k].is_null() {
                        g[k] = b[k].clone();
                    }
                }
                let mut ex = g["examples"].as_array().cloned().unwrap_or_default();
                let gone: Vec<&Value> = b["remove"].as_array().into_iter().chain(b["add"].as_array()).flatten().collect();
                ex.retain(|e| !gone.iter().any(|x| same(e, x)));
                ex.extend(b["add"].as_array().cloned().unwrap_or_default());
                g["examples"] = json!(ex);
            }
            None => return Err(bad("そのグループは、ほかの人が共有から消しています")),
        }
        if let Some(g) = all.iter_mut().find(|g| g["id"] == id) {
            g["by"] = json!(self.who().login);
            g["at"] = json!(chrono::Local::now().format("%Y-%m-%d %H:%M").to_string());
        }
        sh.write(&all).map_err(|e| Reply::error(500, &e))?;
        Ok(Reply::json(&json!({"groups": all, "was": was})))
    }

    fn classify_api(&self, method: &str, path: &str, a: &Args, b: &Value) -> R {
        use crate::classify::{learn, rule_json, score};
        let home = &self.cfg.home;
        match (method, path) {
            ("GET", "/api/classes") => {
                Ok(Reply::json(&my_file(&home.join("classes.json"), CLASSES).value.unwrap_or_else(|| json!({"groups": []}))))
            }
            ("GET", "/api/classes/share") => Ok(Reply::json(&match self.class_shelf().map(|s| s.read()) {
                None => json!({"groups": null}),
                Some(Ok(l)) => json!({"groups": l}),
                Some(Err(e)) => json!({"groups": null, "error": e}),
            })),
            ("POST", "/api/classes/share") => self.class_share(b),
            ("POST", "/api/classes") => {
                let groups = b["groups"].as_array().cloned().ok_or_else(|| Reply::error(400, "groups がありません"))?;
                let p = home.join("classes.json");
                writable(&p, CLASSES)?;
                crate::keep::save(&p, &json!({"groups": groups})).map_err(|e| Reply::error(500, &e))?;
                Ok(Reply::json(&json!({"ok": true})))
            }
            ("GET", "/api/classify/feat") => {
                let (lot, g) = (a.req("lot")?, safe_part(a.req("g")?)?);
                let key = format!("{}/{}", safe_part(a.req("cab")?)?, safe_part(a.req("name")?)?);
                let f = self.lot_feats(lot, g)?;
                let i = f.keys.iter().position(|k| *k == key).ok_or_else(|| Reply::error(404, "その画像はありません"))?;
                let feat: Map<String, Value> =
                    f.defs.iter().zip(&f.vals[i]).filter_map(|(d, v)| v.map(|v| (d.key.clone(), json!(v)))).collect();
                let blob = f.blobs[i].as_ref().map(|b| json!([b.x0, b.y0, b.x1, b.y1]));
                Ok(Reply::json(&json!({"key": key, "feat": feat, "blob": blob})))
            }
            ("POST", "/api/classify") => {
                let (lot, g) = (b["lot"].as_str().unwrap_or(""), safe_part(b["g"].as_str().unwrap_or(""))?);
                let f = self.lot_feats(lot, g)?;
                let vec_of = |feat: &Value| -> Vec<Option<f64>> { f.defs.iter().map(|d| feat[&d.key].as_f64()).collect() };
                let groups: Vec<&Value> = b["groups"].as_array().map(|v| v.iter().collect()).unwrap_or_default();
                let ex: Vec<Vec<Vec<Option<f64>>>> =
                    groups.iter().map(|gr| gr["examples"].as_array().into_iter().flatten().map(|e| vec_of(&e["feat"])).collect()).collect();
                let fmt_cat =
                    |k: &str, v: f64| f.cat_names.get(&(k.to_string(), v as i64)).cloned().unwrap_or_else(|| crate::classify::nice(v));
                let learned: Vec<_> = (0..groups.len())
                    .map(|i| {
                        let others: Vec<Vec<Option<f64>>> =
                            (0..groups.len()).filter(|&o| o != i).flat_map(|o| ex[o].iter().cloned()).collect();
                        learn(&f.defs, &f.vals, &ex[i], &others)
                    })
                    .collect();
                // 1 枚ずつ、いちばん当てはまるグループ（すべての条件を満たす物 → 見本の中心に近い物。1 つだけ外れる物は「近い」）
                let mut assign = Map::new();
                let mut counts = vec![(0usize, 0usize); groups.len()];
                for (i, k) in f.keys.iter().enumerate() {
                    let best = (0..groups.len())
                        .filter(|&gi| !learned[gi].rules.is_empty())
                        .map(|gi| (gi, score(&f.defs, &learned[gi], &f.vals[i])))
                        .filter(|(gi, (hit, _))| *hit + 1 >= learned[*gi].rules.len())
                        .min_by(|a, b| {
                            (learned[b.0].rules.len() - b.1 .0)
                                .cmp(&(learned[a.0].rules.len() - a.1 .0))
                                .reverse()
                                .then(a.1 .1.total_cmp(&b.1 .1))
                        });
                    if let Some((gi, (hit, d))) = best {
                        let full = hit == learned[gi].rules.len();
                        if full {
                            counts[gi].0 += 1;
                        } else {
                            counts[gi].1 += 1;
                        }
                        assign.insert(k.clone(), json!({"g": groups[gi]["id"], "hit": full, "d": (d * 100.0).round() / 100.0}));
                    }
                }
                let out: Vec<Value> = groups
                    .iter()
                    .zip(&learned)
                    .zip(&counts)
                    .map(|((gr, l), (hit, near))| {
                        json!({"id": gr["id"], "n": l.n, "why": l.why, "hit": hit, "near": near,
                               "rules": l.rules.iter().map(|r| rule_json(&f.defs, r, &fmt_cat)).collect::<Vec<_>>()})
                    })
                    .collect();
                Ok(Reply::json(&json!({"groups": out, "assign": assign, "total": f.keys.len()})))
            }
            ("GET", "/api/scale") => {
                let calib =
                    my_file(&home.join("scales.json"), SCALES).value.and_then(|v| v[a.get("eq").unwrap_or("")].as_object().cloned());
                if let Some(c) = calib {
                    return Ok(Reply::json(&json!({"x": c["x"], "y": c["y"], "from": "calib", "at": c["at"]})));
                }
                let (lot, g) = (a.req("lot")?, safe_part(a.req("g")?)?);
                Ok(Reply::json(&self.scale_estimate(lot, g)?.unwrap_or(Value::Null)))
            }
            ("POST", "/api/scale") => {
                let eq = b["eq"].as_str().filter(|e| !e.is_empty()).ok_or_else(|| Reply::error(400, "設備がありません"))?;
                let p = home.join("scales.json");
                let mut all = writable(&p, SCALES)?.unwrap_or_else(|| json!({}));
                match (b["x"].as_f64(), b["y"].as_f64()) {
                    (Some(x), Some(y)) if x > 0.0 && y > 0.0 => {
                        all[eq] = json!({"x": x, "y": y, "at": chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()});
                    }
                    _ => {
                        all.as_object_mut().unwrap().remove(eq);
                    }
                }
                crate::keep::save(&p, &all).map_err(|e| Reply::error(500, &e))?;
                Ok(Reply::json(&json!({"ok": true})))
            }
            _ => Err(Reply::error(404, "知らない問い合わせです")),
        }
    }

    /// 確認の印と所見（この PC だけ）: GET /api/marks・POST /api/marks/lot {ids, state}・POST /api/marks/note {id, g, key, text}。
    /// 答えはどれも全部の印と所見。
    fn marks_api(&self, method: &str, path: &str, b: &Value) -> R {
        let s = |k: &str| b[k].as_str().unwrap_or("");
        let r = match (method, path) {
            ("GET", "/api/marks") => return Ok(Reply::json(&self.marks.all())),
            ("POST", "/api/marks/lot") => self.marks.set_state(&strs(&b["ids"]), s("state")),
            ("POST", "/api/marks/note") => self.marks.set_note(s("id"), s("g"), s("key"), s("text")),
            _ => return Err(Reply::error(404, "知らない問い合わせです")),
        };
        r.map(|v| Reply::json(&v)).map_err(|e| Reply::error(500, &e))
    }

    /// 2 つのロットの比較（POST {a, b, g?, tol?}）: それぞれの欠陥（MAP の点と同じ形）と、同じ面・同じ幅位置に続いている所（compare.rs）。
    /// 幅位置は板の中央から（OS の側が負・DS の側が正。posmap と同じ）、長さは m。どちらかの検査幅が無いときだけ、OS からの距離で比べる
    /// （答えの mid が false）。面の番号は設備で逆のことがある（DL2）ので、名前（表・裏）で合わせる。
    fn compare(&self, b: &Value) -> R {
        use crate::compare::Spot;
        let tol = b["tol"].as_f64().filter(|t| t.is_finite() && *t >= 0.0).unwrap_or(5.0);
        let g = safe_part(b["g"].as_str().unwrap_or("img"))?;
        // 分類の番号は設備によって別の名前のことがあるので、名前に付けた番号で突き合わせる
        let mut names: Vec<String> = vec![];
        let lot_of = |k: &str| b[k].as_str().ok_or_else(|| Reply::error(400, "比べるロットがありません"));
        let wide = |k: &str| -> Result<Option<f64>, Reply> { Ok(crate::place::width(&*self.lotres(lot_of(k)?)?)) };
        let widths = wide("a")?.zip(wide("b")?);
        let mut one = |k: &str, half: f64| -> Result<(Value, Vec<Spot>), Reply> {
            let lot = lot_of(k)?;
            let res = self.lotres(lot)?;
            let det = res.dat("DETECT_INFO");
            if det.records.is_empty() {
                return Err(Reply::error(
                    400,
                    &format!("{}: {}", name_of(Path::new(lot)), det.error.as_deref().unwrap_or("欠陥データがありません")),
                ));
            }
            // 画像の無いロットでも、位置だけで比べられる
            let rev = self.image_map(lot, g).map(|m| m.rev()).unwrap_or_default();
            let (mut spots, mut pts) = (vec![], vec![]);
            let mut ids: HashMap<i64, i64> = HashMap::new();
            for d in crate::place::defects(&res, &det).take(MAP_POINTS) {
                let same = *ids.entry(d.kind).or_insert_with(|| {
                    let name = res.kind_info(Some(&V::I(d.kind))).name;
                    let at = names.iter().position(|n| *n == name).unwrap_or_else(|| {
                        names.push(name);
                        names.len() - 1
                    });
                    at as i64
                });
                let x = d.x - half;
                spots.push(Spot { side: d.side, kind: same, x, y: d.y, i: d.i });
                let no = det.get(&det.records[d.i], "detectNo").map(V::to_json);
                pts.push(json!([round_to(x, 2), round_to(d.y, 3), d.side, d.kind, rev.get(&d.i), no, d.i]));
            }
            let insp = res.dat("INSP_INFO");
            let n = |k: &str, s: f64| insp.first().and_then(|r| lot::to_num(rec_get(&res, &insp, r, k).as_ref(), Some(s)));
            Ok((json!({"points": pts, "kinds": res.kinds_json(), "len_m": n("insp_end_y", 0.001), "width": n("@insp_width", 1.0)}), spots))
        };
        let (ha, hb) = widths.map_or((0.0, 0.0), |(a, b)| (a / 2.0, b / 2.0));
        let ((a, sa), (c, sb)) = (one("a", ha)?, one("b", hb)?);
        let lanes: Vec<Value> = crate::compare::lanes(&sa, &sb, tol).iter().map(|l| l.json(&names)).collect();
        Ok(Reply::json(&json!({"a": a, "b": c, "tol": tol, "lanes": lanes, "mid": widths.is_some()})))
    }

    /// 設備にかけるときの向き（巻姿。pose.rs）: POST /api/pose {names} → {lines: {名前: かけ方}}（設備マスタに無い設備は入らない）・
    /// POST /api/pose/unwind {eq, unwind: "上"|"下"} で巻出しの向きを直す（この PC だけ。仮の「上」と、人が確かめた「上」は別）→ {ok}
    fn pose_api(&self, path: &str, b: &Value) -> R {
        const WHAT: &str = "巻出しの向き";
        let m = self.calc.get(&self.cfg, self.program.as_deref(), false);
        let p = self.cfg.home.join("unwind.json");
        if path == "/api/pose" {
            let set = my_file(&p, WHAT).value.unwrap_or_default();
            return Ok(Reply::json(&json!({"lines": crate::pose::lines(strs(&b["names"]).iter().map(String::as_str), &m, &set)})));
        }
        let known = m.resolver().resolve(b["eq"].as_str().unwrap_or("")).map(|r| crate::masters::text(r.get("設備名")));
        let eq = known.ok_or_else(|| Reply::error(400, "設備マスタに無い設備です"))?;
        let mut all = writable(&p, WHAT)?.unwrap_or_else(|| json!({}));
        let set = all.as_object_mut().ok_or_else(|| Reply::error(500, "巻出しの向きの控えの形が違います"))?;
        match b["unwind"].as_str() {
            Some(u @ ("上" | "下")) => set.insert(eq, json!(u)),
            _ => return Err(Reply::error(400, "巻出しは「上」か「下」です")),
        };
        crate::keep::save(&p, &all).map_err(|e| Reply::error(500, &e))?;
        Ok(Reply::json(&json!({"ok": true})))
    }

    /// 欠陥のフィルタ: 一覧（GET）・保存（POST {scope, filter}）・消す（DELETE ?scope&id）・使える項目（GET fields?lot）・
    /// 当てる（POST apply {lot, g, filters: [...]} → 満たす欠陥の画像の名前と欠陥の番号）
    fn filters_api(&self, method: &str, path: &str, a: &Args, b: &Value) -> R {
        let who = self.who();
        let fail = |e: String| Reply::error(400, &e);
        match (method, path) {
            ("GET", "/api/filters") => {
                let mut v = self.filter_store().list();
                v["me"] = json!({"login": who.login, "developer": who.developer});
                Ok(Reply::json(&v))
            }
            ("POST", "/api/filters") => {
                let scope = b["scope"].as_str().unwrap_or("mine");
                self.filter_store().save(scope, &b["filter"], &who.login, who.developer).map(|v| Reply::json(&v)).map_err(fail)
            }
            ("DELETE", "/api/filters") => {
                self.filter_store().delete(a.req("scope")?, a.req("id")?, who.developer).map(|v| Reply::json(&v)).map_err(fail)
            }
            ("GET", "/api/filters/hist") => {
                let res = self.lotres(a.req("lot")?)?;
                Ok(Reply::json(&crate::filters::hist(&res.dat("DETECT_INFO"), a.req("field")?, 24)))
            }
            ("GET", "/api/filters/fields") => {
                let res = self.lotres(a.req("lot")?)?;
                Ok(Reply::json(&json!({"fields": crate::filters::fields(&res.dat("DETECT_INFO"))})))
            }
            ("POST", "/api/filters/apply") => {
                let (lot, g) = (b["lot"].as_str().unwrap_or(""), b["g"].as_str().unwrap_or(""));
                let fs: Vec<Value> = b["filters"].as_array().cloned().unwrap_or_default();
                let fs: Vec<Value> = fs.iter().map(crate::filters::check).collect::<Result<_, _>>().map_err(fail)?;
                let res = self.lotres(lot)?;
                let det = res.dat("DETECT_INFO");
                let pick = crate::filters::select(&det, &fs);
                let set: std::collections::HashSet<usize> = pick.iter().copied().collect();
                let m = self.image_map(lot, safe_part(g)?)?;
                // 画像一覧の CAB 順で返す（map は HashMap なので、開くたびに順が変わる）
                let keys: Vec<&String> = m.order.iter().filter(|(_, d)| set.contains(d)).map(|(k, _)| k).collect();
                Ok(Reply::json(&json!({"keys": keys, "detects": pick, "nimg": keys.len(), "totalimg": m.map.len(),
                                       "ndet": pick.len(), "totaldet": det.records.len()})))
            }
            _ => Err(Reply::error(404, "知らない問い合わせです")),
        }
    }

    pub(crate) fn conv_store(&self) -> crate::conversions::Store<'_> {
        crate::conversions::Store { home: &self.cfg.home, shared: self.shared_dir() }
    }

    /// 変換表: 一覧（GET。読むたびに、いま効く表も替える）・保存（POST {table, base}）・消す（DELETE ?id）・並べ替え（POST order {ids}）・
    /// 履歴（GET history?id）・戻す（POST back {no}）・取り込む（POST import {tables}）。実データの値は `/api/quality/samples`
    fn conv_api(&self, method: &str, path: &str, a: &Args, b: &Value) -> R {
        use crate::conversions::{current, publish, Table};
        let st = self.conv_store();
        let bad = |e: String| Reply::error(400, &e);
        // 直した人（ログイン名が取れない PC は PC の名前で）
        let by = || {
            let w = self.who();
            if w.login.is_empty() {
                w.pc
            } else {
                w.login
            }
        };
        let list = |tables: Vec<Table>, extra: Value| {
            let mut v = json!({"tables": tables, "shared": st.shared});
            if let (Some(v), Value::Object(x)) = (v.as_object_mut(), extra) {
                v.extend(x);
            }
            publish(tables);
            v["ver"] = json!(current().ver);
            Ok(Reply::json(&v))
        };
        let table = |v: &Value| serde_json::from_value::<Table>(v.clone()).map_err(|e| bad(format!("変換表の形が違います（{e}）")));
        match (method, path) {
            // 共有に届かない・壊れているときは、いま効いている表のまま、理由を添える
            ("GET", "/api/conversions") => match st.read() {
                Ok(t) => list(t, json!({})),
                Err(e) => list(current().tables.clone(), json!({"problem": e})),
            },
            ("POST", "/api/conversions") => {
                let (t, id) = st.save(&table(&b["table"])?, b["base"].as_str().unwrap_or(""), &by()).map_err(bad)?;
                list(t, json!({"id": id}))
            }
            ("DELETE", "/api/conversions") => list(st.delete(a.req("id")?, &by()).map_err(bad)?, json!({})),
            ("POST", "/api/conversions/order") => list(st.order(&strs(&b["ids"]), &by()).map_err(bad)?, json!({})),
            ("GET", "/api/conversions/history") => Ok(Reply::json(&json!({"points": st.history(a.req("id").unwrap_or("")).map_err(bad)?}))),
            ("POST", "/api/conversions/back") => list(st.back(b["no"].as_str().unwrap_or(""), &by()).map_err(bad)?, json!({})),
            ("POST", "/api/conversions/import") => {
                let t: Vec<Table> = b["tables"].as_array().into_iter().flatten().map(table).collect::<Result<_, _>>()?;
                list(st.import(&t, &by()).map_err(bad)?, json!({}))
            }
            _ => Err(Reply::error(404, "知らない問い合わせです")),
        }
    }

    fn lotres(&self, path: &str) -> Result<Arc<LotRes>, Reply> {
        self.lots.get(path, &self.cfg, self.program.as_ref()).map_err(|e| Reply::error(404, &e))
    }

    /// 問い合わせ 1 つ。知らない道は None（呼ぶ側が静的ファイル・404 にする）。
    pub fn handle(&self, method: &str, path: &str, query: &str, body: &[u8]) -> Option<Reply> {
        if path.starts_with("/api/lotdsp/") {
            return self.lotdsp.handle(method, path, query, body, &self.cfg, self.program.as_deref());
        }
        if ["/api/quality", "/api/sources", "/api/history"]
            .iter()
            .any(|p| path.strip_prefix(p).is_some_and(|r| r.is_empty() || r.starts_with('/')))
        {
            let b: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
            return self.quality.handle(method, path, &b, &self.cfg, &|| self.shared_dir(), &|| self.who().developer);
        }
        // 画面が待っている読みに答え終わるまで、裏の実績の写しと索引作りは譲る（決まった間に裏で聞く物・先読みは、待っている読みではない）
        const BEHIND: [&str; 7] =
            ["/api/me", "/api/heartbeat", "/api/presence", "/api/problems", "/api/housekeep", "/api/calc", "/api/scout"];
        let _front = (!BEHIND.iter().any(|p| path.starts_with(p))).then(|| self.quality.front());
        let a = Args(parse_query(query));
        let b: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let r: R = match (method, path) {
            ("GET", "/api/equipments") => Ok(Reply::json(&Value::Array(
                self.cfg.v["equipments"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|e| json!({"name": e["name"], "path": e["path"]}))
                    .collect(),
            ))),
            ("GET", "/api/children") => self.children(&a),
            ("POST", "/api/lotsum") => Ok(self.lotsum_many(&b)),
            ("GET", "/api/lots") => self.lots_list(&a),
            (m, "/api/roles") => self.roles_api(m, &b),
            (m, p) if p == "/api/marks" || p.starts_with("/api/marks/") => self.marks_api(m, p, &b),
            ("POST", "/api/compare") => self.compare(&b),
            ("POST", p @ ("/api/pose" | "/api/pose/unwind")) => self.pose_api(p, &b),
            // 新しいロットの下見（気づき。src/scout）
            ("POST", "/api/scout") => Ok(Reply::json(&crate::scout::api(self, &strs(&b["paths"])))),
            ("POST", "/api/clip") => crate::report::clip(self, &b),
            ("POST", "/api/findlot") => Ok(Reply::json(&self.find_lot(&b))),
            ("POST", "/api/lotcols") => Ok(Reply::json(&crate::lotlist::columns(self, &strs(&b["paths"])))),
            ("POST", "/api/lotrows") => Ok(self.lot_rows(&b)),
            // 起動した瞬間: 前に届いた「使用の禁止」（写しだけを見る。共有へは行かない）
            ("GET", "/api/blocked") => {
                let w = self.cfg.who_with(&[]);
                let b = crate::access::from_copy(&self.cfg.home, &w.login, &w.pc, crate::presence::now());
                Ok(Reply::json(&json!({"blocked": b})))
            }
            (m, p) if p == "/api/me" || p == "/api/heartbeat" || p.starts_with("/api/presence") => self.presence_api(m, p, &a, &b),
            ("POST", "/api/open") => self.open(&b),
            ("GET", "/api/status") => self.status(&a),
            ("GET", "/api/info") => a.req("lot").and_then(|l| self.lot_info(l)).map(|v| Reply::json(&v)),
            ("GET", "/api/dat") => self.dat(&a),
            ("GET", "/api/imgmap") => self.api_imgmap(&a),
            ("GET", "/api/imgsort") => self.imgsort(&a),
            ("GET", "/api/imginfo") => self.imginfo(&a),
            ("GET", "/api/map") => self.map(&a),
            (m, p) if p == "/api/filters" || p.starts_with("/api/filters/") => self.filters_api(m, p, &a, &b),
            (m, p) if p == "/api/conversions" || p.starts_with("/api/conversions/") => self.conv_api(m, p, &a, &b),
            (m, p) if p.starts_with("/api/class") || p.starts_with("/api/scale") => self.classify_api(m, p, &a, &b),
            // 転写・ピッチ計算（src/calc.rs）
            (m, p) if p == "/api/calc" || p.starts_with("/api/calc/") => {
                return crate::calc::route(&self.calc, &self.cfg, self.program.as_deref(), m, p, a.get("reload") == Some("1"), &b)
            }
            // 印刷・PDF（report/mod.rs の api）
            (m, p) if p.starts_with("/api/report/") => crate::report::api(self, m, p, &b),
            ("GET", "/api/pairs") => self.pairs(&a),
            ("GET", "/api/pitch") => self.pitch(&a),
            ("GET", "/img") => self.image(&a, false),
            ("GET", "/thumb") => self.image(&a, true),
            // 読めなかった設定などの知らせ（見出しの下の帯）
            ("GET", "/api/problems") => {
                let mut all = crate::keep::problems().as_array().cloned().unwrap_or_default();
                all.extend(crate::roles::trouble(&self.cfg));
                Ok(Reply::json(&json!({"problems": all})))
            }
            ("GET", "/api/pins") => Ok(Reply::json(&json!(self.pins.snapshot()))),
            (m, p) if p == "/api/housekeep" || p.starts_with("/api/housekeep/") => self.housekeep_api(m, &b, p),
            ("POST", "/api/pins") => {
                let shared = self.shared_dir();
                let initial = crate::pins::Initial { home: &self.cfg.home, shared: shared.as_deref() }.pins();
                self.pins_changed(self.pins.add(&b, images::new_id("p_"), &initial).map_err(|e| (400, e)))
            }
            ("POST", "/api/pins/reset") => {
                let shared = self.shared_dir();
                self.pins_changed(Ok(self.pins.reset(crate::pins::Initial { home: &self.cfg.home, shared: shared.as_deref() }.pins())))
            }
            (m, "/api/pins/default") => self.pins_default(m),
            (m, p) if p.starts_with("/api/pins/") => {
                let pid = unquote(&p["/api/pins/".len()..]);
                match m {
                    "PATCH" => self.pins_changed(self.pins.patch(&pid, &b)),
                    "DELETE" => self.pins_changed(Ok(self.pins.delete(&pid))),
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(r.unwrap_or_else(|e| e))
    }

    /// だれが・どの PC で・どの版か（GET /api/me）、心拍（POST /api/heartbeat {left}）、使用状況（GET /api/presence）、
    /// 使用の履歴（GET /api/presence/sessions?key&limit）、管理（開発者だけ: POST /api/presence/{block {key, scope, term, reason}|allow {id}|forget {key}|retention {days}|prune}）。
    /// 置き場は共有の置き場の presence（program/docs/APP-MANAGEMENT.md）。届かなければ shared: false で答え、何も書かない。
    fn presence_api(&self, method: &str, path: &str, a: &Args, b: &Value) -> R {
        use crate::presence as pr;
        let who = self.who();
        let version = env!("CARGO_PKG_VERSION");
        let shared = self.shared_dir();
        let dir = shared.as_deref().map(pr::dir_of);
        let me = json!({"login": who.login, "pc": who.pc, "pcSource": who.pc_source, "developer": who.developer, "version": version,
                        "key": pr::key(&who.login, &who.pc), "shared": dir.is_some()});
        let fail = |e: String| Reply::error(400, &e);
        let code = |(c, e): (u16, String)| Reply::error(c, &e);
        // この PC の使用が止められているか（共有に届かない間は、前に届いた指示の写し）
        let blocked = || crate::access::mine(&self.cfg.home, dir.as_deref(), &who, pr::now());
        let need_dev = || {
            if who.developer {
                Ok(())
            } else {
                Err(Reply::error(403, "使用状況の管理（使用の禁止と許可・更新のお願い・記録の整理）は、開発者だけができます"))
            }
        };
        let Some(dir) = dir.as_ref() else {
            return match (method, path) {
                ("GET", "/api/me") => Ok(Reply::json(&json!({"me": me}))),
                ("POST", "/api/heartbeat") => Ok(Reply::json(&json!({"me": me, "blocked": blocked()}))),
                _ => Err(Reply::error(
                    503,
                    "共有の置き場に届きません（使用状況は、配布の置き場の DefectTrace\\shared\\presence に記録します）",
                )),
            };
        };
        let t = pr::now();
        match (method, path) {
            ("GET", "/api/me") => Ok(Reply::json(&json!({"me": me}))),
            ("POST", "/api/heartbeat") => {
                let m = pr::Me { login: &who.login, pc: &who.pc, version, developer: who.developer };
                let k = self.session.beat(dir, &m, t, b["left"].as_bool().unwrap_or(false)).map_err(fail)?;
                Ok(Reply::json(&json!({"me": me, "nudge": pr::my_nudge(dir, &k, version), "blocked": blocked()})))
            }
            ("GET", "/api/presence") => {
                let mut v = pr::fleet(dir, shared.as_deref().and_then(pr::distributed).as_deref(), t);
                // 開発者をまだ決めていないと、だれの使用も禁止できない（画面が押す前に知らせる）
                v["named"] = json!(!who.users.is_empty());
                v["me"] = me;
                Ok(Reply::json(&v))
            }
            ("GET", "/api/presence/sessions") => {
                let limit = a.get("limit").and_then(|s| s.parse().ok()).unwrap_or(300usize).min(5000);
                Ok(Reply::json(&json!({"sessions": pr::sessions(dir, a.get("key"), limit), "historyDays": pr::history_days(dir)})))
            }
            ("POST", "/api/presence/forget") => {
                need_dev()?;
                pr::forget(dir, b["key"].as_str().unwrap_or(""), t).map(|_| Reply::json(&json!({"ok": true}))).map_err(fail)
            }
            ("POST", "/api/presence/retention") => {
                need_dev()?;
                pr::set_history_days(dir, b["days"].as_i64().unwrap_or(0), &who.login)
                    .map(|d| Reply::json(&json!({"historyDays": d})))
                    .map_err(fail)
            }
            ("POST", "/api/presence/nudge") => {
                need_dev()?;
                let want =
                    shared.as_deref().and_then(pr::distributed).or_else(|| pr::fleet(dir, None, t)["latest"].as_str().map(str::to_string));
                pr::nudge(dir, b["key"].as_str().unwrap_or(""), want.as_deref().unwrap_or(""), &who.login, t)
                    .map(|v| Reply::json(&v))
                    .map_err(fail)
            }
            ("POST", "/api/presence/block") => {
                need_dev()?;
                crate::access::block(dir, b, &who, t).map(|v| Reply::json(&v)).map_err(code)
            }
            ("POST", "/api/presence/allow") => {
                need_dev()?;
                crate::access::allow(dir, b["id"].as_str().unwrap_or(""), &who, t).map(|v| Reply::json(&v)).map_err(code)
            }
            ("POST", "/api/presence/prune") => {
                need_dev()?;
                Ok(Reply::json(&json!({"removed": pr::prune_all(dir, t)})))
            }
            _ => Err(Reply::error(404, "not found")),
        }
    }

    /// 表示の初期値: 見る（GET）・いまの表示を開発者の初期値にする（POST）・やめてアプリの物に戻す（DELETE）。
    fn pins_default(&self, method: &str) -> R {
        let who = self.who();
        let shared = self.shared_dir();
        let ini = crate::pins::Initial { home: &self.cfg.home, shared: shared.as_deref() };
        let r = match method {
            "GET" => Ok(ini.get()),
            "POST" => ini.set(&self.pins.snapshot(), &who.login, who.developer),
            "DELETE" => ini.clear(who.developer),
            _ => return Err(Reply::error(405, "method")),
        };
        r.map(|mut v| {
            v["me"] = json!({"login": who.login, "developer": who.developer});
            Reply::json(&v)
        })
        .map_err(|e| Reply::error(400, &e))
    }

    fn pins_changed(&self, r: Result<Vec<Value>, (u16, String)>) -> R {
        match r {
            Ok(v) => {
                self.lotsum.clear();
                Ok(Reply::json(&json!(v)))
            }
            Err((s, e)) => Err(Reply::error(s, &e)),
        }
    }

    fn children(&self, a: &Args) -> R {
        let p = PathBuf::from(a.req("path")?);
        let rd = std::fs::read_dir(&p).map_err(|e| Reply::error(400, &format!("開けません: {} ({})", p.display(), os_err(&e))))?;
        let mut out: Vec<(String, Value)> = rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let kind = if self.lot_re.is_match(&name) { "lot" } else { "dir" };
                (name.clone(), json!({"name": name, "path": e.path().display().to_string(), "kind": kind}))
            })
            .collect();
        out.sort_by(|x, y| natcmp(&y.0, &x.0));
        Ok(Reply::json(&Value::Array(out.into_iter().map(|x| x.1).collect())))
    }

    /// ロット一覧の 1 行（一覧の項目・多量などの印）。
    pub fn lot_summary(&self, path: &str) -> Value {
        if let Some(v) = self.lotsum.get(&path.to_string()) {
            return v;
        }
        let (d, t) = lot::lot_dt(&name_of(Path::new(path)));
        let res = self.lotres(path).ok();
        let pins = self.pins.snapshot();
        let items: Vec<Value> = match &res {
            Some(res) => pins
                .iter()
                .filter(|p| p["place"] == "list")
                .map(|p| json!({"id": p["id"], "label": p["label"], "key": p["key"], "file": p["file"], "value": resolve_lot_pin(res, p), "num": lot::pin_num(res, p, None)}))
                .collect(),
            None => vec![],
        };
        let flags = match &res {
            Some(res) => lot::lot_flags(res),
            None => json!({"error": "lot not found"}),
        };
        let r = json!({"date": d, "time": t, "items": items, "flags": flags});
        let w = 256 + r.to_string().len();
        self.lotsum.insert(path.to_string(), r, w)
    }

    /// 一覧の行を並べて作る（共有の読みを待つ間に次を進める。8 本まで）。
    /// fresh: 覚えを捨てて読み直す（検査の途中で現れた新しいロットは、最初に読んだ値が書きかけのことがある）
    fn lotsum_many(&self, b: &Value) -> Reply {
        if b["fresh"] == true {
            // ファイルが前に見た時のままなら、読んだ物を捨てない（検査の終わったロットを毎分読み直さない）
            let mut sigs = self.fresh_sigs.hold();
            let mut ps = strs(&b["paths"]);
            ps.retain(|p| {
                let sig = crate::lotstore::lot_sig(Path::new(p));
                sigs.insert(p.clone(), sig.clone()) != Some(sig)
            });
            drop(sigs);
            ps.iter().for_each(|p| self.lotsum.remove(p));
            self.lots.forget(&ps);
        }
        let paths: Vec<String> =
            b["paths"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out: Mutex<Map<String, Value>> = Mutex::default();
        std::thread::scope(|s| {
            for _ in 0..paths.len().min(8) {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let Some(p) = paths.get(i) else { break };
                    let v = self.lot_summary(p);
                    out.hold().insert(p.clone(), v);
                });
            }
        });
        Reply::json(&Value::Object(out.into_inner().unwrap()))
    }

    /// ロット番号から検査データのロットを引く（設備の置き場の下を新しい順に。src/findlot.rs）。
    /// 体: {lot_no, from?: "YYYY-MM-DD", to?, max_lots?}
    pub fn find_lot(&self, b: &Value) -> Value {
        let roots: Vec<(String, PathBuf)> = self.cfg.v["equipments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| Some((e["name"].as_str().unwrap_or("").to_string(), PathBuf::from(e["path"].as_str()?))))
            .collect();
        let ask = crate::findlot::Ask::from_json(b, chrono::Local::now().date_naive());
        crate::findlot::find(self, &roots, &self.lot_re, &ask)
    }

    /// ロット lot と同じ設備の、前のロット（新しい順に n 個まで・days 日前まで。下見〈scout.rs〉が比べる相手）。
    pub fn before(&self, lot: &Path, n: usize, days: u64) -> Vec<PathBuf> {
        let eqs = self.cfg.v["equipments"].as_array().into_iter().flatten();
        let root = eqs.filter_map(|e| e["path"].as_str()).find(|p| !p.is_empty() && lot.starts_with(p));
        root.map(|r| crate::findlot::before(Path::new(r), &self.lot_re, lot, n, days)).unwrap_or_default()
    }

    /// リスト表示: 木の節の下のロット（新しい順）。
    fn lots_list(&self, a: &Args) -> R {
        let p = PathBuf::from(a.req("path")?);
        if !p.is_dir() {
            return Err(Reply::error(400, &format!("開けません: {}", p.display())));
        }
        let stop = self.turn.enter(a.get("turn").and_then(|n| n.parse().ok()).unwrap_or(0));
        let lots: Vec<Value> = crate::lotlist::lots_under(&p, &self.lot_re, 6, &stop)
            .iter()
            .map(|l| {
                let n = name_of(l);
                let (d, t) = lot::lot_dt(&n);
                json!({"name": n, "path": l.display().to_string(), "date": d, "time": t})
            })
            .collect();
        Ok(Reply::json(&json!({"lots": lots})))
    }

    /// リスト表示: ロットごとの値（{paths, cols: [{file, key, scale?, fmt?}], refresh?}。scale・fmt は表示項目と同じ。
    /// refresh: 覚えを捨てて読み直す。cached: 読まずに覚えている値だけ〈無い所は null〉。
    /// turn: ロット表の範囲の番号。後の範囲の問い合わせが来たら、残りは読まない）。
    fn lot_rows(&self, b: &Value) -> Reply {
        let cols: Vec<Value> = b["cols"].as_array().cloned().unwrap_or_default();
        let flag = |k: &str| b[k].as_bool().unwrap_or(false);
        let stop = self.turn.enter(b["turn"].as_u64().unwrap_or(0));
        Reply::json(&crate::lotlist::values(self, &strs(&b["paths"]), &cols, flag("refresh"), flag("cached"), &stop))
    }

    fn open(&self, b: &Value) -> R {
        let lot = b["lot"].as_str().ok_or_else(|| Reply::error(400, "lot がありません"))?;
        self.images.open(Path::new(lot)).map_err(|e| Reply::error(404, &e))?;
        Ok(Reply::json(&json!({"ok": true})))
    }

    fn status(&self, a: &Args) -> R {
        let lot = a.req("lot")?;
        let job = self.images.job(Path::new(lot), false).map_err(|e| Reply::error(404, &e))?;
        Ok(Reply::json(&job.status(a.get("brief") == Some("1"))))
    }

    fn dat(&self, a: &Args) -> R {
        let res = self.lotres(a.req("lot")?)?;
        let d = res.dat(safe_part(a.req("name")?)?);
        let n = a.get("n").and_then(|x| x.trim().parse::<usize>().ok()).unwrap_or(20);
        Ok(Reply::json(&dat_json(&d, n)))
    }

    // -------------------------------------------------------------- ロット情報
    pub fn lot_info(&self, path: &str) -> Result<Value, Reply> {
        let res = self.lotres(path)?;
        let lotname = name_of(&res.lot);
        let (d, t) = lot::lot_dt(&lotname);
        let pinned: Vec<Value> = self
            .pins
            .snapshot()
            .iter()
            .filter(|p| p["scope"] == "lot")
            .map(|p| json!({"id": p["id"], "place": p["place"], "label": p["label"], "value": resolve_lot_pin(&res, p), "num": lot::pin_num(&res, p, None)}))
            .collect();
        let (mut xmls, mut files, mut total) = (vec![], vec![], 0u64);
        for fp in &res.rel {
            let sz = std::fs::metadata(fp).map(|m| m.len()).unwrap_or(0);
            total += sz;
            let rel = fp.strip_prefix(&res.lot).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            files.push((rel.clone(), sz));
            let low = name_of(fp).to_lowercase();
            if low.ends_with(".xml") && sz < 5_000_000 && !low.ends_with("def.xml") && low != "inspectdatainfo.xml" {
                let labels = res.xml_labels_for(&rel);
                let items: Vec<Value> = xml::pairs(fp).iter().map(|(k, v)| json!([k, v, xml::label_for(k, &labels)])).collect();
                xmls.push((rel.clone(), json!({"name": rel, "glob": xml::generalize(&rel), "items": items})));
            }
        }
        files.sort_by(|a, b| natcmp(&a.0, &b.0));
        xmls.sort_by(|a, b| {
            let ka = !a.0.to_lowercase().starts_with("cond/cond");
            let kb = !b.0.to_lowercase().starts_with("cond/cond");
            ka.cmp(&kb).then(natcmp(&a.0, &b.0))
        });
        let mut dats = vec![];
        for (name, _) in &files {
            if name.to_lowercase().ends_with(".dat") && !name.contains('/') {
                let n = &name[..name.len() - 4];
                let r = res.dat(n);
                let cnt = r.records.len();
                let mut item = json!({"name": n, "count": cnt, "error": r.error, "fields": []});
                if (1..=3).contains(&cnt) {
                    let rec = &r.records[0];
                    item["fields"] =
                        json!(r.value_fields().zip(&rec.vals).map(|(f, v)| json!([f.name, fmt_val(v), f.label])).collect::<Vec<_>>());
                }
                dats.push(item);
            }
        }
        let meta: Vec<Value> = lot::LOT_META
            .iter()
            .map(|(k, lab)| json!([k, lot::lot_meta_value(&lotname, k, Some(if *k == "time" { "hhmmss" } else { "yyyymmdd" })), lab]))
            .collect();
        let groups: Map<String, Value> =
            images::image_groups(&res.lot).iter().map(|(g, u)| (g.clone(), json!(images::units_label(u)))).collect();
        Ok(json!({"lot": lotname, "path": res.lot.display().to_string(), "date": d, "time": t, "pinned": pinned,
            "xml": xmls.into_iter().map(|x| x.1).collect::<Vec<_>>(), "dat": dats,
            "meta": meta, "classes": lot::class_summary(&res), "overload": lot::overload_count(&res, true), "timecheck": lot::time_check(&res, false),
            "files": files.iter().map(|(n, s)| json!({"name": n, "size": s})).collect::<Vec<_>>(), "cab_groups": groups, "total_bytes": total,
            "sides": res.sides_json(), "kinds": res.kinds_json(), "work": lot::work_info(&self.cfg, &lotname)}))
    }

    // -------------------------------------------------------------- 画像と欠陥の対応
    /// 画像 N.bmp → IMAGE_LINK（image_fileno=N）→ DETECT_INFO[detect_recno]。名前が数でなければ並びの順。
    pub fn image_map(&self, lot: &str, g: &str) -> Result<Arc<ImgMap>, Reply> {
        let job = self.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
        // 対応付けは全部の名前で作る（名前は開いてすぐ裏で読み終わる。共有が止まっていても 1 分で諦めて、分かった分で作る）
        job.wait_named(Duration::from_secs(60));
        let (units, complete) = job.names(g);
        let nimg: usize = units.iter().map(|(_, n)| n.len()).sum();
        let ck = (lot.to_string(), g.to_string());
        if let Some(m) = self.imgmap.get(&ck) {
            if m.n == nimg && m.fin {
                return Ok(m.clone());
            }
        }
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        let link = match self.cfg.v["link_map"][g].as_str() {
            Some(name) => res.dat(name),
            None => Arc::new(Dat::default()),
        };
        let mut out = ImgMap { n: nimg, fin: complete, ..Default::default() };
        let size_or_err = |d: &Dat| d.error.clone().map(Value::from).unwrap_or_else(|| json!(d.records.len()));
        if det.records.is_empty() || link.records.is_empty() {
            out.info = json!({"detect": size_or_err(&det), "link": size_or_err(&link)});
            let m = Arc::new(out);
            self.imgmap.put(ck, m.clone(), m.bytes());
            return Ok(m);
        }
        let mut all: Vec<(String, String)> = vec![];
        let (mut seen, mut unique) = (std::collections::HashSet::new(), true);
        for (cab, names) in &units {
            for n in names {
                all.push((cab.clone(), n.clone()));
                let s = Path::new(n).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || !seen.insert(s) {
                    unique = false;
                }
            }
        }
        if !unique && !complete {
            out.fin = false;
            return Ok(Arc::new(out));
        }
        let fno = |i: usize, n: &str| -> i64 {
            if unique {
                Path::new(n).file_stem().and_then(|s| s.to_string_lossy().parse().ok()).unwrap_or(-1)
            } else {
                i as i64
            }
        };
        let mut by_fno: HashMap<i64, &crate::dat::Rec> = HashMap::new();
        for r in &link.records {
            by_fno.entry(link.get(r, "image_fileno").and_then(V::int).unwrap_or(-1)).or_insert(r);
        }
        let nd = det.records.len() as i64;
        let recno = |r: &crate::dat::Rec| link.get(r, "detect_recno").and_then(V::int).unwrap_or(-1);
        let ok0 = link
            .records
            .iter()
            .take(200)
            .filter(|r| {
                let k = recno(r);
                (0..nd).contains(&k) && det.get(&det.records[k as usize], "image_id") == link.get(r, "image_id")
            })
            .count();
        let id2idx: Option<HashMap<String, usize>> = (ok0 == 0).then(|| {
            det.records.iter().enumerate().map(|(i, d)| (det.get(d, "image_id").map(py_str).unwrap_or_else(|| "None".into()), i)).collect()
        });
        for (i, (cab, n)) in all.iter().enumerate() {
            let Some(r) = by_fno.get(&fno(i, n)) else { continue };
            let di = match &id2idx {
                Some(m) => m.get(&link.get(r, "image_id").map(py_str).unwrap_or_else(|| "None".into())).map(|x| *x as i64),
                None => Some(recno(r)),
            };
            if let Some(di) = di.filter(|d| (0..nd).contains(d)) {
                out.map.insert(format!("{cab}/{n}"), di as usize);
                out.order.push((format!("{cab}/{n}"), di as usize));
            }
        }
        out.info = json!({"links": link.records.len(), "detects": det.records.len(), "matched": out.map.len(), "by": if ok0 > 0 { "recno" } else { "image_id" }});
        let m = Arc::new(out);
        self.imgmap.put(ck, m.clone(), m.bytes());
        Ok(m)
    }

    pub(crate) fn card_of(&self, res: &LotRes, d: &Dat, i: usize, cpins: &[Value]) -> Value {
        let r = &d.records[i];
        let k = res.kind_info(d.get(r, "kindID"));
        let s = side_info(res.sides(), d.get(r, "group").unwrap_or(&V::Null));
        let g = |k: &str| d.get(r, k).map(V::to_json).unwrap_or(Value::Null);
        json!({"no": g("detectNo"), "kind": g("kindID"), "kname": k.name, "kmark": k.mark, "kcolor": k.color, "side": g("group"),
               "sname": s.name, "scolor": s.color,
               "vals": cpins.iter().map(|p| if p["file"] == "dat:DETECT_INFO" { rec_value(p, d, Some(r), res, true) } else { String::new() }).collect::<Vec<_>>(),
               // 書式を当てる前の数（画面が表示項目の書式を当てる。数でない値は null）
               "nums": cpins.iter().map(|p| if p["file"] == "dat:DETECT_INFO" { lot::pin_num(res, p, Some((d, r))) } else { None }).collect::<Vec<_>>()})
    }

    fn api_imgmap(&self, a: &Args) -> R {
        let (lot, g) = (a.req("lot")?, safe_part(a.req("g")?)?);
        let m = self.image_map(lot, g)?;
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        let cpins: Vec<Value> = self.pins.snapshot().into_iter().filter(|p| p["place"] == "card").collect();
        let map: Map<String, Value> = m
            .map
            .iter()
            .map(|(k, &di)| {
                let mut c = self.card_of(&res, &det, di, &cpins);
                c["d"] = json!(di);
                (k.clone(), c)
            })
            .collect();
        Ok(Reply::json(&json!({"map": map, "final": m.fin, "info": m.info, "sides": res.sides_json(), "kinds": res.kinds_json(),
            "card": cpins.iter().map(|p| json!({"id": p["id"], "label": p["label"]})).collect::<Vec<_>>()})))
    }

    /// 一覧の並べ替えに使う値: {"cab/name": [面積 mm2, 長さ位置 m, 幅位置 mm（OS から）]}（分からない値は null。欠陥の無い画像は出さない）。
    fn imgsort(&self, a: &Args) -> R {
        let (lot, g) = (a.req("lot")?, safe_part(a.req("g")?)?);
        let m = self.image_map(lot, g)?;
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        let at: HashMap<usize, (f64, f64)> = crate::place::defects(&res, &det).map(|d| (d.i, (d.y, d.x))).collect();
        let map: Map<String, Value> = m
            .map
            .iter()
            .map(|(k, i)| {
                let area = det.get(&det.records[*i], "area_mm").and_then(V::num);
                (k.clone(), json!([area, at.get(i).map(|p| p.0), at.get(i).map(|p| p.1)]))
            })
            .collect();
        Ok(Reply::json(&json!(map)))
    }

    fn imginfo(&self, a: &Args) -> R {
        let (lot, g, stem, name) = (a.req("lot")?, safe_part(a.req("g")?)?, safe_part(a.req("cab")?)?, safe_part(a.req("name")?)?);
        let job = self.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
        let res = self.lotres(lot)?;
        let m = self.image_map(lot, g)?;
        let di = m.map.get(&format!("{stem}/{name}")).copied();
        let det = res.dat("DETECT_INFO");
        let rec = di.map(|i| &det.records[i]);
        let mut fields = vec![];
        if let Some(r) = rec {
            // 計算で作る項目（画像の記録から作れる物。検査幅はロットの値なので画像では「—」。版 3.8 と同じ並びで先頭に）
            let vks = ["@os_x", "@insp_width"].into_iter().chain(lot::virtuals_of(&det).map(|v| v.key).filter(|k| *k != "@os_x"));
            for vk in vks {
                let v = rec_get(&res, &det, r, vk).unwrap_or(V::Null);
                fields.push(json!([vk, fmt_num(&v, None), lot::virtual_label(vk)]));
            }
            for (f, v) in det.value_fields().zip(&r.vals) {
                let sv = match f.name.as_str() {
                    "group" => format!("{} {}", py_str(v), side_info(res.sides(), v).name),
                    "camera" => format!("{} {}", py_str(v), res.cam_label(v)),
                    k if lot::KIND_KEYS.contains(&k) => format!("{} {}", py_str(v), res.kind_info(Some(v)).name),
                    _ => fmt_val(v),
                };
                fields.push(json!([f.name, sv, f.label]));
            }
        }
        let xmls: Vec<(String, xml::Pairs)> = job.with(&self.images).image_xml(g, stem, name);
        let pairs: Vec<(String, String)> = xmls.iter().flat_map(|(_, p)| p.iter().cloned()).collect();
        let (mut card, mut pinned) = (vec![], vec![]);
        for p in self.pins.snapshot() {
            let place = p["place"].as_str().unwrap_or("");
            if !matches!(place, "card" | "image") || p["scope"] != "image" {
                continue;
            }
            let val = if p["file"] == "dat:DETECT_INFO" {
                rec_value(&p, &det, rec, &res, place == "card")
            } else {
                xml::match_values(&pairs, p["key"].as_str().unwrap_or("")).join(" ")
            };
            let num = if p["file"] == "dat:DETECT_INFO" { rec.and_then(|r| lot::pin_num(&res, &p, Some((&det, r)))) } else { None };
            let item = json!({"id": p["id"], "label": p["label"], "value": val, "num": num});
            if place == "card" {
                card.push(item)
            } else {
                pinned.push(item)
            }
        }
        let (w, h, bits) = job.with(&self.images).image_head(g, stem, name);
        let head = di.map(|i| self.card_of(&res, &det, i, &[]));
        Ok(Reply::json(&json!({"width": w, "height": h, "bits": bits, "detect_index": di, "head": head, "detect": fields,
            "xml": xmls.iter().map(|(n, p)| json!({"name": n, "items": p.iter().map(|(k, v)| json!([k, v, ""])).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "card": card, "pinned": pinned, "map_final": m.fin, "map_info": m.info})))
    }

    fn map(&self, a: &Args) -> R {
        let (lot, g) = (a.req("lot")?, safe_part(a.req("g")?)?);
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        let pins = self.pins.snapshot();
        let pin = |pl: &str| pins.iter().find(|p| p["place"] == pl).cloned();
        if det.records.is_empty() {
            return Ok(Reply::json(
                &json!({"ok": false, "msg": det.error.clone().unwrap_or_else(|| "DETECT_INFO なし".into()), "points": []}),
            ));
        }
        let (Some(px), Some(py)) = (pin("mapx"), pin("mapy")) else {
            return Ok(Reply::json(&json!({"ok": false, "msg": "MAP X/Y に DETECT_INFO の項目を設定してください", "points": []})));
        };
        if px["file"] != "dat:DETECT_INFO" || py["file"] != "dat:DETECT_INFO" {
            return Ok(Reply::json(&json!({"ok": false, "msg": "MAP X/Y に DETECT_INFO の項目を設定してください", "points": []})));
        }
        let m = self.image_map(lot, g)?;
        let rev = m.rev();
        let (kx, ky) = (px["key"].as_str().unwrap_or(""), py["key"].as_str().unwrap_or(""));
        let (sx, sy) = (px["scale"].as_f64(), py["scale"].as_f64());
        let dflt = |r: &crate::dat::Rec, k: &str| match det.col(k) {
            Some(i) => r.vals[i].to_json(),
            None => json!(0),
        };
        let mut pts = vec![];
        for (i, r) in det.records.iter().enumerate() {
            if det.get(r, "type").map(|t| t.int() != Some(1)).unwrap_or(false) {
                continue;
            }
            let (Some(x), Some(y)) =
                (lot::to_num(rec_get(&res, &det, r, kx).as_ref(), sx), lot::to_num(rec_get(&res, &det, r, ky).as_ref(), sy))
            else {
                continue;
            };
            pts.push(json!([
                round_to(x, 3),
                round_to(y, 4),
                dflt(r, "group"),
                dflt(r, "kindID"),
                rev.get(&i),
                det.get(r, "detectNo").map(V::to_json),
                i
            ]));
            if pts.len() >= MAP_POINTS {
                break;
            }
        }
        let insp = res.dat("INSP_INFO");
        let len_m = insp.first().and_then(|r| lot::to_num(insp.get(r, "insp_end_y"), Some(0.001)));
        let mut bands = vec![];
        if matches!(kx, "@os_x" | "x_mm") && ky == "y_mm" {
            let types = self.cfg.ints("overload_types");
            let kids = self.cfg.ints("overload_kind_ids");
            let (types, kids) = (if types.is_empty() { vec![2] } else { types }, if kids.is_empty() { vec![1100] } else { kids });
            let sc = sy.filter(|s| *s != 0.0).unwrap_or(1.0);
            for r in &det.records {
                if !lot::is_overload(&det, r, &types, &kids, &Default::default()) {
                    continue;
                }
                let Some(xc) = lot::to_num(rec_get(&res, &det, r, kx).as_ref(), None) else { continue };
                let Some(y) = det.get(r, "y_mm").and_then(V::num) else { continue };
                let w = det.get(r, "width_mm").and_then(V::num).unwrap_or(0.0);
                let ln = det.get(r, "length_mm").and_then(V::num).unwrap_or(0.0);
                bands.push(json!([
                    round_to(xc - w / 2.0, 1),
                    round_to(xc + w / 2.0, 1),
                    round_to(y * sc, 4),
                    round_to(ln * sc, 4),
                    dflt(r, "group")
                ]));
                if bands.len() >= 20000 {
                    break;
                }
            }
        }
        Ok(Reply::json(
            &json!({"ok": true, "points": pts, "bands": bands, "sides": res.sides_json(), "kinds": res.kinds_json(), "final": m.fin,
            "labels": {"mapx": px["label"], "mapy": py["label"]}, "len_m": len_m}),
        ))
    }

    fn pairs(&self, a: &Args) -> R {
        let lot = a.req("lot")?;
        let g = safe_part(a.get("g").unwrap_or("img"))?;
        let tol = a.get("tol").map(|t| pyfloat(t).map(|x| x.max(0.0)).unwrap_or(5.0)).unwrap_or(5.0);
        let maxdy = a.get("maxdy").filter(|s| !s.is_empty()).and_then(pyfloat);
        let mirror = a.get("mirror") == Some("1");
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        if det.records.is_empty() {
            return Ok(Reply::json(
                &json!({"ok": false, "msg": det.error.clone().unwrap_or_else(|| "DETECT_INFO なし".into()), "defects": [], "pairs": []}),
            ));
        }
        let m = self.image_map(lot, g)?;
        let mut v = analysis::pairs(&res, &m.rev(), tol, maxdy, mirror);
        v["final"] = json!(m.fin);
        Ok(Reply::json(&v))
    }

    fn pitch(&self, a: &Args) -> R {
        let lot = a.req("lot")?;
        let g = safe_part(a.get("g").unwrap_or("img"))?;
        let num = |k: &str, d: f64, lo: f64| match a.get(k) {
            None | Some("") => d,
            Some(v) => pyfloat(v).map(|x| x.max(lo)).unwrap_or(d),
        };
        let pmax = match a.get("pmax") {
            None | Some("") => None,
            Some(v) => pyfloat(v).map(|x| x.max(0.0)),
        };
        let c = PitchCond {
            tol: num("tol", 5.0, 0.0),
            ytol: num("ytol", 0.03, 0.0),
            min_n: num("n", 3.0, 1.0) as usize,
            pmin: num("pmin", 0.1, 0.0),
            pmax,
            skip: num("skip", 0.0, 0.0).min(3.0) as usize,
        };
        let res = self.lotres(lot)?;
        let det = res.dat("DETECT_INFO");
        if det.records.is_empty() {
            return Ok(Reply::json(
                &json!({"ok": false, "msg": det.error.clone().unwrap_or_else(|| "DETECT_INFO なし".into()), "chains": []}),
            ));
        }
        let m = self.image_map(lot, g)?;
        let mut v = analysis::pitch(&res, &m.rev(), c);
        v["final"] = json!(m.fin);
        Ok(Reply::json(&v))
    }

    fn image(&self, a: &Args, thumb: bool) -> R {
        let (lot, g, stem, name) = (a.req("lot")?, safe_part(a.req("g")?)?, safe_part(a.req("cab")?)?, safe_part(a.req("name")?)?);
        let job = self.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
        let jr = job.with(&self.images);
        let r = if thumb { jr.thumb(g, stem, name) } else { jr.original(g, stem, name) };
        match r {
            Ok((ctype, body)) => Ok(Reply::bytes(&ctype, body, "max-age=3600")),
            Err(e) => Err(Reply::error(404, &e)),
        }
    }

    /// 作業場所の片付け（量・日数を見て、使っていない古いロットから）。GET /api/housekeep は様子、POST は今すぐ片付ける。
    /// POST /api/housekeep/limit {maxMb, maxDays} は利用者の決まり（作業場所の housekeep.json）を書いて、すぐ片付ける。
    fn housekeep_api(&self, method: &str, b: &Value, path: &str) -> R {
        match (method, path) {
            ("GET", "/api/housekeep") => Ok(Reply::json(&self.images.housekeep_status())),
            ("POST", "/api/housekeep") => {
                let r = self.images.housekeep(true).map(|r| r.json()).unwrap_or(Value::Null);
                Ok(Reply::json(&json!({"report": r, "status": self.images.housekeep_status()})))
            }
            ("POST", "/api/housekeep/limit") => {
                let p = self.cfg.home.join(images::HOUSEKEEP_FILE);
                let mut v = writable(&p, images::HOUSEKEEP_WHAT)?.unwrap_or_else(|| json!({}));
                if let Some(mb) = b["maxMb"].as_u64() {
                    v["cache_max_mb"] = json!(mb.clamp(256, 1 << 20));
                }
                if let Some(d) = b["maxDays"].as_u64() {
                    v["cache_max_days"] = json!(d.min(3650));
                }
                crate::keep::save(&p, &v).map_err(|e| Reply::error(500, &e))?;
                let r = self.images.housekeep(true).map(|r| r.json()).unwrap_or(Value::Null);
                Ok(Reply::json(&json!({"report": r, "status": self.images.housekeep_status()})))
            }
            _ => Err(Reply::error(404, "not found")),
        }
    }

    /// 決まった間に片付ける糸を回す（窓が開いたときに呼ぶ）
    pub fn start_housekeeping(&self) {
        self.images.start_housekeeping();
    }
}

/// .dat の答え（先頭 n 件）。
pub fn dat_json(d: &Dat, n: usize) -> Value {
    json!({"name": d.name, "version": d.version, "error": d.error, "layout": d.layout, "dt_mode": d.dt_mode,
           "fields": d.fields.iter().map(|f| json!({"name": f.name, "label": f.label, "type": f.typ})).collect::<Vec<_>>(),
           "records": d.records.iter().take(n).map(|r| d.rec_json(r)).collect::<Vec<_>>(), "count": d.records.len()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_is_decoded() {
        assert_eq!(
            parse_query("a=1&path=%2Ftmp%2F%E3%81%82+b&e="),
            [("a", "1"), ("path", "/tmp/あ b"), ("e", "")].map(|(a, b)| (a.to_string(), b.to_string()))
        );
        assert_eq!(unquote("100%"), "100%");
        assert_eq!(unquote("%zz"), "%zz");
        assert_eq!(pyfloat(" 5 "), Some(5.0));
        assert!(pyfloat("x").is_none());
    }
}
