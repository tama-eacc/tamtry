//! Turns a parsed command into a read, or into one signed transaction.
//! `--dry-run` simulates and does not call send.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use solana_hash::Hash;
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_message::Message;
use solana_signer::Signer;
use solana_transaction::Transaction;

use crate::{
    decode_config, decode_quote, is_mainnet_genesis, Action, AdminInstruction, AdminParties,
    BuildError, BuiltInstruction, Cluster, ClusterError, ConfigView, LoadedKeys, Parsed, QuoteView,
    SendMode, WriteCommand,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub ok: bool,
    pub sent: bool,
    pub text: String,
    pub instruction: Option<Instruction>,
}

#[derive(Debug)]
pub enum RunError {
    Mainnet,
    Keys,
    Build(BuildError),
    Cluster(ClusterError),
    Blockhash,
    Encode,
    Account(&'static str),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mainnet => write!(
                f,
                "refusing a mainnet RPC. Pass --allow-mainnet to use mainnet-beta"
            ),
            Self::Keys => write!(f, "a write command needs a keypair"),
            Self::Build(err) => write!(f, "{err}"),
            Self::Cluster(err) => write!(f, "{err}"),
            Self::Blockhash => write!(f, "RPC blockhash was not usable"),
            Self::Encode => write!(f, "could not encode the transaction"),
            Self::Account(what) => write!(f, "could not read the {what} account"),
        }
    }
}

impl std::error::Error for RunError {}

pub fn execute(
    request: &Parsed,
    keys: Option<&LoadedKeys>,
    cluster: &dyn Cluster,
) -> Result<Report, RunError> {
    let genesis = cluster.genesis_hash().map_err(RunError::Cluster)?;
    if is_mainnet_genesis(&genesis) && !request.allow_mainnet {
        return Err(RunError::Mainnet);
    }
    match &request.action {
        Action::Status { mint } => status(request, *mint, cluster),
        Action::Write { command, mode, .. } => {
            let keys = keys.ok_or(RunError::Keys)?;
            write_command(request, keys, command, mode, cluster)
        }
    }
}

fn status(
    request: &Parsed,
    mint: Option<solana_address::Address>,
    cluster: &dyn Cluster,
) -> Result<Report, RunError> {
    let config = crate::config_address(&request.program_id);
    let raw = cluster
        .account_data(&config.to_string())
        .map_err(RunError::Cluster)?;
    let mut text = String::new();
    push(&mut text, "command", "status");
    push(&mut text, "program_id", &request.program_id.to_string());
    push(&mut text, "config", &config.to_string());
    match raw {
        None => {
            push(&mut text, "initialized", "no");
            push(&mut text, "authority", "none");
            push(&mut text, "operator", "none");
            push(&mut text, "pending_operator", "none");
            push(&mut text, "pending_operator_at", "none");
            push(&mut text, "paused", "none");
            push(&mut text, "pause_renounced", "none");
        }
        Some(bytes) => {
            let view = decode_config(&bytes).map_err(|_| RunError::Account("config"))?;
            push_config(&mut text, &view);
        }
    }
    match mint {
        None => push(&mut text, "quote", "not_requested"),
        Some(mint) => {
            let quote = crate::quote_address(&request.program_id, &mint);
            push(&mut text, "quote", &quote.to_string());
            let raw = cluster
                .account_data(&quote.to_string())
                .map_err(RunError::Cluster)?;
            match raw {
                None => push(&mut text, "quote_initialized", "no"),
                Some(bytes) => {
                    let view = decode_quote(&bytes).map_err(|_| RunError::Account("quote"))?;
                    push_quote(&mut text, &view);
                }
            }
        }
    }
    Ok(Report {
        ok: true,
        sent: false,
        text,
        instruction: None,
    })
}

fn push_config(text: &mut String, view: &ConfigView) {
    push(text, "initialized", "yes");
    push(text, "authority", &view.authority.to_string());
    push(text, "operator", &view.operator.to_string());
    push(text, "pending_operator", &view.pending_operator.to_string());
    push(
        text,
        "pending_operator_at",
        &view.pending_operator_at.to_string(),
    );
    push(text, "paused", bool_word(view.paused));
    push(text, "pause_renounced", bool_word(view.pause_renounced));
    push(text, "bump", &view.bump.to_string());
}

fn push_quote(text: &mut String, view: &QuoteView) {
    push(text, "quote_initialized", "yes");
    push(text, "quote_mint", &view.mint.to_string());
    push(text, "quote_min_deposit", &view.min_deposit.to_string());
    push(text, "quote_enabled", bool_word(view.enabled));
    push(text, "quote_bump", &view.bump.to_string());
}

fn write_command(
    request: &Parsed,
    keys: &LoadedKeys,
    command: &WriteCommand,
    mode: &SendMode,
    cluster: &dyn Cluster,
) -> Result<Report, RunError> {
    let fee_payer = keys.fee_payer().pubkey();
    let upgrade = keys.upgrade_authority().map(Signer::pubkey);
    let ix = to_admin(command);
    let built = crate::build_admin_instruction(
        &request.program_id,
        AdminParties {
            fee_payer: &fee_payer,
            upgrade_authority: upgrade.as_ref(),
        },
        &ix,
    )
    .map_err(RunError::Build)?;
    let blockhash = cluster.latest_blockhash().map_err(RunError::Cluster)?;
    let hash: Hash = blockhash.parse().map_err(|_| RunError::Blockhash)?;
    let tx = sign(&built.instruction, keys, hash)?;
    let encoded = encode_transaction(&tx)?;
    let mut text = String::new();
    push(&mut text, "command", command.name());
    push(&mut text, "program_id", &request.program_id.to_string());
    push(
        &mut text,
        "dry_run",
        bool_word(matches!(mode, SendMode::DryRun)),
    );
    push(&mut text, "sent", "false");
    push(&mut text, "instruction", built.name);
    push(&mut text, "data_hex", &hex(&built.instruction.data));
    push_accounts(&mut text, &built);
    push(&mut text, "fee_payer", &fee_payer.to_string());
    push(&mut text, "signers", &signer_line(keys));
    push(&mut text, "transaction_base64", &encoded);
    if matches!(mode, SendMode::DryRun) {
        text.push_str(
            "note: the transaction is signed locally and was not sent. Anyone who copies it can submit it until the blockhash expires.\n",
        );
    }

    let (ok, sent) = match mode {
        SendMode::DryRun => {
            let sim = cluster.simulate(&encoded).map_err(RunError::Cluster)?;
            if sim.ok {
                push(&mut text, "simulation", "ok");
                (true, false)
            } else {
                push(&mut text, "simulation", "error");
                if let Some(err) = sim.err {
                    push(&mut text, "simulation_err", &one_line(&err));
                }
                for log in sim.logs {
                    text.push_str("log: ");
                    text.push_str(&one_line(&log));
                    text.push('\n');
                }
                (false, false)
            }
        }
        SendMode::Send => {
            match cluster.send(&encoded) {
                Ok(signature) => {
                    // Replace the placeholder. The line is still present once.
                    replace_sent(&mut text);
                    push(&mut text, "signature", &signature);
                    (true, true)
                }
                Err(err) => {
                    push(&mut text, "send", "error");
                    push(&mut text, "send_err", &one_line(&err.to_string()));
                    (false, false)
                }
            }
        }
    };
    Ok(Report {
        ok,
        sent,
        text,
        instruction: Some(built.instruction),
    })
}

fn to_admin(command: &WriteCommand) -> AdminInstruction {
    match command {
        WriteCommand::Init { operator } => AdminInstruction::Init {
            operator: *operator,
        },
        WriteCommand::SetQuote {
            mint,
            min_deposit,
            enabled,
        } => AdminInstruction::SetQuote {
            mint: *mint,
            min_deposit: *min_deposit,
            enabled: *enabled,
        },
        WriteCommand::Pause => AdminInstruction::Pause,
        WriteCommand::Unpause => AdminInstruction::Unpause,
        WriteCommand::RenouncePause => AdminInstruction::RenouncePause,
        WriteCommand::RevokeOperator => AdminInstruction::RevokeOperator,
        WriteCommand::RotateOperator { new_operator } => AdminInstruction::RotateOperator {
            new_operator: *new_operator,
        },
        WriteCommand::ApplyOperator => AdminInstruction::ApplyOperator,
    }
}

fn sign(ix: &Instruction, keys: &LoadedKeys, blockhash: Hash) -> Result<Transaction, RunError> {
    let payer = keys.fee_payer().pubkey();
    let message = Message::new_with_blockhash(std::slice::from_ref(ix), Some(&payer), &blockhash);
    // The signed bytes are the bincode form of the message. That is the
    // encoding `sendTransaction` accepts as base64.
    let message_bytes = bincode::serialize(&message).map_err(|_| RunError::Encode)?;
    let needed = usize::from(message.header.num_required_signatures);
    let mut signatures = Vec::with_capacity(needed);
    for account in message.account_keys.iter().take(needed) {
        let signer = signer_for(keys, account).ok_or(RunError::Keys)?;
        signatures.push(signer.sign_message(&message_bytes));
    }
    Ok(Transaction {
        signatures,
        message,
    })
}

fn signer_for<'a>(keys: &'a LoadedKeys, account: &solana_address::Address) -> Option<&'a Keypair> {
    if &keys.fee_payer().pubkey() == account {
        return Some(keys.fee_payer());
    }
    keys.upgrade_authority()
        .filter(|authority| &authority.pubkey() == account)
}

fn encode_transaction(tx: &Transaction) -> Result<String, RunError> {
    let bytes = bincode::serialize(tx).map_err(|_| RunError::Encode)?;
    Ok(STANDARD.encode(bytes))
}

fn signer_line(keys: &LoadedKeys) -> String {
    let payer = keys.fee_payer().pubkey().to_string();
    match keys.upgrade_authority() {
        Some(authority) if authority.pubkey() != keys.fee_payer().pubkey() => {
            format!("{payer}, {}", authority.pubkey())
        }
        _ => payer,
    }
}

fn push_accounts(text: &mut String, built: &BuiltInstruction) {
    for (index, (role, meta)) in built
        .roles
        .iter()
        .zip(&built.instruction.accounts)
        .enumerate()
    {
        text.push_str(&format!(
            "account: {index} {role} signer={} writable={} {}\n",
            meta.is_signer, meta.is_writable, meta.pubkey
        ));
    }
}

fn replace_sent(text: &mut String) {
    *text = text.replace("sent: false\n", "sent: true\n");
}

fn push(text: &mut String, key: &str, value: &str) {
    text.push_str(key);
    text.push_str(": ");
    text.push_str(value);
    text.push('\n');
}

fn bool_word(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

fn one_line(value: &str) -> String {
    value.replace(['\n', '\r'], " ")
}

fn hex(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 2);
    for byte in data {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_args, Action, SendMode, Simulation, WriteCommand};
    use solana_keypair::Keypair;
    use std::collections::BTreeMap;

    const DEVNET_GENESIS: &str = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG";
    const BLOCKHASH: &str = "11111111111111111111111111111111";

    struct Fake {
        genesis: String,
        accounts: BTreeMap<String, Option<Vec<u8>>>,
        sim_ok: bool,
        send_ok: bool,
        genesis_calls: std::cell::Cell<u32>,
        blockhash_calls: std::cell::Cell<u32>,
        simulate_calls: std::cell::Cell<u32>,
        send_calls: std::cell::Cell<u32>,
        account_calls: std::cell::Cell<u32>,
    }

    impl Fake {
        fn devnet() -> Self {
            Self {
                genesis: DEVNET_GENESIS.to_string(),
                accounts: BTreeMap::new(),
                sim_ok: true,
                send_ok: true,
                genesis_calls: std::cell::Cell::new(0),
                blockhash_calls: std::cell::Cell::new(0),
                simulate_calls: std::cell::Cell::new(0),
                send_calls: std::cell::Cell::new(0),
                account_calls: std::cell::Cell::new(0),
            }
        }
    }

    impl Cluster for Fake {
        fn genesis_hash(&self) -> Result<String, ClusterError> {
            self.genesis_calls.set(self.genesis_calls.get() + 1);
            Ok(self.genesis.clone())
        }
        fn latest_blockhash(&self) -> Result<String, ClusterError> {
            self.blockhash_calls.set(self.blockhash_calls.get() + 1);
            Ok(BLOCKHASH.to_string())
        }
        fn account_data(&self, address: &str) -> Result<Option<Vec<u8>>, ClusterError> {
            self.account_calls.set(self.account_calls.get() + 1);
            Ok(self.accounts.get(address).cloned().unwrap_or(None))
        }
        fn simulate(&self, _transaction_base64: &str) -> Result<Simulation, ClusterError> {
            self.simulate_calls.set(self.simulate_calls.get() + 1);
            Ok(Simulation {
                ok: self.sim_ok,
                err: if self.sim_ok {
                    None
                } else {
                    Some("InstructionError".into())
                },
                logs: if self.sim_ok {
                    Vec::new()
                } else {
                    vec!["Program log: refused".into()]
                },
            })
        }
        fn send(&self, _transaction_base64: &str) -> Result<String, ClusterError> {
            self.send_calls.set(self.send_calls.get() + 1);
            if self.send_ok {
                Ok("sig".into())
            } else {
                Err(ClusterError::Response)
            }
        }
    }

    fn program() -> solana_address::Address {
        "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq"
            .parse()
            .unwrap()
    }

    fn parsed(args: &[&str]) -> Parsed {
        let mut all = vec![
            "--rpc-url",
            "https://api.devnet.solana.com",
            "--program-id",
            "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq",
        ];
        all.extend_from_slice(args);
        parse_args(all).unwrap()
    }

    fn assert_dry_run(label: &str, args: &[&str], keys: &LoadedKeys) {
        let request = parsed(args);
        let fake = Fake::devnet();
        let report = execute(&request, Some(keys), &fake).unwrap();
        assert!(report.ok, "{label}: {}", report.text);
        assert!(!report.sent, "{label}");
        assert_eq!(fake.send_calls.get(), 0, "{label}");
        assert_eq!(fake.simulate_calls.get(), 1, "{label}");
        assert!(report.text.contains("sent: false"), "{label}");
        assert!(report.text.contains("simulation: ok"), "{label}");
        assert!(report.text.contains("transaction_base64: "), "{label}");
        let built = report.instruction.expect(label);
        let Action::Write { command, mode, .. } = &request.action else {
            panic!("{label}");
        };
        assert_eq!(*mode, SendMode::DryRun);
        let fee_payer = keys.fee_payer().pubkey();
        let upgrade = keys.upgrade_authority().map(Signer::pubkey);
        let expected = crate::build_admin_instruction(
            &program(),
            AdminParties {
                fee_payer: &fee_payer,
                upgrade_authority: upgrade.as_ref(),
            },
            &to_admin(command),
        )
        .unwrap();
        assert_eq!(built, expected.instruction, "{label}");
        for role in &expected.roles {
            assert!(report.text.contains(role), "{label} missing {role}");
        }
        let wire = transaction_bytes(&report.text);
        let distinct_upgrade = keys.upgrade_authority().is_some_and(|authority| {
            authority.pubkey() != keys.fee_payer().pubkey()
                && matches!(command, WriteCommand::Init { .. })
        });
        assert_eq!(
            wire[0],
            u8::from(distinct_upgrade) + 1,
            "{label} signature count"
        );
        assert!(
            wire.windows(expected.instruction.data.len())
                .any(|window| window == expected.instruction.data),
            "{label} wire bytes are missing the instruction"
        );
    }

    fn transaction_bytes(text: &str) -> Vec<u8> {
        let line = text
            .lines()
            .find(|line| line.starts_with("transaction_base64: "))
            .expect("transaction");
        base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            line.trim_start_matches("transaction_base64: "),
        )
        .expect("base64")
    }

    #[test]
    fn dry_run_builds_every_admin_instruction_and_does_not_send() {
        let payer = Keypair::new();
        let authority = Keypair::new();
        let operator = Keypair::new().pubkey().to_string();
        let mint = Keypair::new().pubkey().to_string();
        let same = LoadedKeys::from_keypairs(payer.insecure_clone(), None);
        let both = LoadedKeys::from_keypairs(payer.insecure_clone(), Some(authority));
        let key = "/tmp/unused.json";
        assert_dry_run(
            "init",
            &[
                "--keypair",
                key,
                "--upgrade-authority",
                key,
                "--operator",
                &operator,
                "--dry-run",
                "init",
            ],
            &both,
        );
        assert_dry_run(
            "set-quote",
            &[
                "--keypair",
                key,
                "--mint",
                &mint,
                "--min-deposit",
                "1000000",
                "--enabled",
                "true",
                "--dry-run",
                "set-quote",
            ],
            &same,
        );
        for command in ["pause", "unpause", "renounce-pause", "revoke-operator"] {
            assert_dry_run(command, &["--keypair", key, "--dry-run", command], &same);
        }
        assert_dry_run(
            "rotate",
            &[
                "--keypair",
                key,
                "--new-operator",
                &operator,
                "--dry-run",
                "rotate-operator",
            ],
            &same,
        );
        assert_dry_run(
            "apply",
            &["--keypair", key, "--dry-run", "apply-operator"],
            &same,
        );
    }

    #[test]
    fn send_submits_once_and_a_failed_simulation_is_not_a_send() {
        let keys = LoadedKeys::from_keypairs(Keypair::new(), None);
        let request = parsed(&["--keypair", "/tmp/unused.json", "--send", "pause"]);
        let fake = Fake::devnet();
        let report = execute(&request, Some(&keys), &fake).unwrap();
        assert!(report.ok && report.sent);
        assert_eq!(fake.send_calls.get(), 1);
        assert_eq!(fake.simulate_calls.get(), 0);
        assert!(report.text.contains("sent: true"));
        assert!(report.text.contains("signature: sig"));
        assert!(matches!(
            request.action,
            Action::Write {
                command: WriteCommand::Pause,
                mode: SendMode::Send,
                ..
            }
        ));

        let request = parsed(&["--keypair", "/tmp/unused.json", "--dry-run", "pause"]);
        let mut fake = Fake::devnet();
        fake.sim_ok = false;
        let report = execute(&request, Some(&keys), &fake).unwrap();
        assert!(!report.ok);
        assert!(!report.sent);
        assert_eq!(fake.send_calls.get(), 0);
        assert!(report.text.contains("simulation: error"));
        assert!(report.text.contains("transaction_base64: "));
    }

    #[test]
    fn mainnet_genesis_is_refused_without_the_flag_even_when_the_url_looks_private() {
        let request = parsed(&["status"]);
        let mut fake = Fake::devnet();
        fake.genesis = crate::MAINNET_GENESIS.to_string();
        let err = execute(&request, None, &fake).unwrap_err();
        assert!(matches!(err, RunError::Mainnet));
        assert_eq!(fake.account_calls.get(), 0);
        assert_eq!(fake.send_calls.get(), 0);

        let allowed = parse_args([
            "--rpc-url",
            "https://rpc.example.com",
            "--program-id",
            "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq",
            "--allow-mainnet",
            "status",
        ])
        .unwrap();
        let report = execute(&allowed, None, &fake).unwrap();
        assert!(report.ok);
        assert!(report.text.contains("initialized: no"));
        assert!(report.text.contains("quote: not_requested"));
    }

    #[test]
    fn status_prints_config_and_quote() {
        use sha2::{Digest, Sha256};
        let request = parsed(&[
            "status",
            "--mint",
            "So11111111111111111111111111111111111111112",
        ]);
        let config = crate::config_address(&program());
        let mint: solana_address::Address = "So11111111111111111111111111111111111111112"
            .parse()
            .unwrap();
        let quote = crate::quote_address(&program(), &mint);
        let mut fake = Fake::devnet();
        let authority = Keypair::new().pubkey();
        let operator = Keypair::new().pubkey();
        let mut data = vec![0u8; 115];
        let disc = Sha256::digest(b"account:Config");
        data[..8].copy_from_slice(&disc[..8]);
        data[8..40].copy_from_slice(authority.as_ref());
        data[40..72].copy_from_slice(operator.as_ref());
        data[72] = 7;
        data[113] = 1;
        data[114] = 1;
        fake.accounts.insert(config.to_string(), Some(data));

        let mut quote_data = vec![0u8; 50];
        let qdisc = Sha256::digest(b"account:QuoteEntry");
        quote_data[..8].copy_from_slice(&qdisc[..8]);
        quote_data[8..40].copy_from_slice(mint.as_ref());
        quote_data[40..48].copy_from_slice(&99u64.to_le_bytes());
        quote_data[48] = 1;
        quote_data[49] = 3;
        fake.accounts.insert(quote.to_string(), Some(quote_data));

        let report = execute(&request, None, &fake).unwrap();
        assert!(report.ok && !report.sent);
        assert!(report.text.contains(&format!("authority: {authority}")));
        assert!(report.text.contains(&format!("operator: {operator}")));
        assert!(report.text.contains("paused: true"));
        assert!(report.text.contains("pause_renounced: true"));
        assert!(report.text.contains("quote_min_deposit: 99"));
        assert!(report.text.contains("quote_enabled: true"));
        assert_eq!(fake.send_calls.get(), 0);
    }
}
