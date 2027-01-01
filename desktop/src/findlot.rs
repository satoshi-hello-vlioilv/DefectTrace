//! ロット番号から検査データのロットを引く（逆引き）。転写・ピッチ計算で LotDsp から引いたロットに、検査計のロットを結び付ける
//! （結び付けたロットの転写候補を、汚れ位置 A・B の入力の手助けに出す）。
//!
//! 検査データのロットのフォルダの名前は時刻（2026_10_25_22_03_53）で、ロット番号は中の条件の XML（cond/COND*.xml の
//! roll_info のコメント 0。一覧の「ロットNo」と同じ値）にしか無い。だから設備の置き場の下のロットを読んで比べるしかない。
//! 共有フォルダ（Box・ネットワーク）では 1 ロットを読むのに時間がかかるので、全部は読まない:
//! - 新しい順に少しずつ（`BATCH` 件ずつ）読む。設備をまたいでも新しい順（設備ごとの並びを、次の 1 件どうしで比べて混ぜる）
//! - 探す日の範囲（`Ask::from`〜`to`）の外の年・月・日のフォルダは開かない（名前の頭の数字で分かる）
//! - 1 件見つかったら、そのロットの日から `SAME_LOT_DAYS` 日前までを見て止める（同じロット番号を別の設備・別の回で検査した物を拾う）
//!   番号の一部で探すとき（`Ask::part`）・全部の回を探すとき（`Ask::all`）は、止めずに `HITS` 件まで拾う
//! - 読む件数の上限（`Ask::max_lots`）で止める（止めたときは complete が false）
//!
//! 読んだロット番号は一覧の値の覚え（lotstore）に残るので、2 度目からは読まずに比べる。

use crate::app::App;
use crate::lot::name_of;
use crate::lotlist;
use crate::pyfmt::natcmp;
use chrono::{Days, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 1 度に読むロットの数（lotlist::values が並べて読む）。
const BATCH: usize = 32;
/// 見つかったロットの日から、何日前まで同じロット番号を探すか。
pub const SAME_LOT_DAYS: u64 = 3;
/// 日の範囲が無いとき、今日から何日前まで探すか。
pub const RECENT_DAYS: u64 = 120;
/// 読むロットの数の上限の既定。
pub const MAX_LOTS: usize = 3000;
/// 番号の一部で探すとき・全部の回を探すときに拾う数の上限。
pub const HITS: usize = 20;
/// 名前の付いた設備の置き場の下を、何段まで降りるか（設備 > 年 > 年月 > 日 > ロット。間に作業のフォルダがあっても届く深さ）。
const DEPTH: usize = 6;

/// 一覧の「ロットNo」の列（pins.rs の d_list_lot と同じ。lotstore の覚えを一覧と分け合う）。
pub fn lot_no_col() -> Value {
    json!({"file": "cond/COND*.xml", "key": "condition/target_conditions/target/roll_info/comments/comment[0]@value"})
}

/// 比べるためにそろえる（前後と中の空白を除き、全角を半角に、大文字に）。
pub fn norm(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfkc().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase()
}

/// 探し方。
#[derive(Clone, Debug)]
pub struct Ask {
    pub lot_no: String,
    /// 探す日の範囲（この日を含む）。from が無ければ today から `RECENT_DAYS` 日前まで
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub max_lots: usize,
    /// 番号の一部だけでも当てる（全部の字が合う物が見つかれば、いつもどおり近い日で止める）
    pub part: bool,
    /// 近い日で止めずに、範囲の全部の回を探す
    pub all: bool,
    /// 今日（試験で日を決めるため）
    pub today: NaiveDate,
}

impl Ask {
    /// 問い合わせの体（{lot_no, from?: "YYYY-MM-DD", to?, max_lots?}）から。
    pub fn from_json(b: &Value, today: NaiveDate) -> Ask {
        let date = |k: &str| b[k].as_str().and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok());
        Ask {
            lot_no: b["lot_no"].as_str().unwrap_or("").to_string(),
            from: date("from"),
            to: date("to"),
            max_lots: b["max_lots"].as_u64().map(|n| n as usize).unwrap_or(MAX_LOTS).max(1),
            part: b["part"] == true,
            all: b["all"] == true,
            today,
        }
    }

    /// 探す日の範囲（下・上）。
    fn range(&self) -> (NaiveDate, Option<NaiveDate>) {
        let lo = self.from.unwrap_or_else(|| self.today.checked_sub_days(Days::new(RECENT_DAYS)).unwrap_or(self.today));
        (lo, self.to)
    }
}

/// 名前の頭の数字（年・月・日）が表す日の範囲。年・月・日の形でなければ None（設備・作業のフォルダなど。中へ降りる）。
pub fn name_range(name: &str) -> Option<(NaiveDate, NaiveDate)> {
    let mut it = name.split(['_', '-']);
    let y: i32 = it.next().filter(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
    let num = |s: Option<&str>| s.filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).and_then(|s| s.parse::<u32>().ok());
    let m = num(it.next());
    let d = m.and(num(it.next()));
    let lo = NaiveDate::from_ymd_opt(y, m.unwrap_or(1), d.unwrap_or(1))?;
    let hi = match (m, d) {
        (Some(m), Some(d)) => NaiveDate::from_ymd_opt(y, m, d)?,
        (Some(m), None) => {
            let next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) }?;
            next.pred_opt()?
        }
        _ => NaiveDate::from_ymd_opt(y, 12, 31)?,
    };
    Some((lo, hi))
}

/// 設備 1 つの下のロットを、新しい順に 1 件ずつ出す（開くのは要るフォルダだけ）。
struct Walk<'a> {
    lot_re: &'a Regex,
    lo: NaiveDate,
    hi: Option<NaiveDate>,
    /// 降りていく途中のフォルダ（名前の昇順に並べ、後ろから取る）と、残りの深さ
    stack: Vec<(Vec<PathBuf>, usize)>,
}

impl<'a> Walk<'a> {
    fn new(root: &Path, lot_re: &'a Regex, lo: NaiveDate, hi: Option<NaiveDate>) -> Self {
        Walk { lot_re, lo, hi, stack: vec![(vec![root.to_path_buf()], DEPTH + 1)] }
    }

    /// 範囲に掛かるか（範囲を表さない名前は掛かるとみなす）。
    fn overlaps(&self, name: &str) -> bool {
        match name_range(name) {
            Some((a, b)) => b >= self.lo && self.hi.is_none_or(|hi| a <= hi),
            None => true,
        }
    }
}

impl Iterator for Walk<'_> {
    type Item = PathBuf;
    fn next(&mut self) -> Option<PathBuf> {
        loop {
            let (dirs, depth) = self.stack.last_mut()?;
            let depth = *depth;
            let Some(d) = dirs.pop() else {
                self.stack.pop();
                continue;
            };
            let name = name_of(&d);
            if !self.overlaps(&name) {
                continue;
            }
            if self.lot_re.is_match(&name) {
                return Some(d);
            }
            if depth == 0 {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            let mut subs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            subs.sort_by(|a, b| natcmp(&name_of(a), &name_of(b)));
            self.stack.push((subs, depth - 1));
        }
    }
}

/// 設備の置き場 root の下の、ロット lot より前のロット（新しい順に n 個まで・days 日前まで）。
pub fn before(root: &Path, lot_re: &Regex, lot: &Path, n: usize, days: u64) -> Vec<PathBuf> {
    let Some(day) = lot_date(lot) else { return vec![] };
    let name = name_of(lot);
    let lo = day.checked_sub_days(Days::new(days)).unwrap_or(day);
    Walk::new(root, lot_re, lo, Some(day)).filter(|p| natcmp(&name_of(p), &name).is_lt()).take(n).collect()
}

/// ロットのフォルダの名前の日。
fn lot_date(p: &Path) -> Option<NaiveDate> {
    name_range(&name_of(p)).map(|r| r.0)
}

/// 見つけたロット 1 件。
fn hit(path: &Path, eq: &str, lot_no: &str) -> Value {
    let (date, time) = crate::lot::lot_dt(&name_of(path));
    json!({"path": path.display().to_string(), "eq": eq, "name": name_of(path), "date": date, "time": time, "lot_no": lot_no})
}

/// 設備の置き場 roots（名前・場所）の下から、ロット番号が ask.lot_no のロットを探す（新しい順）。
/// → {lot_no, lots: [{path, eq, name, date, time, lot_no}], scanned: 読んだ数, complete: 範囲を見終えたか}
pub fn find(app: &App, roots: &[(String, PathBuf)], lot_re: &Regex, ask: &Ask) -> Value {
    let want = norm(&ask.lot_no);
    if want.is_empty() {
        return json!({"lot_no": ask.lot_no, "lots": [], "scanned": 0, "complete": true, "error": "ロット番号が空です"});
    }
    let (lo, hi) = ask.range();
    let mut walks: Vec<(String, std::iter::Peekable<Walk>)> =
        roots.iter().map(|(n, p)| (n.clone(), Walk::new(p, lot_re, lo, hi).peekable())).collect();
    let cols = [lot_no_col()];
    let (mut found, mut scanned) = (vec![], 0usize);
    // 見つかったら、そのロットの日から SAME_LOT_DAYS 日前より古いロットは見ない
    let mut stop_below: Option<NaiveDate> = None;
    let mut truncated = false;
    loop {
        let mut batch: Vec<(String, PathBuf)> = vec![];
        while batch.len() < BATCH {
            // 設備をまたいで、いちばん新しい次のロット
            let pick = walks
                .iter_mut()
                .enumerate()
                .filter_map(|(i, (_, w))| w.peek().map(|p| (i, name_of(p))))
                .max_by(|a, b| natcmp(&a.1, &b.1))
                .map(|x| x.0);
            let Some(i) = pick else { break };
            let p = walks[i].1.next().expect("peek した物");
            if stop_below.zip(lot_date(&p)).is_some_and(|(s, d)| d < s) {
                walks.clear();
                break;
            }
            batch.push((walks[i].0.clone(), p));
        }
        if batch.is_empty() {
            break;
        }
        if scanned + batch.len() > ask.max_lots {
            batch.truncate(ask.max_lots - scanned);
            truncated = true;
        }
        let paths: Vec<String> = batch.iter().map(|(_, p)| p.display().to_string()).collect();
        let vals = lotlist::values(app, &paths, &cols, false, false, &|| false);
        scanned += batch.len();
        for ((eq, p), key) in batch.iter().zip(&paths) {
            let v = vals[key][0].as_str().unwrap_or("");
            let n = norm(v);
            let same = n == want;
            if (same || (ask.part && n.contains(&want))) && (!(ask.part || ask.all) || found.len() < HITS) {
                found.push(hit(p, eq, v));
                if same && !ask.all && stop_below.is_none() {
                    stop_below = lot_date(p).and_then(|d| d.checked_sub_days(Days::new(SAME_LOT_DAYS)));
                }
            }
        }
        if scanned >= ask.max_lots || ((ask.part || ask.all) && found.len() >= HITS) {
            break;
        }
    }
    let complete = !truncated && walks.iter_mut().all(|(_, w)| w.peek().is_none());
    json!({"lot_no": ask.lot_no, "lots": found, "scanned": scanned, "complete": complete})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    #[test]
    fn names_give_date_ranges() {
        assert_eq!(name_range("2026"), Some((d(2026, 1, 1), d(2026, 12, 31))));
        assert_eq!(name_range("2026_02"), Some((d(2026, 2, 1), d(2026, 2, 28))));
        assert_eq!(name_range("2026_12"), Some((d(2026, 12, 1), d(2026, 12, 31))));
        assert_eq!(name_range("2026_10_25"), Some((d(2026, 10, 25), d(2026, 10, 25))));
        assert_eq!(name_range("2026_10_25_22_03_53"), Some((d(2026, 10, 25), d(2026, 10, 25))));
        // 日の形でない名前（設備・作業のフォルダ）は降りる
        assert_eq!(name_range("LS3"), None);
        assert_eq!(name_range("work"), None);
        assert_eq!(name_range("20261025"), None);
    }

    #[test]
    fn lot_numbers_compare_loosely() {
        assert_eq!(norm(" l2610-0042 "), "L2610-0042");
        assert_eq!(norm("Ｌ２６１０－００４２"), "L2610-0042");
    }
}
