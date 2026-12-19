//! Anchor instruction bytes for the admin surface of `tamtry-solana`.

use sha2::{Digest, Sha256};
use solana_address::Address;
use solana_instruction::{AccountMeta, Instruction};

use crate::{BPF_LOADER_UPGRADEABLE, SYSTEM_PROGRAM};

/// One admin instruction. Names match the on-chain functions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdminInstruction {
    Init {
        operator: Address,
    },
    SetQuote {
        mint: Address,
        min_deposit: u64,
        enabled: bool,
    },
    Pause,
    Unpause,
    RenouncePause,
    RevokeOperator,
    RotateOperator {
        new_operator: Address,
    },
    ApplyOperator,
}

impl AdminInstruction {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Init { .. } => "init",
            Self::SetQuote { .. } => "set_quote",
            Self::Pause => "pause",
            Self::Unpause => "unpause",
            Self::RenouncePause => "renounce_pause",
            Self::RevokeOperator => "revoke_operator",
            Self::RotateOperator { .. } => "rotate_operator",
            Self::ApplyOperator => "apply_operator",
        }
    }
}

/// Pubkeys the instruction accounts are built from.
///
/// `fee_payer` is the multisig for every instruction except `apply_operator`,
/// where it is only the transaction fee payer and is not an instruction account.
/// `upgrade_authority` is required for `init` and ignored otherwise.
#[derive(Clone, Copy, Debug)]
pub struct AdminParties<'a> {
    pub fee_payer: &'a Address,
    pub upgrade_authority: Option<&'a Address>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltInstruction {
    pub name: &'static str,
    pub instruction: Instruction,
    /// Parallel to `instruction.accounts`.
    pub roles: Vec<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildError {
    MissingUpgradeAuthority,
    Address,
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingUpgradeAuthority => {
                write!(f, "init requires the program upgrade authority")
            }
            Self::Address => write!(f, "program address is not a public key"),
        }
    }
}

impl std::error::Error for BuildError {}

pub fn instruction_discriminator(name: &str) -> [u8; 8] {
    let hash = Sha256::digest(format!("global:{name}").as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&hash[..8]);
    out
}

pub fn config_address(program: &Address) -> Address {
    Address::find_program_address(&[b"config"], program).0
}

pub fn quote_address(program: &Address, mint: &Address) -> Address {
    Address::find_program_address(&[b"quote", mint.as_ref()], program).0
}

pub fn program_data_address(program: &Address) -> Result<Address, BuildError> {
    let loader: Address = BPF_LOADER_UPGRADEABLE
        .parse()
        .map_err(|_| BuildError::Address)?;
    Ok(Address::find_program_address(&[program.as_ref()], &loader).0)
}

pub fn build_admin_instruction(
    program_id: &Address,
    parties: AdminParties<'_>,
    ix: &AdminInstruction,
) -> Result<BuiltInstruction, BuildError> {
    let name = ix.name();
    let mut data = instruction_discriminator(name).to_vec();
    let (roles, metas) = match ix {
        AdminInstruction::Init { operator } => {
            let authority = parties
                .upgrade_authority
                .ok_or(BuildError::MissingUpgradeAuthority)?;
            data.extend_from_slice(operator.as_ref());
            init_accounts(program_id, parties.fee_payer, authority)?
        }
        AdminInstruction::SetQuote {
            mint,
            min_deposit,
            enabled,
        } => {
            data.extend_from_slice(&min_deposit.to_le_bytes());
            data.push(u8::from(*enabled));
            set_quote_accounts(program_id, parties.fee_payer, mint)?
        }
        AdminInstruction::RotateOperator { new_operator } => {
            data.extend_from_slice(new_operator.as_ref());
            operator_admin_accounts(program_id, parties.fee_payer)?
        }
        AdminInstruction::Pause
        | AdminInstruction::Unpause
        | AdminInstruction::RenouncePause
        | AdminInstruction::RevokeOperator => {
            operator_admin_accounts(program_id, parties.fee_payer)?
        }
        AdminInstruction::ApplyOperator => apply_accounts(program_id)?,
    };
    debug_assert_eq!(roles.len(), metas.len());
    Ok(BuiltInstruction {
        name,
        instruction: Instruction {
            program_id: *program_id,
            accounts: metas,
            data,
        },
        roles,
    })
}

fn init_accounts(
    program: &Address,
    multisig: &Address,
    upgrade_authority: &Address,
) -> Result<(Vec<&'static str>, Vec<AccountMeta>), BuildError> {
    let system: Address = SYSTEM_PROGRAM.parse().map_err(|_| BuildError::Address)?;
    Ok((
        vec![
            "multisig",
            "config",
            "system_program",
            "program",
            "program_data",
            "upgrade_authority",
        ],
        vec![
            AccountMeta::new(*multisig, true),
            AccountMeta::new(config_address(program), false),
            AccountMeta::new_readonly(system, false),
            AccountMeta::new_readonly(*program, false),
            AccountMeta::new_readonly(program_data_address(program)?, false),
            AccountMeta::new_readonly(*upgrade_authority, true),
        ],
    ))
}

fn set_quote_accounts(
    program: &Address,
    multisig: &Address,
    mint: &Address,
) -> Result<(Vec<&'static str>, Vec<AccountMeta>), BuildError> {
    let system: Address = SYSTEM_PROGRAM.parse().map_err(|_| BuildError::Address)?;
    Ok((
        vec![
            "multisig",
            "config",
            "quote_mint",
            "quote_entry",
            "system_program",
        ],
        vec![
            AccountMeta::new(*multisig, true),
            AccountMeta::new_readonly(config_address(program), false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(quote_address(program, mint), false),
            AccountMeta::new_readonly(system, false),
        ],
    ))
}

fn operator_admin_accounts(
    program: &Address,
    multisig: &Address,
) -> Result<(Vec<&'static str>, Vec<AccountMeta>), BuildError> {
    Ok((
        vec!["multisig", "config"],
        vec![
            AccountMeta::new_readonly(*multisig, true),
            AccountMeta::new(config_address(program), false),
        ],
    ))
}

fn apply_accounts(program: &Address) -> Result<(Vec<&'static str>, Vec<AccountMeta>), BuildError> {
    Ok((
        vec!["config"],
        vec![AccountMeta::new(config_address(program), false)],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program() -> Address {
        "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq"
            .parse()
            .unwrap()
    }

    fn key(byte: u8) -> Address {
        let mut raw = [0u8; 32];
        raw[0] = byte;
        Address::new_from_array(raw)
    }

    fn parties<'a>(payer: &'a Address, authority: Option<&'a Address>) -> AdminParties<'a> {
        AdminParties {
            fee_payer: payer,
            upgrade_authority: authority,
        }
    }

    fn flags(meta: &AccountMeta) -> (bool, bool) {
        (meta.is_signer, meta.is_writable)
    }

    #[test]
    fn discriminators_match_anchor_global_namespace() {
        let expected: &[(&str, [u8; 8])] = &[
            ("init", [220, 59, 207, 236, 108, 250, 47, 100]),
            ("set_quote", [59, 95, 185, 175, 67, 228, 200, 29]),
            ("pause", [211, 22, 221, 251, 74, 121, 193, 47]),
            ("unpause", [169, 144, 4, 38, 10, 141, 188, 255]),
            ("renounce_pause", [183, 220, 136, 210, 63, 248, 34, 189]),
            ("revoke_operator", [185, 25, 87, 77, 88, 8, 30, 175]),
            ("rotate_operator", [52, 31, 114, 36, 12, 249, 97, 143]),
            ("apply_operator", [47, 25, 57, 15, 243, 34, 17, 222]),
        ];
        for (name, bytes) in expected {
            assert_eq!(instruction_discriminator(name), *bytes, "{name}");
        }
    }

    #[test]
    fn init_accounts_and_operator_argument() {
        let program = program();
        let multisig = key(1);
        let authority = key(2);
        let operator = key(3);
        let built = build_admin_instruction(
            &program,
            parties(&multisig, Some(&authority)),
            &AdminInstruction::Init { operator },
        )
        .unwrap();
        assert_eq!(built.name, "init");
        assert_eq!(built.instruction.program_id, program);
        assert_eq!(
            &built.instruction.data[..8],
            &instruction_discriminator("init")
        );
        assert_eq!(&built.instruction.data[8..], operator.as_ref());
        assert_eq!(
            built.roles,
            [
                "multisig",
                "config",
                "system_program",
                "program",
                "program_data",
                "upgrade_authority"
            ]
        );
        let accounts = &built.instruction.accounts;
        assert_eq!(accounts[0].pubkey, multisig);
        assert_eq!(flags(&accounts[0]), (true, true));
        assert_eq!(accounts[1].pubkey, config_address(&program));
        assert_eq!(flags(&accounts[1]), (false, true));
        assert_eq!(accounts[2].pubkey.to_string(), SYSTEM_PROGRAM);
        assert_eq!(flags(&accounts[2]), (false, false));
        assert_eq!(accounts[3].pubkey, program);
        assert_eq!(flags(&accounts[3]), (false, false));
        assert_eq!(accounts[4].pubkey, program_data_address(&program).unwrap());
        assert_eq!(flags(&accounts[4]), (false, false));
        assert_eq!(accounts[5].pubkey, authority);
        assert_eq!(flags(&accounts[5]), (true, false));
    }

    #[test]
    fn init_accepts_one_key_in_both_roles() {
        let program = program();
        let multisig = key(4);
        let built = build_admin_instruction(
            &program,
            parties(&multisig, Some(&multisig)),
            &AdminInstruction::Init { operator: key(9) },
        )
        .unwrap();
        assert_eq!(built.instruction.accounts[0].pubkey, multisig);
        assert_eq!(built.instruction.accounts[5].pubkey, multisig);
        assert!(built.instruction.accounts[0].is_writable);
        assert!(!built.instruction.accounts[5].is_writable);
        assert!(built.instruction.accounts[0].is_signer);
        assert!(built.instruction.accounts[5].is_signer);
    }

    #[test]
    fn init_without_upgrade_authority_is_refused() {
        let program = program();
        let multisig = key(1);
        let err = build_admin_instruction(
            &program,
            parties(&multisig, None),
            &AdminInstruction::Init { operator: key(2) },
        )
        .unwrap_err();
        assert_eq!(err, BuildError::MissingUpgradeAuthority);
    }

    #[test]
    fn set_quote_encodes_amount_and_quote_pda() {
        let program = program();
        let multisig = key(1);
        let mint = key(8);
        let built = build_admin_instruction(
            &program,
            parties(&multisig, None),
            &AdminInstruction::SetQuote {
                mint,
                min_deposit: 1_000_000,
                enabled: true,
            },
        )
        .unwrap();
        assert_eq!(built.instruction.data.len(), 17);
        assert_eq!(
            &built.instruction.data[..8],
            &instruction_discriminator("set_quote")
        );
        assert_eq!(&built.instruction.data[8..16], &1_000_000u64.to_le_bytes());
        assert_eq!(built.instruction.data[16], 1);
        assert_eq!(
            built.roles,
            [
                "multisig",
                "config",
                "quote_mint",
                "quote_entry",
                "system_program"
            ]
        );
        let accounts = &built.instruction.accounts;
        assert_eq!(flags(&accounts[0]), (true, true));
        assert_eq!(accounts[1].pubkey, config_address(&program));
        assert_eq!(flags(&accounts[1]), (false, false));
        assert_eq!(accounts[2].pubkey, mint);
        assert_eq!(flags(&accounts[2]), (false, false));
        assert_eq!(accounts[3].pubkey, quote_address(&program, &mint));
        assert_eq!(flags(&accounts[3]), (false, true));
        assert_eq!(flags(&accounts[4]), (false, false));

        let disabled = build_admin_instruction(
            &program,
            parties(&multisig, None),
            &AdminInstruction::SetQuote {
                mint,
                min_deposit: 0,
                enabled: false,
            },
        )
        .unwrap();
        assert_eq!(disabled.instruction.data[16], 0);
        assert_eq!(&disabled.instruction.data[8..16], &0u64.to_le_bytes());
    }

    #[test]
    fn pause_family_is_multisig_plus_config() {
        let program = program();
        let multisig = key(6);
        let commands = [
            AdminInstruction::Pause,
            AdminInstruction::Unpause,
            AdminInstruction::RenouncePause,
            AdminInstruction::RevokeOperator,
        ];
        for command in &commands {
            let built =
                build_admin_instruction(&program, parties(&multisig, None), command).unwrap();
            assert_eq!(
                built.instruction.data,
                instruction_discriminator(command.name())
            );
            assert_eq!(built.roles, ["multisig", "config"]);
            assert_eq!(built.instruction.accounts.len(), 2);
            assert_eq!(built.instruction.accounts[0].pubkey, multisig);
            assert_eq!(flags(&built.instruction.accounts[0]), (true, false));
            assert_eq!(
                built.instruction.accounts[1].pubkey,
                config_address(&program)
            );
            assert_eq!(flags(&built.instruction.accounts[1]), (false, true));
        }
    }

    #[test]
    fn rotate_operator_appends_the_new_key() {
        let program = program();
        let multisig = key(6);
        let next = key(7);
        let built = build_admin_instruction(
            &program,
            parties(&multisig, None),
            &AdminInstruction::RotateOperator { new_operator: next },
        )
        .unwrap();
        assert_eq!(built.name, "rotate_operator");
        assert_eq!(
            &built.instruction.data[..8],
            &instruction_discriminator("rotate_operator")
        );
        assert_eq!(&built.instruction.data[8..], next.as_ref());
        assert_eq!(built.roles, ["multisig", "config"]);
        assert_eq!(flags(&built.instruction.accounts[0]), (true, false));
    }

    #[test]
    fn apply_operator_has_no_signer_account() {
        let program = program();
        let payer = key(1);
        let built = build_admin_instruction(
            &program,
            parties(&payer, None),
            &AdminInstruction::ApplyOperator,
        )
        .unwrap();
        assert_eq!(
            built.instruction.data,
            instruction_discriminator("apply_operator")
        );
        assert_eq!(built.roles, ["config"]);
        assert_eq!(built.instruction.accounts.len(), 1);
        assert_eq!(
            built.instruction.accounts[0].pubkey,
            config_address(&program)
        );
        assert_eq!(flags(&built.instruction.accounts[0]), (false, true));
    }
}
