// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {Test} from "forge-std/Test.sol";
import {TamtryCoin} from "../src/TamtryCoin.sol";
import {TamtryFactory} from "../src/TamtryFactory.sol";
import {WETH9} from "./mocks/Tokens.sol";

contract Fixture is Test {
    uint256 internal constant OPERATOR_KEY = 0xA11CE;
    uint256 internal constant MULTISIG_KEY = 0xB0B;
    uint256 internal constant CREATOR_KEY = 0xC0FFEE;
    uint256 internal constant ALICE_KEY = 0xA11CE0;
    uint256 internal constant BOB_KEY = 0xB0B0;
    uint256 internal constant CAROL_KEY = 0xCA201;

    uint256 internal constant WHOLE = 1_000_000;
    uint256 internal constant SUPPLY = 1_000_000 * 1e18;
    uint256 internal constant MIN_DEPOSIT = 1 ether;
    uint256 internal constant DEPOSIT = 10 ether;
    string internal constant URI = "https://example.invalid/coin.json";

    TamtryFactory internal factory;
    WETH9 internal weth;
    address internal operator;
    address internal multisig;
    address internal creator;
    address internal alice;
    address internal bob;
    address internal carol;
    uint256 internal saltCursor = 1;
    uint256 internal nonceCursor = 1;

    function setUp() public virtual {
        vm.chainId(4663);
        vm.warp(1_700_000_000);
        operator = vm.addr(OPERATOR_KEY);
        multisig = vm.addr(MULTISIG_KEY);
        creator = vm.addr(CREATOR_KEY);
        alice = vm.addr(ALICE_KEY);
        bob = vm.addr(BOB_KEY);
        carol = vm.addr(CAROL_KEY);
        weth = new WETH9();
        factory = new TamtryFactory(operator, multisig, address(weth), block.chainid);
        vm.prank(multisig);
        factory.setQuote(address(weth), MIN_DEPOSIT, true);
        vm.deal(address(this), 10_000 ether);
        vm.deal(creator, 1000 ether);
        vm.deal(alice, 1000 ether);
        vm.deal(bob, 1000 ether);
        vm.deal(carol, 1000 ether);
    }

    function _blank(address pair, uint256 deposit) internal returns (TamtryFactory.Launch memory launch) {
        launch.name = "doge coin";
        launch.ticker = "DOGE";
        launch.uri = URI;
        launch.supplyWhole = WHOLE;
        launch.pairDeposit = deposit;
        launch.pairAsset = pair;
        launch.expiry = block.timestamp + 10 minutes;
        launch.nonce = bytes32(nonceCursor);
        nonceCursor += 1;
    }

    function _grind(TamtryFactory f, TamtryFactory.Launch memory launch, address creator_)
        internal
        returns (TamtryFactory.Launch memory, address predicted)
    {
        bytes32 initHash = f.initCodeHash(launch, creator_);
        address factoryAddr = address(f);
        bytes memory preimage = abi.encodePacked(bytes1(0xff), factoryAddr, bytes32(0), initHash);
        uint256 start = saltCursor;
        uint256 foundSalt;
        address found;
        // A 16-bit suffix misses about 1% of factory addresses inside 300k salts.
        for (uint256 i = start; i < start + 1_500_000 && found == address(0); ++i) {
            address p;
            assembly {
                mstore(add(add(preimage, 32), 21), i)
                let hashed := keccak256(add(preimage, 32), 85)
                p := and(hashed, 0xffffffffffffffffffffffffffffffffffffffff)
            }
            if (uint160(p) & 0xffff == 0x7a6c) {
                foundSalt = i;
                found = p;
            }
        }
        require(found != address(0), "salt not found");
        saltCursor = foundSalt + 1;
        launch.salt = bytes32(foundSalt);
        return (launch, found);
    }

    function _sign(uint256 key, TamtryFactory f, address creator_, TamtryFactory.Launch memory launch, address coin)
        internal
        view
        returns (bytes memory)
    {
        bytes32 digest = f.hashLaunch(launch, creator_, coin);
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(key, digest);
        return abi.encodePacked(r, s, v);
    }

    function _create(TamtryFactory f, address creator_, TamtryFactory.Launch memory launch, bool eth)
        internal
        returns (TamtryCoin coin)
    {
        address predicted;
        (launch, predicted) = _grind(f, launch, creator_);
        bytes memory sig = _sign(OPERATOR_KEY, f, creator_, launch, predicted);
        vm.prank(creator_);
        if (eth) {
            f.createCoin{value: launch.pairDeposit}(launch, sig);
        } else {
            f.createCoin(launch, sig);
        }
        coin = TamtryCoin(payable(predicted));
    }

    function _ethCoin() internal returns (TamtryCoin) {
        return _create(factory, creator, _blank(address(weth), DEPOSIT), true);
    }

    function _fund(address trader, TamtryCoin coin, uint256 amount) internal {
        vm.prank(trader);
        weth.deposit{value: amount}();
        vm.prank(trader);
        weth.approve(address(coin), type(uint256).max);
    }

    function _k(uint256 c0, uint256 q0, uint256 c1, uint256 q1) internal pure returns (bool) {
        (uint256 lo0, uint256 hi0) = _mul(c0, q0);
        (uint256 lo1, uint256 hi1) = _mul(c1, q1);
        if (hi1 != hi0) return hi1 > hi0;
        return lo1 >= lo0;
    }

    function _mul(uint256 a, uint256 b) internal pure returns (uint256 lo, uint256 hi) {
        assembly ("memory-safe") {
            let mm := mulmod(a, b, not(0))
            lo := mul(a, b)
            hi := sub(sub(mm, lo), lt(mm, lo))
        }
    }
}
