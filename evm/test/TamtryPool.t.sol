// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {TamtryCoin} from "../src/TamtryCoin.sol";
import {TamtryMath} from "../src/TamtryMath.sol";
import {
    CrankTooSoon,
    DeadlineExpired,
    EmptyReserve,
    InsufficientBalance,
    NothingOwed,
    Slippage,
    Unauthorized,
    ZeroAmount
} from "../src/TamtryErrors.sol";
import {Fixture} from "./Fixture.sol";

contract TamtryPoolTest is Fixture {
    TamtryCoin internal coin;

    function setUp() public override {
        super.setUp();
        coin = _ethCoin();
        _fund(alice, coin, 100 ether);
        _fund(bob, coin, 100 ether);
        _fund(creator, coin, 100 ether);
    }

    function test_buyAndSellTakeThreePercentAndKeepK() public {
        uint256 amount = 1 ether;
        uint256 fee = amount * 300 / 10_000;
        uint256 c0 = coin.coinReserve();
        uint256 q0 = coin.quoteReserve();
        uint256 aliceQuote = weth.balanceOf(alice);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, amount, 1, block.timestamp + 1 hours);
        assertEq(weth.balanceOf(alice), aliceQuote - amount);
        assertEq(coin.quoteReserve(), q0 + (amount - fee));
        assertEq(coin.protocolOwed() + coin.creatorOwed() + coin.holderOwed() + coin.buybackOwed(), fee);
        assertEq(coin.protocolOwed(), fee * 20 / 100);
        assertEq(coin.creatorOwed(), fee * 20 / 100);
        assertEq(coin.holderOwed(), fee * 30 / 100);
        assertEq(coin.buybackOwed(), fee * 30 / 100);
        assertTrue(_k(c0, q0, coin.coinReserve(), coin.quoteReserve()));
        uint256 bought = coin.balanceOf(alice);
        assertGt(bought, 0);
        assertEq(coin.balanceOf(address(coin)), coin.coinReserve());
        assertEq(coin.totalSupply(), SUPPLY);

        uint256 sellIn = bought / 2;
        c0 = coin.coinReserve();
        q0 = coin.quoteReserve();
        uint256 liabilities = _liabilities();
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Sell, sellIn, 1, block.timestamp + 1 hours);
        TamtryMath.SellQuote memory quoted = TamtryMath.sell(c0, q0, sellIn);
        assertEq(weth.balanceOf(alice), aliceQuote - amount + quoted.quoteToUser);
        assertEq(coin.quoteReserve(), q0 - quoted.quoteGross);
        assertEq(quoted.quoteToUser + quoted.fee, quoted.quoteGross);
        assertEq(quoted.fee, quoted.quoteGross * 300 / 10_000);
        assertTrue(_k(c0, q0, coin.coinReserve(), coin.quoteReserve()));
        assertEq(_liabilities(), liabilities - quoted.quoteToUser);
        assertEq(coin.totalSupply(), SUPPLY);
    }

    function test_smallBuyStillFollowsThePool() public {
        uint256[5] memory amounts = [uint256(34), 100, 333, 10_000, 1 ether];
        for (uint256 i; i < amounts.length; ++i) {
            uint256 amount = amounts[i];
            uint256 c0 = coin.coinReserve();
            uint256 q0 = coin.quoteReserve();
            TamtryMath.BuyQuote memory q = TamtryMath.buy(c0, q0, amount);
            vm.prank(bob);
            coin.swap(TamtryCoin.Side.Buy, amount, q.coinOut, block.timestamp);
            assertEq(coin.quoteReserve(), q0 + q.quoteIntoPool);
            assertEq(coin.coinReserve(), c0 - q.coinOut);
            assertTrue(_k(c0, q0, coin.coinReserve(), coin.quoteReserve()));
            assertEq(q.protocol + q.creatorShare + q.holder + q.buyback, q.fee);
            if (q.fee > 0) {
                assertLe(q.protocol * 100, q.fee * 40);
                assertLe(q.creatorShare * 100, q.fee * 40);
                assertLe(q.holder * 100, q.fee * 40);
            }
        }
    }

    function test_slippageDeadlineAndZeroDoNotMoveBooks() public {
        uint256 c0 = coin.coinReserve();
        uint256 q0 = coin.quoteReserve();
        uint256 bal = weth.balanceOf(alice);
        vm.startPrank(alice);
        vm.expectRevert(ZeroAmount.selector);
        coin.swap(TamtryCoin.Side.Buy, 0, 0, block.timestamp);
        TamtryMath.BuyQuote memory q = TamtryMath.buy(c0, q0, 1 ether);
        vm.expectRevert(Slippage.selector);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, q.coinOut + 1, block.timestamp);
        vm.expectRevert(DeadlineExpired.selector);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp - 1);
        vm.stopPrank();
        assertEq(coin.coinReserve(), c0);
        assertEq(coin.quoteReserve(), q0);
        assertEq(weth.balanceOf(alice), bal);
        assertEq(coin.balanceOf(alice), 0);
    }

    function test_crankBurnsSupplyAndChargesNoFee() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        uint256 chest = coin.buybackOwed();
        uint256 protocol = coin.protocolOwed();
        uint256 creatorOwed = coin.creatorOwed();
        uint256 holderPot = coin.holderOwed();
        uint256 supply = coin.totalSupply();
        uint256 c0 = coin.coinReserve();
        uint256 q0 = coin.quoteReserve();
        uint256 quoted = TamtryMath.cpOut(c0, q0, chest);
        TamtryMath.BuyQuote memory withFee = TamtryMath.buy(c0, q0, chest);
        assertGt(quoted, withFee.coinOut);

        vm.expectRevert(Slippage.selector);
        coin.crankBuyback(chest, quoted + 1, block.timestamp);
        assertEq(coin.buybackOwed(), chest);
        assertEq(coin.totalSupply(), supply);

        vm.expectRevert(ZeroAmount.selector);
        coin.crankBuyback(0, 1, block.timestamp);

        coin.crankBuyback(chest / 2, quoted == 0 ? 0 : 1, block.timestamp);
        // One crank per block.
        vm.expectRevert(CrankTooSoon.selector);
        coin.crankBuyback(1, 0, block.timestamp);
        vm.warp(block.timestamp + TamtryMath.CRANK_INTERVAL_SECS);
        // The call above may have used chest/2. Re-read and finish the chest exactly.
        uint256 left = coin.buybackOwed();
        c0 = coin.coinReserve();
        q0 = coin.quoteReserve();
        uint256 out = TamtryMath.cpOut(c0, q0, left);
        uint256 supplyNow = coin.totalSupply();
        coin.crankBuyback(left + 50, out, block.timestamp);
        assertEq(coin.buybackOwed(), 0);
        assertEq(coin.quoteReserve(), q0 + left);
        assertEq(coin.coinReserve(), c0 - out);
        assertEq(coin.totalSupply(), supplyNow - out);
        assertEq(coin.protocolOwed(), protocol);
        assertEq(coin.creatorOwed(), creatorOwed);
        assertEq(coin.holderOwed(), holderPot);
        assertTrue(_k(c0, q0, coin.coinReserve(), coin.quoteReserve()));
        vm.warp(block.timestamp + TamtryMath.CRANK_INTERVAL_SECS);
        vm.expectRevert(NothingOwed.selector);
        coin.crankBuyback(10, 1, block.timestamp);
        assertLt(coin.totalSupply(), supply);
    }

    function test_feeWithdrawerCannotTakeOtherShares() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 2 ether, 1, block.timestamp);
        uint256 protocol = coin.protocolOwed();
        uint256 creatorOwed = coin.creatorOwed();
        uint256 holderPot = coin.holderOwed();
        uint256 buyback = coin.buybackOwed();
        assertGt(protocol, 0);
        assertGt(creatorOwed, 0);
        assertGt(holderPot, 0);
        assertGt(buyback, 0);

        vm.prank(alice);
        vm.expectRevert(Unauthorized.selector);
        coin.withdrawProtocol(alice);
        vm.prank(bob);
        vm.expectRevert(Unauthorized.selector);
        coin.claimCreator();

        uint256 msBefore = weth.balanceOf(multisig);
        vm.prank(multisig);
        coin.withdrawProtocol(multisig);
        assertEq(weth.balanceOf(multisig) - msBefore, protocol);
        assertEq(coin.protocolOwed(), 0);
        assertEq(coin.creatorOwed(), creatorOwed);
        assertEq(coin.holderOwed(), holderPot);
        assertEq(coin.buybackOwed(), buyback);

        uint256 creatorBefore = weth.balanceOf(creator);
        vm.prank(creator);
        coin.claimCreator();
        assertEq(weth.balanceOf(creator) - creatorBefore, creatorOwed);
        assertEq(coin.creatorOwed(), 0);
        assertEq(coin.holderOwed(), holderPot);
        assertEq(coin.buybackOwed(), buyback);

        uint256 aliceBefore = weth.balanceOf(alice);
        uint256 owed = coin.holderOwed();
        vm.prank(alice);
        coin.claimHolder();
        uint256 paid = weth.balanceOf(alice) - aliceBefore;
        assertLe(paid, owed);
        assertGt(paid, 0);
        assertEq(coin.buybackOwed(), buyback);
        assertEq(coin.protocolOwed(), 0);

        uint256 out = TamtryMath.cpOut(coin.coinReserve(), coin.quoteReserve(), buyback);
        uint256 supply = coin.totalSupply();
        coin.crankBuyback(buyback, out, block.timestamp);
        assertEq(coin.buybackOwed(), 0);
        assertEq(coin.totalSupply(), supply - out);
        vm.prank(multisig);
        vm.expectRevert(NothingOwed.selector);
        coin.withdrawProtocol(multisig);
    }

    function test_noMintNoLiquidityWithdrawNoAdminSetters() public {
        uint256 supply = coin.totalSupply();
        bytes4[8] memory forbidden = [
            bytes4(keccak256("mint(address,uint256)")),
            bytes4(keccak256("burn(uint256)")),
            bytes4(keccak256("removeLiquidity(uint256)")),
            bytes4(keccak256("withdrawLiquidity(uint256)")),
            bytes4(keccak256("setFee(uint256)")),
            bytes4(keccak256("setCreator(address)")),
            bytes4(keccak256("pause()")),
            bytes4(keccak256("owner()"))
        ];
        for (uint256 i; i < forbidden.length; ++i) {
            (bool ok,) = address(coin).call(abi.encodePacked(forbidden[i]));
            assertFalse(ok);
        }
        assertEq(coin.totalSupply(), supply);
        assertEq(coin.feeBps(), 300);
        (uint256 p, uint256 c, uint256 h, uint256 b) = coin.feeSplits();
        assertEq(p, 20);
        assertEq(c, 20);
        assertEq(h, 30);
        assertEq(b, 30);
        vm.prank(alice);
        vm.expectRevert(InsufficientBalance.selector);
        coin.swap(TamtryCoin.Side.Sell, 1, 0, block.timestamp);
    }

    function test_deadlineOnCrank() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        vm.expectRevert(DeadlineExpired.selector);
        coin.crankBuyback(1, 0, block.timestamp - 1);
        assertGt(coin.buybackOwed(), 0);
    }

    function test_backingMatchesBuckets() public {
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 3 ether, 1, block.timestamp);
        vm.prank(bob);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        uint256 bobBal = coin.balanceOf(bob);
        vm.prank(bob);
        coin.swap(TamtryCoin.Side.Sell, bobBal / 2, 1, block.timestamp);
        uint256 need =
            coin.quoteReserve() + coin.protocolOwed() + coin.creatorOwed() + coin.holderOwed() + coin.buybackOwed();
        assertGe(weth.balanceOf(address(coin)), need);
        assertGe(coin.balanceOf(address(coin)), coin.coinReserve());
    }

    function _liabilities() internal view returns (uint256) {
        return coin.quoteReserve() + coin.protocolOwed() + coin.creatorOwed() + coin.holderOwed() + coin.buybackOwed();
    }
}
