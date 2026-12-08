//! Locked Tamtry rules. Nothing here lets a creator choose the fee or the split.
//! The swap slice calls `buy`, `sell`, `split_fee`, and `hold_weight_bps`.

pub const FEE_BPS: u64 = 300;
pub const BPS_DENOMINATOR: u64 = 10_000;
pub const SPLIT_PROTOCOL: u64 = 20;
pub const SPLIT_CREATOR: u64 = 20;
pub const SPLIT_HOLDER: u64 = 30;
pub const SPLIT_BUYBACK: u64 = 30;
pub const COIN_DECIMALS: u8 = 6;
pub const DECIMAL_FACTOR: u64 = 1_000_000;
pub const MIN_WHOLE_SUPPLY: u64 = 1_000_000;
pub const MAX_WHOLE_SUPPLY: u64 = 1_000_000_000_000;
pub const COOLDOWN_SECS: i64 = tamtry_message::COOLDOWN_SECS;
pub use tamtry_message::MESSAGE_VERSION;

#[cfg(all(feature = "solana-mainnet", feature = "solana-devnet"))]
compile_error!("enable only one Solana cluster feature");
#[cfg(all(feature = "solana-mainnet", feature = "solana-localnet"))]
compile_error!("enable only one Solana cluster feature");
#[cfg(all(feature = "solana-devnet", feature = "solana-localnet"))]
compile_error!("enable only one Solana cluster feature");
#[cfg(not(any(
    feature = "solana-mainnet",
    feature = "solana-devnet",
    feature = "solana-localnet"
)))]
compile_error!("enable one Solana cluster feature");

#[cfg(feature = "solana-mainnet")]
pub const CHAIN_ID: &str = tamtry_message::SOLANA_MAINNET_CHAIN_ID;
#[cfg(feature = "solana-devnet")]
pub const CHAIN_ID: &str = tamtry_message::SOLANA_DEVNET_CHAIN_ID;
#[cfg(feature = "solana-localnet")]
pub const CHAIN_ID: &str = tamtry_message::SOLANA_LOCALNET_CHAIN_ID;
pub use tamtry_message::DOMAIN;
pub const MAX_NAME_LEN: usize = 32;
pub const MAX_TICKER_LEN: usize = 10;
pub const MAX_URI_LEN: usize = tamtry_message::MAX_URI_LEN;
pub const HOLD_HOUR_SECS: u64 = 3_600;
pub const HOLD_MONTH_SECS: u64 = 30 * 24 * 3_600;
pub const WEIGHT_ONE_BPS: u64 = 10_000;
pub const WEIGHT_TWO_BPS: u64 = 20_000;
/// One buyback crank spends at most 1% of the quote reserve. A 1% buy moves
/// the spot price by about 2%, below the ~6% round-trip trade fee, so an
/// atomic buy-crank-sell sandwich loses money.
pub const MAX_CRANK_BPS: u64 = 100;
/// Minimum seconds between two buyback cranks on one pool, so capped cranks
/// cannot be chained inside one transaction or one slot.
pub const CRANK_INTERVAL_SECS: i64 = 600;
/// Delay between `rotate_operator` and the earliest `apply_operator`. Same
/// 48 hours as the EVM factory's `OPERATOR_CHANGE_DELAY`.
pub const OPERATOR_CHANGE_DELAY_SECS: i64 = 48 * 3_600;

#[allow(dead_code)]
pub const SLICE_INSTRUCTIONS: &[&str] = &["init", "set_quote", "create_coin"];

/// Named instructions. The Token-2022 transfer hook is a separate program
/// (`programs/tamtry-hook`); `hook_transfer` is the one instruction it calls.
/// There is no liquidity withdrawal and no extra mint.
#[allow(dead_code)]
pub const PROGRAM_INSTRUCTIONS: &[&str] = &[
    "init",
    "set_quote",
    "create_coin",
    "swap",
    "claim_holder",
    "claim_creator",
    "crank_buyback",
    "withdraw_protocol",
    "open_holder",
    "revoke_operator",
    "rotate_operator",
    "apply_operator",
    "sync_holder",
    "hook_transfer",
];

const _: () = assert!(SPLIT_PROTOCOL + SPLIT_CREATOR + SPLIT_HOLDER + SPLIT_BUYBACK == 100);
const _: () = assert!(SPLIT_PROTOCOL <= 40);
const _: () = assert!(SPLIT_CREATOR <= 40);
const _: () = assert!(SPLIT_HOLDER <= 40);
const _: () = assert!(SPLIT_BUYBACK <= 40);
const _: () = assert!(FEE_BPS == 300);
const _: () = assert!(MAX_URI_LEN == 200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeeSplit {
    pub protocol: u64,
    pub creator: u64,
    pub holder: u64,
    pub buyback: u64,
}

impl FeeSplit {
    pub fn sum(self) -> u64 {
        self.protocol
            .saturating_add(self.creator)
            .saturating_add(self.holder)
            .saturating_add(self.buyback)
    }
}

fn share_of_fee(fee: u64, percent: u64) -> u64 {
    u64::try_from(u128::from(fee) * u128::from(percent) / 100).expect("share fits in u64")
}

/// Integer split of a fee that was already rounded down.
/// The remainder of 20/20/30/30 goes to buyback, not the launchpad.
/// Protocol, creator, and holder therefore stay at or under 40% of any fee.
/// The four parts sum to `fee`.
pub fn split_fee(fee: u64) -> FeeSplit {
    let protocol = share_of_fee(fee, SPLIT_PROTOCOL);
    let creator = share_of_fee(fee, SPLIT_CREATOR);
    let holder = share_of_fee(fee, SPLIT_HOLDER);
    let buyback = share_of_fee(fee, SPLIT_BUYBACK);
    let used = protocol + creator + holder + buyback;
    FeeSplit {
        protocol,
        creator,
        holder,
        buyback: buyback + (fee - used),
    }
}

pub fn quote_fee(quote_amount: u64) -> Option<u64> {
    let fee = u128::from(quote_amount)
        .checked_mul(u128::from(FEE_BPS))?
        .checked_div(u128::from(BPS_DENOMINATOR))?;
    u64::try_from(fee).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuyQuote {
    pub fee: u64,
    pub quote_into_pool: u64,
    pub coin_out: u64,
    pub split: FeeSplit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SellQuote {
    pub quote_gross: u64,
    pub fee: u64,
    pub quote_to_user: u64,
    pub split: FeeSplit,
}

fn k_holds(old_a: u64, old_b: u64, new_a: u64, new_b: u64) -> bool {
    u128::from(new_a) * u128::from(new_b) >= u128::from(old_a) * u128::from(old_b)
}

pub(crate) fn cp_out(reserve_out: u64, reserve_in: u64, amount_in: u64) -> Option<u64> {
    let denom = u128::from(reserve_in).checked_add(u128::from(amount_in))?;
    if denom == 0 {
        return None;
    }
    let mut out = u64::try_from(u128::from(reserve_out) * u128::from(amount_in) / denom).ok()?;
    while out > 0 {
        let new_out = reserve_out.checked_sub(out)?;
        let new_in = reserve_in.checked_add(amount_in)?;
        if k_holds(reserve_out, reserve_in, new_out, new_in) {
            return Some(out);
        }
        out -= 1;
    }
    None
}

/// Buy: 3% of quote in is the fee. 97% enters the pool. Coin out is priced on that 97%.
pub fn buy(coin_reserve: u64, quote_reserve: u64, quote_in: u64) -> Option<BuyQuote> {
    if coin_reserve == 0 || quote_reserve == 0 || quote_in == 0 {
        return None;
    }
    let fee = quote_fee(quote_in)?;
    let net = quote_in.checked_sub(fee)?;
    if net == 0 {
        return None;
    }
    let coin_out = cp_out(coin_reserve, quote_reserve, net)?;
    let new_coin = coin_reserve.checked_sub(coin_out)?;
    let new_quote = quote_reserve.checked_add(net)?;
    if !k_holds(coin_reserve, quote_reserve, new_coin, new_quote) {
        return None;
    }
    Some(BuyQuote {
        fee,
        quote_into_pool: net,
        coin_out,
        split: split_fee(fee),
    })
}

/// Sell: constant-product quote gross, then 3% of that quote is the fee. The user receives 97%.
pub fn sell(coin_reserve: u64, quote_reserve: u64, coin_in: u64) -> Option<SellQuote> {
    if coin_reserve == 0 || quote_reserve == 0 || coin_in == 0 {
        return None;
    }
    let quote_gross = cp_out(quote_reserve, coin_reserve, coin_in)?;
    let fee = quote_fee(quote_gross)?;
    let quote_to_user = quote_gross.checked_sub(fee)?;
    if quote_to_user == 0 {
        return None;
    }
    let new_coin = coin_reserve.checked_add(coin_in)?;
    let new_quote = quote_reserve.checked_sub(quote_gross)?;
    if !k_holds(coin_reserve, quote_reserve, new_coin, new_quote) {
        return None;
    }
    Some(SellQuote {
        quote_gross,
        fee,
        quote_to_user,
        split: split_fee(fee),
    })
}

pub fn base_supply(whole: u64) -> Option<u64> {
    if !(MIN_WHOLE_SUPPLY..=MAX_WHOLE_SUPPLY).contains(&whole) {
        return None;
    }
    whole.checked_mul(DECIMAL_FACTOR)
}

pub fn canonical_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_NAME_LEN {
        return None;
    }
    if !trimmed.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

pub fn canonical_ticker(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_TICKER_LEN {
        return None;
    }
    if !raw
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    Some(raw.to_string())
}

pub fn valid_uri(uri: &str) -> bool {
    tamtry_message::metadata_uri_allowed(uri)
}

/// Canonical coin identity. Name is trimmed and lowercased. Ticker is uppercased.
/// Case variants are one coin. Invalid names or tickers are not an identity.
pub fn coin_identity(name: &str, ticker: &str) -> Option<(String, String)> {
    let name = canonical_name(name)?;
    let ticker = canonical_ticker(&ticker.to_ascii_uppercase())?;
    Some((name, ticker))
}

/// `create_coin` accepts only this spelling, so the cooldown seeds have one byte form.
pub fn identity_is_stored_form(name: &str, ticker: &str) -> bool {
    match coin_identity(name, ticker) {
        Some((canonical, ticker_canonical)) => canonical == name && ticker_canonical == ticker,
        None => false,
    }
}

/// Solana runs a top-level instruction at stack height 1. A CPI is higher.
/// The instructions sysvar does not list CPI, so a second create could hide there.
pub const TOP_LEVEL_STACK_HEIGHT: usize = 1;

pub fn single_direct_create(stack_height: usize, create_count: usize) -> bool {
    stack_height == TOP_LEVEL_STACK_HEIGHT && create_count == 1
}

/// `last` is None before the first successful launch of this name and ticker.
/// `now >= expiry` is expired. `expiry` also has to fall within 900 seconds,
/// so a signature cannot be made valid for longer than the clock skew window.
pub fn authorization_fresh(now: i64, expiry: i64) -> bool {
    if now >= expiry {
        return false;
    }
    match now.checked_add(tamtry_message::MAX_AUTH_TTL_SECS) {
        Some(limit) => expiry <= limit,
        None => false,
    }
}

/// Token-2022 extensions a quote mint may carry. Everything else is refused.
pub fn quote_extensions_allowed(
    types: &[anchor_spl::token_2022::spl_token_2022::extension::ExtensionType],
) -> bool {
    use anchor_spl::token_2022::spl_token_2022::extension::ExtensionType;
    types
        .iter()
        .all(|t| matches!(t, ExtensionType::MetadataPointer | ExtensionType::TokenMetadata))
}

/// Largest buyback spend allowed against `quote_reserve` in one crank.
pub fn crank_cap(quote_reserve: u64) -> u64 {
    // 1% of a u64 always fits in u64.
    (u128::from(quote_reserve) * u128::from(MAX_CRANK_BPS) / u128::from(BPS_DENOMINATOR)) as u64
}

/// `last == 0` means the pool was never cranked. A backwards clock or an
/// overflowing window refuses the crank.
pub fn crank_allowed(last: i64, now: i64) -> bool {
    if last == 0 {
        return true;
    }
    match last.checked_add(CRANK_INTERVAL_SECS) {
        Some(ready) => now >= ready,
        None => false,
    }
}

/// Overflow refuses the launch instead of wrapping the window.
pub fn cooldown_allows(last: Option<i64>, now: i64) -> bool {
    match last {
        None => true,
        Some(last) => match last.checked_add(COOLDOWN_SECS) {
            Some(ready) => now >= ready,
            None => false,
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub fn canonical_message(
    program_id: &[u8; 32],
    creator: &[u8; 32],
    mint: &[u8; 32],
    quote: &[u8; 32],
    name: &str,
    ticker: &str,
    uri: &str,
    supply_whole: u64,
    quote_deposit: u64,
    expiry: i64,
    nonce: &[u8; 32],
) -> Vec<u8> {
    // The chain id is the one cluster this build was compiled for.
    tamtry_message::canonical_message(
        CHAIN_ID,
        program_id,
        creator,
        mint,
        quote,
        name,
        ticker,
        uri,
        supply_whole,
        quote_deposit,
        expiry,
        nonce,
    )
}

pub struct IxHead<'a> {
    pub program_id: [u8; 32],
    pub data: &'a [u8],
}

pub fn anchor_discriminator(name: &str) -> [u8; 8] {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(format!("global:{name}").as_bytes());
    let mut disc = [0u8; 8];
    disc.copy_from_slice(&hash[..8]);
    disc
}

pub fn count_instruction(ixs: &[IxHead<'_>], program_id: &[u8; 32], disc: &[u8; 8]) -> usize {
    ixs.iter()
        .filter(|ix| ix.program_id == *program_id && ix.data.len() >= 8 && &ix.data[..8] == disc)
        .count()
}

/// Why the instructions in this transaction do not authorize the launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthFault {
    /// Not exactly one ed25519 instruction.
    Count,
    /// That instruction is missing, is not before `create_coin`, or the
    /// current instruction is not `create_coin`.
    Order,
    /// Offsets, count, or length are not the fixed 32-byte layout.
    Layout,
    /// The public key is not the configured operator.
    Signer,
    /// The signed 32 bytes are not the recomputed authorization hash.
    Hash,
}

/// True when `data` is the one accepted ed25519 layout over `message_hash`.
pub fn ed25519_authorizes(data: &[u8], operator: &[u8; 32], message_hash: &[u8; 32]) -> bool {
    tamtry_message::ed25519_hash_instruction(data, operator, message_hash).is_ok()
}

/// Require exactly one prior ed25519 instruction, in the fixed layout, over
/// `hash`, signed by `operator` as far as the instruction bytes can say.
///
/// A transaction can carry only this one ed25519 instruction. Another
/// instruction that also needs the precompile has to be a separate transaction.
/// That limit is what makes a second signature or a second verify instruction
/// fail closed.
///
/// The precompile has already verified the signature: this runs only after
/// that instruction, and only for a direct `create_coin`. The hash is the
/// 32-byte `authorization_hash` the program recomputes. It is not an argument.
pub fn prior_ed25519_authorization(
    ixs: &[IxHead<'_>],
    current: usize,
    ed25519_program: &[u8; 32],
    tamtry_program: &[u8; 32],
    create_disc: &[u8; 8],
    operator: &[u8; 32],
    hash: &[u8; 32],
) -> Result<(), AuthFault> {
    if current >= ixs.len() {
        return Err(AuthFault::Order);
    }
    let here = &ixs[current];
    if here.program_id != *tamtry_program || here.data.len() < 8 || &here.data[..8] != create_disc {
        return Err(AuthFault::Order);
    }
    let mut found = None;
    for (index, ix) in ixs.iter().enumerate() {
        if ix.program_id != *ed25519_program {
            continue;
        }
        if found.is_some() {
            return Err(AuthFault::Count);
        }
        found = Some(index);
    }
    let Some(index) = found else {
        return Err(AuthFault::Count);
    };
    if index >= current {
        return Err(AuthFault::Order);
    }
    match tamtry_message::ed25519_hash_instruction(ixs[index].data, operator, hash) {
        Ok(()) => Ok(()),
        Err(tamtry_message::Ed25519HashFault::Layout) => Err(AuthFault::Layout),
        Err(tamtry_message::Ed25519HashFault::Signer) => Err(AuthFault::Signer),
        Err(tamtry_message::Ed25519HashFault::Hash) => Err(AuthFault::Hash),
    }
}

/// Hold weight is the last checkpoint, not a silent per-second integral.
/// Under 1 hour: 1x. Linear to 2x at day 30. Day 30 and after: 2x.
pub fn hold_weight_bps(held_secs: u64) -> u64 {
    if held_secs < HOLD_HOUR_SECS {
        WEIGHT_ONE_BPS
    } else if held_secs >= HOLD_MONTH_SECS {
        WEIGHT_TWO_BPS
    } else {
        let span = HOLD_MONTH_SECS - HOLD_HOUR_SECS;
        WEIGHT_ONE_BPS + (WEIGHT_TWO_BPS - WEIGHT_ONE_BPS) * (held_secs - HOLD_HOUR_SECS) / span
    }
}

/// Hold clock after a balance increase: the balance-weighted average of the
/// old coins' hold start and `now`. The new coins bring zero hold time, so the
/// elapsed time is scaled by `old_balance / new_balance`, rounded down. Dust
/// barely moves a large holder's clock, and a small aged bag topped up with a
/// large buy ends up close to 1x. The scaled time rounds up, so a stream of
/// 1-atom transfers cannot shave a second off the clock each time. It never
/// exceeds `old_elapsed`. Returns the new start and its elapsed time.
pub fn clock_after_balance_increase(
    old_balance: u64,
    old_elapsed: u64,
    new_balance: u64,
    now: i64,
) -> (i64, u64) {
    if new_balance == 0 || old_balance == 0 || old_elapsed == 0 {
        return (now, 0);
    }
    let scaled = (u128::from(old_balance.min(new_balance)) * u128::from(old_elapsed))
        .div_ceil(u128::from(new_balance));
    // `scaled <= old_elapsed`, which itself came from `now - since`.
    let elapsed = u64::try_from(scaled).unwrap_or(old_elapsed).min(old_elapsed);
    match i64::try_from(elapsed).ok().and_then(|e| now.checked_sub(e)) {
        Some(since) if since > 0 => (since, elapsed),
        _ => (now, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_is_three_percent_and_split_sums_to_the_fee() {
        for quote in [1u64, 99, 100, 333, 10_000, 1_000_000_000] {
            let fee = quote_fee(quote).unwrap();
            assert_eq!(fee, quote * 300 / 10_000);
            assert!(fee * 10_000 <= quote * 300);
            let split = split_fee(fee);
            assert_eq!(exact_sum(split), fee);
            assert_eq!(split.protocol, share_of_fee(fee, 20));
        }
    }

    #[test]
    fn rounding_dust_goes_to_buyback_and_capped_parties_stay_at_most_forty_percent() {
        assert_eq!(
            split_fee(1),
            FeeSplit { protocol: 0, creator: 0, holder: 0, buyback: 1 }
        );
        assert_eq!(
            split_fee(2),
            FeeSplit { protocol: 0, creator: 0, holder: 0, buyback: 2 }
        );
        assert_eq!(
            split_fee(3),
            FeeSplit { protocol: 0, creator: 0, holder: 0, buyback: 3 }
        );
        assert_eq!(
            split_fee(7),
            FeeSplit { protocol: 1, creator: 1, holder: 2, buyback: 3 }
        );
        assert_eq!(
            split_fee(33),
            FeeSplit { protocol: 6, creator: 6, holder: 9, buyback: 12 }
        );

        let fees = [
            1u64,
            2,
            3,
            7,
            33,
            99,
            100,
            101,
            1_000_000_000,
            1_000_000_000_000_000_033,
            u64::MAX / 3,
            u64::MAX,
        ];
        for fee in fees {
            let split = split_fee(fee);
            assert_eq!(exact_sum(split), fee, "parts must sum to fee {fee}");
            assert_eq!(split.protocol, share_of_fee(fee, SPLIT_PROTOCOL));
            assert_eq!(split.creator, share_of_fee(fee, SPLIT_CREATOR));
            assert_eq!(split.holder, share_of_fee(fee, SPLIT_HOLDER));
            let base_buyback = share_of_fee(fee, SPLIT_BUYBACK);
            assert_eq!(
                split.buyback,
                fee - split.protocol - split.creator - split.holder
            );
            assert!(split.buyback >= base_buyback);
            assert!(at_most_forty(split.protocol, fee), "launchpad above 40% of {fee}");
            assert!(at_most_forty(split.creator, fee), "dev above 40% of {fee}");
            assert!(at_most_forty(split.holder, fee), "holder above 40% of {fee}");
        }
    }

    #[test]
    fn buy_keeps_ninety_seven_percent_in_the_pool() {
        let bought = buy(1_000, 1_000, 100).unwrap();
        assert_eq!(bought.fee, 3);
        assert_eq!(bought.quote_into_pool, 97);
        assert_eq!(bought.coin_out, 88);
        assert_eq!(bought.split.sum(), 3);
        let new_coin = 1_000 - bought.coin_out;
        let new_quote = 1_000 + bought.quote_into_pool;
        assert!(u128::from(new_coin) * u128::from(new_quote) >= 1_000 * 1_000);
    }

    #[test]
    fn sell_pays_the_user_ninety_seven_percent_of_quote_gross() {
        let sold = sell(1_000, 1_000, 100).unwrap();
        assert_eq!(sold.fee, sold.quote_gross * 300 / 10_000);
        assert_eq!(sold.quote_to_user + sold.fee, sold.quote_gross);
        assert_eq!(sold.split.sum(), sold.fee);
    }

    #[test]
    fn supply_bounds_and_base_units() {
        assert!(base_supply(999_999).is_none());
        assert_eq!(base_supply(1_000_000).unwrap(), 1_000_000 * DECIMAL_FACTOR);
        assert!(base_supply(1_000_000_000_000).is_some());
        assert!(base_supply(1_000_000_000_001).is_none());
    }

    #[test]
    fn name_and_ticker_identity() {
        assert_eq!(canonical_name("  Doge Coin  ").as_deref(), Some("doge coin"));
        assert_eq!(canonical_name("doge coin").as_deref(), Some("doge coin"));
        assert!(canonical_name("").is_none());
        assert!(canonical_name("x".repeat(33).as_str()).is_none());
        assert!(canonical_name("café").is_none());
        assert_eq!(canonical_ticker("TAGC").as_deref(), Some("TAGC"));
        assert!(canonical_ticker("tagc").is_none());
        assert!(canonical_ticker("TA GC").is_none());
        assert!(canonical_ticker("").is_none());
    }

    #[test]
    fn same_chain_cooldown_is_3600_seconds() {
        assert!(cooldown_allows(None, 1_000));
        assert!(!cooldown_allows(Some(1_000), 1_000 + 3599));
        assert!(cooldown_allows(Some(1_000), 1_000 + 3600));
        assert!(!cooldown_allows(Some(i64::MAX - 10), i64::MAX));
    }

    #[test]
    fn cooldown_is_sixty_minutes_per_name_and_ticker_ignoring_case() {
        let doge = coin_identity("  Doge Coin  ", "doge").unwrap();
        assert_eq!(doge, coin_identity("DOGE COIN", "DoGe").unwrap());
        assert_eq!(doge, coin_identity("doge coin", "DOGE").unwrap());
        assert_eq!(doge, ("doge coin".to_string(), "DOGE".to_string()));
        assert!(identity_is_stored_form("doge coin", "DOGE"));
        assert!(!identity_is_stored_form("Doge Coin", "DOGE"));
        assert!(!identity_is_stored_form("doge coin", "doge"));
        assert_ne!(doge, coin_identity("doge coin", "CAT").unwrap());
        assert_ne!(doge, coin_identity("doge", "DOGE").unwrap());
        assert!(coin_identity("doge coin", "DO GE").is_none());
        assert!(coin_identity("café", "DOGE").is_none());
        assert!(coin_identity("", "DOGE").is_none());

        let launched = 1_700_000_000i64;
        assert_eq!(COOLDOWN_SECS, 60 * 60);
        assert!(!cooldown_allows(Some(launched), launched + 60 * 60 - 1));
        assert!(cooldown_allows(Some(launched), launched + 60 * 60));
    }

    #[test]
    fn ten_different_names_do_not_share_a_cooldown() {
        let now = 5_000_000i64;
        let mut seen = Vec::new();
        for i in 0..10 {
            let name = format!("coin {i}");
            let ticker = format!("C{i}");
            assert!(identity_is_stored_form(&name, &ticker));
            assert!(cooldown_allows(None, now));
            let id = coin_identity(&name, &ticker).unwrap();
            assert!(!seen.contains(&id));
            seen.push(id);
        }
        assert_eq!(seen.len(), 10);
    }

    #[test]
    fn trade_fee_is_fixed_at_three_percent() {
        assert_eq!(FEE_BPS, 300);
        assert_eq!(BPS_DENOMINATOR, 10_000);
        for amount in [0u64, 1, 33, 99, 100, 333, 10_000, 1_000_000_000] {
            assert_eq!(quote_fee(amount), Some(amount * 300 / 10_000));
        }
        let bought = buy(5_000_000, 5_000_000, 10_000).unwrap();
        assert_eq!(bought.fee, 300);
        assert_eq!(bought.quote_into_pool, 9_700);
        assert_eq!(bought.split.sum(), bought.fee);
        let sold = sell(5_000_000, 5_000_000, 10_000).unwrap();
        assert_eq!(sold.fee, sold.quote_gross * 300 / 10_000);
        assert_eq!(sold.quote_to_user + sold.fee, sold.quote_gross);
        assert_eq!(sold.split.sum(), sold.fee);
    }

    #[test]
    fn fee_split_is_twenty_twenty_thirty_thirty_and_no_party_above_forty() {
        assert_eq!(
            (SPLIT_PROTOCOL, SPLIT_CREATOR, SPLIT_HOLDER, SPLIT_BUYBACK),
            (20, 20, 30, 30)
        );
        for share in [SPLIT_PROTOCOL, SPLIT_CREATOR, SPLIT_HOLDER, SPLIT_BUYBACK] {
            assert!(share <= 40);
        }
        assert_eq!(
            SPLIT_PROTOCOL + SPLIT_CREATOR + SPLIT_HOLDER + SPLIT_BUYBACK,
            100
        );
        for fee in [100u64, 1_000, 10_000] {
            let split = split_fee(fee);
            assert_eq!(split.protocol, fee * 20 / 100);
            assert_eq!(split.creator, fee * 20 / 100);
            assert_eq!(split.holder, fee * 30 / 100);
            assert_eq!(split.buyback, fee * 30 / 100);
            assert_eq!(exact_sum(split), fee);
            let cap = fee * 40 / 100;
            assert!(split.protocol <= cap);
            assert!(split.creator <= cap);
            assert!(split.holder <= cap);
            assert!(split.buyback <= cap);
        }
    }

    fn exact_sum(split: FeeSplit) -> u64 {
        split
            .protocol
            .checked_add(split.creator)
            .unwrap()
            .checked_add(split.holder)
            .unwrap()
            .checked_add(split.buyback)
            .unwrap()
    }

    fn at_most_forty(part: u64, fee: u64) -> bool {
        u128::from(part) * 100 <= u128::from(fee) * 40
    }

    #[test]
    fn one_transaction_cannot_create_two_coins_even_by_cpi() {
        assert!(single_direct_create(TOP_LEVEL_STACK_HEIGHT, 1));
        assert!(!single_direct_create(TOP_LEVEL_STACK_HEIGHT, 0));
        assert!(!single_direct_create(TOP_LEVEL_STACK_HEIGHT, 2));
        assert!(!single_direct_create(TOP_LEVEL_STACK_HEIGHT + 1, 1));
        assert!(!single_direct_create(0, 1));
    }

    #[test]
    fn message_binds_chain_program_and_nonce() {
        let program = [7u8; 32];
        let other = [8u8; 32];
        let creator = [1u8; 32];
        let mint = [2u8; 32];
        let quote = [3u8; 32];
        let nonce = [9u8; 32];
        let msg = canonical_message(
            &program, &creator, &mint, &quote, "doge", "DOGE", "https://launch.example.invalid/m",
            1_000_000, 50, 99, &nonce,
        );
        let other_program = canonical_message(
            &other, &creator, &mint, &quote, "doge", "DOGE", "https://launch.example.invalid/m",
            1_000_000, 50, 99, &nonce,
        );
        let other_nonce = canonical_message(
            &program, &creator, &mint, &quote, "doge", "DOGE", "https://launch.example.invalid/m",
            1_000_000, 50, 99, &[4u8; 32],
        );
        assert_ne!(msg, other_program);
        assert_ne!(msg, other_nonce);
        assert!(msg.windows(DOMAIN.len()).any(|w| w == DOMAIN));
        assert!(msg.windows(CHAIN_ID.len()).any(|w| w == CHAIN_ID.as_bytes()));
        assert!(!msg.windows(b"4663".len()).any(|w| w == b"4663"));
    }

    #[test]
    fn only_one_create_instruction_is_allowed() {
        let program = [1u8; 32];
        let disc = anchor_discriminator("create_coin");
        let mut data = disc.to_vec();
        data.extend_from_slice(&[0, 1, 2]);
        let one = [IxHead {
            program_id: program,
            data: &data,
        }];
        assert_eq!(count_instruction(&one, &program, &disc), 1);
        let two = [one[0].clone_head(), one[0].clone_head()];
        assert_eq!(count_instruction(&two, &program, &disc), 2);
        assert!(count_instruction(&one, &[2u8; 32], &disc) == 0);
    }

    #[test]
    fn ed25519_precompile_must_cover_operator_and_hash() {
        let operator = [4u8; 32];
        let hash = [9u8; 32];
        let data = tamtry_message::pack_ed25519_hash(&operator, &[7u8; 64], &hash);
        assert!(ed25519_authorizes(&data, &operator, &hash));
        assert!(!ed25519_authorizes(&data, &[5u8; 32], &hash));
        assert!(!ed25519_authorizes(&data, &operator, &[8u8; 32]));
    }

    #[test]
    fn authorization_accepts_one_prior_ed25519_over_the_recomputed_hash() {
        let program = [1u8; 32];
        let ed25519 = [2u8; 32];
        let operator = [4u8; 32];
        let hash = authorization_hash_fixture();
        let (ixs, disc) = launch_ixs(&program, &ed25519, &operator, &hash);
        assert_eq!(
            prior_ed25519_authorization(&ixs, 1, &ed25519, &program, &disc, &operator, &hash),
            Ok(())
        );
    }

    #[test]
    fn tampered_hash_and_wrong_signer_are_rejected() {
        let program = [1u8; 32];
        let ed25519 = [2u8; 32];
        let operator = [4u8; 32];
        let hash = authorization_hash_fixture();
        let (ixs, disc) = launch_ixs(&program, &ed25519, &operator, &hash);
        let mut tampered = hash;
        tampered[0] ^= 1;
        assert_eq!(
            prior_ed25519_authorization(&ixs, 1, &ed25519, &program, &disc, &operator, &tampered),
            Err(AuthFault::Hash)
        );
        assert_eq!(
            prior_ed25519_authorization(&ixs, 1, &ed25519, &program, &disc, &[5u8; 32], &hash),
            Err(AuthFault::Signer)
        );
    }

    #[test]
    fn multiple_signatures_and_a_second_ed25519_instruction_are_rejected() {
        let program = [1u8; 32];
        let ed25519 = [2u8; 32];
        let operator = [4u8; 32];
        let hash = authorization_hash_fixture();
        let disc = anchor_discriminator("create_coin");
        let mut doubled = tamtry_message::pack_ed25519_hash(&operator, &[7u8; 64], &hash);
        doubled[0] = 2;
        let create = disc.to_vec();
        let one = [
            IxHead {
                program_id: ed25519,
                data: &doubled,
            },
            IxHead {
                program_id: program,
                data: &create,
            },
        ];
        assert_eq!(
            prior_ed25519_authorization(&one, 1, &ed25519, &program, &disc, &operator, &hash),
            Err(AuthFault::Layout)
        );

        let packed = tamtry_message::pack_ed25519_hash(&operator, &[7u8; 64], &hash);
        let two = [
            IxHead {
                program_id: ed25519,
                data: &packed,
            },
            IxHead {
                program_id: ed25519,
                data: &packed,
            },
            IxHead {
                program_id: program,
                data: &create,
            },
        ];
        assert_eq!(
            prior_ed25519_authorization(&two, 2, &ed25519, &program, &disc, &operator, &hash),
            Err(AuthFault::Count)
        );
        let none = [IxHead {
            program_id: program,
            data: &create,
        }];
        assert_eq!(
            prior_ed25519_authorization(&none, 0, &ed25519, &program, &disc, &operator, &hash),
            Err(AuthFault::Count)
        );
    }

    #[test]
    fn offset_attacks_cannot_retarget_the_signed_bytes() {
        let program = [1u8; 32];
        let ed25519 = [2u8; 32];
        let operator = [4u8; 32];
        let hash = authorization_hash_fixture();
        let disc = anchor_discriminator("create_coin");
        let packed = tamtry_message::pack_ed25519_hash(&operator, &[7u8; 64], &hash);
        let create = disc.to_vec();

        // Message index points at create_coin instead of the precompile instruction.
        let mut foreign = packed.clone();
        foreign[14] = 1;
        foreign[15] = 0;
        let ixs = [
            IxHead {
                program_id: ed25519,
                data: &foreign,
            },
            IxHead {
                program_id: program,
                data: &create,
            },
        ];
        assert_eq!(
            prior_ed25519_authorization(&ixs, 1, &ed25519, &program, &disc, &operator, &hash),
            Err(AuthFault::Layout)
        );

        // Signature index points at another instruction.
        let mut sig_ix = packed.clone();
        sig_ix[4] = 1;
        sig_ix[5] = 0;
        let ixs = [
            IxHead {
                program_id: ed25519,
                data: &sig_ix,
            },
            IxHead {
                program_id: program,
                data: &create,
            },
        ];
        assert_eq!(
            prior_ed25519_authorization(&ixs, 1, &ed25519, &program, &disc, &operator, &hash),
            Err(AuthFault::Layout)
        );

        // Message offset overlaps the public key.
        let mut overlap = packed.clone();
        overlap[10] = 80;
        overlap[11] = 0;
        let ixs = [
            IxHead {
                program_id: ed25519,
                data: &overlap,
            },
            IxHead {
                program_id: program,
                data: &create,
            },
        ];
        assert_eq!(
            prior_ed25519_authorization(&ixs, 1, &ed25519, &program, &disc, &operator, &hash),
            Err(AuthFault::Layout)
        );

        // The precompile instruction after create_coin has not run yet.
        let ixs = [
            IxHead {
                program_id: program,
                data: &create,
            },
            IxHead {
                program_id: ed25519,
                data: &packed,
            },
        ];
        assert_eq!(
            prior_ed25519_authorization(&ixs, 0, &ed25519, &program, &disc, &operator, &hash),
            Err(AuthFault::Order)
        );
    }

    #[test]
    fn expiry_is_strict_and_a_repeated_nonce_is_the_same_account() {
        assert!(authorization_fresh(1_000, 1_001));
        assert!(authorization_fresh(1_000, 1_000 + 900));
        assert!(!authorization_fresh(1_000, 1_000 + 901));
        assert!(!authorization_fresh(1_000, 1_000));
        assert!(!authorization_fresh(1_000, 999));
        assert!(!authorization_fresh(i64::MAX, i64::MAX));
        assert!(authorization_fresh(i64::MIN, i64::MIN + 1));
        assert!(!authorization_fresh(i64::MAX - 10, i64::MAX));

        // `create_coin` inits the nonce PDA. The second init of the same
        // address fails, which is the replay lock. A different nonce is a
        // different account.
        use anchor_lang::prelude::Pubkey;
        let nonce = [9u8; 32];
        let (once, _) = Pubkey::find_program_address(&[b"nonce", nonce.as_ref()], &crate::ID);
        let (again, _) = Pubkey::find_program_address(&[b"nonce", nonce.as_ref()], &crate::ID);
        let (other, _) = Pubkey::find_program_address(&[b"nonce", &[8u8; 32].as_ref()], &crate::ID);
        assert_eq!(once, again);
        assert_ne!(once, other);
    }

    fn authorization_hash_fixture() -> [u8; 32] {
        tamtry_message::authorization_hash(&canonical_message(
            &[7u8; 32],
            &[1u8; 32],
            &[2u8; 32],
            &[3u8; 32],
            "doge",
            "DOGE",
            "https://launch.example.invalid/m",
            1_000_000,
            50,
            99,
            &[9u8; 32],
        ))
    }

    fn launch_ixs<'a>(
        program: &'a [u8; 32],
        ed25519: &'a [u8; 32],
        operator: &'a [u8; 32],
        hash: &'a [u8; 32],
    ) -> (Vec<IxHead<'a>>, [u8; 8]) {
        let disc = anchor_discriminator("create_coin");
        let packed = tamtry_message::pack_ed25519_hash(operator, &[7u8; 64], hash);
        let create = disc.to_vec();
        // The vectors have to outlive the heads. Leak in the test process only.
        let packed = Box::leak(packed.into_boxed_slice());
        let create = Box::leak(create.into_boxed_slice());
        (
            vec![
                IxHead {
                    program_id: *ed25519,
                    data: packed,
                },
                IxHead {
                    program_id: *program,
                    data: create,
                },
            ],
            disc,
        )
    }

    #[test]
    fn hold_weight_checkpoints() {
        assert_eq!(hold_weight_bps(0), 10_000);
        assert_eq!(hold_weight_bps(HOLD_HOUR_SECS - 1), 10_000);
        assert_eq!(hold_weight_bps(HOLD_HOUR_SECS), 10_000);
        let mid = HOLD_HOUR_SECS + (HOLD_MONTH_SECS - HOLD_HOUR_SECS) / 2;
        assert!(hold_weight_bps(mid) > 10_000 && hold_weight_bps(mid) < 20_000);
        assert_eq!(hold_weight_bps(HOLD_MONTH_SECS), 20_000);
        assert_eq!(hold_weight_bps(HOLD_MONTH_SECS + 10), 20_000);
        assert_eq!(clock_after_balance_increase(0, 0, 10, 50), (50, 0));
        assert_eq!(clock_after_balance_increase(10, 0, 20, 50), (50, 0));
        // Half old, half new: half the hold time, rounded up.
        assert_eq!(clock_after_balance_increase(10, 101, 20, 1_000), (949, 51));
        // Dust against a large balance rounds back to the full hold time.
        assert_eq!(
            clock_after_balance_increase(1_000_000, 500, 1_000_001, 10_000),
            (9_500, 500)
        );
        // Never more than the old hold time, whatever the inputs.
        for (old, held, new) in [(1u64, 9u64, 1u64), (7, 3, 5), (u64::MAX, u64::from(u32::MAX), u64::MAX)] {
            let (_, after) = clock_after_balance_increase(old, held, new, i64::MAX);
            assert!(after <= held);
        }
    }

    #[test]
    fn this_slice_has_no_withdraw_or_extra_mint_instruction() {
        assert_eq!(SLICE_INSTRUCTIONS, &["init", "set_quote", "create_coin"]);
        let joined = SLICE_INSTRUCTIONS.join(" ");
        assert!(!joined.contains("withdraw"));
        assert!(!joined.contains("mint_more"));
    }

    impl IxHead<'_> {
        fn clone_head(&self) -> IxHead<'static> {
            IxHead {
                program_id: self.program_id,
                data: Box::leak(self.data.to_vec().into_boxed_slice()),
            }
        }
    }

    #[test]
    fn crank_interval_is_enforced() {
        use super::{crank_allowed, crank_cap, CRANK_INTERVAL_SECS};
        let t = 1_700_000_000i64;
        assert!(crank_allowed(0, t));
        assert!(!crank_allowed(t, t));
        assert!(!crank_allowed(t, t + CRANK_INTERVAL_SECS - 1));
        assert!(crank_allowed(t, t + CRANK_INTERVAL_SECS));
        assert!(!crank_allowed(t, t - 1));
        assert!(!crank_allowed(i64::MAX, i64::MAX));
        assert_eq!(crank_cap(10_000), 100);
        assert_eq!(crank_cap(99), 0);
        assert_eq!(crank_cap(u64::MAX), u64::MAX / 100);
    }

    #[test]
    fn quote_mint_extensions_are_allowlisted() {
        use super::quote_extensions_allowed;
        use anchor_spl::token_2022::spl_token_2022::extension::ExtensionType;
        assert!(quote_extensions_allowed(&[]));
        assert!(quote_extensions_allowed(&[
            ExtensionType::MetadataPointer,
            ExtensionType::TokenMetadata
        ]));
        for bad in [
            ExtensionType::TransferFeeConfig,
            ExtensionType::TransferHook,
            ExtensionType::PermanentDelegate,
            ExtensionType::DefaultAccountState,
            ExtensionType::NonTransferable,
            ExtensionType::ConfidentialTransferMint,
            ExtensionType::MintCloseAuthority,
        ] {
            assert!(
                !quote_extensions_allowed(&[ExtensionType::MetadataPointer, bad]),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn operator_change_delay_matches_the_evm_factory() {
        assert_eq!(super::OPERATOR_CHANGE_DELAY_SECS, 172_800);
    }
}
