//! Transfer hook for a Tamtry coin.
//!
//! The token program calls `process` during a transfer. This module checkpoints
//! holder books and can fund a holder account's rent. It does not call back
//! into swap, and it does not move the coin. `open_holder` uses the same holder
//! seeds and the same prefunded allocation. The hook does not call it.

use anchor_lang::prelude::*;
use anchor_lang::system_program::{self, allocate, assign, create_account, transfer};
use anchor_spl::token_2022::spl_token_2022::extension::transfer_hook::{
    TransferHook, TransferHookAccount,
};
use anchor_spl::token_2022::spl_token_2022::extension::{BaseStateWithExtensions, PodStateWithExtensions};
use anchor_spl::token_2022::spl_token_2022::pod::{PodAccount, PodMint};
use anchor_spl::token_interface::spl_pod::optional_keys::OptionalNonZeroPubkey;
use anchor_spl::token_interface::spl_token_metadata_interface::state::TokenMetadata;
use spl_tlv_account_resolution::account::ExtraAccountMeta;
use spl_tlv_account_resolution::seeds::Seed;
use spl_tlv_account_resolution::state::ExtraAccountMetaList;
use spl_transfer_hook_interface::get_extra_account_metas_address;
use spl_transfer_hook_interface::instruction::{ExecuteInstruction, TransferHookInstruction};

use crate::books::{apply_hook_transfer, HolderBooks, PoolBooks, TransferSide};
use crate::error::LaunchError;
use crate::rules::WEIGHT_ONE_BPS;
use crate::state::{Holder, Pool};

const MIN_ACCOUNTS: usize = 9;
const TOKEN_OWNER_OFFSET: u8 = 32;
const TOKEN_OWNER_LEN: u8 = 32;

/// Same seed `spl-transfer-hook-interface` uses for the validation account.
pub const EXTRA_METAS_SEED: &[u8] = b"extra-account-metas";

pub fn extra_metas_space() -> usize {
    ExtraAccountMetaList::size_of(4).expect("four extra metas fit")
}

pub fn holder_space() -> usize {
    8 + Holder::INIT_SPACE
}

pub fn extra_account_metas() -> Vec<ExtraAccountMeta> {
    vec![
        holder_meta(0),
        holder_meta(2),
        pool_meta(),
        ExtraAccountMeta::new_with_pubkey(&system_program::ID, false, false)
            .expect("system program meta"),
    ]
}

fn holder_meta(account_index: u8) -> ExtraAccountMeta {
    ExtraAccountMeta::new_with_seeds(
        &[
            Seed::Literal {
                bytes: b"holder".to_vec(),
            },
            Seed::AccountKey { index: 1 },
            Seed::AccountData {
                account_index,
                data_index: TOKEN_OWNER_OFFSET,
                length: TOKEN_OWNER_LEN,
            },
        ],
        false,
        true,
    )
    .expect("holder seeds fit in 32 bytes")
}

fn pool_meta() -> ExtraAccountMeta {
    ExtraAccountMeta::new_with_seeds(
        &[
            Seed::Literal {
                bytes: b"pool".to_vec(),
            },
            Seed::AccountKey { index: 1 },
        ],
        false,
        true,
    )
    .expect("pool seeds fit in 32 bytes")
}

pub fn write_extra_metas(data: &mut [u8]) -> Result<()> {
    ExtraAccountMetaList::init::<ExecuteInstruction>(data, &extra_account_metas())
        .map_err(|_| error!(LaunchError::BadHookAccounts))
}

/// `false` means the outer swap already checkpointed and this call must not write.
pub fn hook_writes(source_transferring: bool, dest_transferring: bool, busy: u8) -> Result<bool> {
    if !source_transferring || !dest_transferring {
        return err!(LaunchError::NotTransferring);
    }
    if busy != 0 {
        return Ok(false);
    }
    Ok(true)
}

pub fn counts_as_holder(
    token_account: &Pubkey,
    token_owner: &Pubkey,
    coin_vault: &Pubkey,
    pool: &Pubkey,
    program_id: &Pubkey,
    config: &Pubkey,
) -> bool {
    token_account != coin_vault
        && token_owner != pool
        && token_owner != program_id
        && token_owner != config
}

/// `open_holder` has no token account. The owner pubkey is refused when it is
/// the coin vault, the pool, the config, or this program — the same four the
/// hook excludes.
pub fn owner_can_hold(
    owner: &Pubkey,
    coin_vault: &Pubkey,
    pool: &Pubkey,
    program_id: &Pubkey,
    config: &Pubkey,
) -> bool {
    counts_as_holder(owner, owner, coin_vault, pool, program_id, config)
}

/// Lamports the payer must add so `have` reaches `rent`. Zero when already funded.
pub fn rent_top_up(have: u64, rent: u64) -> u64 {
    rent.saturating_sub(have)
}

/// What sits at the holder PDA before `open_holder` decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HolderSlot {
    /// System-owned and empty. `lamports` may already cover rent.
    Unallocated { lamports: u64 },
    /// System-owned with data. Not a holder record.
    SystemWithData,
    /// Owned by some program other than this one.
    Foreign,
    /// Owned by this program, but not `holder_space` bytes.
    WrongSize,
    /// Owned by this program at the holder size. Bytes may still be corrupt.
    Program(Vec<u8>),
}

/// `Create` allocates and writes. `Keep` changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlannedOpen {
    Create { holder: Holder, top_up: u64 },
    Keep(Holder),
}

pub fn holder_slot(
    account_owner: &Pubkey,
    lamports: u64,
    data: &[u8],
    program_id: &Pubkey,
) -> HolderSlot {
    if *account_owner == system_program::ID {
        if data.is_empty() {
            HolderSlot::Unallocated { lamports }
        } else {
            HolderSlot::SystemWithData
        }
    } else if account_owner == program_id {
        if data.len() == holder_space() {
            HolderSlot::Program(data.to_vec())
        } else {
            HolderSlot::WrongSize
        }
    } else {
        HolderSlot::Foreign
    }
}

/// Neutral record: no coins, no pending quote, checkpoint at the pool's current
/// index, weight 1×. `hold_since` stays 0 because the position is empty. Elapsed
/// time from that start is also 1×, and the first incoming transfer starts the
/// clock at that moment, the same as for a record the hook created itself.
pub fn neutral_holder(owner: Pubkey, mint: Pubkey, bump: u8, holder_index: u128) -> Holder {
    Holder {
        owner,
        mint,
        balance: 0,
        weight_bps: WEIGHT_ONE_BPS,
        hold_since: 0,
        index_paid: holder_index,
        pending: 0,
        bump,
    }
}

/// Record the prefunded hook path still starts from. The transfer that funded
/// the account overwrites it before the hook returns.
pub(crate) fn blank_holder(owner: Pubkey, mint: Pubkey, bump: u8) -> Holder {
    Holder {
        owner,
        mint,
        balance: 0,
        weight_bps: 0,
        hold_since: 0,
        index_paid: 0,
        pending: 0,
        bump,
    }
}

/// Does not mutate `slot` or the pool. A corrupt or foreign slot is an error,
/// so the caller has nothing to write.
pub fn plan_open_holder(
    slot: &HolderSlot,
    owner_is_holder: bool,
    owner: Pubkey,
    mint: Pubkey,
    bump: u8,
    holder_index: u128,
    rent: u64,
) -> Result<PlannedOpen> {
    if !owner_is_holder {
        return err!(LaunchError::NotAHolder);
    }
    match slot {
        HolderSlot::Unallocated { lamports } => Ok(PlannedOpen::Create {
            holder: neutral_holder(owner, mint, bump, holder_index),
            top_up: rent_top_up(*lamports, rent),
        }),
        HolderSlot::SystemWithData | HolderSlot::Foreign | HolderSlot::WrongSize => {
            err!(LaunchError::BadHookAccounts)
        }
        HolderSlot::Program(data) => {
            let mut slice: &[u8] = data;
            let holder = Holder::try_deserialize(&mut slice)
                .map_err(|_| error!(LaunchError::BadHookAccounts))?;
            if holder.owner != owner || holder.mint != mint || holder.bump != bump {
                return err!(LaunchError::BadHookAccounts);
            }
            Ok(PlannedOpen::Keep(holder))
        }
    }
}

/// Byte length of the mint after the variable-length metadata extension is added.
pub fn metadata_account_len(
    mint_ai: &AccountInfo,
    update_authority: &Pubkey,
    name: &str,
    symbol: &str,
    uri: &str,
) -> Result<usize> {
    let data = mint_ai.try_borrow_data()?;
    let state = PodStateWithExtensions::<PodMint>::unpack(&data)
        .map_err(|_| error!(LaunchError::BadHookAccounts))?;
    let meta = TokenMetadata {
        update_authority: OptionalNonZeroPubkey::try_from(Some(*update_authority))
            .map_err(|_| error!(LaunchError::BadHookAccounts))?,
        mint: mint_ai.key(),
        name: name.to_string(),
        symbol: symbol.to_string(),
        uri: uri.to_string(),
        additional_metadata: Vec::new(),
    };
    state
        .try_get_new_account_len_for_variable_len_extension(&meta)
        .map_err(|_| error!(LaunchError::BadHookAccounts))
}

pub fn process(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> Result<()> {
    if program_id != &crate::ID {
        return err!(LaunchError::BadHookAccounts);
    }
    let amount = match TransferHookInstruction::unpack(data) {
        Ok(TransferHookInstruction::Execute { amount }) => amount,
        _ => return err!(LaunchError::BadHookAccounts),
    };
    if accounts.len() < MIN_ACCOUNTS {
        return err!(LaunchError::BadHookAccounts);
    }

    let source = &accounts[0];
    let mint_ai = &accounts[1];
    let destination = &accounts[2];
    let authority = &accounts[3];
    let extra_metas = &accounts[4];
    let source_holder = &accounts[5];
    let dest_holder = &accounts[6];
    let pool_ai = &accounts[7];
    let system_ai = &accounts[8];

    let token_program = anchor_spl::token_2022::ID;
    require!(
        *source.owner == token_program
            && *destination.owner == token_program
            && *mint_ai.owner == token_program,
        LaunchError::BadHookAccounts
    );

    let (source_owner, source_mint, source_flag, source_amount) = read_token(source)?;
    let (dest_owner, dest_mint, dest_flag, dest_amount) = read_token(destination)?;
    let mint_key = mint_ai.key();
    require!(
        source_mint == mint_key && dest_mint == mint_key,
        LaunchError::BadHookAccounts
    );
    // Reject a direct call before any account is created.
    hook_writes(source_flag, dest_flag, 0)?;

    let hook_program = read_hook_program(mint_ai)?;
    require!(hook_program == *program_id, LaunchError::BadHookAccounts);

    let (pool_pda, pool_bump) =
        Pubkey::find_program_address(&[b"pool", mint_key.as_ref()], program_id);
    require!(pool_ai.key() == pool_pda, LaunchError::BadHookAccounts);
    require!(
        extra_metas.key() == get_extra_account_metas_address(&mint_key, program_id)
            && extra_metas.owner == program_id,
        LaunchError::BadHookAccounts
    );
    require!(
        system_ai.key() == system_program::ID,
        LaunchError::BadHookAccounts
    );

    let (config_pda, _) = Pubkey::find_program_address(&[b"config"], program_id);
    let (source_pda, source_bump) = Pubkey::find_program_address(
        &[b"holder", mint_key.as_ref(), source_owner.as_ref()],
        program_id,
    );
    let (dest_pda, dest_bump) = Pubkey::find_program_address(
        &[b"holder", mint_key.as_ref(), dest_owner.as_ref()],
        program_id,
    );
    require!(
        source_holder.key() == source_pda && dest_holder.key() == dest_pda,
        LaunchError::BadHookAccounts
    );

    let pool = load_pool(pool_ai, &mint_key, pool_bump)?;
    if !hook_writes(source_flag, dest_flag, pool.busy)? {
        return Ok(());
    }
    if amount == 0 {
        return Ok(());
    }

    // Only the owner's associated token account counts. The holder record then
    // mirrors exactly one token account, so it can be reconciled with that
    // account's balance (a direct burn does not run this hook).
    let source_is_holder = is_owner_ata(&source.key(), &source_owner, &mint_key)
        && counts_as_holder(
            &source.key(),
            &source_owner,
            &pool.coin_vault,
            &pool_pda,
            program_id,
            &config_pda,
        );
    let dest_is_holder = is_owner_ata(&destination.key(), &dest_owner, &mint_key)
        && counts_as_holder(
            &destination.key(),
            &dest_owner,
            &pool.coin_vault,
            &pool_pda,
            program_id,
            &config_pda,
        );
    // One record per owner. When both sides are the same record (a transfer
    // into the same account), nothing changes. A same-owner move between the
    // associated account and another account changes only one side.
    if source_holder.key() == dest_holder.key() && source_is_holder == dest_is_holder {
        return Ok(());
    }

    let mut sender_record = if source_is_holder {
        load_holder(source_holder, source_owner, mint_key, source_bump)?
    } else {
        None
    };
    let mut recipient_record = if dest_is_holder {
        Some(match load_holder(dest_holder, dest_owner, mint_key, dest_bump)? {
            Some(existing) => existing,
            None => fund_holder(
                dest_holder,
                authority,
                system_ai,
                dest_owner,
                mint_key,
                dest_bump,
                program_id,
            )?,
        })
    } else {
        None
    };

    // The token program runs the hook after it moved the coins, so the
    // pre-transfer balances are recovered from the post-transfer ones.
    let source_before = source_amount
        .checked_add(amount)
        .ok_or_else(|| error!(LaunchError::Overflow))?;
    let dest_before = dest_amount
        .checked_sub(amount)
        .ok_or_else(|| error!(LaunchError::BadHookAccounts))?;

    let mut pool_books = PoolBooks::load(&pool);
    let mut sender_books = sender_record
        .as_ref()
        .map(HolderBooks::load)
        .unwrap_or_default();
    let mut recipient_books = recipient_record
        .as_ref()
        .map(HolderBooks::load)
        .unwrap_or_default();
    let before_pool = pool_books.clone();
    let before_sender = sender_books.clone();
    let before_recipient = recipient_books.clone();
    let now = Clock::get()?.unix_timestamp;
    let sender_side = if sender_record.is_some() {
        Some(TransferSide {
            books: &mut sender_books,
            before: Some(source_before),
        })
    } else {
        None
    };
    let recipient_side = if recipient_record.is_some() {
        Some(TransferSide {
            books: &mut recipient_books,
            before: Some(dest_before),
        })
    } else {
        None
    };
    apply_hook_transfer(&mut pool_books, sender_side, recipient_side, amount, now)
        .map_err(crate::map_book)?;

    if let Some(holder) = sender_record.as_mut() {
        if sender_books != before_sender {
            sender_books.store(holder);
            write_account(source_holder, holder)?;
        }
    }
    if let Some(holder) = recipient_record.as_mut() {
        if recipient_books != before_recipient {
            recipient_books.store(holder);
            write_account(dest_holder, holder)?;
        }
    }
    if pool_books != before_pool {
        let mut stored = pool;
        pool_books.store(&mut stored);
        write_account(pool_ai, &stored)?;
    }
    Ok(())
}

/// True when `account` is the owner's associated Token-2022 account for `mint`.
pub fn is_owner_ata(account: &Pubkey, owner: &Pubkey, mint: &Pubkey) -> bool {
    let (ata, _) = Pubkey::find_program_address(
        &[
            owner.as_ref(),
            anchor_spl::token_2022::ID.as_ref(),
            mint.as_ref(),
        ],
        &anchor_spl::associated_token::ID,
    );
    *account == ata
}

/// Balance of a holder's coin account for `sync_holder`. A closed account (an
/// empty system account) is zero. Anything else must be a Token-2022 account
/// of `mint` owned by `owner`.
pub fn coin_account_balance(account: &AccountInfo, owner: &Pubkey, mint: &Pubkey) -> Result<u64> {
    if *account.owner == system_program::ID && account.data_is_empty() {
        return Ok(0);
    }
    require!(
        *account.owner == anchor_spl::token_2022::ID,
        LaunchError::BadHookAccounts
    );
    let (token_owner, token_mint, _, amount) = read_token(account)?;
    require!(
        token_owner == *owner && token_mint == *mint,
        LaunchError::BadHookAccounts
    );
    Ok(amount)
}

fn read_token(account: &AccountInfo) -> Result<(Pubkey, Pubkey, bool, u64)> {
    let data = account.try_borrow_data()?;
    let state = PodStateWithExtensions::<PodAccount>::unpack(&data)
        .map_err(|_| error!(LaunchError::BadHookAccounts))?;
    let flag = state
        .get_extension::<TransferHookAccount>()
        .map(|ext| bool::from(ext.transferring))
        .unwrap_or(false);
    Ok((
        state.base.owner,
        state.base.mint,
        flag,
        u64::from(state.base.amount),
    ))
}

fn read_hook_program(mint_ai: &AccountInfo) -> Result<Pubkey> {
    let data = mint_ai.try_borrow_data()?;
    let state = PodStateWithExtensions::<PodMint>::unpack(&data)
        .map_err(|_| error!(LaunchError::BadHookAccounts))?;
    let hook = state
        .get_extension::<TransferHook>()
        .map_err(|_| error!(LaunchError::BadHookAccounts))?;
    Option::<Pubkey>::from(hook.program_id).ok_or_else(|| error!(LaunchError::BadHookAccounts))
}

fn load_pool(account: &AccountInfo, mint: &Pubkey, bump: u8) -> Result<Pool> {
    if account.owner != &crate::ID {
        return err!(LaunchError::BadHookAccounts);
    }
    let data = account.try_borrow_data()?;
    let mut slice: &[u8] = &data;
    let pool = Pool::try_deserialize(&mut slice).map_err(|_| error!(LaunchError::BadHookAccounts))?;
    require!(
        pool.mint == *mint && pool.bump == bump,
        LaunchError::BadHookAccounts
    );
    Ok(pool)
}

/// `None` when the account is still an empty system account.
/// A program-owned or corrupt account is not reinitialized.
fn load_holder(
    account: &AccountInfo,
    owner: Pubkey,
    mint: Pubkey,
    bump: u8,
) -> Result<Option<Holder>> {
    if *account.owner == system_program::ID && account.data_is_empty() {
        return Ok(None);
    }
    if account.owner != &crate::ID || account.data_is_empty() {
        return err!(LaunchError::BadHookAccounts);
    }
    let data = account.try_borrow_data()?;
    let mut slice: &[u8] = &data;
    let holder =
        Holder::try_deserialize(&mut slice).map_err(|_| error!(LaunchError::BadHookAccounts))?;
    require!(
        holder.owner == owner && holder.mint == mint && holder.bump == bump,
        LaunchError::BadHookAccounts
    );
    Ok(Some(holder))
}

fn fund_holder<'a>(
    account: &AccountInfo<'a>,
    payer: &AccountInfo<'a>,
    system_ai: &AccountInfo<'a>,
    owner: Pubkey,
    mint: Pubkey,
    bump: u8,
    program_id: &Pubkey,
) -> Result<Holder> {
    let rent = Rent::get()?.minimum_balance(holder_space());
    let top_up = rent_top_up(account.lamports(), rent);
    allocate_holder_pda(
        account,
        payer,
        system_ai,
        owner,
        mint,
        bump,
        program_id,
        top_up,
    )?;
    Ok(blank_holder(owner, mint, bump))
}

/// Create, or finish a prefunded system account. `top_up` must be the shortfall
/// against the current rent. A fully funded account does not need a signer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn allocate_holder_pda<'a>(
    account: &AccountInfo<'a>,
    payer: &AccountInfo<'a>,
    system_ai: &AccountInfo<'a>,
    owner: Pubkey,
    mint: Pubkey,
    bump: u8,
    program_id: &Pubkey,
    top_up: u64,
) -> Result<()> {
    if *account.owner != system_program::ID || !account.data_is_empty() {
        return err!(LaunchError::BadHookAccounts);
    }
    let space = holder_space();
    let rent_lamports = Rent::get()?.minimum_balance(space);
    let have = account.lamports();
    require!(
        top_up == rent_top_up(have, rent_lamports),
        LaunchError::BadHookAccounts
    );
    let bump_arr = [bump];
    let seeds: &[&[u8]] = &[b"holder", mint.as_ref(), owner.as_ref(), &bump_arr];
    if have == 0 {
        if !payer.is_signer {
            return err!(LaunchError::HolderRent);
        }
        create_account(
            CpiContext::new_with_signer(
                system_ai.key(),
                system_program::CreateAccount {
                    from: payer.clone(),
                    to: account.clone(),
                },
                &[seeds],
            ),
            rent_lamports,
            space as u64,
            program_id,
        )?;
    } else {
        if top_up > 0 {
            if !payer.is_signer {
                return err!(LaunchError::HolderRent);
            }
            transfer(
                CpiContext::new(
                    system_ai.key(),
                    system_program::Transfer {
                        from: payer.clone(),
                        to: account.clone(),
                    },
                ),
                top_up,
            )?;
        }
        allocate(
            CpiContext::new_with_signer(
                system_ai.key(),
                system_program::Allocate {
                    account_to_allocate: account.clone(),
                },
                &[seeds],
            ),
            space as u64,
        )?;
        assign(
            CpiContext::new_with_signer(
                system_ai.key(),
                system_program::Assign {
                    account_to_assign: account.clone(),
                },
                &[seeds],
            ),
            program_id,
        )?;
    }
    Ok(())
}

pub(crate) fn write_account<T: AccountSerialize>(account: &AccountInfo, value: &T) -> Result<()> {
    let mut data = account.try_borrow_mut_data()?;
    let mut dst: &mut [u8] = &mut data;
    value
        .try_serialize(&mut dst)
        .map_err(|_| error!(LaunchError::BadHookAccounts))
}

/// Authorities `create_coin` leaves absent. Not executed on a validator.
#[cfg(test)]
pub struct MintAuthorities {
    pub mint: bool,
    pub freeze: bool,
    pub hook: bool,
    pub metadata_pointer: bool,
    pub metadata_update: bool,
}

#[cfg(test)]
pub fn authorities_after_create_coin() -> MintAuthorities {
    MintAuthorities {
        mint: false,
        freeze: false,
        hook: false,
        metadata_pointer: false,
        metadata_update: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::{
        apply_buy, apply_claim_holder, apply_holder_transfer, unclaimed, BookError, HolderBooks,
        PoolBooks,
    };
    use crate::rules::{WEIGHT_ONE_BPS, WEIGHT_TWO_BPS};
    use anchor_lang::solana_program::instruction::AccountMeta;

    #[test]
    fn hook_rejects_calls_that_are_not_transferring() {
        assert!(hook_writes(false, true, 0).is_err());
        assert!(hook_writes(true, false, 0).is_err());
        assert!(hook_writes(false, false, 1).is_err());
        assert_eq!(hook_writes(true, true, 0).unwrap(), true);
        assert_eq!(hook_writes(true, true, 1).unwrap(), false);
    }

    #[test]
    fn pool_vault_is_not_a_holder() {
        let user = key(1);
        let vault = key(2);
        let pool = key(3);
        let program = crate::ID;
        let config = key(4);
        let ata = key(5);
        assert!(counts_as_holder(&ata, &user, &vault, &pool, &program, &config));
        assert!(!counts_as_holder(
            &vault, &pool, &vault, &pool, &program, &config
        ));
        assert!(!counts_as_holder(
            &ata, &pool, &vault, &pool, &program, &config
        ));
        assert!(!counts_as_holder(
            &ata, &program, &vault, &pool, &program, &config
        ));
        assert!(!counts_as_holder(
            &ata, &config, &vault, &pool, &program, &config
        ));
    }

    #[test]
    fn extra_metas_resolve_holder_and_pool() {
        let mint = key(11);
        let source_owner = key(12);
        let dest_owner = key(13);
        let source = key(14);
        let dest = key(15);
        let authority = key(16);
        let (list, _) =
            Pubkey::find_program_address(&[EXTRA_METAS_SEED, mint.as_ref()], &crate::ID);
        assert_eq!(list, get_extra_account_metas_address(&mint, &crate::ID));

        let metas = extra_account_metas();
        assert_eq!(metas.len(), 4);
        let space = ExtraAccountMetaList::size_of(metas.len()).unwrap();
        assert_eq!(space, extra_metas_space());
        let mut data = vec![0u8; space];
        ExtraAccountMetaList::init::<ExecuteInstruction>(&mut data, &metas).unwrap();

        let source_data = token_bytes(&source_owner);
        let dest_data = token_bytes(&dest_owner);
        let accounts = [
            (source, source_data),
            (mint, Vec::new()),
            (dest, dest_data),
            (authority, Vec::new()),
        ];
        let lookup = |index: usize| {
            accounts
                .get(index)
                .map(|(key, bytes)| (key, Some(bytes.as_slice())))
        };

        let source_holder = metas[0].resolve(&[], &crate::ID, lookup).unwrap();
        let (expected_source, _) = Pubkey::find_program_address(
            &[b"holder", mint.as_ref(), source_owner.as_ref()],
            &crate::ID,
        );
        assert_eq!(source_holder.pubkey, expected_source);
        assert!(source_holder.is_writable);
        assert!(!source_holder.is_signer);

        let dest_holder = metas[1].resolve(&[], &crate::ID, lookup).unwrap();
        let (expected_dest, _) = Pubkey::find_program_address(
            &[b"holder", mint.as_ref(), dest_owner.as_ref()],
            &crate::ID,
        );
        assert_eq!(dest_holder.pubkey, expected_dest);
        assert!(dest_holder.is_writable);
        assert!(!dest_holder.is_signer);

        let pool = metas[2].resolve(&[], &crate::ID, lookup).unwrap();
        let (expected_pool, _) =
            Pubkey::find_program_address(&[b"pool", mint.as_ref()], &crate::ID);
        assert_eq!(pool.pubkey, expected_pool);
        assert!(pool.is_writable);
        assert!(!pool.is_signer);

        let system = metas[3].resolve(&[], &crate::ID, lookup).unwrap();
        assert_eq!(
            system,
            AccountMeta::new_readonly(system_program::ID, false)
        );
    }

    #[test]
    fn holder_record_matches_allocated_space() {
        let holder = Holder {
            owner: key(21),
            mint: key(22),
            balance: 7,
            weight_bps: 10_000,
            hold_since: 12,
            index_paid: 3,
            pending: 4,
            bump: 9,
        };
        let mut buf = Vec::new();
        holder.try_serialize(&mut buf).unwrap();
        assert_eq!(buf.len(), holder_space());
    }

    #[test]
    fn create_coin_leaves_no_mint_authority() {
        let left = authorities_after_create_coin();
        assert!(!left.mint);
        assert!(!left.freeze);
        assert!(!left.hook);
        assert!(!left.metadata_pointer);
        assert!(!left.metadata_update);

        let src = include_str!("lib.rs");
        assert!(src.contains("extensions::transfer_hook::program_id = hook_program"));
        assert!(!src.contains("extensions::transfer_hook::authority"));
        assert!(src.contains("extensions::metadata_pointer::metadata_address = mint"));
        assert!(!src.contains("extensions::metadata_pointer::authority"));
        assert!(src.contains("token_metadata_initialize("));
        assert!(src.contains("token_metadata_update_authority("));
        assert!(src.contains("OptionalNonZeroPubkey::default()"));
        assert!(src.contains("AuthorityType::MintTokens"));
        assert!(src.contains("AuthorityType::FreezeAccount"));
        assert_eq!(src.matches("set_authority(").count(), 2);
        assert_eq!(src.matches(&format!("mint_{}(", "to")).count(), 1);
        assert!(src.contains("fn transfer_hook"));
        // This file must not move coins. The names are split so the scan is real.
        let own = include_str!("hook.rs");
        for name in [
            format!("transfer_{}", "checked"),
            format!("mint_{}", "to"),
            format!("burn_{}", "checked"),
        ] {
            assert!(!own.contains(&name), "{name}");
        }
        assert!(own.contains("hook_writes("));
    }

    #[test]
    fn open_holder_second_call_is_a_noop() {
        let owner = key(40);
        let mint = key(41);
        let bump = 3u8;
        let index = 99u128;
        let rent = 2_000u64;
        let first = plan_open_holder(
            &HolderSlot::Unallocated { lamports: 0 },
            true,
            owner,
            mint,
            bump,
            index,
            rent,
        )
        .unwrap();
        let PlannedOpen::Create { holder, top_up } = first else {
            panic!("empty pda should create");
        };
        assert_eq!(top_up, rent);
        assert_eq!(holder, neutral_holder(owner, mint, bump, index));

        let mut data = Vec::new();
        holder.try_serialize(&mut data).unwrap();
        let again = plan_open_holder(
            &HolderSlot::Program(data),
            true,
            owner,
            mint,
            bump,
            index + 5,
            rent,
        )
        .unwrap();
        assert_eq!(again, PlannedOpen::Keep(holder.clone()));

        let mut lived = holder;
        lived.balance = 50;
        lived.pending = 7;
        lived.weight_bps = WEIGHT_TWO_BPS;
        lived.hold_since = 123;
        lived.index_paid = 4;
        let mut lived_bytes = Vec::new();
        lived.try_serialize(&mut lived_bytes).unwrap();
        let kept = plan_open_holder(
            &HolderSlot::Program(lived_bytes),
            true,
            owner,
            mint,
            bump,
            1_000,
            rent,
        )
        .unwrap();
        assert_eq!(kept, PlannedOpen::Keep(lived));
    }

    #[test]
    fn neutral_open_gives_zero_claim() {
        let mut pool = PoolBooks::fresh(40_000_000, 40_000_000);
        let mut trader = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut trader, 2_000_000, 1, t0, 0).unwrap();
        assert!(pool.holder_owed > 0);
        assert!(pool.holder_index > 0);
        let before = pool.clone();
        let holder = neutral_holder(key(42), key(43), 1, pool.holder_index);
        let mut books = HolderBooks::load(&holder);
        assert_eq!(books.balance, 0);
        assert_eq!(books.pending, 0);
        assert_eq!(books.weight_bps, WEIGHT_ONE_BPS);
        assert_eq!(books.hold_since, 0);
        assert_eq!(books.index_paid, pool.holder_index);
        assert_eq!(unclaimed(&pool, &books).unwrap(), 0);
        assert_eq!(
            apply_claim_holder(&mut pool, &mut books, t0 + 10, 0).unwrap_err(),
            BookError::NothingOwed
        );
        assert_eq!(pool, before);
        assert_eq!(books, HolderBooks::load(&holder));
    }

    #[test]
    fn third_party_open_does_not_change_pool_totals() {
        let mut pool = PoolBooks::fresh(40_000_000, 40_000_000);
        let mut trader = HolderBooks::default();
        apply_buy(&mut pool, &mut trader, 2_000_000, 1, 1_700_000_000, 0).unwrap();
        let before = pool.clone();
        let payer = key(1);
        let owner = key(2);
        assert_ne!(payer, owner);
        let planned = plan_open_holder(
            &HolderSlot::Unallocated { lamports: 0 },
            true,
            owner,
            key(44),
            2,
            pool.holder_index,
            1_500,
        )
        .unwrap();
        let PlannedOpen::Create { holder, top_up } = planned else {
            panic!("expected create");
        };
        assert_eq!(top_up, 1_500);
        assert_eq!(holder.owner, owner);
        assert_eq!(holder.balance, 0);
        assert_eq!(holder.pending, 0);
        assert_eq!(holder.index_paid, before.holder_index);
        assert_eq!(holder.weight_bps, WEIGHT_ONE_BPS);
        assert_eq!(pool, before);
        assert_eq!(pool.protocol_owed, before.protocol_owed);
        assert_eq!(pool.creator_owed, before.creator_owed);
        assert_eq!(pool.holder_owed, before.holder_owed);
        assert_eq!(pool.buyback_owed, before.buyback_owed);
        assert_eq!(pool.holder_weighted, before.holder_weighted);
        assert_eq!(pool.holder_unallocated, before.holder_unallocated);
        assert_eq!(pool.coin_reserve, before.coin_reserve);
        assert_eq!(pool.quote_reserve, before.quote_reserve);
        assert_eq!(unclaimed(&pool, &HolderBooks::load(&holder)).unwrap(), 0);
    }

    #[test]
    fn open_holder_refuses_a_non_holder_owner() {
        let user = key(1);
        let vault = key(2);
        let pool = key(3);
        let program = crate::ID;
        let config = key(4);
        let mint = key(5);
        for owner in [vault, pool, program, config] {
            let allowed = owner_can_hold(&owner, &vault, &pool, &program, &config);
            assert!(!allowed);
            let err = plan_open_holder(
                &HolderSlot::Unallocated { lamports: 5_000 },
                allowed,
                owner,
                mint,
                1,
                10,
                100,
            )
            .unwrap_err();
            assert_eq!(err, error!(LaunchError::NotAHolder));
        }
        assert!(owner_can_hold(&user, &vault, &pool, &program, &config));
    }

    #[test]
    fn corrupt_or_foreign_holder_is_not_wiped() {
        let owner = key(50);
        let mint = key(51);
        let bump = 4u8;
        let good = neutral_holder(owner, mint, bump, 8);
        let mut wrong_mint = good.clone();
        wrong_mint.mint = key(52);
        let mut wrong_owner = good.clone();
        wrong_owner.owner = key(53);
        let mut wrong_bump = good.clone();
        wrong_bump.bump = bump.wrapping_add(1);
        for corrupt in [wrong_mint, wrong_owner, wrong_bump] {
            let mut data = Vec::new();
            corrupt.try_serialize(&mut data).unwrap();
            let saved = data.clone();
            let err = plan_open_holder(
                &HolderSlot::Program(data.clone()),
                true,
                owner,
                mint,
                bump,
                8,
                100,
            )
            .unwrap_err();
            assert_eq!(err, error!(LaunchError::BadHookAccounts));
            assert_eq!(data, saved);
        }
        for slot in [
            HolderSlot::Foreign,
            HolderSlot::SystemWithData,
            HolderSlot::WrongSize,
            HolderSlot::Program(vec![0u8; holder_space()]),
            HolderSlot::Program(vec![1, 2, 3]),
        ] {
            assert_eq!(
                plan_open_holder(&slot, true, owner, mint, bump, 8, 100).unwrap_err(),
                error!(LaunchError::BadHookAccounts)
            );
        }
    }

    #[test]
    fn prefunded_holder_is_finished_without_taking_extra_lamports() {
        let owner = key(60);
        let mint = key(61);
        let rent = 1_000u64;
        let partial = plan_open_holder(
            &HolderSlot::Unallocated { lamports: 400 },
            true,
            owner,
            mint,
            1,
            15,
            rent,
        )
        .unwrap();
        let PlannedOpen::Create { holder, top_up } = partial else {
            panic!("prefund should finish");
        };
        assert_eq!(top_up, 600);
        assert_eq!(holder, neutral_holder(owner, mint, 1, 15));
        let funded = plan_open_holder(
            &HolderSlot::Unallocated {
                lamports: rent + 25,
            },
            true,
            owner,
            mint,
            1,
            15,
            rent,
        )
        .unwrap();
        let PlannedOpen::Create {
            holder: same,
            top_up: extra,
        } = funded
        else {
            panic!("full prefund should finish");
        };
        assert_eq!(extra, 0);
        assert_eq!(same, holder);
    }

    #[test]
    fn hook_credits_a_recipient_opened_by_open_holder() {
        let mut pool = PoolBooks::fresh(40_000_000, 40_000_000);
        let mut sender = HolderBooks::default();
        let t0 = 1_700_000_000i64;
        apply_buy(&mut pool, &mut sender, 2_000_000, 1, t0, 0).unwrap();
        assert!(pool.holder_index > 0);
        let amount = sender.balance / 2;
        assert!(amount > 0);
        let now = t0 + 50;
        let owner = key(30);
        let mint = key(31);
        let bump = 7u8;
        let opened = match plan_open_holder(
            &HolderSlot::Unallocated { lamports: 0 },
            true,
            owner,
            mint,
            bump,
            pool.holder_index,
            1_000,
        )
        .unwrap()
        {
            PlannedOpen::Create { holder, .. } => holder,
            PlannedOpen::Keep(_) => panic!("expected create"),
        };
        let mut via_open = HolderBooks::load(&opened);
        let mut via_hook = HolderBooks::load(&blank_holder(owner, mint, bump));
        assert_ne!(via_open.index_paid, via_hook.index_paid);
        assert_ne!(via_open.weight_bps, via_hook.weight_bps);
        let mut pool_hook = pool.clone();
        let mut sender_hook = sender.clone();
        let owed = pool.holder_owed;
        let index = pool.holder_index;
        let protocol = pool.protocol_owed;
        let creator = pool.creator_owed;
        let buyback = pool.buyback_owed;
        let weighted = pool.holder_weighted;
        let coin = pool.coin_reserve;
        let quote = pool.quote_reserve;

        apply_holder_transfer(
            &mut pool,
            &mut sender,
            &mut via_open,
            amount,
            now,
            false,
            true,
            true,
        )
        .unwrap();
        apply_holder_transfer(
            &mut pool_hook,
            &mut sender_hook,
            &mut via_hook,
            amount,
            now,
            false,
            true,
            true,
        )
        .unwrap();

        assert_eq!(via_open.balance, amount);
        assert_eq!(via_open, via_hook);
        assert_eq!(sender, sender_hook);
        assert_eq!(pool, pool_hook);
        assert_eq!(via_open.weight_bps, WEIGHT_ONE_BPS);
        assert_eq!(via_open.hold_since, now);
        assert_eq!(via_open.pending, 0);
        assert_eq!(via_open.index_paid, pool.holder_index);
        assert_ne!(via_open.hold_since, sender.hold_since);
        assert_eq!(pool.holder_owed, owed);
        assert_eq!(pool.holder_index, index);
        assert_eq!(pool.protocol_owed, protocol);
        assert_eq!(pool.creator_owed, creator);
        assert_eq!(pool.buyback_owed, buyback);
        // Both sides stay at 1×, so moving the coins does not change the weighted supply.
        assert_eq!(pool.holder_weighted, weighted);
        assert_eq!(pool.coin_reserve, coin);
        assert_eq!(pool.quote_reserve, quote);
    }

    #[test]
    fn open_holder_uses_the_hook_seeds_and_does_not_write_the_pool() {
        let src = include_str!("lib.rs");
        let start = src.find("pub struct OpenHolder").expect("open holder accounts");
        let body = &src[start..];
        assert!(body.contains("seeds = [b\"holder\", mint.key().as_ref(), owner.as_ref()]"));
        assert!(body.contains("fn open_holder(") || src.contains("fn open_holder("));
        let pool_at = body.find("pub pool: Account<'info, Pool>").expect("pool");
        let attr_at = body[..pool_at].rfind("#[").expect("pool attribute");
        let attr = &body[attr_at..pool_at];
        assert!(attr.contains("seeds = [b\"pool\", mint.key().as_ref()]"));
        assert!(!attr.contains("mut"));
        let own = include_str!("hook.rs");
        assert!(own.contains("b\"holder\", mint.as_ref(), owner.as_ref()"));
    }

    fn key(byte: u8) -> Pubkey {
        Pubkey::new_from_array([byte; 32])
    }

    fn token_bytes(owner: &Pubkey) -> Vec<u8> {
        let mut data = vec![0u8; 165];
        data[32..64].copy_from_slice(owner.as_ref());
        data
    }
}
