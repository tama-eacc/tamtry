// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {Test} from "forge-std/Test.sol";
import {Math} from "@openzeppelin/contracts/utils/math/Math.sol";
import {TamtryMath} from "../src/TamtryMath.sol";
import {BadSupply, EmptyReserve, KInvariant, ZeroAmount} from "../src/TamtryErrors.sol";

contract TamtryMathTest is Test {
    function test_buyVectorMatchesSolana() public pure {
        TamtryMath.BuyQuote memory q = TamtryMath.buy(1000, 1000, 100);
        assertEq(q.fee, 3);
        assertEq(q.quoteIntoPool, 97);
        assertEq(q.coinOut, 88);
        assertEq(q.protocol + q.creatorShare + q.holder + q.buyback, 3);
        assertTrue(uint256(1000 - 88) * uint256(1000 + 97) >= 1000 * 1000);
    }

    function test_sellVectorKeepsK() public pure {
        TamtryMath.SellQuote memory q = TamtryMath.sell(1000, 1000, 100);
        assertEq(q.quoteGross, 90);
        assertEq(q.fee, 2);
        assertEq(q.quoteToUser, 88);
        assertEq(q.quoteToUser + q.fee, q.quoteGross);
        assertEq(q.protocol + q.creatorShare + q.holder + q.buyback, q.fee);
        assertTrue(uint256(1100) * uint256(910) >= 1000 * 1000);
    }

    function test_splitDustGoesToBuyback() public pure {
        (uint256 p, uint256 c, uint256 h, uint256 b) = TamtryMath.splitFee(1);
        assertEq(p, 0);
        assertEq(c, 0);
        assertEq(h, 0);
        assertEq(b, 1);
        (p, c, h, b) = TamtryMath.splitFee(7);
        assertEq(p, 1);
        assertEq(c, 1);
        assertEq(h, 2);
        assertEq(b, 3);
        (p, c, h, b) = TamtryMath.splitFee(33);
        assertEq(p, 6);
        assertEq(c, 6);
        assertEq(h, 9);
        assertEq(b, 12);
    }

    function test_feeIsThreePercentRoundedDown() public pure {
        assertEq(TamtryMath.quoteFee(0), 0);
        assertEq(TamtryMath.quoteFee(1), 0);
        assertEq(TamtryMath.quoteFee(33), 0);
        assertEq(TamtryMath.quoteFee(34), 1);
        assertEq(TamtryMath.quoteFee(10_000), 300);
        assertEq(TamtryMath.FEE_BPS, 300);
        assertEq(
            TamtryMath.SPLIT_PROTOCOL + TamtryMath.SPLIT_CREATOR + TamtryMath.SPLIT_HOLDER + TamtryMath.SPLIT_BUYBACK,
            100
        );
    }

    function test_supplyBounds() public pure {
        assertEq(TamtryMath.baseSupply(1_000_000), 1_000_000 * 1e18);
        assertEq(TamtryMath.baseSupply(1_000_000_000_000), 1_000_000_000_000 * 1e18);
    }

    function test_supplyRejectsOutOfRange() public {
        vm.expectRevert(BadSupply.selector);
        this.baseSupply(999_999);
        vm.expectRevert(BadSupply.selector);
        this.baseSupply(1_000_000_000_001);
    }

    function test_nameAndTickerStoredForm() public pure {
        assertTrue(TamtryMath.identityIsStoredForm("doge coin", "DOGE"));
        assertTrue(TamtryMath.identityIsStoredForm("a", "A"));
        assertTrue(TamtryMath.identityIsStoredForm("0123456789abcdef0123456789abcdef", "A1B2C3D4E5"));
        assertFalse(TamtryMath.identityIsStoredForm("Doge Coin", "DOGE"));
        assertFalse(TamtryMath.identityIsStoredForm(" doge", "DOGE"));
        assertFalse(TamtryMath.identityIsStoredForm("doge ", "DOGE"));
        assertFalse(TamtryMath.identityIsStoredForm("", "DOGE"));
        assertFalse(TamtryMath.identityIsStoredForm("doge coin", "doge"));
        assertFalse(TamtryMath.identityIsStoredForm("doge coin", "DO GE"));
        assertFalse(TamtryMath.identityIsStoredForm("doge coin", ""));
        assertFalse(TamtryMath.validStoredName(unicode"café"));
        assertEq(bytes(unicode"café").length > 4, true);
    }

    function test_nameAndTickerLength() public pure {
        assertTrue(TamtryMath.validStoredName(_repeat("a", 32)));
        assertFalse(TamtryMath.validStoredName(_repeat("a", 33)));
        assertTrue(TamtryMath.validStoredTicker("ABCDEFGHIJ"));
        assertFalse(TamtryMath.validStoredTicker("ABCDEFGHIJK"));
    }

    function test_uriMatchesTheServerRule() public pure {
        assertTrue(TamtryMath.validUri("https://example.invalid/coin.json"));
        assertTrue(TamtryMath.validUri("https://launch.example.invalid/m"));
        assertTrue(TamtryMath.validUri("ipfs://cid"));
        string memory maxHttps = string.concat("https://", _repeat("a", 192));
        assertEq(bytes(maxHttps).length, 200);
        assertTrue(TamtryMath.validUri(maxHttps));
        assertFalse(TamtryMath.validUri(string.concat("https://", _repeat("a", 193))));
        assertFalse(TamtryMath.validUri(""));
        assertFalse(TamtryMath.validUri("a"));
        assertFalse(TamtryMath.validUri("http://example.invalid/a"));
        assertFalse(TamtryMath.validUri("https://"));
        assertFalse(TamtryMath.validUri("ipfs://"));
        assertFalse(TamtryMath.validUri("https://example.invalid/a b"));
        assertFalse(TamtryMath.validUri("https://user@example.invalid/a"));
        assertFalse(TamtryMath.validUri("https://example.invalid/a\"b"));
        assertFalse(TamtryMath.validUri("https://example.invalid/a<b"));
        assertFalse(TamtryMath.validUri("https://example.invalid/a>b"));
        assertFalse(TamtryMath.validUri("https://example.invalid/a\\b"));
        assertFalse(TamtryMath.validUri("https://example.invalid/a`b"));
        assertFalse(TamtryMath.validUri(unicode"https://example.invalid/café"));
    }

    function test_cooldownIs3600() public pure {
        assertTrue(TamtryMath.cooldownAllows(false, 0, 1));
        assertFalse(TamtryMath.cooldownAllows(true, 1_000, 1_000 + 3599));
        assertTrue(TamtryMath.cooldownAllows(true, 1_000, 1_000 + 3600));
        assertEq(TamtryMath.COOLDOWN_SECS, 3600);
        assertFalse(TamtryMath.cooldownAllows(true, type(uint256).max - 10, type(uint256).max));
    }

    function test_holdWeightCheckpoints() public pure {
        assertEq(TamtryMath.holdWeightBps(0), 10_000);
        assertEq(TamtryMath.holdWeightBps(TamtryMath.HOLD_HOUR_SECS - 1), 10_000);
        assertEq(TamtryMath.holdWeightBps(TamtryMath.HOLD_HOUR_SECS), 10_000);
        uint256 mid = TamtryMath.HOLD_HOUR_SECS + (TamtryMath.HOLD_MONTH_SECS - TamtryMath.HOLD_HOUR_SECS) / 2;
        assertEq(TamtryMath.holdWeightBps(mid), 15_000);
        assertEq(TamtryMath.holdWeightBps(TamtryMath.HOLD_MONTH_SECS), 20_000);
        assertEq(TamtryMath.holdWeightBps(TamtryMath.HOLD_MONTH_SECS + 10), 20_000);
        assertEq(TamtryMath.elapsed(0, 50), 0);
        assertEq(TamtryMath.elapsed(50, 40), 0);
        assertEq(TamtryMath.elapsed(50, 80), 30);
    }

    function test_suffixMask() public pure {
        assertTrue(TamtryMath.hasCoinSuffix(address(uint160(0x7a6c))));
        assertFalse(TamtryMath.hasCoinSuffix(address(uint160(0x7a6d))));
        assertTrue(TamtryMath.hasCoinSuffix(address(uint160(0xabc07a6c))));
    }

    function test_zeroInputsRevert() public {
        vm.expectRevert(EmptyReserve.selector);
        this.buy(0, 1, 1);
        vm.expectRevert(ZeroAmount.selector);
        this.buy(1, 1, 0);
        vm.expectRevert(ZeroAmount.selector);
        this.sell(1, 1, 0);
    }

    function testFuzz_splitSumsAndCappedPartiesStayAtMostFortyPercent(uint256 fee) public pure {
        (uint256 p, uint256 c, uint256 h, uint256 b) = TamtryMath.splitFee(fee);
        assertEq(p + c + h + b, fee);
        assertEq(p, Math.mulDiv(fee, 20, 100));
        assertEq(c, Math.mulDiv(fee, 20, 100));
        assertEq(h, Math.mulDiv(fee, 30, 100));
        assertEq(b, fee - p - c - h);
        assertGe(b, Math.mulDiv(fee, 30, 100));
        assertLe(p, Math.mulDiv(fee, 40, 100));
        assertLe(c, Math.mulDiv(fee, 40, 100));
        assertLe(h, Math.mulDiv(fee, 40, 100));
    }

    function testFuzz_kNeverDecreases(uint128 coinR, uint128 quoteR, uint128 amount, bool buying) public {
        uint256 c = bound(uint256(coinR), 1, type(uint128).max);
        uint256 q = bound(uint256(quoteR), 1, type(uint128).max);
        uint256 a = bound(uint256(amount), 1, type(uint128).max);
        if (buying) {
            try this.buy(c, q, a) returns (TamtryMath.BuyQuote memory bought) {
                assertEq(bought.fee, Math.mulDiv(a, 300, 10_000));
                assertEq(bought.quoteIntoPool + bought.fee, a);
                assertEq(bought.protocol + bought.creatorShare + bought.holder + bought.buyback, bought.fee);
                assertTrue(TamtryMath.kHolds(c, q, c - bought.coinOut, q + bought.quoteIntoPool));
                assertLe(bought.protocol, Math.mulDiv(bought.fee, 40, 100));
                assertLe(bought.creatorShare, Math.mulDiv(bought.fee, 40, 100));
                assertLe(bought.holder, Math.mulDiv(bought.fee, 40, 100));
            } catch (bytes memory err) {
                assertTrue(
                    bytes4(err) == ZeroAmount.selector || bytes4(err) == KInvariant.selector
                        || bytes4(err) == EmptyReserve.selector
                );
            }
        } else {
            try this.sell(c, q, a) returns (TamtryMath.SellQuote memory sold) {
                assertEq(sold.fee, Math.mulDiv(sold.quoteGross, 300, 10_000));
                assertEq(sold.quoteToUser + sold.fee, sold.quoteGross);
                assertEq(sold.protocol + sold.creatorShare + sold.holder + sold.buyback, sold.fee);
                assertTrue(TamtryMath.kHolds(c, q, c + a, q - sold.quoteGross));
                assertLe(sold.protocol, Math.mulDiv(sold.fee, 40, 100));
                assertLe(sold.creatorShare, Math.mulDiv(sold.fee, 40, 100));
                assertLe(sold.holder, Math.mulDiv(sold.fee, 40, 100));
            } catch (bytes memory err) {
                assertTrue(bytes4(err) == ZeroAmount.selector || bytes4(err) == KInvariant.selector);
            }
        }
    }

    function testFuzz_weightStaysBetweenOneAndTwo(uint256 held) public pure {
        held = bound(held, 0, 365 days * 10);
        uint256 w = TamtryMath.holdWeightBps(held);
        assertGe(w, 10_000);
        assertLe(w, 20_000);
        if (held < 3600) assertEq(w, 10_000);
        if (held >= 30 days) assertEq(w, 20_000);
    }

    function baseSupply(uint256 whole) external pure returns (uint256) {
        return TamtryMath.baseSupply(whole);
    }

    function buy(uint256 c, uint256 q, uint256 a) external pure returns (TamtryMath.BuyQuote memory) {
        return TamtryMath.buy(c, q, a);
    }

    function sell(uint256 c, uint256 q, uint256 a) external pure returns (TamtryMath.SellQuote memory) {
        return TamtryMath.sell(c, q, a);
    }

    function _repeat(string memory ch, uint256 n) internal pure returns (string memory out) {
        bytes memory one = bytes(ch);
        bytes memory b = new bytes(n);
        for (uint256 i; i < n; ++i) {
            b[i] = one[0];
        }
        out = string(b);
    }
}
