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
}
