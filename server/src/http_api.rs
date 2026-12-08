//! Small HTTP/1.1 front. TLS is terminated by a reverse proxy; this listener is
//! plain HTTP and must not be exposed directly.
//!
//! Client bodies are generic codes. Logs are `status` plus a static route name.
//! User input, signatures, tokens, and internal error variants are not logged.

use crate::error::AuthError;
use crate::service::{ChallengeInput, ConfirmRequest, LaunchInput, LaunchService, PairDeposit};
use crate::util::token_matches;
use serde::Deserialize;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_INFLIGHT: usize = 64;
const MAX_HEADERS: usize = 4096;

pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub fn log_line(status: u16, route: &'static str) -> String {
    format!("request status={status} route={route}")
}

pub fn serve(listener: TcpListener, service: Arc<LaunchService>) -> std::io::Result<()> {
    let inflight = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let stream = match conn {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        if inflight.fetch_add(1, Ordering::Relaxed) >= MAX_INFLIGHT {
            inflight.fetch_sub(1, Ordering::Relaxed);
            drop(stream);
            continue;
        }
        let svc = Arc::clone(&service);
        let gate = Arc::clone(&inflight);
        thread::spawn(move || {
            let _ = handle_stream(stream, &svc);
            gate.fetch_sub(1, Ordering::Relaxed);
        });
    }
    Ok(())
}

fn handle_stream(mut stream: TcpStream, service: &LaunchService) -> Result<(), ()> {
    let timeout = service.read_timeout();
    stream.set_read_timeout(Some(timeout)).map_err(|_| ())?;
    stream.set_write_timeout(Some(timeout)).map_err(|_| ())?;
    let peer = stream
        .peer_addr()
        .map(|a| a.ip())
        .unwrap_or(IpAddr::from([0, 0, 0, 0]));
    let response = match read_http(&mut stream, service.body_max(), timeout) {
        Ok(parts) => handle_request(
            service,
            peer,
            &parts.method,
            &parts.path,
            &parts.headers,
            &parts.body,
        ),
        Err(fail) => {
            let err = match fail {
                ReadFail::TooLarge => AuthError::PayloadTooLarge,
                ReadFail::Timeout => AuthError::Unavailable,
                ReadFail::Bad => AuthError::BadRequest,
            };
            let _ = service.observe_ip(peer);
            error_response(err)
        }
    };
    let bytes = encode_response(&response);
    stream.write_all(&bytes).map_err(|_| ())?;
    Ok(())
}

struct Parts {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

enum ReadFail {
    Bad,
    Timeout,
    TooLarge,
}

/// Shrinks the socket read timeout to what is left of the whole-request
/// budget. Without this, a client that sends one byte just inside each read
/// timeout (slowloris) could hold one of the `MAX_INFLIGHT` slots for
/// `(MAX_HEADERS + body_max) * timeout`, and 64 such clients would stop the
/// service.
fn arm_deadline(stream: &TcpStream, deadline: Instant) -> Result<(), ReadFail> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left < Duration::from_millis(1) {
        return Err(ReadFail::Timeout);
    }
    stream.set_read_timeout(Some(left)).map_err(|_| ReadFail::Bad)
}

/// The whole request (head and body) must arrive within `timeout`.
fn read_http(
    stream: &mut TcpStream,
    body_max: usize,
    timeout: Duration,
) -> Result<Parts, ReadFail> {
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 512];
    let header_end = loop {
        if buf.len() > MAX_HEADERS + body_max {
            return Err(ReadFail::TooLarge);
        }
        arm_deadline(stream, deadline)?;
        match stream.read(&mut tmp) {
            Ok(0) => return Err(ReadFail::Bad),
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_header_end(&buf) {
                    break pos;
                }
                if buf.len() > MAX_HEADERS {
                    return Err(ReadFail::TooLarge);
                }
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::TimedOut
                    || err.kind() == std::io::ErrorKind::WouldBlock =>
            {
                return Err(ReadFail::Timeout);
            }
            Err(_) => return Err(ReadFail::Bad),
        }
    };
    let head = std::str::from_utf8(&buf[..header_end]).map_err(|_| ReadFail::Bad)?;
    let mut lines = head.split("\r\n");
    let request = lines.next().ok_or(ReadFail::Bad)?;
    if request.len() > 256 {
        return Err(ReadFail::Bad);
    }
    let mut pieces = request.split(' ');
    let method = pieces.next().unwrap_or("").to_string();
    let path = pieces.next().unwrap_or("").to_string();
    let version = pieces.next().unwrap_or("");
    if pieces.next().is_some() || version != "HTTP/1.1" {
        return Err(ReadFail::Bad);
    }
    let mut headers = Vec::new();
    let mut content_length = None;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if headers.len() >= 32 || line.len() > 512 {
            return Err(ReadFail::Bad);
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(ReadFail::Bad);
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        if name.is_empty() || name.bytes().any(|b| b.is_ascii_control() || b == b' ') {
            return Err(ReadFail::Bad);
        }
        if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
            return Err(ReadFail::Bad);
        }
        if name == "content-length" {
            if content_length.is_some() {
                return Err(ReadFail::Bad);
            }
            let len: usize = value.parse().map_err(|_| ReadFail::Bad)?;
            content_length = Some(len);
        }
        if name == "transfer-encoding" {
            return Err(ReadFail::Bad);
        }
        headers.push((name, value.to_string()));
    }
    let mut body = buf[header_end + 4..].to_vec();
    let need = content_length.unwrap_or(0);
    if need > body_max {
        return Err(ReadFail::TooLarge);
    }
    while body.len() < need {
        arm_deadline(stream, deadline)?;
        match stream.read(&mut tmp) {
            Ok(0) => return Err(ReadFail::Bad),
            Ok(n) => {
                let take = n.min(need - body.len());
                body.extend_from_slice(&tmp[..take]);
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::TimedOut
                    || err.kind() == std::io::ErrorKind::WouldBlock =>
            {
                return Err(ReadFail::Timeout)
            }
            Err(_) => return Err(ReadFail::Bad),
        }
    }
    body.truncate(need);
    Ok(Parts {
        method,
        path,
        headers,
        body,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Client address used for rate limits.
///
/// `X-Forwarded-For` is read only when the TCP peer is the single configured
/// proxy. The rightmost hop is that proxy's client. Every other peer is used
/// as itself, and the header is ignored.
pub fn client_ip(
    peer: IpAddr,
    headers: &[(String, String)],
    trusted_proxy: Option<IpAddr>,
) -> IpAddr {
    let Some(proxy) = trusted_proxy else {
        return peer;
    };
    if peer != proxy {
        return peer;
    }
    let Some(value) = header(headers, "x-forwarded-for") else {
        return peer;
    };
    let Some(hop) = value.rsplit(',').next() else {
        return peer;
    };
    hop.trim().parse::<IpAddr>().unwrap_or(peer)
}

pub fn handle_request(
    service: &LaunchService,
    peer: IpAddr,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> HttpResponse {
    let peer = client_ip(peer, headers, service.trusted_proxy());
    if path.len() > 64 || path.contains('?') || !path.starts_with('/') {
        let _ = service.observe_ip(peer);
        return finish(
            service,
            headers,
            404,
            "unknown",
            b"{\"error\":\"bad_request\"}\n",
        );
    }
    if let Some(denied) = origin_block(service, headers) {
        return denied;
    }
    let route = match (method, path) {
        ("GET", "/healthz") => {
            return finish(service, headers, 200, "healthz", b"{\"ok\":true}\n");
        }
        ("OPTIONS", _) => {
            return finish(service, headers, 204, "options", b"");
        }
        ("POST", "/v1/challenge") => "challenge",
        ("POST", "/v1/launch") => "launch",
        ("POST", "/v1/launch/confirm") => "confirm",
        ("POST", _) => {
            let _ = service.observe_ip(peer);
            return finish(
                service,
                headers,
                404,
                "unknown",
                b"{\"error\":\"bad_request\"}\n",
            );
        }
        _ => {
            let _ = service.observe_ip(peer);
            return finish(
                service,
                headers,
                405,
                "unknown",
                b"{\"error\":\"bad_request\"}\n",
            );
        }
    };
    if body.len() > service.body_max() {
        let _ = service.observe_ip(peer);
        return finish(
            service,
            headers,
            413,
            route,
            AuthError::PayloadTooLarge.client_body().as_slice(),
        );
    }
    if !json_content(headers) {
        let _ = service.observe_ip(peer);
        return finish(
            service,
            headers,
            400,
            route,
            AuthError::BadRequest.client_body().as_slice(),
        );
    }
    match route {
        "challenge" => match parse_challenge(body) {
            Ok(input) => match service.challenge(input, peer) {
                Ok(issued) => json_response(service, headers, 200, route, &issued),
                Err(err) => error_finish(service, headers, route, err),
            },
            Err(err) => {
                let _ = service.observe_ip(peer);
                error_finish(service, headers, route, err)
            }
        },
        "launch" => match parse_launch(body) {
            Ok(input) => match service.authorize(input, peer) {
                Ok(auth) => json_response(service, headers, 200, route, &auth),
                Err(err) => error_finish(service, headers, route, err),
            },
            Err(err) => {
                let _ = service.observe_ip(peer);
                error_finish(service, headers, route, err)
            }
        },
        "confirm" => {
            let _ = service.observe_ip(peer);
            match authorize_watcher(service, headers) {
                Ok(()) => match serde_json::from_slice::<ConfirmRequest>(body) {
                    Ok(report) => match service.confirm(report) {
                        Ok(()) => finish(service, headers, 200, route, b"{\"ok\":true}\n"),
                        Err(err) => error_finish(service, headers, route, err),
                    },
                    Err(_) => error_finish(service, headers, route, AuthError::BadRequest),
                },
                Err(err) => error_finish(service, headers, route, err),
            }
        }
        _ => error_finish(service, headers, route, AuthError::BadRequest),
    }
}

pub(crate) fn json_response<T: serde::Serialize>(
    service: &LaunchService,
    headers: &[(String, String)],
    status: u16,
    route: &'static str,
    value: &T,
) -> HttpResponse {
    let Ok(mut body) = serde_json::to_vec(value) else {
        return error_finish(service, headers, route, AuthError::Unavailable);
    };
    body.push(b'\n');
    finish(service, headers, status, route, &body)
}

fn error_finish(
    service: &LaunchService,
    headers: &[(String, String)],
    route: &'static str,
    err: AuthError,
) -> HttpResponse {
    let body = err.client_body();
    finish(service, headers, err.status(), route, &body)
}

fn finish(
    service: &LaunchService,
    request_headers: &[(String, String)],
    status: u16,
    route: &'static str,
    body: &[u8],
) -> HttpResponse {
    eprintln!("{}", log_line(status, route));
    let mut headers = security_headers();
    if let Some(origin) = header(request_headers, "origin") {
        if service.origins().iter().any(|allowed| allowed == origin) {
            headers.push((
                "access-control-allow-origin".to_string(),
                origin.to_string(),
            ));
            headers.push(("vary".to_string(), "origin".to_string()));
            headers.push((
                "access-control-allow-methods".to_string(),
                "GET, POST, OPTIONS".to_string(),
            ));
            headers.push((
                "access-control-allow-headers".to_string(),
                "content-type".to_string(),
            ));
            headers.push(("access-control-max-age".to_string(), "600".to_string()));
        }
    }
    headers.push(("content-type".to_string(), "application/json".to_string()));
    headers.push(("content-length".to_string(), body.len().to_string()));
    headers.push(("connection".to_string(), "close".to_string()));
    HttpResponse {
        status,
        headers,
        body: body.to_vec(),
    }
}

fn origin_block(service: &LaunchService, headers: &[(String, String)]) -> Option<HttpResponse> {
    let origin = header(headers, "origin")?;
    if service.origins().iter().any(|allowed| allowed == origin) {
        return None;
    }
    Some(finish(
        service,
        &[],
        403,
        "origin",
        AuthError::OriginDenied.client_body().as_slice(),
    ))
}

fn security_headers() -> Vec<(String, String)> {
    [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
        (
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'",
        ),
        (
            "permissions-policy",
            "accelerometer=(), camera=(), geolocation=(), gyroscope=(), microphone=(), payment=()",
        ),
        ("x-permitted-cross-domain-policies", "none"),
        (
            "strict-transport-security",
            "max-age=31536000; includeSubDomains",
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

fn error_response(err: AuthError) -> HttpResponse {
    eprintln!("{}", log_line(err.status(), "reject"));
    let body = err.client_body();
    let mut headers = security_headers();
    headers.push(("content-type".to_string(), "application/json".to_string()));
    headers.push(("content-length".to_string(), body.len().to_string()));
    headers.push(("connection".to_string(), "close".to_string()));
    HttpResponse {
        status: err.status(),
        headers,
        body,
    }
}

fn authorize_watcher(
    service: &LaunchService,
    headers: &[(String, String)],
) -> Result<(), AuthError> {
    let Some(expected) = service.watcher() else {
        return Err(AuthError::Unavailable);
    };
    let provided = bearer(headers).unwrap_or("");
    if token_matches(expected, provided) {
        Ok(())
    } else {
        Err(AuthError::Unauthorized)
    }
}

fn bearer(headers: &[(String, String)]) -> Option<&str> {
    let mut found = None;
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("authorization") {
            if found.is_some() {
                return None;
            }
            found = Some(value.as_str());
        }
    }
    let value = found?;
    let (scheme, rest) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let rest = rest.trim();
    if rest.is_empty() || rest.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    Some(rest)
}

fn json_content(headers: &[(String, String)]) -> bool {
    match header(headers, "content-type") {
        Some(value) => {
            let base = value.split(';').next().unwrap_or("").trim();
            base.eq_ignore_ascii_case("application/json")
        }
        None => false,
    }
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let mut found = None;
    for (key, value) in headers {
        if key.eq_ignore_ascii_case(name) {
            if found.is_some() {
                return None;
            }
            found = Some(value.as_str());
        }
    }
    found
}

fn encode_response(response: &HttpResponse) -> Vec<u8> {
    let reason = reason(response.status);
    let mut out = format!("HTTP/1.1 {} {reason}\r\n", response.status).into_bytes();
    for (name, value) in &response.headers {
        if name.bytes().any(|b| b.is_ascii_control()) || value.bytes().any(|b| b.is_ascii_control())
        {
            continue;
        }
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(&response.body);
    out
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChallengeBody {
    chain: String,
    creator: String,
    coin: String,
    pair_asset: String,
    name: String,
    ticker: String,
    #[serde(deserialize_with = "de_u64")]
    supply: u64,
    #[serde(deserialize_with = "de_pair_deposit")]
    pair_deposit: PairDeposit,
    metadata_uri: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchBody {
    chain: String,
    creator: String,
    coin: String,
    pair_asset: String,
    name: String,
    ticker: String,
    #[serde(deserialize_with = "de_u64")]
    supply: u64,
    #[serde(deserialize_with = "de_pair_deposit")]
    pair_deposit: PairDeposit,
    challenge_nonce: String,
    creator_signature: String,
}

fn parse_challenge(body: &[u8]) -> Result<ChallengeInput, AuthError> {
    let parsed: ChallengeBody = serde_json::from_slice(body).map_err(|_| AuthError::BadRequest)?;
    Ok(ChallengeInput {
        chain: parsed.chain,
        creator: parsed.creator,
        coin: parsed.coin,
        pair_asset: parsed.pair_asset,
        name: parsed.name,
        ticker: parsed.ticker,
        supply: parsed.supply,
        pair_deposit: parsed.pair_deposit,
        metadata_uri: parsed.metadata_uri,
    })
}

fn parse_launch(body: &[u8]) -> Result<LaunchInput, AuthError> {
    let parsed: LaunchBody = serde_json::from_slice(body).map_err(|_| AuthError::BadRequest)?;
    Ok(LaunchInput {
        chain: parsed.chain,
        creator: parsed.creator,
        coin: parsed.coin,
        pair_asset: parsed.pair_asset,
        name: parsed.name,
        ticker: parsed.ticker,
        supply: parsed.supply,
        pair_deposit: parsed.pair_deposit,
        challenge_nonce: parsed.challenge_nonce,
        creator_signature: parsed.creator_signature,
    })
}

fn de_pair_deposit<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<PairDeposit, D::Error> {
    struct Visit;
    impl<'de> serde::de::Visitor<'de> for Visit {
        type Value = PairDeposit;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("unsigned integer")
        }
        fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<PairDeposit, E> {
            Ok(PairDeposit::from_u64(value))
        }
        fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<PairDeposit, E> {
            let value = u64::try_from(value).map_err(|_| E::custom("range"))?;
            Ok(PairDeposit::from_u64(value))
        }
        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<PairDeposit, E> {
            PairDeposit::parse_decimal(value).map_err(|_| E::custom("range"))
        }
        fn visit_f64<E: serde::de::Error>(self, _value: f64) -> Result<PairDeposit, E> {
            Err(E::custom("range"))
        }
    }
    deserializer.deserialize_any(Visit)
}

fn de_u64<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    struct Visit;
    impl<'de> serde::de::Visitor<'de> for Visit {
        type Value = u64;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("unsigned integer")
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<u64, E> {
            Ok(v)
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<u64, E> {
            u64::try_from(v).map_err(|_| E::custom("range"))
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<u64, E> {
            parse_u64(v).map_err(|_| E::custom("range"))
        }
        fn visit_f64<E: serde::de::Error>(self, _v: f64) -> Result<u64, E> {
            Err(E::custom("range"))
        }
    }
    deserializer.deserialize_any(Visit)
}

fn parse_u64(v: &str) -> Result<u64, ()> {
    if v.is_empty() || v.len() > 20 || !v.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    if v.len() > 1 && v.starts_with('0') {
        return Err(());
    }
    v.parse().map_err(|_| ())
}

#[cfg(test)]
mod deadline_tests {
    use super::{read_http, ReadFail};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    /// A client that trickles one byte at a time, each well inside the per-read
    /// timeout, must still be cut off once the whole-request budget is spent.
    #[test]
    fn slow_client_is_cut_off_at_the_request_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            for _ in 0..40 {
                if stream.write_all(b"G").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let (mut server, _) = listener.accept().unwrap();
        let started = Instant::now();
        let result = read_http(&mut server, 1024, Duration::from_millis(500));
        let took = started.elapsed();
        assert!(matches!(result, Err(ReadFail::Timeout)));
        assert!(took < Duration::from_millis(1500), "took {took:?}");
        drop(server);
        client.join().unwrap();
    }

    #[test]
    fn prompt_request_is_read() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .write_all(b"POST /v1/challenge HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}")
                .unwrap();
        });
        let (mut server, _) = listener.accept().unwrap();
        let parts = read_http(&mut server, 1024, Duration::from_secs(2))
            .unwrap_or_else(|_| panic!("request"));
        assert_eq!(parts.method, "POST");
        assert_eq!(parts.path, "/v1/challenge");
        assert_eq!(parts.body, b"{}");
        client.join().unwrap();
    }
}
