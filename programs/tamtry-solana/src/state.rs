use anchor_lang::prelude::*;

#[account]
#[derive(InitSpace)]
pub struct Config {
    pub multisig: Pubkey,
    /// `Pubkey::default()` while revoked. `create_coin` then refuses every launch.
    pub operator: Pubkey,
    pub bump: u8,
    /// Proposed replacement operator. `Pubkey::default()` when there is none.
    pub pending_operator: Pubkey,
    /// Unix time from which `apply_operator` may install `pending_operator`.
    pub pending_operator_at: i64,
    /// Stops `create_coin` and `swap` (buy and sell) on every pool.
    /// Claims, peer transfers, the buyback crank, and fee withdrawals stay open.
    pub paused: bool,
    /// Set by `renounce_pause`. Pause and unpause then fail forever.
    /// Appended last so the prefix matches older readers of this account.
    pub pause_renounced: bool,
}

#[account]
#[derive(InitSpace)]
pub struct QuoteEntry {
    pub mint: Pubkey,
    pub min_deposit: u64,
    pub enabled: bool,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Cooldown {
    pub last_launch: i64,
    pub launched: bool,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct UsedNonce {
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Pool {
    pub creator: Pubkey,
    pub mint: Pubkey,
    pub quote_mint: Pubkey,
    pub coin_vault: Pubkey,
    pub quote_vault: Pubkey,
    #[max_len(32)]
    pub name: String,
    #[max_len(10)]
    pub ticker: String,
    #[max_len(200)]
    pub uri: String,
    pub supply_whole: u64,
    pub coin_reserve: u64,
    pub quote_reserve: u64,
    pub protocol_owed: u64,
    pub creator_owed: u64,
    pub holder_owed: u64,
    pub buyback_owed: u64,
    /// Quote atoms credited per `balance * weight_bps`, scaled by `INDEX_PRECISION`.
    pub holder_index: u128,
    /// Sum of `balance * checkpoint_weight_bps` across holder accounts.
    pub holder_weighted: u128,
    /// Holder-pot atoms not yet represented in `holder_index`.
    pub holder_unallocated: u64,
    pub created_at: i64,
    /// 1 while a token CPI is in progress. Serialized before the CPI.
    pub busy: u8,
    pub bump: u8,
    /// Unix time of the last buyback crank. Zero before the first crank.
    /// Appended last so readers of the older prefix still decode.
    pub last_crank_at: i64,
}

#[account]
#[derive(InitSpace, Debug, PartialEq, Eq)]
pub struct Holder {
    pub owner: Pubkey,
    pub mint: Pubkey,
    /// Coins in this owner's associated coin account. The transfer hook
    /// updates this on every move. `swap`, `claim_holder`, the hook, and
    /// `sync_holder` first reconcile it with that account, so a direct burn
    /// (which skips the hook) does not leave stale weight.
    pub balance: u64,
    /// Weight in bps from the last checkpoint. 10_000 is 1x, 20_000 is 2x.
    pub weight_bps: u64,
    /// Balance-weighted start of the hold clock. Zero when the position is empty.
    pub hold_since: i64,
    pub index_paid: u128,
    /// Settled quote atoms waiting for `claim_holder`.
    pub pending: u64,
    pub bump: u8,
}

#[cfg(test)]
mod tests {
    use anchor_lang::Space;

    use super::Config;

    /// Pause flags sit after the operator fields. A field inserted above them
    /// moves this offset and breaks every reader of an initialized config.
    #[test]
    fn pause_flags_follow_the_operator_fields() {
        let operator_tail: usize = 32 + 32 + 1 + 32 + 8;
        assert_eq!(operator_tail, 105);
        assert_eq!(Config::INIT_SPACE, operator_tail + 1 + 1);
    }
}
