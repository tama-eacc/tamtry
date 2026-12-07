// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {TamtryCoin} from "../src/TamtryCoin.sol";
import {TamtryFactory} from "../src/TamtryFactory.sol";
import {
    AuthorizationExpired,
    BadAuthorization,
    BadIdentity,
    BadOperator,
    BadSuffix,
    BadSupply,
    BadUri,
    CooldownActive,
    DepositTooSmall,
    EthNotAccepted,
    FeeOnTransfer,
    NonceUsed,
    OperatorIsMultisig,
    QuoteNotAllowed,
    TwoCoins,
    Unauthorized,
    WrongChain,
    ZeroAddress
} from "../src/TamtryErrors.sol";
import {Fixture} from "./Fixture.sol";
import {DoubleLaunch, FeeOnTransferToken, NoReturnToken, StockToken, Token6} from "./mocks/Tokens.sol";

contract TamtryLaunchTest is Fixture {
    function test_domainAndChain() public view {
        (bytes1 fields, string memory name, string memory version, uint256 chainId, address verifying,,) =
            factory.eip712Domain();
        assertEq(fields, hex"0f");
        assertEq(name, "Tamtry Launchpad");
        assertEq(version, "1");
        assertEq(chainId, 4663);
        assertEq(verifying, address(factory));
        assertEq(factory.CHAIN_ID(), 4663);
        assertEq(factory.operator(), operator);
        assertEq(factory.multisig(), multisig);
        assertEq(factory.weth(), address(weth));
    }

    function test_constructorRejectsWrongChainOperatorAndEmptyWeth() public {
        vm.chainId(1);
        vm.expectRevert(WrongChain.selector);
        new TamtryFactory(operator, multisig, address(weth), 4663);
        vm.expectRevert(WrongChain.selector);
        new TamtryFactory(operator, multisig, address(weth), 0);
        // Any non-zero id that matches block.chainid is constructible.
        TamtryFactory onOne = new TamtryFactory(operator, multisig, address(weth), 1);
        assertEq(onOne.CHAIN_ID(), 1);
        vm.chainId(56);
        vm.expectRevert(WrongChain.selector);
        new TamtryFactory(operator, multisig, address(weth), 8453);
        vm.chainId(4663);
        vm.expectRevert(OperatorIsMultisig.selector);
        new TamtryFactory(operator, operator, address(weth), 4663);
        vm.expectRevert(ZeroAddress.selector);
        new TamtryFactory(address(0), multisig, address(weth), 4663);
        vm.expectRevert(ZeroAddress.selector);
        new TamtryFactory(operator, address(0), address(weth), 4663);
        vm.expectRevert(ZeroAddress.selector);
        new TamtryFactory(operator, multisig, address(0), 4663);
        vm.expectRevert(BadOperator.selector);
        new TamtryFactory(address(weth), multisig, address(weth), 4663);
        vm.expectRevert(QuoteNotAllowed.selector);
        new TamtryFactory(operator, multisig, address(0xBEEF), 4663);
    }

    function test_createOnWrongChainReverts() public {
        TamtryCoin coin = _ethCoin();
        assertTrue(factory.isCoin(address(coin)));
        vm.chainId(1);
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        vm.expectRevert(WrongChain.selector);
        factory.createCoin(launch, "");
    }

    function test_ethLaunchWrapsAndMintsOnceToThePool() public {
        uint256 creatorBefore = creator.balance;
        TamtryCoin coin = _ethCoin();
        assertEq(uint160(address(coin)) & 0xffff, 0x7a6c);
        assertEq(creator.balance, creatorBefore - DEPOSIT);
        assertEq(address(factory).balance, 0);
        assertEq(weth.balanceOf(address(factory)), 0);
        assertEq(weth.balanceOf(address(coin)), DEPOSIT);
        assertEq(coin.quoteReserve(), DEPOSIT);
        assertEq(coin.coinReserve(), SUPPLY);
        assertEq(coin.totalSupply(), SUPPLY);
        assertEq(coin.balanceOf(address(coin)), SUPPLY);
        assertEq(coin.balanceOf(creator), 0);
        assertEq(coin.creator(), creator);
        assertEq(coin.factory(), address(factory));
        assertEq(coin.feeMultisig(), multisig);
        assertEq(coin.quoteAsset(), address(weth));
        assertEq(coin.name(), "doge coin");
        assertEq(coin.symbol(), "DOGE");
        assertEq(coin.decimals(), 18);
        assertEq(coin.uri(), URI);
        assertEq(factory.coinCount(), 1);
        assertTrue(coin.live());
    }

    function test_tokenPairIsPulledFromCreator() public {
        StockToken stock = new StockToken();
        stock.mint(creator, 1000 ether);
        vm.prank(multisig);
        factory.setQuote(address(stock), 5 ether, true);
        vm.prank(creator);
        stock.approve(address(factory), 25 ether);
        TamtryFactory.Launch memory launch = _blank(address(stock), 25 ether);
        launch.name = "stock coin";
        launch.ticker = "STCK";
        TamtryCoin coin = _create(factory, creator, launch, false);
        assertEq(stock.balanceOf(address(factory)), 0);
        assertEq(stock.balanceOf(creator), 975 ether);
        assertEq(stock.balanceOf(address(coin)), 25 ether);
        assertEq(coin.quoteReserve(), 25 ether);
        assertEq(uint160(address(coin)) & 0xffff, 0x7a6c);
    }

    function test_wrongSuffixSaltReverts() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.salt = bytes32(uint256(1));
        address predicted = factory.predictCoin(launch, creator);
        if (uint160(predicted) & 0xffff == 0x7a6c) {
            launch.salt = bytes32(uint256(2));
            predicted = factory.predictCoin(launch, creator);
        }
        assertTrue(uint160(predicted) & 0xffff != 0x7a6c);
        vm.prank(creator);
        vm.expectRevert(BadSuffix.selector);
        factory.createCoin{value: DEPOSIT}(launch, "");
        assertEq(factory.coinCount(), 0);
    }

    function test_predictMatchesDeployedAddress() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        factory.createCoin{value: DEPOSIT}(launch, sig);
        assertEq(TamtryCoin(payable(predicted)).creator(), creator);
        assertEq(factory.predictCoin(launch, creator), predicted);
    }

    function test_twoCreatesInOneTransactionRevert() public {
        DoubleLaunch launcher = new DoubleLaunch();
        TamtryFactory.Launch memory a = _blank(address(weth), DEPOSIT);
        a.name = "alpha coin";
        a.ticker = "ALPHA";
        address predA;
        (a, predA) = _grind(factory, a, address(launcher));
        bytes memory sigA = _sign(OPERATOR_KEY, factory, address(launcher), a, predA);

        launcher.once{value: DEPOSIT}(factory, a, sigA);
        // The single launch consumed that salt's address. A second transaction can
        // still create a different coin. Rebuild a fresh alpha-sized launch for the pair.
        TamtryFactory.Launch memory c = _blank(address(weth), DEPOSIT);
        c.name = "gamma coin";
        c.ticker = "GAMMA";
        address predC;
        (c, predC) = _grind(factory, c, address(launcher));
        bytes memory sigC = _sign(OPERATOR_KEY, factory, address(launcher), c, predC);
        TamtryFactory.Launch memory d = _blank(address(weth), DEPOSIT);
        d.name = "delta coin";
        d.ticker = "DELTA";
        address predD;
        (d, predD) = _grind(factory, d, address(launcher));
        bytes memory sigD = _sign(OPERATOR_KEY, factory, address(launcher), d, predD);

        bytes memory reason = launcher.secondReverts{value: DEPOSIT * 2}(factory, c, sigC, d, sigD);
        assertEq(bytes4(reason), TwoCoins.selector);
        assertEq(factory.coinCount(), 2);
        assertTrue(factory.isCoin(predA));
        assertTrue(factory.isCoin(predC));
        assertFalse(factory.isCoin(predD));
        assertTrue(factory.usedNonce(c.nonce));
        assertFalse(factory.usedNonce(d.nonce));
    }

    function test_distinctNamesDoNotShareACooldown() public {
        string[4] memory names = ["alpha coin", "beta coin", "gamma coin", "delta coin"];
        string[4] memory tickers = ["ALPHA", "BETA", "GAMMA", "DELTA"];
        for (uint256 i; i < 4; ++i) {
            TamtryFactory.Launch memory launch = _blank(address(weth), MIN_DEPOSIT);
            launch.name = names[i];
            launch.ticker = tickers[i];
            _create(factory, creator, launch, true);
        }
        assertEq(factory.coinCount(), 4);
    }

    function test_sameNameCooldownIs3600Seconds() public {
        TamtryFactory.Launch memory first = _blank(address(weth), DEPOSIT);
        _create(factory, creator, first, true);
        vm.warp(block.timestamp + 3599);
        TamtryFactory.Launch memory early = _blank(address(weth), DEPOSIT);
        address predicted;
        (early, predicted) = _grind(factory, early, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, early, predicted);
        vm.prank(creator);
        vm.expectRevert(CooldownActive.selector);
        factory.createCoin{value: DEPOSIT}(early, sig);
        vm.warp(block.timestamp + 1);
        TamtryFactory.Launch memory later = _blank(address(weth), DEPOSIT);
        _create(factory, creator, later, true);
        assertEq(factory.coinCount(), 2);
        (bool set, uint64 at) = factory.launchedAt("doge coin", "DOGE");
        assertTrue(set);
        assertEq(at, uint64(block.timestamp));
    }

    function test_differentTickerIsADifferentCoin() public {
        _create(factory, creator, _blank(address(weth), DEPOSIT), true);
        TamtryFactory.Launch memory other = _blank(address(weth), DEPOSIT);
        other.ticker = "CAT";
        _create(factory, creator, other, true);
        assertEq(factory.coinCount(), 2);
    }

    function test_identityRejections() public {
        _expectIdentity("Doge", "DOGE");
        _expectIdentity(" doge", "DOGE");
        _expectIdentity("doge ", "DOGE");
        _expectIdentity("doge", "doge");
        _expectIdentity("doge", "DO GE");
        _expectIdentity("", "DOGE");
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.uri = "";
        vm.prank(creator);
        vm.expectRevert(BadUri.selector);
        factory.createCoin{value: DEPOSIT}(launch, "");
        launch = _blank(address(weth), DEPOSIT);
        launch.supplyWhole = 999_999;
        vm.prank(creator);
        vm.expectRevert(BadSupply.selector);
        factory.createCoin{value: DEPOSIT}(launch, "");
    }

    function test_whitelistAndMinimumDeposit() public {
        StockToken stock = new StockToken();
        stock.mint(creator, 100 ether);
        vm.prank(creator);
        stock.approve(address(factory), type(uint256).max);
        TamtryFactory.Launch memory launch = _blank(address(stock), 5 ether);
        launch.ticker = "STCK";
        vm.expectRevert(QuoteNotAllowed.selector);
        vm.prank(creator);
        factory.createCoin(launch, "");

        vm.prank(alice);
        vm.expectRevert(Unauthorized.selector);
        factory.setQuote(address(stock), 5 ether, true);
        vm.prank(multisig);
        vm.expectRevert(DepositTooSmall.selector);
        factory.setQuote(address(stock), 0, true);
        vm.prank(multisig);
        vm.expectRevert(QuoteNotAllowed.selector);
        factory.setQuote(address(0xBEEF), 1, true);

        vm.prank(multisig);
        factory.setQuote(address(stock), 5 ether, true);
        launch.pairDeposit = 5 ether - 1;
        vm.prank(creator);
        vm.expectRevert(DepositTooSmall.selector);
        factory.createCoin(launch, "");

        launch = _blank(address(stock), 5 ether);
        launch.ticker = "STCK";
        _create(factory, creator, launch, false);

        vm.prank(multisig);
        factory.setQuote(address(stock), 5 ether, false);
        TamtryFactory.Launch memory again = _blank(address(stock), 5 ether);
        again.name = "other coin";
        again.ticker = "OTHR";
        vm.prank(creator);
        vm.expectRevert(QuoteNotAllowed.selector);
        factory.createCoin(again, "");
        assertEq(factory.coinCount(), 1);
    }

    function test_cannotWhitelistATamtryCoinAsQuote() public {
        TamtryCoin coin = _ethCoin();
        assertTrue(factory.isCoin(address(coin)));
        vm.prank(multisig);
        vm.expectRevert(QuoteNotAllowed.selector);
        factory.setQuote(address(coin), 1 ether, true);
        vm.prank(multisig);
        vm.expectRevert(QuoteNotAllowed.selector);
        factory.setQuote(address(coin), 1 ether, false);
        (uint256 minDeposit, bool enabled) = factory.quotes(address(coin));
        assertEq(minDeposit, 0);
        assertFalse(enabled);
    }

    function test_ethValueMustMatchAndTokenRejectsValue() public {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        vm.prank(creator);
        vm.expectRevert(EthNotAccepted.selector);
        factory.createCoin{value: DEPOSIT - 1}(launch, sig);

        StockToken stock = new StockToken();
        stock.mint(creator, 20 ether);
        vm.prank(multisig);
        factory.setQuote(address(stock), 1 ether, true);
        vm.prank(creator);
        stock.approve(address(factory), 20 ether);
        TamtryFactory.Launch memory tokenLaunch = _blank(address(stock), 2 ether);
        tokenLaunch.ticker = "STCK";
        address tokenPredicted;
        (tokenLaunch, tokenPredicted) = _grind(factory, tokenLaunch, creator);
        bytes memory tokenSig = _sign(OPERATOR_KEY, factory, creator, tokenLaunch, tokenPredicted);
        vm.prank(creator);
        vm.expectRevert(EthNotAccepted.selector);
        factory.createCoin{value: 1}(tokenLaunch, tokenSig);
    }

    function test_onlyFeeMultisigCanGrowTheQuoteAllowlist() public {
        StockToken token = new StockToken();
        vm.prank(operator);
        vm.expectRevert(Unauthorized.selector);
        factory.setQuote(address(token), 1 ether, true);
        vm.prank(alice);
        vm.expectRevert(Unauthorized.selector);
        factory.setQuote(address(token), 1 ether, true);
        address nextOwner = vm.addr(0x0A11);
        vm.prank(multisig);
        factory.transferOwnership(nextOwner);
        vm.prank(nextOwner);
        factory.acceptOwnership();
        assertEq(factory.owner(), nextOwner);
        vm.prank(nextOwner);
        vm.expectRevert(Unauthorized.selector);
        factory.setQuote(address(token), 2 ether, true);
        vm.prank(multisig);
        factory.setQuote(address(token), 2 ether, true);
        (uint256 minDeposit, bool enabled) = factory.quotes(address(token));
        assertEq(minDeposit, 2 ether);
        assertTrue(enabled);
        vm.prank(multisig);
        factory.setQuote(address(token), 3 ether, false);
        (, enabled) = factory.quotes(address(token));
        assertFalse(enabled);
    }

    /// A quote enabled after deployment does not need a new factory.
    /// Ten tokens at 6 decimals is `10_000_000` base units, not `10 ether`.
    function test_sixDecimalQuoteUsesBaseUnitsWithoutRedeploy() public {
        Token6 usdc = new Token6();
        assertEq(usdc.decimals(), 6);
        uint256 minDeposit = 10_000_000;
        vm.prank(multisig);
        factory.setQuote(address(usdc), minDeposit, true);
        usdc.mint(creator, 50_000_000);
        vm.prank(creator);
        usdc.approve(address(factory), minDeposit);
        TamtryFactory.Launch memory tooSmall = _blank(address(usdc), minDeposit - 1);
        tooSmall.ticker = "TINY";
        address tinyPredicted;
        (tooSmall, tinyPredicted) = _grind(factory, tooSmall, creator);
        bytes memory tinySig = _sign(OPERATOR_KEY, factory, creator, tooSmall, tinyPredicted);
        vm.prank(creator);
        vm.expectRevert(DepositTooSmall.selector);
        factory.createCoin(tooSmall, tinySig);
        TamtryFactory.Launch memory launch = _blank(address(usdc), minDeposit);
        launch.ticker = "USDC6";
        TamtryCoin coin = _create(factory, creator, launch, false);
        assertEq(coin.quoteReserve(), minDeposit);
        assertEq(usdc.balanceOf(address(coin)), minDeposit);
        assertEq(factory.coinCount(), 1);
    }

    function test_feeOnTransferQuoteReverts() public {
        FeeOnTransferToken token = new FeeOnTransferToken();
        token.mint(creator, 100 ether);
        vm.prank(multisig);
        factory.setQuote(address(token), 1 ether, true);
        vm.prank(creator);
        token.approve(address(factory), 100 ether);
        TamtryFactory.Launch memory launch = _blank(address(token), 10 ether);
        launch.ticker = "FEET";
        address predicted;
        (launch, predicted) = _grind(factory, launch, creator);
        bytes memory sig = _sign(OPERATOR_KEY, factory, creator, launch, predicted);
        uint256 beforeBal = token.balanceOf(creator);
        vm.prank(creator);
        vm.expectRevert(FeeOnTransfer.selector);
        factory.createCoin(launch, sig);
        assertEq(token.balanceOf(creator), beforeBal);
        assertEq(factory.coinCount(), 0);
        assertFalse(factory.usedNonce(launch.nonce));
    }

    function test_noReturnDataTokenIsAccepted() public {
        NoReturnToken token = new NoReturnToken();
        token.mint(creator, 30 ether);
        vm.prank(multisig);
        factory.setQuote(address(token), 1 ether, true);
        vm.prank(creator);
        token.approve(address(factory), 30 ether);
        TamtryFactory.Launch memory launch = _blank(address(token), 4 ether);
        launch.ticker = "USDTX";
        TamtryCoin coin = _create(factory, creator, launch, false);
        assertEq(token.balanceOf(address(coin)), 4 ether);
        assertEq(token.balanceOf(address(factory)), 0);
    }

    function test_rawEthIsRejected() public {
        (bool sent,) = address(factory).call{value: 1 ether}("");
        assertFalse(sent);
        TamtryCoin coin = _ethCoin();
        (bool sentCoin,) = address(coin).call{value: 1 ether}("");
        assertFalse(sentCoin);
        assertEq(address(factory).balance, 0);
        assertEq(address(coin).balance, 0);
    }

    function test_sourceHasNoDelegatecallOrSelfdestruct() public view {
        string memory factorySrc = vm.readFile("src/TamtryFactory.sol");
        string memory coinSrc = vm.readFile("src/TamtryCoin.sol");
        string memory mathSrc = vm.readFile("src/TamtryMath.sol");
        assertFalse(_has(factorySrc, "delegatecall"));
        assertFalse(_has(factorySrc, "selfdestruct"));
        assertFalse(_has(coinSrc, "delegatecall"));
        assertFalse(_has(coinSrc, "selfdestruct"));
        assertFalse(_has(mathSrc, "delegatecall"));
        assertFalse(_has(mathSrc, "selfdestruct"));
    }

    function _expectIdentity(string memory name, string memory ticker) internal {
        TamtryFactory.Launch memory launch = _blank(address(weth), DEPOSIT);
        launch.name = name;
        launch.ticker = ticker;
        vm.prank(creator);
        vm.expectRevert(BadIdentity.selector);
        factory.createCoin{value: DEPOSIT}(launch, "");
    }

    function _has(string memory hay, string memory needle) internal pure returns (bool) {
        bytes memory h = bytes(hay);
        bytes memory n = bytes(needle);
        if (n.length == 0 || h.length < n.length) return false;
        for (uint256 i; i + n.length <= h.length; ++i) {
            bool matchAll = true;
            for (uint256 j; j < n.length; ++j) {
                if (h[i + j] != n[j]) {
                    matchAll = false;
                    break;
                }
            }
            if (matchAll) return true;
        }
        return false;
    }
}
