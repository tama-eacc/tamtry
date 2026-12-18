//! RPC URL checks. Mainnet is refused unless the caller opts in.
//! Cleartext HTTP is limited to a loopback host.

use crate::UsageError;

/// Genesis hash of Solana mainnet-beta. A public chain constant.
pub const MAINNET_GENESIS: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

pub fn is_mainnet_genesis(hash: &str) -> bool {
    hash.trim() == MAINNET_GENESIS
}

/// True when the URL text itself names mainnet. This runs before any request.
pub fn rpc_url_is_mainnet(url: &str) -> bool {
    url.to_ascii_lowercase().contains("mainnet")
}

pub fn validate_rpc_url(url: &str) -> Result<(), UsageError> {
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return Err(UsageError::RpcUrl);
    }
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(UsageError::RpcUrl);
    };
    if rest.is_empty() || rest.contains('@') {
        return Err(UsageError::RpcUrl);
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_name(authority).ok_or(UsageError::RpcUrl)?;
    if host.is_empty() {
        return Err(UsageError::RpcUrl);
    }
    if !secure && !loopback_host(host) {
        return Err(UsageError::RpcUrl);
    }
    Ok(())
}

fn host_name(authority: &str) -> Option<&str> {
    if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &rest[..end];
        if host.is_empty() {
            return None;
        }
        return Some(host);
    }
    if authority.matches(':').count() > 1 {
        return None;
    }
    let host = authority.split(':').next().unwrap_or("");
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

fn loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_devnet_is_accepted_and_mainnet_is_detected() {
        validate_rpc_url("https://api.devnet.solana.com").unwrap();
        validate_rpc_url("https://rpc.example.com/solana").unwrap();
        assert!(!rpc_url_is_mainnet("https://api.devnet.solana.com"));
        assert!(rpc_url_is_mainnet("https://api.mainnet-beta.solana.com"));
        assert!(rpc_url_is_mainnet("https://rpc.example.com/solana/Mainnet"));
        assert!(is_mainnet_genesis(MAINNET_GENESIS));
        assert!(!is_mainnet_genesis(
            "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG"
        ));
    }

    #[test]
    fn http_is_only_loopback_and_userinfo_is_refused() {
        validate_rpc_url("http://127.0.0.1:8899").unwrap();
        validate_rpc_url("http://localhost:8899").unwrap();
        validate_rpc_url("http://[::1]:8899").unwrap();
        assert!(validate_rpc_url("http://api.devnet.solana.com").is_err());
        assert!(validate_rpc_url("https://user:secret@rpc.example.com").is_err());
        assert!(validate_rpc_url("api.devnet.solana.com").is_err());
        assert!(validate_rpc_url("https://").is_err());
        assert!(validate_rpc_url("https://api.devnet.solana.com extra").is_err());
    }
}
