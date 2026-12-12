//! 版 4.x（Tauri・WebView2）の画面が PC に覚えていた物（localStorage）を読む。版 5.0 で画面を GPUI に替えたときの引き継ぎ用。
//!
//! WebView2（Chromium）は localStorage を LevelDB（`…\EBWebView\<プロファイル>\Local Storage\leveldb`）に置く。
//! ここは読むだけの小さな読み手で、書き込み中の記録（`*.log`）と表（`*.ldb`・`*.sst`）を全部読み、名前ごとに最も新しい物を採る
//! （消した記録も新しければ「無い」）。壊れた所・読めない所は飛ばす（引き継げる物だけ引き継ぐ。窓は止めない）。
//!
//! Chromium の名前の形: `_` ＋ 出どころ（`http://dt.localhost`）＋ `\0` ＋ 名前。名前と値の頭の 1 バイトは字の形
//! （0: UTF-16LE・1: Latin-1）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 版 4.x の画面の出どころ（Windows の WebView2 は自前の仕組みを `http://dt.localhost/` で出していた）。
pub const ORIGIN: &str = "http://dt.localhost";

/// 版 4.x の WebView2 の作業場所（Tauri の識別子の下）。プロファイルごとの localStorage の置き場を返す（新しい順ではなく見つけた順）。
pub fn leveldb_dirs(local_app_data: &Path) -> Vec<PathBuf> {
    let base = local_app_data.join("local.defecttrace.desktop").join("EBWebView");
    let Ok(rd) = std::fs::read_dir(&base) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("Local Storage").join("leveldb")).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// 出どころ `origin` の localStorage を読む（名前 → 値）。読めなければ空。
pub fn local_storage(dir: &Path, origin: &str) -> HashMap<String, String> {
    let mut prefix = Vec::with_capacity(origin.len() + 2);
    prefix.push(b'_');
    prefix.extend_from_slice(origin.as_bytes());
    prefix.push(0);
    read_db(dir)
        .into_iter()
        .filter_map(|(k, v)| {
            let name = k.strip_prefix(prefix.as_slice())?;
            Some((decode_str(name)?, decode_str(&v)?))
        })
        .collect()
}

/// Chromium の字の形（頭の 1 バイト: 0 は UTF-16LE・1 は Latin-1）。
fn decode_str(b: &[u8]) -> Option<String> {
    let (&kind, rest) = b.split_first()?;
    match kind {
        0 => {
            if rest.len() % 2 != 0 {
                return None;
            }
            let u: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16(&u).ok()
        }
        1 => Some(rest.iter().map(|&c| c as char).collect()),
        _ => None,
    }
}

/// LevelDB の全部の名前と値（最も新しい物。消した物は含めない）。
pub fn read_db(dir: &Path) -> HashMap<Vec<u8>, Vec<u8>> {
    // 名前 → (順番〈sequence〉・値〈None は消した〉)
    let mut seen: HashMap<Vec<u8>, (u64, Option<Vec<u8>>)> = HashMap::new();
    let mut put = |key: &[u8], seq: u64, val: Option<&[u8]>| {
        let e = seen.entry(key.to_vec()).or_insert((0, None));
        if seq >= e.0 {
            *e = (seq, val.map(<[u8]>::to_vec));
        }
    };
    let Ok(rd) = std::fs::read_dir(dir) else { return HashMap::new() };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(data) = std::fs::read(&p) else { continue };
        match p.extension().and_then(|x| x.to_str()) {
            Some("log") => read_log(&data, &mut put),
            Some("ldb" | "sst") => read_table(&data, &mut put),
            _ => {}
        }
    }
    seen.into_iter().filter_map(|(k, (_, v))| Some((k, v?))).collect()
}

// ---- 書き込み中の記録（*.log）: 32 KiB の塊に、[検査 4・長さ 2・種類 1・中身] を並べる。種類 1 は丸ごと、2〜4 は分けた初め・中・終わり。

const LOG_BLOCK: usize = 32 * 1024;

fn read_log(data: &[u8], put: &mut impl FnMut(&[u8], u64, Option<&[u8]>)) {
    let mut rec: Vec<u8> = Vec::new();
    let mut at = 0;
    while at + 7 <= data.len() {
        let left = LOG_BLOCK - at % LOG_BLOCK;
        if left < 7 {
            at += left; // 塊の終わりの詰め物
            continue;
        }
        let len = u16::from_le_bytes([data[at + 4], data[at + 5]]) as usize;
        let kind = data[at + 6];
        let body = at + 7;
        if body + len > data.len() || len + 7 > left {
            break;
        }
        let part = &data[body..body + len];
        at = body + len;
        match kind {
            1 => {
                read_batch(part, put);
                rec.clear();
            }
            2 => rec = part.to_vec(),
            3 => rec.extend_from_slice(part),
            4 => {
                rec.extend_from_slice(part);
                read_batch(&rec, put);
                rec.clear();
            }
            _ => rec.clear(), // 0 は詰め物（前もって取った場所）
        }
    }
}

/// まとめ書き: [順番 8・件数 4] のあと、[種類 1（1: 書く・0: 消す）・名前・（書くなら）値]。
fn read_batch(b: &[u8], put: &mut impl FnMut(&[u8], u64, Option<&[u8]>)) {
    if b.len() < 12 {
        return;
    }
    let seq = u64::from_le_bytes(b[..8].try_into().unwrap_or_default());
    let n = u32::from_le_bytes(b[8..12].try_into().unwrap_or_default()) as u64;
    let mut r = Reader { b, at: 12 };
    for i in 0..n {
        let Some(tag) = r.byte() else { return };
        let Some(key) = r.slice() else { return };
        match tag {
            1 => {
                let Some(val) = r.slice() else { return };
                put(key, seq + i, Some(val));
            }
            0 => put(key, seq + i, None),
            _ => return,
        }
    }
}

// ---- 表（*.ldb）: 末尾 48 バイトの足から索引の塊を引き、索引の各行が指す塊を読む。名前は内の名前（名前 ＋ 8 バイト〈順番 << 8 | 種類〉）。

const MAGIC: u64 = 0xdb4775248b80fb57;

fn read_table(data: &[u8], put: &mut impl FnMut(&[u8], u64, Option<&[u8]>)) {
    if data.len() < 48 || u64::from_le_bytes(data[data.len() - 8..].try_into().unwrap_or_default()) != MAGIC {
        return;
    }
    let mut foot = Reader { b: &data[data.len() - 48..], at: 0 };
    let (Some(_), Some(_), Some(io), Some(is)) = (foot.varint(), foot.varint(), foot.varint(), foot.varint()) else { return };
    let Some(index) = block(data, io, is) else { return };
    for (_, handle) in entries(&index) {
        let mut h = Reader { b: &handle, at: 0 };
        let (Some(o), Some(s)) = (h.varint(), h.varint()) else { continue };
        let Some(b) = block(data, o, s) else { continue };
        for (ikey, val) in entries(&b) {
            if ikey.len() < 8 {
                continue;
            }
            let (key, tail) = ikey.split_at(ikey.len() - 8);
            let tag = u64::from_le_bytes(tail.try_into().unwrap_or_default());
            match tag & 0xff {
                1 => put(key, tag >> 8, Some(&val)),
                0 => put(key, tag >> 8, None),
                _ => {}
            }
        }
    }
}

/// 塊を取り出す（後ろの 5 バイト: 縮め方 1〈0: そのまま・1: snappy〉・検査 4）。
fn block(data: &[u8], off: u64, size: u64) -> Option<Vec<u8>> {
    let (off, size) = (usize::try_from(off).ok()?, usize::try_from(size).ok()?);
    let raw = data.get(off..off.checked_add(size)?)?;
    match *data.get(off + size)? {
        0 => Some(raw.to_vec()),
        1 => snappy(raw),
        _ => None,
    }
}

/// 塊の中の行（前の名前と同じ頭は省く）。最後の 4 バイトが区切り（restart）の数、その前に区切りの位置。
fn entries(b: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    if b.len() < 4 {
        return out;
    }
    let nr = u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap_or_default()) as usize;
    let Some(end) = nr.checked_mul(4).and_then(|x| b.len().checked_sub(4 + x)) else { return out };
    let mut r = Reader { b: &b[..end], at: 0 };
    let mut key: Vec<u8> = Vec::new();
    while r.at < end {
        let (Some(shared), Some(own), Some(vlen)) = (r.varint(), r.varint(), r.varint()) else { break };
        let (Ok(shared), Ok(own), Ok(vlen)) = (usize::try_from(shared), usize::try_from(own), usize::try_from(vlen)) else { break };
        if shared > key.len() {
            break;
        }
        let (Some(k), Some(v)) = (r.take(own), r.take(vlen)) else { break };
        key.truncate(shared);
        key.extend_from_slice(k);
        out.push((key.clone(), v.to_vec()));
    }
    out
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let c = *self.b.get(self.at)?;
        self.at += 1;
        Some(c)
    }
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let c = self.byte()?;
            v |= u64::from(c & 0x7f) << shift;
            if c & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn slice(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.varint()?).ok()?;
        self.take(n)
    }
}

/// snappy を広げる（LevelDB の塊の縮め方）。
fn snappy(src: &[u8]) -> Option<Vec<u8>> {
    let mut r = Reader { b: src, at: 0 };
    let n = usize::try_from(r.varint()?).ok()?;
    let mut out: Vec<u8> = Vec::with_capacity(n.min(1 << 24));
    while r.at < src.len() {
        let tag = r.byte()?;
        let (len, off) = match tag & 3 {
            0 => {
                let mut len = usize::from(tag >> 2);
                if len >= 60 {
                    let w = len - 59;
                    let mut v = 0usize;
                    for (i, &c) in r.take(w)?.iter().enumerate() {
                        v |= usize::from(c) << (8 * i);
                    }
                    len = v;
                }
                out.extend_from_slice(r.take(len + 1)?);
                continue;
            }
            1 => (4 + usize::from((tag >> 2) & 7), (usize::from(tag >> 5) << 8) | usize::from(r.byte()?)),
            2 => (1 + usize::from(tag >> 2), usize::from(u16::from_le_bytes(r.take(2)?.try_into().ok()?))),
            _ => (1 + usize::from(tag >> 2), u32::from_le_bytes(r.take(4)?.try_into().ok()?) as usize),
        };
        if off == 0 || off > out.len() {
            return None;
        }
        let start = out.len() - off;
        for i in 0..len {
            let c = out[start + i]; // 重なる写し（off < len）も 1 バイトずつなら正しい
            out.push(c);
        }
    }
    (out.len() == n).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push((v as u8) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn slice(s: &[u8], out: &mut Vec<u8>) {
        varint(s.len() as u64, out);
        out.extend_from_slice(s);
    }

    /// Chromium の名前・値の形（Latin-1 と UTF-16LE）。
    fn key(name: &str) -> Vec<u8> {
        let mut k = format!("_{ORIGIN}\0").into_bytes();
        k.push(1);
        k.extend(name.bytes());
        k
    }
    fn utf16(s: &str) -> Vec<u8> {
        let mut v = vec![0u8];
        for u in s.encode_utf16() {
            v.extend(u.to_le_bytes());
        }
        v
    }

    fn batch(seq: u64, ops: &[(&[u8], Option<&[u8]>)]) -> Vec<u8> {
        let mut b = seq.to_le_bytes().to_vec();
        b.extend((ops.len() as u32).to_le_bytes());
        for (k, v) in ops {
            b.push(u8::from(v.is_some()));
            slice(k, &mut b);
            if let Some(v) = v {
                slice(v, &mut b);
            }
        }
        b
    }

    /// 記録を [検査・長さ・種類] で包む（長い物は塊をまたいで分ける）。
    fn log(records: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for r in records {
            let mut rest = r.as_slice();
            let mut first = true;
            loop {
                let left = LOG_BLOCK - out.len() % LOG_BLOCK;
                if left < 7 {
                    out.extend(std::iter::repeat_n(0, left));
                    continue;
                }
                let n = rest.len().min(left - 7);
                let last = n == rest.len();
                let kind = match (first, last) {
                    (true, true) => 1,
                    (true, false) => 2,
                    (false, false) => 3,
                    (false, true) => 4,
                };
                out.extend([0, 0, 0, 0]);
                out.extend((n as u16).to_le_bytes());
                out.push(kind);
                out.extend_from_slice(&rest[..n]);
                rest = &rest[n..];
                first = false;
                if last {
                    break;
                }
            }
        }
        out
    }

    fn block_of(rows: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut b = Vec::new();
        for (k, v) in rows {
            varint(0, &mut b);
            varint(k.len() as u64, &mut b);
            varint(v.len() as u64, &mut b);
            b.extend(k);
            b.extend(v);
        }
        b.extend(0u32.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b
    }

    /// 1 つの塊の表。`compress` なら塊を snappy の「そのまま書く」で包む。
    /// 表の 1 行（名前・順番・値〈None は消した〉）。
    type TableRow = (Vec<u8>, u64, Option<Vec<u8>>);

    fn table(rows: &[TableRow], compress: bool) -> Vec<u8> {
        let rows: Vec<(Vec<u8>, Vec<u8>)> = rows
            .iter()
            .map(|(k, seq, v)| {
                let mut ik = k.clone();
                ik.extend(((seq << 8) | u64::from(v.is_some())).to_le_bytes());
                (ik, v.clone().unwrap_or_default())
            })
            .collect();
        let mut data = block_of(&rows);
        let mut kind = 0u8;
        if compress {
            let mut s = Vec::new();
            varint(data.len() as u64, &mut s);
            for ch in data.chunks(60) {
                s.push(((ch.len() - 1) as u8) << 2);
                s.extend(ch);
            }
            data = s;
            kind = 1;
        }
        let mut file = data.clone();
        let data_len = data.len() as u64;
        file.push(kind);
        file.extend([0, 0, 0, 0]);
        let mut handle = Vec::new();
        varint(0, &mut handle);
        varint(data_len, &mut handle);
        let index = block_of(&[(rows.last().map(|r| r.0.clone()).unwrap_or_default(), handle)]);
        let io = file.len() as u64;
        file.extend(&index);
        file.push(0);
        file.extend([0, 0, 0, 0]);
        let mut foot = Vec::new();
        varint(0, &mut foot);
        varint(0, &mut foot);
        varint(io, &mut foot);
        varint(index.len() as u64, &mut foot);
        foot.resize(40, 0);
        foot.extend(MAGIC.to_le_bytes());
        file.extend(foot);
        file
    }

    #[test]
    fn snappy_copies_overlap() {
        // "ab" を書き、2 つ前から 6 バイト写す（重なる写し）→ "abababab"
        let src = [8u8, 1 << 2, b'a', b'b', 1 | (2 << 2), 2];
        assert_eq!(snappy(&src).as_deref(), Some(&b"abababab"[..]));
        assert_eq!(snappy(&[3, 0, b'x']), None, "長さが合わなければ捨てる");
    }

    #[test]
    fn reads_the_newest_of_log_and_tables() {
        let dir = std::env::temp_dir().join(format!("dt-webstore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let long = "式".repeat(20_000); // 塊（32 KiB）をまたぐ
                                        // 表: 古い値（順番 1〜3）。片方は snappy で包む
        let t1 = table(&[(key("lastLot"), 1, Some(b"\x01old".to_vec())), (key("thumbCols"), 2, Some(b"\x014".to_vec()))], false);
        let t2 = table(&[(key("pTol"), 3, Some(b"\x0130".to_vec())), (key("w_treePane"), 3, Some(b"\x01420".to_vec()))], true);
        std::fs::write(dir.join("000005.ldb"), t1).unwrap();
        std::fs::write(dir.join("000006.ldb"), t2).unwrap();
        // 記録: 新しい値（順番 10〜）。lastLot を書き換え、pTol を消し、長い UTF-16 の値を足す
        let k_rules = key("tpa.lotlist.rules.v1");
        let v_rules = utf16(&long);
        let new_lot = utf16("D:\\ロット\\A");
        let log = log(&[
            batch(10, &[(&key("lastLot"), Some(&new_lot)), (&key("pTol"), None)]),
            batch(12, &[(&k_rules, Some(&v_rules))]),
            batch(13, &[(b"_https://other\x00\x01x", Some(b"\x01y"))]),
        ]);
        std::fs::write(dir.join("000007.log"), log).unwrap();
        std::fs::write(dir.join("MANIFEST-000001"), b"ignored").unwrap();

        let m = local_storage(&dir, ORIGIN);
        assert_eq!(m.get("lastLot").map(String::as_str), Some("D:\\ロット\\A"), "記録の新しい値が勝つ");
        assert_eq!(m.get("thumbCols").map(String::as_str), Some("4"), "表だけの値");
        assert_eq!(m.get("w_treePane").map(String::as_str), Some("420"), "snappy の塊");
        assert!(!m.contains_key("pTol"), "消した物は無い");
        assert_eq!(m.get("tpa.lotlist.rules.v1"), Some(&long), "塊をまたぐ記録");
        assert!(!m.contains_key("x"), "ほかの出どころは読まない");
        assert_eq!(m.len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 本物の LevelDB（Google の実装〈Chromium と同じ〉で作った物。desktop/tests/webstore-leveldb）を読む。
    /// 作り方: Chromium の形の名前で lastLot（UTF-16）と filler0〜399（Latin-1・200 字）を書き、全体を詰め直して表（snappy で縮めた .ldb）へ押し出し、
    /// そのあと偶数の filler を消し、lastLot を書き換え、tpa.lotlist.rules.v1 を足した（この 3 つは書き込み中の記録 .log に残る）。
    #[test]
    fn reads_a_real_leveldb() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("webstore-leveldb");
        let m = local_storage(&dir, ORIGIN);
        assert_eq!(m.get("lastLot").map(String::as_str), Some("D:\\ロット\\新しい"));
        assert!(m["tpa.lotlist.rules.v1"].contains("高い"));
        for i in 0..400 {
            let k = format!("filler{i}");
            assert_eq!(m.contains_key(&k), i % 2 == 1, "{k}: 消した物は無く、残した物はある");
            if i % 2 == 1 {
                assert_eq!(m[&k], format!("{}{i}", "x".repeat(200)));
            }
        }
        assert_eq!(m.len(), 202);
    }

    #[test]
    fn broken_files_are_skipped() {
        let dir = std::env::temp_dir().join(format!("dt-webstore-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("000001.ldb"), [0xffu8; 100]).unwrap();
        std::fs::write(dir.join("000002.log"), [0xffu8; 100]).unwrap();
        assert!(local_storage(&dir, ORIGIN).is_empty());
        assert!(local_storage(&dir.join("none"), ORIGIN).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
