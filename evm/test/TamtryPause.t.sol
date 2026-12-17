// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {Ownable} from "@openzeppelin/contracts/access/Ownable.sol";
import {TamtryCoin} from "../src/TamtryCoin.sol";
import {TamtryFactory} from "../src/TamtryFactory.sol";
import {AlreadyPaused, NotPaused, Paused, PauseRenounced, Unauthorized} from "../src/TamtryErrors.sol";
import {Fixture} from "./Fixture.sol";

contract TamtryPauseTest is Fixture {
    event TradingPaused(address indexed account);
    event TradingUnpaused(address indexed account);
    event PauseAuthorityRenounced(address indexed account);

    function test_defaultIsUnpausedAndTradingWorks() public {
        assertFalse(factory.paused());
        assertFalse(factory.pauseRenounced());
        TamtryCoin coin = _ethCoin();
        _fund(alice, coin, 10 ether);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp + 1 hours);
        uint256 bought = coin.balanceOf(alice);
        assertGt(bought, 1);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Sell, bought / 2, 1, block.timestamp + 1 hours);
        assertEq(coin.balanceOf(alice), bought - bought / 2);
    }

    function test_strangersAndTheOperatorCannotPauseOrUnpause() public {
        address[3] memory callers = [alice, operator, creator];
        for (uint256 i; i < callers.length; ++i) {
            vm.prank(callers[i]);
            vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, callers[i]));
            factory.pause();
            vm.prank(callers[i]);
            vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, callers[i]));
            factory.unpause();
            vm.prank(callers[i]);
            vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, callers[i]));
            factory.renouncePause();
        }
        assertFalse(factory.paused());
    }

    function test_pauseBlocksLaunchBuyAndSellUntilUnpause() public {
        TamtryCoin coin = _ethCoin();
        _fund(alice, coin, 20 ether);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp + 1 hours);
        uint256 bought = coin.balanceOf(alice);
        uint256 quote = weth.balanceOf(alice);
        uint256 reserve = coin.quoteReserve();
        uint256 coins = factory.coinCount();

        vm.expectEmit(true, false, false, true, address(factory));
        emit TradingPaused(multisig);
        vm.prank(multisig);
        factory.pause();
        assertTrue(factory.paused());

        vm.prank(multisig);
        vm.expectRevert(AlreadyPaused.selector);
        factory.pause();

        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.name = "paused coin";
        launch.ticker = "PAUS";
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        uint256 creatorEth = creator.balance;
        vm.prank(creator);
        vm.expectRevert(Paused.selector);
        factory.createCoin{value: DEPOSIT}(launch, sig);
        assertFalse(factory.isCoin(predicted));
        assertFalse(factory.usedNonce(launch.nonce));
        assertEq(factory.coinCount(), coins);
        assertEq(creator.balance, creatorEth);

        vm.startPrank(alice);
        vm.expectRevert(Paused.selector);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp + 1 hours);
        vm.expectRevert(Paused.selector);
        coin.swap(TamtryCoin.Side.Sell, bought / 2, 1, block.timestamp + 1 hours);
        vm.stopPrank();
        assertEq(coin.balanceOf(alice), bought);
        assertEq(weth.balanceOf(alice), quote);
        assertEq(coin.quoteReserve(), reserve);

        // A peer transfer is not a trade. The hook on Solana is the same idea.
        vm.prank(alice);
        assertTrue(coin.transfer(bob, 1));
        assertEq(coin.balanceOf(bob), 1);

        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, alice));
        factory.unpause();

        vm.prank(multisig);
        vm.expectRevert(Paused.selector);
        factory.renouncePause();
        assertFalse(factory.pauseRenounced());

        vm.expectEmit(true, false, false, true, address(factory));
        emit TradingUnpaused(multisig);
        vm.prank(multisig);
        factory.unpause();
        assertFalse(factory.paused());

        vm.prank(multisig);
        vm.expectRevert(NotPaused.selector);
        factory.unpause();

        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, sig);
        assertTrue(factory.isCoin(predicted));

        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp + 1 hours);
        uint256 held = coin.balanceOf(alice);
        assertGt(held, bought - 1);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Sell, held / 4, 1, block.timestamp + 1 hours);
        assertEq(coin.balanceOf(alice), held - held / 4);
    }

    function test_renouncePreventsFuturePausesAndTradingContinues() public {
        TamtryCoin coin = _ethCoin();
        _fund(alice, coin, 10 ether);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);

        vm.expectEmit(true, false, false, true, address(factory));
        emit PauseAuthorityRenounced(multisig);
        vm.prank(multisig);
        factory.renouncePause();
        assertTrue(factory.pauseRenounced());
        assertFalse(factory.paused());

        vm.startPrank(multisig);
        vm.expectRevert(PauseRenounced.selector);
        factory.pause();
        vm.expectRevert(PauseRenounced.selector);
        factory.unpause();
        vm.expectRevert(PauseRenounced.selector);
        factory.renouncePause();
        vm.stopPrank();

        uint256 held = coin.balanceOf(alice);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Sell, held / 2, 1, block.timestamp);
        assertEq(coin.balanceOf(alice), held - held / 2);
        vm.warp(block.timestamp + 3601);
        TamtryCoin next = _ethCoin();
        assertTrue(next.live());
    }

    function test_pauseFollowsTheOwnerAndNotTheFeeMultisig() public {
        vm.prank(multisig);
        factory.transferOwnership(alice);
        vm.prank(alice);
        factory.acceptOwnership();

        vm.prank(multisig);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, multisig));
        factory.pause();

        vm.prank(alice);
        factory.pause();
        assertTrue(factory.paused());

        // The quote list stays with the immutable fee multisig.
        vm.prank(alice);
        vm.expectRevert(Unauthorized.selector);
        factory.setQuote(address(weth), MIN_DEPOSIT, true);
        vm.prank(multisig);
        factory.setQuote(address(weth), MIN_DEPOSIT, true);

        vm.prank(alice);
        factory.unpause();
        vm.prank(alice);
        factory.renouncePause();
        vm.prank(alice);
        vm.expectRevert(PauseRenounced.selector);
        factory.pause();
    }

    function test_claimsCrankAndWithdrawStayOpenWhilePaused() public {
        TamtryCoin coin = _ethCoin();
        _fund(alice, coin, 10 ether);
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 2 ether, 1, block.timestamp);
        uint256 protocol = coin.protocolOwed();
        uint256 creatorOwed = coin.creatorOwed();
        uint256 buyback = coin.buybackOwed();
        assertGt(protocol, 0);
        assertGt(creatorOwed, 0);
        assertGt(buyback, 0);

        vm.prank(multisig);
        factory.pause();

        uint256 msBefore = weth.balanceOf(multisig);
        vm.prank(multisig);
        coin.withdrawProtocol(multisig);
        assertEq(weth.balanceOf(multisig) - msBefore, protocol);

        uint256 creatorBefore = weth.balanceOf(creator);
        vm.prank(creator);
        coin.claimCreator();
        assertEq(weth.balanceOf(creator) - creatorBefore, creatorOwed);

        vm.prank(alice);
        coin.claimHolder();

        uint256 supply = coin.totalSupply();
        coin.crankBuyback(buyback, 1, block.timestamp);
        assertLt(coin.totalSupply(), supply);

        vm.prank(alice);
        vm.expectRevert(Paused.selector);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
    }
}
