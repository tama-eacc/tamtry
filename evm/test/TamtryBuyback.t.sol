// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {Fixture} from "./Fixture.sol";
import {TamtryCoin} from "../src/TamtryCoin.sol";
import {TamtryMath} from "../src/TamtryMath.sol";
import {CrankTooSoon} from "../src/TamtryErrors.sol";

/// Regression tests for the buyback sandwich found in the internal review.
/// Before the fix, one transaction could buy, crank the whole chest with
/// `minOut = 0`, and sell, keeping most of the chest.
contract TamtryBuybackTest is Fixture {
    TamtryCoin internal coin;

    function setUp() public override {
        super.setUp();
        coin = _ethCoin();
        _fund(alice, coin, 1000 ether);
        _fund(bob, coin, 1000 ether);
        // Volume fills the buyback chest well past 1% of the quote reserve.
        for (uint256 i; i < 40; ++i) {
            vm.prank(alice);
            coin.swap(TamtryCoin.Side.Buy, 20 ether, 0, block.timestamp);
            uint256 bal = coin.balanceOf(alice);
            vm.prank(alice);
            coin.swap(TamtryCoin.Side.Sell, bal, 0, block.timestamp);
        }
        assertGt(coin.buybackOwed(), coin.quoteReserve());
    }

    function test_crankSpendsAtMostOnePercentOfQuoteReserve() public {
        uint256 q0 = coin.quoteReserve();
        uint256 chest = coin.buybackOwed();
        coin.crankBuyback(type(uint256).max, 0, block.timestamp);
        assertEq(chest - coin.buybackOwed(), TamtryMath.crankCap(q0));
        assertEq(coin.quoteReserve(), q0 + TamtryMath.crankCap(q0));
    }

    function test_secondCrankInsideIntervalReverts() public {
        coin.crankBuyback(type(uint256).max, 0, block.timestamp);
        vm.expectRevert(CrankTooSoon.selector);
        coin.crankBuyback(type(uint256).max, 0, block.timestamp);
        vm.warp(block.timestamp + TamtryMath.CRANK_INTERVAL_SECS - 1);
        vm.expectRevert(CrankTooSoon.selector);
        coin.crankBuyback(type(uint256).max, 0, block.timestamp);
        vm.warp(block.timestamp + 1);
        coin.crankBuyback(type(uint256).max, 0, block.timestamp);
    }

    function test_buyCrankSellSandwichIsNotProfitable() public {
        uint256[4] memory sizes = [uint256(1 ether), 10 ether, 30 ether, 300 ether];
        for (uint256 i; i < sizes.length; ++i) {
            uint256 snap = vm.snapshotState();
            uint256 start = weth.balanceOf(bob);
            vm.startPrank(bob);
            coin.swap(TamtryCoin.Side.Buy, sizes[i], 0, block.timestamp);
            coin.crankBuyback(type(uint256).max, 0, block.timestamp);
            coin.swap(TamtryCoin.Side.Sell, coin.balanceOf(bob), 0, block.timestamp);
            vm.stopPrank();
            assertLt(weth.balanceOf(bob), start, "sandwich must lose money");
            vm.revertToState(snap);
        }
    }

    function testFuzz_buyCrankSellSandwichIsNotProfitable(uint256 size) public {
        size = bound(size, 1e12, 900 ether);
        uint256 start = weth.balanceOf(bob);
        vm.startPrank(bob);
        coin.swap(TamtryCoin.Side.Buy, size, 0, block.timestamp);
        coin.crankBuyback(type(uint256).max, 0, block.timestamp);
        coin.swap(TamtryCoin.Side.Sell, coin.balanceOf(bob), 0, block.timestamp);
        vm.stopPrank();
        assertLt(weth.balanceOf(bob), start);
    }
}
