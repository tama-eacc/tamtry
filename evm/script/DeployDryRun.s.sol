// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

/// Dry-run template. This file does not broadcast, does not read secrets,
/// and does not embed live factory, Safe, operator, or quote addresses.
/// Do not add `run()` or `vm.startBroadcast`. `forge script --broadcast`
/// has nothing to send because there is no `run()`.
///
/// Constructor arguments are supplied out of band at deploy time:
/// - operator: a hardware-wallet EOA, unique per chain. Not a contract and
///   not the fee multisig. EIP-1271 is out of scope. A contract operator
///   reverts `BadOperator`.
/// - multisig: a different Safe (or equivalent), threshold at least 2-of-3,
///   unique per chain. The initial Ownable owner and the only key that can
///   call `setQuote` and withdraw launchpad fees.
/// - weth: that chain's wrapped native. WBNB on BNB Smart Chain. WETH9 on
///   Base and Robinhood. The storage name in the factory stays `weth`.
/// - chainId_: must equal the broadcast RPC's chain id. Zero reverts.
///   The factory does not hardcode 56, 97, 8453, 84532, or 4663.
///
/// Quote addresses are not constructor arguments. After deploy the fee
/// multisig calls `setQuote`. Amounts are raw token base units.
///
/// Example commands, without `--broadcast` and without an API-keyed RPC:
///   forge script evm/script/DeployDryRun.s.sol --chain 56
///   forge script evm/script/DeployDryRun.s.sol --chain 97
///   forge script evm/script/DeployDryRun.s.sol --chain 8453
///   forge script evm/script/DeployDryRun.s.sol --chain 84532
///   forge script evm/script/DeployDryRun.s.sol --chain 4663
contract DeployDryRun {
    /// The five ids the server allowlist accepts. This script is metadata
    /// only. The factory bytecode does not contain this list.
    function allowedChainId(uint256 index) external pure returns (uint256) {
        if (index == 0) return 4663;
        if (index == 1) return 56;
        if (index == 2) return 97;
        if (index == 3) return 8453;
        if (index == 4) return 84532;
        revert("index");
    }

    function allowedChainCount() external pure returns (uint256) {
        return 5;
    }

    function domainName() external pure returns (string memory) {
        return "Tamtry Launchpad";
    }

    function domainVersion() external pure returns (string memory) {
        return "1";
    }
}
