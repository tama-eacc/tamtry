//! Pool books for swap, holder checkpoints, crank, and fee payouts.
//! Fee rates and the 20/20/30/30 split stay in `rules`. This module does not
//! invent a second fee or a liquidity withdrawal.

use crate::rules::{
    buy, clock_after_balance_increase, cp_out, crank_cap, hold_weight_bps, sell, BuyQuote, FeeSplit,
    SellQuote,
};
use crate::state::{Holder, Pool};

/// Reward index scale. One quote atom shared across `weighted` shares moves the
/// index by `INDEX_PRECISION / weighted`. Dust that does not fit stays in the pot.
pub const INDEX_PRECISION: u128 = 1_000_000_000_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookError {
    ZeroAmount,
    Slippage,
    Overflow,
    EmptyReserve,
    InsufficientBalance,
    Unauthorized,
    NothingOwed,
}

pub type BookResult<T> = Result<T, BookError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolBooks {
    pub coin_reserve: u64,
    pub quote_reserve: u64,
    pub protocol_owed: u64,
    pub creator_owed: u64,
    pub holder_owed: u64,
    pub buyback_owed: u64,
    pub holder_index: u128,
    pub holder_weighted: u128,
    pub holder_unallocated: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HolderBooks {
    pub balance: u64,
    pub weight_bps: u64,
    pub hold_since: i64,
    pub index_paid: u128,
    pub pending: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrankQuote {
    pub quote_in: u64,
    pub coin_burned: u64,
}

#[derive(Clone, Copy)]
enum Kind {
    /// Balance went up. Settle, then move the hold start to the
    /// balance-weighted average of the old start and now.
    Increase,
    /// Balance went down but not to zero. Clock stays. Weight is refreshed.
    Decrease,
    /// Balance is zero. Position is cleared. Pending quote is kept.
    Clear,
    /// Claim, or any checkpoint that does not change the balance.
    Refresh,
}

impl PoolBooks {
    pub fn load(pool: &Pool) -> Self {
        Self {
            coin_reserve: pool.coin_reserve,
            quote_reserve: pool.quote_reserve,
            protocol_owed: pool.protocol_owed,
            creator_owed: pool.creator_owed,
            holder_owed: pool.holder_owed,
            buyback_owed: pool.buyback_owed,
            holder_index: pool.holder_index,
            holder_weighted: pool.holder_weighted,
            holder_unallocated: pool.holder_unallocated,
        }
    }

    pub fn store(&self, pool: &mut Pool) {
        pool.coin_reserve = self.coin_reserve;
        pool.quote_reserve = self.quote_reserve;
        pool.protocol_owed = self.protocol_owed;
        pool.creator_owed = self.creator_owed;
        pool.holder_owed = self.holder_owed;
        pool.buyback_owed = self.buyback_owed;
        pool.holder_index = self.holder_index;
        pool.holder_weighted = self.holder_weighted;
        pool.holder_unallocated = self.holder_unallocated;
    }

    #[cfg(test)]
    pub fn fresh(coin_reserve: u64, quote_reserve: u64) -> Self {
        Self {
            coin_reserve,
            quote_reserve,
            protocol_owed: 0,
            creator_owed: 0,
            holder_owed: 0,
            buyback_owed: 0,
            holder_index: 0,
            holder_weighted: 0,
            holder_unallocated: 0,
        }
    }

    #[cfg(test)]
    pub fn quote_liabilities(&self) -> BookResult<u128> {
        Ok(u128::from(self.quote_reserve)
            + u128::from(self.protocol_owed)
            + u128::from(self.creator_owed)
            + u128::from(self.holder_owed)
            + u128::from(self.buyback_owed))
    }
}

impl HolderBooks {
    pub fn load(holder: &Holder) -> Self {
        Self {
            balance: holder.balance,
            weight_bps: holder.weight_bps,
            hold_since: holder.hold_since,
            index_paid: holder.index_paid,
            pending: holder.pending,
        }
    }

    pub fn store(&self, holder: &mut Holder) {
        holder.balance = self.balance;
        holder.weight_bps = self.weight_bps;
        holder.hold_since = self.hold_since;
        holder.index_paid = self.index_paid;
        holder.pending = self.pending;
    }
}

fn shares(balance: u64, weight_bps: u64) -> BookResult<u128> {
    u128::from(balance)
        .checked_mul(u128::from(weight_bps))
        .ok_or(BookError::Overflow)
}

/// Quote atoms accrued since this holder's checkpoint, rounded down.
pub fn pending_accrual(holder: &HolderBooks, index: u128) -> BookResult<u64> {
    if holder.balance == 0 || holder.weight_bps == 0 {
        return Ok(0);
    }
    if index < holder.index_paid {
        return Err(BookError::Overflow);
    }
    let delta = index - holder.index_paid;
    let raw = delta
        .checked_mul(shares(holder.balance, holder.weight_bps)?)
        .ok_or(BookError::Overflow)?;
    u64::try_from(raw / INDEX_PRECISION).map_err(|_| BookError::Overflow)
}

#[cfg(test)]
pub fn unclaimed(pool: &PoolBooks, holder: &HolderBooks) -> BookResult<u64> {
    holder
        .pending
        .checked_add(pending_accrual(holder, pool.holder_index)?)
        .ok_or(BookError::Overflow)
}

fn settle(pool: &PoolBooks, holder: &mut HolderBooks) -> BookResult<()> {
    let add = pending_accrual(holder, pool.holder_index)?;
    holder.pending = holder.pending.checked_add(add).ok_or(BookError::Overflow)?;
    holder.index_paid = pool.holder_index;
    Ok(())
}

fn set_position(
    pool: &mut PoolBooks,
    holder: &mut HolderBooks,
    balance: u64,
    weight_bps: u64,
    hold_since: i64,
) -> BookResult<()> {
    let old = shares(holder.balance, holder.weight_bps)?;
    let new = shares(balance, weight_bps)?;
    pool.holder_weighted = pool
        .holder_weighted
        .checked_sub(old)
        .ok_or(BookError::Overflow)?
        .checked_add(new)
        .ok_or(BookError::Overflow)?;
    holder.balance = balance;
    holder.weight_bps = weight_bps;
    holder.hold_since = hold_since;
    holder.index_paid = pool.holder_index;
    Ok(())
}

/// Elapsed hold time. A backwards clock or an empty position contributes 0,
/// so a refresh cannot mint a higher weight out of a bad timestamp.
fn elapsed_secs(since: i64, now: i64) -> u64 {
    if since <= 0 || now <= since {
        0
    } else {
        u64::try_from(now - since).unwrap_or(0)
    }
}

fn checkpoint(
    pool: &mut PoolBooks,
    holder: &mut HolderBooks,
    new_balance: u64,
    now: i64,
    kind: Kind,
) -> BookResult<()> {
    settle(pool, holder)?;
    match kind {
        Kind::Clear => set_position(pool, holder, 0, 0, 0),
        Kind::Increase => {
            if new_balance == 0 {
                return set_position(pool, holder, 0, 0, 0);
            }
            if new_balance < holder.balance {
                return Err(BookError::Overflow);
            }
            let old_elapsed = if holder.balance == 0 {
                0
            } else {
                elapsed_secs(holder.hold_since, now)
            };
            let (since, elapsed) =
                clock_after_balance_increase(holder.balance, old_elapsed, new_balance, now);
            set_position(pool, holder, new_balance, hold_weight_bps(elapsed), since)
        }
        Kind::Decrease | Kind::Refresh => {
            if new_balance == 0 {
                return set_position(pool, holder, 0, 0, 0);
            }
            let since = holder.hold_since;
            let weight = hold_weight_bps(elapsed_secs(since, now));
            set_position(pool, holder, new_balance, weight, since)
        }
    }
}

/// Reconcile the recorded balance with the holder's coin account.
///
/// Every transfer runs the hook, so the two only drift when coins leave the
/// account without a transfer: a direct Token-2022 burn. The burn time is not
/// known, so the burned coins earn nothing since the last checkpoint. Their
/// share of the index is handed back to the holder pot as unallocated quote and
/// is paid out to the remaining holders with the next fee. Ghost weight is
/// removed from `holder_weighted` at the same time.
fn sync(pool: &mut PoolBooks, holder: &mut HolderBooks, ata: u64, now: i64) -> BookResult<()> {
    if ata == holder.balance {
        return Ok(());
    }
    if ata > holder.balance {
        return checkpoint(pool, holder, ata, now, Kind::Increase);
    }
    let full = pending_accrual(holder, pool.holder_index)?;
    let kept_view = HolderBooks {
        balance: ata,
        ..holder.clone()
    };
    let kept = pending_accrual(&kept_view, pool.holder_index)?;
    let forfeited = full.checked_sub(kept).ok_or(BookError::Overflow)?;
    holder.pending = holder.pending.checked_add(kept).ok_or(BookError::Overflow)?;
    holder.index_paid = pool.holder_index;
    pool.holder_unallocated = pool
        .holder_unallocated
        .checked_add(forfeited)
        .ok_or(BookError::Overflow)?
        .min(pool.holder_owed);
    if ata == 0 {
        set_position(pool, holder, 0, 0, 0)
    } else {
        let since = holder.hold_since;
        let weight = hold_weight_bps(elapsed_secs(since, now));
        set_position(pool, holder, ata, weight, since)
    }
}

/// Permissionless reconcile of one holder against its coin account. Lets
/// anyone remove the ghost weight a direct burn leaves behind.
pub fn apply_sync_holder(
    pool: &mut PoolBooks,
    holder: &mut HolderBooks,
    ata_balance: u64,
    now: i64,
) -> BookResult<bool> {
    if ata_balance == holder.balance {
        return Ok(false);
    }
    let mut pool2 = pool.clone();
    let mut holder2 = holder.clone();
    sync(&mut pool2, &mut holder2, ata_balance, now)?;
    *pool = pool2;
    *holder = holder2;
    Ok(true)
}

fn credit_holder(pool: &mut PoolBooks, fee: u64) -> BookResult<()> {
    pool.holder_owed = pool
        .holder_owed
        .checked_add(fee)
        .ok_or(BookError::Overflow)?;
    let pile = pool
        .holder_unallocated
        .checked_add(fee)
        .ok_or(BookError::Overflow)?;
    if pool.holder_weighted == 0 || pile == 0 {
        pool.holder_unallocated = pile;
        return Ok(());
    }
    let increment = u128::from(pile)
        .checked_mul(INDEX_PRECISION)
        .ok_or(BookError::Overflow)?
        / pool.holder_weighted;
    if increment == 0 {
        pool.holder_unallocated = pile;
        return Ok(());
    }
    let represented = increment
        .checked_mul(pool.holder_weighted)
        .ok_or(BookError::Overflow)?
        / INDEX_PRECISION;
    let represented_u = u64::try_from(represented).map_err(|_| BookError::Overflow)?;
    if represented_u > pile {
        return Err(BookError::Overflow);
    }
    pool.holder_unallocated = pile - represented_u;
    pool.holder_index = pool
        .holder_index
        .checked_add(increment)
        .ok_or(BookError::Overflow)?;
    Ok(())
}

fn apply_split(pool: &mut PoolBooks, split: FeeSplit) -> BookResult<()> {
    let summed = split
        .protocol
        .checked_add(split.creator)
        .and_then(|total| total.checked_add(split.holder))
        .and_then(|total| total.checked_add(split.buyback))
        .ok_or(BookError::Overflow)?;
    if summed != split.sum() {
        return Err(BookError::Overflow);
    }
    pool.protocol_owed = pool
        .protocol_owed
        .checked_add(split.protocol)
        .ok_or(BookError::Overflow)?;
    pool.creator_owed = pool
        .creator_owed
        .checked_add(split.creator)
        .ok_or(BookError::Overflow)?;
    pool.buyback_owed = pool
        .buyback_owed
        .checked_add(split.buyback)
        .ok_or(BookError::Overflow)?;
    credit_holder(pool, split.holder)
}

fn commit<T>(
    pool: &mut PoolBooks,
    holder: &mut HolderBooks,
    next_pool: PoolBooks,
    next_holder: HolderBooks,
    value: T,
) -> BookResult<T> {
    *pool = next_pool;
    *holder = next_holder;
    Ok(value)
}

/// Buy against the constant-product reserves.
/// `ata_balance` is the buyer's coin account before this swap's transfer.
/// The holder fee is credited after the buyer's checkpoint, so new coins earn
/// at the post-trade weight (1x when the buy increased the balance).
pub fn apply_buy(
    pool: &mut PoolBooks,
    holder: &mut HolderBooks,
    amount_in: u64,
    min_out: u64,
    now: i64,
    ata_balance: u64,
) -> BookResult<BuyQuote> {
    if amount_in == 0 {
        return Err(BookError::ZeroAmount);
    }
    if pool.coin_reserve == 0 || pool.quote_reserve == 0 {
        return Err(BookError::EmptyReserve);
    }
    let quote = buy(pool.coin_reserve, pool.quote_reserve, amount_in).ok_or(BookError::Overflow)?;
    if quote.coin_out == 0 {
        return Err(BookError::ZeroAmount);
    }
    if quote.coin_out < min_out {
        return Err(BookError::Slippage);
    }
    let mut pool2 = pool.clone();
    let mut holder2 = holder.clone();
    sync(&mut pool2, &mut holder2, ata_balance, now)?;
    let new_balance = holder2
        .balance
        .checked_add(quote.coin_out)
        .ok_or(BookError::Overflow)?;
    checkpoint(&mut pool2, &mut holder2, new_balance, now, Kind::Increase)?;
    pool2.coin_reserve = pool2
        .coin_reserve
        .checked_sub(quote.coin_out)
        .ok_or(BookError::Overflow)?;
    pool2.quote_reserve = pool2
        .quote_reserve
        .checked_add(quote.quote_into_pool)
        .ok_or(BookError::Overflow)?;
    apply_split(&mut pool2, quote.split)?;
    commit(pool, holder, pool2, holder2, quote)
}

/// Sell coins into the pool. The caller receives quote after the 3% fee.
pub fn apply_sell(
    pool: &mut PoolBooks,
    holder: &mut HolderBooks,
    amount_in: u64,
    min_out: u64,
    now: i64,
    ata_balance: u64,
) -> BookResult<SellQuote> {
    if amount_in == 0 {
        return Err(BookError::ZeroAmount);
    }
    if pool.coin_reserve == 0 || pool.quote_reserve == 0 {
        return Err(BookError::EmptyReserve);
    }
    let quote = sell(pool.coin_reserve, pool.quote_reserve, amount_in).ok_or(BookError::Overflow)?;
    if quote.quote_to_user == 0 {
        return Err(BookError::ZeroAmount);
    }
    if quote.quote_to_user < min_out {
        return Err(BookError::Slippage);
    }
    let mut pool2 = pool.clone();
    let mut holder2 = holder.clone();
    sync(&mut pool2, &mut holder2, ata_balance, now)?;
    if holder2.balance < amount_in {
        return Err(BookError::InsufficientBalance);
    }
    let new_balance = holder2.balance - amount_in;
    let kind = if new_balance == 0 {
        Kind::Clear
    } else {
        Kind::Decrease
    };
    checkpoint(&mut pool2, &mut holder2, new_balance, now, kind)?;
    pool2.coin_reserve = pool2
        .coin_reserve
        .checked_add(amount_in)
        .ok_or(BookError::Overflow)?;
    pool2.quote_reserve = pool2
        .quote_reserve
        .checked_sub(quote.quote_gross)
        .ok_or(BookError::Overflow)?;
    apply_split(&mut pool2, quote.split)?;
    commit(pool, holder, pool2, holder2, quote)
}

/// Buy coins with the buyback chest and report how many must be burned.
/// No 3% fee. Spends `min(max_in, buyback_owed, 1% of quote_reserve)` or fails. Does not search
/// for a smaller fill when slippage fails.
pub fn apply_crank(pool: &mut PoolBooks, max_in: u64, min_out: u64) -> BookResult<CrankQuote> {
    if max_in == 0 {
        return Err(BookError::ZeroAmount);
    }
    if pool.coin_reserve == 0 || pool.quote_reserve == 0 {
        return Err(BookError::EmptyReserve);
    }
    let quote_in = max_in.min(pool.buyback_owed);
    if quote_in == 0 {
        return Err(BookError::NothingOwed);
    }
    // Cap one crank at 1% of the quote reserve so a sandwich around it loses money.
    let quote_in = quote_in.min(crank_cap(pool.quote_reserve));
    if quote_in == 0 {
        return Err(BookError::ZeroAmount);
    }
    let coin_burned =
        cp_out(pool.coin_reserve, pool.quote_reserve, quote_in).ok_or(BookError::Overflow)?;
    if coin_burned == 0 {
        return Err(BookError::ZeroAmount);
    }
    if coin_burned < min_out {
        return Err(BookError::Slippage);
    }
    let mut pool2 = pool.clone();
    pool2.coin_reserve = pool2
        .coin_reserve
        .checked_sub(coin_burned)
        .ok_or(BookError::Overflow)?;
    pool2.quote_reserve = pool2
        .quote_reserve
        .checked_add(quote_in)
        .ok_or(BookError::Overflow)?;
    pool2.buyback_owed = pool2
        .buyback_owed
        .checked_sub(quote_in)
        .ok_or(BookError::Overflow)?;
    *pool = pool2;
    Ok(CrankQuote {
        quote_in,
        coin_burned,
    })
}

/// Settle the caller's checkpoint and pay only that pending balance.
/// Payment is capped by the holder pot, so the pot cannot go negative.
pub fn apply_claim_holder(
    pool: &mut PoolBooks,
    holder: &mut HolderBooks,
    now: i64,
    ata_balance: u64,
) -> BookResult<u64> {
    let mut pool2 = pool.clone();
    let mut holder2 = holder.clone();
    sync(&mut pool2, &mut holder2, ata_balance, now)?;
    let balance = holder2.balance;
    let kind = if balance == 0 {
        Kind::Clear
    } else {
        Kind::Refresh
    };
    checkpoint(&mut pool2, &mut holder2, balance, now, kind)?;
    // Unallocated atoms are not in the index yet. Paying them would let the
    // next credit count the same atom twice. A combined index delta can also
    // round one atom above the sum of per-step shares; that phantom is dropped
    // instead of being carried into later fees.
    if pool2.holder_unallocated > pool2.holder_owed {
        pool2.holder_unallocated = pool2.holder_owed;
    }
    let room = pool2.holder_owed - pool2.holder_unallocated;
    let pay = holder2.pending.min(room);
    pool2.holder_owed -= pay;
    holder2.pending -= pay;
    let room_left = room - pay;
    if holder2.pending > room_left {
        holder2.pending = room_left;
    }
    if pool2.holder_unallocated > pool2.holder_owed {
        pool2.holder_unallocated = pool2.holder_owed;
    }
    if pay == 0 {
        return Err(BookError::NothingOwed);
    }
    commit(pool, holder, pool2, holder2, pay)
}

pub fn apply_claim_creator(pool: &mut PoolBooks, is_creator: bool) -> BookResult<u64> {
    if !is_creator {
        return Err(BookError::Unauthorized);
    }
    if pool.creator_owed == 0 {
        return Err(BookError::NothingOwed);
    }
    let pay = pool.creator_owed;
    pool.creator_owed = 0;
    Ok(pay)
}

/// Test helper: a transfer where both recorded balances match the accounts.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn apply_holder_transfer(
    pool: &mut PoolBooks,
    sender: &mut HolderBooks,
    recipient: &mut HolderBooks,
    amount: u64,
    now: i64,
    same_owner: bool,
    sender_is_holder: bool,
    recipient_is_holder: bool,
) -> BookResult<()> {
    if same_owner || amount == 0 {
        return Ok(());
    }
    let sender_side = if sender_is_holder {
        Some(TransferSide {
            books: sender,
            before: None,
        })
    } else {
        None
    };
    let recipient_side = if recipient_is_holder {
        Some(TransferSide {
            books: recipient,
            before: None,
        })
    } else {
        None
    };
    apply_hook_transfer(pool, sender_side, recipient_side, amount, now)
}

/// One side of a hook transfer. `before` is the coin account balance before
/// this transfer, read from the token account. `None` trusts the record.
pub struct TransferSide<'a> {
    pub books: &'a mut HolderBooks,
    pub before: Option<u64>,
}

/// Move `amount` of a coin out of `sender` and into `recipient`.
/// Each side is first reconciled with its token account (see `sync`).
/// A decrease keeps the sender's clock. An increase settles the recipient and
/// moves their hold start to the balance-weighted average of the old start and
/// now; the recipient does not copy the sender's clock.
/// Reserves and fee buckets are not touched. All or nothing.
pub fn apply_hook_transfer(
    pool: &mut PoolBooks,
    sender: Option<TransferSide<'_>>,
    recipient: Option<TransferSide<'_>>,
    amount: u64,
    now: i64,
) -> BookResult<()> {
    if amount == 0 {
        return Ok(());
    }
    let mut pool2 = pool.clone();
    let mut sender2 = sender.as_ref().map(|s| (s.books.clone(), s.before));
    let mut recipient2 = recipient.as_ref().map(|s| (s.books.clone(), s.before));
    if let Some((books, before)) = sender2.as_mut() {
        if let Some(before) = *before {
            sync(&mut pool2, books, before, now)?;
        }
        let new_balance = books
            .balance
            .checked_sub(amount)
            .ok_or(BookError::InsufficientBalance)?;
        let kind = if new_balance == 0 {
            Kind::Clear
        } else {
            Kind::Decrease
        };
        checkpoint(&mut pool2, books, new_balance, now, kind)?;
    }
    if let Some((books, before)) = recipient2.as_mut() {
        if let Some(before) = *before {
            sync(&mut pool2, books, before, now)?;
        }
        let new_balance = books
            .balance
            .checked_add(amount)
            .ok_or(BookError::Overflow)?;
        checkpoint(&mut pool2, books, new_balance, now, Kind::Increase)?;
    }
    *pool = pool2;
    if let (Some(side), Some((books, _))) = (sender, sender2) {
        *side.books = books;
    }
    if let (Some(side), Some((books, _))) = (recipient, recipient2) {
        *side.books = books;
    }
    Ok(())
}

/// Launchpad vault only. There is no argument that selects another bucket.
pub fn apply_withdraw_protocol(pool: &mut PoolBooks, is_multisig: bool) -> BookResult<u64> {
    if !is_multisig {
        return Err(BookError::Unauthorized);
    }
    if pool.protocol_owed == 0 {
        return Err(BookError::NothingOwed);
    }
    let pay = pool.protocol_owed;
    pool.protocol_owed = 0;
    Ok(pay)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{
        buy, cp_out, quote_fee, split_fee, FeeSplit, HOLD_MONTH_SECS, PROGRAM_INSTRUCTIONS,
        SLICE_INSTRUCTIONS, WEIGHT_ONE_BPS, WEIGHT_TWO_BPS,
    };

    fn buy_at(
        pool: &mut PoolBooks,
        holder: &mut HolderBooks,
        amount: u64,
        min_out: u64,
        now: i64,
    ) -> BookResult<crate::rules::BuyQuote> {
        let ata = holder.balance;
        apply_buy(pool, holder, amount, min_out, now, ata)
    }

    fn sell_at(
        pool: &mut PoolBooks,
        holder: &mut HolderBooks,
        amount: u64,
        min_out: u64,
        now: i64,
    ) -> BookResult<crate::rules::SellQuote> {
        let ata = holder.balance;
        apply_sell(pool, holder, amount, min_out, now, ata)
    }

    fn claim_at(pool: &mut PoolBooks, holder: &mut HolderBooks, now: i64) -> BookResult<u64> {
        let ata = holder.balance;
        apply_claim_holder(pool, holder, now, ata)
    }

    /// Claim math drops one phantom atom from index rounding. The pot itself stays put.
    fn at_most_one_phantom(pool: &PoolBooks, holders: &[&HolderBooks]) {
        let mut entitled = u128::from(pool.holder_unallocated);
        for holder in holders {
            entitled += u128::from(unclaimed(pool, holder).unwrap());
        }
        let pot = u128::from(pool.holder_owed);
        assert!(
            entitled <= pot + 1,
            "entitled {entitled} pot {pot}"
        );
    }

    fn solvent(pool: &PoolBooks, holders: &[&HolderBooks]) {
        let mut entitled = u128::from(pool.holder_unallocated);
        for holder in holders {
            entitled += u128::from(unclaimed(pool, holder).unwrap());
        }
        assert!(
            entitled <= u128::from(pool.holder_owed),
            "entitled {entitled} pot {}",
            pool.holder_owed
        );
    }

    fn coins(pool: &PoolBooks, holders: &[&HolderBooks]) -> u64 {
        pool.coin_reserve
            + holders.iter().map(|holder| holder.balance).sum::<u64>()
    }

    #[test]
    fn spec_buy_and_sell_take_three_percent_and_ninety_seven_follows_the_pool() {
        let start_coin = 5_000_000u64;
        let start_quote = 5_000_000u64;
        let mut pool = PoolBooks::fresh(start_coin, start_quote);
        let mut holder = HolderBooks::default();
        let now = 1_700_000_000i64;
        for amount in [34u64, 100, 234, 333, 10_000, 1_000_000] {
            let before = pool.clone();
            let liabilities = pool.quote_liabilities().unwrap();
            let bought = buy_at(&mut pool, &mut holder, amount, 1, now).unwrap();
            let fee = quote_fee(amount).unwrap();
            assert_eq!(bought.fee, fee);
            assert_eq!(bought.quote_into_pool, amount - fee);
            assert_eq!(bought.quote_into_pool + bought.fee, amount);
            assert!(u128::from(bought.quote_into_pool) * 10_000 >= u128::from(amount) * 9_700);
            assert_eq!(pool.quote_reserve, before.quote_reserve + bought.quote_into_pool);
            assert_eq!(pool.coin_reserve, before.coin_reserve - bought.coin_out);
            assert_eq!(
                pool.quote_liabilities().unwrap(),
                liabilities + u128::from(amount)
            );
            let k_before = u128::from(before.coin_reserve) * u128::from(before.quote_reserve);
            let k_after = u128::from(pool.coin_reserve) * u128::from(pool.quote_reserve);
            assert!(k_after >= k_before);
        }

        let sell_in = holder.balance / 5;
        let ata = holder.balance;
        let before = pool.clone();
        let liabilities = pool.quote_liabilities().unwrap();
        let sold = apply_sell(&mut pool, &mut holder, sell_in, 1, now, ata).unwrap();
        assert_eq!(sold.fee, quote_fee(sold.quote_gross).unwrap());
        assert_eq!(sold.quote_to_user + sold.fee, sold.quote_gross);
        assert!(u128::from(sold.quote_to_user) * 10_000 >= u128::from(sold.quote_gross) * 9_700);
        assert_eq!(pool.quote_reserve, before.quote_reserve - sold.quote_gross);
        assert_eq!(pool.coin_reserve, before.coin_reserve + sell_in);
        assert_eq!(
            pool.quote_liabilities().unwrap(),
            liabilities - u128::from(sold.quote_to_user)
        );
        let k_before = u128::from(before.coin_reserve) * u128::from(before.quote_reserve);
        let k_after = u128::from(pool.coin_reserve) * u128::from(pool.quote_reserve);
        assert!(k_after >= k_before);
    }

    #[test]
    fn spec_four_parts_sum_to_the_fee_and_capped_shares_stay_at_most_forty() {
        let mut pool = PoolBooks::fresh(50_000_000, 50_000_000);
        let mut holder = HolderBooks::default();
        let now = 1_800_000_000i64;
        for amount in [34u64, 67, 100, 234, 10_000, 250_000] {
            let before = pool.clone();
            let bought = buy_at(&mut pool, &mut holder, amount, 1, now).unwrap();
            assert_eq!(exact_sum(bought.split), bought.fee);
            assert_eq!(bought.split, split_fee(bought.fee));
            assert_eq!(pool.protocol_owed - before.protocol_owed, bought.split.protocol);
            assert_eq!(pool.creator_owed - before.creator_owed, bought.split.creator);
            assert_eq!(pool.holder_owed - before.holder_owed, bought.split.holder);
            assert_eq!(pool.buyback_owed - before.buyback_owed, bought.split.buyback);
            assert!(at_most_forty(bought.split.protocol, bought.fee));
            assert!(at_most_forty(bought.split.creator, bought.fee));
            assert!(at_most_forty(bought.split.holder, bought.fee));
        }
        let sell_in = holder.balance / 3;
        let sold = sell_at(&mut pool, &mut holder, sell_in, 1, now).unwrap();
        assert_eq!(exact_sum(sold.split), sold.fee);
        assert_eq!(sold.split, split_fee(sold.fee));
        assert!(at_most_forty(sold.split.protocol, sold.fee));
        assert!(at_most_forty(sold.split.creator, sold.fee));
        assert!(at_most_forty(sold.split.holder, sold.fee));

        let dust = buy_at(&mut pool, &mut holder, 34, 1, now).unwrap();
        assert_eq!(dust.fee, 1);
        assert_eq!(dust.split.protocol, 0);
        assert_eq!(dust.split.creator, 0);
        assert_eq!(dust.split.holder, 0);
        assert_eq!(dust.split.buyback, 1);
    }

    #[test]
    fn slippage_and_zero_amounts_do_not_move_books() {
        let pool0 = PoolBooks::fresh(1_000_000, 1_000_000);
        let holder0 = HolderBooks::default();
        let mut pool = pool0.clone();
        let mut holder = holder0.clone();
        let now = 50i64;
        assert_eq!(
            apply_buy(&mut pool, &mut holder, 0, 1, now, 0).unwrap_err(),
            BookError::ZeroAmount
        );
        assert_eq!(
            apply_sell(&mut pool, &mut holder, 0, 1, now, 0).unwrap_err(),
            BookError::ZeroAmount
        );
        let bought = apply_buy(&mut pool, &mut holder, 10_000, 1, now, 0).unwrap();
        let snapshot = pool.clone();
        let holder_snapshot = holder.clone();
        assert_eq!(
            buy_at(&mut pool, &mut holder, 10_000, bought.coin_out + 1, now).unwrap_err(),
            BookError::Slippage
        );
        assert_eq!(pool, snapshot);
        assert_eq!(holder, holder_snapshot);
        let sold = sell_at(&mut pool, &mut holder, 1_000, 1, now).unwrap();
        let snapshot = pool.clone();
        let holder_snapshot = holder.clone();
        assert_eq!(
            sell_at(&mut pool, &mut holder, 1_000, sold.quote_to_user + 1, now).unwrap_err(),
            BookError::Slippage
        );
        assert_eq!(pool, snapshot);
        assert_eq!(holder, holder_snapshot);
        let too_many = holder.balance + 1;
        assert_eq!(
            sell_at(&mut pool, &mut holder, too_many, 1, now).unwrap_err(),
            BookError::InsufficientBalance
        );
        assert_eq!(pool, snapshot);
    }

    #[test]
    fn large_input_returns_an_error_instead_of_panicking() {
        let pool0 = PoolBooks::fresh(1, 1);
        let mut pool = pool0.clone();
        let mut holder = HolderBooks::default();
        assert!(apply_buy(&mut pool, &mut holder, u64::MAX, 0, 1, 0).is_err());
        assert_eq!(pool, pool0);
        assert_eq!(holder, HolderBooks::default());

        let mut pool = PoolBooks::fresh(1_000_000_000, 1_000_000_000);
        pool.protocol_owed = u64::MAX;
        let before = pool.clone();
        assert_eq!(
            apply_buy(&mut pool, &mut holder, 10_000, 1, 1, 0).unwrap_err(),
            BookError::Overflow
        );
        assert_eq!(pool, before);
    }

    #[test]
    fn spec_holder_pot_never_goes_negative_at_two_x() {
        let mut pool = PoolBooks::fresh(100_000_000, 100_000_000);
        let mut dust = HolderBooks::default();
        let mut large = HolderBooks::default();
        let mut other = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        let t30 = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap();
        apply_buy(&mut pool, &mut dust, 100_000, 1, t0, 0).unwrap();
        apply_buy(&mut pool, &mut large, 5_000_000, 1, t0, 0).unwrap();
        let dust_clock = dust.hold_since;
        let large_clock = large.hold_since;

        let dust_owed_before = unclaimed(&pool, &dust).unwrap();
        let dust_paid = claim_at(&mut pool, &mut dust, t30).unwrap();
        assert_eq!(dust_paid, dust_owed_before);
        assert_eq!(dust.pending, 0);
        assert_eq!(dust.weight_bps, WEIGHT_TWO_BPS);
        assert_eq!(dust.hold_since, dust_clock);
        assert!(dust_paid <= pool.holder_owed + dust_paid);

        let large_paid = claim_at(&mut pool, &mut large, t30).unwrap();
        assert_eq!(large.weight_bps, WEIGHT_TWO_BPS);
        assert_eq!(large.hold_since, large_clock);
        assert_eq!(large.pending, 0);
        solvent(&pool, &[&dust, &large, &other]);

        // Dust holder buys a much larger bag. The balance-weighted clock lands
        // close to 1x before this swap's holder fee is shared, including
        // against the 2x wallet. Aged dust cannot lift a large buy to 2x.
        let dust_pending_settled = dust.pending;
        buy_at(&mut pool, &mut dust, 20_000_000, 1, t30).unwrap();
        assert!(dust.weight_bps < WEIGHT_ONE_BPS + 100, "{}", dust.weight_bps);
        assert!(dust.hold_since > t0 && dust.hold_since < t30);
        assert!(dust.pending >= dust_pending_settled);
        assert_eq!(large.weight_bps, WEIGHT_TWO_BPS);

        let dust_before = pending_accrual(&dust, pool.holder_index).unwrap();
        let large_before = pending_accrual(&large, pool.holder_index).unwrap();
        let owed_before = pool.holder_owed;
        let carried = pool.holder_unallocated;
        apply_buy(&mut pool, &mut other, 1_000_000, 1, t30, 0).unwrap();
        let minted = pool.holder_owed - owed_before;
        let gain_dust = pending_accrual(&dust, pool.holder_index).unwrap() - dust_before;
        let gain_large = pending_accrual(&large, pool.holder_index).unwrap() - large_before;
        let gain_other = pending_accrual(&other, pool.holder_index).unwrap();
        let gain_sum = u128::from(gain_dust) + u128::from(gain_large) + u128::from(gain_other);
        // The index step also carries earlier unallocated dust, and each
        // position's floor can round one atom up across the step.
        assert!(gain_sum <= u128::from(minted) + u128::from(carried) + 2);
        assert!(gain_dust > 0 && gain_large > 0);
        // Per coin, the untouched 2x position beats the reset 1x position.
        assert!(
            u128::from(gain_large) * u128::from(dust.balance)
                > u128::from(gain_dust) * u128::from(large.balance)
        );

        let owed_before_claims = pool.holder_owed;
        let dust_right = unclaimed(&pool, &dust).unwrap();
        let large_right = unclaimed(&pool, &large).unwrap();
        let other_right = unclaimed(&pool, &other).unwrap();
        assert!(u128::from(dust_right) + u128::from(large_right) + u128::from(other_right) <= u128::from(owed_before_claims));
        let paid_dust = claim_at(&mut pool, &mut dust, t30).unwrap();
        assert_eq!(paid_dust, dust_right);
        let large_still = unclaimed(&pool, &large).unwrap();
        let other_still = unclaimed(&pool, &other).unwrap();
        assert_eq!(large_still, large_right);
        assert_eq!(other_still, other_right);
        assert!(pool.holder_owed >= large_still);
        let paid_large = claim_at(&mut pool, &mut large, t30).unwrap();
        let paid_other = claim_at(&mut pool, &mut other, t30).unwrap();
        // The last claim can lose one phantom atom of index rounding.
        assert!(paid_large <= large_right && paid_large + 1 >= large_right);
        assert!(paid_other <= other_right && paid_other + 1 >= other_right);
        assert_eq!(dust.pending, 0);
        assert_eq!(large.pending, 0);
        assert_eq!(other.pending, 0);
        solvent(&pool, &[&dust, &large, &other]);
        assert!(claim_at(&mut pool, &mut dust, t30).is_err());
        let _ = (large_paid, dust_paid);
    }

    #[test]
    fn spec_adding_balance_averages_the_hold_clock() {
        let mut pool = PoolBooks::fresh(80_000_000, 80_000_000);
        let mut holder = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut holder, 1_000_000, 1, t0, 0).unwrap();
        assert_eq!(holder.weight_bps, WEIGHT_ONE_BPS);
        assert_eq!(holder.hold_since, t0);
        let t30 = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap();
        // No interaction yet: the stored weight does not grow by itself.
        assert_eq!(holder.weight_bps, WEIGHT_ONE_BPS);
        let accrued = unclaimed(&pool, &holder).unwrap();
        assert!(accrued > 0);
        let old_balance = holder.balance;
        buy_at(&mut pool, &mut holder, 4_000_000, 1, t30).unwrap();
        // Old coins keep 30 days, new coins bring 0: the start is the
        // balance-weighted average, rounded toward the holder by at most 1 s.
        let held = (u128::from(old_balance) * u128::from(HOLD_MONTH_SECS))
            .div_ceil(u128::from(holder.balance)) as u64;
        assert_eq!(holder.hold_since, t30 - held as i64);
        assert_eq!(holder.weight_bps, hold_weight_bps(held));
        assert!(holder.weight_bps > WEIGHT_ONE_BPS && holder.weight_bps < WEIGHT_TWO_BPS);
        assert!(holder.pending >= accrued);
        // A partial sell does not start the clock over.
        let since = holder.hold_since;
        let later = t30 + 10;
        let sell_in = holder.balance / 4;
        sell_at(&mut pool, &mut holder, sell_in, 1, later).unwrap();
        assert_eq!(holder.hold_since, since);
        assert!(holder.balance > 0);
    }

    #[test]
    fn spec_transfer_does_not_move_the_hold_clock() {
        let mut pool = PoolBooks::fresh(40_000_000, 40_000_000);
        let mut sender = HolderBooks::default();
        let mut recipient = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        let bought = apply_buy(&mut pool, &mut sender, 2_000_000, 1, t0, 0).unwrap();
        let moved = sender.balance;
        let t30 = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap();
        // The whole bag moves through the hook. The sender keeps only quote
        // already accrued. The clock does not move with the coins.
        let accrued = unclaimed(&pool, &sender).unwrap();
        apply_holder_transfer(&mut pool, &mut sender, &mut recipient, moved, t30, false, true, true)
            .unwrap();
        let paid = apply_claim_holder(&mut pool, &mut sender, t30, 0).unwrap();
        assert_eq!(paid, accrued);
        assert_eq!(sender.balance, 0);
        assert_eq!(sender.hold_since, 0);
        assert_eq!(sender.weight_bps, 0);
        // Recipient had nothing, so their clock starts now, at 1x.
        assert_eq!(recipient.hold_since, t30);
        let half = moved / 2;
        apply_sell(&mut pool, &mut recipient, half, 1, t30, moved).unwrap();
        assert_eq!(recipient.balance, moved - half);
        assert_eq!(recipient.hold_since, t30);
        assert_eq!(recipient.weight_bps, WEIGHT_ONE_BPS);
        assert_ne!(recipient.hold_since, t0);
        assert_eq!(coins(&pool, &[&sender, &recipient]), 40_000_000);
        let _ = bought;
        solvent(&pool, &[&sender, &recipient]);
    }

    #[test]
    fn claim_pays_only_the_caller() {
        let mut pool = PoolBooks::fresh(30_000_000, 30_000_000);
        let mut a = HolderBooks::default();
        let mut b = HolderBooks::default();
        let now = 1_700_000_000i64;
        apply_buy(&mut pool, &mut a, 1_000_000, 1, now, 0).unwrap();
        apply_buy(&mut pool, &mut b, 1_000_000, 1, now, 0).unwrap();
        let right_a = unclaimed(&pool, &a).unwrap();
        let right_b = unclaimed(&pool, &b).unwrap();
        assert!(right_a > 0 && right_b > 0);
        let pot = pool.holder_owed;
        let paid = claim_at(&mut pool, &mut a, now).unwrap();
        assert!(paid <= right_a);
        assert!(right_a - paid <= 1);
        assert_eq!(pool.holder_owed, pot - paid);
        assert_eq!(unclaimed(&pool, &b).unwrap(), right_b);
        assert!(pool.holder_owed >= right_b.saturating_sub(1));
        let paid_b = claim_at(&mut pool, &mut b, now).unwrap();
        assert!(paid_b <= right_b);
        assert!(right_b - paid_b <= 1);
        assert!(u128::from(paid) + u128::from(paid_b) <= u128::from(pot));
        solvent(&pool, &[&a, &b]);
    }

    #[test]
    fn spec_crank_burns_and_charges_no_fee() {
        let mut pool = PoolBooks::fresh(20_000_000, 20_000_000);
        let mut holder = HolderBooks::default();
        let now = 1_700_000_000i64;
        apply_buy(&mut pool, &mut holder, 1_000_000, 1, now, 0).unwrap();
        let chest = pool.buyback_owed;
        assert!(chest > 0);
        let protocol = pool.protocol_owed;
        let creator = pool.creator_owed;
        let holder_pot = pool.holder_owed;
        let index = pool.holder_index;
        let weighted = pool.holder_weighted;
        let held = holder.balance;
        let held_weight = holder.weight_bps;
        let coin_before = pool.coin_reserve;
        let quote_before = pool.quote_reserve;
        let too_much = apply_crank(&mut pool, chest, u64::MAX);
        assert_eq!(too_much.unwrap_err(), BookError::Slippage);
        assert_eq!(pool.buyback_owed, chest);

        let spend = chest / 2;
        let quoted = cp_out(pool.coin_reserve, pool.quote_reserve, spend).unwrap();
        let with_fee = buy(pool.coin_reserve, pool.quote_reserve, spend).unwrap();
        assert!(quoted > with_fee.coin_out);
        let done = apply_crank(&mut pool, spend, quoted).unwrap();
        assert_eq!(done.quote_in, spend);
        assert_eq!(done.coin_burned, quoted);
        assert!(done.quote_in <= chest);
        assert_eq!(pool.coin_reserve, coin_before - done.coin_burned);
        assert_eq!(pool.quote_reserve, quote_before + done.quote_in);
        assert_eq!(pool.buyback_owed, chest - done.quote_in);
        assert_eq!(pool.protocol_owed, protocol);
        assert_eq!(pool.creator_owed, creator);
        assert_eq!(pool.holder_owed, holder_pot);
        assert_eq!(pool.holder_index, index);
        assert_eq!(pool.holder_weighted, weighted);
        assert_eq!(holder.balance, held);
        assert_eq!(holder.weight_bps, held_weight);

        let rest = pool.buyback_owed;
        let capped = apply_crank(&mut pool, rest + 50, 1).unwrap();
        assert_eq!(capped.quote_in, rest);
        assert_eq!(pool.buyback_owed, 0);
        assert_eq!(
            apply_crank(&mut pool, 10, 1).unwrap_err(),
            BookError::NothingOwed
        );
        assert_eq!(apply_crank(&mut pool, 0, 1).unwrap_err(), BookError::ZeroAmount);
    }

    #[test]
    fn crank_spends_at_most_one_percent_of_quote_reserve() {
        let mut pool = PoolBooks::fresh(20_000_000, 1_000_000);
        pool.buyback_owed = 500_000;
        let quote_before = pool.quote_reserve;
        let done = apply_crank(&mut pool, u64::MAX, 1).unwrap();
        assert_eq!(done.quote_in, quote_before / 100);
        assert_eq!(pool.buyback_owed, 500_000 - quote_before / 100);
        assert_eq!(pool.quote_reserve, quote_before + quote_before / 100);
    }

    #[test]
    fn crank_below_cap_dust_is_zero_amount() {
        let mut pool = PoolBooks::fresh(20_000_000, 99);
        pool.buyback_owed = 50;
        assert_eq!(apply_crank(&mut pool, 50, 0).unwrap_err(), BookError::ZeroAmount);
        assert_eq!(pool.buyback_owed, 50);
    }

    /// Buy, crank, sell in one transaction must lose money once the crank is capped.
    #[test]
    fn buy_crank_sell_sandwich_is_not_profitable() {
        for size in [10_000u64, 1_000_000, 10_000_000, 100_000_000, 1_000_000_000] {
            let mut pool = PoolBooks::fresh(1_000_000_000_000, 10_000_000);
            pool.buyback_owed = 50_000_000;
            let mut attacker = HolderBooks::default();
            let now = 1_700_000_000i64;
            let bought = apply_buy(&mut pool, &mut attacker, size, 1, now, 0).unwrap();
            apply_crank(&mut pool, u64::MAX, 0).unwrap();
            let held = attacker.balance;
            let sold = apply_sell(&mut pool, &mut attacker, held, 0, now, held).unwrap();
            assert_eq!(bought.coin_out, held);
            assert!(sold.quote_to_user < size, "size {size} profited");
        }
    }

    #[test]
    fn spec_fee_withdraw_key_cannot_take_dev_holder_or_buyback() {
        let mut pool = PoolBooks::fresh(20_000_000, 20_000_000);
        let mut holder = HolderBooks::default();
        apply_buy(&mut pool, &mut holder, 2_000_000, 1, 1_700_000_000, 0).unwrap();
        assert!(pool.protocol_owed > 0);
        assert!(pool.creator_owed > 0);
        assert!(pool.holder_owed > 0);
        assert!(pool.buyback_owed > 0);
        let creator = pool.creator_owed;
        let holder_pot = pool.holder_owed;
        let buyback = pool.buyback_owed;
        let weighted = pool.holder_weighted;
        assert_eq!(
            apply_withdraw_protocol(&mut pool, false).unwrap_err(),
            BookError::Unauthorized
        );
        assert_eq!(
            apply_claim_creator(&mut pool, false).unwrap_err(),
            BookError::Unauthorized
        );
        let protocol = apply_withdraw_protocol(&mut pool, true).unwrap();
        assert!(protocol > 0);
        assert_eq!(pool.protocol_owed, 0);
        assert_eq!(pool.creator_owed, creator);
        assert_eq!(pool.holder_owed, holder_pot);
        assert_eq!(pool.buyback_owed, buyback);
        assert_eq!(pool.holder_weighted, weighted);
        let dev = apply_claim_creator(&mut pool, true).unwrap();
        assert_eq!(dev, creator);
        assert_eq!(pool.holder_owed, holder_pot);
        assert_eq!(pool.buyback_owed, buyback);
        assert_eq!(pool.protocol_owed, 0);
        let right = unclaimed(&pool, &holder).unwrap();
        let paid = claim_at(&mut pool, &mut holder, 1_700_000_000).unwrap();
        assert_eq!(paid, right);
        assert!(paid <= holder_pot);
        assert_eq!(pool.buyback_owed, buyback);
        assert_eq!(pool.creator_owed, 0);
        assert_eq!(pool.protocol_owed, 0);
    }

    #[test]
    fn spec_no_liquidity_withdrawal_or_extra_mint_instruction() {
        let banned = [
            "withdraw_liquidity",
            "remove_liquidity",
            "burn_position",
            "transfer_pool",
            "mint_more",
            "set_creator",
            "set_fee",
            "set_split",
        ];
        for name in PROGRAM_INSTRUCTIONS {
            assert!(!banned.contains(name), "{name}");
            assert!(!name.contains("liquidity"));
        }
        assert!(PROGRAM_INSTRUCTIONS.contains(&"withdraw_protocol"));
        assert!(PROGRAM_INSTRUCTIONS.contains(&"swap"));
        assert!(PROGRAM_INSTRUCTIONS.contains(&"crank_buyback"));
        assert_eq!(SLICE_INSTRUCTIONS, &["init", "set_quote", "create_coin"]);
        let src = include_str!("lib.rs");
        assert_eq!(src.matches("mint_to(").count(), 1);
        assert!(src.contains("burn_checked("));
        for name in [
            "fn withdraw_liquidity",
            "fn remove_liquidity",
            "fn mint_more",
            "fn set_creator",
            "fn set_fee",
        ] {
            assert!(!src.contains(name), "{name}");
        }
        for name in PROGRAM_INSTRUCTIONS {
            assert!(src.contains(&format!("fn {name}(")), "{name}");
        }
    }

    #[test]
    fn past_swaps_stay_on_the_old_checkpoint_weight() {
        let mut pool = PoolBooks::fresh(50_000_000, 50_000_000);
        let mut holder = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut holder, 1_000_000, 1, t0, 0).unwrap();
        let at_one_x = unclaimed(&pool, &holder).unwrap();
        let t30 = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap();
        let paid = claim_at(&mut pool, &mut holder, t30).unwrap();
        assert_eq!(paid, at_one_x);
        assert_eq!(holder.weight_bps, WEIGHT_TWO_BPS);
        assert_eq!(holder.pending, 0);
    }

    #[test]
    fn transfer_does_not_give_the_recipient_the_sender_clock() {
        let mut pool = PoolBooks::fresh(40_000_000, 40_000_000);
        let mut sender = HolderBooks::default();
        let mut recipient = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut sender, 2_000_000, 1, t0, 0).unwrap();
        let t30 = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap();
        let moved = sender.balance / 2;
        let owed = pool.holder_owed;
        let index = pool.holder_index;
        let coin_reserve = pool.coin_reserve;
        let quote_reserve = pool.quote_reserve;
        apply_holder_transfer(
            &mut pool,
            &mut sender,
            &mut recipient,
            moved,
            t30,
            false,
            true,
            true,
        )
        .unwrap();
        assert_eq!(sender.hold_since, t0);
        assert_eq!(sender.weight_bps, WEIGHT_TWO_BPS);
        assert!(sender.balance > 0);
        assert_eq!(recipient.hold_since, t30);
        assert_eq!(recipient.weight_bps, WEIGHT_ONE_BPS);
        assert_ne!(recipient.hold_since, sender.hold_since);
        assert_eq!(recipient.balance, moved);
        assert_eq!(pool.holder_owed, owed);
        assert_eq!(pool.holder_index, index);
        assert_eq!(pool.coin_reserve, coin_reserve);
        assert_eq!(pool.quote_reserve, quote_reserve);
        solvent(&pool, &[&sender, &recipient]);
    }

    #[test]
    fn transfer_settles_the_recipient_then_averages_the_clock() {
        let mut pool = PoolBooks::fresh(50_000_000, 50_000_000);
        let mut sender = HolderBooks::default();
        let mut recipient = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut sender, 1_000_000, 1, t0, 0).unwrap();
        apply_buy(&mut pool, &mut recipient, 1_000_000, 1, t0, 0).unwrap();
        let t30 = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap();
        let accrued = unclaimed(&pool, &recipient).unwrap();
        assert!(accrued > 0);
        let since = recipient.hold_since;
        let moved = sender.balance / 3;
        let old_balance = recipient.balance;
        apply_holder_transfer(
            &mut pool,
            &mut sender,
            &mut recipient,
            moved,
            t30,
            false,
            true,
            true,
        )
        .unwrap();
        assert!(recipient.pending >= accrued);
        assert_eq!(unclaimed(&pool, &recipient).unwrap(), accrued);
        let held = (u128::from(old_balance) * u128::from(HOLD_MONTH_SECS))
            .div_ceil(u128::from(old_balance + moved)) as u64;
        assert_eq!(recipient.hold_since, t30 - held as i64);
        assert_ne!(recipient.hold_since, since);
        assert_eq!(recipient.weight_bps, hold_weight_bps(held));
        assert_eq!(sender.hold_since, t0);
        // Index rounding can show one phantom atom. A claim drops it.
        at_most_one_phantom(&pool, &[&sender, &recipient]);
        let owed = pool.holder_owed;
        let _ = claim_at(&mut pool, &mut sender, t30);
        let _ = claim_at(&mut pool, &mut recipient, t30);
        assert!(pool.holder_owed <= owed);
    }

    #[test]
    fn holder_pot_stays_solvent_across_transfers_at_two_x() {
        let mut pool = PoolBooks::fresh(80_000_000, 80_000_000);
        let mut a = HolderBooks::default();
        let mut b = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut a, 3_000_000, 1, t0, 0).unwrap();
        apply_buy(&mut pool, &mut b, 1_000_000, 1, t0, 0).unwrap();
        let t30 = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap();
        let pot = pool.holder_owed;
        let coin_reserve = pool.coin_reserve;
        for step in 0..24 {
            let now = t30 + step;
            if a.balance > 1 {
                let amt = (a.balance / 2).max(1);
                apply_holder_transfer(&mut pool, &mut a, &mut b, amt, now, false, true, true)
                    .unwrap();
            }
            if b.balance > 1 {
                let amt = (b.balance / 2).max(1);
                apply_holder_transfer(&mut pool, &mut b, &mut a, amt, now, false, true, true)
                    .unwrap();
            }
            at_most_one_phantom(&pool, &[&a, &b]);
            assert_eq!(pool.holder_owed, pot);
            assert_eq!(pool.coin_reserve, coin_reserve);
        }
        let right_a = unclaimed(&pool, &a).unwrap();
        let right_b = unclaimed(&pool, &b).unwrap();
        assert!(u128::from(right_a) + u128::from(right_b) <= u128::from(pool.holder_owed) + 1);
        if right_a > 0 {
            let paid = claim_at(&mut pool, &mut a, t30 + 24).unwrap();
            assert!(paid <= right_a);
        }
        if right_b > 0 {
            let paid = claim_at(&mut pool, &mut b, t30 + 24).unwrap();
            assert!(paid <= right_b);
        }
        solvent(&pool, &[&a, &b]);
    }

    #[test]
    fn transfer_noop_and_shortfall_leave_the_books_safe() {
        let mut pool = PoolBooks::fresh(30_000_000, 30_000_000);
        let mut sender = HolderBooks::default();
        let mut recipient = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut sender, 1_000_000, 1, t0, 0).unwrap();
        let protocol = pool.protocol_owed;
        let creator = pool.creator_owed;
        let buyback = pool.buyback_owed;
        let owed = pool.holder_owed;
        let same = sender.clone();
        let mut other = recipient.clone();
        apply_holder_transfer(&mut pool, &mut sender, &mut other, 10, t0 + 5, true, true, true)
            .unwrap();
        assert_eq!(sender, same);
        assert_eq!(other, recipient);
        apply_holder_transfer(
            &mut pool,
            &mut sender,
            &mut recipient,
            0,
            t0 + 5,
            false,
            true,
            true,
        )
        .unwrap();
        assert_eq!(sender, same);
        assert_eq!(recipient.balance, 0);
        // A shortfall against the record is refused and changes nothing. The
        // hook always passes the real pre-transfer balance, so it reconciles
        // first and never reaches this.
        let tracked = sender.balance;
        let pool_before = pool.clone();
        assert_eq!(
            apply_holder_transfer(
                &mut pool,
                &mut sender,
                &mut recipient,
                tracked + 10,
                t0 + 6,
                false,
                true,
                true,
            ),
            Err(BookError::InsufficientBalance)
        );
        assert_eq!(pool, pool_before);
        assert_eq!(sender, same);
        assert_eq!(recipient.balance, 0);
        apply_holder_transfer(
            &mut pool,
            &mut sender,
            &mut recipient,
            tracked,
            t0 + 6,
            false,
            true,
            true,
        )
        .unwrap();
        assert_eq!(sender.balance, 0);
        assert_eq!(sender.hold_since, 0);
        assert_eq!(recipient.balance, tracked);
        assert_eq!(recipient.hold_since, t0 + 6);
        assert_eq!(recipient.weight_bps, WEIGHT_ONE_BPS);
        assert_eq!(pool.protocol_owed, protocol);
        assert_eq!(pool.creator_owed, creator);
        assert_eq!(pool.buyback_owed, buyback);
        assert_eq!(pool.holder_owed, owed);
        solvent(&pool, &[&sender, &recipient]);
    }

    #[test]
    fn vault_side_of_a_transfer_is_not_a_holder() {
        let mut pool = PoolBooks::fresh(20_000_000, 20_000_000);
        let mut sender = HolderBooks::default();
        let mut vault = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut sender, 1_000_000, 1, t0, 0).unwrap();
        let since = sender.hold_since;
        let moved = sender.balance / 4;
        let left = sender.balance - moved;
        let coin_reserve = pool.coin_reserve;
        let quote_reserve = pool.quote_reserve;
        let owed = pool.holder_owed;
        apply_holder_transfer(&mut pool, &mut sender, &mut vault, moved, t0 + 3, false, true, false)
            .unwrap();
        assert_eq!(vault, HolderBooks::default());
        assert_eq!(sender.balance, left);
        assert_eq!(sender.hold_since, since);
        assert_eq!(pool.coin_reserve, coin_reserve);
        assert_eq!(pool.quote_reserve, quote_reserve);
        assert_eq!(pool.holder_owed, owed);
        solvent(&pool, &[&sender]);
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
        if fee == 0 {
            return part == 0;
        }
        u128::from(part) * 100 <= u128::from(fee) * 40
    }

    /// M4: before the fix, any incoming transfer reset the recipient to 1x,
    /// so anyone could grief a long-term holder with 1-atom transfers.
    #[test]
    fn dust_cannot_reset_a_long_holders_clock() {
        let mut pool = PoolBooks::fresh(50_000_000, 50_000_000);
        let mut whale = HolderBooks::default();
        let mut griefer = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut whale, 5_000_000, 1, t0, 0).unwrap();
        apply_buy(&mut pool, &mut griefer, 1_000_000, 1, t0, 0).unwrap();
        let later = t0 + i64::try_from(HOLD_MONTH_SECS).unwrap() + 86_400;
        for step in 0..100 {
            apply_holder_transfer(&mut pool, &mut griefer, &mut whale, 1, later + step, false, true, true)
                .unwrap();
        }
        assert_eq!(whale.hold_since, t0);
        assert_eq!(whale.weight_bps, WEIGHT_TWO_BPS);
        at_most_one_phantom(&pool, &[&whale, &griefer]);
    }

    #[test]
    fn a_gift_moves_the_clock_in_proportion_and_never_forward() {
        let mut pool = PoolBooks::fresh(50_000_000, 50_000_000);
        let mut a = HolderBooks::default();
        let mut b = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut a, 2_000_000, 1, t0, 0).unwrap();
        apply_buy(&mut pool, &mut b, 2_000_000, 1, t0 + 100, 0).unwrap();
        for wait in [0i64, 1, 59, 3_600, 86_400, 40 * 86_400] {
            let now = t0 + 100 + wait;
            let held_before = u64::try_from(now - a.hold_since).unwrap();
            let gift = (b.balance / 7).max(1);
            let old = a.balance;
            apply_holder_transfer(&mut pool, &mut b, &mut a, gift, now, false, true, true).unwrap();
            let held_after = u64::try_from(now - a.hold_since).unwrap();
            assert!(held_after <= held_before);
            let expected = (u128::from(old) * u128::from(held_before))
                .div_ceil(u128::from(a.balance)) as u64;
            assert_eq!(held_after, expected);
            assert_eq!(a.weight_bps, hold_weight_bps(held_after));
            at_most_one_phantom(&pool, &[&a, &b]);
        }
    }

    /// L1: a direct Token-2022 burn skips the hook. Reconciling against the
    /// coin account removes the ghost weight and returns the burned coins'
    /// accrual since the last checkpoint to the pot.
    #[test]
    fn direct_burn_is_reconciled_and_its_accrual_returned_to_the_pot() {
        let mut pool = PoolBooks::fresh(50_000_000, 50_000_000);
        let mut burner = HolderBooks::default();
        let mut other = HolderBooks::default();
        let mut trader = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut burner, 2_000_000, 1, t0, 0).unwrap();
        apply_buy(&mut pool, &mut other, 2_000_000, 1, t0, 0).unwrap();
        let checkpoint_pending = burner.pending;
        // Burner burns three quarters of the bag outside the program.
        let ata = burner.balance / 4;
        // Fees keep arriving while the record is stale.
        apply_buy(&mut pool, &mut trader, 3_000_000, 1, t0 + 10, 0).unwrap();
        let ghost = pending_accrual(&burner, pool.holder_index).unwrap();
        let kept_view = HolderBooks {
            balance: ata,
            ..burner.clone()
        };
        let kept = pending_accrual(&kept_view, pool.holder_index).unwrap();
        assert!(ghost > kept);
        let unallocated = pool.holder_unallocated;
        let owed = pool.holder_owed;

        assert!(apply_sync_holder(&mut pool, &mut burner, ata, t0 + 20).unwrap());
        assert_eq!(burner.balance, ata);
        assert_eq!(burner.pending, checkpoint_pending + kept);
        assert_eq!(pool.holder_unallocated, unallocated + (ghost - kept));
        assert_eq!(pool.holder_owed, owed);
        assert_eq!(
            pool.holder_weighted,
            shares(burner.balance, burner.weight_bps).unwrap()
                + shares(other.balance, other.weight_bps).unwrap()
                + shares(trader.balance, trader.weight_bps).unwrap()
        );
        at_most_one_phantom(&pool, &[&burner, &other, &trader]);
        // Matching record: nothing to do.
        let before = (pool.clone(), burner.clone());
        assert!(!apply_sync_holder(&mut pool, &mut burner, ata, t0 + 30).unwrap());
        assert_eq!((pool.clone(), burner.clone()), before);
        // The next fee hands the forfeited quote to the remaining holders.
        let other_before = unclaimed(&pool, &other).unwrap();
        let trader_coins = trader.balance;
        apply_buy(&mut pool, &mut trader, 1_000_000, 1, t0 + 40, trader_coins).unwrap();
        assert!(unclaimed(&pool, &other).unwrap() > other_before);
        at_most_one_phantom(&pool, &[&burner, &other, &trader]);
        // A full burn clears the position.
        assert!(apply_sync_holder(&mut pool, &mut burner, 0, t0 + 50).unwrap());
        assert_eq!(burner.balance, 0);
        assert_eq!(burner.weight_bps, 0);
        assert_eq!(burner.hold_since, 0);
        at_most_one_phantom(&pool, &[&burner, &other, &trader]);
    }

    /// The hook passes the real pre-transfer balances. A stale sender record
    /// (after a burn) is reconciled first instead of keeping ghost weight.
    #[test]
    fn hook_transfer_reconciles_a_stale_sender_first() {
        let mut pool = PoolBooks::fresh(50_000_000, 50_000_000);
        let mut sender = HolderBooks::default();
        let mut recipient = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut sender, 2_000_000, 1, t0, 0).unwrap();
        let actual = sender.balance / 2;
        let amount = actual / 2;
        apply_hook_transfer(
            &mut pool,
            Some(TransferSide {
                books: &mut sender,
                before: Some(actual),
            }),
            Some(TransferSide {
                books: &mut recipient,
                before: Some(0),
            }),
            amount,
            t0 + 5,
        )
        .unwrap();
        assert_eq!(sender.balance, actual - amount);
        assert_eq!(recipient.balance, amount);
        assert_eq!(
            pool.holder_weighted,
            shares(sender.balance, sender.weight_bps).unwrap()
                + shares(recipient.balance, recipient.weight_bps).unwrap()
        );
        at_most_one_phantom(&pool, &[&sender, &recipient]);
    }
}
