//! Reservations, confirmed launches, challenges, and used nonces.
//!
//! One mutex in [`crate::service::LaunchService`] wraps every check-and-write.
//! Two concurrent requests for the same normalized name cannot both reserve it.

use crate::address::Chain;
use crate::config::Limits;
use crate::error::AuthError;
use crate::util::hex_encode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_CHALLENGES: usize = 10_000;
pub const MAX_NONCES: usize = 1_000_000;
pub const COOLDOWN_SECS: i64 = tamtry_message::COOLDOWN_SECS;
pub const AUTHORIZATION_TTL_SECS: i64 = tamtry_message::SIGNATURE_TTL_SECS;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileModel {
    version: u32,
    challenges: BTreeMap<String, ChallengeRec>,
    reservations: BTreeMap<String, ReservationRec>,
    confirmed: BTreeMap<String, ConfirmedRec>,
    nonces: BTreeMap<String, i64>,
    rate_ip: BTreeMap<String, Vec<i64>>,
    rate_wallet: BTreeMap<String, Vec<i64>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChallengeRec {
    pub chain: Chain,
    pub creator_hex: String,
    pub coin_hex: String,
    pub pair_hex: String,
    pub name: String,
    pub ticker: String,
    pub supply: u64,
    #[serde(deserialize_with = "de_deposit", serialize_with = "ser_deposit")]
    pub deposit: String,
    #[serde(default)]
    pub metadata_uri: String,
    pub message: String,
    pub expiry: i64,
    pub used: bool,
    pub ip_key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReservationRec {
    pub chain: Chain,
    pub creator_hex: String,
    pub coin_hex: String,
    pub name: String,
    pub ticker: String,
    pub nonce_hex: String,
    pub issued_at: i64,
    pub expiry: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmedRec {
    chain: Chain,
    coin_hex: String,
    confirmed_at: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Memory {
    challenges: BTreeMap<String, ChallengeRec>,
    reservations: BTreeMap<String, ReservationRec>,
    confirmed: BTreeMap<String, ConfirmedRec>,
    nonces: BTreeMap<String, i64>,
    rate_ip: BTreeMap<String, Vec<i64>>,
    rate_wallet: BTreeMap<String, Vec<i64>>,
}

impl Memory {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AuthError> {
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(AuthError::Store);
        }
        let file: FileModel = serde_json::from_slice(bytes).map_err(|_| AuthError::Store)?;
        if file.version != 1 {
            return Err(AuthError::Store);
        }
        Ok(Self {
            challenges: file.challenges,
            reservations: file.reservations,
            confirmed: file.confirmed,
            nonces: file.nonces,
            rate_ip: file.rate_ip,
            rate_wallet: file.rate_wallet,
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, AuthError> {
        let file = FileModel {
            version: 1,
            challenges: self.challenges.clone(),
            reservations: self.reservations.clone(),
            confirmed: self.confirmed.clone(),
            nonces: self.nonces.clone(),
            rate_ip: self.rate_ip.clone(),
            rate_wallet: self.rate_wallet.clone(),
        };
        serde_json::to_vec(&file).map_err(|_| AuthError::Store)
    }

    pub fn hit_ip(&mut self, ip_key: &str, now: i64, limits: &Limits) -> Result<(), AuthError> {
        hit(
            &mut self.rate_ip,
            ip_key,
            now,
            limits.ip_requests,
            limits.ip_window_secs,
        )
    }

    pub fn challenge_message(&self, nonce_hex: &str) -> Option<String> {
        self.challenges.get(nonce_hex).map(|c| c.message.clone())
    }

    pub fn challenge_uri(&self, nonce_hex: &str) -> Option<String> {
        self.challenges
            .get(nonce_hex)
            .map(|c| c.metadata_uri.clone())
    }

    pub fn insert_challenge(
        &mut self,
        nonce_hex: String,
        rec: ChallengeRec,
        limits: &Limits,
        now: i64,
    ) -> Result<(), AuthError> {
        self.purge(now);
        if self.nonces.contains_key(&nonce_hex) {
            return Err(AuthError::NonceReuse);
        }
        if self.nonces.len() >= MAX_NONCES {
            return Err(AuthError::Unavailable);
        }
        let open_ip = self
            .challenges
            .values()
            .filter(|c| !c.used && c.expiry > now && c.ip_key == rec.ip_key)
            .count();
        if open_ip >= limits.max_challenges_per_ip as usize {
            return Err(AuthError::ChallengeCap);
        }
        let open_all = self
            .challenges
            .values()
            .filter(|c| !c.used && c.expiry > now)
            .count();
        if open_all >= MAX_CHALLENGES {
            return Err(AuthError::ChallengeCap);
        }
        self.nonces.insert(nonce_hex.clone(), rec.expiry);
        self.challenges.insert(nonce_hex, rec);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn begin(
        &mut self,
        now: i64,
        limits: &Limits,
        nonce: [u8; 32],
        challenge_nonce: &str,
        chain: Chain,
        creator_hex: &str,
        coin_hex: &str,
        pair_hex: &str,
        name: &str,
        ticker: &str,
        supply: u64,
        deposit: &str,
    ) -> Result<ReservationRec, AuthError> {
        let Some(existing) = self.challenges.get(challenge_nonce) else {
            return Err(AuthError::Unauthorized);
        };
        if existing.used {
            return Err(AuthError::ChallengeUsed);
        }
        if now >= existing.expiry {
            return Err(AuthError::ChallengeExpired);
        }
        if existing.chain != chain
            || existing.creator_hex != creator_hex
            || existing.coin_hex != coin_hex
            || existing.pair_hex != pair_hex
            || existing.name != name
            || existing.ticker != ticker
            || existing.supply != supply
            || existing.deposit != deposit
        {
            return Err(AuthError::ChallengeMismatch);
        }
        self.purge(now);
        let wallet_key = format!("{chain:?}:{creator_hex}");
        hit(
            &mut self.rate_wallet,
            &wallet_key,
            now,
            limits.creator_requests,
            limits.creator_window_secs,
        )?;
        let open = self
            .reservations
            .values()
            .filter(|r| r.chain == chain && r.creator_hex == creator_hex && r.expiry > now)
            .count();
        if open >= limits.max_open_reservations as usize {
            return Err(AuthError::ReservationCap);
        }
        let id = identity_key(name, ticker);
        if let Some(conf) = self.confirmed.get(&id) {
            match conf.confirmed_at.checked_add(COOLDOWN_SECS) {
                Some(ready) if now >= ready => {}
                Some(_) => return Err(AuthError::NameCooldown),
                None => return Err(AuthError::NameCooldown),
            }
        }
        if let Some(res) = self.reservations.get(&id) {
            if now < res.expiry {
                return Err(AuthError::NameReserved);
            }
        }
        let expiry = now
            .checked_add(AUTHORIZATION_TTL_SECS)
            .ok_or(AuthError::Clock)?;
        let nonce_hex = hex_encode(&nonce);
        if self.nonces.contains_key(&nonce_hex) {
            return Err(AuthError::NonceReuse);
        }
        if self.nonces.len() >= MAX_NONCES {
            return Err(AuthError::Unavailable);
        }
        self.nonces.insert(nonce_hex.clone(), expiry);
        if let Some(ch) = self.challenges.get_mut(challenge_nonce) {
            ch.used = true;
        }
        let rec = ReservationRec {
            chain,
            creator_hex: creator_hex.to_string(),
            coin_hex: coin_hex.to_string(),
            name: name.to_string(),
            ticker: ticker.to_string(),
            nonce_hex,
            issued_at: now,
            expiry,
        };
        self.reservations.insert(id, rec.clone());
        Ok(rec)
    }

    pub fn rollback(&mut self, name: &str, ticker: &str) {
        self.reservations.remove(&identity_key(name, ticker));
    }

    pub fn confirm(
        &mut self,
        now: i64,
        chain: Chain,
        name: &str,
        ticker: &str,
        coin_hex: &str,
        confirmed_at: i64,
    ) -> Result<(), AuthError> {
        let id = identity_key(name, ticker);
        if let Some(conf) = self.confirmed.get(&id) {
            match conf.confirmed_at.checked_add(COOLDOWN_SECS) {
                Some(ready) if now >= ready => {}
                _ => return Err(AuthError::NameCooldown),
            }
        }
        let Some(res) = self.reservations.get(&id) else {
            return Err(AuthError::ConfirmMismatch);
        };
        if now >= res.expiry || res.chain != chain || res.coin_hex != coin_hex {
            return Err(AuthError::ConfirmMismatch);
        }
        let issued_at = res.issued_at;
        if confirmed_at < issued_at || confirmed_at > now {
            return Err(AuthError::ConfirmWindow);
        }
        let confirmed_at = confirmed_at.max(issued_at);
        self.confirmed.insert(
            id.clone(),
            ConfirmedRec {
                chain,
                coin_hex: coin_hex.to_string(),
                confirmed_at,
            },
        );
        self.reservations.remove(&id);
        Ok(())
    }

    fn purge(&mut self, now: i64) {
        self.challenges.retain(|_, c| c.expiry > now);
        self.reservations.retain(|_, r| r.expiry > now);
        self.confirmed
            .retain(|_, c| match c.confirmed_at.checked_add(COOLDOWN_SECS) {
                Some(ready) => now < ready,
                None => true,
            });
        for hits in self.rate_ip.values_mut() {
            let window = 3600;
            hits.retain(|t| now.saturating_sub(*t) < window);
        }
        self.rate_ip.retain(|_, hits| !hits.is_empty());
        for hits in self.rate_wallet.values_mut() {
            let window = 3600;
            hits.retain(|t| now.saturating_sub(*t) < window);
        }
        self.rate_wallet.retain(|_, hits| !hits.is_empty());
        // Expired messages are already rejected. Dropping the nonce here keeps
        // the cap from sticking. The Solana nonce account is the once-only
        // on-chain guard. A nonce already sent to a signer stays in the
        // append-only issued-nonce file, which this purge does not touch.
        self.nonces.retain(|_, expiry| *expiry > now);
    }
}

pub fn de_deposit<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    struct Visit;
    impl<'de> serde::de::Visitor<'de> for Visit {
        type Value = String;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("decimal deposit")
        }
        fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<String, E> {
            Ok(value.to_string())
        }
        fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<String, E> {
            let value = u64::try_from(value).map_err(|_| E::custom("range"))?;
            Ok(value.to_string())
        }
        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<String, E> {
            if tamtry_message::parse_uint256_decimal(value).is_none() {
                return Err(E::custom("range"));
            }
            Ok(value.to_string())
        }
    }
    deserializer.deserialize_any(Visit)
}

fn ser_deposit<S: serde::Serializer>(value: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(value)
}

fn identity_key(name: &str, ticker: &str) -> String {
    format!("{ticker}\n{name}")
}

const MAX_RATE_KEYS: usize = 8192;

fn hit(
    map: &mut BTreeMap<String, Vec<i64>>,
    key: &str,
    now: i64,
    limit: u32,
    window: i64,
) -> Result<(), AuthError> {
    if limit == 0 || window <= 0 {
        return Err(AuthError::RateLimited);
    }
    if !map.contains_key(key) && map.len() >= MAX_RATE_KEYS {
        // Drop keys whose hits have all aged out of this window before
        // refusing a new client, so stale entries cannot keep the map full.
        map.retain(|_, hits| hits.iter().any(|t| now.saturating_sub(*t) < window));
        if map.len() >= MAX_RATE_KEYS {
            return Err(AuthError::RateLimited);
        }
    }
    let entry = map.entry(key.to_string()).or_default();
    entry.retain(|t| now.saturating_sub(*t) < window);
    if entry.len() >= limit as usize {
        return Err(AuthError::RateLimited);
    }
    entry.push(now);
    Ok(())
}
