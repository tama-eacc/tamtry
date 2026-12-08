// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {TamtryCoin} from "../src/TamtryCoin.sol";
import {TamtryFactory} from "../src/TamtryFactory.sol";
import {AuthorizationExpired, BadAuthorization, BadOperator, NonceUsed} from "../src/TamtryErrors.sol";
import {Fixture} from "./Fixture.sol";
import {ERC1271Wallet, FalseReturnToken, ReentrantToken} from "./mocks/Tokens.sol";

contract TamtrySecurityTest is Fixture {
    function test_replayAcrossChainAndContractAndWrongSigner() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes32 structHash = keccak256(
            abi.encode(
                factory.LAUNCH_TYPEHASH(),
                creator,
                predicted,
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
        bytes memory wrongChain = _signDigest(_domain(1, address(factory)), structHash, OPERATOR_KEY);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(launch, wrongChain);

        bytes memory wrongContract = _signDigest(_domain(4663, address(0x1234)), structHash, OPERATOR_KEY);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(launch, wrongContract);

        bytes memory wrongKey = _sign(0xBAD, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(launch, wrongKey);

        // The creator is inside the CREATE2 preimage. Bob gets his own suffix,
        // but the signature names the original creator. The factory hashes
        // msg.sender and rejects it. This launch is a fresh struct so it does
        // not alias `launch` in memory.
        TamtryFactory.Launch memory forBob = _blank(address(weth), DEPOSIT);
        forBob.name = "bob coin";
        forBob.ticker = "BOBCOIN";
        address bobCoin;
        (forBob, bobCoin) = _grind(factory, forBob, bob);
        bytes memory mismatched = _sign(OPERATOR_KEY, factory, creator, forBob, bobCoin);
        vm.prank(bob);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(forBob, mismatched);

        bytes memory good = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, good);
        assertTrue(factory.isCoin(predicted));
    }

    function test_nonceReuseAndExpiry() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, sig);

        TamtryFactory.Launch memory again = _blank(address(weth), DEPOSIT);
        again.name = "other coin";
        again.ticker = "OTHR";
        again.nonce = launch.nonce;
        address predictedAgain;
        (again, predictedAgain) = _grind(factory, again, creator);
        bytes memory reused = _sign(OPERATOR_KEY, factory, creator, again, predictedAgain);
        vm.prank(creator);
        vm.expectRevert(NonceUsed.selector);
        factory.createCoin{value: DEPOSIT}(again, reused);

        TamtryFactory.Launch memory expired = _blank(address(weth), DEPOSIT);
        expired.name = "late coin";
        expired.ticker = "LATE";
        expired.expiry = block.timestamp;
        address predictedExpired;
        (expired, predictedExpired) = _grind(factory, expired, creator);
        bytes memory lateSig = _sign(OPERATOR_KEY, factory, creator, expired, predictedExpired);
        vm.prank(creator);
        vm.expectRevert(AuthorizationExpired.selector);
        factory.createCoin{value: DEPOSIT}(expired, lateSig);

        vm.warp(block.timestamp + 1);
        TamtryFactory.Launch memory fresh = _blank(address(weth), DEPOSIT);
        fresh.name = "fresh coin";
        fresh.ticker = "FRESH";
        fresh.expiry = block.timestamp + 1;
        _create(factory, creator, fresh, true);
        assertEq(factory.coinCount(), 2);
    }

    function test_expiredBoundaryIsExclusive() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.expiry = block.timestamp + 1;
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.warp(launch.expiry);
        vm.prank(creator);
        vm.expectRevert(AuthorizationExpired.selector);
        factory.createCoin{value: DEPOSIT}(launch, sig);
    }

    function test_erc1271OperatorIsRejected() public {
        ERC1271Wallet wallet = new ERC1271Wallet(vm.addr(OPERATOR_KEY));
        vm.expectRevert(BadOperator.selector);
        new TamtryFactory(address(wallet), multisig, address(weth), block.chainid);
        assertEq(factory.operator(), operator);
    }

    /// An operator that gains code after install (EIP-7702 delegation, or a
    /// contract deployed at the address) must not turn signature checks over
    /// to EIP-1271. Here the code approves every hash.
    function test_operatorWithCodeStillNeedsAnEcdsaSignature() public {
        vm.etch(operator, type(YesMan1271).runtimeCode);
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory junk = new bytes(65);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(launch, junk);
        bytes memory wrongKey = _sign(CAROL_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        factory.createCoin{value: DEPOSIT}(launch, wrongKey);
        // The real operator key still works.
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, sig);
        assertEq(factory.coinCount(), 1);
    }

    function test_reentrancyAttemptsWithMaliciousTokensFail() public {
        ReentrantToken token = new ReentrantToken();
        token.mint(creator, 100 ether);
        token.mint(alice, 50 ether);
        vm.prank(multisig);
        factory.setQuote(address(token), 1 ether, true);
        vm.prank(creator);
        token.approve(address(factory), type(uint256).max);
        vm.prank(alice);
        token.approve(address(factory), type(uint256).max);

        TamtryFactory.Launch memory second = _blank(address(token), 2 ether);
        second.name = "second coin";
        second.ticker = "SEC";
        address secondPredicted;
        (second, secondPredicted) = _grind(factory, second, alice);
        bytes memory secondSig = _sign(OPERATOR_KEY, factory, alice, second, secondPredicted);
        token.setTargets(address(factory), address(0), alice);
        token.setSecond(abi.encodeCall(factory.createCoin, (second, secondSig)), 0);

        TamtryFactory.Launch memory first = _blank(address(token), 5 ether);
        first.ticker = "EVIL";
        TamtryCoin coin = _create(factory, creator, first, false);
        token.setTargets(address(factory), address(coin), alice);
        assertEq(token.successes(), 0);
        assertGt(token.attempts(), 0);
        assertEq(factory.coinCount(), 1);
        assertFalse(factory.isCoin(secondPredicted));
        (uint256 minDeposit, bool enabled) = factory.quotes(address(token));
        assertTrue(enabled);
        assertEq(minDeposit, 1 ether);

        vm.prank(alice);
        token.approve(address(coin), type(uint256).max);
        uint256 attemptsBefore = token.attempts();
        vm.prank(alice);
        coin.swap(TamtryCoin.Side.Buy, 1 ether, 1, block.timestamp);
        assertGt(token.attempts(), attemptsBefore);
        assertEq(token.successes(), 0);
        uint256 need =
            coin.quoteReserve() + coin.protocolOwed() + coin.creatorOwed() + coin.holderOwed() + coin.buybackOwed();
        assertGe(token.balanceOf(address(coin)), need);
        assertEq(coin.balanceOf(address(coin)), coin.coinReserve());

        uint256 protocol = coin.protocolOwed();
        uint256 creatorOwed = coin.creatorOwed();
        uint256 holderPot = coin.holderOwed();
        uint256 buyback = coin.buybackOwed();
        vm.prank(multisig);
        coin.withdrawProtocol(multisig);
        assertEq(token.successes(), 0);
        assertEq(coin.creatorOwed(), creatorOwed);
        assertEq(coin.holderOwed(), holderPot);
        assertEq(coin.buybackOwed(), buyback);
        assertEq(coin.protocolOwed(), 0);
        assertGt(protocol, 0);
    }

    function test_falseReturnTokenCannotLaunch() public {
        FalseReturnToken token = new FalseReturnToken();
        token.mint(creator, 10 ether);
        vm.prank(multisig);
        factory.setQuote(address(token), 1 ether, true);
        vm.prank(creator);
        token.approve(address(factory), 10 ether);
        TamtryFactory.Launch memory launch = _blank(address(token), 2 ether);
        launch.ticker = "FALSE";
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert();
        factory.createCoin(launch, sig);
        assertEq(factory.coinCount(), 0);
    }

    function test_swapDoesNotAcceptEth() public {
        TamtryCoin coin = _ethCoin();
        _fund(alice, coin, 5 ether);
        (bool ok,) = address(coin).call{value: 1 ether}(
            abi.encodeWithSelector(coin.swap.selector, TamtryCoin.Side.Buy, 1 ether, 0, block.timestamp)
        );
        assertFalse(ok);
        assertEq(address(coin).balance, 0);
        assertEq(coin.balanceOf(alice), 0);
    }

    function _domain(uint256 chainId, address verifying) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(
                keccak256("EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)"),
                keccak256(bytes("Tamtry Launchpad")),
                keccak256(bytes("1")),
                chainId,
                verifying
            )
        );
    }

    function _signDigest(bytes32 domain, bytes32 structHash, uint256 key) internal pure returns (bytes memory) {
        bytes32 digest = keccak256(abi.encodePacked("\x19\x01", domain, structHash));
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(key, digest);
        return abi.encodePacked(r, s, v);
    }
}

/// Returns the EIP-1271 magic value for any hash and signature.
contract YesMan1271 {
    function isValidSignature(bytes32, bytes memory) external pure returns (bytes4) {
        return 0x1626ba7e;
    }
}
