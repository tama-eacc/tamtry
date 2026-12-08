// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {TamtryCoin} from "../src/TamtryCoin.sol";
import {NothingOwed, NotAHolder} from "../src/TamtryErrors.sol";
import {Math} from "@openzeppelin/contracts/utils/math/Math.sol";
import {TamtryMath} from "../src/TamtryMath.sol";
import {Fixture} from "./Fixture.sol";

contract TamtryHolderTest is Fixture {
    TamtryCoin internal coin;
    uint256 internal t0;

    function setUp() public override {
        super.setUp();
        t0 = block.timestamp;
        coin = _ethCoin();
        _fund(alice, coin, 100 ether);
        _fund(bob, coin, 100 ether);
        _fund(carol, coin, 100 ether);
    }

    function test_transferResetsRecipientClockAndKeepsSenderClock() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 2 ether, 1, block.timestamp);
        uint256 moved = coin.balanceOf(alice) / 2;
        vm.warp(t0 + 30 days);
        vm.prank(alice);
        coin.transfer(bob, moved);

        (uint256 aliceBal,,, uint64 aliceWeight, uint64 aliceSince,) = _h(alice);
        (uint256 bobBal,,, uint64 bobWeight, uint64 bobSince,) = _h(bob);
        assertEq(aliceBal, coin.balanceOf(alice));
        assertEq(bobBal, moved);
        assertEq(bobBal, coin.balanceOf(bob));
        assertEq(aliceSince, uint64(t0));
        assertEq(aliceWeight, 20_000);
        assertEq(bobSince, uint64(block.timestamp));
        assertEq(bobWeight, 10_000);
        assertTrue(bobSince != aliceSince);
    }

    function test_addingBalanceAveragesTheHoldClock() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        (,,, uint64 weight, uint64 since,) = _h(alice);
        assertEq(weight, 10_000);
        assertEq(since, uint64(t0));
        uint256 accruedBefore = coin.accrued(alice);
        assertGt(accruedBefore, 0);
        vm.warp(t0 + 30 days);
        (,,, weight, since,) = _h(alice);
        assertEq(weight, 10_000);
        assertEq(since, uint64(t0));
        uint256 oldBal = coin.balanceOf(alice);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        uint256 bal;
        uint256 pending;
        (bal, pending,, weight, since,) = _h(alice);
        assertEq(bal, coin.balanceOf(alice));
        // Balance-weighted start: old coins keep their 30 days, new coins bring 0.
        uint256 heldFor = Math.mulDiv(oldBal, 30 days, bal, Math.Rounding.Ceil);
        assertEq(since, uint64(block.timestamp - heldFor));
        assertEq(uint256(weight), TamtryMath.holdWeightBps(heldFor));
        assertGt(uint256(weight), 10_000);
        assertLt(uint256(weight), 20_000);
        assertGe(pending, accruedBefore);

        uint64 kept = since;
        uint256 sellIn = bal / 4;
        vm.warp(block.timestamp + 2 hours);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Sell, sellIn, 1, block.timestamp);
        (,,, weight, since,) = _h(alice);
        assertEq(since, kept);
        assertGt(uint256(weight), 10_000);
        assertLt(uint256(weight), 20_000);
    }

    function test_zeroBalanceClearsTheClock() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        uint256 accruedBefore = coin.accrued(alice);
        uint256 amount = coin.balanceOf(alice);
        vm.warp(t0 + 30 days);
        vm.prank(alice);
        coin.transfer(bob, amount);
        (uint256 bal, uint256 pending,, uint64 weight, uint64 since,) = _h(alice);
        assertEq(bal, 0);
        assertEq(since, 0);
        assertEq(weight, 0);
        assertGe(pending, accruedBefore);
        uint256 paidTo = weth.balanceOf(alice);
        vm.prank(alice);
        coin.claimHolder();
        assertGt(weth.balanceOf(alice), paidTo);
        assertEq(coin.accrued(alice), 0);
    }

    function test_selfTransferDoesNotResetTheClock() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        vm.warp(t0 + 5 days);
        uint256 amount = coin.balanceOf(alice) / 5;
        vm.prank(alice);
        coin.transfer(alice, amount);
        (,,, uint64 weight, uint64 since,) = _h(alice);
        assertEq(since, uint64(t0));
        assertEq(weight, 10_000);
    }

    function test_claimsAtTwoXNeverExceedThePot() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        vm.prank(bob);
        coin.swap(TamtryCoin.Side.Buy, 4 ether, 1, block.timestamp);
        uint256 potAfterBuys = coin.holderOwed();
        uint256 aliceRight = coin.accrued(alice);
        uint256 bobRight = coin.accrued(bob);
        assertLe(aliceRight + bobRight, potAfterBuys + 1);

        vm.warp(t0 + 30 days);
        uint256 aliceBefore = weth.balanceOf(alice);
        vm.prank(alice);
        coin.claimHolder();
        uint256 alicePaid = weth.balanceOf(alice) - aliceBefore;
        assertLe(alicePaid, potAfterBuys);
        (,,, uint64 aliceWeight, uint64 aliceSince,) = _h(alice);
        assertEq(aliceWeight, 20_000);
        assertEq(aliceSince, uint64(t0));

        uint256 bobStill = coin.accrued(bob);
        uint256 bobBefore = weth.balanceOf(bob);
        vm.prank(bob);
        coin.claimHolder();
        uint256 bobPaid = weth.balanceOf(bob) - bobBefore;
        assertEq(bobPaid, bobStill);
        assertLe(alicePaid + bobPaid, potAfterBuys);
        (,,, uint64 bobWeight,,) = _h(bob);
        assertEq(bobWeight, 20_000);

        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 2 ether, 1, block.timestamp);
        (,,, aliceWeight, aliceSince,) = _h(alice);
        assertLt(aliceWeight, 20_000);
        assertGt(aliceSince, uint64(t0));
        assertLt(aliceSince, uint64(block.timestamp));
        (,,, bobWeight,,) = _h(bob);
        assertEq(bobWeight, 20_000);

        uint256 aliceBeforeFee = coin.accrued(alice);
        uint256 bobBeforeFee = coin.accrued(bob);
        vm.prank(carol);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        uint256 gainAlice = coin.accrued(alice) - aliceBeforeFee;
        uint256 gainBob = coin.accrued(bob) - bobBeforeFee;
        uint256 aliceCoins = coin.balanceOf(alice);
        uint256 bobCoins = coin.balanceOf(bob);
        assertGt(gainAlice, 0);
        assertGt(gainBob, 0);
        assertGt(gainBob * aliceCoins, gainAlice * bobCoins);

        uint256 pot = coin.holderOwed();
        uint256 sum = coin.accrued(alice) + coin.accrued(bob) + coin.accrued(carol);
        assertLe(sum, pot + 1);
        uint256 paid;
        paid += _claim(alice);
        paid += _claim(bob);
        paid += _claim(carol);
        assertLe(paid, pot);
        vm.prank(alice);
        vm.expectRevert(NothingOwed.selector);
        coin.claimHolder();
    }

    function test_openHolderIsNeutralAndPoolIsNotAHolder() public {
        uint256 weighted = coin.holderWeighted();
        coin.openHolder(bob);
        coin.openHolder(bob);
        (uint256 bal, uint256 pending, uint256 indexPaid, uint64 weight, uint64 since, bool exists) = _h(bob);
        assertTrue(exists);
        assertEq(bal, 0);
        assertEq(pending, 0);
        assertEq(weight, 10_000);
        assertEq(since, 0);
        assertEq(indexPaid, coin.holderIndex());
        assertEq(coin.holderWeighted(), weighted);
        vm.expectRevert(NothingOwed.selector);
        vm.prank(bob);
        coin.claimHolder();

        vm.expectRevert(NotAHolder.selector);
        coin.openHolder(address(coin));
        vm.expectRevert(NotAHolder.selector);
        coin.openHolder(address(factory));
        vm.expectRevert(NotAHolder.selector);
        coin.openHolder(address(0));

        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        uint256 gift = coin.balanceOf(alice) / 3;
        vm.prank(alice);
        coin.transfer(address(factory), gift);
        (uint256 factoryBal,,,,,) = _h(address(factory));
        assertEq(factoryBal, 0);
        assertEq(coin.balanceOf(address(factory)), gift);
        (uint256 poolBal,,,,,) = _h(address(coin));
        assertEq(poolBal, 0);
    }

    function test_pastFeesStayOnTheOldCheckpoint() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        uint256 atOne = coin.accrued(alice);
        vm.warp(t0 + 30 days);
        uint256 before = weth.balanceOf(alice);
        vm.prank(alice);
        coin.claimHolder();
        assertEq(weth.balanceOf(alice) - before, atOne);
        (,,, uint64 weight,,) = _h(alice);
        assertEq(weight, 20_000);
    }

    /// Before the fix any incoming transfer, even 1 wei, reset the recipient
    /// to 1x. Dust now moves the clock by about `held * dust / balance`.
    function test_dustCannotResetALongHoldersClock() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 2 ether, 1, block.timestamp);
        vm.prank(bob);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        vm.warp(t0 + 31 days);
        for (uint256 i = 0; i < 50; i++) {
            vm.prank(bob);
            coin.transfer(alice, 1);
        }
        (uint256 bal,,, uint64 weight, uint64 since,) = _h(alice);
        assertEq(bal, coin.balanceOf(alice));
        assertEq(weight, 20_000);
        // 50 wei against a balance of ~1e24 atoms does not move the start at all.
        assertEq(uint256(since), t0);

        // A larger gift moves the clock in proportion: doubling the balance
        // halves the hold time.
        uint256 aliceBal = coin.balanceOf(alice);
        uint256 bobAll = coin.balanceOf(bob);
        vm.prank(bob);
        coin.transfer(alice, bobAll);
        (bal,,, weight, since,) = _h(alice);
        uint256 heldFor = Math.mulDiv(aliceBal, block.timestamp - t0, bal, Math.Rounding.Ceil);
        assertEq(uint256(block.timestamp) - uint256(since), heldFor);
        assertLt(heldFor, 31 days);
        assertEq(uint256(weight), TamtryMath.holdWeightBps(block.timestamp - uint256(since)));
    }

    /// An aged dust bag topped up with a large buy must not get 2x on the new coins.
    function test_agedDustPlusLargeBuyStaysNearOneX() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 0.001 ether, 1, block.timestamp);
        vm.warp(t0 + 60 days);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 50 ether, 1, block.timestamp);
        (,,, uint64 weight,,) = _h(alice);
        assertLt(uint256(weight), 10_100);
    }

    function testFuzz_incomingCoinsNeverRaiseTheHoldTime(uint256 gift, uint256 waitSecs) public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        vm.prank(bob);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        waitSecs = bound(waitSecs, 0, 90 days);
        vm.warp(t0 + waitSecs);
        gift = bound(gift, 1, coin.balanceOf(bob));
        uint256 before = coin.balanceOf(alice);
        vm.prank(bob);
        coin.transfer(alice, gift);
        (uint256 bal,,, uint64 weight, uint64 since,) = _h(alice);
        uint256 heldFor = block.timestamp - uint256(since);
        assertLe(heldFor, waitSecs);
        assertEq(heldFor, Math.mulDiv(before, waitSecs, bal, Math.Rounding.Ceil));
        assertEq(uint256(weight), TamtryMath.holdWeightBps(heldFor));
    }

    function _h(address account)
        internal
        view
        returns (uint256 bal, uint256 pending, uint256 indexPaid, uint64 weight, uint64 since, bool exists)
    {
        return coin.holders(account);
    }

    function _claim(address account) internal returns (uint256 paid) {
        uint256 before = weth.balanceOf(account);
        uint256 owed = coin.holderOwed();
        vm.prank(account);
        coin.claimHolder();
        paid = weth.balanceOf(account) - before;
        assertLe(paid, owed);
    }
}
