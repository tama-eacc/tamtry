// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {TamtryFactory} from "../src/TamtryFactory.sol";
import {AuthorizationExpired, AuthorizationTtl, Overflow} from "../src/TamtryErrors.sol";
import {Fixture} from "./Fixture.sol";

contract TamtryAuthTtlTest is Fixture {
    function test_maxAuthTtlIs900Seconds() public view {
        assertEq(factory.MAX_AUTH_TTL(), 900);
    }

    function test_expiryEqualToTimestampReverts() public {
        _expectExpiry(block.timestamp, AuthorizationExpired.selector);
    }

    function test_expiryOneSecondAheadSucceeds() public {
        _launchAt(block.timestamp + 1, "ONE");
    }

    function test_expiryAtServerIssueWindowSucceeds() public {
        _launchAt(block.timestamp + 600, "ISSUE");
    }

    function test_expiryAtMaxTtlSucceeds() public {
        _launchAt(block.timestamp + factory.MAX_AUTH_TTL(), "MAXTTL");
    }

    function test_expiryOnePastMaxTtlReverts() public {
        _expectExpiry(block.timestamp + 901, AuthorizationTtl.selector);
    }

    function test_expiryADayAheadReverts() public {
        _expectExpiry(block.timestamp + 1 days, AuthorizationTtl.selector);
    }

    function test_expiryAtUint256MaxReverts() public {
        _expectExpiry(type(uint256).max, AuthorizationTtl.selector);
    }

    /// A valid short window must not panic when `timestamp + 900` overflows.
    /// The later uint64 stamp check is what rejects this timestamp.
    function test_ttlCheckDoesNotPanicWhenAdding900WouldOverflow() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        // Warp after `_blank`. That helper adds 10 minutes to the timestamp.
        vm.warp(type(uint256).max - 100);
        launch.ticker = "NEAR";
        launch.expiry = block.timestamp + 50;
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert(Overflow.selector);
        factory.createCoin{value: DEPOSIT}(launch, sig);
        assertEq(factory.coinCount(), 0);
    }

    function _launchAt(uint256 expiry, string memory ticker) private {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.ticker = ticker;
        launch.expiry = expiry;
        _create(factory, creator, launch, true);
        assertEq(factory.coinCount(), 1);
    }

    function _expectExpiry(uint256 expiry, bytes4 selector) private {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.ticker = "LATE";
        launch.expiry = expiry;
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert(selector);
        factory.createCoin{value: DEPOSIT}(launch, sig);
        assertEq(factory.coinCount(), 0);
    }
}
