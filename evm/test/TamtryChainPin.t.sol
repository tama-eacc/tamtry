// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {TamtryFactory} from "../src/TamtryFactory.sol";
import {BadAuthorization, WrongChain} from "../src/TamtryErrors.sol";
import {Fixture} from "./Fixture.sol";

/// Chain id is a constructor pin. A signature for one chain and factory
/// must not create a coin on another.
contract TamtryChainPinTest is Fixture {
    function test_constructsOnEachAllowlistedChain() public {
        uint256[5] memory ids = [uint256(4663), 56, 97, 8453, 84532];
        for (uint256 i; i < ids.length; ++i) {
            vm.chainId(ids[i]);
            TamtryFactory deployed = new TamtryFactory(operator, multisig, address(weth), ids[i]);
            assertEq(deployed.CHAIN_ID(), ids[i]);
            (bytes1 fields, string memory name, string memory version, uint256 domainChain, address verifying,,) =
                deployed.eip712Domain();
            assertEq(fields, hex"0f");
            assertEq(name, "Tamtry Launchpad");
            assertEq(version, "1");
            assertEq(domainChain, ids[i]);
            assertEq(domainChain, block.chainid);
            assertEq(verifying, address(deployed));
        }
    }

    function test_crossChainReplayAndDomainSeparation() public {
        vm.chainId(56);
        TamtryFactory bsc = new TamtryFactory(operator, multisig, address(weth), 56);
        vm.prank(multisig);
        bsc.setQuote(address(weth), MIN_DEPOSIT, true);

        vm.chainId(8453);
        TamtryFactory baseFactory = new TamtryFactory(operator, multisig, address(weth), 8453);
        vm.prank(multisig);
        baseFactory.setQuote(address(weth), MIN_DEPOSIT, true);

        // Grind the salt against Base so the 7a6c check passes there. The
        // signature is still the BSC domain, so createCoin fails the signature.
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(baseFactory, launch, creator);
        vm.chainId(56);
        bytes32 digest56 = bsc.hashLaunch(launch, creator, predicted);
        bytes memory foreign = _sign(OPERATOR_KEY, bsc, creator, launch, predicted);

        vm.chainId(8453);
        bytes32 digestBase = baseFactory.hashLaunch(launch, creator, predicted);
        assertTrue(digestBase != digest56);
        vm.prank(creator);
        vm.expectRevert(BadAuthorization.selector);
        baseFactory.createCoin{value: DEPOSIT}(launch, foreign);

        // The BSC factory's own chain pin fails before it looks at a signature.
        vm.prank(creator);
        vm.expectRevert(WrongChain.selector);
        bsc.createCoin{value: DEPOSIT}(launch, "");

        vm.chainId(56);
        assertEq(bsc.hashLaunch(launch, creator, predicted), digest56);
        TamtryFactory other = new TamtryFactory(operator, multisig, address(weth), 56);
        assertTrue(other.hashLaunch(launch, creator, predicted) != digest56);

        TamtryFactory.Launch memory home = _blank(address(weth), DEPOSIT);
        home.name = "bnb coin";
        home.ticker = "BNBC";
        address homeCoin;
        (home, homeCoin) = _grind(bsc, home, creator);
        bytes memory homeSig = _sign(OPERATOR_KEY, bsc, creator, home, homeCoin);
        vm.prank(creator);
        bsc.createCoin{value: DEPOSIT}(home, homeSig);
        assertTrue(bsc.isCoin(homeCoin));
        assertEq(bsc.CHAIN_ID(), 56);
    }
}
