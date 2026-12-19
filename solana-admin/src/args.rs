//! Command-line parsing. Nothing here reads a key file or opens a socket.

use std::path::PathBuf;

use solana_address::Address;

use crate::validate_rpc_url;

pub const HELP: &str = "\
tamtry-solana-admin — admin instructions for the Tamtry Solana program

Required on every command:
  --rpc-url <url>         https RPC, or http://127.0.0.1, http://localhost, or http://[::1]
  --program-id <pubkey>   deployed tamtry-solana program id

Write commands also require:
  --keypair <path>        solana-keygen JSON keypair (the fee multisig, or the fee payer for apply-operator)
  --dry-run               sign, simulate, and print the transaction; do not send it
  --send                  submit the transaction
  Pass exactly one of --dry-run or --send.

init also requires:
  --upgrade-authority <path>   keypair of the program upgrade authority (may be the same file as --keypair)
  --operator <pubkey>          launch operator public key

set-quote also requires:
  --mint <pubkey> --min-deposit <u64> --enabled <true|false>

rotate-operator also requires:
  --new-operator <pubkey>

status is read-only. It does not take --keypair.
  --mint <pubkey>   also print that quote entry

--allow-mainnet is required when the RPC URL contains \"mainnet\" or the
cluster genesis hash is Solana mainnet-beta. There is no default RPC and no
default program id.

Commands:
  status
  init
  set-quote
  pause
  unpause
  renounce-pause
  revoke-operator
  rotate-operator
  apply-operator

Key files stay outside this repository. The tool never writes a key and never prints secret bytes.
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendMode {
    DryRun,
    Send,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteCommand {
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

impl WriteCommand {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Init { .. } => "init",
            Self::SetQuote { .. } => "set-quote",
            Self::Pause => "pause",
            Self::Unpause => "unpause",
            Self::RenouncePause => "renounce-pause",
            Self::RevokeOperator => "revoke-operator",
            Self::RotateOperator { .. } => "rotate-operator",
            Self::ApplyOperator => "apply-operator",
        }
    }

    pub fn needs_upgrade_authority(&self) -> bool {
        matches!(self, Self::Init { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Status {
        mint: Option<Address>,
    },
    Write {
        command: WriteCommand,
        keypair: PathBuf,
        upgrade_authority: Option<PathBuf>,
        mode: SendMode,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub rpc_url: String,
    pub program_id: Address,
    pub allow_mainnet: bool,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageError {
    Help,
    Message(&'static str),
    RpcUrl,
    ProgramId,
    Pubkey(&'static str),
    Amount,
    Enabled,
    Mainnet,
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Help => f.write_str(HELP),
            Self::Message(text) => f.write_str(text),
            Self::RpcUrl => f.write_str(
                "pass --rpc-url with an https URL, or http limited to 127.0.0.1, localhost, or [::1]. URLs with userinfo are refused",
            ),
            Self::ProgramId => f.write_str("pass --program-id with the deployed program id"),
            Self::Pubkey(flag) => write!(f, "pass {flag} with a base58 public key"),
            Self::Amount => f.write_str("pass --min-deposit as a whole number of base units"),
            Self::Enabled => f.write_str("pass --enabled true or --enabled false"),
            Self::Mainnet => f.write_str(
                "refusing a mainnet RPC. Pass --allow-mainnet to use mainnet-beta",
            ),
        }
    }
}

impl std::error::Error for UsageError {}

#[derive(Default)]
struct Raw {
    rpc_url: Option<String>,
    program_id: Option<String>,
    keypair: Option<String>,
    upgrade_authority: Option<String>,
    operator: Option<String>,
    new_operator: Option<String>,
    mint: Option<String>,
    min_deposit: Option<String>,
    enabled: Option<String>,
    dry_run: bool,
    send: bool,
    allow_mainnet: bool,
    command: Option<String>,
    help: bool,
}

pub fn parse_args<I, S>(args: I) -> Result<Parsed, UsageError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw = collect(args)?;
    if raw.help {
        return Err(UsageError::Help);
    }
    let command = raw
        .command
        .as_deref()
        .ok_or(UsageError::Message("pass a command, or --help"))?;
    let rpc_url = raw
        .rpc_url
        .clone()
        .ok_or(UsageError::Message("pass --rpc-url"))?;
    validate_rpc_url(&rpc_url)?;
    if rpc_url_is_mainnet_early(&rpc_url) && !raw.allow_mainnet {
        return Err(UsageError::Mainnet);
    }
    let program_id = parse_pubkey(raw.program_id.as_deref(), "--program-id")?;
    let action = match command {
        "status" => parse_status(&raw)?,
        "init" => parse_init(&raw)?,
        "set-quote" => parse_set_quote(&raw)?,
        "pause" => parse_simple(&raw, WriteCommand::Pause)?,
        "unpause" => parse_simple(&raw, WriteCommand::Unpause)?,
        "renounce-pause" => parse_simple(&raw, WriteCommand::RenouncePause)?,
        "revoke-operator" => parse_simple(&raw, WriteCommand::RevokeOperator)?,
        "rotate-operator" => parse_rotate(&raw)?,
        "apply-operator" => parse_simple(&raw, WriteCommand::ApplyOperator)?,
        _ => {
            return Err(UsageError::Message(
                "unknown command. Pass --help for the list",
            ))
        }
    };
    reject_unused(command, &raw)?;
    Ok(Parsed {
        rpc_url,
        program_id,
        allow_mainnet: raw.allow_mainnet,
        action,
    })
}

fn rpc_url_is_mainnet_early(url: &str) -> bool {
    crate::rpc_url_is_mainnet(url)
}

fn collect<I, S>(args: I) -> Result<Raw, UsageError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut raw = Raw::default();
    let mut items = args.into_iter().peekable();
    while let Some(item) = items.next() {
        let arg = item.as_ref();
        match arg {
            "--help" | "-h" => set_bool(&mut raw.help, "--help")?,
            "--dry-run" => set_bool(&mut raw.dry_run, "--dry-run")?,
            "--send" => set_bool(&mut raw.send, "--send")?,
            "--allow-mainnet" => set_bool(&mut raw.allow_mainnet, "--allow-mainnet")?,
            "--rpc-url" => set_opt(
                &mut raw.rpc_url,
                take_value(&mut items, "--rpc-url")?,
                "--rpc-url",
            )?,
            "--program-id" => set_opt(
                &mut raw.program_id,
                take_value(&mut items, "--program-id")?,
                "--program-id",
            )?,
            "--keypair" => set_opt(
                &mut raw.keypair,
                take_value(&mut items, "--keypair")?,
                "--keypair",
            )?,
            "--upgrade-authority" => set_opt(
                &mut raw.upgrade_authority,
                take_value(&mut items, "--upgrade-authority")?,
                "--upgrade-authority",
            )?,
            "--operator" => set_opt(
                &mut raw.operator,
                take_value(&mut items, "--operator")?,
                "--operator",
            )?,
            "--new-operator" => set_opt(
                &mut raw.new_operator,
                take_value(&mut items, "--new-operator")?,
                "--new-operator",
            )?,
            "--mint" => set_opt(&mut raw.mint, take_value(&mut items, "--mint")?, "--mint")?,
            "--min-deposit" => set_opt(
                &mut raw.min_deposit,
                take_value(&mut items, "--min-deposit")?,
                "--min-deposit",
            )?,
            "--enabled" => set_opt(
                &mut raw.enabled,
                take_value(&mut items, "--enabled")?,
                "--enabled",
            )?,
            other if other.starts_with('-') => {
                return Err(UsageError::Message("unknown flag. Pass --help for usage"))
            }
            other => {
                if raw.command.is_some() {
                    return Err(UsageError::Message("pass one command"));
                }
                raw.command = Some(other.to_string());
            }
        }
    }
    Ok(raw)
}

fn set_bool(slot: &mut bool, flag: &'static str) -> Result<(), UsageError> {
    if *slot {
        let _ = flag;
        return Err(UsageError::Message("duplicate flag"));
    }
    *slot = true;
    Ok(())
}

fn set_opt(
    slot: &mut Option<String>,
    value: String,
    _flag: &'static str,
) -> Result<(), UsageError> {
    if slot.is_some() {
        return Err(UsageError::Message("duplicate flag"));
    }
    if value.is_empty() || value.starts_with('-') {
        return Err(UsageError::Message("flag value is missing"));
    }
    *slot = Some(value);
    Ok(())
}

fn take_value<I, S>(
    items: &mut std::iter::Peekable<I>,
    flag: &'static str,
) -> Result<String, UsageError>
where
    I: Iterator<Item = S>,
    S: AsRef<str>,
{
    let Some(next) = items.next() else {
        let _ = flag;
        return Err(UsageError::Message("flag value is missing"));
    };
    Ok(next.as_ref().to_string())
}

fn parse_pubkey(value: Option<&str>, flag: &'static str) -> Result<Address, UsageError> {
    let Some(value) = value else {
        return Err(UsageError::Pubkey(flag));
    };
    value.parse().map_err(|_| UsageError::Pubkey(flag))
}

fn parse_mode(raw: &Raw) -> Result<SendMode, UsageError> {
    match (raw.dry_run, raw.send) {
        (true, false) => Ok(SendMode::DryRun),
        (false, true) => Ok(SendMode::Send),
        (true, true) => Err(UsageError::Message("pass only one of --dry-run or --send")),
        (false, false) => Err(UsageError::Message(
            "pass --dry-run to print the transaction, or --send to submit it",
        )),
    }
}

fn keypair_path(raw: &Raw) -> Result<PathBuf, UsageError> {
    let path = raw
        .keypair
        .as_deref()
        .ok_or(UsageError::Message("pass --keypair <path>"))?;
    Ok(PathBuf::from(path))
}

fn parse_status(raw: &Raw) -> Result<Action, UsageError> {
    if raw.keypair.is_some() || raw.upgrade_authority.is_some() || raw.dry_run || raw.send {
        return Err(UsageError::Message(
            "status only reads accounts. Omit --keypair, --dry-run, and --send",
        ));
    }
    let mint = match raw.mint.as_deref() {
        Some(value) => Some(parse_pubkey(Some(value), "--mint")?),
        None => None,
    };
    Ok(Action::Status { mint })
}

fn parse_init(raw: &Raw) -> Result<Action, UsageError> {
    let operator = parse_pubkey(raw.operator.as_deref(), "--operator")?;
    let upgrade = raw.upgrade_authority.as_deref().ok_or(UsageError::Message(
        "init requires --upgrade-authority <path>",
    ))?;
    Ok(Action::Write {
        command: WriteCommand::Init { operator },
        keypair: keypair_path(raw)?,
        upgrade_authority: Some(PathBuf::from(upgrade)),
        mode: parse_mode(raw)?,
    })
}

fn parse_set_quote(raw: &Raw) -> Result<Action, UsageError> {
    let mint = parse_pubkey(raw.mint.as_deref(), "--mint")?;
    let min_deposit = parse_amount(raw.min_deposit.as_deref())?;
    let enabled = parse_enabled(raw.enabled.as_deref())?;
    Ok(Action::Write {
        command: WriteCommand::SetQuote {
            mint,
            min_deposit,
            enabled,
        },
        keypair: keypair_path(raw)?,
        upgrade_authority: None,
        mode: parse_mode(raw)?,
    })
}

fn parse_rotate(raw: &Raw) -> Result<Action, UsageError> {
    let new_operator = parse_pubkey(raw.new_operator.as_deref(), "--new-operator")?;
    Ok(Action::Write {
        command: WriteCommand::RotateOperator { new_operator },
        keypair: keypair_path(raw)?,
        upgrade_authority: None,
        mode: parse_mode(raw)?,
    })
}

fn parse_simple(raw: &Raw, command: WriteCommand) -> Result<Action, UsageError> {
    Ok(Action::Write {
        command,
        keypair: keypair_path(raw)?,
        upgrade_authority: None,
        mode: parse_mode(raw)?,
    })
}

fn parse_amount(value: Option<&str>) -> Result<u64, UsageError> {
    let Some(value) = value else {
        return Err(UsageError::Amount);
    };
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(UsageError::Amount);
    }
    value.parse().map_err(|_| UsageError::Amount)
}

fn parse_enabled(value: Option<&str>) -> Result<bool, UsageError> {
    match value {
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        _ => Err(UsageError::Enabled),
    }
}

fn reject_unused(command: &str, raw: &Raw) -> Result<(), UsageError> {
    let operator = matches!(command, "init");
    let new_operator = matches!(command, "rotate-operator");
    let quote = matches!(command, "set-quote");
    let mint = matches!(command, "set-quote" | "status");
    if raw.operator.is_some() && !operator {
        return Err(UsageError::Message("--operator is only valid for init"));
    }
    if raw.new_operator.is_some() && !new_operator {
        return Err(UsageError::Message(
            "--new-operator is only valid for rotate-operator",
        ));
    }
    if raw.min_deposit.is_some() && !quote {
        return Err(UsageError::Message(
            "--min-deposit is only valid for set-quote",
        ));
    }
    if raw.enabled.is_some() && !quote {
        return Err(UsageError::Message("--enabled is only valid for set-quote"));
    }
    if raw.mint.is_some() && !mint {
        return Err(UsageError::Message(
            "--mint is only valid for set-quote and status",
        ));
    }
    if raw.upgrade_authority.is_some() && command != "init" {
        return Err(UsageError::Message(
            "--upgrade-authority is only valid for init",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVNET: &str = "https://api.devnet.solana.com";
    const PROGRAM: &str = "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq";
    const OPERATOR: &str = "So11111111111111111111111111111111111111112";

    fn base(extra: &[&str]) -> Vec<String> {
        let mut args = vec![
            "--rpc-url".to_string(),
            DEVNET.to_string(),
            "--program-id".to_string(),
            PROGRAM.to_string(),
        ];
        args.extend(extra.iter().map(|s| (*s).to_string()));
        args
    }

    #[test]
    fn each_write_command_requires_an_explicit_mode() {
        let err = parse_args(base(&["--keypair", "/tmp/multisig.json", "pause"])).unwrap_err();
        assert!(err.to_string().contains("--dry-run"), "{err}");

        let dry = parse_args(base(&[
            "--keypair",
            "/tmp/multisig.json",
            "--dry-run",
            "pause",
        ]))
        .unwrap();
        match dry.action {
            Action::Write {
                command: WriteCommand::Pause,
                mode: SendMode::DryRun,
                ..
            } => {}
            other => panic!("{other:?}"),
        }

        let send = parse_args(base(&[
            "unpause",
            "--send",
            "--keypair",
            "/tmp/multisig.json",
        ]))
        .unwrap();
        match send.action {
            Action::Write {
                command: WriteCommand::Unpause,
                mode: SendMode::Send,
                ..
            } => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn init_requires_the_upgrade_authority_and_operator() {
        let err = parse_args(base(&[
            "--keypair",
            "/tmp/multisig.json",
            "--operator",
            OPERATOR,
            "--dry-run",
            "init",
        ]))
        .unwrap_err();
        assert!(err.to_string().contains("--upgrade-authority"), "{err}");

        let ok = parse_args(base(&[
            "--keypair",
            "/tmp/multisig.json",
            "--upgrade-authority",
            "/tmp/upgrade.json",
            "--operator",
            OPERATOR,
            "--dry-run",
            "init",
        ]))
        .unwrap();
        match ok.action {
            Action::Write {
                command: WriteCommand::Init { operator },
                upgrade_authority: Some(path),
                ..
            } => {
                assert_eq!(operator.to_string(), OPERATOR);
                assert_eq!(path, PathBuf::from("/tmp/upgrade.json"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn set_quote_rotate_and_status_flags() {
        let quote = parse_args(base(&[
            "--keypair",
            "/tmp/multisig.json",
            "--mint",
            OPERATOR,
            "--min-deposit",
            "1000000",
            "--enabled",
            "false",
            "--send",
            "set-quote",
        ]))
        .unwrap();
        match quote.action {
            Action::Write {
                command:
                    WriteCommand::SetQuote {
                        min_deposit,
                        enabled,
                        ..
                    },
                mode: SendMode::Send,
                ..
            } => {
                assert_eq!(min_deposit, 1_000_000);
                assert!(!enabled);
            }
            other => panic!("{other:?}"),
        }

        let rotate = parse_args(base(&[
            "--keypair",
            "/tmp/multisig.json",
            "--new-operator",
            OPERATOR,
            "--dry-run",
            "rotate-operator",
        ]))
        .unwrap();
        assert!(matches!(
            rotate.action,
            Action::Write {
                command: WriteCommand::RotateOperator { .. },
                ..
            }
        ));

        let status = parse_args(base(&["status", "--mint", OPERATOR])).unwrap();
        assert!(matches!(status.action, Action::Status { mint: Some(_) }));

        let bare = parse_args(base(&["status"])).unwrap();
        assert!(matches!(bare.action, Action::Status { mint: None }));
    }

    #[test]
    fn missing_required_flags_and_mainnet_are_refused() {
        assert!(parse_args(["status"]).is_err());
        assert!(parse_args(["--rpc-url", DEVNET, "status"]).is_err());
        let err = parse_args([
            "--rpc-url",
            "https://api.mainnet-beta.solana.com",
            "--program-id",
            PROGRAM,
            "status",
        ])
        .unwrap_err();
        assert_eq!(err, UsageError::Mainnet);

        let allowed = parse_args([
            "--rpc-url",
            "https://api.mainnet-beta.solana.com",
            "--program-id",
            PROGRAM,
            "--allow-mainnet",
            "status",
        ])
        .unwrap();
        assert!(allowed.allow_mainnet);

        assert!(parse_args(base(&["--keypair", "/tmp/a.json", "--dry-run", "nope"])).is_err());
        assert!(parse_args(base(&[
            "--keypair",
            "/tmp/a.json",
            "--dry-run",
            "--send",
            "pause",
        ]))
        .is_err());
        assert!(parse_args(base(&["status", "--keypair", "/tmp/a.json"])).is_err());
        assert!(parse_args(base(&[
            "--keypair",
            "/tmp/a.json",
            "--upgrade-authority",
            "/tmp/b.json",
            "--dry-run",
            "pause",
        ]))
        .is_err());
        assert!(parse_args(base(&[
            "--keypair",
            "/tmp/a.json",
            "--mint",
            OPERATOR,
            "--min-deposit",
            "-1",
            "--enabled",
            "true",
            "--dry-run",
            "set-quote",
        ]))
        .is_err());
        assert!(parse_args(base(&[
            "--keypair",
            "/tmp/a.json",
            "--mint",
            OPERATOR,
            "--min-deposit",
            "1",
            "--enabled",
            "yes",
            "--dry-run",
            "set-quote",
        ]))
        .is_err());
    }

    #[test]
    fn help_does_not_require_flags() {
        let err = parse_args(["--help"]).unwrap_err();
        assert_eq!(err, UsageError::Help);
        assert!(HELP.contains("--allow-mainnet"));
        assert!(HELP.contains("renounce-pause"));
        assert!(HELP.contains("apply-operator"));
    }
}
