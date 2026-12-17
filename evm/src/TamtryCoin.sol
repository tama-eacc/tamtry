// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {Math} from "@openzeppelin/contracts/utils/math/Math.sol";
import {TamtryMath} from "./TamtryMath.sol";
import {
    CrankTooSoon,
    DeadlineExpired,
    EmptyReserve,
    EthNotAccepted,
    FeeOnTransfer,
    InsufficientBalance,
    Insolvent,
    NotAHolder,
    NothingOwed,
    Overflow,
    Paused,
    Slippage,
    Unauthorized,
    ZeroAddress,
    ZeroAmount
} from "./TamtryErrors.sol";

/// Factory pause flag. Official coins set `factory` to the Tamtry factory.
interface ITamtryPause {
    function paused() external view returns (bool);
}

/// Coin and its constant-product pool. The whole supply is minted once, to
/// this contract. There is no further mint, no owner, and no liquidity exit.
/// Holder weight lives in `_update`, matching the Solana transfer hook.
/// Buys and sells read `paused()` on the immutable factory. This contract
/// has no pause of its own. Peer transfers are not trades and stay open.
contract TamtryCoin is ERC20, ReentrancyGuard {
    using SafeERC20 for IERC20;

    enum Side {
        Buy,
        Sell
    }

    struct Holder {
        uint256 balance;
        uint256 pending;
        uint256 indexPaid;
        uint64 weightBps;
        uint64 holdSince;
        bool exists;
    }

    address public immutable factory;
    address public immutable creator;
    address public immutable quoteAsset;
    address public immutable feeMultisig;
    uint256 public immutable supplyWhole;
    uint256 public immutable createdAt;
    bool public immutable live;
    string public uri;

    uint256 public coinReserve;
    uint256 public quoteReserve;
    uint256 public protocolOwed;
    uint256 public creatorOwed;
    uint256 public holderOwed;
    uint256 public buybackOwed;
    uint256 public holderIndex;
    uint256 public holderWeighted;
    uint256 public holderUnallocated;
    /// Timestamp of the last buyback crank. Zero before the first crank.
    uint256 public lastCrankAt;

    mapping(address => Holder) public holders;

    event Swap(address indexed trader, Side side, uint256 amountIn, uint256 amountOut, uint256 fee);
    event HolderClaimed(address indexed account, uint256 amount);
    event CreatorClaimed(address indexed account, uint256 amount);
    event Buyback(address indexed caller, uint256 quoteIn, uint256 coinBurned);
    event ProtocolWithdrawn(address indexed to, uint256 amount);
    event HolderOpened(address indexed account);

    modifier whenLive() {
        if (!live) revert Unauthorized();
        _;
    }

    constructor(
        address factory_,
        address creator_,
        address quote_,
        address feeMultisig_,
        string memory name_,
        string memory ticker_,
        string memory uri_,
        uint256 supplyWhole_,
        uint256 quoteDeposit_
    ) ERC20(name_, ticker_) {
        if (factory_ == address(0) || creator_ == address(0) || quote_ == address(0) || feeMultisig_ == address(0)) {
            revert ZeroAddress();
        }
        TamtryMath.requireIdentity(name_, ticker_);
        TamtryMath.requireUri(uri_);
        uint256 supplyBase = TamtryMath.baseSupply(supplyWhole_);
        if (quoteDeposit_ == 0) revert ZeroAmount();
        factory = factory_;
        creator = creator_;
        quoteAsset = quote_;
        feeMultisig = feeMultisig_;
        supplyWhole = supplyWhole_;
        createdAt = block.timestamp;
        uri = uri_;
        _mint(address(this), supplyBase);
        coinReserve = supplyBase;
        quoteReserve = quoteDeposit_;
        live = true;
    }

    function decimals() public pure override returns (uint8) {
        return 18;
    }

    function feeBps() external pure returns (uint256) {
        return TamtryMath.FEE_BPS;
    }

    /// Launchpad, dev, holder, buyback, in percent of the fee. Not settable.
    function feeSplits() external pure returns (uint256, uint256, uint256, uint256) {
        return (TamtryMath.SPLIT_PROTOCOL, TamtryMath.SPLIT_CREATOR, TamtryMath.SPLIT_HOLDER, TamtryMath.SPLIT_BUYBACK);
    }

    /// Settled plus unsettled holder quote, before the pot cap.
    function accrued(address account) external view returns (uint256) {
        Holder storage h = holders[account];
        return h.pending + _accrual(h);
    }

    function swap(Side side, uint256 amountIn, uint256 minOut, uint256 deadline) external nonReentrant whenLive {
        if (ITamtryPause(factory).paused()) revert Paused();
        if (block.timestamp > deadline) revert DeadlineExpired();
        if (side == Side.Buy) {
            _buy(amountIn, minOut);
        } else {
            _sell(amountIn, minOut);
        }
    }

    function claimHolder() external nonReentrant whenLive {
        uint256 owedBefore = holderOwed;
        uint256 pay = _claimHolder(msg.sender);
        if (pay > owedBefore) revert Insolvent();
        _pushQuote(msg.sender, pay);
        _requireBacked();
        emit HolderClaimed(msg.sender, pay);
    }

    function claimCreator() external nonReentrant whenLive {
        if (msg.sender != creator) revert Unauthorized();
        uint256 pay = creatorOwed;
        if (pay == 0) revert NothingOwed();
        uint256 protocolBefore = protocolOwed;
        uint256 holderBefore = holderOwed;
        uint256 buybackBefore = buybackOwed;
        creatorOwed = 0;
        if (protocolOwed != protocolBefore || holderOwed != holderBefore || buybackOwed != buybackBefore) {
            revert Insolvent();
        }
        _pushQuote(msg.sender, pay);
        _requireBacked();
        emit CreatorClaimed(msg.sender, pay);
    }

    /// Buys with the buyback chest only and burns the coins. No 3% fee.
    /// Spends `min(maxIn, buybackOwed, 1% of quoteReserve)` in one shot, or reverts.
    /// At most one crank per `CRANK_INTERVAL_SECS`. The cap keeps the price move
    /// of one crank below the round-trip trade fee, so an atomic buy-crank-sell
    /// sandwich loses money, and the interval stops many capped cranks from
    /// being chained in one transaction or one block.
    function crankBuyback(uint256 maxIn, uint256 minOut, uint256 deadline) external nonReentrant whenLive {
        if (block.timestamp > deadline) revert DeadlineExpired();
        if (maxIn == 0) revert ZeroAmount();
        if (coinReserve == 0 || quoteReserve == 0) revert EmptyReserve();
        if (lastCrankAt != 0 && block.timestamp < lastCrankAt + TamtryMath.CRANK_INTERVAL_SECS) {
            revert CrankTooSoon();
        }
        uint256 quoteIn = maxIn < buybackOwed ? maxIn : buybackOwed;
        if (quoteIn == 0) revert NothingOwed();
        uint256 cap = TamtryMath.crankCap(quoteReserve);
        if (quoteIn > cap) quoteIn = cap;
        if (quoteIn == 0) revert ZeroAmount();
        lastCrankAt = block.timestamp;
        uint256 protocolBefore = protocolOwed;
        uint256 creatorBefore = creatorOwed;
        uint256 holderBefore = holderOwed;
        uint256 indexBefore = holderIndex;
        uint256 burned = TamtryMath.cpOut(coinReserve, quoteReserve, quoteIn);
        if (burned == 0) revert ZeroAmount();
        if (burned < minOut) revert Slippage();
        coinReserve -= burned;
        quoteReserve += quoteIn;
        buybackOwed -= quoteIn;
        if (protocolOwed != protocolBefore || creatorOwed != creatorBefore || holderOwed != holderBefore) {
            revert Insolvent();
        }
        if (holderIndex != indexBefore) revert Insolvent();
        _burn(address(this), burned);
        _requireBacked();
        emit Buyback(msg.sender, quoteIn, burned);
    }

    /// Moves only the launchpad 20%. Dev, holder, and buyback stay on the pool.
    function withdrawProtocol(address to) external nonReentrant whenLive {
        if (msg.sender != feeMultisig) revert Unauthorized();
        if (to == address(0) || to == address(this)) revert ZeroAddress();
        uint256 pay = protocolOwed;
        if (pay == 0) revert NothingOwed();
        uint256 creatorBefore = creatorOwed;
        uint256 holderBefore = holderOwed;
        uint256 buybackBefore = buybackOwed;
        protocolOwed = 0;
        if (creatorOwed != creatorBefore || holderOwed != holderBefore || buybackOwed != buybackBefore) {
            revert Insolvent();
        }
        _pushQuote(to, pay);
        _requireBacked();
        emit ProtocolWithdrawn(to, pay);
    }

    /// Neutral record for `account`. A second call leaves an existing record as it is.
    /// The pool, the factory, and the zero address are not holders.
    function openHolder(address account) external nonReentrant whenLive {
        if (!_isHolder(account)) revert NotAHolder();
        Holder storage h = holders[account];
        if (h.exists) return;
        h.exists = true;
        h.weightBps = uint64(TamtryMath.WEIGHT_ONE_BPS);
        h.indexPaid = holderIndex;
        emit HolderOpened(account);
    }

    function transfer(address to, uint256 value) public override nonReentrant whenLive returns (bool) {
        return super.transfer(to, value);
    }

    function transferFrom(address from, address to, uint256 value)
        public
        override
        nonReentrant
        whenLive
        returns (bool)
    {
        return super.transferFrom(from, to, value);
    }

    function approve(address spender, uint256 value) public override nonReentrant whenLive returns (bool) {
        return super.approve(spender, value);
    }

    receive() external payable {
        revert EthNotAccepted();
    }

    function _buy(uint256 amountIn, uint256 minOut) private {
        TamtryMath.BuyQuote memory q = TamtryMath.buy(coinReserve, quoteReserve, amountIn);
        if (q.coinOut < minOut) revert Slippage();
        coinReserve -= q.coinOut;
        quoteReserve += q.quoteIntoPool;
        // Checkpoint the buyer at the post-trade balance before the holder fee is shared.
        _transfer(address(this), msg.sender, q.coinOut);
        _applySplit(q.fee, q.protocol, q.creatorShare, q.holder, q.buyback);
        _pullQuote(msg.sender, amountIn);
        _requireBacked();
        emit Swap(msg.sender, Side.Buy, amountIn, q.coinOut, q.fee);
    }

    function _sell(uint256 amountIn, uint256 minOut) private {
        if (holders[msg.sender].balance < amountIn) revert InsufficientBalance();
        TamtryMath.SellQuote memory q = TamtryMath.sell(coinReserve, quoteReserve, amountIn);
        if (q.quoteToUser < minOut) revert Slippage();
        coinReserve += amountIn;
        quoteReserve -= q.quoteGross;
        // Seller is reduced, and the remaining weight is refreshed, before the fee is shared.
        _transfer(msg.sender, address(this), amountIn);
        _applySplit(q.fee, q.protocol, q.creatorShare, q.holder, q.buyback);
        _pushQuote(msg.sender, q.quoteToUser);
        _requireBacked();
        emit Swap(msg.sender, Side.Sell, amountIn, q.quoteToUser, q.fee);
    }

    function _applySplit(uint256 fee, uint256 protocol, uint256 creatorPart, uint256 holder, uint256 buyback) private {
        if (protocol + creatorPart + holder + buyback != fee) revert Insolvent();
        protocolOwed += protocol;
        creatorOwed += creatorPart;
        buybackOwed += buyback;
        _creditHolder(holder);
    }

    /// Dust that does not fit the index stays in the holder pot.
    function _creditHolder(uint256 fee) private {
        holderOwed += fee;
        uint256 pile = holderUnallocated + fee;
        if (holderWeighted == 0 || pile == 0) {
            holderUnallocated = pile;
            return;
        }
        uint256 increment = Math.mulDiv(pile, TamtryMath.INDEX_PRECISION, holderWeighted);
        if (increment == 0) {
            holderUnallocated = pile;
            return;
        }
        uint256 represented = Math.mulDiv(increment, holderWeighted, TamtryMath.INDEX_PRECISION);
        if (represented > pile) revert Overflow();
        holderUnallocated = pile - represented;
        holderIndex += increment;
    }

    function _claimHolder(address account) private returns (uint256 pay) {
        Holder storage h = holders[account];
        _settle(h);
        if (h.balance == 0) {
            _setPosition(h, 0, 0, 0);
        } else {
            uint64 since = h.holdSince;
            uint256 weight = TamtryMath.holdWeightBps(TamtryMath.elapsed(since, block.timestamp));
            _setPosition(h, h.balance, weight, since);
        }
        if (holderUnallocated > holderOwed) holderUnallocated = holderOwed;
        uint256 room = holderOwed - holderUnallocated;
        pay = h.pending < room ? h.pending : room;
        holderOwed -= pay;
        h.pending -= pay;
        uint256 roomLeft = room - pay;
        if (h.pending > roomLeft) h.pending = roomLeft;
        if (holderUnallocated > holderOwed) holderUnallocated = holderOwed;
        if (pay == 0) revert NothingOwed();
    }

    function _accrual(Holder storage h) private view returns (uint256) {
        if (h.balance == 0 || h.weightBps == 0) return 0;
        if (holderIndex < h.indexPaid) revert Overflow();
        uint256 delta = holderIndex - h.indexPaid;
        if (delta == 0) return 0;
        return Math.mulDiv(delta, h.balance * uint256(h.weightBps), TamtryMath.INDEX_PRECISION);
    }

    function _settle(Holder storage h) private {
        h.pending += _accrual(h);
        h.indexPaid = holderIndex;
    }

    function _setPosition(Holder storage h, uint256 balance, uint256 weight, uint64 since) private {
        uint256 oldShares = h.balance * uint256(h.weightBps);
        uint256 newShares = balance * weight;
        holderWeighted = holderWeighted - oldShares + newShares;
        h.balance = balance;
        h.weightBps = uint64(weight);
        h.holdSince = since;
        h.indexPaid = holderIndex;
        h.exists = true;
    }

    function _checkpointSend(address account, uint256 amount) private {
        Holder storage h = holders[account];
        _settle(h);
        if (h.balance < amount) revert InsufficientBalance();
        uint256 newBalance = h.balance - amount;
        if (newBalance == 0) {
            _setPosition(h, 0, 0, 0);
        } else {
            uint64 since = h.holdSince;
            uint256 weight = TamtryMath.holdWeightBps(TamtryMath.elapsed(since, block.timestamp));
            _setPosition(h, newBalance, weight, since);
        }
    }

    /// The hold start moves to the balance-weighted average of the old start
    /// and now. Incoming coins bring zero hold time, so dust barely moves an
    /// established holder's clock, and a large top-up of an aged dust bag lands
    /// close to 1x.
    function _checkpointReceive(address account, uint256 amount) private {
        Holder storage h = holders[account];
        _settle(h);
        uint256 newBalance = h.balance + amount;
        uint256 oldElapsed = h.balance == 0 ? 0 : TamtryMath.elapsed(h.holdSince, block.timestamp);
        (uint64 since, uint256 heldFor) = TamtryMath.clockAfterIncrease(h.balance, oldElapsed, newBalance, _now());
        _setPosition(h, newBalance, TamtryMath.holdWeightBps(heldFor), since);
    }

    function _update(address from, address to, uint256 value) internal override {
        if (from != address(0) && to != address(0) && from != to && value != 0) {
            if (_isHolder(from)) {
                if (holders[from].balance != balanceOf(from)) revert Insolvent();
                _checkpointSend(from, value);
            }
            if (_isHolder(to)) {
                if (holders[to].balance != balanceOf(to)) revert Insolvent();
                _checkpointReceive(to, value);
            }
        }
        super._update(from, to, value);
    }

    function _isHolder(address account) private view returns (bool) {
        return account != address(this) && account != factory && account != address(0);
    }

    function _now() private view returns (uint64) {
        if (block.timestamp > type(uint64).max) revert Overflow();
        return uint64(block.timestamp);
    }

    function _pullQuote(address from, uint256 amount) private {
        uint256 beforeBal = IERC20(quoteAsset).balanceOf(address(this));
        IERC20(quoteAsset).safeTransferFrom(from, address(this), amount);
        if (IERC20(quoteAsset).balanceOf(address(this)) - beforeBal != amount) revert FeeOnTransfer();
    }

    function _pushQuote(address to, uint256 amount) private {
        uint256 beforeBal = IERC20(quoteAsset).balanceOf(address(this));
        IERC20(quoteAsset).safeTransfer(to, amount);
        if (beforeBal - IERC20(quoteAsset).balanceOf(address(this)) != amount) revert FeeOnTransfer();
    }

    function _requireBacked() private view {
        if (balanceOf(address(this)) < coinReserve) revert Insolvent();
        uint256 need = quoteReserve + protocolOwed + creatorOwed + holderOwed + buybackOwed;
        if (IERC20(quoteAsset).balanceOf(address(this)) < need) revert Insolvent();
    }
}
