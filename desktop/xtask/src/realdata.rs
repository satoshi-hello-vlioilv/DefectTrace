//! 実データの読み方を確かめる道具（評価関数）。版 5.0.0 までの `program/tools/scan_rebuild.py`・`real_data_check.py` を Rust にした物
//! （出す字と作るファイルは同じ。試験のロットと、解析結果の形の作り物で突き合わせた）。
//!
//! ```text
//! cargo xtask scan-rebuild <作り直し> scan_A.txt [scan_B.txt ...]   解析結果から .dat を作り直す
//! cargo xtask real-data <作り直し>                                  設備ごとに確かめる
//! ```
//!
//! アプリの読み方（`desktop/src/dat.rs`）には頼らない。定義（InspectDataInfo.xml）も使わず、アプリの読み方が頼っている「形」を、
//! データだけから確かめる（欄の位置は決め打ちせず、データから探す。次の解析でも同じに使える）。
//!
//! scan-rebuild: 解析結果（scan_*.txt）は、設備ごとに 1 ロットを無作為に選んで、フォルダの形・ファイルの一覧・.dat の全バイト
//! （[8] DAT FILES : FULL DUMP）・.dat 以外の頭（[6-1]。XML は先頭 20 行）を書いた物。ここでは次を作る:
//!   <出力>/<設備>/<ロットのフォルダ名>/<相対パス>.dat … 全バイト（SHA256 を解析結果と突き合わせる）
//!   <出力>/<設備>/<ロットのフォルダ名>/_xml_head/<相対パス>.txt … XML の先頭（全文ではないので、ロットの中には置かない）
//! .dat の全バイトが揃わないとき（SHA256 が合わないとき）は、そのファイルを書かずに知らせる。
//!
//! real-data: 次を確かめる。どれかが外れたら、終了コード 1。
//!   1. 入れ物: 頭の長さ ＋ 件数 ×（1 件のバイト数 ＋ 印 1 バイト）＝ ファイルの大きさ（余りが 0）
//!   2. 日時: 8 バイトの日時（Kind ＋ tick）。INSP_INFO の検査開始がロットのフォルダ名の時刻と同じ・欠陥の時刻が検査の間に入る。
//!      Kind（0＝時刻の種類なし・1＝UTC・2＝現地）。アプリは Kind 1・2 のときだけ時差を見る
//!   3. 画像と欠陥: IMAGE_LINK（画像の ID・画像の番号・欠陥の記録の番号）の番号の欠陥の記録に、同じ画像の ID があるか
//!   4. 単位: 欠陥の長さ方向の位置（時間とともに増える欄）が、INSP_INFO の検査長（insp_end_y）を超えない＝同じ単位（mm）

use chrono::{Duration, NaiveDate, NaiveDateTime};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type R<T> = Result<T, String>;

// ---------------------------------------------------------------- scan-rebuild

/// Windows のパスの最後の 2 つ（設備・ロットのフォルダ名）
fn win_parts(p: &str) -> Vec<&str> {
    p.split(['\\', '/']).filter(|s| !s.is_empty()).collect()
}

struct Scan {
    eq: String,
    lot: String,
    /// (相対パス, 中身, 大きさ, SHA256)
    dats: Vec<(String, Vec<u8>, usize, String)>,
    /// (相対パス, 先頭の字)
    heads: Vec<(String, String)>,
}

fn parse(text: &str) -> R<Scan> {
    let cap = |re: &str, s: &str| Regex::new(re).unwrap().captures(s).map(|c| c[1].to_string());
    let target = cap(r"(?m)^ Target\s*: (.+)$", text).ok_or("解析結果に Target の行がありません")?;
    let parts = win_parts(target.trim());
    let (eq, lot) = match parts.as_slice() {
        [.., e, l] => (e.to_string(), l.to_string()),
        _ => return Err(format!("Target の形が違います: {target}")),
    };
    // 1 行: 「位置（8 桁）  16 バイト（8 バイトごとに空白 2 つで区切る）  ASCII」
    let hex = Regex::new(r"^([0-9A-F]{8})  ((?:[0-9A-F]{2} {1,2}){0,15}[0-9A-F]{2})").unwrap();
    let mut dats = vec![];
    for block in Regex::new(r"(?m)^#{20,}\n# DAT No\.\d+ +\S+ +").unwrap().split(text).skip(1) {
        let rel = block.split('\n').next().unwrap_or("").trim().trim_start_matches('\\').to_string();
        let size: usize = cap(r"(?m)^Bytes\s*: (\d+)", block).and_then(|s| s.parse().ok()).ok_or("Bytes の行がありません")?;
        let sha = cap(r"(?m)^SHA256\s*: ([0-9A-F]+)", block).ok_or("SHA256 の行がありません")?;
        let mut data: Vec<u8> = vec![];
        let dump = block.split_once("[HEX DUMP]").map(|x| x.1).unwrap_or("");
        for line in dump.lines() {
            if let Some(m) = hex.captures(line) {
                if usize::from_str_radix(&m[1], 16).ok() == Some(data.len()) {
                    let h = m[2].replace(' ', "");
                    data.extend((0..h.len()).step_by(2).filter_map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()));
                }
            }
        }
        data.truncate(size);
        dats.push((rel, data, size, sha));
    }
    let mut heads = vec![];
    let sec = text.split_once("==== [6-1]").map(|x| x.1.split("==== [6-2]").next().unwrap_or("")).unwrap_or("");
    for part in Regex::new(r"(?m)^----- ").unwrap().split(sec).skip(1) {
        let name = part.split("  [").next().unwrap_or("").trim().trim_start_matches('\\').to_string();
        if let Some((_, after)) = part.split_once("[text preview") {
            let body: Vec<&str> = after.lines().skip(1).filter_map(|l| l.strip_prefix("  ")).collect();
            // 同じ名前は後の物で上書きする（置き場は先の物のまま。Python の辞書と同じ）
            match heads.iter_mut().find(|h: &&mut (String, String)| h.0 == name) {
                Some(h) => h.1 = body.join("\n"),
                None => heads.push((name, body.join("\n"))),
            }
        }
    }
    Ok(Scan { eq, lot, dats, heads })
}

fn write(p: &Path, body: &[u8]) -> R<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("作れません（{}）: {e}", d.display()))?;
    }
    std::fs::write(p, body).map_err(|e| format!("書けません（{}）: {e}", p.display()))
}

/// 解析結果から .dat を作り直す。→ 合わなかったファイルの数
pub fn scan_rebuild(out: &Path, scans: &[PathBuf]) -> R<usize> {
    let mut bad = 0;
    for scan in scans {
        let raw = std::fs::read_to_string(scan).map_err(|e| format!("読めません（{}）: {e}", scan.display()))?;
        let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
        let s = parse(&text)?;
        let lot = out.join(&s.eq).join(&s.lot);
        let mut ng = 0;
        for (rel, data, size, sha) in &s.dats {
            let got: String = Sha256::digest(data).iter().map(|b| format!("{b:02X}")).collect();
            if data.len() != *size || got != *sha {
                ng += 1;
                println!("NG  {}/{rel}: {} / {size} バイト（SHA256 が合わない）", s.eq, data.len());
                continue;
            }
            write(&lot.join(rel.replace('\\', "/")), data)?;
        }
        let xml = |r: &str| r.to_lowercase().ends_with(".xml");
        for (rel, text) in s.heads.iter().filter(|(r, _)| xml(r)) {
            write(&lot.join("_xml_head").join(format!("{}.txt", rel.replace('\\', "/"))), text.as_bytes())?;
        }
        bad += ng;
        println!(
            "{}/{}: .dat {} / {} 件（XML の先頭 {} 件）",
            s.eq,
            s.lot,
            s.dats.len() - ng,
            s.dats.len(),
            s.heads.iter().filter(|(r, _)| xml(r)).count()
        );
    }
    Ok(bad)
}

// ---------------------------------------------------------------- real-data

/// .dat の記録（印の 1 バイトを除いた中身）・余りのバイト数
fn records(path: &Path) -> R<(Vec<Vec<u8>>, usize)> {
    let b = std::fs::read(path).map_err(|e| format!("読めません（{}）: {e}", path.display()))?;
    let i32_at = |o: usize| b.get(o..o + 4).map(|x| i32::from_le_bytes(x.try_into().unwrap()));
    let (hl, rs) = (i32_at(0).ok_or("頭が短い")? as usize, i32_at(8).ok_or("頭が短い")? as usize);
    let step = rs + 1;
    let body = b.len().saturating_sub(hl);
    let (n, rest) = (body / step, body % step);
    Ok(((0..n).map(|i| b[hl + i * step + 1..hl + (i + 1) * step].to_vec()).collect(), rest))
}

fn u64_at(r: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(r[o..o + 8].try_into().unwrap())
}
fn f64_at(r: &[u8], o: usize) -> f64 {
    f64::from_le_bytes(r[o..o + 8].try_into().unwrap())
}
fn i32_at(r: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(r[o..o + 4].try_into().unwrap())
}

/// 8 バイトの日時 → (Kind, 日時。表せなければ None〈Python の datetime と同じく 9999 年まで〉)
fn ticks(v: u64) -> (u64, Option<NaiveDateTime>) {
    let (kind, t) = (v >> 62, v & ((1 << 62) - 1));
    let epoch = NaiveDate::from_ymd_opt(1, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
    let d = epoch.checked_add_signed(Duration::microseconds((t / 10) as i64)).filter(|d| d.and_utc().timestamp() < 253_402_300_800);
    (kind, d)
}

/// いちばん多い物（同じ数なら先に数えた物。Python の Counter.most_common と同じ）
fn most_common<K: PartialEq + Copy>(seen: &[(K, usize)]) -> Option<K> {
    let mut best: Option<(K, usize)> = None;
    for &(k, n) in seen {
        if best.is_none_or(|b| n > b.1) {
            best = Some((k, n));
        }
    }
    best.map(|b| b.0)
}

fn count<K: PartialEq + Copy>(seen: &mut Vec<(K, usize)>, k: K) {
    match seen.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += 1,
        None => seen.push((k, 1)),
    }
}

/// 日時の欄の位置: 先頭の記録で、lo〜hi に入る 8 バイトがいちばん多い位置。
fn find_dt(recs: &[Vec<u8>], lo: NaiveDateTime, hi: NaiveDateTime) -> Option<(usize, u64)> {
    let mut c = vec![];
    for r in recs.iter().take(200) {
        for o in 0..r.len().saturating_sub(7) {
            let (k, d) = ticks(u64_at(r, o));
            if d.is_some_and(|d| lo <= d && d <= hi) {
                count(&mut c, (o, k));
            }
        }
    }
    most_common(&c)
}

/// 千の区切りを入れた小数（Python の {x:,.Nf}）
fn grouped(x: f64, n: usize) -> String {
    let s = format!("{x:.n$}");
    let (sign, s) = s.strip_prefix('-').map(|r| ("-", r)).unwrap_or(("", &s));
    let (int, frac) = s.split_once('.').map(|(a, b)| (a, format!(".{b}"))).unwrap_or((s, String::new()));
    let mut g = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            g.push(',');
        }
        g.push(ch);
    }
    format!("{sign}{g}{frac}")
}

fn opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "None".into())
}

/// ロット 1 つを確かめる。→ 外れた数
fn check_lot(lot: &Path, say: &mut dyn FnMut(String)) -> R<usize> {
    let mut bad = 0;
    let name = lot.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let rf = NaiveDateTime::parse_from_str(name.get(..19).unwrap_or(name), "%Y_%m_%d_%H_%M_%S")
        .map_err(|_| format!("ロットのフォルダ名が日時の形ではありません: {name}"))?;
    let min = Duration::minutes(1);
    // 1. 入れ物
    let mut all = vec![];
    walk(lot, &mut all);
    all.sort();
    for p in &all {
        let file = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
        // dirinfo.dat は別の形（アプリは読まない）
        if !p.is_file() || !file.ends_with(".dat") || file == "dirinfo.dat" {
            continue;
        }
        let (_, rest) = records(p)?;
        if rest > 0 {
            bad += 1;
            say(format!("NG 入れ物 {}: 余り {rest} バイト", p.strip_prefix(lot).unwrap_or(p).to_string_lossy()));
        }
    }
    let (ii, _) = records(&lot.join("INSP_INFO.DAT"))?;
    let (det, _) = records(&lot.join("DETECT_INFO.dat"))?;
    let (link, _) = records(&lot.join("IMAGE_LINK.dat"))?;
    // 2. 日時（INSP_INFO の検査開始・終了と、欠陥の時刻）
    let Some((o, kind)) = find_dt(&ii, rf - min, rf + min) else {
        say(format!("NG 日時 INSP_INFO に、フォルダ名の時刻 {} の日時が無い", rf.format("%Y-%m-%d %H:%M:%S")));
        return Ok(bad + 1);
    };
    let first = ii.first().ok_or("INSP_INFO に記録がありません")?;
    let (st, ed) = match (ticks(u64_at(first, o)).1, ticks(u64_at(first, o + 8)).1) {
        (Some(a), Some(b)) => (a, b),
        _ => return Err("INSP_INFO の検査開始・終了が日時になりません".into()),
    };
    let (do_, dk) = find_dt(&det, st - min, ed + min).ok_or("欠陥の記録に検査の間の日時がありません")?;
    let out = det.iter().filter(|r| !ticks(u64_at(r, do_)).1.is_some_and(|d| st - min <= d && d <= ed + min)).count();
    say(format!(
        "   日時: 検査 {}〜{}（Kind {kind}）・欠陥の時刻（位置 {do_}・Kind {dk}）が検査の外 {out}/{}",
        st.format("%H:%M:%S"),
        ed.format("%H:%M:%S"),
        det.len()
    ));
    bad += usize::from(out > 0);
    // 3. 画像と欠陥（IMAGE_LINK: 画像の ID・画像の番号・欠陥の記録の番号）
    let lk: Vec<(i64, i64)> = link.iter().map(|r| (i32_at(r, 0) as i64, i32_at(r, 8) as i64)).collect();
    let in_det = |rn: i64| (0..det.len() as i64).contains(&rn);
    let q_at = |r: &[u8], p: usize| u64_at(r, p) as i64;
    let mut pos = vec![];
    for &(iid, rn) in lk.iter().take(200) {
        if in_det(rn) {
            let r = &det[rn as usize];
            for p in 0..r.len().saturating_sub(7) {
                if q_at(r, p) == iid {
                    count(&mut pos, p);
                }
            }
        }
    }
    let ip = most_common(&pos);
    let ok = lk.iter().filter(|&&(iid, rn)| ip.is_some_and(|ip| in_det(rn) && q_at(&det[rn as usize], ip) == iid)).count();
    say(format!(
        "   画像と欠陥: IMAGE_LINK {} 件のうち、番号の欠陥の記録に同じ画像の ID がある {ok} 件（欠陥の記録の位置 {}）",
        lk.len(),
        opt(ip)
    ));
    bad += usize::from(ok != lk.len());
    // 4. 単位（INSP_INFO の検査長 ＝ 日時 2 つ・範囲の始点・終点の次の double）
    let end_y = f64_at(first, o + 16 + 24);
    let mut best: Option<(f64, usize, f64)> = None;
    for p in 0..det.first().map_or(0, |r| r.len().saturating_sub(7)) {
        let v: Vec<f64> = det.iter().map(|r| f64_at(r, p)).collect();
        let mx = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if v.iter().all(|&x| 0.0 <= x && x <= end_y * 1.001) && mx > end_y * 0.5 {
            let inc = v.windows(2).filter(|w| w[1] >= w[0]).count() as f64 / (v.len().saturating_sub(1)).max(1) as f64;
            if best.is_none_or(|b| inc > b.0) {
                best = Some((inc, p, mx));
            }
        }
    }
    match best {
        Some((inc, p, mx)) => say(format!(
            "   単位: 検査長 insp_end_y {} mm（= {} m）・欠陥の長さ方向の位置（位置 {p}）の最大 {}（増える割合 {:.0}%）",
            grouped(end_y, 1),
            grouped(end_y / 1000.0, 2),
            grouped(mx, 1),
            inc * 100.0
        )),
        None => {
            bad += 1;
            say(format!("NG 単位: 検査長 {} を超えない、増えていく欄が見つからない", py_float(end_y)));
        }
    }
    // 5. 記録の種類（先頭の int32）と画像の数
    let mut types: BTreeMap<i32, i64> = BTreeMap::new();
    for r in &det {
        *types.entry(i32_at(r, 0)).or_default() += 1;
    }
    let shown: Vec<String> = types.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    say(format!(
        "   記録の種類: {{{}}}（1＝欠陥）・画像 {} 枚・画像の無い欠陥 {}",
        shown.join(", "),
        lk.len(),
        types.get(&1).copied().unwrap_or(0) - lk.len() as i64
    ));
    Ok(bad)
}

/// Python の float の字（整数でも 1 桁の小数を付ける）
fn py_float(x: f64) -> String {
    if x.is_finite() && x == x.trunc() && x.abs() < 1e16 {
        format!("{x:.1}")
    } else {
        format!("{x}")
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        out.push(p.clone());
        if p.is_dir() {
            walk(&p, out);
        }
    }
}

/// 作り直した木の、INSP_INFO.DAT のあるロットを全部確かめる。→ 外れた数
pub fn real_data(root: &Path) -> R<usize> {
    let mut all = vec![];
    walk(root, &mut all);
    let mut lots: Vec<PathBuf> = all
        .iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "INSP_INFO.DAT"))
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .collect();
    lots.sort();
    let mut bad = 0;
    for lot in &lots {
        let n = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        println!("== {} {}", lot.parent().map(n).unwrap_or_default(), n(lot));
        bad += check_lot(lot, &mut |s| println!("{s}"))?;
    }
    println!("{}", if bad == 0 { "全部 OK".to_string() } else { format!("NG {bad} 件") });
    Ok(bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_thousands_like_python() {
        assert_eq!(grouped(3021500.0, 1), "3,021,500.0");
        assert_eq!(grouped(3021.5, 2), "3,021.50");
        assert_eq!(grouped(-1234.56, 1), "-1,234.6");
        assert_eq!(grouped(12.0, 1), "12.0");
        assert_eq!(py_float(3021.0), "3021.0");
    }

    #[test]
    fn ticks_stop_at_year_9999() {
        use chrono::Datelike;
        let (k, d) = ticks((1 << 62) | 638_000_000_000_000_000);
        assert_eq!((k, d.map(|d| d.year())), (1, Some(2022)));
        assert_eq!(ticks(2 << 62), (2, NaiveDate::from_ymd_opt(1, 1, 1).and_then(|d| d.and_hms_opt(0, 0, 0))));
        assert_eq!(ticks((1 << 62) - 1).1, None);
    }

    #[test]
    fn most_common_keeps_the_first_of_a_tie() {
        let mut c = vec![];
        for k in [3, 1, 1, 3, 2] {
            count(&mut c, k);
        }
        assert_eq!(most_common(&c), Some(3));
    }

    #[test]
    fn reads_a_scan_and_refuses_a_broken_dump() {
        let data: Vec<u8> = (0u8..20).collect();
        let sha: String = Sha256::digest(&data).iter().map(|b| format!("{b:02X}")).collect();
        let text = format!(
            " Target : \\\\srv\\share\\LS3\\2026_10_25_22_03_53\n####################\n# DAT No.1  DETECT_INFO.dat  \\DETECT_INFO.dat\nBytes  : 20\nSHA256 : {sha}\n[HEX DUMP]\n00000000  00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F  ................\n00000010  10 11 12 13  ....\n==== [6-1]\n----- \\cond\\Common.xml  [12 bytes]\n[text preview 2 lines]\n  <a>\n  </a>\n==== [6-2]\n"
        );
        let s = parse(&text).unwrap();
        assert_eq!((s.eq.as_str(), s.lot.as_str()), ("LS3", "2026_10_25_22_03_53"));
        assert_eq!(s.dats.len(), 1);
        assert_eq!(s.dats[0].1, data);
        assert_eq!(s.dats[0].3, sha);
        assert_eq!(s.heads, vec![("cond\\Common.xml".to_string(), "<a>\n</a>".to_string())]);
    }
}
