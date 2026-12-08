// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {Math} from "@openzeppelin/contracts/utils/math/Math.sol";
import {BadIdentity, BadSupply, BadUri, EmptyReserve, KInvariant, ZeroAmount} from "./TamtryErrors.sol";

/// Integer rules copied from the Solana program (`rules.rs`, `books.rs`).
/// Fee rates are constants. A creator cannot choose them.
library TamtryMath {
    uint256 internal constant FEE_BPS = 300;
    uint256 internal constant BPS_DENOMINATOR = 10_000;
    uint256 internal constant SPLIT_PROTOCOL = 20;
    uint256 internal constant SPLIT_CREATOR = 20;
    uint256 internal constant SPLIT_HOLDER = 30;
    uint256 internal constant SPLIT_BUYBACK = 30;
    uint256 internal constant MIN_WHOLE_SUPPLY = 1_000_000;
    uint256 internal constant MAX_WHOLE_SUPPLY = 1_000_000_000_000;
    uint256 internal constant DECIMAL_FACTOR = 1e18;
    uint256 internal constant COOLDOWN_SECS = 3600;
    uint256 internal constant MAX_NAME_LEN = 32;
    uint256 internal constant MAX_TICKER_LEN = 10;
    uint256 internal constant MAX_URI_LEN = 200;
    uint256 internal constant HOLD_HOUR_SECS = 3600;
    uint256 internal constant HOLD_MONTH_SECS = 30 * 24 * 3600;
    uint256 internal constant WEIGHT_ONE_BPS = 10_000;
    uint256 internal constant WEIGHT_TWO_BPS = 20_000;
    uint256 internal constant INDEX_PRECISION = 1e18;
    uint256 internal constant COIN_SUFFIX = 0x7a6c;
    /// One buyback crank spends at most 1% of the quote reserve. A 1% buy moves
    /// the spot price by about 2%, which is below the ~6% round-trip trade fee,
    /// so sandwiching a crank (buy, crank, sell) loses money.
    uint256 internal constant MAX_CRANK_BPS = 100;
    /// Minimum time between two buyback cranks on one coin. Chaining several
    /// capped cranks then needs the attacker to hold an open position for at
    /// least this long per step, exposed to ordinary trading.
    uint256 internal constant CRANK_INTERVAL_SECS = 600;

    struct BuyQuote {
        uint256 fee;
        uint256 quoteIntoPool;
        uint256 coinOut;
        uint256 protocol;
        uint256 creatorShare;
        uint256 holder;
        uint256 buyback;
    }

    struct SellQuote {
        uint256 quoteGross;
        uint256 fee;
        uint256 quoteToUser;
        uint256 protocol;
        uint256 creatorShare;
        uint256 holder;
        uint256 buyback;
    }

    function baseSupply(uint256 whole) internal pure returns (uint256) {
        if (whole < MIN_WHOLE_SUPPLY || whole > MAX_WHOLE_SUPPLY) revert BadSupply();
        return whole * DECIMAL_FACTOR;
    }

    /// Stored form only: trimmed, lowercased, printable ASCII, length 1..32.
    function validStoredName(string memory name) internal pure returns (bool) {
        bytes memory b = bytes(name);
        uint256 n = b.length;
        if (n < 1 || n > MAX_NAME_LEN) return false;
        if (b[0] == 0x20 || b[n - 1] == 0x20) return false;
        for (uint256 i; i < n; ++i) {
            bytes1 c = b[i];
            if (c < 0x20 || c > 0x7e) return false;
            if (c >= 0x41 && c <= 0x5a) return false;
        }
        return true;
    }

    /// Stored form only: ASCII `A-Z` and `0-9`, length 1..10.
    function validStoredTicker(string memory ticker) internal pure returns (bool) {
        bytes memory b = bytes(ticker);
        uint256 n = b.length;
        if (n < 1 || n > MAX_TICKER_LEN) return false;
        for (uint256 i; i < n; ++i) {
            bytes1 c = b[i];
            bool digit = c >= 0x30 && c <= 0x39;
            bool upper = c >= 0x41 && c <= 0x5a;
            if (!digit && !upper) return false;
        }
        return true;
    }

    function identityIsStoredForm(string memory name, string memory ticker) internal pure returns (bool) {
        return validStoredName(name) && validStoredTicker(ticker);
    }

    /// Same rule as `tamtry_message::metadata_uri_allowed`.
    /// Prefix is https:// or ipfs:// with a non-empty remainder, length 1..=200,
    /// every byte in 0x21..=0x7e, and none of at-sign, quote, angle brackets, backslash, or backtick.
    function validUri(string memory uri) internal pure returns (bool) {
        bytes memory b = bytes(uri);
        uint256 n = b.length;
        if (n < 1 || n > MAX_URI_LEN) return false;
        if (!_schemeWithRemainder(b, bytes("https://")) && !_schemeWithRemainder(b, bytes("ipfs://"))) return false;
        for (uint256 i; i < n; ++i) {
            bytes1 c = b[i];
            if (c < 0x21 || c > 0x7e) return false;
            if (c == 0x40 || c == 0x22 || c == 0x3c || c == 0x3e || c == 0x5c || c == 0x60) return false;
        }
        return true;
    }

    /// `prefix` matches and at least one byte follows it.
    function _schemeWithRemainder(bytes memory b, bytes memory prefix) private pure returns (bool) {
        if (b.length <= prefix.length) return false;
        for (uint256 i; i < prefix.length; ++i) {
            if (b[i] != prefix[i]) return false;
        }
        return true;
    }

    function requireIdentity(string memory name, string memory ticker) internal pure {
        if (!identityIsStoredForm(name, ticker)) revert BadIdentity();
    }

    function requireUri(string memory uri) internal pure {
        if (!validUri(uri)) revert BadUri();
    }

    /// `last` is ignored when `set` is false. Overflow refuses the launch.
    function cooldownAllows(bool set, uint256 last, uint256 nowTs) internal pure returns (bool) {
        if (!set) return true;
        if (last > type(uint256).max - COOLDOWN_SECS) return false;
        return nowTs >= last + COOLDOWN_SECS;
    }

    function hasCoinSuffix(address coin) internal pure returns (bool) {
        return uint160(coin) & 0xffff == COIN_SUFFIX;
    }

    /// Largest buyback spend allowed against `quoteReserve` in one crank.
    function crankCap(uint256 quoteReserve) internal pure returns (uint256) {
        return Math.mulDiv(quoteReserve, MAX_CRANK_BPS, BPS_DENOMINATOR);
    }

    function quoteFee(uint256 amount) internal pure returns (uint256) {
        return Math.mulDiv(amount, FEE_BPS, BPS_DENOMINATOR);
    }

    /// Remainder of 20/20/30/30 goes to buyback. The four parts sum to `fee`.
    function splitFee(uint256 fee)
        internal
        pure
        returns (uint256 protocol, uint256 creatorShare, uint256 holder, uint256 buyback)
    {
        protocol = Math.mulDiv(fee, SPLIT_PROTOCOL, 100);
        creatorShare = Math.mulDiv(fee, SPLIT_CREATOR, 100);
        holder = Math.mulDiv(fee, SPLIT_HOLDER, 100);
        buyback = fee - protocol - creatorShare - holder;
    }

    /// Under 1 hour: 1x. Linear to 2x at day 30. Day 30 and after: 2x.
    function holdWeightBps(uint256 heldSecs) internal pure returns (uint256) {
        if (heldSecs < HOLD_HOUR_SECS) return WEIGHT_ONE_BPS;
        if (heldSecs >= HOLD_MONTH_SECS) return WEIGHT_TWO_BPS;
        uint256 span = HOLD_MONTH_SECS - HOLD_HOUR_SECS;
        return WEIGHT_ONE_BPS + (WEIGHT_TWO_BPS - WEIGHT_ONE_BPS) * (heldSecs - HOLD_HOUR_SECS) / span;
    }

    /// A zero or backwards clock contributes 0 so a bad timestamp cannot mint weight.
    function elapsed(uint256 since, uint256 nowTs) internal pure returns (uint256) {
        if (since == 0 || nowTs <= since) return 0;
        return nowTs - since;
    }

    /// Hold start after a balance increase: the balance-weighted average of
    /// the old start and `nowTs`. Elapsed time scales by old/new balance and
    /// never exceeds the old elapsed time. It rounds up, so a stream of 1-wei
    /// transfers cannot shave a second off the clock each time.
    function clockAfterIncrease(uint256 oldBalance, uint256 oldElapsed, uint256 newBalance, uint64 nowTs)
        internal
        pure
        returns (uint64 since, uint256 heldFor)
    {
        if (newBalance == 0 || oldBalance == 0 || oldElapsed == 0) return (nowTs, 0);
        uint256 kept = oldBalance < newBalance ? oldBalance : newBalance;
        heldFor = Math.mulDiv(kept, oldElapsed, newBalance, Math.Rounding.Ceil);
        if (heldFor >= nowTs) return (nowTs, 0);
        since = nowTs - uint64(heldFor);
    }

    function mul512(uint256 a, uint256 b) internal pure returns (uint256 lo, uint256 hi) {
        assembly ("memory-safe") {
            let mm := mulmod(a, b, not(0))
            lo := mul(a, b)
            hi := sub(sub(mm, lo), lt(mm, lo))
        }
    }

    function kHolds(uint256 oldA, uint256 oldB, uint256 newA, uint256 newB) internal pure returns (bool) {
        (uint256 lo0, uint256 hi0) = mul512(oldA, oldB);
        (uint256 lo1, uint256 hi1) = mul512(newA, newB);
        if (hi1 != hi0) return hi1 > hi0;
        return lo1 >= lo0;
    }

    /// Floor output of a constant-product swap. `k` does not decrease.
    /// The Solana loop steps down by one until `k` holds. Floor division
    /// already satisfies that inequality, so this steps down at most once
    /// and reverts if it still fails. There is no unbounded loop.
    function cpOut(uint256 reserveOut, uint256 reserveIn, uint256 amountIn) internal pure returns (uint256 out) {
        if (reserveOut == 0 || reserveIn == 0 || amountIn == 0) return 0;
        uint256 denom = reserveIn + amountIn;
        out = Math.mulDiv(reserveOut, amountIn, denom);
        if (out == 0) return 0;
        if (out >= reserveOut) revert KInvariant();
        if (!kHolds(reserveOut, reserveIn, reserveOut - out, denom)) {
            unchecked {
                out -= 1;
            }
            if (out == 0 || !kHolds(reserveOut, reserveIn, reserveOut - out, denom)) revert KInvariant();
        }
    }

    /// Buy: 3% of quote in is the fee. 97% enters the pool. Coin out is priced on that 97%.
    function buy(uint256 coinReserve, uint256 quoteReserve, uint256 quoteIn) internal pure returns (BuyQuote memory q) {
        if (coinReserve == 0 || quoteReserve == 0) revert EmptyReserve();
        if (quoteIn == 0) revert ZeroAmount();
        q.fee = quoteFee(quoteIn);
        q.quoteIntoPool = quoteIn - q.fee;
        if (q.quoteIntoPool == 0) revert ZeroAmount();
        q.coinOut = cpOut(coinReserve, quoteReserve, q.quoteIntoPool);
        if (q.coinOut == 0) revert ZeroAmount();
        (q.protocol, q.creatorShare, q.holder, q.buyback) = splitFee(q.fee);
    }

    /// Sell: constant-product quote gross, then 3% of that gross is the fee.
    function sell(uint256 coinReserve, uint256 quoteReserve, uint256 coinIn)
        internal
        pure
        returns (SellQuote memory q)
    {
        if (coinReserve == 0 || quoteReserve == 0) revert EmptyReserve();
        if (coinIn == 0) revert ZeroAmount();
        q.quoteGross = cpOut(quoteReserve, coinReserve, coinIn);
        if (q.quoteGross == 0) revert ZeroAmount();
        q.fee = quoteFee(q.quoteGross);
        q.quoteToUser = q.quoteGross - q.fee;
        if (q.quoteToUser == 0) revert ZeroAmount();
        (q.protocol, q.creatorShare, q.holder, q.buyback) = splitFee(q.fee);
    }
}
