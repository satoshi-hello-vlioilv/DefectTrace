//! 一致率の問い合わせ（POST /api/likeness）: 組と列を受け取り、要る画像だけを読んで控えを作り、比べて返す。
//! 控えはロット・まとまりごとに覚える（幅差などの条件を動かしても、画像は読み直さない）。

use super::view::{cut, laid, Cut};
use super::{burst, chain, compare, look, scene, Flip, Look, Ruler, Shot};
use crate::app::{App, Args, Reply};
use crate::dat::{Dat, V};
use crate::guard::Hold;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// ロット 1 つ分の控え（画像 "塊/名前" → 控え。見分けられない画像は None）。
type Shelf = HashMap<String, Option<Arc<Look>>>;

/// 覚えている控え（新しい物が後ろ。ロットとまとまりごと。読めなかった画像は覚えず、次に聞かれたときに読み直す）。
#[derive(Default)]
pub struct Looks(Mutex<Vec<((String, String), Shelf)>>);

/// 覚えておくロットの数。
const KEEP: usize = 3;

impl Looks {
    /// keys の控え（無い物は画像を読んで作る）。
    fn get(&self, app: &App, lot: &str, g: &str, keys: &[&str]) -> Result<Shelf, Reply> {
        let ck = (lot.to_string(), g.to_string());
        let mut have: Shelf = HashMap::new();
        if let Some((_, s)) = self.0.hold().iter().find(|(k, _)| *k == ck) {
            have.extend(keys.iter().filter_map(|k| Some((k.to_string(), s.get(*k)?.clone()))));
        }
        let todo: Vec<&str> = keys.iter().copied().filter(|k| !have.contains_key(*k)).collect();
        if !todo.is_empty() {
            let job = app.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
            let made = job.with(&app.images).each(g, &todo, look);
            let made: Shelf = todo.iter().zip(made).filter_map(|(k, l)| Some((k.to_string(), l?.map(Arc::new)))).collect();
            let mut m = self.0.hold();
            let mut s = m.iter().position(|(k, _)| *k == ck).map(|i| m.remove(i).1).unwrap_or_default();
            s.extend(made.iter().map(|(k, l)| (k.clone(), l.clone())));
            m.push((ck, s));
            if m.len() > KEEP {
                m.remove(0);
            }
            have.extend(made);
        }
        Ok(have)
    }

    /// 読んである控えの全部
    fn all(&self, lot: &str, g: &str) -> Shelf {
        self.0.hold().iter().find(|(k, _)| k.0 == lot && k.1 == g).map(|(_, s)| s.clone()).unwrap_or_default()
    }
}

/// 0〜100 の整数（％）。
fn pct(v: f64) -> Value {
    json!((v * 100.0).round() as i64)
}

/// POST /api/likeness {lot, g, pairs?: [[表, 裏], …], chains?: [[欠陥, …], …]}（欠陥は DETECT_INFO の番号）
/// → {ok, pairs: [[一致率, 形, 大きさ, 濃さ, 向き, 表, 裏] | null, …], chains: [{"total": 一致率 | null, "members": [一致率 | null, …]}, …]}（％）。
/// one: true なら、組の欠陥が続けて何枚にも写っていれば、いちばん近い 2 枚どうしで比べる（後ろの 表・裏 は、比べた 2 枚の欠陥の番号）。
/// null は比べられない物（画像が無い・欠陥が周りと見分けられない）
pub fn api(app: &App, b: &Value) -> Result<Reply, Reply> {
    let lot = b["lot"].as_str().ok_or_else(|| Reply::error(400, "lot がありません"))?;
    let g = crate::app::safe_part(b["g"].as_str().unwrap_or("img"))?;
    let lists = |k: &str| -> Vec<Vec<usize>> {
        let ints = |l: &Value| l.as_array().into_iter().flatten().filter_map(|i| i.as_u64().map(|i| i as usize)).collect();
        b[k].as_array().into_iter().flatten().map(ints).collect()
    };
    let (pairs, chains) = (lists("pairs"), lists("chains"));
    let rev = app.image_map(lot, g)?.rev();
    let joined = if b["one"] == true { bursts(app, lot, g)? } else { Default::default() };
    let mates: HashMap<usize, &Group> = joined.iter().map(|v| (v[0], v)).collect();
    let frames = |i: &usize| mates.get(i).map_or_else(|| vec![*i], |v| v.to_vec());
    let ids: BTreeSet<usize> = pairs.iter().flatten().flat_map(frames).chain(chains.iter().flatten().copied()).collect();
    let mut keys: Vec<&str> = ids.iter().filter_map(|i| rev.get(i).map(String::as_str)).collect();
    keys.sort_unstable();
    keys.dedup();
    let looks = app.looks.get(app, lot, g, &keys)?;
    let det = app.lotres(lot)?.dat("DETECT_INFO");
    let seen = |i: usize| looks.get(rev.get(&i)?)?.as_deref();
    let rulers = Rulers::new(&det, ids.iter().filter_map(|&i| Some((i, seen(i)?))));
    let shots: HashMap<usize, Shot> = ids.iter().filter_map(|&i| Some((i, rulers.shot(i, seen(i)?)))).collect();
    let shot = |i: &usize| shots.get(i);
    let pairs: Vec<Value> = pairs
        .iter()
        .map(|p| {
            let [a, b] = [0, 1].map(|k| p.get(k).map(frames).unwrap_or_default());
            let all = a.iter().flat_map(|i| b.iter().map(move |j| (i, j)));
            let best =
                all.filter_map(|(i, j)| Some((compare(shot(i)?, shot(j)?, true), i, j))).max_by(|x, y| x.0.total.total_cmp(&y.0.total));
            best.map_or(Value::Null, |(m, i, j)| json!([pct(m.total), pct(m.shape), pct(m.size), pct(m.dark), m.flip, i, j]))
        })
        .collect();
    let chains: Vec<Value> = chains
        .iter()
        .map(|c| {
            let v = chain(&c.iter().map(shot).collect::<Vec<_>>());
            let ok: Vec<f64> = v.iter().flatten().copied().collect();
            let total = if ok.is_empty() { Value::Null } else { pct(ok.iter().sum::<f64>() / ok.len() as f64) };
            json!({"total": total, "members": v.iter().map(|x| x.map_or(Value::Null, pct)).collect::<Vec<_>>()})
        })
        .collect();
    Ok(Reply::json(&json!({"ok": true, "pairs": pairs, "chains": chains})))
}

/// 1 つの欠陥が続けて何枚にも写った物（連写）の組（欠陥の番号。代表が先頭）。
pub type Group = Vec<usize>;

/// 覚えている 1 つ（ロットとまとまり・連写の組）。
type Kept = ((String, String), Arc<Vec<Group>>);

/// 覚えている連写の組（新しい物が後ろ。ロットとまとまりごと）。
#[derive(Default)]
pub struct Joined {
    kept: Mutex<Vec<Kept>>,
    /// 調べるのは 1 度に 1 つ（一覧・転写・ピッチが同時に聞くので、後の物は先の答えを待つ）
    turn: Mutex<()>,
}

/// 調べる画像の上限（密に出たロットでも待たせない。超えた分は、まとめずに 1 件ずつ数える）。
const MOST: usize = 4000;

/// ロットの連写の組。近くに同じ面の欠陥がある画像だけを読む。1 度調べたら覚える
pub fn bursts(app: &App, lot: &str, g: &str) -> Result<Arc<Vec<Group>>, Reply> {
    let ck = (lot.to_string(), g.to_string());
    let known = || app.joined.kept.hold().iter().find(|(k, _)| *k == ck).map(|(_, v)| v.clone());
    if let Some(v) = known() {
        return Ok(v);
    }
    let _turn = app.joined.turn.hold();
    if let Some(v) = known() {
        return Ok(v);
    }
    let map = app.image_map(lot, g)?;
    let (rev, det) = (map.rev(), app.lotres(lot)?.dat("DETECT_INFO"));
    // 面ごとに、長さ方向の順へ。画像のある物だけ
    let rule = burst::Rule::new(&app.cfg.v["duplicate_shots"]);
    let mut faces = BTreeMap::<i64, Vec<(usize, burst::Spot)>>::new();
    for &i in rev.keys() {
        faces
            .entry(face(&det, i))
            .or_default()
            .push((i, burst::Spot { at: (num(&det, i, "x_mm"), num(&det, i, "y_mm")), size: mm(&det, i) }));
    }
    let mut out: Vec<Group> = vec![];
    for items in faces.values_mut() {
        items.sort_by(|a, b| a.1.at.1.total_cmp(&b.1.at.1).then(a.0.cmp(&b.0)));
        let mut close = BTreeSet::new();
        for i in 0..items.len() {
            let before = close.len();
            close.extend(burst::near(items, i, &rule, |x| x.1));
            if close.len() > before || close.contains(&i) {
                close.insert(i);
            }
        }
        if close.is_empty() {
            continue;
        }
        let close: Vec<_> = close.into_iter().take(MOST).map(|k| items[k]).collect();
        let keys: Vec<&str> = close.iter().map(|(i, _)| rev[i].as_str()).collect();
        let job = app.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
        let seen: Vec<_> = job.with(&app.images).each(g, &keys, scene).into_iter().map(Option::flatten).collect();
        // 物差しは、大きすぎず切れてもいない欠陥から推し量る。近くに並ぶ物だけでは足りないことがあるので、ほかの画像も少し読む
        let step = items.len().div_ceil(24);
        let more: Vec<(usize, &str)> = items.iter().step_by(step).map(|x| (x.0, rev[&x.0].as_str())).collect();
        let looks = app.looks.get(app, lot, g, &more.iter().map(|x| x.1).collect::<Vec<_>>())?;
        let mine = close.iter().zip(&seen).filter_map(|(x, s)| Some((s.as_ref()?.0.as_ref()?, mm(&det, x.0))));
        let others = more.iter().filter_map(|(i, k)| Some((looks.get(*k)?.as_deref()?, mm(&det, *i))));
        let ruler = Ruler::new(mine.chain(others));
        let frames: Vec<burst::Frame> =
            (close.iter().zip(&seen)).map(|(x, s)| burst::Frame { spot: x.1, seen: s.as_ref(), per: ruler.mid() }).collect();
        out.extend(burst::groups(&frames, &rule).into_iter().map(|v| v.into_iter().map(|k| close[k].0).collect()));
    }
    let out = Arc::new(out);
    if map.fin {
        let mut m = app.joined.kept.hold();
        m.push((ck, out.clone()));
        if m.len() > KEEP {
            m.remove(0);
        }
    }
    Ok(out)
}

/// 面ごとの物差し（カメラの倍率は表と裏で違う）。
struct Rulers<'a> {
    det: &'a Dat,
    faces: BTreeMap<i64, Ruler>,
}

impl<'a> Rulers<'a> {
    fn new<'b>(det: &'a Dat, items: impl Iterator<Item = (usize, &'b Look)>) -> Rulers<'a> {
        let mut by = BTreeMap::<i64, Vec<_>>::new();
        for (i, l) in items {
            by.entry(face(det, i)).or_default().push((l, mm(det, i)));
        }
        Rulers { det, faces: by.into_iter().map(|(f, v)| (f, Ruler::new(v.into_iter()))).collect() }
    }

    fn shot<'b>(&self, i: usize, l: &'b Look) -> Shot<'b> {
        Shot::new(l, self.faces.get(&face(self.det, i)).map_or((0.0, 0.0), |r| r.per(l, mm(self.det, i))))
    }
}

fn num(det: &Dat, i: usize, k: &str) -> f64 {
    det.records.get(i).and_then(|r| det.get(r, k)).and_then(V::num).unwrap_or(0.0)
}

fn face(det: &Dat, i: usize) -> i64 {
    num(det, i, "group") as i64
}

/// 欠陥データの大きさ（幅・長さ mm。無ければ 0）
fn mm(det: &Dat, i: usize) -> (f64, f64) {
    (num(det, i, "width_mm"), num(det, i, "length_mm"))
}

/// 面の色（重ねた絵の表・裏）。
const INK: [[u8; 3]; 2] = [[200, 60, 40], [30, 90, 168]];

/// GET /api/likeness/img?lot&g&i&with&flip[&over=front|back] → 見比べる絵（JPEG）。
/// 欠陥 i を、相手 with と同じ縮尺・向き flip で切り出す。over（i の面）があれば、i の上に flip の向きの with を重ねた絵
pub(crate) fn picture(app: &App, a: &Args) -> Result<Reply, Reply> {
    let (lot, g) = (a.req("lot")?, crate::app::safe_part(a.get("g").unwrap_or("img"))?);
    let arg = |k: &str| a.get(k).and_then(|v| v.parse::<usize>().ok());
    let (Some(i), Some(w)) = (arg("i"), arg("with")) else { return Err(Reply::error(400, "i と with に欠陥の番号が要ります")) };
    let flip = arg("flip").unwrap_or(0) as Flip & 3;
    let none = || Reply::error(404, "比べられる画像がありません");
    let rev = app.image_map(lot, g)?.rev();
    let keys = [rev.get(&i).ok_or_else(none)?.as_str(), rev.get(&w).ok_or_else(none)?.as_str()];
    let looks = app.looks.get(app, lot, g, &keys)?;
    let job = app.images.job(Path::new(lot), true).map_err(|e| Reply::error(404, &e))?;
    let image = |k: &str| -> Option<crate::thumb::Raster> {
        let (stem, name) = k.split_once('/')?;
        crate::thumb::decode(&job.with(&app.images).original(g, stem, name).ok()?.1).ok()
    };
    let (ra, rb) = (image(keys[0]).ok_or_else(none)?, image(keys[1]).ok_or_else(none)?);
    let det = app.lotres(lot)?.dat("DETECT_INFO");
    // 物差しは、いま読んである同じロットの控えの全部から推し量る（一覧の答えと同じ縮尺になる）
    let shelf = app.looks.all(lot, g);
    let rulers = Rulers::new(&det, rev.iter().filter_map(|(i, k)| Some((*i, shelf.get(k)?.as_deref()?))));
    let shot = |i: usize, k: &str| -> Option<Shot> { Some(rulers.shot(i, looks.get(k)?.as_deref()?)) };
    let (sa, sb) = (shot(i, keys[0]).ok_or_else(none)?, shot(w, keys[1]).ok_or_else(none)?);
    let pic = match a.get("over") {
        None => cut(&Cut { image: &ra, shot: &sa, flip }, &Cut { image: &rb, shot: &sb, flip: 0 }),
        Some(face) => {
            let ink = if face == "back" { [INK[1], INK[0]] } else { INK };
            laid(&Cut { image: &ra, shot: &sa, flip: 0 }, &Cut { image: &rb, shot: &sb, flip }, ink)
        }
    };
    Ok(Reply::bytes("image/jpeg", crate::thumb::jpeg(&pic).map_err(|e| Reply::error(500, &e))?, "max-age=3600"))
}
