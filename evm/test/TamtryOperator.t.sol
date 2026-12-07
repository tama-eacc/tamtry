// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {Ownable} from "@openzeppelin/contracts/access/Ownable.sol";
import {TamtryFactory} from "../src/TamtryFactory.sol";
import {
    BadAuthorization,
    BadOperator,
    NoOperator,
    NoOperatorProposal,
    OperatorIsMultisig,
    OperatorStillActive,
    OperatorTimelock,
    RenounceDisabled,
    Unauthorized,
    ZeroAddress
} from "../src/TamtryErrors.sol";
import {Fixture} from "./Fixture.sol";

contract TamtryOperatorTest is Fixture {
    event OperatorProposalCanceled(address indexed pendingOperator);
    event OperatorRevoked(address indexed previousOperator);
    function test_ownerStartsAsTheFeeMultisig() public view {
        assertEq(factory.owner(), multisig);
        assertEq(factory.operator(), operator);
        assertEq(factory.pendingOperator(), address(0));
        assertEq(factory.pendingOperatorEffectiveAt(), 0);
        assertEq(factory.OPERATOR_CHANGE_DELAY(), 48 hours);
    }

    function test_rotationStopsTheOldKeyImmediately() public {
        TamtryFactory.Launch memory blocked = _blank(address(weth), DEPOSIT);
        blocked.ticker = "STOP";
        address blockedCoin;
        (blocked, blockedCoin) = _grind(factory, blocked, creator);
        bytes memory oldSig = _sign(OPERATOR_KEY, factory, creator, blocked, blockedCoin);

        vm.expectEmit(true, false, false, true, address(factory));
        emit OperatorRevoked(operator);
        vm.prank(multisig);
        factory.rotateOperator(alice);
        uint256 ready = factory.pendingOperatorEffectiveAt();
        assertEq(ready, block.timestamp + 48 hours);
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), alice);

        vm.prank(creator);
        vm.expectRevert(NoOperator.selector);
        factory.createCoin{value: DEPOSIT}(blocked, oldSig);
        assertFalse(factory.isCoin(blockedCoin));

        vm.warp(ready - 1);
        vm.expectRevert(OperatorTimelock.selector);
        factory.applyOperator();
        TamtryFactory.Launch memory paused = _blank(address(weth), DEPOSIT);
        paused.ticker = "WAIT";
        address pausedCoin;
        (paused, pausedCoin) = _grind(factory, paused, creator);
        bytes memory pausedSig = _sign(OPERATOR_KEY, factory, creator, paused, pausedCoin);
        vm.prank(creator);
        vm.expectRevert(NoOperator.selector);
        factory.createCoin{value: DEPOSIT}(paused, pausedSig);
        assertFalse(factory.isCoin(pausedCoin));

        vm.warp(ready);
        factory.applyOperator();
        assertEq(factory.operator(), alice);
        assertEq(factory.pendingOperator(), address(0));
        assertEq(factory.pendingOperatorEffectiveAt(), 0);

        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.ticker = "NEWO";
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory stale = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(launch, stale);

        bytes memory newSig = _sign(ALICE_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, newSig);
        assertTrue(factory.isCoin(predicted));
    }

    function test_cancelClearsTheProposal() public {
        vm.startPrank(multisig);
        factory.revokeOperator();
        factory.proposeOperator(alice);
        factory.cancelOperatorProposal();
        vm.expectRevert(NoOperatorProposal.selector);
        factory.cancelOperatorProposal();
        vm.stopPrank();
        assertEq(factory.pendingOperator(), address(0));
        assertEq(factory.pendingOperatorEffectiveAt(), 0);
        vm.warp(block.timestamp + 48 hours);
        vm.expectRevert(NoOperatorProposal.selector);
        factory.applyOperator();
        assertEq(factory.operator(), address(0));
    }

    function test_onlyTheOwnerCanProposeOrCancel() public {
        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, alice));
        factory.proposeOperator(bob);

        vm.startPrank(multisig);
        factory.revokeOperator();
        factory.proposeOperator(bob);
        vm.stopPrank();

        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, alice));
        factory.cancelOperatorProposal();
        assertEq(factory.pendingOperator(), bob);
        assertEq(factory.operator(), address(0));
    }

    function test_applyWithoutAProposalReverts() public {
        vm.expectRevert(NoOperatorProposal.selector);
        factory.applyOperator();
    }

    function test_proposeWhileLiveRevertsUntilRevoke() public {
        vm.prank(multisig);
        vm.expectRevert(OperatorStillActive.selector);
        factory.proposeOperator(alice);
        assertEq(factory.operator(), operator);
        assertEq(factory.pendingOperator(), address(0));

        vm.prank(multisig);
        factory.revokeOperator();
        vm.prank(multisig);
        factory.proposeOperator(alice);
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), alice);
        assertEq(factory.pendingOperatorEffectiveAt(), block.timestamp + 48 hours);
    }

    function test_rotateRejectsZeroOwnerMultisigFactoryAndContracts() public {
        vm.startPrank(multisig);
        vm.expectRevert(BadOperator.selector);
        factory.rotateOperator(operator);
        vm.expectRevert(ZeroAddress.selector);
        factory.rotateOperator(address(0));
        vm.expectRevert(OperatorIsMultisig.selector);
        factory.rotateOperator(multisig);
        vm.expectRevert(BadOperator.selector);
        factory.rotateOperator(address(factory));
        vm.expectRevert(BadOperator.selector);
        factory.rotateOperator(address(weth));
        vm.stopPrank();
        assertEq(factory.operator(), operator);
        assertEq(factory.pendingOperator(), address(0));
    }

    function test_proposeAfterRevokeRejectsTheSameCandidates() public {
        vm.prank(multisig);
        factory.revokeOperator();
        vm.startPrank(multisig);
        vm.expectRevert(ZeroAddress.selector);
        factory.proposeOperator(address(0));
        vm.expectRevert(OperatorIsMultisig.selector);
        factory.proposeOperator(multisig);
        vm.expectRevert(BadOperator.selector);
        factory.proposeOperator(address(factory));
        vm.expectRevert(BadOperator.selector);
        factory.proposeOperator(address(weth));
        vm.stopPrank();
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), address(0));
    }

    function test_rotateCancelsAPendingProposalAndResetsTheClock() public {
        vm.startPrank(multisig);
        factory.rotateOperator(alice);
        uint256 first = factory.pendingOperatorEffectiveAt();
        assertEq(factory.operator(), address(0));
        vm.warp(block.timestamp + 1 hours);
        vm.expectEmit(true, false, false, true, address(factory));
        emit OperatorProposalCanceled(alice);
        factory.rotateOperator(bob);
        vm.stopPrank();
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), bob);
        assertEq(factory.pendingOperatorEffectiveAt(), block.timestamp + 48 hours);
        assertGt(factory.pendingOperatorEffectiveAt(), first);
        vm.warp(first);
        vm.expectRevert(OperatorTimelock.selector);
        factory.applyOperator();
        vm.warp(block.timestamp + 48 hours);
        factory.applyOperator();
        assertEq(factory.operator(), bob);
    }

    function test_onlyTheOwnerCanRotate() public {
        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, alice));
        factory.rotateOperator(bob);
        vm.prank(operator);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, operator));
        factory.rotateOperator(bob);
        assertEq(factory.operator(), operator);
        assertEq(factory.pendingOperator(), address(0));
    }

    function test_applyRejectsACandidateThatBecameOwner() public {
        vm.prank(multisig);
        factory.rotateOperator(alice);
        vm.prank(multisig);
        factory.transferOwnership(alice);
        vm.prank(alice);
        factory.acceptOwnership();
        vm.warp(block.timestamp + 48 hours);
        vm.expectRevert(BadOperator.selector);
        factory.applyOperator();
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), alice);
        assertEq(factory.owner(), alice);
    }

    function test_applyRejectsCodeDeployedAtThePendingAddress() public {
        vm.prank(multisig);
        factory.rotateOperator(alice);
        vm.etch(alice, hex"00");
        vm.warp(block.timestamp + 48 hours);
        vm.expectRevert(BadOperator.selector);
        factory.applyOperator();
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), alice);
    }

    function test_renounceOwnershipAlwaysReverts() public {
        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, alice));
        factory.renounceOwnership();

        vm.prank(multisig);
        vm.expectRevert(RenounceDisabled.selector);
        factory.renounceOwnership();
        assertEq(factory.owner(), multisig);

        vm.prank(multisig);
        factory.revokeOperator();
        assertEq(factory.operator(), address(0));
        vm.prank(multisig);
        factory.rotateOperator(alice);
        assertEq(factory.pendingOperator(), alice);
        assertEq(factory.owner(), multisig);
    }

    function test_ownershipTransferIsTwoStepAndDoesNotMoveQuotes() public {
        vm.prank(multisig);
        factory.transferOwnership(carol);
        assertEq(factory.owner(), multisig);
        assertEq(factory.pendingOwner(), carol);
        vm.prank(carol);
        factory.acceptOwnership();
        assertEq(factory.owner(), carol);

        vm.prank(carol);
        vm.expectRevert(Unauthorized.selector);
        factory.setQuote(address(weth), 2 ether, true);
        vm.prank(carol);
        vm.expectRevert(OperatorStillActive.selector);
        factory.proposeOperator(bob);
        vm.prank(carol);
        vm.expectRevert(BadOperator.selector);
        factory.rotateOperator(carol);

        vm.prank(multisig);
        factory.setQuote(address(weth), 2 ether, true);
        (uint256 minDeposit, bool enabled) = factory.quotes(address(weth));
        assertEq(minDeposit, 2 ether);
        assertTrue(enabled);
    }

    function test_revokeStopsLaunchesUntilANewOperatorIsApplied() public {
        TamtryFactory.Launch memory blocked = _blank(address(weth), DEPOSIT);
        blocked.ticker = "STOP";
        address blockedCoin;
        (blocked, blockedCoin) = _grind(factory, blocked, creator);
        bytes memory revokedSig = _sign(OPERATOR_KEY, factory, creator, blocked, blockedCoin);

        vm.expectEmit(true, false, false, true, address(factory));
        emit OperatorRevoked(operator);
        vm.prank(multisig);
        factory.revokeOperator();
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), address(0));

        vm.prank(creator);
        vm.expectRevert(NoOperator.selector);
        factory.createCoin{value: DEPOSIT}(blocked, revokedSig);
        vm.prank(creator);
        vm.expectRevert(NoOperator.selector);
        factory.createCoin{value: DEPOSIT}(blocked, hex"11");
        assertFalse(factory.isCoin(blockedCoin));

        vm.prank(multisig);
        factory.proposeOperator(alice);
        vm.warp(block.timestamp + 48 hours);
        factory.applyOperator();
        assertEq(factory.operator(), alice);

        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.ticker = "NEXT";
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory oldSig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(launch, oldSig);

        bytes memory newSig = _sign(ALICE_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, newSig);
        assertTrue(factory.isCoin(predicted));
    }

    function test_onlyTheOwnerCanRevoke() public {
        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, alice));
        factory.revokeOperator();
        assertEq(factory.operator(), operator);

        vm.prank(operator);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, operator));
        factory.revokeOperator();
        assertEq(factory.operator(), operator);
    }

    function test_revokeWhenAlreadyRevokedReverts() public {
        vm.startPrank(multisig);
        factory.revokeOperator();
        vm.expectRevert(NoOperator.selector);
        factory.revokeOperator();
        vm.stopPrank();
        assertEq(factory.operator(), address(0));
    }

    function test_revokeCancelsAPendingProposal() public {
        vm.prank(multisig);
        factory.rotateOperator(alice);
        assertEq(factory.operator(), address(0));
        assertEq(factory.pendingOperator(), alice);
        uint256 stale = factory.pendingOperatorEffectiveAt();

        vm.prank(multisig);
        vm.expectRevert(NoOperator.selector);
        factory.revokeOperator();
        assertEq(factory.pendingOperator(), alice);

        vm.expectEmit(true, false, false, true, address(factory));
        emit OperatorProposalCanceled(alice);
        vm.prank(multisig);
        factory.cancelOperatorProposal();
        assertEq(factory.pendingOperator(), address(0));
        assertEq(factory.pendingOperatorEffectiveAt(), 0);

        vm.warp(stale);
        vm.expectRevert(NoOperatorProposal.selector);
        factory.applyOperator();

        vm.prank(multisig);
        factory.proposeOperator(bob);
        uint256 ready = factory.pendingOperatorEffectiveAt();
        assertEq(ready, block.timestamp + 48 hours);
        assertGt(ready, stale);
        vm.warp(ready - 1);
        vm.expectRevert(OperatorTimelock.selector);
        factory.applyOperator();
        vm.warp(ready);
        factory.applyOperator();
        assertEq(factory.operator(), bob);
    }

    function test_applyCannotSetTheOperatorToZero() public {
        vm.prank(multisig);
        factory.revokeOperator();
        assertEq(factory.pendingOperator(), address(0));

        vm.prank(multisig);
        vm.expectRevert(ZeroAddress.selector);
        factory.proposeOperator(address(0));
        vm.prank(multisig);
        vm.expectRevert(OperatorIsMultisig.selector);
        factory.proposeOperator(multisig);
        vm.prank(multisig);
        vm.expectRevert(BadOperator.selector);
        factory.proposeOperator(address(factory));

        vm.warp(block.timestamp + 48 hours);
        vm.expectRevert(NoOperatorProposal.selector);
        factory.applyOperator();
        assertEq(factory.operator(), address(0));

        vm.prank(multisig);
        vm.expectRevert(NoOperatorProposal.selector);
        factory.cancelOperatorProposal();
    }
}
