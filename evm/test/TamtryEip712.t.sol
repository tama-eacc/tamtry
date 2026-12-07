// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {TamtryFactory} from "../src/TamtryFactory.sol";
import {SignatureChecker} from "@openzeppelin/contracts/utils/cryptography/SignatureChecker.sol";
import {Fixture} from "./Fixture.sol";

/// Cross-check of the shared EIP-712 vector. No FFI.
contract TamtryEip712Test is Fixture {
    bytes32 internal constant VECTOR_STRUCT =
        0x322b943d0782f0327ecaf44f0d10b851d58b9884b344be34f986e369aff8fbea;
    bytes32 internal constant VECTOR_DOMAIN =
        0xe5550c6503e264b21d7e39ef4c90b09a58067886a9ce583979eadfd7069235de;
    bytes32 internal constant VECTOR_DIGEST =
        0x24efab9877ff5da38b6c35863b7501b87c321b1aa1360449b2568b4ae10bfae6;
    bytes32 internal constant VECTOR_STRUCT_20 =
        0xa01f8caf3dce66c50d447b6c19e1bbf78a5218e9e4b04a2daaeff89c5535fa85;
    bytes32 internal constant VECTOR_DIGEST_20 =
        0xff48db5ed6885815cf267553b2949a0ff959ffdee5514a8d2ce877756a9d2190;
    string internal constant VECTOR_URI = "https://launch.example.invalid/m";

    function _fixtureSig() internal pure returns (bytes memory) {
        return hex"0b30946b3656e1a4798d3f4274e86075ea041b7b3b702068c14fc5e5ee29cbd760a62629c6d6d0dd6d2f63f6d543edf7ccc30e4cb430232bc282205d750ef3141b";
    }

    function test_sharedVectorMatchesTheFactoryEncoding() public view {
        address factory1111 = address(0x1111111111111111111111111111111111111111);
        address creator1111 = address(0x2222222222222222222222222222222222222222);
        address coin1111 = address(0x7a6c);
        address pair1111 = address(0x3333333333333333333333333333333333333333);
        bytes32 nonce = bytes32(uint256(0x1111111111111111111111111111111111111111111111111111111111111111));

        bytes32 struct10 =
            _structHash(creator1111, coin1111, pair1111, "doge", "DOGE", VECTOR_URI, 1_000_000, 10, 99, nonce);
        assertEq(struct10, VECTOR_STRUCT);
        bytes32 domain = _domain(4663, factory1111);
        assertEq(domain, VECTOR_DOMAIN);
        assertEq(_digest(domain, struct10), VECTOR_DIGEST);

        bytes32 struct20 =
            _structHash(creator1111, coin1111, pair1111, "doge", "DOGE", VECTOR_URI, 1_000_000, 20 ether, 99, nonce);
        assertEq(struct20, VECTOR_STRUCT_20);
        assertEq(_digest(domain, struct20), VECTOR_DIGEST_20);
        assertTrue(_digest(_domain(1, factory1111), struct10) != VECTOR_DIGEST);
        assertTrue(_digest(_domain(4663, address(0x1234)), struct10) != VECTOR_DIGEST);
    }

    function test_hashLaunchMatchesTheLocalDigestAndCreateCoin() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes32 local = _digest(
            _domain(4663, address(factory)),
            _structHash(
                creator,
                predicted,
                launch.pairAsset,
                launch.name,
                launch.ticker,
                launch.uri,
                launch.supplyWhole,
                launch.pairDeposit,
                launch.expiry,
                launch.nonce
            )
        );
        assertEq(factory.hashLaunch(launch, creator, predicted), local);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, sig);
        assertTrue(factory.isCoin(predicted));
    }

    function test_aDifferentUriIsADifferentDigest() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes32 first = factory.hashLaunch(launch, creator, predicted);
        launch.uri = "ipfs://cid";
        assertTrue(factory.hashLaunch(launch, creator, predicted) != first);
    }

    function test_hardcodedFixtureSignatureRecoversTheOperator() public view {
        bytes32 r;
        bytes32 s;
        bytes memory raw = _fixtureSig();
        assembly {
            r := mload(add(raw, 32))
            s := mload(add(raw, 64))
        }
        uint8 v = uint8(raw[64]);
        assertEq(v, 27);
        assertEq(ecrecover(VECTOR_DIGEST, v, r, s), vm.addr(OPERATOR_KEY));
        assertEq(vm.addr(OPERATOR_KEY), address(0xe05fcC23807536bEe418f142D19fa0d21BB0cfF7));
        assertTrue(SignatureChecker.isValidSignatureNow(vm.addr(OPERATOR_KEY), VECTOR_DIGEST, _fixtureSig()));
    }

    function _structHash(
        address creator_,
        address coin,
        address pairAsset,
        string memory name,
        string memory ticker,
        string memory uri,
        uint256 supply,
        uint256 pairDeposit,
        uint256 expiry,
        bytes32 nonce
    ) internal view returns (bytes32) {
        return keccak256(
            abi.encode(
                factory.LAUNCH_TYPEHASH(),
                creator_,
                coin,
                pairAsset,
                keccak256(bytes(name)),
                keccak256(bytes(ticker)),
                keccak256(bytes(uri)),
                supply,
                pairDeposit,
                expiry,
                nonce
            )
        );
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

    function _digest(bytes32 domain, bytes32 structHash) internal pure returns (bytes32) {
        return keccak256(abi.encodePacked("\x19\x01", domain, structHash));
    }
}
