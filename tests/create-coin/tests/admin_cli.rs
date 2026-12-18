//! The admin CLI's instruction builder, executed by the real program.
//!
//! Each case builds the instruction with `tamtry-solana-admin` and then asks
//! LiteSVM to run it. A stranger is rejected. The fee multisig, and for `init`
//! the upgrade authority, is accepted. Nothing here contacts a cluster.

use {
    litesvm::LiteSVM,
    sha2::{Digest, Sha256},
    solana_account::Account,
    solana_address::Address,
    solana_clock::Clock,
    solana_instruction::Instruction,
    solana_keypair::Keypair,
    solana_message::Message,
    solana_signer::Signer,
    solana_transaction::Transaction,
    tamtry_solana_admin::{
        build_admin_instruction, config_address, decode_config, decode_quote, program_data_address,
        quote_address, AdminInstruction, AdminParties,
    },
};

const TAMTRY: &str = "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq";
const TOKEN: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const BPF_LOADER_UPGRADEABLE: &str = "BPFLoaderUpgradeab1e11111111111111111111111";

fn id(value: &str) -> Address {
    value.parse().expect("address")
}

fn pda(program: &Address, seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, program).0
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(name)
}

fn program() -> Address {
    id(TAMTRY)
}

/// LiteSVM installs programs with no upgrade authority. Write one into the
/// ProgramData header so `init` checks it the way a deployment does.
fn set_upgrade_authority(svm: &mut LiteSVM, program: &Address, authority: &Address) {
    let program_data = pda(&id(BPF_LOADER_UPGRADEABLE), &[program.as_ref()]);
    let mut account = svm.get_account(&program_data).expect("program data");
    assert_eq!(&account.data[..4], &3u32.to_le_bytes());
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(authority.as_ref());
    svm.set_account(program_data, account)
        .expect("program data");
}

fn boot() -> (LiteSVM, Keypair) {
    let mut svm = LiteSVM::new().with_sigverify(true);
    let tamtry = program();
    svm.add_program_from_file(tamtry, fixture("deploy/tamtry_solana.so"))
        .expect("tamtry program");
    let multisig = Keypair::new();
    svm.airdrop(&multisig.pubkey(), 2_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &tamtry, &multisig.pubkey());
    assert_eq!(
        program_data_address(&tamtry).unwrap(),
        pda(&id(BPF_LOADER_UPGRADEABLE), &[tamtry.as_ref()]),
        "CLI program-data address drifted from the loader PDA"
    );
    (svm, multisig)
}

fn built(parties: AdminParties<'_>, ix: &AdminInstruction) -> Instruction {
    build_admin_instruction(&program(), parties, ix)
        .expect("instruction")
        .instruction
}

fn try_send(svm: &mut LiteSVM, signers: &[&Keypair], ix: Instruction) -> Result<(), String> {
    svm.expire_blockhash();
    let payer = signers[0].pubkey();
    let tx = Transaction::new(
        signers,
        Message::new(&[ix], Some(&payer)),
        svm.latest_blockhash(),
    );
    svm.send_transaction(tx)
        .map(|_| ())
        .map_err(|err| format!("{:?}\n{}", err.err, err.meta.logs.join("\n")))
}

fn config_bytes(svm: &LiteSVM) -> Vec<u8> {
    svm.get_account(&config_address(&program()))
        .expect("config")
        .data
}

#[test]
fn cli_init_rejects_a_signer_who_is_not_the_upgrade_authority() {
    let (mut svm, deployer) = boot();
    let attacker = Keypair::new();
    svm.airdrop(&attacker.pubkey(), 2_000_000_000).unwrap();
    let operator = Keypair::new().pubkey();
    let hijack = built(
        AdminParties {
            fee_payer: &attacker.pubkey(),
            upgrade_authority: Some(&attacker.pubkey()),
        },
        &AdminInstruction::Init { operator },
    );
    let err = try_send(&mut svm, &[&attacker], hijack).expect_err("attacker init");
    assert!(err.contains("NotUpgradeAuthority"), "{err}");
    assert!(svm.get_account(&config_address(&program())).is_none());

    let ok = built(
        AdminParties {
            fee_payer: &deployer.pubkey(),
            upgrade_authority: Some(&deployer.pubkey()),
        },
        &AdminInstruction::Init { operator },
    );
    try_send(&mut svm, &[&deployer], ok).expect("upgrade authority init");
    let view = decode_config(&config_bytes(&svm)).expect("config layout");
    assert_eq!(view.authority, deployer.pubkey());
    assert_eq!(view.operator, operator);
    assert!(!view.paused);
    assert!(!view.pause_renounced);
}

#[test]
fn cli_admin_instructions_reject_a_stranger() {
    let (mut svm, multisig) = boot();
    let stranger = Keypair::new();
    svm.airdrop(&stranger.pubkey(), 2_000_000_000).unwrap();
    let operator = Keypair::new().pubkey();
    let multisig_key = multisig.pubkey();
    let stranger_key = stranger.pubkey();

    try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: Some(&multisig_key),
            },
            &AdminInstruction::Init { operator },
        ),
    )
    .expect("init");

    let mint = Address::new_unique();
    let rent = svm.minimum_balance_for_rent_exemption(82);
    let mut mint_data = vec![0u8; 82];
    mint_data[44] = 6;
    mint_data[45] = 1;
    svm.set_account(
        mint,
        Account {
            lamports: rent,
            data: mint_data,
            owner: id(TOKEN),
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();

    let stranger_quote = built(
        AdminParties {
            fee_payer: &stranger_key,
            upgrade_authority: None,
        },
        &AdminInstruction::SetQuote {
            mint,
            min_deposit: 1_000_000,
            enabled: true,
        },
    );
    let err = try_send(&mut svm, &[&stranger], stranger_quote).expect_err("stranger set_quote");
    assert!(
        err.contains("ConstraintHasOne") || err.contains("2001"),
        "{err}"
    );
    assert!(svm.get_account(&quote_address(&program(), &mint)).is_none());

    try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::SetQuote {
                mint,
                min_deposit: 1_000_000,
                enabled: true,
            },
        ),
    )
    .expect("set_quote");
    let quote = decode_quote(
        &svm.get_account(&quote_address(&program(), &mint))
            .expect("quote")
            .data,
    )
    .expect("quote layout");
    assert_eq!(quote.mint, mint);
    assert_eq!(quote.min_deposit, 1_000_000);
    assert!(quote.enabled);

    for command in [
        AdminInstruction::Pause,
        AdminInstruction::Unpause,
        AdminInstruction::RenouncePause,
        AdminInstruction::RevokeOperator,
        AdminInstruction::RotateOperator {
            new_operator: Keypair::new().pubkey(),
        },
    ] {
        let err = try_send(
            &mut svm,
            &[&stranger],
            built(
                AdminParties {
                    fee_payer: &stranger_key,
                    upgrade_authority: None,
                },
                &command,
            ),
        )
        .expect_err("stranger admin");
        assert!(
            err.contains("ConstraintHasOne") || err.contains("2001"),
            "{}: {err}",
            command_name(&command)
        );
    }

    try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::Pause,
        ),
    )
    .expect("pause");
    assert!(decode_config(&config_bytes(&svm)).unwrap().paused);
    let again = try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::Pause,
        ),
    )
    .expect_err("second pause");
    assert!(again.contains("AlreadyPaused"), "{again}");

    let stuck = try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::RenouncePause,
        ),
    )
    .expect_err("renounce while paused");
    assert!(stuck.contains("Paused"), "{stuck}");

    try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::Unpause,
        ),
    )
    .expect("unpause");
    let open = decode_config(&config_bytes(&svm)).unwrap();
    assert!(!open.paused);
    assert!(!open.pause_renounced);

    try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::RenouncePause,
        ),
    )
    .expect("renounce");
    assert!(decode_config(&config_bytes(&svm)).unwrap().pause_renounced);
    let frozen = try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::Pause,
        ),
    )
    .expect_err("pause after renounce");
    assert!(frozen.contains("PauseRenounced"), "{frozen}");

    try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::RevokeOperator,
        ),
    )
    .expect("revoke");
    let revoked = decode_config(&config_bytes(&svm)).unwrap();
    assert_eq!(revoked.operator, Address::new_from_array([0u8; 32]));

    let next = Keypair::new().pubkey();
    try_send(
        &mut svm,
        &[&multisig],
        built(
            AdminParties {
                fee_payer: &multisig_key,
                upgrade_authority: None,
            },
            &AdminInstruction::RotateOperator { new_operator: next },
        ),
    )
    .expect("rotate");
    let pending = decode_config(&config_bytes(&svm)).unwrap();
    assert_eq!(pending.operator, Address::new_from_array([0u8; 32]));
    assert_eq!(pending.pending_operator, next);
    assert!(pending.pending_operator_at > 0);

    let early = built(
        AdminParties {
            fee_payer: &stranger_key,
            upgrade_authority: None,
        },
        &AdminInstruction::ApplyOperator,
    );
    let err = try_send(&mut svm, &[&stranger], early).expect_err("apply too soon");
    assert!(err.contains("OperatorTimelock"), "{err}");

    let mut clock = svm.get_sysvar::<Clock>();
    clock.unix_timestamp = pending.pending_operator_at;
    svm.set_sysvar(&clock);
    try_send(
        &mut svm,
        &[&stranger],
        built(
            AdminParties {
                fee_payer: &stranger_key,
                upgrade_authority: None,
            },
            &AdminInstruction::ApplyOperator,
        ),
    )
    .expect("stranger may apply after the delay");
    assert_eq!(decode_config(&config_bytes(&svm)).unwrap().operator, next);
}

fn command_name(ix: &AdminInstruction) -> &'static str {
    match ix {
        AdminInstruction::Pause => "pause",
        AdminInstruction::Unpause => "unpause",
        AdminInstruction::RenouncePause => "renounce_pause",
        AdminInstruction::RevokeOperator => "revoke_operator",
        AdminInstruction::RotateOperator { .. } => "rotate_operator",
        _ => "other",
    }
}

#[test]
fn cli_discriminators_match_the_names_the_program_hashes() {
    for name in [
        "init",
        "set_quote",
        "pause",
        "unpause",
        "renounce_pause",
        "revoke_operator",
        "rotate_operator",
        "apply_operator",
    ] {
        let hash = Sha256::digest(format!("global:{name}").as_bytes());
        let payer = id("11111111111111111111111111111111");
        let operator = Address::new_unique();
        let ix = match name {
            "init" => AdminInstruction::Init { operator },
            "set_quote" => AdminInstruction::SetQuote {
                mint: operator,
                min_deposit: 1,
                enabled: false,
            },
            "pause" => AdminInstruction::Pause,
            "unpause" => AdminInstruction::Unpause,
            "renounce_pause" => AdminInstruction::RenouncePause,
            "revoke_operator" => AdminInstruction::RevokeOperator,
            "rotate_operator" => AdminInstruction::RotateOperator {
                new_operator: operator,
            },
            "apply_operator" => AdminInstruction::ApplyOperator,
            _ => unreachable!(),
        };
        let built = built(
            AdminParties {
                fee_payer: &payer,
                upgrade_authority: Some(&payer),
            },
            &ix,
        );
        assert_eq!(&built.data[..8], &hash[..8], "{name}");
    }
}
