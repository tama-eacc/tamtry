//! Small helpers: hex, keccak, dates, constant-time token check.

use crate::error::AuthError;
use sha3::{Digest, Keccak256};
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

pub fn hex_decode(input: &str) -> Result<Vec<u8>, AuthError> {
    let s = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))
        .unwrap_or(input);
    // Canonical messages are a few hundred bytes. 4096 hex chars is 2 KiB.
    if s.is_empty() || !s.len().is_multiple_of(2) || s.len() > 4096 {
        return Err(AuthError::BadRequest);
    }
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AuthError::BadRequest);
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hi = hex_val(bytes[i])?;
        let lo = hex_val(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn hex_val(b: u8) -> Result<u8, AuthError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(AuthError::BadRequest),
    }
}

pub fn keccak256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Keccak256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Hash used only to compare a secret without `==` on the secret bytes.
pub fn token_hash(secret: &str) -> [u8; 32] {
    let mut hasher = Keccak256::new();
    hasher.update(b"tamtry-token-v1");
    hasher.update(secret.as_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn token_matches(expected: &[u8; 32], provided: &str) -> bool {
    let got = token_hash(provided);
    bool::from(expected.ct_eq(&got))
}

/// Bearer and watcher tokens. Printable, no spaces, no header injection.
pub fn valid_token(token: &str) -> bool {
    let len = token.len();
    (16..=256).contains(&len)
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
}

pub struct SecretString(String);

impl SecretString {
    pub fn new(value: String) -> Result<Self, AuthError> {
        if !valid_token(&value) {
            return Err(AuthError::Unavailable);
        }
        Ok(Self(value))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretString")
    }
}

pub fn unix_to_rfc3339(secs: i64) -> Result<String, AuthError> {
    if secs < 0 {
        return Err(AuthError::Clock);
    }
    let days = secs / 86_400;
    let tod = (secs % 86_400) as u32;
    let (year, month, day) = civil_from_days(days).ok_or(AuthError::Clock)?;
    if !(1970..=9999).contains(&year) {
        return Err(AuthError::Clock);
    }
    let hour = tod / 3600;
    let minute = (tod % 3600) / 60;
    let second = tod % 60;
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

/// Howard Hinnant's civil_from_days. `days` is days since 1970-01-01.
fn civil_from_days(days_since_epoch: i64) -> Option<(i32, u32, u32)> {
    let z = days_since_epoch.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let doe = u64::try_from(doe).ok()?;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let year = i64::try_from(yoe)
        .ok()?
        .checked_add(era.checked_mul(400)?)?;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 {
        year.checked_add(1)?
    } else {
        year
    };
    let year = i32::try_from(year).ok()?;
    Some((year, u32::try_from(month).ok()?, u32::try_from(day).ok()?))
}

/// Rate-limit key for a client address. IPv4 is keyed per address. IPv6 is
/// keyed per /64, because one host usually controls a whole /64 and could
/// otherwise rotate through addresses to skip the per-client limit and fill
/// the bounded rate-limit map.
pub fn ip_key(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V4(v4) => format!("4:{v4}"),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                format!("4:{v4}")
            } else {
                let s = v6.segments();
                format!("6:{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        }
    }
}

pub fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_known_instant() {
        assert_eq!(unix_to_rfc3339(0).unwrap(), "1970-01-01T00:00:00Z");
        assert_eq!(
            unix_to_rfc3339(1_700_000_000).unwrap(),
            "2023-11-14T22:13:20Z"
        );
    }

    #[test]
    fn token_compare_rejects_a_different_value() {
        let expected = token_hash("correct-token-value");
        assert!(token_matches(&expected, "correct-token-value"));
        assert!(!token_matches(&expected, "correct-token-valuE"));
        assert!(!token_matches(&expected, ""));
        assert!(!token_matches(&expected, "correct-token-value-extra"));
    }

    #[test]
    fn ipv6_clients_share_one_key_per_64() {
        let a: std::net::IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let b: std::net::IpAddr = "2001:db8:1:2:ffff:ffff:ffff:ffff".parse().unwrap();
        let c: std::net::IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(ip_key(a), ip_key(b));
        assert_ne!(ip_key(a), ip_key(c));
        assert_eq!(ip_key(a), "6:2001:db8:1:2::/64");
        let mapped: std::net::IpAddr = "::ffff:192.0.2.7".parse().unwrap();
        assert_eq!(ip_key(mapped), "4:192.0.2.7");
    }
}
