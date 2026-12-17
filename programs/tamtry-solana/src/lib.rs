#![allow(unexpected_cfgs)]

use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::solana_program::program::invoke_signed;
use anchor_spl::associated_token::AssociatedToken;
use anchor_spl::token_2022::Token2022;
use anchor_spl::token_2022::spl_token_2022::extension::{
    BaseStateWithExtensions, PodStateWithExtensions,
};
use anchor_spl::token_2022::spl_token_2022::pod::PodMint;
use anchor_spl::token_interface::spl_pod::optional_keys::OptionalNonZeroPubkey;
use anchor_spl::token_interface::{
    burn_checked, mint_to, set_authority, token_metadata_initialize, token_metadata_update_authority,
    transfer_checked, BurnChecked, Mint, MintTo, SetAuthority, TokenAccount, TokenInterface,
    TokenMetadataInitialize, TokenMetadataUpdateAuthority, TransferChecked,
};

mod books;
mod error;
mod hook;
mod rules;
pub mod state;

use books::{
    apply_buy, apply_claim_creator, apply_claim_holder, apply_crank, apply_sell,
    apply_sync_holder, apply_withdraw_protocol, BookError, HolderBooks, PoolBooks,
};
use error::LaunchError;
use rules::{
    authorization_fresh, cooldown_allows, count_instruction, crank_allowed,
    prior_ed25519_authorization, single_direct_create, valid_uri, IxHead, COIN_DECIMALS,
    OPERATOR_CHANGE_DELAY_SECS,
};
use state::{Config, Cooldown, Holder, Pool, QuoteEntry, UsedNonce};

pub use rules::{
    anchor_discriminator, base_supply, canonical_message, canonical_name, canonical_ticker, coin_identity,
    ed25519_authorizes, identity_is_stored_form, CHAIN_ID, COOLDOWN_SECS, DOMAIN,
    MAX_WHOLE_SUPPLY, MESSAGE_VERSION, MIN_WHOLE_SUPPLY,
};
pub use tamtry_message::authorization_hash;

declare_id!("CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq");

/// The separate Token-2022 transfer-hook program (`programs/tamtry-hook`).
/// Every Tamtry mint names it as its hook. It must equal the id declared in
/// that crate, which checks this at compile time. Replace both together when
/// you deploy under your own program keypairs.
pub const HOOK_PROGRAM_ID: Pubkey = pubkey!("HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79");

/// Seed of the hook program's signer PDA. Only the hook program can sign for
/// it, and `hook_transfer` accepts nothing else.
pub const HOOK_AUTHORITY_SEED: &[u8] = b"hook-authority";

/// The hook program's signer PDA.
pub fn hook_authority_address() -> Pubkey {
    Pubkey::find_program_address(&[HOOK_AUTHORITY_SEED], &HOOK_PROGRAM_ID).0
}

const ED25519_ID: Pubkey = pubkey!("Ed25519SigVerify111111111111111111111111111");

#[program]
pub mod tamtry_solana {
    use super::*;

    pub fn init(ctx: Context<Init>, operator: Pubkey) -> Result<()> {
        require!(operator != ctx.accounts.multisig.key(), LaunchError::OperatorIsMultisig);
        require!(operator != Pubkey::default(), LaunchError::OperatorIsMultisig);
        let config = &mut ctx.accounts.config;
        config.multisig = ctx.accounts.multisig.key();
        config.operator = operator;
        config.bump = ctx.bumps.config;
        config.pending_operator = Pubkey::default();
        config.pending_operator_at = 0;
        config.paused = false;
        config.pause_renounced = false;
        Ok(())
    }

    /// Emergency stop. Clears the operator and any pending proposal at once,
    /// so a leaked operator key can no longer authorize launches.
    pub fn revoke_operator(ctx: Context<OperatorAdmin>) -> Result<()> {
        let config = &mut ctx.accounts.config;
        require!(config.operator != Pubkey::default(), LaunchError::NoOperator);
        config.operator = Pubkey::default();
        config.pending_operator = Pubkey::default();
        config.pending_operator_at = 0;
        Ok(())
    }

    /// Routine rotation. Revokes the current operator in this instruction,
    /// then proposes `new_operator` on a fresh 48-hour clock. Launches pause
    /// until `apply_operator`. A previous pending proposal is replaced.
    pub fn rotate_operator(ctx: Context<OperatorAdmin>, new_operator: Pubkey) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let config = &mut ctx.accounts.config;
        require!(
            new_operator != Pubkey::default()
                && new_operator != config.multisig
                && new_operator != config.operator,
            LaunchError::BadOperator
        );
        config.operator = Pubkey::default();
        config.pending_operator = new_operator;
        config.pending_operator_at = now
            .checked_add(OPERATOR_CHANGE_DELAY_SECS)
            .ok_or(LaunchError::Overflow)?;
        Ok(())
    }

    /// Full emergency stop for the beta. Blocks `create_coin` and both sides
    /// of `swap` on every pool. Claims, Token-2022 peer transfers (the hook),
    /// the buyback crank, and fee withdrawals stay available: a pause freezes
    /// trading, it does not freeze the coin or trap accrued fees.
    /// Only the fee multisig may call this. A second call reverts.
    pub fn pause(ctx: Context<OperatorAdmin>) -> Result<()> {
        let config = &mut ctx.accounts.config;
        require!(!config.pause_renounced, LaunchError::PauseRenounced);
        require!(!config.paused, LaunchError::AlreadyPaused);
        config.paused = true;
        Ok(())
    }

    /// Restores launches, buys, and sells. Only the fee multisig may call this.
    pub fn unpause(ctx: Context<OperatorAdmin>) -> Result<()> {
        let config = &mut ctx.accounts.config;
        require!(!config.pause_renounced, LaunchError::PauseRenounced);
        require!(config.paused, LaunchError::NotPaused);
        config.paused = false;
        Ok(())
    }

    /// Permanently disables `pause` and `unpause`. Reverts while the protocol
    /// is paused, so trading cannot be frozen with nobody left who can resume
    /// it. Irreversible, including for the multisig. Intended for after an
    /// audit, when the beta kill-switch should no longer exist.
    pub fn renounce_pause(ctx: Context<OperatorAdmin>) -> Result<()> {
        let config = &mut ctx.accounts.config;
        require!(!config.pause_renounced, LaunchError::PauseRenounced);
        require!(!config.paused, LaunchError::Paused);
        config.pause_renounced = true;
        Ok(())
    }

    /// Anyone may install the pending operator once its delay has passed.
    pub fn apply_operator(ctx: Context<ApplyOperator>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let config = &mut ctx.accounts.config;
        require!(
            config.pending_operator != Pubkey::default(),
            LaunchError::NoOperatorProposal
        );
        require!(
            now >= config.pending_operator_at,
            LaunchError::OperatorTimelock
        );
        config.operator = config.pending_operator;
        config.pending_operator = Pubkey::default();
        config.pending_operator_at = 0;
        Ok(())
    }

    pub fn set_quote(ctx: Context<SetQuote>, min_deposit: u64, enabled: bool) -> Result<()> {
        if enabled {
            require!(min_deposit > 0, LaunchError::DepositTooSmall);
            require!(
                quote_mint_is_plain(&ctx.accounts.quote_mint.to_account_info())?,
                LaunchError::QuoteNotAllowed
            );
        }
        let entry = &mut ctx.accounts.quote_entry;
        entry.mint = ctx.accounts.quote_mint.key();
        entry.min_deposit = min_deposit;
        entry.enabled = enabled;
        entry.bump = ctx.bumps.quote_entry;
        Ok(())
    }

    pub fn create_coin(ctx: Context<CreateCoin>, args: CreateArgs) -> Result<()> {
        require!(!ctx.accounts.config.paused, LaunchError::Paused);
        let heads = load_heads(&ctx.accounts.instructions.to_account_info())?;
        let discriminator = anchor_discriminator("create_coin");
        let views: Vec<IxHead<'_>> = heads
            .iter()
            .map(|(program_id, data)| IxHead {
                program_id: *program_id,
                data,
            })
            .collect();
        let create_count = count_instruction(&views, &crate::ID.to_bytes(), &discriminator);
        let stack_height = anchor_lang::solana_program::instruction::get_stack_height();
        require!(
            single_direct_create(stack_height, create_count),
            LaunchError::TwoCoins
        );
        require!(
            ctx.accounts.mint.to_account_info().is_signer,
            LaunchError::MintMustSign
        );

        require!(
            identity_is_stored_form(&args.name, &args.ticker),
            LaunchError::BadIdentity
        );
        let name = args.name.clone();
        let ticker = args.ticker.clone();
        require!(valid_uri(&args.uri), LaunchError::BadUri);
        let base_units = base_supply(args.supply_whole).ok_or(LaunchError::BadSupply)?;
        require!(
            ctx.accounts.quote_entry.enabled && ctx.accounts.quote_entry.min_deposit > 0,
            LaunchError::QuoteNotAllowed
        );
        require!(
            args.quote_deposit >= ctx.accounts.quote_entry.min_deposit,
            LaunchError::DepositTooSmall
        );

        let now = Clock::get()?.unix_timestamp;
        require!(
            authorization_fresh(now, args.expiry),
            LaunchError::AuthorizationExpired
        );
        let last = if ctx.accounts.cooldown.launched {
            Some(ctx.accounts.cooldown.last_launch)
        } else {
            None
        };
        require!(cooldown_allows(last, now), LaunchError::Cooldown);

        // A revoked operator is the all-zero key. Refuse before the ed25519
        // check so no signature can ever be matched against it.
        require!(
            ctx.accounts.config.operator != Pubkey::default(),
            LaunchError::NoOperator
        );
        let message = canonical_message(
            &crate::ID.to_bytes(),
            &ctx.accounts.creator.key().to_bytes(),
            &ctx.accounts.mint.key().to_bytes(),
            &ctx.accounts.quote_mint.key().to_bytes(),
            &name,
            &ticker,
            &args.uri,
            args.supply_whole,
            args.quote_deposit,
            args.expiry,
            &args.nonce,
        );
        // Recomputed here. The instruction arguments do not carry the hash.
        let hash = authorization_hash(&message);
        let current = solana_instructions_sysvar::load_current_index_checked(
            &ctx.accounts.instructions.to_account_info(),
        )
        .map_err(|_| error!(LaunchError::BadAuthorization))? as usize;
        require!(
            prior_ed25519_authorization(
                &views,
                current,
                &ED25519_ID.to_bytes(),
                &crate::ID.to_bytes(),
                &discriminator,
                &ctx.accounts.config.operator.to_bytes(),
                &hash,
            )
            .is_ok(),
            LaunchError::BadAuthorization
        );

        init_hook_metas(&ctx)?;
        lock_mint_metadata(&ctx, &name, &ticker, &args.uri)?;

        let bump = ctx.accounts.config.bump;
        let signer: &[&[u8]] = &[b"config", &[bump]];
        transfer_checked(
            CpiContext::new(
                ctx.accounts.quote_token_program.key(),
                TransferChecked {
                    from: ctx.accounts.creator_quote.to_account_info(),
                    mint: ctx.accounts.quote_mint.to_account_info(),
                    to: ctx.accounts.quote_vault.to_account_info(),
                    authority: ctx.accounts.creator.to_account_info(),
                },
            ),
            args.quote_deposit,
            ctx.accounts.quote_mint.decimals,
        )?;
        // The fresh vault must hold exactly the deposit. A quote mint that
        // takes a transfer fee would leave the pool short and every later
        // instruction would fail `require_backed`, locking the deposit.
        ctx.accounts.quote_vault.reload()?;
        require!(
            ctx.accounts.quote_vault.amount == args.quote_deposit,
            LaunchError::Insolvent
        );
        mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_2022_program.key(),
                MintTo {
                    mint: ctx.accounts.mint.to_account_info(),
                    to: ctx.accounts.coin_vault.to_account_info(),
                    authority: ctx.accounts.config.to_account_info(),
                },
                &[signer],
            ),
            base_units,
        )?;
        set_authority(
            CpiContext::new_with_signer(
                ctx.accounts.token_2022_program.key(),
                SetAuthority {
                    current_authority: ctx.accounts.config.to_account_info(),
                    account_or_mint: ctx.accounts.mint.to_account_info(),
                },
                &[signer],
            ),
            anchor_spl::token_2022::spl_token_2022::instruction::AuthorityType::MintTokens,
            None,
        )?;
        set_authority(
            CpiContext::new_with_signer(
                ctx.accounts.token_2022_program.key(),
                SetAuthority {
                    current_authority: ctx.accounts.config.to_account_info(),
                    account_or_mint: ctx.accounts.mint.to_account_info(),
                },
                &[signer],
            ),
            anchor_spl::token_2022::spl_token_2022::instruction::AuthorityType::FreezeAccount,
            None,
        )?;

        let pool = &mut ctx.accounts.pool;
        pool.creator = ctx.accounts.creator.key();
        pool.mint = ctx.accounts.mint.key();
        pool.quote_mint = ctx.accounts.quote_mint.key();
        pool.coin_vault = ctx.accounts.coin_vault.key();
        pool.quote_vault = ctx.accounts.quote_vault.key();
        pool.name = name;
        pool.ticker = ticker;
        pool.uri = args.uri;
        pool.supply_whole = args.supply_whole;
        pool.coin_reserve = base_units;
        pool.quote_reserve = args.quote_deposit;
        pool.protocol_owed = 0;
        pool.creator_owed = 0;
        pool.holder_owed = 0;
        pool.buyback_owed = 0;
        pool.holder_index = 0;
        pool.holder_weighted = 0;
        pool.holder_unallocated = 0;
        pool.created_at = now;
        pool.busy = 0;
        pool.bump = ctx.bumps.pool;
        pool.last_crank_at = 0;

        let cooldown = &mut ctx.accounts.cooldown;
        cooldown.last_launch = now;
        cooldown.launched = true;
        cooldown.bump = ctx.bumps.cooldown;
        ctx.accounts.nonce.bump = ctx.bumps.nonce;
        Ok(())
    }

    /// `min_out` is the coins the buyer must receive, or the quote the seller must receive after the fee.
    pub fn swap(ctx: Context<Swap>, side: Side, amount_in: u64, min_out: u64) -> Result<()> {
        require!(!ctx.accounts.config.paused, LaunchError::Paused);
        require!(ctx.accounts.pool.busy == 0, LaunchError::Reentered);
        require!(
            ctx.accounts.mint.decimals == COIN_DECIMALS,
            LaunchError::Overflow
        );
        prepare_holder(
            &mut ctx.accounts.holder,
            ctx.accounts.user.key(),
            ctx.accounts.mint.key(),
            ctx.bumps.holder,
        )?;
        let now = Clock::get()?.unix_timestamp;
        let coin_before = ctx.accounts.user_coin.amount;
        // Reconcile against the associated account first, so coins burned
        // outside the hook stop carrying weight before this trade.
        let recorded = coin_before;
        let mut books = PoolBooks::load(&ctx.accounts.pool);
        let mut position = HolderBooks::load(&ctx.accounts.holder);
        let moved = match side {
            Side::Buy => {
                let quote = apply_buy(&mut books, &mut position, amount_in, min_out, now, recorded)
                    .map_err(map_book)?;
                Moved::Buy {
                    coin_out: quote.coin_out,
                }
            }
            Side::Sell => {
                let quote = apply_sell(&mut books, &mut position, amount_in, min_out, now, recorded)
                    .map_err(map_book)?;
                Moved::Sell {
                    quote_to_user: quote.quote_to_user,
                }
            }
        };
        books.store(&mut ctx.accounts.pool);
        position.store(&mut ctx.accounts.holder);
        lock_pool_and_holder(&mut ctx.accounts.pool, &ctx.accounts.holder)?;
        let bump = ctx.accounts.pool.bump;
        let mint_key = ctx.accounts.mint.key();
        let signer: &[&[u8]] = &[b"pool", mint_key.as_ref(), &[bump]];
        let quote_decimals = ctx.accounts.quote_mint.decimals;
        let expected_coin = match &moved {
            Moved::Buy { coin_out } => coin_before.checked_add(*coin_out),
            Moved::Sell { .. } => coin_before.checked_sub(amount_in),
        };
        match moved {
            Moved::Buy { coin_out } => {
                transfer_checked(
                    CpiContext::new(
                        ctx.accounts.quote_token_program.key(),
                        TransferChecked {
                            from: ctx.accounts.user_quote.to_account_info(),
                            mint: ctx.accounts.quote_mint.to_account_info(),
                            to: ctx.accounts.quote_vault.to_account_info(),
                            authority: ctx.accounts.user.to_account_info(),
                        },
                    ),
                    amount_in,
                    quote_decimals,
                )?;
                transfer_coin(
                    &ctx.accounts.token_2022_program.to_account_info(),
                    &ctx.accounts.coin_vault.to_account_info(),
                    &ctx.accounts.mint.to_account_info(),
                    &ctx.accounts.user_coin.to_account_info(),
                    &ctx.accounts.pool.to_account_info(),
                    coin_out,
                    &[signer],
                    &coin_hook_accounts(&ctx),
                )?;
            }
            Moved::Sell { quote_to_user } => {
                transfer_coin(
                    &ctx.accounts.token_2022_program.to_account_info(),
                    &ctx.accounts.user_coin.to_account_info(),
                    &ctx.accounts.mint.to_account_info(),
                    &ctx.accounts.coin_vault.to_account_info(),
                    &ctx.accounts.user.to_account_info(),
                    amount_in,
                    &[],
                    &coin_hook_accounts(&ctx),
                )?;
                transfer_checked(
                    CpiContext::new_with_signer(
                        ctx.accounts.quote_token_program.key(),
                        TransferChecked {
                            from: ctx.accounts.quote_vault.to_account_info(),
                            mint: ctx.accounts.quote_mint.to_account_info(),
                            to: ctx.accounts.user_quote.to_account_info(),
                            authority: ctx.accounts.pool.to_account_info(),
                        },
                        &[signer],
                    ),
                    quote_to_user,
                    quote_decimals,
                )?;
            }
        }
        ctx.accounts.user_coin.reload()?;
        ctx.accounts.coin_vault.reload()?;
        ctx.accounts.quote_vault.reload()?;
        let coin_after = ctx.accounts.user_coin.amount;
        require!(Some(coin_after) == expected_coin, LaunchError::Insolvent);
        require_backed(
            &ctx.accounts.pool,
            ctx.accounts.coin_vault.amount,
            ctx.accounts.quote_vault.amount,
        )?;
        ctx.accounts.pool.busy = 0;
        Ok(())
    }

    pub fn claim_holder(ctx: Context<ClaimHolder>) -> Result<()> {
        require!(ctx.accounts.pool.busy == 0, LaunchError::Reentered);
        require!(
            ctx.accounts.mint.decimals == COIN_DECIMALS,
            LaunchError::Overflow
        );
        let holder_bump = ctx.accounts.holder.bump;
        prepare_holder(
            &mut ctx.accounts.holder,
            ctx.accounts.user.key(),
            ctx.accounts.mint.key(),
            holder_bump,
        )?;
        let now = Clock::get()?.unix_timestamp;
        let recorded = ctx.accounts.user_coin.amount;
        let mut books = PoolBooks::load(&ctx.accounts.pool);
        let mut position = HolderBooks::load(&ctx.accounts.holder);
        let pay = apply_claim_holder(&mut books, &mut position, now, recorded).map_err(map_book)?;
        books.store(&mut ctx.accounts.pool);
        position.store(&mut ctx.accounts.holder);
        lock_pool_and_holder(&mut ctx.accounts.pool, &ctx.accounts.holder)?;
        let bump = ctx.accounts.pool.bump;
        let mint_key = ctx.accounts.mint.key();
        let signer: &[&[u8]] = &[b"pool", mint_key.as_ref(), &[bump]];
        transfer_checked(
            CpiContext::new_with_signer(
                ctx.accounts.quote_token_program.key(),
                TransferChecked {
                    from: ctx.accounts.quote_vault.to_account_info(),
                    mint: ctx.accounts.quote_mint.to_account_info(),
                    to: ctx.accounts.user_quote.to_account_info(),
                    authority: ctx.accounts.pool.to_account_info(),
                },
                &[signer],
            ),
            pay,
            ctx.accounts.quote_mint.decimals,
        )?;
        ctx.accounts.quote_vault.reload()?;
        require_backed(
            &ctx.accounts.pool,
            ctx.accounts.coin_vault.amount,
            ctx.accounts.quote_vault.amount,
        )?;
        ctx.accounts.pool.busy = 0;
        Ok(())
    }

    pub fn claim_creator(ctx: Context<ClaimCreator>) -> Result<()> {
        require!(ctx.accounts.pool.busy == 0, LaunchError::Reentered);
        require!(
            ctx.accounts.creator.key() == ctx.accounts.pool.creator,
            LaunchError::Unauthorized
        );
        let mut books = PoolBooks::load(&ctx.accounts.pool);
        let pay = apply_claim_creator(&mut books, true).map_err(map_book)?;
        books.store(&mut ctx.accounts.pool);
        ctx.accounts.pool.busy = 1;
        ctx.accounts.pool.exit(&crate::ID)?;
        let bump = ctx.accounts.pool.bump;
        let mint_key = ctx.accounts.mint.key();
        let signer: &[&[u8]] = &[b"pool", mint_key.as_ref(), &[bump]];
        transfer_checked(
            CpiContext::new_with_signer(
                ctx.accounts.quote_token_program.key(),
                TransferChecked {
                    from: ctx.accounts.quote_vault.to_account_info(),
                    mint: ctx.accounts.quote_mint.to_account_info(),
                    to: ctx.accounts.creator_quote.to_account_info(),
                    authority: ctx.accounts.pool.to_account_info(),
                },
                &[signer],
            ),
            pay,
            ctx.accounts.quote_mint.decimals,
        )?;
        ctx.accounts.quote_vault.reload()?;
        require_backed(
            &ctx.accounts.pool,
            ctx.accounts.coin_vault.amount,
            ctx.accounts.quote_vault.amount,
        )?;
        ctx.accounts.pool.busy = 0;
        Ok(())
    }

    /// Buys with the buyback chest only, then burns the coins. No 3% fee.
    pub fn crank_buyback(ctx: Context<CrankBuyback>, max_in: u64, min_out: u64) -> Result<()> {
        require!(ctx.accounts.pool.busy == 0, LaunchError::Reentered);
        require!(
            ctx.accounts.mint.decimals == COIN_DECIMALS,
            LaunchError::Overflow
        );
        let now = Clock::get()?.unix_timestamp;
        require!(
            crank_allowed(ctx.accounts.pool.last_crank_at, now),
            LaunchError::CrankTooSoon
        );
        let mut books = PoolBooks::load(&ctx.accounts.pool);
        let done = apply_crank(&mut books, max_in, min_out).map_err(map_book)?;
        books.store(&mut ctx.accounts.pool);
        ctx.accounts.pool.last_crank_at = now;
        ctx.accounts.pool.busy = 1;
        ctx.accounts.pool.exit(&crate::ID)?;
        let bump = ctx.accounts.pool.bump;
        let mint_key = ctx.accounts.mint.key();
        let signer: &[&[u8]] = &[b"pool", mint_key.as_ref(), &[bump]];
        burn_checked(
            CpiContext::new_with_signer(
                ctx.accounts.token_2022_program.key(),
                BurnChecked {
                    mint: ctx.accounts.mint.to_account_info(),
                    from: ctx.accounts.coin_vault.to_account_info(),
                    authority: ctx.accounts.pool.to_account_info(),
                },
                &[signer],
            ),
            done.coin_burned,
            COIN_DECIMALS,
        )?;
        ctx.accounts.coin_vault.reload()?;
        ctx.accounts.quote_vault.reload()?;
        require_backed(
            &ctx.accounts.pool,
            ctx.accounts.coin_vault.amount,
            ctx.accounts.quote_vault.amount,
        )?;
        ctx.accounts.pool.busy = 0;
        Ok(())
    }

    /// Moves only `protocol_owed`. Dev, holder, and buyback balances stay on the pool.
    pub fn withdraw_protocol(ctx: Context<WithdrawProtocol>) -> Result<()> {
        require!(ctx.accounts.pool.busy == 0, LaunchError::Reentered);
        require!(
            ctx.accounts.multisig.key() == ctx.accounts.config.multisig,
            LaunchError::Unauthorized
        );
        let mut books = PoolBooks::load(&ctx.accounts.pool);
        let creator_owed = books.creator_owed;
        let holder_owed = books.holder_owed;
        let buyback_owed = books.buyback_owed;
        let pay = apply_withdraw_protocol(&mut books, true).map_err(map_book)?;
        require!(books.creator_owed == creator_owed, LaunchError::Insolvent);
        require!(books.holder_owed == holder_owed, LaunchError::Insolvent);
        require!(books.buyback_owed == buyback_owed, LaunchError::Insolvent);
        books.store(&mut ctx.accounts.pool);
        ctx.accounts.pool.busy = 1;
        ctx.accounts.pool.exit(&crate::ID)?;
        let bump = ctx.accounts.pool.bump;
        let mint_key = ctx.accounts.mint.key();
        let signer: &[&[u8]] = &[b"pool", mint_key.as_ref(), &[bump]];
        transfer_checked(
            CpiContext::new_with_signer(
                ctx.accounts.quote_token_program.key(),
                TransferChecked {
                    from: ctx.accounts.quote_vault.to_account_info(),
                    mint: ctx.accounts.quote_mint.to_account_info(),
                    to: ctx.accounts.destination.to_account_info(),
                    authority: ctx.accounts.pool.to_account_info(),
                },
                &[signer],
            ),
            pay,
            ctx.accounts.quote_mint.decimals,
        )?;
        ctx.accounts.quote_vault.reload()?;
        require_backed(
            &ctx.accounts.pool,
            ctx.accounts.coin_vault.amount,
            ctx.accounts.quote_vault.amount,
        )?;
        ctx.accounts.pool.busy = 0;
        Ok(())
    }

    /// Anyone may reconcile `owner`'s holder record with the balance of the
    /// owner's associated coin account. A direct Token-2022 burn skips the
    /// transfer hook; this removes the weight the burned coins still carried
    /// (see `books::sync`). A closed account counts as zero. No-op when the
    /// record already matches.
    pub fn sync_holder(ctx: Context<SyncHolder>, owner: Pubkey) -> Result<()> {
        require!(ctx.accounts.pool.busy == 0, LaunchError::Reentered);
        let mint = ctx.accounts.mint.key();
        require!(
            ctx.accounts.holder.owner == owner && ctx.accounts.holder.mint == mint,
            LaunchError::BadHookAccounts
        );
        let coin_ai = ctx.accounts.owner_coin.to_account_info();
        require!(
            hook::is_owner_ata(&coin_ai.key(), &owner, &mint),
            LaunchError::BadHookAccounts
        );
        let balance = hook::coin_account_balance(&coin_ai, &owner, &mint)?;
        let now = Clock::get()?.unix_timestamp;
        let mut books = PoolBooks::load(&ctx.accounts.pool);
        let mut position = HolderBooks::load(&ctx.accounts.holder);
        if apply_sync_holder(&mut books, &mut position, balance, now).map_err(map_book)? {
            books.store(&mut ctx.accounts.pool);
            position.store(&mut ctx.accounts.holder);
        }
        Ok(())
    }

    /// Anyone may pay rent for `owner`'s holder account. A valid record is left as it is.
    pub fn open_holder(ctx: Context<OpenHolder>, owner: Pubkey) -> Result<()> {
        let mint = ctx.accounts.mint.key();
        let pool_key = ctx.accounts.pool.key();
        let coin_vault = ctx.accounts.pool.coin_vault;
        let holder_index = ctx.accounts.pool.holder_index;
        let bump = ctx.bumps.holder;
        let (config, _) = Pubkey::find_program_address(&[b"config"], ctx.program_id);
        let owner_is_holder = hook::owner_can_hold(
            &owner,
            &coin_vault,
            &pool_key,
            ctx.program_id,
            &config,
        );
        let holder_ai = ctx.accounts.holder.to_account_info();
        let slot = {
            let data = holder_ai.try_borrow_data()?;
            hook::holder_slot(holder_ai.owner, holder_ai.lamports(), &data, ctx.program_id)
        };
        let rent = Rent::get()?.minimum_balance(hook::holder_space());
        match hook::plan_open_holder(
            &slot,
            owner_is_holder,
            owner,
            mint,
            bump,
            holder_index,
            rent,
        )? {
            hook::PlannedOpen::Keep(_) => Ok(()),
            hook::PlannedOpen::Create { holder, top_up } => {
                hook::allocate_holder_pda(
                    &holder_ai,
                    &ctx.accounts.payer.to_account_info(),
                    &ctx.accounts.system_program.to_account_info(),
                    owner,
                    mint,
                    bump,
                    ctx.program_id,
                    top_up,
                )?;
                hook::write_account(&holder_ai, &holder)?;
                Ok(())
            }
        }
    }

    /// Holder bookkeeping for a coin transfer. Only the separate hook
    /// program calls this, from inside Token-2022's transfer, and it signs
    /// with its `hook-authority` PDA. `hook::process` re-checks every account
    /// itself, including that Token-2022 is mid-transfer on both sides.
    pub fn hook_transfer(ctx: Context<HookTransfer>, amount: u64) -> Result<()> {
        let accounts = &ctx.accounts;
        hook::process(
            &accounts.source.to_account_info(),
            &accounts.mint.to_account_info(),
            &accounts.destination.to_account_info(),
            &accounts.owner.to_account_info(),
            &accounts.source_holder.to_account_info(),
            &accounts.dest_holder.to_account_info(),
            &accounts.pool.to_account_info(),
            &accounts.system_program.to_account_info(),
            amount,
        )
    }
}

/// A quote mint may be a classic SPL Token mint, or a Token-2022 mint whose
/// only extensions are metadata. Transfer fees, transfer hooks, permanent
/// delegates, default-frozen accounts, confidential transfers,
/// non-transferable mints, pausing, and any extension added later are refused,
/// because each one can short the vault, move vault funds, or freeze trading.
fn quote_mint_is_plain(mint_ai: &AccountInfo) -> Result<bool> {
    if *mint_ai.owner != anchor_spl::token_2022::ID {
        return Ok(true);
    }
    let data = mint_ai.try_borrow_data()?;
    let state = PodStateWithExtensions::<PodMint>::unpack(&data)
        .map_err(|_| error!(LaunchError::QuoteNotAllowed))?;
    let types = state
        .get_extension_types()
        .map_err(|_| error!(LaunchError::QuoteNotAllowed))?;
    Ok(rules::quote_extensions_allowed(&types))
}

fn load_heads(sysvar: &AccountInfo) -> Result<Vec<([u8; 32], Vec<u8>)>> {
    let mut heads = Vec::new();
    let mut index = 0usize;
    while let Ok(ix) = solana_instructions_sysvar::load_instruction_at_checked(index, sysvar) {
        heads.push((ix.program_id.to_bytes(), ix.data));
        index += 1;
    }
    Ok(heads)
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct CreateArgs {
    pub name: String,
    pub ticker: String,
    pub uri: String,
    pub supply_whole: u64,
    pub quote_deposit: u64,
    pub expiry: i64,
    pub nonce: [u8; 32],
}

/// `init` is the one instruction that picks the fee multisig and the
/// operator. Only the program's upgrade authority may call it, so a third
/// party cannot front-run the deployer between deploy and init and install
/// its own multisig and operator. The upgrade authority and the multisig may
/// be the same key.
#[derive(Accounts)]
pub struct Init<'info> {
    #[account(mut)]
    pub multisig: Signer<'info>,
    #[account(
        init,
        payer = multisig,
        space = 8 + Config::INIT_SPACE,
        seeds = [b"config"],
        bump
    )]
    pub config: Account<'info, Config>,
    pub system_program: Program<'info, System>,
    #[account(
        constraint = program.programdata_address()? == Some(program_data.key())
            @ LaunchError::NotUpgradeAuthority
    )]
    pub program: Program<'info, crate::program::TamtrySolana>,
    #[account(
        constraint = program_data.upgrade_authority_address == Some(upgrade_authority.key())
            @ LaunchError::NotUpgradeAuthority
    )]
    pub program_data: Account<'info, ProgramData>,
    pub upgrade_authority: Signer<'info>,
}

#[derive(Accounts)]
pub struct OperatorAdmin<'info> {
    pub multisig: Signer<'info>,
    #[account(mut, seeds = [b"config"], bump = config.bump, has_one = multisig)]
    pub config: Account<'info, Config>,
}

#[derive(Accounts)]
pub struct ApplyOperator<'info> {
    #[account(mut, seeds = [b"config"], bump = config.bump)]
    pub config: Account<'info, Config>,
}

#[derive(Accounts)]
pub struct SetQuote<'info> {
    #[account(mut)]
    pub multisig: Signer<'info>,
    #[account(seeds = [b"config"], bump = config.bump, has_one = multisig)]
    pub config: Account<'info, Config>,
    pub quote_mint: InterfaceAccount<'info, Mint>,
    #[account(
        init_if_needed,
        payer = multisig,
        space = 8 + QuoteEntry::INIT_SPACE,
        seeds = [b"quote", quote_mint.key().as_ref()],
        bump
    )]
    pub quote_entry: Account<'info, QuoteEntry>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(args: CreateArgs)]
pub struct CreateCoin<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,
    #[account(seeds = [b"config"], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(
        seeds = [b"quote", quote_mint.key().as_ref()],
        bump = quote_entry.bump,
        constraint = quote_entry.mint == quote_mint.key()
            && quote_entry.enabled
            && quote_entry.min_deposit > 0
            @ LaunchError::QuoteNotAllowed
    )]
    pub quote_entry: Account<'info, QuoteEntry>,
    pub quote_mint: InterfaceAccount<'info, Mint>,
    /// CHECK: The separate hook program. The mint freezes its transfer hook to this address.
    #[account(executable, address = HOOK_PROGRAM_ID)]
    pub hook_program: UncheckedAccount<'info>,
    #[account(
        init,
        payer = creator,
        mint::decimals = COIN_DECIMALS,
        mint::authority = config,
        mint::freeze_authority = config,
        mint::token_program = token_2022_program,
        extensions::transfer_hook::program_id = hook_program,
        extensions::metadata_pointer::metadata_address = mint
    )]
    pub mint: InterfaceAccount<'info, Mint>,
    /// CHECK: Extra-account-metas PDA of the hook program. The hook program
    /// creates and writes it once, in the CPI from `create_coin`.
    #[account(
        mut,
        seeds = [hook::EXTRA_METAS_SEED, mint.key().as_ref()],
        bump,
        seeds::program = HOOK_PROGRAM_ID
    )]
    pub extra_metas: UncheckedAccount<'info>,
    #[account(
        init,
        payer = creator,
        space = 8 + Pool::INIT_SPACE,
        seeds = [b"pool", mint.key().as_ref()],
        bump
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        init,
        payer = creator,
        associated_token::mint = mint,
        associated_token::authority = pool,
        associated_token::token_program = token_2022_program
    )]
    pub coin_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init,
        payer = creator,
        associated_token::mint = quote_mint,
        associated_token::authority = pool,
        associated_token::token_program = quote_token_program
    )]
    pub quote_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        token::mint = quote_mint,
        token::authority = creator,
        token::token_program = quote_token_program
    )]
    pub creator_quote: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init_if_needed,
        payer = creator,
        space = 8 + Cooldown::INIT_SPACE,
        seeds = [b"cooldown", args.name.as_bytes(), args.ticker.as_bytes()],
        bump
    )]
    pub cooldown: Account<'info, Cooldown>,
    #[account(
        init,
        payer = creator,
        space = 8 + UsedNonce::INIT_SPACE,
        seeds = [b"nonce", args.nonce.as_ref()],
        bump
    )]
    pub nonce: Account<'info, UsedNonce>,
    pub token_2022_program: Program<'info, Token2022>,
    pub quote_token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
    /// CHECK: Solana instructions sysvar. The program reads it.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions: UncheckedAccount<'info>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

enum Moved {
    Buy { coin_out: u64 },
    Sell { quote_to_user: u64 },
}

pub(crate) fn map_book(err: BookError) -> Error {
    error!(match err {
        BookError::ZeroAmount => LaunchError::ZeroAmount,
        BookError::Slippage => LaunchError::Slippage,
        BookError::Overflow => LaunchError::Overflow,
        BookError::EmptyReserve => LaunchError::EmptyReserve,
        BookError::InsufficientBalance => LaunchError::InsufficientBalance,
        BookError::Unauthorized => LaunchError::Unauthorized,
        BookError::NothingOwed => LaunchError::NothingOwed,
    })
}

fn prepare_holder(holder: &mut Account<Holder>, owner: Pubkey, mint: Pubkey, bump: u8) -> Result<()> {
    if holder.owner == Pubkey::default() {
        holder.owner = owner;
        holder.mint = mint;
        holder.bump = bump;
    }
    require!(
        holder.owner == owner && holder.mint == mint,
        LaunchError::Unauthorized
    );
    Ok(())
}

fn lock_pool_and_holder(pool: &mut Account<Pool>, holder: &Account<Holder>) -> Result<()> {
    pool.busy = 1;
    pool.exit(&crate::ID)?;
    holder.exit(&crate::ID)?;
    Ok(())
}

fn lock_mint_metadata(ctx: &Context<CreateCoin>, name: &str, ticker: &str, uri: &str) -> Result<()> {
    let mint_ai = ctx.accounts.mint.to_account_info();
    let new_len = hook::metadata_account_len(
        &mint_ai,
        &ctx.accounts.config.key(),
        name,
        ticker,
        uri,
    )?;
    let need = Rent::get()?.minimum_balance(new_len);
    let have = mint_ai.lamports();
    if need > have {
        anchor_lang::system_program::transfer(
            CpiContext::new(
                ctx.accounts.system_program.key(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.creator.to_account_info(),
                    to: mint_ai.clone(),
                },
            ),
            need - have,
        )?;
    }
    let bump = ctx.accounts.config.bump;
    let signer: &[&[u8]] = &[b"config", &[bump]];
    token_metadata_initialize(
        CpiContext::new_with_signer(
            ctx.accounts.token_2022_program.key(),
            TokenMetadataInitialize {
                program_id: ctx.accounts.token_2022_program.to_account_info(),
                metadata: mint_ai.clone(),
                update_authority: ctx.accounts.config.to_account_info(),
                mint: mint_ai.clone(),
                mint_authority: ctx.accounts.config.to_account_info(),
            },
            &[signer],
        ),
        name.to_string(),
        ticker.to_string(),
        uri.to_string(),
    )?;
    token_metadata_update_authority(
        CpiContext::new_with_signer(
            ctx.accounts.token_2022_program.key(),
            TokenMetadataUpdateAuthority {
                program_id: ctx.accounts.token_2022_program.to_account_info(),
                metadata: mint_ai,
                current_authority: ctx.accounts.config.to_account_info(),
                new_authority: ctx.accounts.system_program.to_account_info(),
            },
            &[signer],
        ),
        OptionalNonZeroPubkey::default(),
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn transfer_coin<'info>(
    token_program: &AccountInfo<'info>,
    source: &AccountInfo<'info>,
    mint: &AccountInfo<'info>,
    destination: &AccountInfo<'info>,
    authority: &AccountInfo<'info>,
    amount: u64,
    signer_seeds: &[&[&[u8]]],
    additional: &[AccountInfo<'info>],
) -> Result<()> {
    let mut ix = anchor_spl::token_2022::spl_token_2022::instruction::transfer_checked(
        &token_program.key(),
        &source.key(),
        &mint.key(),
        &destination.key(),
        &authority.key(),
        &[],
        amount,
        COIN_DECIMALS,
    )
    .map_err(|_| error!(LaunchError::BadHookAccounts))?;
    let mut infos = vec![
        source.clone(),
        mint.clone(),
        destination.clone(),
        authority.clone(),
    ];
    spl_transfer_hook_interface::onchain::add_extra_accounts_for_execute_cpi(
        &mut ix,
        &mut infos,
        &HOOK_PROGRAM_ID,
        source.clone(),
        mint.clone(),
        destination.clone(),
        authority.clone(),
        amount,
        additional,
    )
    .map_err(|_| error!(LaunchError::BadHookAccounts))?;
    invoke_signed(&ix, &infos, signer_seeds).map_err(Into::into)
}

fn coin_hook_accounts<'info>(ctx: &Context<Swap<'info>>) -> Vec<AccountInfo<'info>> {
    vec![
        ctx.accounts.holder.to_account_info(),
        ctx.accounts.vault_owner_holder.to_account_info(),
        ctx.accounts.pool.to_account_info(),
        ctx.accounts.system_program.to_account_info(),
        ctx.accounts.extra_metas.to_account_info(),
        ctx.accounts.hook_program.to_account_info(),
        ctx.accounts.hook_authority.to_account_info(),
        ctx.accounts.tamtry_program.to_account_info(),
    ]
}

/// Has the hook program create and write this mint's extra-account-metas
/// list. The config PDA signs, so only `create_coin` can do this.
fn init_hook_metas(ctx: &Context<CreateCoin>) -> Result<()> {
    let bump = ctx.accounts.config.bump;
    let signer: &[&[u8]] = &[b"config", &[bump]];
    let ix = Instruction {
        program_id: HOOK_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new_readonly(ctx.accounts.config.key(), true),
            AccountMeta::new(ctx.accounts.creator.key(), true),
            AccountMeta::new_readonly(ctx.accounts.mint.key(), false),
            AccountMeta::new(ctx.accounts.extra_metas.key(), false),
            AccountMeta::new_readonly(ctx.accounts.system_program.key(), false),
        ],
        data: anchor_discriminator("initialize_extra_account_metas").to_vec(),
    };
    invoke_signed(
        &ix,
        &[
            ctx.accounts.config.to_account_info(),
            ctx.accounts.creator.to_account_info(),
            ctx.accounts.mint.to_account_info(),
            ctx.accounts.extra_metas.to_account_info(),
            ctx.accounts.system_program.to_account_info(),
            ctx.accounts.hook_program.to_account_info(),
        ],
        &[signer],
    )
    .map_err(Into::into)
}

fn require_backed(pool: &Pool, coin_vault: u64, quote_vault: u64) -> Result<()> {
    require!(
        u128::from(coin_vault) >= u128::from(pool.coin_reserve),
        LaunchError::Insolvent
    );
    let need = u128::from(pool.quote_reserve)
        + u128::from(pool.protocol_owed)
        + u128::from(pool.creator_owed)
        + u128::from(pool.holder_owed)
        + u128::from(pool.buyback_owed);
    require!(u128::from(quote_vault) >= need, LaunchError::Insolvent);
    Ok(())
}

#[derive(Accounts)]
pub struct Swap<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(
        mut,
        seeds = [b"pool", mint.key().as_ref()],
        bump = pool.bump,
        constraint = pool.mint == mint.key() && pool.quote_mint == quote_mint.key()
    )]
    pub pool: Account<'info, Pool>,
    pub mint: InterfaceAccount<'info, Mint>,
    pub quote_mint: InterfaceAccount<'info, Mint>,
    #[account(
        mut,
        address = pool.coin_vault,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_2022_program
    )]
    pub coin_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        address = pool.quote_vault,
        token::mint = quote_mint,
        token::authority = pool,
        token::token_program = quote_token_program
    )]
    pub quote_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init_if_needed,
        payer = user,
        associated_token::mint = mint,
        associated_token::authority = user,
        associated_token::token_program = token_2022_program
    )]
    pub user_coin: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        token::mint = quote_mint,
        token::authority = user,
        token::token_program = quote_token_program
    )]
    pub user_quote: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init_if_needed,
        payer = user,
        space = 8 + Holder::INIT_SPACE,
        seeds = [b"holder", mint.key().as_ref(), user.key().as_ref()],
        bump
    )]
    pub holder: Account<'info, Holder>,
    /// CHECK: Holder PDA of the pool. It may be empty. The pool is not a holder.
    #[account(
        mut,
        seeds = [b"holder", mint.key().as_ref(), pool.key().as_ref()],
        bump
    )]
    pub vault_owner_holder: UncheckedAccount<'info>,
    /// CHECK: Extra-account-metas list the hook program wrote in create_coin.
    #[account(
        seeds = [hook::EXTRA_METAS_SEED, mint.key().as_ref()],
        bump,
        seeds::program = HOOK_PROGRAM_ID,
        owner = HOOK_PROGRAM_ID
    )]
    pub extra_metas: UncheckedAccount<'info>,
    /// CHECK: The separate hook program the token program calls.
    #[account(executable, address = HOOK_PROGRAM_ID)]
    pub hook_program: UncheckedAccount<'info>,
    /// CHECK: The hook program's signer PDA, listed in the extra metas.
    #[account(address = hook_authority_address())]
    pub hook_authority: UncheckedAccount<'info>,
    /// CHECK: This program, listed in the extra metas so the hook can derive
    /// the holder and pool PDAs.
    #[account(executable, address = crate::ID)]
    pub tamtry_program: UncheckedAccount<'info>,
    pub token_2022_program: Program<'info, Token2022>,
    pub quote_token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
    /// Protocol pause flag. Read-only. Boxed so `Swap`'s account list stays
    /// inside the BPF stack limit. Seeds bind it to this program's config.
    #[account(seeds = [b"config"], bump = config.bump)]
    pub config: Box<Account<'info, Config>>,
}

#[derive(Accounts)]
pub struct ClaimHolder<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(
        mut,
        seeds = [b"pool", mint.key().as_ref()],
        bump = pool.bump,
        constraint = pool.mint == mint.key() && pool.quote_mint == quote_mint.key()
    )]
    pub pool: Account<'info, Pool>,
    pub mint: InterfaceAccount<'info, Mint>,
    pub quote_mint: InterfaceAccount<'info, Mint>,
    #[account(
        address = pool.coin_vault,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_2022_program
    )]
    pub coin_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        address = pool.quote_vault,
        token::mint = quote_mint,
        token::authority = pool,
        token::token_program = quote_token_program
    )]
    pub quote_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        associated_token::mint = mint,
        associated_token::authority = user,
        associated_token::token_program = token_2022_program
    )]
    pub user_coin: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init_if_needed,
        payer = user,
        associated_token::mint = quote_mint,
        associated_token::authority = user,
        associated_token::token_program = quote_token_program
    )]
    pub user_quote: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [b"holder", mint.key().as_ref(), user.key().as_ref()],
        bump = holder.bump
    )]
    pub holder: Account<'info, Holder>,
    pub token_2022_program: Program<'info, Token2022>,
    pub quote_token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ClaimCreator<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,
    #[account(
        mut,
        seeds = [b"pool", mint.key().as_ref()],
        bump = pool.bump,
        has_one = creator,
        constraint = pool.mint == mint.key() && pool.quote_mint == quote_mint.key()
    )]
    pub pool: Account<'info, Pool>,
    pub mint: InterfaceAccount<'info, Mint>,
    pub quote_mint: InterfaceAccount<'info, Mint>,
    #[account(
        address = pool.coin_vault,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_2022_program
    )]
    pub coin_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        address = pool.quote_vault,
        token::mint = quote_mint,
        token::authority = pool,
        token::token_program = quote_token_program
    )]
    pub quote_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init_if_needed,
        payer = creator,
        associated_token::mint = quote_mint,
        associated_token::authority = creator,
        associated_token::token_program = quote_token_program
    )]
    pub creator_quote: InterfaceAccount<'info, TokenAccount>,
    pub token_2022_program: Program<'info, Token2022>,
    pub quote_token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct CrankBuyback<'info> {
    pub cranker: Signer<'info>,
    #[account(
        mut,
        seeds = [b"pool", mint.key().as_ref()],
        bump = pool.bump,
        constraint = pool.mint == mint.key() && pool.quote_mint == quote_mint.key()
    )]
    pub pool: Account<'info, Pool>,
    #[account(mut)]
    pub mint: InterfaceAccount<'info, Mint>,
    pub quote_mint: InterfaceAccount<'info, Mint>,
    #[account(
        mut,
        address = pool.coin_vault,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_2022_program
    )]
    pub coin_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        address = pool.quote_vault,
        token::mint = quote_mint,
        token::authority = pool,
        token::token_program = quote_token_program
    )]
    pub quote_vault: InterfaceAccount<'info, TokenAccount>,
    pub token_2022_program: Program<'info, Token2022>,
    pub quote_token_program: Interface<'info, TokenInterface>,
}

#[derive(Accounts)]
pub struct WithdrawProtocol<'info> {
    #[account(mut)]
    pub multisig: Signer<'info>,
    #[account(seeds = [b"config"], bump = config.bump, has_one = multisig)]
    pub config: Account<'info, Config>,
    #[account(
        mut,
        seeds = [b"pool", mint.key().as_ref()],
        bump = pool.bump,
        constraint = pool.mint == mint.key() && pool.quote_mint == quote_mint.key()
    )]
    pub pool: Account<'info, Pool>,
    pub mint: InterfaceAccount<'info, Mint>,
    pub quote_mint: InterfaceAccount<'info, Mint>,
    #[account(
        address = pool.coin_vault,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_2022_program
    )]
    pub coin_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        address = pool.quote_vault,
        token::mint = quote_mint,
        token::authority = pool,
        token::token_program = quote_token_program
    )]
    pub quote_vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init_if_needed,
        payer = multisig,
        associated_token::mint = quote_mint,
        associated_token::authority = multisig,
        associated_token::token_program = quote_token_program
    )]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    pub token_2022_program: Program<'info, Token2022>,
    pub quote_token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(owner: Pubkey)]
pub struct SyncHolder<'info> {
    #[account(
        mut,
        seeds = [b"pool", mint.key().as_ref()],
        bump = pool.bump,
        constraint = pool.mint == mint.key()
    )]
    pub pool: Account<'info, Pool>,
    pub mint: InterfaceAccount<'info, Mint>,
    #[account(
        mut,
        seeds = [b"holder", mint.key().as_ref(), owner.as_ref()],
        bump = holder.bump
    )]
    pub holder: Account<'info, Holder>,
    /// CHECK: The owner's associated coin account. The address is checked in
    /// the instruction. It may be closed, which counts as a zero balance.
    pub owner_coin: UncheckedAccount<'info>,
}

#[derive(Accounts)]
#[instruction(owner: Pubkey)]
pub struct OpenHolder<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(
        seeds = [b"pool", mint.key().as_ref()],
        bump = pool.bump,
        constraint = pool.mint == mint.key()
    )]
    pub pool: Account<'info, Pool>,
    pub mint: InterfaceAccount<'info, Mint>,
    /// CHECK: Holder PDA for `owner`. Empty and prefunded accounts are allocated here.
    /// A valid record is left unchanged. A foreign or corrupt account is rejected.
    #[account(
        mut,
        seeds = [b"holder", mint.key().as_ref(), owner.as_ref()],
        bump
    )]
    pub holder: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

/// Accounts the hook program forwards from Token-2022's `Execute`.
#[derive(Accounts)]
pub struct HookTransfer<'info> {
    /// The hook program's PDA. Only the hook program can sign for it.
    #[account(address = hook_authority_address() @ LaunchError::BadHookAccounts)]
    pub hook_authority: Signer<'info>,
    /// CHECK: Checked in `hook::process`: a Token-2022 account of `mint` with
    /// the transfer-hook `transferring` flag set.
    pub source: UncheckedAccount<'info>,
    /// CHECK: Checked in `hook::process`: a Token-2022 mint whose hook is `HOOK_PROGRAM_ID`.
    pub mint: UncheckedAccount<'info>,
    /// CHECK: Same checks as `source`.
    pub destination: UncheckedAccount<'info>,
    /// CHECK: The transfer authority. Never a signer here. It only pays rent
    /// through `fund_holder`, which then refuses.
    pub owner: UncheckedAccount<'info>,
    /// CHECK: Holder PDA of the source owner. Re-derived in `hook::process`.
    #[account(mut)]
    pub source_holder: UncheckedAccount<'info>,
    /// CHECK: Holder PDA of the destination owner. Re-derived in `hook::process`.
    #[account(mut)]
    pub dest_holder: UncheckedAccount<'info>,
    /// CHECK: Pool PDA of `mint`. Re-derived and deserialized in `hook::process`.
    #[account(mut)]
    pub pool: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}
