//! End-to-end `create_coin` against the real ed25519 precompile, Token-2022,
//! and WSOL, inside LiteSVM. The create transaction is a v0 message whose
//! static accounts come from an address lookup table. The suite also covers
//! the emergency pause: it blocks launches, buys, and sells, and a peer
//! transfer through the hook still settles.
//!
//! The BPF files are build outputs, not source. From the repo root:
//!
//! ```text
//! cargo-build-sbf --manifest-path programs/tamtry-solana/Cargo.toml \
//!   --no-default-features --features solana-localnet
//! cargo-build-sbf --manifest-path programs/tamtry-hook/Cargo.toml \
//!   --no-default-features --features solana-localnet
//! cargo-build-sbf --manifest-path tests/create-coin/cpi-probe/Cargo.toml \
//!   --sbf-out-dir target/fixtures
//! ```
//!
//! Token, Token-2022, and the associated-token program are the public release
//! binaries in `target/fixtures`. This crate does not deploy or sign anything
//! on a cluster.

use {
    ed25519_dalek::{Signer as DalekSigner, SigningKey},
    litesvm::LiteSVM,
    sha2::{Digest, Sha256},
    solana_account::Account,
    solana_address::Address,
    solana_address_lookup_table_interface::instruction::{
        create_lookup_table, extend_lookup_table,
    },
    solana_clock::Clock,
    solana_compute_budget_interface::ComputeBudgetInstruction,
    solana_instruction::{AccountMeta, Instruction},
    solana_keypair::Keypair,
    solana_message::{
        v0::Message as MessageV0, AddressLookupTableAccount, Message, VersionedMessage,
    },
    solana_signer::Signer,
    solana_system_interface::instruction as system_instruction,
    solana_transaction::{versioned::VersionedTransaction, Transaction},
    tamtry_message::{
        authorization_hash, canonical_message, pack_ed25519_hash, MAX_AUTH_TTL_SECS,
        SOLANA_LOCALNET_CHAIN_ID, SOLANA_MAINNET_CHAIN_ID,
    },
};

const TAMTRY: &str = "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq";
/// The separate transfer-hook program. Must match `HOOK_PROGRAM_ID`.
const HOOK: &str = "HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79";
const TOKEN: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const TOKEN_2022: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
const ASSOCIATED_TOKEN: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const WSOL: &str = "So11111111111111111111111111111111111111112";
const ED25519: &str = "Ed25519SigVerify111111111111111111111111111";
const COMPUTE_BUDGET: &str = "ComputeBudget111111111111111111111111111111";
const INSTRUCTIONS: &str = "Sysvar1nstructions1111111111111111111111111";
const SYSTEM: &str = "11111111111111111111111111111111";
const BPF_LOADER_UPGRADEABLE: &str = "BPFLoaderUpgradeab1e11111111111111111111111";

const NAME: &str = "doge";
const TICKER: &str = "DOGE";
const URI: &str = "https://launch.example.invalid/m";
const SUPPLY: u64 = 1_000_000;
const DEPOSIT: u64 = 1_000_000;
const NOW: i64 = 1_700_000_000;

struct World {
    svm: LiteSVM,
    multisig: Keypair,
    creator: Keypair,
    operator: SigningKey,
    probe: Address,
    lookup: Address,
    lookup_addresses: Vec<Address>,
}

fn id(value: &str) -> Address {
    value.parse().expect("address")
}

fn bytes(address: &Address) -> [u8; 32] {
    let raw: &[u8] = address.as_ref();
    raw.try_into().expect("32 bytes")
}

fn pda(program: &Address, seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, program).0
}

fn ata(owner: &Address, token_program: &Address, mint: &Address) -> Address {
    pda(
        &id(ASSOCIATED_TOKEN),
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
    )
}

fn disc(name: &str) -> [u8; 8] {
    let hash = Sha256::digest(format!("global:{name}").as_bytes());
    hash[..8].try_into().expect("8 bytes")
}

fn borsh_string(value: &str) -> Vec<u8> {
    let raw = value.as_bytes();
    let mut out = (raw.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(raw);
    out
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(name)
}

fn wsol_mint_data() -> Vec<u8> {
    let mut data = vec![0u8; 82];
    data[44] = 9;
    data[45] = 1;
    data
}

/// LiteSVM installs programs with no upgrade authority. Write one into the
/// ProgramData header (u32 tag 3, u64 slot, Option<Pubkey>) so `init` can
/// check it the way a real upgradeable deployment does.
fn set_upgrade_authority(svm: &mut LiteSVM, program: &Address, authority: &Address) {
    let program_data = pda(&id(BPF_LOADER_UPGRADEABLE), &[program.as_ref()]);
    let mut account = svm.get_account(&program_data).expect("program data");
    assert_eq!(&account.data[..4], &3u32.to_le_bytes());
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(authority.as_ref());
    svm.set_account(program_data, account).expect("program data");
}

fn init_instruction(multisig: &Address, authority: &Address, operator: &[u8; 32]) -> Instruction {
    let tamtry = id(TAMTRY);
    Instruction {
        program_id: tamtry,
        accounts: vec![
            AccountMeta::new(*multisig, true),
            AccountMeta::new(pda(&tamtry, &[b"config"]), false),
            AccountMeta::new_readonly(id(SYSTEM), false),
            AccountMeta::new_readonly(tamtry, false),
            AccountMeta::new_readonly(
                pda(&id(BPF_LOADER_UPGRADEABLE), &[tamtry.as_ref()]),
                false,
            ),
            AccountMeta::new_readonly(*authority, true),
        ],
        data: {
            let mut data = disc("init").to_vec();
            data.extend_from_slice(operator);
            data
        },
    }
}

fn boot() -> World {
    let mut svm = LiteSVM::new().with_sigverify(true);
    let tamtry = id(TAMTRY);
    let token = id(TOKEN);
    let token_2022 = id(TOKEN_2022);
    let associated = id(ASSOCIATED_TOKEN);
    svm.add_program_from_file(tamtry, fixture("deploy/tamtry_solana.so"))
        .expect("tamtry program");
    svm.add_program_from_file(id(HOOK), fixture("deploy/tamtry_hook.so"))
        .expect("hook program");
    svm.add_program_from_file(token, fixture("fixtures/spl_token.so"))
        .expect("token program");
    svm.add_program_from_file(token_2022, fixture("fixtures/spl_token_2022.so"))
        .expect("token-2022 program");
    svm.add_program_from_file(
        associated,
        fixture("fixtures/spl_associated_token_account.so"),
    )
    .expect("associated token program");
    let probe = Address::new_unique();
    svm.add_program_from_file(probe, fixture("fixtures/tamtry_cpi_probe.so"))
        .expect("cpi probe");

    let multisig = Keypair::new();
    let creator = Keypair::new();
    svm.airdrop(&multisig.pubkey(), 2_000_000_000).unwrap();
    svm.airdrop(&creator.pubkey(), 5_000_000_000).unwrap();
    let rent = svm.minimum_balance_for_rent_exemption(82);
    svm.set_account(
        id(WSOL),
        Account {
            lamports: rent,
            data: wsol_mint_data(),
            owner: token,
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();

    let operator = SigningKey::from_bytes(&[9u8; 32]);
    set_upgrade_authority(&mut svm, &tamtry, &multisig.pubkey());
    send_legacy(
        &mut svm,
        &[&multisig],
        vec![init_instruction(
            &multisig.pubkey(),
            &multisig.pubkey(),
            &operator.verifying_key().to_bytes(),
        )],
    );

    let quote = pda(&tamtry, &[b"quote", id(WSOL).as_ref()]);
    send_legacy(
        &mut svm,
        &[&multisig],
        vec![Instruction {
            program_id: tamtry,
            accounts: vec![
                AccountMeta::new(multisig.pubkey(), true),
                AccountMeta::new_readonly(pda(&tamtry, &[b"config"]), false),
                AccountMeta::new_readonly(id(WSOL), false),
                AccountMeta::new(quote, false),
                AccountMeta::new_readonly(id(SYSTEM), false),
            ],
            data: {
                let mut data = disc("set_quote").to_vec();
                data.extend_from_slice(&1u64.to_le_bytes());
                data.push(1);
                data
            },
        }],
    );

    let creator_wsol = ata(&creator.pubkey(), &token, &id(WSOL));
    send_legacy(
        &mut svm,
        &[&creator],
        vec![
            Instruction {
                program_id: associated,
                accounts: vec![
                    AccountMeta::new(creator.pubkey(), true),
                    AccountMeta::new(creator_wsol, false),
                    AccountMeta::new_readonly(creator.pubkey(), false),
                    AccountMeta::new_readonly(id(WSOL), false),
                    AccountMeta::new_readonly(id(SYSTEM), false),
                    AccountMeta::new_readonly(token, false),
                ],
                data: vec![1],
            },
            system_instruction::transfer(&creator.pubkey(), &creator_wsol, 50_000_000),
            Instruction {
                program_id: token,
                accounts: vec![AccountMeta::new(creator_wsol, false)],
                data: vec![17],
            },
        ],
    );

    let recent = svm.get_sysvar::<Clock>().slot;
    let (create_ix, lookup) = create_lookup_table(creator.pubkey(), creator.pubkey(), recent);
    let lookup_addresses = vec![
        id(SYSTEM),
        token,
        token_2022,
        associated,
        id(ED25519),
        id(COMPUTE_BUDGET),
        id(INSTRUCTIONS),
        pda(&tamtry, &[b"config"]),
        id(WSOL),
        quote,
    ];
    let extend = extend_lookup_table(
        lookup,
        creator.pubkey(),
        Some(creator.pubkey()),
        lookup_addresses.clone(),
    );
    send_legacy(&mut svm, &[&creator], vec![create_ix, extend]);
    svm.warp_to_slot(recent + 1);
    let mut clock = svm.get_sysvar::<Clock>();
    clock.unix_timestamp = NOW;
    svm.set_sysvar(&clock);

    World {
        svm,
        multisig,
        creator,
        operator,
        probe,
        lookup,
        lookup_addresses,
    }
}

fn send_legacy(svm: &mut LiteSVM, signers: &[&Keypair], instructions: Vec<Instruction>) {
    let payer = signers[0].pubkey();
    let tx = Transaction::new(
        signers,
        Message::new(&instructions, Some(&payer)),
        svm.latest_blockhash(),
    );
    svm.send_transaction(tx).expect("legacy transaction");
}

struct Launch {
    mint: Keypair,
    nonce: [u8; 32],
    expiry: i64,
    name: &'static str,
    ticker: &'static str,
    signature: [u8; 64],
    signer: [u8; 32],
    chain_id: &'static str,
    /// URI inside the signed preimage.
    uri: &'static str,
    /// URI passed to `create_coin`. It matches `uri` unless the test tampers with it.
    create_uri: &'static str,
}

fn canonical_for(world: &World, launch: &Launch) -> Vec<u8> {
    canonical_message(
        launch.chain_id,
        &bytes(&id(TAMTRY)),
        &bytes(&world.creator.pubkey()),
        &bytes(&launch.mint.pubkey()),
        &bytes(&id(WSOL)),
        launch.name,
        launch.ticker,
        launch.uri,
        SUPPLY,
        DEPOSIT,
        launch.expiry,
        &launch.nonce,
    )
}

fn authorize(
    world: &World,
    mint: &Address,
    nonce: [u8; 32],
    expiry: i64,
    name: &str,
    ticker: &str,
) -> ([u8; 64], [u8; 32]) {
    let signer = world.operator.verifying_key().to_bytes();
    let message = canonical_message(
        SOLANA_LOCALNET_CHAIN_ID,
        &bytes(&id(TAMTRY)),
        &bytes(&world.creator.pubkey()),
        &bytes(mint),
        &bytes(&id(WSOL)),
        name,
        ticker,
        URI,
        SUPPLY,
        DEPOSIT,
        expiry,
        &nonce,
    );
    let signature = world
        .operator
        .sign(&authorization_hash(&message))
        .to_bytes();
    (signature, signer)
}

fn launch_for(world: &World, name: &'static str, ticker: &'static str, expiry: i64) -> Launch {
    let mint = Keypair::new();
    let mut nonce = [0u8; 32];
    nonce[..32].copy_from_slice(&mint.pubkey().as_ref()[..32]);
    let (signature, signer) = authorize(world, &mint.pubkey(), nonce, expiry, name, ticker);
    Launch {
        mint,
        nonce,
        expiry,
        name,
        ticker,
        signature,
        signer,
        chain_id: SOLANA_LOCALNET_CHAIN_ID,
        uri: URI,
        create_uri: URI,
    }
}

fn create_data(launch: &Launch) -> Vec<u8> {
    let mut data = disc("create_coin").to_vec();
    data.extend(borsh_string(launch.name));
    data.extend(borsh_string(launch.ticker));
    data.extend(borsh_string(launch.create_uri));
    data.extend_from_slice(&SUPPLY.to_le_bytes());
    data.extend_from_slice(&DEPOSIT.to_le_bytes());
    data.extend_from_slice(&launch.expiry.to_le_bytes());
    data.extend_from_slice(&launch.nonce);
    data
}

fn create_accounts(
    creator: &Address,
    mint: &Address,
    name: &str,
    ticker: &str,
    nonce: &[u8; 32],
) -> Vec<AccountMeta> {
    let tamtry = id(TAMTRY);
    let token = id(TOKEN);
    let token_2022 = id(TOKEN_2022);
    let pool = pda(&tamtry, &[b"pool", mint.as_ref()]);
    vec![
        AccountMeta::new(*creator, true),
        AccountMeta::new_readonly(pda(&tamtry, &[b"config"]), false),
        AccountMeta::new_readonly(pda(&tamtry, &[b"quote", id(WSOL).as_ref()]), false),
        AccountMeta::new_readonly(id(WSOL), false),
        AccountMeta::new_readonly(id(HOOK), false),
        AccountMeta::new(*mint, true),
        AccountMeta::new(extra_metas(mint), false),
        AccountMeta::new(pool, false),
        AccountMeta::new(ata(&pool, &token_2022, mint), false),
        AccountMeta::new(ata(&pool, &token, &id(WSOL)), false),
        AccountMeta::new(ata(creator, &token, &id(WSOL)), false),
        AccountMeta::new(
            pda(&tamtry, &[b"cooldown", name.as_bytes(), ticker.as_bytes()]),
            false,
        ),
        AccountMeta::new(pda(&tamtry, &[b"nonce", nonce]), false),
        AccountMeta::new_readonly(token_2022, false),
        AccountMeta::new_readonly(token, false),
        AccountMeta::new_readonly(id(ASSOCIATED_TOKEN), false),
        AccountMeta::new_readonly(id(SYSTEM), false),
        AccountMeta::new_readonly(id(INSTRUCTIONS), false),
    ]
}

fn extra_metas(mint: &Address) -> Address {
    pda(&id(HOOK), &[b"extra-account-metas", mint.as_ref()])
}

fn hook_authority() -> Address {
    pda(&id(HOOK), &[b"hook-authority"])
}

fn create_instruction(creator: &Address, launch: &Launch) -> Instruction {
    Instruction {
        program_id: id(TAMTRY),
        accounts: create_accounts(
            creator,
            &launch.mint.pubkey(),
            launch.name,
            launch.ticker,
            &launch.nonce,
        ),
        data: create_data(launch),
    }
}

fn ed25519_instruction(world: &World, launch: &Launch, signature: &[u8; 64]) -> Instruction {
    Instruction {
        program_id: id(ED25519),
        accounts: vec![],
        data: pack_ed25519_hash(
            &launch.signer,
            signature,
            &authorization_hash(&canonical_for(world, launch)),
        ),
    }
}

fn compile(
    world: &World,
    instructions: Vec<Instruction>,
    signers: &[&Keypair],
) -> VersionedTransaction {
    let table = AddressLookupTableAccount {
        key: world.lookup,
        addresses: world.lookup_addresses.clone(),
    };
    let message = MessageV0::try_compile(
        &signers[0].pubkey(),
        &instructions,
        &[table],
        world.svm.latest_blockhash(),
    )
    .expect("v0 message");
    let loaded: usize = message
        .address_table_lookups
        .iter()
        .map(|lookup| lookup.writable_indexes.len() + lookup.readonly_indexes.len())
        .sum();
    assert!(
        loaded > 0,
        "create transaction did not load the lookup table"
    );
    VersionedTransaction::try_new(VersionedMessage::V0(message), signers).expect("sign")
}

fn create_instructions(world: &World, launch: &Launch, signature: &[u8; 64]) -> Vec<Instruction> {
    vec![
        ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
        ed25519_instruction(world, launch, signature),
        create_instruction(&world.creator.pubkey(), launch),
    ]
}

fn token_amount(account: &Account) -> u64 {
    u64::from_le_bytes(account.data[64..72].try_into().expect("token amount"))
}

fn assert_failure(world: &mut World, tx: VersionedTransaction, needle: &str) {
    let err = world
        .svm
        .send_transaction(tx)
        .expect_err("transaction should fail");
    let logs = err.meta.logs.join("\n");
    assert!(
        logs.contains(needle) || format!("{:?}", err.err).contains(needle),
        "expected {needle}\nerror: {:?}\n{logs}",
        err.err
    );
}

#[test]
fn create_coin_on_litesvm() {
    let mut world = boot();
    let creator = world.creator.pubkey();

    let bad = launch_for(&world, NAME, TICKER, NOW + 600);
    let mut bad_sig = bad.signature;
    bad_sig[63] ^= 0xff;
    let bad_tx = compile(
        &world,
        create_instructions(&world, &bad, &bad_sig),
        &[&world.creator, &bad.mint],
    );
    let bad_err = world
        .svm
        .send_transaction(bad_tx)
        .expect_err("bad signature");
    let bad_text = format!("{:?}", bad_err.err);
    assert!(
        bad_text.contains("InstructionError(1, Custom(2))"),
        "bad signature should be PrecompileError::InvalidSignature on the ed25519 instruction, got {bad_text}\n{}",
        bad_err.meta.logs.join("\n")
    );
    assert!(world.svm.get_account(&bad.mint.pubkey()).is_none());

    let expired = launch_for(&world, NAME, TICKER, NOW - 1);
    let expired_tx = compile(
        &world,
        create_instructions(&world, &expired, &expired.signature),
        &[&world.creator, &expired.mint],
    );
    assert_failure(&mut world, expired_tx, "AuthorizationExpired");

    let too_long = launch_for(&world, NAME, TICKER, NOW + MAX_AUTH_TTL_SECS + 1);
    let too_long_tx = compile(
        &world,
        create_instructions(&world, &too_long, &too_long.signature),
        &[&world.creator, &too_long.mint],
    );
    assert_failure(&mut world, too_long_tx, "AuthorizationExpired");

    let second = launch_for(&world, "other", "OTHER", NOW + 600);
    let mut doubled = create_instructions(&world, &second, &second.signature);
    doubled.insert(1, doubled[1].clone());
    let doubled_tx = compile(&world, doubled, &[&world.creator, &second.mint]);
    assert_failure(&mut world, doubled_tx, "BadAuthorization");

    let pair = launch_for(&world, "pair", "PAIR", NOW + 600);
    let mut two = create_instructions(&world, &pair, &pair.signature);
    two.push(two[2].clone());
    let two_tx = compile(&world, two, &[&world.creator, &pair.mint]);
    assert_failure(&mut world, two_tx, "TwoCoins");

    let via = launch_for(&world, "proxy", "PROXY", NOW + 600);
    let direct = create_instruction(&creator, &via);
    let mut probe_accounts = vec![AccountMeta::new_readonly(id(TAMTRY), false)];
    probe_accounts.extend(direct.accounts.clone());
    let probe_tx = compile(
        &world,
        vec![
            ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
            ed25519_instruction(&world, &via, &via.signature),
            Instruction {
                program_id: world.probe,
                accounts: probe_accounts,
                data: direct.data,
            },
        ],
        &[&world.creator, &via.mint],
    );
    assert_failure(&mut world, probe_tx, "TwoCoins");

    let mut wrong_key = launch_for(&world, "key", "KEY", NOW + 600);
    let other = SigningKey::from_bytes(&[3u8; 32]);
    wrong_key.signer = other.verifying_key().to_bytes();
    wrong_key.signature = other
        .sign(&authorization_hash(&canonical_for(&world, &wrong_key)))
        .to_bytes();
    let wrong_key_tx = compile(
        &world,
        create_instructions(&world, &wrong_key, &wrong_key.signature),
        &[&world.creator, &wrong_key.mint],
    );
    assert_failure(&mut world, wrong_key_tx, "BadAuthorization");

    let mut tampered = launch_for(&world, "uri", "URI", NOW + 600);
    tampered.create_uri = "https://launch.example.invalid/other";
    let tampered_tx = compile(
        &world,
        create_instructions(&world, &tampered, &tampered.signature),
        &[&world.creator, &tampered.mint],
    );
    assert_failure(&mut world, tampered_tx, "BadAuthorization");

    let mut wrong_cluster = launch_for(&world, "cluster", "CLUSTER", NOW + 600);
    wrong_cluster.chain_id = SOLANA_MAINNET_CHAIN_ID;
    wrong_cluster.signature = world
        .operator
        .sign(&authorization_hash(&canonical_for(&world, &wrong_cluster)))
        .to_bytes();
    let wrong_cluster_tx = compile(
        &world,
        create_instructions(&world, &wrong_cluster, &wrong_cluster.signature),
        &[&world.creator, &wrong_cluster.mint],
    );
    assert_failure(&mut world, wrong_cluster_tx, "BadAuthorization");

    let creator_wsol = ata(&creator, &id(TOKEN), &id(WSOL));
    let wsol_before = token_amount(world.svm.get_account(&creator_wsol).as_ref().unwrap());
    let ok = launch_for(&world, NAME, TICKER, NOW + 600);
    let ok_tx = compile(
        &world,
        create_instructions(&world, &ok, &ok.signature),
        &[&world.creator, &ok.mint],
    );
    let done = world.svm.send_transaction(ok_tx).expect("valid create");
    assert!(done
        .logs
        .iter()
        .any(|line| line.contains("success") || line.contains("CreateCoin")));
    let pool = pda(&id(TAMTRY), &[b"pool", ok.mint.pubkey().as_ref()]);
    let pool_account = world.svm.get_account(&pool).expect("pool");
    assert_eq!(pool_account.owner, id(TAMTRY));
    let mint_account = world.svm.get_account(&ok.mint.pubkey()).expect("mint");
    assert_eq!(mint_account.owner, id(TOKEN_2022));
    let nonce_account = world
        .svm
        .get_account(&pda(&id(TAMTRY), &[b"nonce", &ok.nonce]))
        .expect("nonce");
    assert_eq!(nonce_account.owner, id(TAMTRY));
    let quote_vault = ata(&pool, &id(TOKEN), &id(WSOL));
    assert_eq!(
        token_amount(world.svm.get_account(&quote_vault).as_ref().unwrap()),
        DEPOSIT
    );
    assert_eq!(
        token_amount(world.svm.get_account(&creator_wsol).as_ref().unwrap()),
        wsol_before - DEPOSIT
    );

    let replay_mint = Keypair::new();
    let (replay_sig, replay_signer) = authorize(
        &world,
        &replay_mint.pubkey(),
        ok.nonce,
        NOW + 600,
        "replay",
        "REPLAY",
    );
    let replay = Launch {
        mint: replay_mint,
        nonce: ok.nonce,
        expiry: NOW + 600,
        name: "replay",
        ticker: "REPLAY",
        signature: replay_sig,
        signer: replay_signer,
        chain_id: SOLANA_LOCALNET_CHAIN_ID,
        uri: URI,
        create_uri: URI,
    };
    let replay_tx = compile(
        &world,
        create_instructions(&world, &replay, &replay.signature),
        &[&world.creator, &replay.mint],
    );
    assert_failure(&mut world, replay_tx, "already in use");
    assert!(world.svm.get_account(&replay.mint.pubkey()).is_none());
}

/// Before the fix, anyone could call `init` first after deploy and install
/// their own fee multisig and operator. Only the upgrade authority may call it.
#[test]
fn init_requires_upgrade_authority() {
    let mut svm = LiteSVM::new().with_sigverify(true);
    let tamtry = id(TAMTRY);
    svm.add_program_from_file(tamtry, fixture("deploy/tamtry_solana.so"))
        .expect("tamtry program");
    let deployer = Keypair::new();
    let attacker = Keypair::new();
    svm.airdrop(&deployer.pubkey(), 2_000_000_000).unwrap();
    svm.airdrop(&attacker.pubkey(), 2_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &tamtry, &deployer.pubkey());
    let operator = SigningKey::from_bytes(&[7u8; 32]).verifying_key().to_bytes();

    let hijack = Transaction::new(
        &[&attacker],
        Message::new(
            &[init_instruction(&attacker.pubkey(), &attacker.pubkey(), &operator)],
            Some(&attacker.pubkey()),
        ),
        svm.latest_blockhash(),
    );
    assert!(svm.send_transaction(hijack).is_err());
    let untouched = svm
        .get_account(&pda(&tamtry, &[b"config"]))
        .map(|account| account.lamports)
        .unwrap_or(0);
    assert_eq!(untouched, 0);

    send_legacy(
        &mut svm,
        &[&deployer],
        vec![init_instruction(&deployer.pubkey(), &deployer.pubkey(), &operator)],
    );
    let config = svm
        .get_account(&pda(&tamtry, &[b"config"]))
        .expect("config");
    assert_eq!(&config.data[8..40], deployer.pubkey().as_ref());
}

fn operator_instruction(name: &str, signer: Option<&Address>, arg: Option<[u8; 32]>) -> Instruction {
    let tamtry = id(TAMTRY);
    let mut accounts = Vec::new();
    if let Some(signer) = signer {
        accounts.push(AccountMeta::new_readonly(*signer, true));
    }
    accounts.push(AccountMeta::new(pda(&tamtry, &[b"config"]), false));
    let mut data = disc(name).to_vec();
    if let Some(arg) = arg {
        data.extend_from_slice(&arg);
    }
    Instruction {
        program_id: tamtry,
        accounts,
        data,
    }
}

fn try_legacy(world: &mut World, signers: &[&Keypair], ix: Instruction) -> Result<(), String> {
    world.svm.expire_blockhash();
    let payer = signers[0].pubkey();
    let tx = Transaction::new(
        signers,
        Message::new(&[ix], Some(&payer)),
        world.svm.latest_blockhash(),
    );
    world
        .svm
        .send_transaction(tx)
        .map(|_| ())
        .map_err(|err| format!("{:?}\n{}", err.err, err.meta.logs.join("\n")))
}

fn set_now(world: &mut World, now: i64) {
    let mut clock = world.svm.get_sysvar::<Clock>();
    clock.unix_timestamp = now;
    world.svm.set_sysvar(&clock);
}

/// A leaked Solana operator key used to be valid forever. The multisig can
/// now revoke it at once, and a replacement waits 48 hours.
#[test]
fn operator_can_be_revoked_and_rotated() {
    let mut world = boot();
    let multisig = world.multisig.insecure_clone();
    let stranger = Keypair::new();
    world.svm.airdrop(&stranger.pubkey(), 1_000_000_000).unwrap();

    let err = try_legacy(
        &mut world,
        &[&stranger],
        operator_instruction("revoke_operator", Some(&stranger.pubkey()), None),
    )
    .expect_err("only the multisig may revoke");
    assert!(err.contains("ConstraintHasOne") || err.contains("2001"), "{err}");

    try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction("revoke_operator", Some(&multisig.pubkey()), None),
    )
    .expect("revoke");

    let revoked = launch_for(&world, NAME, TICKER, NOW + 600);
    let revoked_tx = compile(
        &world,
        create_instructions(&world, &revoked, &revoked.signature),
        &[&world.creator, &revoked.mint],
    );
    assert_failure(&mut world, revoked_tx, "NoOperator");

    let next = SigningKey::from_bytes(&[11u8; 32]);
    try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction(
            "rotate_operator",
            Some(&multisig.pubkey()),
            Some(next.verifying_key().to_bytes()),
        ),
    )
    .expect("rotate");
    let early = try_legacy(&mut world, &[&stranger], operator_instruction("apply_operator", None, None))
        .expect_err("apply before the delay");
    assert!(early.contains("OperatorTimelock"), "{early}");

    let later = NOW + 48 * 3_600;
    set_now(&mut world, later);
    try_legacy(&mut world, &[&stranger], operator_instruction("apply_operator", None, None))
        .expect("apply after the delay");

    // The old key no longer authorizes. The new one does.
    let stale = launch_for(&world, NAME, TICKER, later + 600);
    let stale_tx = compile(
        &world,
        create_instructions(&world, &stale, &stale.signature),
        &[&world.creator, &stale.mint],
    );
    assert_failure(&mut world, stale_tx, "BadAuthorization");
    world.operator = next;
    let fresh = launch_for(&world, NAME, TICKER, later + 600);
    let fresh_tx = compile(
        &world,
        create_instructions(&world, &fresh, &fresh.signature),
        &[&world.creator, &fresh.mint],
    );
    world.svm.send_transaction(fresh_tx).expect("new operator launches");
}

fn launch_ok_coin(world: &mut World) -> Address {
    let ok = launch_for(world, NAME, TICKER, NOW + 600);
    let tx = compile(
        world,
        create_instructions(world, &ok, &ok.signature),
        &[&world.creator, &ok.mint],
    );
    world.svm.send_transaction(tx).expect("valid create");
    ok.mint.pubkey()
}

struct HolderView {
    balance: u64,
    weight_bps: u64,
    hold_since: i64,
}

fn holder_view(world: &World, mint: &Address, owner: &Address) -> HolderView {
    let holder = pda(&id(TAMTRY), &[b"holder", mint.as_ref(), owner.as_ref()]);
    let data = world.svm.get_account(&holder).expect("holder record").data;
    let word = |at: usize| u64::from_le_bytes(data[at..at + 8].try_into().unwrap());
    HolderView {
        balance: word(72),
        weight_bps: word(80),
        hold_since: word(88) as i64,
    }
}

fn coin_balance(world: &World, owner: &Address, mint: &Address) -> u64 {
    token_amount(
        world
            .svm
            .get_account(&ata(owner, &id(TOKEN_2022), mint))
            .as_ref()
            .expect("coin account"),
    )
}

fn send_ok(world: &mut World, signers: &[&Keypair], ixs: Vec<Instruction>) {
    world.svm.expire_blockhash();
    let mut all = vec![ComputeBudgetInstruction::set_compute_unit_limit(1_400_000)];
    all.extend(ixs);
    let payer = signers[0].pubkey();
    let tx = Transaction::new(signers, Message::new(&all, Some(&payer)), world.svm.latest_blockhash());
    if let Err(err) = world.svm.send_transaction(tx) {
        panic!("{:?}\n{}", err.err, err.meta.logs.join("\n"));
    }
}

/// Byte offset of `Pool::coin_reserve` for a pool created with NAME, TICKER and URI.
fn pool_coin_reserve_offset() -> usize {
    8 + 5 * 32 + (4 + NAME.len()) + (4 + TICKER.len()) + (4 + URI.len()) + 8
}

struct PoolView {
    coin_reserve: u64,
    quote_reserve: u64,
    holder_owed: u64,
    buyback_owed: u64,
    busy: u8,
}

fn pool_view(world: &World, mint: &Address) -> PoolView {
    let pool = pda(&id(TAMTRY), &[b"pool", mint.as_ref()]);
    let data = world.svm.get_account(&pool).expect("pool").data;
    let at = pool_coin_reserve_offset();
    let word = |offset: usize| u64::from_le_bytes(data[at + offset..at + offset + 8].try_into().unwrap());
    PoolView {
        coin_reserve: word(0),
        quote_reserve: word(8),
        holder_owed: word(32),
        buyback_owed: word(40),
        busy: data[at + 96],
    }
}

fn holder_pending(world: &World, mint: &Address, owner: &Address) -> u64 {
    let holder = pda(&id(TAMTRY), &[b"holder", mint.as_ref(), owner.as_ref()]);
    let data = world.svm.get_account(&holder).expect("holder record").data;
    u64::from_le_bytes(data[112..120].try_into().unwrap())
}

fn wsol_balance(world: &World, owner: &Address) -> u64 {
    token_amount(
        world
            .svm
            .get_account(&ata(owner, &id(TOKEN), &id(WSOL)))
            .as_ref()
            .expect("wsol account"),
    )
}

/// A funded wallet with a WSOL account holding `lamports`.
fn wallet_with_wsol(world: &mut World, lamports: u64) -> Keypair {
    let wallet = Keypair::new();
    world.svm.airdrop(&wallet.pubkey(), lamports + 1_000_000_000).unwrap();
    let account = ata(&wallet.pubkey(), &id(TOKEN), &id(WSOL));
    send_ok(
        world,
        &[&wallet],
        vec![
            Instruction {
                program_id: id(ASSOCIATED_TOKEN),
                accounts: vec![
                    AccountMeta::new(wallet.pubkey(), true),
                    AccountMeta::new(account, false),
                    AccountMeta::new_readonly(wallet.pubkey(), false),
                    AccountMeta::new_readonly(id(WSOL), false),
                    AccountMeta::new_readonly(id(SYSTEM), false),
                    AccountMeta::new_readonly(id(TOKEN), false),
                ],
                data: vec![1],
            },
            system_instruction::transfer(&wallet.pubkey(), &account, lamports),
            Instruction {
                program_id: id(TOKEN),
                accounts: vec![AccountMeta::new(account, false)],
                data: vec![17],
            },
        ],
    );
    wallet
}

fn try_send(world: &mut World, signers: &[&Keypair], ixs: Vec<Instruction>) -> Result<(), String> {
    world.svm.expire_blockhash();
    let mut all = vec![ComputeBudgetInstruction::set_compute_unit_limit(1_400_000)];
    all.extend(ixs);
    let payer = signers[0].pubkey();
    let tx = Transaction::new(signers, Message::new(&all, Some(&payer)), world.svm.latest_blockhash());
    world
        .svm
        .send_transaction(tx)
        .map(|_| ())
        .map_err(|err| format!("{:?}\n{}", err.err, err.meta.logs.join("\n")))
}

/// `swap`. `buy` spends `amount_in` WSOL atoms; a sell spends coin atoms.
fn swap_ix(user: &Address, mint: &Address, buy: bool, amount_in: u64, min_out: u64) -> Instruction {
    let tamtry = id(TAMTRY);
    let token = id(TOKEN);
    let token_2022 = id(TOKEN_2022);
    let pool = pda(&tamtry, &[b"pool", mint.as_ref()]);
    let mut data = disc("swap").to_vec();
    data.push(if buy { 0 } else { 1 });
    data.extend_from_slice(&amount_in.to_le_bytes());
    data.extend_from_slice(&min_out.to_le_bytes());
    Instruction {
        program_id: tamtry,
        accounts: vec![
            AccountMeta::new(*user, true),
            AccountMeta::new(pool, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(id(WSOL), false),
            AccountMeta::new(ata(&pool, &token_2022, mint), false),
            AccountMeta::new(ata(&pool, &token, &id(WSOL)), false),
            AccountMeta::new(ata(user, &token_2022, mint), false),
            AccountMeta::new(ata(user, &token, &id(WSOL)), false),
            AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), user.as_ref()]), false),
            AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), pool.as_ref()]), false),
            AccountMeta::new_readonly(extra_metas(mint), false),
            AccountMeta::new_readonly(id(HOOK), false),
            AccountMeta::new_readonly(hook_authority(), false),
            AccountMeta::new_readonly(tamtry, false),
            AccountMeta::new_readonly(token_2022, false),
            AccountMeta::new_readonly(token, false),
            AccountMeta::new_readonly(id(ASSOCIATED_TOKEN), false),
            AccountMeta::new_readonly(id(SYSTEM), false),
            AccountMeta::new_readonly(pda(&tamtry, &[b"config"]), false),
        ],
        data,
    }
}

fn claim_holder_ix(user: &Address, mint: &Address) -> Instruction {
    let tamtry = id(TAMTRY);
    let token = id(TOKEN);
    let token_2022 = id(TOKEN_2022);
    let pool = pda(&tamtry, &[b"pool", mint.as_ref()]);
    Instruction {
        program_id: tamtry,
        accounts: vec![
            AccountMeta::new(*user, true),
            AccountMeta::new(pool, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(id(WSOL), false),
            AccountMeta::new_readonly(ata(&pool, &token_2022, mint), false),
            AccountMeta::new(ata(&pool, &token, &id(WSOL)), false),
            AccountMeta::new_readonly(ata(user, &token_2022, mint), false),
            AccountMeta::new(ata(user, &token, &id(WSOL)), false),
            AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), user.as_ref()]), false),
            AccountMeta::new_readonly(token_2022, false),
            AccountMeta::new_readonly(token, false),
            AccountMeta::new_readonly(id(ASSOCIATED_TOKEN), false),
            AccountMeta::new_readonly(id(SYSTEM), false),
        ],
        data: disc("claim_holder").to_vec(),
    }
}

fn crank_ix(cranker: &Address, mint: &Address, max_in: u64) -> Instruction {
    let tamtry = id(TAMTRY);
    let token = id(TOKEN);
    let token_2022 = id(TOKEN_2022);
    let pool = pda(&tamtry, &[b"pool", mint.as_ref()]);
    let mut data = disc("crank_buyback").to_vec();
    data.extend_from_slice(&max_in.to_le_bytes());
    data.extend_from_slice(&1u64.to_le_bytes());
    Instruction {
        program_id: tamtry,
        accounts: vec![
            AccountMeta::new_readonly(*cranker, true),
            AccountMeta::new(pool, false),
            AccountMeta::new(*mint, false),
            AccountMeta::new_readonly(id(WSOL), false),
            AccountMeta::new(ata(&pool, &token_2022, mint), false),
            AccountMeta::new(ata(&pool, &token, &id(WSOL)), false),
            AccountMeta::new_readonly(token_2022, false),
            AccountMeta::new_readonly(token, false),
        ],
        data,
    }
}

fn open_holder_ix(payer: &Address, mint: &Address, owner: &Address) -> Instruction {
    let tamtry = id(TAMTRY);
    let mut data = disc("open_holder").to_vec();
    data.extend_from_slice(owner.as_ref());
    Instruction {
        program_id: tamtry,
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(pda(&tamtry, &[b"pool", mint.as_ref()]), false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), owner.as_ref()]), false),
            AccountMeta::new_readonly(id(SYSTEM), false),
        ],
        data,
    }
}

fn create_coin_ata_ix(payer: &Address, owner: &Address, mint: &Address) -> Instruction {
    Instruction {
        program_id: id(ASSOCIATED_TOKEN),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(ata(owner, &id(TOKEN_2022), mint), false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(id(SYSTEM), false),
            AccountMeta::new_readonly(id(TOKEN_2022), false),
        ],
        data: vec![1],
    }
}

/// Accounts 5..=10 of the hook's `Execute`, as its extra-account-metas list
/// resolves them for a transfer between the two owners' associated accounts.
fn hook_extra_accounts(from_owner: &Address, to_owner: &Address, mint: &Address) -> Vec<AccountMeta> {
    let tamtry = id(TAMTRY);
    vec![
        AccountMeta::new_readonly(tamtry, false),
        AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), from_owner.as_ref()]), false),
        AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), to_owner.as_ref()]), false),
        AccountMeta::new(pda(&tamtry, &[b"pool", mint.as_ref()]), false),
        AccountMeta::new_readonly(hook_authority(), false),
        AccountMeta::new_readonly(id(SYSTEM), false),
    ]
}

/// Token-2022 `transfer_checked` between associated accounts, with the
/// accounts the hook's extra-account-metas list names.
fn coin_transfer_ix(from_owner: &Address, to_owner: &Address, mint: &Address, amount: u64) -> Instruction {
    let token_2022 = id(TOKEN_2022);
    let mut data = vec![12u8];
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(6);
    let mut accounts = vec![
        AccountMeta::new(ata(from_owner, &token_2022, mint), false),
        AccountMeta::new_readonly(*mint, false),
        AccountMeta::new(ata(to_owner, &token_2022, mint), false),
        AccountMeta::new_readonly(*from_owner, true),
        AccountMeta::new_readonly(extra_metas(mint), false),
    ];
    accounts.extend(hook_extra_accounts(from_owner, to_owner, mint));
    accounts.push(AccountMeta::new_readonly(id(HOOK), false));
    Instruction {
        program_id: token_2022,
        accounts,
        data,
    }
}

fn coin_burn_ix(owner: &Address, mint: &Address, amount: u64) -> Instruction {
    let mut data = vec![15u8];
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(6);
    Instruction {
        program_id: id(TOKEN_2022),
        accounts: vec![
            AccountMeta::new(ata(owner, &id(TOKEN_2022), mint), false),
            AccountMeta::new(*mint, false),
            AccountMeta::new_readonly(*owner, true),
        ],
        data,
    }
}

fn sync_holder_ix(mint: &Address, owner: &Address) -> Instruction {
    let tamtry = id(TAMTRY);
    let mut data = disc("sync_holder").to_vec();
    data.extend_from_slice(owner.as_ref());
    Instruction {
        program_id: tamtry,
        accounts: vec![
            AccountMeta::new(pda(&tamtry, &[b"pool", mint.as_ref()]), false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), owner.as_ref()]), false),
            AccountMeta::new_readonly(ata(owner, &id(TOKEN_2022), mint), false),
        ],
        data,
    }
}

fn assert_books_match(world: &World, mint: &Address, owner: &Address) {
    assert_eq!(
        holder_view(world, mint, owner).balance,
        coin_balance(world, owner, mint),
        "holder record and associated account differ"
    );
}

/// C1: with the hook in its own program, real buys and sells run through
/// Token-2022 and the hook (Tamtry -> Token-2022 -> hook, no re-entry). Plain
/// wallet transfers run Token-2022 -> hook -> Tamtry::hook_transfer. The
/// weighted clock (M4), burn reconciliation (L1), claims and the buyback
/// crank all work on top.
#[test]
fn swaps_transfers_burns_claims_and_crank_through_the_separate_hook() {
    let mut world = boot();
    let mint = launch_ok_coin(&mut world);
    assert_eq!(
        world.svm.get_account(&extra_metas(&mint)).expect("extra metas").owner,
        id(HOOK)
    );
    let start = pool_view(&world, &mint);

    // Buy: the swap creates the associated account and the holder record.
    let alice = wallet_with_wsol(&mut world, 2_000_000);
    send_ok(&mut world, &[&alice], vec![swap_ix(&alice.pubkey(), &mint, true, 100_000, 1)]);
    let bought = coin_balance(&world, &alice.pubkey(), &mint);
    assert!(bought > 0);
    assert_eq!(wsol_balance(&world, &alice.pubkey()), 2_000_000 - 100_000);
    let view = holder_view(&world, &mint, &alice.pubkey());
    assert_eq!(view.balance, bought);
    assert_eq!(view.hold_since, NOW);
    assert_eq!(view.weight_bps, 10_000);
    let after_buy = pool_view(&world, &mint);
    assert_eq!(after_buy.busy, 0);
    assert_eq!(after_buy.coin_reserve, start.coin_reserve - bought);
    assert!(after_buy.quote_reserve > start.quote_reserve);
    assert!(after_buy.holder_owed > 0);

    let bob = wallet_with_wsol(&mut world, 2_000_000);
    send_ok(&mut world, &[&bob], vec![swap_ix(&bob.pubkey(), &mint, true, 50_000, 1)]);
    assert_books_match(&world, &mint, &bob.pubkey());

    // A slippage floor above the output fails, and the books stay as they were.
    let err = try_send(&mut world, &[&bob], vec![swap_ix(&bob.pubkey(), &mint, true, 10_000, u64::MAX)])
        .expect_err("slippage");
    assert!(err.contains("Slippage"), "{err}");
    assert_books_match(&world, &mint, &bob.pubkey());

    // Plain wallet transfer: Token-2022 -> hook -> Tamtry::hook_transfer.
    let gift = bought / 4;
    send_ok(
        &mut world,
        &[&alice],
        vec![coin_transfer_ix(&alice.pubkey(), &bob.pubkey(), &mint, gift)],
    );
    assert_books_match(&world, &mint, &alice.pubkey());
    assert_books_match(&world, &mint, &bob.pubkey());
    assert_eq!(holder_view(&world, &mint, &alice.pubkey()).hold_since, NOW);
    assert_eq!(pool_view(&world, &mint).busy, 0);

    // A recipient with no holder record must open one first: the transfer
    // authority is not a signer inside the hook, so it cannot pay the rent.
    let carol = Keypair::new();
    world.svm.airdrop(&carol.pubkey(), 1_000_000_000).unwrap();
    send_ok(
        &mut world,
        &[&alice],
        vec![create_coin_ata_ix(&alice.pubkey(), &carol.pubkey(), &mint)],
    );
    let err = try_send(
        &mut world,
        &[&alice],
        vec![coin_transfer_ix(&alice.pubkey(), &carol.pubkey(), &mint, 1_000)],
    )
    .expect_err("no holder record");
    assert!(err.contains("HolderRent"), "{err}");
    send_ok(
        &mut world,
        &[&alice],
        vec![
            open_holder_ix(&alice.pubkey(), &mint, &carol.pubkey()),
            coin_transfer_ix(&alice.pubkey(), &carol.pubkey(), &mint, 1_000),
        ],
    );
    assert_books_match(&world, &mint, &carol.pubkey());

    // M4: 31 days later, 1-atom transfers do not reset Alice's clock.
    let later = NOW + 31 * 86_400;
    set_now(&mut world, later);
    for _ in 0..3 {
        send_ok(
            &mut world,
            &[&bob],
            vec![coin_transfer_ix(&bob.pubkey(), &alice.pubkey(), &mint, 1)],
        );
    }
    let view = holder_view(&world, &mint, &alice.pubkey());
    assert_eq!(view.hold_since, NOW);
    assert_eq!(view.weight_bps, 20_000);
    assert_books_match(&world, &mint, &alice.pubkey());

    // L1: a direct burn skips the hook. Anyone can reconcile the record.
    let held = coin_balance(&world, &alice.pubkey(), &mint);
    send_ok(&mut world, &[&alice], vec![coin_burn_ix(&alice.pubkey(), &mint, held / 10)]);
    assert_eq!(holder_view(&world, &mint, &alice.pubkey()).balance, held);
    send_ok(&mut world, &[&bob], vec![sync_holder_ix(&mint, &alice.pubkey())]);
    assert_books_match(&world, &mint, &alice.pubkey());
    assert_eq!(holder_view(&world, &mint, &alice.pubkey()).hold_since, NOW);

    // Burn again, then sell: the swap reconciles the stale record first.
    send_ok(&mut world, &[&alice], vec![coin_burn_ix(&alice.pubkey(), &mint, 7)]);
    let coins = coin_balance(&world, &alice.pubkey(), &mint);
    let wsol_before = wsol_balance(&world, &alice.pubkey());
    let before_sell = pool_view(&world, &mint);
    send_ok(
        &mut world,
        &[&alice],
        vec![swap_ix(&alice.pubkey(), &mint, false, coins / 2, 1)],
    );
    assert_eq!(coin_balance(&world, &alice.pubkey(), &mint), coins - coins / 2);
    assert_books_match(&world, &mint, &alice.pubkey());
    assert!(wsol_balance(&world, &alice.pubkey()) > wsol_before);
    let after_sell = pool_view(&world, &mint);
    assert_eq!(after_sell.coin_reserve, before_sell.coin_reserve + coins / 2);
    assert_eq!(after_sell.busy, 0);
    // Selling is a decrease: it never moves the clock.
    assert_eq!(holder_view(&world, &mint, &alice.pubkey()).hold_since, NOW);

    // Holder rewards from the fees can be claimed.
    let pending_before = holder_pending(&world, &mint, &alice.pubkey());
    let wsol_before = wsol_balance(&world, &alice.pubkey());
    send_ok(&mut world, &[&alice], vec![claim_holder_ix(&alice.pubkey(), &mint)]);
    let paid = wsol_balance(&world, &alice.pubkey()) - wsol_before;
    assert!(paid > 0, "pending before claim was {pending_before}");
    assert_eq!(holder_pending(&world, &mint, &alice.pubkey()), 0);

    // Buyback crank: spends the buyback chest and burns the coins it buys.
    let before_crank = pool_view(&world, &mint);
    assert!(before_crank.buyback_owed > 0);
    let cranker = Keypair::new();
    world.svm.airdrop(&cranker.pubkey(), 1_000_000_000).unwrap();
    send_ok(&mut world, &[&cranker], vec![crank_ix(&cranker.pubkey(), &mint, u64::MAX)]);
    let after_crank = pool_view(&world, &mint);
    assert!(after_crank.buyback_owed < before_crank.buyback_owed);
    assert!(after_crank.coin_reserve < before_crank.coin_reserve);
    let err = try_send(&mut world, &[&cranker], vec![crank_ix(&cranker.pubkey(), &mint, u64::MAX)])
        .expect_err("second crank inside 600 s");
    assert!(err.contains("CrankTooSoon"), "{err}");

    // Every record still mirrors its account after all of the above.
    for owner in [alice.pubkey(), bob.pubkey(), carol.pubkey()] {
        assert_books_match(&world, &mint, &owner);
    }
}

fn execute_data(amount: u64) -> Vec<u8> {
    let hash = Sha256::digest(b"spl-transfer-hook-interface:execute");
    let mut data = hash[..8].to_vec();
    data.extend_from_slice(&amount.to_le_bytes());
    data
}

fn hook_execute_ix(from_owner: &Address, to_owner: &Address, mint: &Address, amount: u64) -> Instruction {
    let token_2022 = id(TOKEN_2022);
    let mut accounts = vec![
        AccountMeta::new_readonly(ata(from_owner, &token_2022, mint), false),
        AccountMeta::new_readonly(*mint, false),
        AccountMeta::new_readonly(ata(to_owner, &token_2022, mint), false),
        AccountMeta::new_readonly(*from_owner, false),
        AccountMeta::new_readonly(extra_metas(mint), false),
    ];
    accounts.extend(hook_extra_accounts(from_owner, to_owner, mint));
    Instruction {
        program_id: id(HOOK),
        accounts,
        data: execute_data(amount),
    }
}

fn hook_transfer_ix(signer: &Address, from_owner: &Address, to_owner: &Address, mint: &Address, amount: u64, signs: bool) -> Instruction {
    let tamtry = id(TAMTRY);
    let token_2022 = id(TOKEN_2022);
    let mut data = disc("hook_transfer").to_vec();
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: tamtry,
        accounts: vec![
            AccountMeta::new_readonly(*signer, signs),
            AccountMeta::new_readonly(ata(from_owner, &token_2022, mint), false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(ata(to_owner, &token_2022, mint), false),
            AccountMeta::new_readonly(*from_owner, false),
            AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), from_owner.as_ref()]), false),
            AccountMeta::new(pda(&tamtry, &[b"holder", mint.as_ref(), to_owner.as_ref()]), false),
            AccountMeta::new(pda(&tamtry, &[b"pool", mint.as_ref()]), false),
            AccountMeta::new_readonly(id(SYSTEM), false),
        ],
        data,
    }
}

fn snapshot(world: &World, mint: &Address, owners: &[Address]) -> Vec<Vec<u8>> {
    let tamtry = id(TAMTRY);
    let mut out = vec![world.svm.get_account(&pda(&tamtry, &[b"pool", mint.as_ref()])).unwrap().data];
    for owner in owners {
        out.push(
            world
                .svm
                .get_account(&pda(&tamtry, &[b"holder", mint.as_ref(), owner.as_ref()]))
                .unwrap()
                .data,
        );
    }
    out
}

/// Nobody but Token-2022, mid-transfer, can drive the holder books: not a
/// direct `Execute` on the hook, not one through another program, not a
/// direct or forged `hook_transfer`, and not a forged extra-metas list.
#[test]
fn hook_refuses_direct_and_spoofed_calls() {
    let mut world = boot();
    let mint = launch_ok_coin(&mut world);
    let alice = wallet_with_wsol(&mut world, 2_000_000);
    send_ok(&mut world, &[&alice], vec![swap_ix(&alice.pubkey(), &mint, true, 100_000, 1)]);
    let mallory = wallet_with_wsol(&mut world, 2_000_000);
    send_ok(&mut world, &[&mallory], vec![swap_ix(&mallory.pubkey(), &mint, true, 1_000, 1)]);
    let owners = [alice.pubkey(), mallory.pubkey()];
    let before = snapshot(&world, &mint, &owners);
    let big = coin_balance(&world, &alice.pubkey(), &mint);

    // 1. Execute called directly: the token accounts are not mid-transfer.
    let err = try_send(
        &mut world,
        &[&mallory],
        vec![hook_execute_ix(&alice.pubkey(), &mallory.pubkey(), &mint, big)],
    )
    .expect_err("direct execute");
    assert!(err.contains("NotTransferring"), "{err}");

    // 2. The same, through another program.
    let mut probe_accounts = vec![AccountMeta::new_readonly(id(HOOK), false)];
    let direct = hook_execute_ix(&alice.pubkey(), &mallory.pubkey(), &mint, big);
    probe_accounts.extend(direct.accounts.clone());
    let probe = world.probe;
    let err = try_send(
        &mut world,
        &[&mallory],
        vec![Instruction {
            program_id: probe,
            accounts: probe_accounts,
            data: direct.data,
        }],
    )
    .expect_err("execute through a CPI");
    assert!(err.contains("NotTransferring"), "{err}");

    // 3. hook_transfer called directly with a forged signer.
    let err = try_send(
        &mut world,
        &[&mallory],
        vec![hook_transfer_ix(&mallory.pubkey(), &alice.pubkey(), &mallory.pubkey(), &mint, big, true)],
    )
    .expect_err("forged hook authority");
    assert!(err.contains("BadHookAccounts") || err.contains("ConstraintAddress"), "{err}");

    // 4. hook_transfer naming the real hook PDA, which nobody else can sign for.
    let err = try_send(
        &mut world,
        &[&mallory],
        vec![hook_transfer_ix(&hook_authority(), &alice.pubkey(), &mallory.pubkey(), &mint, big, false)],
    )
    .expect_err("unsigned hook authority");
    assert!(err.contains("AccountNotSigner") || err.contains("3010"), "{err}");

    // 5. Only Tamtry's create_coin can write an extra-metas list.
    let fake_mint = Keypair::new();
    let err = try_send(
        &mut world,
        &[&mallory],
        vec![Instruction {
            program_id: id(HOOK),
            accounts: vec![
                AccountMeta::new_readonly(mallory.pubkey(), true),
                AccountMeta::new(mallory.pubkey(), true),
                AccountMeta::new_readonly(fake_mint.pubkey(), false),
                AccountMeta::new(extra_metas(&fake_mint.pubkey()), false),
                AccountMeta::new_readonly(id(SYSTEM), false),
            ],
            data: disc("initialize_extra_account_metas").to_vec(),
        }],
    )
    .expect_err("init by a stranger");
    assert!(err.contains("NotTamtry"), "{err}");

    // 6. A transfer that leaves out the hook's accounts cannot run at all.
    let token_2022 = id(TOKEN_2022);
    let mut data = vec![12u8];
    data.extend_from_slice(&1u64.to_le_bytes());
    data.push(6);
    let bare = Instruction {
        program_id: token_2022,
        accounts: vec![
            AccountMeta::new(ata(&mallory.pubkey(), &token_2022, &mint), false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new(ata(&alice.pubkey(), &token_2022, &mint), false),
            AccountMeta::new_readonly(mallory.pubkey(), true),
        ],
        data,
    };
    assert!(try_send(&mut world, &[&mallory], vec![bare]).is_err());

    // 7. A transfer that swaps in someone else's holder record cannot resolve
    //    the list, so Token-2022 refuses it before the hook runs.
    let mut wrong = coin_transfer_ix(&mallory.pubkey(), &alice.pubkey(), &mint, 1);
    let stranger = Keypair::new().pubkey();
    wrong.accounts[7] = AccountMeta::new(
        pda(&id(TAMTRY), &[b"holder", mint.as_ref(), stranger.as_ref()]),
        false,
    );
    assert!(try_send(&mut world, &[&mallory], vec![wrong]).is_err());

    assert_eq!(snapshot(&world, &mint, &owners), before, "a refused call changed the books");
    assert_books_match(&world, &mint, &alice.pubkey());
    assert_books_match(&world, &mint, &mallory.pubkey());
}

fn config_flags(world: &World) -> (u8, u8) {
    let data = world
        .svm
        .get_account(&pda(&id(TAMTRY), &[b"config"]))
        .expect("config")
        .data;
    // discriminator + multisig + operator + bump + pending operator + effective time
    let paused_at = 8 + 32 + 32 + 1 + 32 + 8;
    assert!(data.len() > paused_at + 1, "config len {}", data.len());
    (data[paused_at], data[paused_at + 1])
}

/// The fee multisig can stop launches, buys, and sells, then resume them.
/// A stranger cannot. Renouncing while unpaused removes the switch forever.
/// A wallet transfer still runs through the hook while trading is paused.
#[test]
fn pause_blocks_launch_buy_and_sell_until_unpause_or_renounce() {
    let mut world = boot();
    let multisig = world.multisig.insecure_clone();
    let stranger = Keypair::new();
    world.svm.airdrop(&stranger.pubkey(), 1_000_000_000).unwrap();
    assert_eq!(config_flags(&world), (0, 0));

    let mint = launch_ok_coin(&mut world);
    let alice = wallet_with_wsol(&mut world, 2_000_000);
    send_ok(
        &mut world,
        &[&alice],
        vec![swap_ix(&alice.pubkey(), &mint, true, 100_000, 1)],
    );
    let bought = coin_balance(&world, &alice.pubkey(), &mint);
    assert!(bought > 1);
    let quote_after_buy = wsol_balance(&world, &alice.pubkey());

    let denied = try_legacy(
        &mut world,
        &[&stranger],
        operator_instruction("pause", Some(&stranger.pubkey()), None),
    )
    .expect_err("only the multisig may pause");
    assert!(denied.contains("ConstraintHasOne") || denied.contains("2001"), "{denied}");
    assert_eq!(config_flags(&world), (0, 0));

    try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction("pause", Some(&multisig.pubkey()), None),
    )
    .expect("pause");
    assert_eq!(config_flags(&world), (1, 0));
    let again = try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction("pause", Some(&multisig.pubkey()), None),
    )
    .expect_err("already paused");
    assert!(again.contains("AlreadyPaused"), "{again}");

    let blocked = launch_for(&world, "cat", "CAT", NOW + 600);
    let blocked_tx = compile(
        &world,
        create_instructions(&world, &blocked, &blocked.signature),
        &[&world.creator, &blocked.mint],
    );
    assert_failure(&mut world, blocked_tx, "Error Code: Paused");
    assert!(world.svm.get_account(&blocked.mint.pubkey()).is_none());

    let buy_err = try_send(
        &mut world,
        &[&alice],
        vec![swap_ix(&alice.pubkey(), &mint, true, 50_000, 1)],
    )
    .expect_err("paused buy");
    assert!(buy_err.contains("Error Code: Paused"), "{buy_err}");
    let sell_err = try_send(
        &mut world,
        &[&alice],
        vec![swap_ix(&alice.pubkey(), &mint, false, bought / 2, 1)],
    )
    .expect_err("paused sell");
    assert!(sell_err.contains("Error Code: Paused"), "{sell_err}");
    assert_eq!(coin_balance(&world, &alice.pubkey(), &mint), bought);
    assert_eq!(wsol_balance(&world, &alice.pubkey()), quote_after_buy);

    let bob = Keypair::new();
    world.svm.airdrop(&bob.pubkey(), 1_000_000_000).unwrap();
    let gift = bought / 4;
    send_ok(
        &mut world,
        &[&alice],
        vec![
            create_coin_ata_ix(&alice.pubkey(), &bob.pubkey(), &mint),
            open_holder_ix(&alice.pubkey(), &mint, &bob.pubkey()),
            coin_transfer_ix(&alice.pubkey(), &bob.pubkey(), &mint, gift),
        ],
    );
    assert_eq!(coin_balance(&world, &bob.pubkey(), &mint), gift);
    assert_books_match(&world, &mint, &bob.pubkey());

    let unpause_denied = try_legacy(
        &mut world,
        &[&stranger],
        operator_instruction("unpause", Some(&stranger.pubkey()), None),
    )
    .expect_err("only the multisig may unpause");
    assert!(
        unpause_denied.contains("ConstraintHasOne") || unpause_denied.contains("2001"),
        "{unpause_denied}"
    );
    let renounce_denied = try_legacy(
        &mut world,
        &[&stranger],
        operator_instruction("renounce_pause", Some(&stranger.pubkey()), None),
    )
    .expect_err("only the multisig may renounce");
    assert!(
        renounce_denied.contains("ConstraintHasOne") || renounce_denied.contains("2001"),
        "{renounce_denied}"
    );
    let stuck = try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction("renounce_pause", Some(&multisig.pubkey()), None),
    )
    .expect_err("cannot renounce while paused");
    assert!(stuck.contains("Error Code: Paused"), "{stuck}");
    assert_eq!(config_flags(&world), (1, 0));

    try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction("unpause", Some(&multisig.pubkey()), None),
    )
    .expect("unpause");
    assert_eq!(config_flags(&world), (0, 0));
    let idle = try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction("unpause", Some(&multisig.pubkey()), None),
    )
    .expect_err("not paused");
    assert!(idle.contains("NotPaused"), "{idle}");

    let resumed = compile(
        &world,
        create_instructions(&world, &blocked, &blocked.signature),
        &[&world.creator, &blocked.mint],
    );
    world.svm.send_transaction(resumed).expect("launch after unpause");

    send_ok(
        &mut world,
        &[&alice],
        vec![swap_ix(&alice.pubkey(), &mint, true, 50_000, 1)],
    );
    let after_buy = coin_balance(&world, &alice.pubkey(), &mint);
    assert!(after_buy > bought - gift);
    let sell_in = after_buy / 5;
    send_ok(
        &mut world,
        &[&alice],
        vec![swap_ix(&alice.pubkey(), &mint, false, sell_in, 1)],
    );
    assert_eq!(coin_balance(&world, &alice.pubkey(), &mint), after_buy - sell_in);

    try_legacy(
        &mut world,
        &[&multisig],
        operator_instruction("renounce_pause", Some(&multisig.pubkey()), None),
    )
    .expect("renounce");
    assert_eq!(config_flags(&world), (0, 1));
    for name in ["pause", "unpause", "renounce_pause"] {
        let err = try_legacy(
            &mut world,
            &[&multisig],
            operator_instruction(name, Some(&multisig.pubkey()), None),
        )
        .expect_err("renounced");
        assert!(err.contains("PauseRenounced"), "{name}: {err}");
    }
    send_ok(
        &mut world,
        &[&alice],
        vec![swap_ix(&alice.pubkey(), &mint, true, 10_000, 1)],
    );
}
