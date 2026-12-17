#![allow(unexpected_cfgs)]
//! Token-2022 transfer hook for Tamtry coins.
//!
//! Every Tamtry mint names this program as its transfer hook. It keeps no
//! state of its own beyond each mint's extra-account-metas list. The holder
//! books live in the main Tamtry program, so on a plain transfer this program
//! forwards the transfer to `tamtry_solana::hook_transfer`, signed by its
//! `hook-authority` PDA:
//!
//! ```text
//! wallet -> Token-2022 -> tamtry-hook -> tamtry-solana::hook_transfer
//! ```
//!
//! When Tamtry itself moves coins (a `swap`), the pool is marked busy and the
//! swap has already written the books. This program then returns without a
//! CPI, so the call chain is `tamtry-solana -> Token-2022 -> tamtry-hook` and
//! nothing re-enters `tamtry-solana`.
//!
//! Trust boundary:
//! * `Execute` only proceeds when Token-2022 has set the `transferring` flag
//!   on both token accounts. Token-2022 sets it only while it runs this
//!   mint's hook, so a direct or spoofed call fails here.
//! * The mint must name this program as its hook, the validation account must
//!   be this program's PDA for the mint, and the pool must be the Tamtry PDA
//!   for the mint, owned by Tamtry.
//! * Only this program can sign for `hook-authority`, and it signs only after
//!   these checks. `hook_transfer` re-checks every account on its side.
//! * The extra-account-metas list is written once, from `create_coin`, which
//!   signs with the Tamtry config PDA. Nobody else can create it.
//!
//! Pause lives on the main program, not here. `create_coin` and `swap` read
//! the config `paused` flag and revert while it is set, and those two
//! instructions are the only launch and trade paths. This program never
//! moves quote tokens and never changes pool reserves. A wallet transfer
//! still runs through `Execute` while trading is paused, so holders are not
//! frozen. Gating that path would be a token freeze, which is a different
//! control.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::solana_program::program::invoke_signed;
use anchor_spl::token_2022::spl_token_2022::extension::transfer_hook::{
    TransferHook, TransferHookAccount,
};
use anchor_spl::token_2022::spl_token_2022::extension::{
    BaseStateWithExtensions, PodStateWithExtensions,
};
use anchor_spl::token_2022::spl_token_2022::pod::{PodAccount, PodMint};
use spl_tlv_account_resolution::account::ExtraAccountMeta;
use spl_tlv_account_resolution::seeds::Seed;
use spl_tlv_account_resolution::state::ExtraAccountMetaList;
use spl_transfer_hook_interface::get_extra_account_metas_address;
use spl_transfer_hook_interface::instruction::{ExecuteInstruction, TransferHookInstruction};
use tamtry_solana::state::Pool;

declare_id!("HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79");

/// The main Tamtry program. Holder and pool PDAs live under it.
pub const TAMTRY_PROGRAM_ID: Pubkey = tamtry_solana::ID;
pub use tamtry_solana::HOOK_AUTHORITY_SEED;

/// Same seed `spl-transfer-hook-interface` uses for the validation account.
pub const EXTRA_METAS_SEED: &[u8] = b"extra-account-metas";

/// Token program's 165-byte base account: the owner sits at bytes 32..64.
const TOKEN_OWNER_OFFSET: u8 = 32;
const TOKEN_OWNER_LEN: u8 = 32;

/// `Execute` accounts: source, mint, destination, authority, the validation
/// account, then the six extra accounts below.
pub const EXECUTE_ACCOUNTS: usize = 11;

const fn same_key(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut i = 0;
    while i < 32 {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

// The main program pins its hook to `HOOK_PROGRAM_ID`. A build where the two
// disagree would launch coins no transfer could move, so it does not compile.
const _: () = assert!(same_key(
    ID.as_array(),
    tamtry_solana::HOOK_PROGRAM_ID.as_array()
));

#[error_code]
pub enum HookError {
    #[msg("Transfer hook accounts do not match this mint")]
    BadAccounts,
    #[msg("Transfer hook was not called by the token program")]
    NotTransferring,
    #[msg("Only Tamtry's create_coin may write the extra account metas")]
    NotTamtry,
}

#[program]
pub mod tamtry_hook {
    use super::*;

    /// Writes the extra-account-metas list for a new Tamtry mint. Only
    /// `create_coin` can call it: the Tamtry config PDA must sign.
    pub fn initialize_extra_account_metas(ctx: Context<InitializeExtraAccountMetas>) -> Result<()> {
        let mint = ctx.accounts.mint.to_account_info();
        require!(
            *mint.owner == anchor_spl::token_2022::ID,
            HookError::BadAccounts
        );
        require!(read_hook_program(&mint)? == crate::ID, HookError::BadAccounts);
        let mut data = ctx.accounts.extra_metas.try_borrow_mut_data()?;
        ExtraAccountMetaList::init::<ExecuteInstruction>(&mut data, &extra_account_metas())
            .map_err(|_| error!(HookError::BadAccounts))
    }

    /// Token-2022's `Execute`. Not an Anchor instruction.
    pub fn execute<'info>(
        program_id: &Pubkey,
        accounts: &'info [AccountInfo<'info>],
        data: &[u8],
    ) -> Result<()> {
        process_execute(program_id, accounts, data)
    }
}

#[derive(Accounts)]
pub struct InitializeExtraAccountMetas<'info> {
    /// The Tamtry config PDA. Only Tamtry can sign for it.
    #[account(address = tamtry_config() @ HookError::NotTamtry)]
    pub config: Signer<'info>,
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: A Token-2022 mint whose transfer hook is this program. Checked in the instruction.
    pub mint: UncheckedAccount<'info>,
    /// CHECK: The validation account. No Anchor discriminator: it holds the TLV list.
    #[account(
        init,
        payer = payer,
        space = extra_metas_space(),
        seeds = [EXTRA_METAS_SEED, mint.key().as_ref()],
        bump
    )]
    pub extra_metas: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

/// The Tamtry config PDA.
pub fn tamtry_config() -> Pubkey {
    Pubkey::find_program_address(&[b"config"], &TAMTRY_PROGRAM_ID).0
}

/// This program's signer PDA, and its bump.
pub fn hook_authority() -> (Pubkey, u8) {
    Pubkey::find_program_address(&[HOOK_AUTHORITY_SEED], &crate::ID)
}

pub fn extra_metas_space() -> usize {
    ExtraAccountMetaList::size_of(extra_account_metas().len()).expect("extra metas fit")
}

/// Accounts 5..=10 of `Execute`, in order: the Tamtry program, the source
/// owner's holder record, the destination owner's holder record, the pool,
/// this program's signer PDA, and the system program.
pub fn extra_account_metas() -> Vec<ExtraAccountMeta> {
    vec![
        ExtraAccountMeta::new_with_pubkey(&TAMTRY_PROGRAM_ID, false, false)
            .expect("tamtry program meta"),
        holder_meta(0),
        holder_meta(2),
        ExtraAccountMeta::new_external_pda_with_seeds(
            5,
            &[
                Seed::Literal {
                    bytes: b"pool".to_vec(),
                },
                Seed::AccountKey { index: 1 },
            ],
            false,
            true,
        )
        .expect("pool seeds"),
        ExtraAccountMeta::new_with_seeds(
            &[Seed::Literal {
                bytes: HOOK_AUTHORITY_SEED.to_vec(),
            }],
            false,
            false,
        )
        .expect("hook authority seeds"),
        ExtraAccountMeta::new_with_pubkey(&anchor_lang::system_program::ID, false, false)
            .expect("system program meta"),
    ]
}

/// Holder PDA under Tamtry: `["holder", mint, owner of token account]`.
fn holder_meta(token_account_index: u8) -> ExtraAccountMeta {
    ExtraAccountMeta::new_external_pda_with_seeds(
        5,
        &[
            Seed::Literal {
                bytes: b"holder".to_vec(),
            },
            Seed::AccountKey { index: 1 },
            Seed::AccountData {
                account_index: token_account_index,
                data_index: TOKEN_OWNER_OFFSET,
                length: TOKEN_OWNER_LEN,
            },
        ],
        false,
        true,
    )
    .expect("holder seeds")
}

/// What `Execute` does once the accounts are checked.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// Tamtry is moving the coins itself and already wrote the books.
    Skip,
    /// A plain transfer: forward it to `hook_transfer`.
    Forward,
}

/// Both token accounts must be mid-transfer. A busy pool means Tamtry is on
/// the call stack, so calling it again would be a re-entrant CPI.
pub fn route(source_transferring: bool, dest_transferring: bool, pool_busy: u8) -> Result<Route> {
    if !source_transferring || !dest_transferring {
        return err!(HookError::NotTransferring);
    }
    Ok(if pool_busy != 0 { Route::Skip } else { Route::Forward })
}

fn process_execute<'info>(
    program_id: &Pubkey,
    accounts: &'info [AccountInfo<'info>],
    data: &[u8],
) -> Result<()> {
    require!(*program_id == crate::ID, HookError::BadAccounts);
    let amount = match TransferHookInstruction::unpack(data) {
        Ok(TransferHookInstruction::Execute { amount }) => amount,
        _ => return err!(HookError::BadAccounts),
    };
    if accounts.len() < EXECUTE_ACCOUNTS {
        return err!(HookError::BadAccounts);
    }
    let source = &accounts[0];
    let mint = &accounts[1];
    let destination = &accounts[2];
    let authority = &accounts[3];
    let extra_metas = &accounts[4];
    let tamtry = &accounts[5];
    let source_holder = &accounts[6];
    let dest_holder = &accounts[7];
    let pool = &accounts[8];
    let signer = &accounts[9];
    let system = &accounts[10];

    let token_program = anchor_spl::token_2022::ID;
    require!(
        *source.owner == token_program
            && *destination.owner == token_program
            && *mint.owner == token_program,
        HookError::BadAccounts
    );
    let (source_mint, source_flag) = read_token(source)?;
    let (dest_mint, dest_flag) = read_token(destination)?;
    require!(
        source_mint == mint.key() && dest_mint == mint.key(),
        HookError::BadAccounts
    );
    // Fails a direct call before anything else is read.
    route(source_flag, dest_flag, 0)?;

    require!(read_hook_program(mint)? == crate::ID, HookError::BadAccounts);
    require!(
        extra_metas.key() == get_extra_account_metas_address(&mint.key(), &crate::ID)
            && *extra_metas.owner == crate::ID,
        HookError::BadAccounts
    );
    require!(
        tamtry.key() == TAMTRY_PROGRAM_ID && tamtry.executable,
        HookError::BadAccounts
    );
    let (authority_key, authority_bump) = hook_authority();
    require!(signer.key() == authority_key, HookError::BadAccounts);
    require!(
        system.key() == anchor_lang::system_program::ID,
        HookError::BadAccounts
    );
    let (pool_key, _) =
        Pubkey::find_program_address(&[b"pool", mint.key().as_ref()], &TAMTRY_PROGRAM_ID);
    require!(
        pool.key() == pool_key && *pool.owner == TAMTRY_PROGRAM_ID,
        HookError::BadAccounts
    );
    let busy = {
        let raw = pool.try_borrow_data()?;
        let mut slice: &[u8] = &raw;
        let state = Pool::try_deserialize(&mut slice).map_err(|_| error!(HookError::BadAccounts))?;
        require!(state.mint == mint.key(), HookError::BadAccounts);
        state.busy
    };
    if route(source_flag, dest_flag, busy)? == Route::Skip {
        return Ok(());
    }

    let mut data = tamtry_discriminator("hook_transfer").to_vec();
    data.extend_from_slice(&amount.to_le_bytes());
    let ix = Instruction {
        program_id: TAMTRY_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new_readonly(authority_key, true),
            AccountMeta::new_readonly(source.key(), false),
            AccountMeta::new_readonly(mint.key(), false),
            AccountMeta::new_readonly(destination.key(), false),
            AccountMeta::new_readonly(authority.key(), false),
            AccountMeta::new(source_holder.key(), false),
            AccountMeta::new(dest_holder.key(), false),
            AccountMeta::new(pool.key(), false),
            AccountMeta::new_readonly(system.key(), false),
        ],
        data,
    };
    invoke_signed(
        &ix,
        &[
            signer.clone(),
            source.clone(),
            mint.clone(),
            destination.clone(),
            authority.clone(),
            source_holder.clone(),
            dest_holder.clone(),
            pool.clone(),
            system.clone(),
            tamtry.clone(),
        ],
        &[&[HOOK_AUTHORITY_SEED, &[authority_bump]]],
    )
    .map_err(Into::into)
}

/// Anchor discriminator of a Tamtry instruction.
pub fn tamtry_discriminator(name: &str) -> [u8; 8] {
    tamtry_solana::anchor_discriminator(name)
}

fn read_token(account: &AccountInfo) -> Result<(Pubkey, bool)> {
    let data = account.try_borrow_data()?;
    let state = PodStateWithExtensions::<PodAccount>::unpack(&data)
        .map_err(|_| error!(HookError::BadAccounts))?;
    let flag = state
        .get_extension::<TransferHookAccount>()
        .map(|ext| bool::from(ext.transferring))
        .unwrap_or(false);
    Ok((state.base.mint, flag))
}

fn read_hook_program(mint: &AccountInfo) -> Result<Pubkey> {
    let data = mint.try_borrow_data()?;
    let state = PodStateWithExtensions::<PodMint>::unpack(&data)
        .map_err(|_| error!(HookError::BadAccounts))?;
    let hook = state
        .get_extension::<TransferHook>()
        .map_err(|_| error!(HookError::BadAccounts))?;
    Option::<Pubkey>::from(hook.program_id).ok_or_else(|| error!(HookError::BadAccounts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> Pubkey {
        Pubkey::new_from_array([byte; 32])
    }

    fn token_bytes(owner: &Pubkey) -> Vec<u8> {
        let mut data = vec![0u8; 165];
        data[32..64].copy_from_slice(owner.as_ref());
        data
    }

    #[test]
    fn ids_agree_with_the_main_program() {
        assert_eq!(crate::ID, tamtry_solana::HOOK_PROGRAM_ID);
        assert_eq!(TAMTRY_PROGRAM_ID, tamtry_solana::ID);
        assert_ne!(crate::ID, TAMTRY_PROGRAM_ID);
        assert_eq!(hook_authority().0, tamtry_solana::hook_authority_address());
    }

    #[test]
    fn direct_calls_are_refused_and_swaps_are_skipped() {
        assert!(route(false, true, 0).is_err());
        assert!(route(true, false, 0).is_err());
        assert!(route(false, false, 1).is_err());
        assert_eq!(route(true, true, 0).unwrap(), Route::Forward);
        assert_eq!(route(true, true, 1).unwrap(), Route::Skip);
    }

    #[test]
    fn forwards_to_the_named_tamtry_instruction() {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(b"global:hook_transfer");
        assert_eq!(tamtry_discriminator("hook_transfer"), hash[..8]);
    }

    #[test]
    fn extra_metas_resolve_tamtry_holders_pool_and_signer() {
        let mint = key(11);
        let source_owner = key(12);
        let dest_owner = key(13);
        let source = key(14);
        let dest = key(15);
        let authority = key(16);
        let list = get_extra_account_metas_address(&mint, &crate::ID);
        assert_eq!(
            list,
            Pubkey::find_program_address(&[EXTRA_METAS_SEED, mint.as_ref()], &crate::ID).0
        );

        let metas = extra_account_metas();
        assert_eq!(metas.len(), EXECUTE_ACCOUNTS - 5);
        let mut data = vec![0u8; extra_metas_space()];
        ExtraAccountMetaList::init::<ExecuteInstruction>(&mut data, &metas).unwrap();

        let source_data = token_bytes(&source_owner);
        let dest_data = token_bytes(&dest_owner);
        let empty: Vec<u8> = Vec::new();
        let accounts: Vec<(Pubkey, Vec<u8>)> = vec![
            (source, source_data),
            (mint, empty.clone()),
            (dest, dest_data),
            (authority, empty.clone()),
            (list, data.clone()),
            (TAMTRY_PROGRAM_ID, empty.clone()),
        ];
        let lookup = |index: usize| {
            accounts
                .get(index)
                .map(|(key, bytes)| (key, Some(bytes.as_slice())))
        };

        let tamtry = metas[0].resolve(&[], &crate::ID, lookup).unwrap();
        assert_eq!(tamtry, AccountMeta::new_readonly(TAMTRY_PROGRAM_ID, false));

        let pda = |seeds: &[&[u8]]| Pubkey::find_program_address(seeds, &TAMTRY_PROGRAM_ID).0;
        let source_holder = metas[1].resolve(&[], &crate::ID, lookup).unwrap();
        assert_eq!(
            source_holder,
            AccountMeta::new(pda(&[b"holder", mint.as_ref(), source_owner.as_ref()]), false)
        );
        let dest_holder = metas[2].resolve(&[], &crate::ID, lookup).unwrap();
        assert_eq!(
            dest_holder,
            AccountMeta::new(pda(&[b"holder", mint.as_ref(), dest_owner.as_ref()]), false)
        );
        let pool = metas[3].resolve(&[], &crate::ID, lookup).unwrap();
        assert_eq!(pool, AccountMeta::new(pda(&[b"pool", mint.as_ref()]), false));
        let signer = metas[4].resolve(&[], &crate::ID, lookup).unwrap();
        assert_eq!(signer, AccountMeta::new_readonly(hook_authority().0, false));
        let system = metas[5].resolve(&[], &crate::ID, lookup).unwrap();
        assert_eq!(
            system,
            AccountMeta::new_readonly(anchor_lang::system_program::ID, false)
        );
    }

    #[test]
    fn only_create_coin_can_write_the_list_and_the_hook_moves_no_coins() {
        let src = include_str!("lib.rs");
        assert!(src.contains("#[account(address = tamtry_config() @ HookError::NotTamtry)]"));
        for name in [
            format!("transfer_{}", "checked"),
            format!("mint_{}", "to"),
            format!("burn_{}", "checked"),
            format!("set_{}", "authority"),
        ] {
            assert!(!src.contains(&name), "{name}");
        }
    }
}
