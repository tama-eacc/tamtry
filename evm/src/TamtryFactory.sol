// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {Ownable} from "@openzeppelin/contracts/access/Ownable.sol";
import {Ownable2Step} from "@openzeppelin/contracts/access/Ownable2Step.sol";
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";
import {EIP712} from "@openzeppelin/contracts/utils/cryptography/EIP712.sol";
import {ECDSA} from "@openzeppelin/contracts/utils/cryptography/ECDSA.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {IWETH} from "./IWETH.sol";
import {TamtryCoin} from "./TamtryCoin.sol";
import {TamtryMath} from "./TamtryMath.sol";
import {
    AuthorizationExpired,
    AuthorizationTtl,
    BadAuthorization,
    BadOperator,
    BadSuffix,
    CooldownActive,
    DeployMismatch,
    DepositTooSmall,
    EthNotAccepted,
    FeeOnTransfer,
    Insolvent,
    AlreadyPaused,
    NoOperator,
    NoOperatorProposal,
    NonceUsed,
    NotPaused,
    OperatorIsMultisig,
    OperatorStillActive,
    OperatorTimelock,
    Overflow,
    PauseRenounced,
    Paused,
    QuoteNotAllowed,
    RenounceDisabled,
    TwoCoins,
    Unauthorized,
    WrongChain,
    ZeroAddress
} from "./TamtryErrors.sol";

/// Non-upgradeable factory. One deployment per chain. The constructor pins
/// `block.chainid`; it does not hardcode a network id. Coins are CREATE2
/// deployments of fixed `TamtryCoin` bytecode.
/// `weth` is the wrapped native token for this chain (WETH on Base and
/// Robinhood, WBNB on BNB Smart Chain). The storage name stays `weth`.
/// The fee multisig controls the quote whitelist through `setQuote`. That
/// list can grow, change a minimum, or disable a token without a redeploy.
/// Existing pools are not touched. `minDeposit` is raw token base units.
/// This contract does not call `decimals()`.
/// That multisig starts as the Ownable owner. Routine rotation is
/// `rotateOperator`: it revokes the current operator in the same transaction,
/// then starts a fresh 48-hour proposal. `proposeOperator` succeeds only
/// while `operator` is already `address(0)`, so it cannot leave the old key
/// live. `revokeOperator` stops new launches when no replacement is chosen yet.
/// It does not stop buys and sells on coins that already exist.
/// `pause` and `unpause` are the full emergency switch. The Ownable owner
/// calls them. While `paused` is true, `createCoin` and every coin's `swap`
/// (buy and sell) revert `Paused`. Claims, peer transfers, the buyback crank,
/// and fee withdrawals stay available. `renouncePause` permanently removes
/// the switch and succeeds only while the protocol is not paused.
/// Authorizations must satisfy `block.timestamp < expiry` and
/// `expiry <= block.timestamp + MAX_AUTH_TTL` (900 seconds).
/// The operator is an EOA. Contract code is rejected at install, and
/// `createCoin` verifies with plain ECDSA, so EIP-1271 is never consulted.
/// EIP-712 name and version stay "Tamtry Launchpad" / "1". The domain
/// `chainId` is OpenZeppelin's `block.chainid`. `verifyingContract` is
/// `address(this)`.
contract TamtryFactory is EIP712, Ownable2Step, ReentrancyGuard {
    using SafeERC20 for IERC20;

    /// Deploy-time pin. Must equal `block.chainid` and must not be zero.
    uint256 public immutable CHAIN_ID;
    uint256 public constant OPERATOR_CHANGE_DELAY = 48 hours;
    /// Matches the server's `MAX_AUTH_TTL_SECS`. The server still issues 600 seconds.
    uint256 public constant MAX_AUTH_TTL = 900;
    bytes32 public constant LAUNCH_TYPEHASH = keccak256(
        "Launch(address creator,address coin,address pairAsset,string name,string ticker,string uri,uint256 supply,uint256 pairDeposit,uint256 expiry,bytes32 nonce)"
    );
    bytes32 internal constant LAUNCH_LOCK_SLOT = keccak256("tamtry.launch.lock.v1");

    struct Launch {
        string name;
        string ticker;
        string uri;
        uint256 supplyWhole;
        uint256 pairDeposit;
        address pairAsset;
        uint256 expiry;
        bytes32 nonce;
        bytes32 salt;
    }

    struct QuoteConfig {
        uint256 minDeposit;
        bool enabled;
    }

    struct Stamp {
        uint64 at;
        bool set;
    }

    address public operator;
    address public immutable multisig;
    /// Wrapped native for this chain. WBNB on BNB Smart Chain. WETH on Base and Robinhood.
    address public immutable weth;
    address public pendingOperator;
    uint256 public pendingOperatorEffectiveAt;

    mapping(address => QuoteConfig) public quotes;
    mapping(bytes32 => bool) public usedNonce;
    mapping(bytes32 => Stamp) public launches;
    mapping(address => bool) public isCoin;
    uint256 public coinCount;
    /// True while launches, buys, and sells are stopped.
    bool public paused;
    /// True after `renouncePause`. `pause` and `unpause` then revert forever.
    bool public pauseRenounced;

    event QuoteSet(address indexed asset, uint256 minDeposit, bool enabled);
    event OperatorProposed(address indexed currentOperator, address indexed newOperator, uint256 effectiveAt);
    event OperatorProposalCanceled(address indexed pendingOperator);
    event OperatorApplied(address indexed previous, address indexed newOperator);
    event OperatorRevoked(address indexed previousOperator);
    event TradingPaused(address indexed account);
    event TradingUnpaused(address indexed account);
    event PauseAuthorityRenounced(address indexed account);
    event CoinCreated(
        address indexed coin,
        address indexed creator,
        address indexed pairAsset,
        string name,
        string ticker,
        uint256 supplyWhole,
        uint256 pairDeposit
    );

    constructor(address operator_, address multisig_, address weth_, uint256 chainId_)
        EIP712("Tamtry Launchpad", "1")
        Ownable(_nonZero(multisig_))
    {
        if (chainId_ == 0 || block.chainid != chainId_) revert WrongChain();
        if (operator_ == address(0) || weth_ == address(0)) revert ZeroAddress();
        if (operator_ == multisig_) revert OperatorIsMultisig();
        if (operator_ == address(this) || operator_.code.length != 0) revert BadOperator();
        if (weth_.code.length == 0) revert QuoteNotAllowed();
        operator = operator_;
        multisig = multisig_;
        weth = weth_;
        CHAIN_ID = chainId_;
    }

    /// `Ownable` would report `OwnableInvalidOwner` for a zero owner. Reject
    /// that address as `ZeroAddress` before the base constructor runs.
    function _nonZero(address account) private pure returns (address) {
        if (account == address(0)) revert ZeroAddress();
        return account;
    }

    /// Allowlist and minimum deposit, in raw token base units. Only the immutable
    /// fee multisig may call this. A later Ownable owner cannot. Tokens can be
    /// added, their minimum changed, or disabled later. Existing pools are not touched.
    /// `enabled && minDeposit == 0` reverts. This function does not read `decimals()`.
    function setQuote(address asset, uint256 minDeposit, bool enabled) external nonReentrant {
        if (msg.sender != multisig) revert Unauthorized();
        if (asset == address(0) || asset == address(this) || isCoin[asset]) revert QuoteNotAllowed();
        if (asset.code.length == 0) revert QuoteNotAllowed();
        if (enabled && minDeposit == 0) revert DepositTooSmall();
        quotes[asset] = QuoteConfig({minDeposit: minDeposit, enabled: enabled});
        emit QuoteSet(asset, minDeposit, enabled);
    }

    /// Starts a 48-hour clock. A later proposal replaces the pending one and resets the clock.
    /// Succeeds only when `operator` is already `address(0)`. A live operator must
    /// go through `rotateOperator` or `revokeOperator` first, so this call cannot
    /// leave the old key able to authorize launches.
    function proposeOperator(address newOperator) external onlyOwner nonReentrant {
        if (operator != address(0)) revert OperatorStillActive();
        _proposeOperator(newOperator);
    }

    /// Routine rotation. Revokes the current operator in this transaction, then
    /// proposes `newOperator` on a fresh 48-hour clock. Launches pause until
    /// `applyOperator`. A previous pending proposal is canceled here.
    function rotateOperator(address newOperator) external onlyOwner nonReentrant {
        if (operator != address(0) && newOperator == operator) revert BadOperator();
        _clearOperator();
        _proposeOperator(newOperator);
    }

    /// Ownership cannot be thrown away. Revoke and rotation stay with an owner.
    /// Two-step `transferOwnership` / `acceptOwnership` is unchanged.
    function renounceOwnership() public view override onlyOwner {
        revert RenounceDisabled();
    }

    function cancelOperatorProposal() external onlyOwner nonReentrant {
        address pending = pendingOperator;
        if (pending == address(0)) revert NoOperatorProposal();
        pendingOperator = address(0);
        pendingOperatorEffectiveAt = 0;
        emit OperatorProposalCanceled(pending);
    }

    /// Anyone may call this once `block.timestamp` has reached the effective time.
    /// `pendingOperator == address(0)` means there is no proposal. It is not a
    /// request to clear the operator. `_checkOperatorCandidate` rejects zero
    /// and any account that has code, so apply cannot install `address(0)` or
    /// a contract deployed at the pending address after the proposal.
    function applyOperator() external nonReentrant {
        address next = pendingOperator;
        if (next == address(0)) revert NoOperatorProposal();
        if (block.timestamp < pendingOperatorEffectiveAt) revert OperatorTimelock();
        _checkOperatorCandidate(next);
        address previous = operator;
        operator = next;
        pendingOperator = address(0);
        pendingOperatorEffectiveAt = 0;
        emit OperatorApplied(previous, next);
    }

    /// Emergency stop when no replacement is chosen yet. Clears `operator` and
    /// any pending proposal. Installing a replacement stays on the 48-hour
    /// clock (`proposeOperator` after this, or `rotateOperator` in one call).
    /// Reverts `NoOperator` when the operator is already zero, so a pending
    /// proposal made after a revoke is canceled with `cancelOperatorProposal`
    /// or replaced by another proposal, not by a second revoke.
    function revokeOperator() external onlyOwner nonReentrant {
        if (operator == address(0)) revert NoOperator();
        _clearOperator();
    }

    /// Stops new launches and buys and sells on every coin from this factory.
    /// Does not move reserves, freeze transfers, or block claims. A second
    /// call reverts `AlreadyPaused`. After `renouncePause`, this reverts
    /// `PauseRenounced`.
    function pause() external onlyOwner nonReentrant {
        if (pauseRenounced) revert PauseRenounced();
        if (paused) revert AlreadyPaused();
        paused = true;
        emit TradingPaused(msg.sender);
    }

    /// Restores launches, buys, and sells. Reverts `NotPaused` when trading
    /// is already open, and `PauseRenounced` after the switch is given up.
    function unpause() external onlyOwner nonReentrant {
        if (pauseRenounced) revert PauseRenounced();
        if (!paused) revert NotPaused();
        paused = false;
        emit TradingUnpaused(msg.sender);
    }

    /// Irreversible. The owner, including every later owner, loses `pause`
    /// and `unpause`. Reverts while paused so the protocol cannot be frozen
    /// with no remaining caller who can resume trading. Operator rotation
    /// and the fee multisig are unchanged: `renounceOwnership` stays disabled.
    function renouncePause() external onlyOwner nonReentrant {
        if (pauseRenounced) revert PauseRenounced();
        if (paused) revert Paused();
        pauseRenounced = true;
        emit PauseAuthorityRenounced(msg.sender);
    }

    function launchedAt(string calldata name, string calldata ticker) external view returns (bool set, uint64 at) {
        Stamp memory stamp = launches[_identity(name, ticker)];
        return (stamp.set, stamp.at);
    }

    function initCodeHash(Launch calldata launch, address creator_) external view returns (bytes32) {
        return keccak256(_initCode(launch, creator_));
    }

    function coinCreationCode() external pure returns (bytes memory) {
        return type(TamtryCoin).creationCode;
    }

    function predictCoin(Launch calldata launch, address creator_) public view returns (address) {
        return address(
            uint160(
                uint256(
                    keccak256(
                        abi.encodePacked(
                            bytes1(0xff), address(this), launch.salt, keccak256(_initCode(launch, creator_))
                        )
                    )
                )
            )
        );
    }

    function hashLaunch(Launch calldata launch, address creator_, address coin) public view returns (bytes32) {
        bytes32 structHash = keccak256(
            abi.encode(
                LAUNCH_TYPEHASH,
                creator_,
                coin,
                launch.pairAsset,
                keccak256(bytes(launch.name)),
                keccak256(bytes(launch.ticker)),
                keccak256(bytes(launch.uri)),
                launch.supplyWhole,
                launch.pairDeposit,
                launch.expiry,
                launch.nonce
            )
        );
        return _hashTypedDataV4(structHash);
    }

    /// One coin. When `pairAsset` is the wrapped native, `msg.value` is wrapped
    /// here (WETH or WBNB). Other quotes are pulled from the creator. A salt
    /// whose address does not end in `7a6c` reverts.
    function createCoin(Launch calldata launch, bytes calldata signature) external payable nonReentrant {
        if (paused) revert Paused();
        if (block.chainid != CHAIN_ID) revert WrongChain();
        _lockOneCoin();
        TamtryMath.requireIdentity(launch.name, launch.ticker);
        TamtryMath.requireUri(launch.uri);
        uint256 supplyBase = TamtryMath.baseSupply(launch.supplyWhole);
        // `timestamp < expiry <= timestamp + MAX_AUTH_TTL`. The subtraction
        // cannot underflow after the first check. Adding 900 to `block.timestamp`
        // would panic once `timestamp > type(uint256).max - 900`, and an
        // unchecked add could wrap and accept an expiry outside the window.
        if (block.timestamp >= launch.expiry) revert AuthorizationExpired();
        if (launch.expiry - block.timestamp > MAX_AUTH_TTL) revert AuthorizationTtl();
        if (launch.pairDeposit == 0) revert DepositTooSmall();

        QuoteConfig memory quote = quotes[launch.pairAsset];
        if (!quote.enabled || quote.minDeposit == 0 || launch.pairAsset.code.length == 0) revert QuoteNotAllowed();
        if (launch.pairDeposit < quote.minDeposit) revert DepositTooSmall();

        bool ethPair = launch.pairAsset == weth;
        if (ethPair) {
            if (msg.value != launch.pairDeposit) revert EthNotAccepted();
        } else if (msg.value != 0) {
            revert EthNotAccepted();
        }

        address predicted = predictCoin(launch, msg.sender);
        if (predicted == launch.pairAsset) revert QuoteNotAllowed();
        if (!TamtryMath.hasCoinSuffix(predicted)) revert BadSuffix();
        // `ecrecover` returns `address(0)` on failure. Revert while the operator
        // is revoked so a failed recovery can never equal `operator`.
        if (operator == address(0)) revert NoOperator();
        // Plain ECDSA only. OpenZeppelin's `SignatureChecker` switches to
        // EIP-1271 as soon as `operator` has code, and an EOA can gain code
        // after `applyOperator` (EIP-7702 delegation, or a CREATE2 address
        // deployed inside the apply transaction). Then the delegated contract,
        // not the operator key, would decide which launches are valid.
        // `tryRecoverCalldata` rejects high-s and malformed signatures.
        (address recovered, ECDSA.RecoverError recoverError,) =
            ECDSA.tryRecoverCalldata(hashLaunch(launch, msg.sender, predicted), signature);
        if (recoverError != ECDSA.RecoverError.NoError || recovered != operator) {
            revert BadAuthorization();
        }
        if (usedNonce[launch.nonce]) revert NonceUsed();

        bytes32 id = _identity(launch.name, launch.ticker);
        Stamp memory stamp = launches[id];
        if (!TamtryMath.cooldownAllows(stamp.set, stamp.at, block.timestamp)) revert CooldownActive();
        if (block.timestamp > type(uint64).max) revert Overflow();

        usedNonce[launch.nonce] = true;
        launches[id] = Stamp({at: uint64(block.timestamp), set: true});

        if (ethPair) {
            _wrapAndSend(predicted, launch.pairDeposit);
        } else {
            _pullTo(launch.pairAsset, msg.sender, predicted, launch.pairDeposit);
        }

        TamtryCoin coin = new TamtryCoin{salt: launch.salt}(
            address(this),
            msg.sender,
            launch.pairAsset,
            multisig,
            launch.name,
            launch.ticker,
            launch.uri,
            launch.supplyWhole,
            launch.pairDeposit
        );
        if (address(coin) != predicted) revert DeployMismatch();
        if (!coin.live() || coin.creator() != msg.sender || coin.quoteAsset() != launch.pairAsset) {
            revert DeployMismatch();
        }
        if (coin.feeMultisig() != multisig) revert DeployMismatch();
        if (coin.coinReserve() != supplyBase || coin.totalSupply() != supplyBase) revert Insolvent();
        if (coin.quoteReserve() != launch.pairDeposit) revert Insolvent();
        if (coin.balanceOf(address(coin)) < supplyBase) revert Insolvent();
        if (IERC20(launch.pairAsset).balanceOf(address(coin)) < launch.pairDeposit) revert Insolvent();

        isCoin[address(coin)] = true;
        unchecked {
            coinCount += 1;
        }
        emit CoinCreated(
            address(coin),
            msg.sender,
            launch.pairAsset,
            launch.name,
            launch.ticker,
            launch.supplyWhole,
            launch.pairDeposit
        );
    }

    receive() external payable {
        revert EthNotAccepted();
    }

    function _clearOperator() internal {
        address current = operator;
        address pending = pendingOperator;
        operator = address(0);
        pendingOperator = address(0);
        pendingOperatorEffectiveAt = 0;
        if (pending != address(0)) emit OperatorProposalCanceled(pending);
        if (current != address(0)) emit OperatorRevoked(current);
    }

    function _proposeOperator(address newOperator) internal {
        _checkOperatorCandidate(newOperator);
        if (newOperator == operator) revert BadOperator();
        pendingOperator = newOperator;
        pendingOperatorEffectiveAt = block.timestamp + OPERATOR_CHANGE_DELAY;
        emit OperatorProposed(operator, newOperator, pendingOperatorEffectiveAt);
    }

    /// Zero, the fee multisig, the owner, this factory, and any account with
    /// code are rejected. `applyOperator` calls this again so a contract
    /// deployed at the pending address after the proposal cannot be installed.
    function _checkOperatorCandidate(address candidate) internal view {
        if (candidate == address(0)) revert ZeroAddress();
        if (candidate == multisig) revert OperatorIsMultisig();
        if (candidate == owner() || candidate == address(this) || candidate.code.length != 0) {
            revert BadOperator();
        }
    }

    function _lockOneCoin() private {
        bytes32 slot = LAUNCH_LOCK_SLOT;
        bytes32 cur;
        assembly ("memory-safe") {
            cur := tload(slot)
        }
        if (cur != bytes32(0)) revert TwoCoins();
        assembly ("memory-safe") {
            tstore(slot, 1)
        }
    }

    function _identity(string memory name, string memory ticker) private pure returns (bytes32) {
        return keccak256(abi.encode(name, ticker));
    }

    function _initCode(Launch calldata launch, address creator_) private view returns (bytes memory) {
        if (TamtryMath.baseSupply(launch.supplyWhole) == 0) revert DeployMismatch();
        return abi.encodePacked(
            type(TamtryCoin).creationCode,
            abi.encode(
                address(this),
                creator_,
                launch.pairAsset,
                multisig,
                launch.name,
                launch.ticker,
                launch.uri,
                launch.supplyWhole,
                launch.pairDeposit
            )
        );
    }

    function _wrapAndSend(address to, uint256 amount) private {
        uint256 ethBefore = address(this).balance;
        uint256 beforeFactory = IERC20(weth).balanceOf(address(this));
        IWETH(weth).deposit{value: amount}();
        // Dust already on the factory stays put. The wrap itself must consume `amount`.
        if (address(this).balance != ethBefore - amount) revert EthNotAccepted();
        if (IERC20(weth).balanceOf(address(this)) - beforeFactory != amount) revert FeeOnTransfer();
        uint256 beforeTo = IERC20(weth).balanceOf(to);
        IERC20(weth).safeTransfer(to, amount);
        if (IERC20(weth).balanceOf(to) - beforeTo != amount) revert FeeOnTransfer();
        if (IERC20(weth).balanceOf(address(this)) != beforeFactory) revert Insolvent();
    }

    function _pullTo(address token, address from, address to, uint256 amount) private {
        uint256 beforeTo = IERC20(token).balanceOf(to);
        IERC20(token).safeTransferFrom(from, to, amount);
        if (IERC20(token).balanceOf(to) - beforeTo != amount) revert FeeOnTransfer();
    }
}
