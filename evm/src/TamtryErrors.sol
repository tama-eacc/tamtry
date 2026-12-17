// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

error WrongChain();
error TwoCoins();
error BadIdentity();
error BadUri();
error BadSupply();
error QuoteNotAllowed();
error DepositTooSmall();
error BadAuthorization();
error AuthorizationExpired();
error AuthorizationTtl();
error CooldownActive();
error NonceUsed();
error BadSuffix();
error DeployMismatch();
error ZeroAmount();
error Slippage();
error DeadlineExpired();
error EmptyReserve();
error InsufficientBalance();
error Unauthorized();
error NothingOwed();
error Insolvent();
error EthNotAccepted();
error FeeOnTransfer();
error NotAHolder();
error Overflow();
error ZeroAddress();
error OperatorIsMultisig();
error BadOperator();
error NoOperatorProposal();
error NoOperator();
error OperatorStillActive();
error OperatorTimelock();
error RenounceDisabled();
error KInvariant();
error CrankTooSoon();
/// Launches, buys, and sells are paused.
error Paused();
/// `unpause` was called while trading was already open.
error NotPaused();
/// `pause` was called while trading was already stopped.
error AlreadyPaused();
/// `pause` and `unpause` are permanently disabled.
error PauseRenounced();
