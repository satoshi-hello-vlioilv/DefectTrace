//! LotDsp に問い合わせる最小の HTTP（http:// だけ・プロキシを通さない・30x はたどらない）。
//!
//! LotDsp は社内の http のサイトで、LotScope も同じくプロキシを通さずに直に問い合わせる（プロキシの答え 407・502・503・504 は
//! 「届いていない」と読む: reached）。https の場所は読まない（呼ぶ側が「http の URL を入れて」と言う）。

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub struct Resp {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Fail {
    /// 時間内に答えが無い
    Timeout,
    /// 場所の形が違う・名前が引けない・つながらない・途中で切れた
    Unreachable,
}

/// プロキシの答え（407・502・503・504）は相手に届いていない
pub fn reached(status: u16) -> bool {
    ![407, 502, 503, 504].contains(&status)
}

/// http://host[:port]/path → (host:port, Host の見出し, path)
fn target(url: &str) -> Option<(String, String, String)> {
    let rest = url.get(..7).filter(|s| s.eq_ignore_ascii_case("http://")).map(|_| &url[7..])?;
    let (hostport, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let path = path.split('#').next().unwrap_or("/").to_string();
    let path = if path.starts_with('?') { format!("/{path}") } else { path };
    if hostport.is_empty() || hostport.contains('@') {
        return None;
    }
    // ポートが無ければ 80（[::1] の形の中の「:」はポートでない）
    let port = hostport.rsplit_once(':').filter(|(h, p)| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) && !h.ends_with(':'));
    let addr = if port.is_some() { hostport.to_string() } else { format!("{hostport}:80") };
    Some((addr, hostport.to_string(), path))
}

/// 1 回問い合わせる（body があれば POST）。2xx でない答えも Ok
pub fn request(url: &str, body: Option<&[u8]>, headers: &[(&str, &str)], timeout: Duration) -> Result<Resp, Fail> {
    let (addr, host, path) = target(url).ok_or(Fail::Unreachable)?;
    let end = Instant::now() + timeout;
    let left = || end.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
    let sock = addr.to_socket_addrs().map_err(|_| Fail::Unreachable)?.next().ok_or(Fail::Unreachable)?;
    let mut s = TcpStream::connect_timeout(&sock, left()).map_err(|e| {
        if e.kind() == std::io::ErrorKind::TimedOut {
            Fail::Timeout
        } else {
            Fail::Unreachable
        }
    })?;
    let mut req = format!(
        "{} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: DefectTrace\r\nConnection: close\r\n",
        if body.is_some() { "POST" } else { "GET" }
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    let mut out = req.into_bytes();
    out.extend_from_slice(body.unwrap_or_default());
    let _ = s.set_write_timeout(Some(left()));
    s.write_all(&out).map_err(|_| Fail::Unreachable)?;
    let mut raw = vec![];
    let mut chunk = [0u8; 65536];
    loop {
        if Instant::now() >= end {
            return Err(Fail::Timeout);
        }
        let _ = s.set_read_timeout(Some(left()));
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&chunk[..n]);
                // 本文が揃ったら閉じるのを待たない（Connection: close を聞かずに繋いだままにする相手〈DevTools〉もある）
                if complete(&raw) {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Err(Fail::Timeout),
            Err(_) if !raw.is_empty() => break,
            Err(_) => return Err(Fail::Unreachable),
        }
    }
    parse(&raw).ok_or(Fail::Unreachable)
}

/// 長さか chunked の終わりで、答えが揃ったか（長さの無い答えは閉じるまで）
fn complete(raw: &[u8]) -> bool {
    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else { return false };
    let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
    let rest = &raw[end + 4..];
    if head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked")) {
        return dechunk(rest).is_some();
    }
    head.lines()
        .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
        .is_some_and(|n| rest.len() >= n)
}

/// 答え（状態の行・見出し・本文〈Content-Length・chunked・閉じるまで〉）を読む
fn parse(raw: &[u8]) -> Option<Resp> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let (mut len, mut chunked) = (None, false);
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        if k.trim().eq_ignore_ascii_case("content-length") {
            len = v.trim().parse::<usize>().ok();
        } else if k.trim().eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        }
    }
    let rest = &raw[end + 4..];
    let body = if chunked {
        dechunk(rest)?
    } else {
        match len {
            Some(n) => rest.get(..n)?.to_vec(),
            None => rest.to_vec(),
        }
    };
    Some(Resp { status, body })
}

fn dechunk(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![];
    loop {
        let at = b.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(String::from_utf8_lossy(&b[..at]).split(';').next()?.trim(), 16).ok()?;
        b = &b[at + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(..size)?);
        b = b.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_answers() {
        assert_eq!(target("http://srv/LotDspWeb/x?a#b").unwrap(), ("srv:80".into(), "srv".into(), "/LotDspWeb/x?a".into()));
        assert_eq!(target("HTTP://127.0.0.1:9").unwrap().0, "127.0.0.1:9");
        assert!(target("https://srv/").is_none() && target("srv/x").is_none());
        let r = parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"abcde"[..]));
        let r = parse(b"HTTP/1.0 307 Temporary\r\nContent-Length: 2\r\n\r\nokXX").unwrap();
        assert_eq!((r.status, r.body.as_slice()), (307, &b"ok"[..]));
        assert!(reached(200) && reached(404) && !reached(502));
    }
}
