use anchor_lang::prelude::*;

#[error_code]
pub enum LaunchError {
    #[msg("Operator and fee multisig must be two different keys")]
    OperatorIsMultisig,
    #[msg("Name or ticker is not the canonical identity")]
    BadIdentity,
    #[msg("Metadata URI is not printable ASCII within the limit")]
    BadUri,
    #[msg("Supply is outside 1_000_000 to 1_000_000_000_000 whole tokens")]
    BadSupply,
    #[msg("Quote mint is not an enabled whitelist entry")]
    QuoteNotAllowed,
    #[msg("Quote deposit is below the whitelist minimum")]
    DepositTooSmall,
    #[msg("Launch authorization is missing or does not match this launch")]
    BadAuthorization,
    #[msg("Authorization expiry has passed")]
    AuthorizationExpired,
    #[msg("This name and ticker launched less than 3600 seconds ago")]
    Cooldown,
    #[msg("A transaction can create only one coin")]
    TwoCoins,
    #[msg("The mint keypair must sign create_coin")]
    MintMustSign,
    #[msg("Amount must be greater than zero")]
    ZeroAmount,
    #[msg("Output is below the caller's minimum")]
    Slippage,
    #[msg("Checked math failed")]
    Overflow,
    #[msg("Pool reserves are empty")]
    EmptyReserve,
    #[msg("Coin balance is below the sell amount")]
    InsufficientBalance,
    #[msg("Caller cannot move these funds")]
    Unauthorized,
    #[msg("Nothing is owed to the caller")]
    NothingOwed,
    #[msg("Pool is already inside a token transfer")]
    Reentered,
    #[msg("Vault no longer covers reserves and unpaid fees")]
    Insolvent,
    #[msg("Transfer hook was not called by the token program")]
    NotTransferring,
    #[msg("Transfer hook accounts do not match this mint")]
    BadHookAccounts,
    #[msg("The holder account needs rent before this transfer")]
    HolderRent,
    #[msg("This owner is not a holder")]
    NotAHolder,
    #[msg("The buyback crank ran less than 600 seconds ago")]
    CrankTooSoon,
    #[msg("Signer is not the program upgrade authority")]
    NotUpgradeAuthority,
    #[msg("The launch operator is revoked")]
    NoOperator,
    #[msg("Operator candidate is zero, the multisig, or the current operator")]
    BadOperator,
    #[msg("There is no pending operator")]
    NoOperatorProposal,
    #[msg("The pending operator is still inside its 48-hour delay")]
    OperatorTimelock,
    #[msg("Launches, buys, and sells are paused")]
    Paused,
    #[msg("The protocol is not paused")]
    NotPaused,
    #[msg("The protocol is already paused")]
    AlreadyPaused,
    #[msg("Pause authority has been permanently renounced")]
    PauseRenounced,
}
