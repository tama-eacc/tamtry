//! Calls `create_coin` through CPI so a test can prove the program refuses it.
//!
//! Account 0 is the Tamtry program. The rest are the `create_coin` accounts, in
//! order. Instruction data is the `create_coin` instruction data.

use solana_account_info::AccountInfo;
use solana_instruction::{AccountMeta, Instruction};
use solana_program_entrypoint::entrypoint;
use solana_program_error::{ProgramError, ProgramResult};
use solana_pubkey::Pubkey;

entrypoint!(process_instruction);

fn process_instruction(
    _program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
) -> ProgramResult {
    let (tamtry, rest) = accounts
        .split_first()
        .ok_or(ProgramError::NotEnoughAccountKeys)?;
    let metas = rest
        .iter()
        .map(|account| AccountMeta {
            pubkey: *account.key,
            is_signer: account.is_signer,
            is_writable: account.is_writable,
        })
        .collect();
    let instruction = Instruction {
        program_id: *tamtry.key,
        accounts: metas,
        data: data.to_vec(),
    };
    // The program account has to be in this slice. `accounts` starts with it.
    solana_invoke::invoke(&instruction, accounts)
}
