//! データ元: 読み込むデータの登録（名前・扱い〈品質・実績〉・場所・列）。作りは LotScope の「データ元」に倣う。
//!
//! - 場所は 2 通り。1 つのファイル（.parquet・.sqlite3 など）か、フォルダ＋ファイル名の決まり（例: `実績_*`。`*` の所が設備の名前）。
//!   設備ごとに分かれた数十のファイルも、決まり 1 つで登録できる。拡張子を書かなければ読める形の全部に当たり、
//!   同じ設備に両方の形があれば Parquet を採る（主力の形）
//! - 扱い: 品質 … 「品質異常」の一覧に出す・実績 … 「作業実績」の一覧に出し、ロットごとの設備の横断履歴（history.rs）の元にする
//! - 列（ロット番号と突き合わせの列・設備・作業開始・作業終了）は空なら中身から見分ける。設備の並びは「まとまり」（工程など）に束ねる: 決めた書き方（* ?）に
//!   当たる物 → 名前の頭の字が同じ物どうし → その他
//! - 決めた物は作業場所の `sources.json`。無ければ共有の `sources.json`（開発者が決めた全 PC の初期値）、それも無ければ組み込みの既定

use crate::keep::{self, By};
use crate::masters::{norm, patterns, strip, wild_match};
use crate::pyfmt::natcmp;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const FILE: &str = "sources.json";
const WHAT: &str = "データ元の設定";
/// 登録できる数の上限
const MAX: usize = 40;
/// 読める形（拡張子）。前の物ほど先に採る
pub const EXTS: [&str; 5] = ["parquet", "sqlite3", "sqlite", "db", "db3"];
/// 品質の既定の元の鍵（1 つだけだった頃の `quality` の設定を引き継ぐ。表ごとの覚えの名前もそのまま使える）
pub const QUALITY: &str = "quality";
/// まとまりに入らない設備の置き場
pub const REST: &str = "その他";

/// データの扱い。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    Quality,
    Work,
}

impl Role {
    pub fn of(s: &str) -> Role {
        if s == "work" {
            Role::Work
        } else {
            Role::Quality
        }
    }
    /// Parquet を SQL の表にするときの表の名前（どの設備のファイルも同じ名前にそろえ、表示列・条件の覚えを設備どうしで分け合う）
    pub fn table(self) -> &'static str {
        match self {
            Role::Quality => "品質",
            Role::Work => "実績",
        }
    }
}

/// 設備のまとまり（工程など）。equips は設備の名前の書き方（* ?。「、」「,」で並べる）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    #[serde(default)]
    pub equips: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub key: String,
    pub name: String,
    pub role: Role,
    /// ファイルか、フォルダ（pattern があるとき）
    pub place: String,
    /// ファイル名の決まり（* が設備の名前。空なら place が 1 つのファイル）
    pub pattern: String,
    /// 列と表（空なら見分ける）
    pub table: String,
    pub lot: String,
    pub equip: String,
    pub start: String,
    pub end: String,
    /// ロット番号のほかに突き合わせる列（history::MATCH。検査番号・材質・調質）
    pub insp_no: String,
    pub material: String,
    pub temper: String,
    /// ロット番号の先頭の何文字で突き合わせるか（0 は全部。枝番の違いを同じロットと見るとき）
    pub lot_chars: usize,
    pub groups: Vec<Group>,
    pub refresh_seconds: f64,
    pub stale_hours: f64,
}

impl Default for Source {
    fn default() -> Self {
        Source {
            key: String::new(),
            name: String::new(),
            role: Role::Quality,
            place: String::new(),
            pattern: String::new(),
            table: String::new(),
            lot: String::new(),
            equip: String::new(),
            start: String::new(),
            end: String::new(),
            insp_no: String::new(),
            material: String::new(),
            temper: String::new(),
            lot_chars: 0,
            groups: vec![],
            refresh_seconds: 60.,
            stale_hours: 36.,
        }
    }
}

/// 元の 1 ファイル（フォルダなら設備ごと）。
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// 設備の名前（1 つのファイルの元では、元の名前）
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: Option<u64>,
}

/// 道の字をそろえる（エクスプローラーの「パスのコピー」の " " を外す）
fn unquote(s: &str) -> String {
    strip(strip(s).trim_matches('"')).to_string()
}

impl Source {
    pub fn folder(&self) -> bool {
        !self.pattern.is_empty()
    }

    fn tidy(mut self) -> Source {
        self.place = unquote(&self.place);
        for s in [&mut self.key, &mut self.name, &mut self.pattern, &mut self.table] {
            *s = strip(s).to_string();
        }
        self.groups.retain(|g| !strip(&g.name).is_empty() || !strip(&g.equips).is_empty());
        self.lot_chars = self.lot_chars.min(40);
        self
    }

    /// 登録として足りない所（無ければ None）
    fn wrong(&self) -> Option<String> {
        let who = if self.name.is_empty() { "名前の無いデータ元".into() } else { format!("「{}」", self.name) };
        if self.name.is_empty() {
            return Some("データ元の名前を入れてください".into());
        }
        if self.folder() {
            return split_pattern(&self.pattern).err().map(|e| format!("{who}: {e}"));
        }
        None
    }

    /// ロット番号のほかに突き合わせる列（history::MATCH の順）
    pub fn marks(&self) -> [&str; 3] {
        [&self.insp_no, &self.material, &self.temper]
    }

    /// 確かめる間（秒）
    pub fn interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f64(self.refresh_seconds.clamp(10., 86_400.))
    }
}

/// 工程のまとまりの既定（通る順。利用者が決めた分け方）。並びに無い設備は、頭の字が同じ物どうしか「その他」に入る
pub const GROUPS: [(&str, &str); 8] = [
    ("鋳造", "CAS、SCA、SSW"),
    ("熱延", "HOT、2HI、PSW、ST2、TUP、TUR"),
    ("冷延", "L-1、L-2、L-3"),
    ("仕上", "TLV、LS3、LS4、FS4、ANF、ANI、CAF、CAI、CAL、DL2"),
    ("焼入梱包", "AIM、KEN、LL7、QF、TUK、TUL、VC"),
    ("外注", "GCO、GCT、GFS、GPA、GSS、GVC"),
    ("撤去済み", "CL、FS3"),
    ("稼働停止中", "NS1、CTL、CTS、RSW"),
];

pub fn default_groups() -> Vec<Group> {
    GROUPS.iter().map(|(n, e)| Group { name: n.to_string(), equips: e.to_string() }).collect()
}

/// 組み込みの既定（LotScope の lot_list・work_log と同じ場所）。品質は `quality` の設定を引き継ぐ
pub fn defaults(quality: &Value) -> Vec<Source> {
    let s = |k: &str| quality[k].as_str().unwrap_or("").to_string();
    let n = |k: &str, d: f64| quality[k].as_f64().unwrap_or(d);
    vec![
        Source {
            key: QUALITY.into(),
            name: "品質データ".into(),
            place: unquote(&s("source")),
            table: s("table"),
            refresh_seconds: n("refresh_seconds", 60.),
            stale_hours: n("stale_hours", 36.),
            ..Default::default()
        },
        Source {
            key: "work".into(),
            name: "作業実績".into(),
            role: Role::Work,
            place: s("work_folder"),
            pattern: "実績_*".into(),
            groups: default_groups(),
            ..Default::default()
        },
    ]
}

/// JSON（並び）→ 登録。鍵の無い物には付け、重なる鍵は後の物を外す
pub fn parse(v: &Value) -> Result<Vec<Source>, String> {
    let list: Vec<Source> = serde_json::from_value(v.clone()).map_err(|e| format!("データ元の設定が読めません: {e}"))?;
    let mut out: Vec<Source> = vec![];
    for mut s in list.into_iter().map(Source::tidy) {
        if s.key.is_empty() {
            s.key = (1..).map(|i| format!("src{i}")).find(|k| !out.iter().any(|o| &o.key == k)).unwrap_or_default();
        }
        if !out.iter().any(|o| o.key == s.key) {
            out.push(s);
        }
    }
    out.truncate(MAX);
    Ok(out)
}

/// 保存する前の確かめ（足りない所があれば、その訳）
pub fn check(list: &[Source]) -> Result<(), String> {
    list.iter().find_map(Source::wrong).map_or(Ok(()), Err)
}

/// 決めた物を読む: 作業場所 → 共有 → None（組み込みの既定）。
/// 2 つめは、確かに決まったか（false: 共有に届かず、初期値があるか分からない。後でまた見る）
pub fn load(home: &Path, shared: Option<&Path>) -> (Option<Vec<Source>>, bool) {
    let ok = |v: &Value| parse(&v["sources"]).map(|_| ());
    let mine = keep::load(&home.join(FILE), WHAT, By::App, ok).value;
    match mine.and_then(|v| parse(&v["sources"]).ok()) {
        Some(l) => (Some(l), true),
        None => (self::shared(shared), shared.is_some_and(keep::reachable)),
    }
}

/// 全 PC の初期値（共有の置き場。無ければ None）
pub fn shared(dir: Option<&Path>) -> Option<Vec<Source>> {
    parse(&keep::read_json(&dir?.join(FILE))?["sources"]).ok()
}

pub fn save(dir: &Path, list: &[Source]) -> Result<(), String> {
    keep::save(&dir.join(FILE), &json!({ "sources": list }))
}

// ------------------------------------------------------------------ フォルダの中の設備

/// ファイル名の決まり → (* の前, * の後ろ)
fn split_pattern(p: &str) -> Result<(&str, &str), String> {
    match p.matches('*').count() {
        1 => Ok(p.split_once('*').unwrap_or((p, ""))),
        _ => Err(format!("ファイル名の決まり「{p}」には、設備の名前の所に * をちょうど 1 つ書いてください（例: 実績_*）")),
    }
}

fn ext_rank(ext: &str) -> Option<usize> {
    EXTS.iter().position(|x| x.eq_ignore_ascii_case(ext))
}

/// ファイル名が決まりに当たれば (設備の名前, 形の順)。大文字・小文字は区別しない
fn match_name(name: &str, head: &str, tail: &str) -> Option<(String, usize)> {
    // 書き手の作業用のファイル（隠し・.pending_・.incoming・-journal など）は見ない
    if name.starts_with('.') || name.starts_with('~') || name.to_lowercase().contains(".pending_") {
        return None;
    }
    let (stem, ext) = name.rsplit_once('.')?;
    let rank = ext_rank(ext)?;
    let has_ext = tail.rsplit_once('.').is_some_and(|(_, e)| ext_rank(e).is_some());
    let cs: Vec<char> = if has_ext { name } else { stem }.chars().collect();
    let same = |a: &[char], b: &str| a.iter().flat_map(|c| c.to_lowercase()).eq(b.chars().flat_map(char::to_lowercase));
    let (h, t) = (head.chars().count(), tail.chars().count());
    if cs.len() <= h + t || !same(&cs[..h], head) || !same(&cs[cs.len() - t..], tail) {
        return None;
    }
    let mid: String = cs[h..cs.len() - t].iter().collect();
    Some((strip(&mid).to_string(), rank)).filter(|m| !m.0.is_empty())
}

/// フォルダを見た結果
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    pub parts: Vec<Part>,
    /// 読める形なのに、決まりに当たらなかったファイル
    pub others: Vec<String>,
    /// 途中で届かなくなったなどで、見落としがあるかもしれない（無くなったファイルの片付けをしない）
    pub cut: bool,
}

/// 無い・ファイルでないなら Ok(None)。Err: 様子を見られない（届かないなど）
fn part_of(name: String, path: &Path) -> std::io::Result<Option<Part>> {
    let m = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m,
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => return Ok(None),
    };
    let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
    Ok(Some(Part { name, path: path.to_string_lossy().into_owned(), size: m.len(), modified: at }))
}

/// 元のファイルを並べる（設備の名前の順）
pub fn scan(s: &Source) -> Result<Scan, String> {
    if s.place.is_empty() {
        return Err("場所が決まっていません".into());
    }
    if !s.folder() {
        return part_of(s.name.clone(), Path::new(&s.place))
            .ok()
            .flatten()
            .map(|p| Scan { parts: vec![p], ..Default::default() })
            .ok_or_else(|| format!("元ファイルに届きません: {}", s.place));
    }
    let (head, tail) = split_pattern(&s.pattern)?;
    let rd = std::fs::read_dir(&s.place).map_err(|e| {
        let why = e.to_string();
        format!("フォルダに届きません: {}（{}）", s.place, why.split(" (os error").next().unwrap_or(&why))
    })?;
    let mut out = Scan::default();
    let mut found: Vec<(String, usize, PathBuf)> = vec![];
    for e in rd {
        let Ok(e) = e else {
            out.cut = true;
            continue;
        };
        let name = e.file_name().to_string_lossy().into_owned();
        match match_name(&name, head, tail) {
            Some((eq, rank)) => found.push((eq, rank, e.path())),
            None if name.rsplit_once('.').is_some_and(|x| ext_rank(x.1).is_some()) => out.others.push(name),
            None => {}
        }
    }
    found.sort_by(|a, b| natcmp(&norm(&a.0), &norm(&b.0)).then(a.1.cmp(&b.1)));
    found.dedup_by(|b, a| norm(&a.0) == norm(&b.0));
    for (eq, _, p) in found {
        match part_of(eq, &p) {
            Ok(got) => out.parts.extend(got),
            Err(_) => out.cut = true,
        }
    }
    out.others.sort();
    Ok(out)
}

// ------------------------------------------------------------------ まとまり（工程など）

/// 設備の名前の頭（最初の数字の前。「CR12」→「CR」・「L-1」→「L」・「№4CCL」→「№」）
fn head_of(name: &str) -> String {
    let n = norm(name);
    let cut: String = n.chars().take_while(|c| !c.is_ascii_digit()).collect();
    if cut.chars().count() == n.chars().count() {
        return String::new();
    }
    cut.trim_end_matches(['-', '_', '(', '#']).to_string()
}

/// 設備の並び → まとまりごとの設備（決めた書き方 → 頭の字が同じ物 → その他。空のまとまりは出さない）
pub fn grouped(names: &[String], rules: &[Group]) -> Vec<(String, Vec<String>)> {
    // 同じ名前のまとまり（実績の元が 2 つあるときなど）は、1 つに束ねる
    let mut out: Vec<(String, Vec<String>)> = vec![];
    let to: Vec<usize> = rules
        .iter()
        .map(|g| {
            let name = strip(&g.name);
            out.iter().position(|o| o.0 == name).unwrap_or_else(|| {
                out.push((name.to_string(), vec![]));
                out.len() - 1
            })
        })
        .collect();
    let pats: Vec<Vec<Vec<char>>> =
        rules.iter().map(|g| patterns(Some(&json!(g.equips))).iter().map(|p| p.chars().collect()).collect()).collect();
    let mut left: Vec<&String> = vec![];
    // まとまりの中は、書いた順（同じ書き方に当たる物どうしは、渡された順）
    let mut at: Vec<(usize, usize, &String)> = vec![];
    for n in names {
        let key: Vec<char> = norm(n).chars().collect();
        let hit = pats.iter().enumerate().find_map(|(i, ps)| Some((i, ps.iter().position(|p| wild_match(p, &key))?)));
        match hit {
            Some((i, k)) => at.push((i, k, n)),
            None => left.push(n),
        }
    }
    at.sort_by_key(|x| (x.0, x.1));
    at.into_iter().for_each(|(i, _, n)| out[to[i]].1.push(n.clone()));
    let mut rest = vec![];
    for n in &left {
        let h = head_of(n);
        let label = format!("{h} 系");
        if h.is_empty() || left.iter().filter(|m| head_of(m) == h).count() < 2 {
            rest.push((*n).clone());
        } else if let Some(g) = out.iter_mut().find(|g| g.0 == label) {
            g.1.push((*n).clone());
        } else {
            out.push((label, vec![(*n).clone()]));
        }
    }
    if !rest.is_empty() {
        out.push((REST.into(), rest));
    }
    out.retain(|g| !g.1.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_star_is_the_machine() {
        let m = |n: &str, p: &str| {
            let (h, t) = split_pattern(p).unwrap();
            match_name(n, h, t).map(|x| x.0)
        };
        assert_eq!(m("実績_CR1.parquet", "実績_*").as_deref(), Some("CR1"));
        assert_eq!(m("実績_CR1.SQLITE3", "実績_*").as_deref(), Some("CR1"));
        assert_eq!(m("実績_CR1.parquet", "実績_*.sqlite3"), None, "拡張子を書けば、その形だけ");
        assert_eq!(m("CR1_2026.parquet", "*_2026").as_deref(), Some("CR1"));
        assert_eq!(m("実績_.parquet", "実績_*"), None);
        assert_eq!(m("実績_CR1.xlsx", "実績_*"), None);
        assert_eq!(m(".実績_CR1.parquet.incoming", "実績_*"), None);
        assert!(split_pattern("実績").is_err());
        assert!(split_pattern("*_*").is_err());
    }

    #[test]
    fn parquet_comes_first_when_both_forms_exist() {
        let d = std::env::temp_dir().join(format!("dt-src-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["実績_CR10.parquet", "実績_CR2.sqlite3", "実績_CR2.parquet", "実績_L-1.db", "台帳.sqlite3", "読んで.txt"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        let s = Source { place: d.to_string_lossy().into(), pattern: "実績_*".into(), ..Default::default() };
        let got = scan(&s).unwrap();
        assert_eq!(got.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["CR2", "CR10", "L-1"]);
        assert!(got.parts[0].path.ends_with("実績_CR2.parquet"));
        assert_eq!(got.others, ["台帳.sqlite3"]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_default_groups_hold_every_machine_in_the_order_of_the_plant() {
        let all: Vec<String> = GROUPS.iter().flat_map(|g| g.1.split('、')).map(String::from).collect();
        let mut shuffled = all.clone();
        shuffled.sort();
        shuffled.dedup();
        assert_eq!((all.len(), shuffled.len()), (41, 41), "同じ設備が 2 つのまとまりに入っていない");
        let got = grouped(&shuffled, &default_groups());
        assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), GROUPS.map(|g| g.0));
        assert_eq!(got.into_iter().flat_map(|g| g.1).collect::<Vec<_>>(), all, "書いた順に並ぶ");
        assert_eq!(defaults(&json!({}))[1].groups.len(), 8);
        // 知らない設備も落とさない
        assert_eq!(grouped(&names(&["CAS", "NEW"]), &default_groups()).last().unwrap().1, ["NEW"]);
    }

    #[test]
    fn machines_fall_into_groups() {
        let eq = names(&["CR1", "CR2", "L-1", "L-2", "HOT", "LS3", "CAL", "AP3"]);
        let g = grouped(&eq, &[]);
        assert_eq!(
            g,
            [
                ("CR 系".to_string(), names(&["CR1", "CR2"])),
                ("L 系".into(), names(&["L-1", "L-2"])),
                (REST.into(), names(&["HOT", "LS3", "CAL", "AP3"]))
            ]
        );
        let rules = [Group { name: "焼鈍".into(), equips: "CAL、AP*".into() }, Group { name: "空".into(), equips: "ZZ".into() }];
        let g = grouped(&eq, &rules);
        assert_eq!(g[0], ("焼鈍".to_string(), names(&["CAL", "AP3"])));
        let turned = [Group { name: "焼鈍".into(), equips: "AP*、CAL".into() }];
        assert_eq!(grouped(&eq, &turned)[0].1, names(&["AP3", "CAL"]), "まとまりの中は、書いた順");
        let twice = [Group { name: "焼鈍".into(), equips: "CAL".into() }, Group { name: "焼鈍".into(), equips: "AP*".into() }];
        assert_eq!(grouped(&eq, &twice)[0], ("焼鈍".to_string(), names(&["CAL", "AP3"])), "同じ名前は 1 つに束ねる");
        assert!(g.iter().all(|x| x.0 != "空"));
        assert_eq!(g.iter().map(|x| x.1.len()).sum::<usize>(), eq.len(), "どの設備も 1 つのまとまりに入る");
    }

    #[test]
    fn keys_are_given_and_do_not_repeat() {
        let l = parse(&json!([{"name": "A", "place": "\"C:\\x.parquet\""}, {"name": "B", "role": "work"}, {"key": "src1", "name": "C"}]))
            .unwrap();
        assert_eq!(l.iter().map(|s| (s.key.as_str(), s.role)).collect::<Vec<_>>(), [("src1", Role::Quality), ("src2", Role::Work)]);
        assert_eq!(l[0].place, r"C:\x.parquet");
        assert!(check(&[Source { name: "A".into(), pattern: "x".into(), ..Default::default() }]).is_err());
    }
}
