// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {StdUtils} from "forge-std/StdUtils.sol";
import {Vm} from "forge-std/Vm.sol";
import {TamtryCoin} from "../src/TamtryCoin.sol";
import {TamtryMath} from "../src/TamtryMath.sol";
import {WETH9} from "./mocks/Tokens.sol";
import {Fixture} from "./Fixture.sol";

contract TamtryHandler is StdUtils {
    Vm internal constant vm = Vm(address(uint160(uint256(keccak256("hevm cheat code")))));
    TamtryCoin public coin;
    WETH9 public weth;
    address[] public actors;
    address public creator;
    address public multisig;

    uint256 public expectedHolderFees;
    uint256 public expectedCreatorFees;
    uint256 public expectedProtocolFees;
    uint256 public expectedBuyback;
    uint256 public holderPaid;
    uint256 public creatorPaid;
    uint256 public protocolPaid;
    uint256 public buybackSpent;
    uint256 public initialSupply;
    bool public supplyGrew;
    bool public kDropped;

    constructor(TamtryCoin coin_, WETH9 weth_, address[3] memory actors_, address creator_, address multisig_) {
        coin = coin_;
        weth = weth_;
        creator = creator_;
        multisig = multisig_;
        for (uint256 i; i < actors_.length; ++i) {
            actors.push(actors_[i]);
        }
        initialSupply = coin.totalSupply();
    }

    function actorCount() external view returns (uint256) {
        return actors.length;
    }

    function previewBuy(uint256 c, uint256 q, uint256 amount) external pure returns (TamtryMath.BuyQuote memory) {
        return TamtryMath.buy(c, q, amount);
    }

    function previewSell(uint256 c, uint256 q, uint256 amount) external pure returns (TamtryMath.SellQuote memory) {
        return TamtryMath.sell(c, q, amount);
    }

    function buy(uint256 actorSeed, uint256 amount) external {
        address actor = actors[actorSeed % actors.length];
        uint256 bal = weth.balanceOf(actor);
        if (bal < 34) return;
        amount = bound(amount, 34, bal);
        uint256 c0 = coin.coinReserve();
        uint256 q0 = coin.quoteReserve();
        TamtryMath.BuyQuote memory q;
        try this.previewBuy(c0, q0, amount) returns (TamtryMath.BuyQuote memory got) {
            q = got;
        } catch {
            return;
        }
        uint256 h0 = coin.holderOwed();
        uint256 p0 = coin.protocolOwed();
        uint256 cr0 = coin.creatorOwed();
        uint256 b0 = coin.buybackOwed();
        uint256 coinsBefore = coin.balanceOf(actor);
        vm.startPrank(actor);
        try coin.swap(TamtryCoin.Side.Buy, amount, 0, block.timestamp) {
            vm.stopPrank();
        } catch {
            vm.stopPrank();
            return;
        }
        require(coin.holderOwed() - h0 == q.holder, "holder");
        require(coin.protocolOwed() - p0 == q.protocol, "protocol");
        require(coin.creatorOwed() - cr0 == q.creatorShare, "creator");
        require(coin.buybackOwed() - b0 == q.buyback, "buyback");
        require(coin.balanceOf(actor) - coinsBefore == q.coinOut, "out");
        require(weth.balanceOf(actor) == bal - amount, "in");
        require(q.protocol + q.creatorShare + q.holder + q.buyback == q.fee, "sum");
        _cap(q.protocol, q.fee);
        _cap(q.creatorShare, q.fee);
        _cap(q.holder, q.fee);
        _afterTrade(c0, q0);
        expectedHolderFees += q.holder;
        expectedCreatorFees += q.creatorShare;
        expectedProtocolFees += q.protocol;
        expectedBuyback += q.buyback;
    }

    function sell(uint256 actorSeed, uint256 amount) external {
        address actor = actors[actorSeed % actors.length];
        uint256 coins = coin.balanceOf(actor);
        if (coins == 0) return;
        amount = bound(amount, 1, coins);
        uint256 c0 = coin.coinReserve();
        uint256 q0 = coin.quoteReserve();
        TamtryMath.SellQuote memory q;
        try this.previewSell(c0, q0, amount) returns (TamtryMath.SellQuote memory got) {
            q = got;
        } catch {
            return;
        }
        uint256 h0 = coin.holderOwed();
        uint256 p0 = coin.protocolOwed();
        uint256 cr0 = coin.creatorOwed();
        uint256 b0 = coin.buybackOwed();
        uint256 quoteBefore = weth.balanceOf(actor);
        vm.startPrank(actor);
        try coin.swap(TamtryCoin.Side.Sell, amount, 0, block.timestamp) {
            vm.stopPrank();
        } catch {
            vm.stopPrank();
            return;
        }
        require(coin.holderOwed() - h0 == q.holder, "holder");
        require(coin.protocolOwed() - p0 == q.protocol, "protocol");
        require(coin.creatorOwed() - cr0 == q.creatorShare, "creator");
        require(coin.buybackOwed() - b0 == q.buyback, "buyback");
        require(weth.balanceOf(actor) - quoteBefore == q.quoteToUser, "out");
        require(coin.balanceOf(actor) == coins - amount, "in");
        _cap(q.protocol, q.fee);
        _cap(q.creatorShare, q.fee);
        _cap(q.holder, q.fee);
        _afterTrade(c0, q0);
        expectedHolderFees += q.holder;
        expectedCreatorFees += q.creatorShare;
        expectedProtocolFees += q.protocol;
        expectedBuyback += q.buyback;
    }

    function transferCoins(uint256 fromSeed, uint256 toSeed, uint256 amount) external {
        address from = actors[fromSeed % actors.length];
        address to = actors[toSeed % actors.length];
        uint256 bal = coin.balanceOf(from);
        if (bal == 0 || from == to) return;
        amount = bound(amount, 1, bal);
        vm.prank(from);
        coin.transfer(to, amount);
        require(coin.balanceOf(from) == bal - amount, "from");
    }

    function claimHolder(uint256 actorSeed) external {
        address actor = actors[actorSeed % actors.length];
        uint256 owed = coin.holderOwed();
        uint256 before = weth.balanceOf(actor);
        vm.prank(actor);
        try coin.claimHolder() {
            uint256 paid = weth.balanceOf(actor) - before;
            require(paid <= owed, "pot");
            require(paid > 0, "zero");
            holderPaid += paid;
        } catch {
            require(weth.balanceOf(actor) == before, "untouched");
        }
    }

    function claimCreator(uint256 actorSeed) external {
        address actor = actors[actorSeed % actors.length];
        uint256 owed = coin.creatorOwed();
        uint256 before = weth.balanceOf(actor);
        vm.prank(actor);
        try coin.claimCreator() {
            require(actor == creator, "who");
            uint256 paid = weth.balanceOf(actor) - before;
            require(paid == owed, "amount");
            creatorPaid += paid;
        } catch {
            require(weth.balanceOf(actor) == before, "untouched");
            require(coin.creatorOwed() == owed, "owed");
        }
    }

    function crank(uint256 maxIn, uint256 minOut) external {
        if (maxIn == 0) return;
        uint256 before = coin.buybackOwed();
        uint256 supplyBefore = coin.totalSupply();
        uint256 c0 = coin.coinReserve();
        uint256 q0 = coin.quoteReserve();
        uint256 p0 = coin.protocolOwed();
        uint256 cr0 = coin.creatorOwed();
        uint256 h0 = coin.holderOwed();
        vm.prank(actors[0]);
        try coin.crankBuyback(maxIn, minOut % 2 == 0 ? 0 : type(uint256).max, block.timestamp) {
            uint256 spent = before - coin.buybackOwed();
            require(spent <= maxIn && spent <= before, "chest");
            require(coin.quoteReserve() == q0 + spent, "reserve");
            require(coin.totalSupply() == supplyBefore - (c0 - coin.coinReserve()), "burn");
            require(coin.protocolOwed() == p0 && coin.creatorOwed() == cr0 && coin.holderOwed() == h0, "other");
            require(TamtryMath.kHolds(c0, q0, coin.coinReserve(), coin.quoteReserve()), "k");
            buybackSpent += spent;
            if (coin.totalSupply() > initialSupply) supplyGrew = true;
        } catch {
            require(coin.buybackOwed() == before, "untouched");
        }
    }

    function withdraw(uint256) external {
        uint256 owed = coin.protocolOwed();
        uint256 cr0 = coin.creatorOwed();
        uint256 h0 = coin.holderOwed();
        uint256 b0 = coin.buybackOwed();
        uint256 before = weth.balanceOf(multisig);
        vm.prank(multisig);
        try coin.withdrawProtocol(multisig) {
            uint256 paid = weth.balanceOf(multisig) - before;
            require(paid == owed, "amount");
            require(coin.creatorOwed() == cr0 && coin.holderOwed() == h0 && coin.buybackOwed() == b0, "other");
            protocolPaid += paid;
        } catch {
            require(weth.balanceOf(multisig) == before, "untouched");
            require(coin.protocolOwed() == owed, "owed");
        }
    }

    function warp(uint256 dt) external {
        dt = bound(dt, 0, 30 days);
        uint256 next = block.timestamp + dt;
        if (next > type(uint64).max) return;
        vm.warp(next);
    }

    function open(uint256 actorSeed) external {
        address actor = actors[actorSeed % actors.length];
        uint256 weighted = coin.holderWeighted();
        coin.openHolder(actor);
        require(coin.holderWeighted() == weighted, "open");
    }

    function _afterTrade(uint256 c0, uint256 q0) internal {
        if (!TamtryMath.kHolds(c0, q0, coin.coinReserve(), coin.quoteReserve())) kDropped = true;
        if (coin.totalSupply() > initialSupply) supplyGrew = true;
    }

    function _cap(uint256 part, uint256 fee) internal pure {
        if (fee == 0) {
            require(part == 0, "zero fee");
            return;
        }
        require(part * 100 <= fee * 40, "40%");
    }
}

contract TamtryInvariantTest is Fixture {
    TamtryHandler internal handler;
    TamtryCoin internal coin;

    function setUp() public override {
        super.setUp();
        coin = _ethCoin();
        _fund(alice, coin, 200 ether);
        _fund(bob, coin, 200 ether);
        _fund(carol, coin, 200 ether);
        address[3] memory actors = [alice, bob, carol];
        handler = new TamtryHandler(coin, weth, actors, creator, multisig);
        targetContract(address(handler));
        bytes4[] memory selectors = new bytes4[](9);
        selectors[0] = handler.buy.selector;
        selectors[1] = handler.sell.selector;
        selectors[2] = handler.transferCoins.selector;
        selectors[3] = handler.claimHolder.selector;
        selectors[4] = handler.claimCreator.selector;
        selectors[5] = handler.crank.selector;
        selectors[6] = handler.withdraw.selector;
        selectors[7] = handler.warp.selector;
        selectors[8] = handler.open.selector;
        targetSelector(FuzzSelector({addr: address(handler), selectors: selectors}));
        excludeContract(address(factory));
        excludeContract(address(coin));
        excludeContract(address(weth));
    }

    function invariant_holderClaimsNeverExceedPot() public view {
        assertLe(handler.holderPaid(), handler.expectedHolderFees());
        assertEq(handler.holderPaid() + coin.holderOwed(), handler.expectedHolderFees());
    }

    function invariant_creatorAndProtocolStayInTheirBuckets() public view {
        assertEq(handler.creatorPaid() + coin.creatorOwed(), handler.expectedCreatorFees());
        assertEq(handler.protocolPaid() + coin.protocolOwed(), handler.expectedProtocolFees());
        assertEq(handler.buybackSpent() + coin.buybackOwed(), handler.expectedBuyback());
    }

    function invariant_kNeverDecreasesAndSupplyDoesNotGrow() public view {
        assertFalse(handler.kDropped());
        assertFalse(handler.supplyGrew());
        assertLe(coin.totalSupply(), handler.initialSupply());
    }

    function invariant_poolStaysBacked() public view {
        uint256 need =
            coin.quoteReserve() + coin.protocolOwed() + coin.creatorOwed() + coin.holderOwed() + coin.buybackOwed();
        assertGe(weth.balanceOf(address(coin)), need);
        assertGe(coin.balanceOf(address(coin)), coin.coinReserve());
    }

    function invariant_actorBalancesMatchHolderRecords() public view {
        for (uint256 i; i < handler.actorCount(); ++i) {
            address actor = handler.actors(i);
            (uint256 bal,,,,,) = coin.holders(actor);
            assertEq(bal, coin.balanceOf(actor));
        }
        (uint256 poolBal,,,,,) = coin.holders(address(coin));
        (uint256 factoryBal,,,,,) = coin.holders(address(factory));
        assertEq(poolBal, 0);
        assertEq(factoryBal, 0);
    }
}
