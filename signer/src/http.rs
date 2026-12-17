//! Minimal HTTP/1.1 listener. One request per connection.
//!
//! The socket is plain HTTP and must stay on loopback. Headers are capped,
//! the body must carry a single `Content-Length`, and the read budget does
//! not reset on each byte.

use crate::engine::{Engine, HttpReply};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_INFLIGHT: usize = 8;
const MAX_HEADER: usize = 4096;
const MAX_BODY: usize = 16 * 1024;
const READ_BUDGET: Duration = Duration::from_secs(5);

pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub fn serve(listener: TcpListener, engine: Arc<Engine>) -> std::io::Result<()> {
    let inflight = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let Ok(stream) = conn else {
            continue;
        };
        if inflight.fetch_add(1, Ordering::Relaxed) >= MAX_INFLIGHT {
            inflight.fetch_sub(1, Ordering::Relaxed);
            drop(stream);
            continue;
        }
        let engine = Arc::clone(&engine);
        let gate = Arc::clone(&inflight);
        thread::spawn(move || {
            let _ = handle_stream(stream, &engine);
            gate.fetch_sub(1, Ordering::Relaxed);
        });
    }
    Ok(())
}

fn handle_stream(mut stream: TcpStream, engine: &Engine) -> Result<(), ()> {
    let _ = stream.set_read_timeout(Some(READ_BUDGET));
    let _ = stream.set_write_timeout(Some(READ_BUDGET));
    let reply = match read_request(&mut stream) {
        Ok(request) => {
            let now = unix_now();
            let decided = engine.handle(
                &request.method,
                &request.path,
                &request.headers,
                &request.body,
                now,
            );
            reply_from(decided)
        }
        Err(ReadFail::TooLarge) => reply_from(HttpReply {
            status: 413,
            body: b"{\"error\":\"payload_too_large\"}\n".to_vec(),
        }),
        Err(ReadFail::Bad) => reply_from(HttpReply {
            status: 400,
            body: b"{\"error\":\"rejected\"}\n".to_vec(),
        }),
    };
    let route = if reply.status == 200 { "ok" } else { "reject" };
    eprintln!("tamtry-signer: status={} route={route}", reply.status);
    stream.write_all(&encode(&reply)).map_err(|_| ())
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

enum ReadFail {
    Bad,
    TooLarge,
}

fn read_request(stream: &mut TcpStream) -> Result<Request, ReadFail> {
    let deadline = Instant::now() + READ_BUDGET;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    let header_end = loop {
        if buf.len() > MAX_HEADER + MAX_BODY {
            return Err(ReadFail::TooLarge);
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(ReadFail::Bad)?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|_| ReadFail::Bad)?;
        let n = stream.read(&mut tmp).map_err(|_| ReadFail::Bad)?;
        if n == 0 {
            return Err(ReadFail::Bad);
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(at) = find_header_end(&buf) {
            break at;
        }
        if buf.len() > MAX_HEADER {
            return Err(ReadFail::TooLarge);
        }
    };
    let head = std::str::from_utf8(&buf[..header_end]).map_err(|_| ReadFail::Bad)?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or(ReadFail::Bad)?;
    let mut parts = request_line.split(' ');
    let method = parts.next().ok_or(ReadFail::Bad)?.to_string();
    let path = parts.next().ok_or(ReadFail::Bad)?.to_string();
    let version = parts.next().ok_or(ReadFail::Bad)?;
    if parts.next().is_some() || (version != "HTTP/1.1" && version != "HTTP/1.0") {
        return Err(ReadFail::Bad);
    }
    if path.contains('?') || path.contains(' ') || method.len() > 16 || path.len() > 64 {
        return Err(ReadFail::Bad);
    }
    let mut headers = Vec::new();
    let mut content_length = None;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(ReadFail::Bad);
        }
        let (name, value) = line.split_once(':').ok_or(ReadFail::Bad)?;
        if name.is_empty()
            || name
                .bytes()
                .any(|b| b.is_ascii_whitespace() || !b.is_ascii())
        {
            return Err(ReadFail::Bad);
        }
        let value = value.trim();
        if value.len() > 1024 || headers.len() >= 32 {
            return Err(ReadFail::Bad);
        }
        if name.eq_ignore_ascii_case("content-length") {
            if content_length.is_some() {
                return Err(ReadFail::Bad);
            }
            let len: usize = value.parse().map_err(|_| ReadFail::Bad)?;
            content_length = Some(len);
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(ReadFail::Bad);
        }
        headers.push((name.to_string(), value.to_string()));
    }
    let Some(len) = content_length else {
        if method == "GET" {
            return Ok(Request {
                method,
                path,
                headers,
                body: Vec::new(),
            });
        }
        return Err(ReadFail::Bad);
    };
    if len > MAX_BODY {
        return Err(ReadFail::TooLarge);
    }
    let mut body = buf[header_end + 4..].to_vec();
    if body.len() > len {
        return Err(ReadFail::Bad);
    }
    while body.len() < len {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(ReadFail::Bad)?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|_| ReadFail::Bad)?;
        let n = stream.read(&mut tmp).map_err(|_| ReadFail::Bad)?;
        if n == 0 {
            return Err(ReadFail::Bad);
        }
        let take = n.min(len - body.len());
        body.extend_from_slice(&tmp[..take]);
        if take != n {
            return Err(ReadFail::Bad);
        }
    }
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

fn reply_from(reply: HttpReply) -> HttpResponse {
    HttpResponse {
        status: reply.status,
        body: reply.body,
    }
}

fn encode(reply: &HttpResponse) -> Vec<u8> {
    let reason = match reply.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        status = reply.status,
        len = reply.body.len(),
    );
    let mut out = head.into_bytes();
    out.extend_from_slice(&reply.body);
    out
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
