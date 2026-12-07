// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

import {ECDSA} from "@openzeppelin/contracts/utils/cryptography/ECDSA.sol";
import {TamtryFactory} from "../../src/TamtryFactory.sol";

contract WETH9 {
    string public name = "Wrapped Ether";
    string public symbol = "WETH";
    uint8 public decimals = 18;
    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    event Transfer(address indexed from, address indexed to, uint256 value);
    event Approval(address indexed owner, address indexed spender, uint256 value);

    function deposit() public payable {
        balanceOf[msg.sender] += msg.value;
        emit Transfer(address(0), msg.sender, msg.value);
    }

    function withdraw(uint256 wad) external {
        require(balanceOf[msg.sender] >= wad, "bal");
        balanceOf[msg.sender] -= wad;
        (bool ok,) = msg.sender.call{value: wad}("");
        require(ok, "send");
        emit Transfer(msg.sender, address(0), wad);
    }

    function approve(address spender, uint256 value) external returns (bool) {
        allowance[msg.sender][spender] = value;
        emit Approval(msg.sender, spender, value);
        return true;
    }

    function transfer(address to, uint256 value) external returns (bool) {
        return _move(msg.sender, to, value);
    }

    function transferFrom(address from, address to, uint256 value) external returns (bool) {
        _dropAllowance(from, value);
        return _move(from, to, value);
    }

    function _dropAllowance(address from, uint256 value) internal {
        uint256 a = allowance[from][msg.sender];
        if (a != type(uint256).max) {
            require(a >= value, "allow");
            allowance[from][msg.sender] = a - value;
        }
    }

    function _move(address from, address to, uint256 value) internal returns (bool) {
        require(balanceOf[from] >= value, "bal");
        balanceOf[from] -= value;
        balanceOf[to] += value;
        emit Transfer(from, to, value);
        return true;
    }

    receive() external payable {
        deposit();
    }
}

contract StockToken {
    string public name = "Stock";
    string public symbol = "STOCK";
    uint8 public decimals = 18;
    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
    }

    function approve(address spender, uint256 value) external returns (bool) {
        allowance[msg.sender][spender] = value;
        return true;
    }

    function transfer(address to, uint256 value) external virtual returns (bool) {
        return _move(msg.sender, to, value);
    }

    function transferFrom(address from, address to, uint256 value) external virtual returns (bool) {
        uint256 a = allowance[from][msg.sender];
        if (a != type(uint256).max) {
            require(a >= value, "allow");
            allowance[from][msg.sender] = a - value;
        }
        return _move(from, to, value);
    }

    function _move(address from, address to, uint256 value) internal returns (bool) {
        require(balanceOf[from] >= value, "bal");
        balanceOf[from] -= value;
        balanceOf[to] += value;
        return true;
    }
}

/// Six-decimal stable mock. `minDeposit` is raw base units, not `ether`.
contract Token6 is StockToken {
    constructor() {
        decimals = 6;
    }
}

/// Moves `value - fee` and still returns true. Balance delta will not match `value`.
contract FeeOnTransferToken is StockToken {
    function transferFrom(address from, address to, uint256 value) external override returns (bool) {
        uint256 a = allowance[from][msg.sender];
        if (a != type(uint256).max) {
            require(a >= value, "allow");
            allowance[from][msg.sender] = a - value;
        }
        uint256 fee = value / 10;
        if (fee == 0) fee = 1;
        require(value > fee, "fee");
        balanceOf[from] -= value;
        balanceOf[to] += value - fee;
        return true;
    }

    function transfer(address to, uint256 value) external override returns (bool) {
        uint256 fee = value / 10;
        if (fee == 0) fee = 1;
        require(value > fee, "fee");
        balanceOf[msg.sender] -= value;
        balanceOf[to] += value - fee;
        return true;
    }
}

/// Successful transfer with no return data, the USDT shape.
contract NoReturnToken {
    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
    }

    function approve(address spender, uint256 value) external {
        allowance[msg.sender][spender] = value;
    }

    function transfer(address to, uint256 value) external {
        balanceOf[msg.sender] -= value;
        balanceOf[to] += value;
    }

    function transferFrom(address from, address to, uint256 value) external {
        uint256 a = allowance[from][msg.sender];
        if (a != type(uint256).max) {
            allowance[from][msg.sender] = a - value;
        }
        balanceOf[from] -= value;
        balanceOf[to] += value;
    }
}

contract FalseReturnToken is StockToken {
    function transfer(address, uint256) external pure override returns (bool) {
        return false;
    }

    function transferFrom(address, address, uint256) external pure override returns (bool) {
        return false;
    }
}

contract ReentrantToken is StockToken {
    address public factory;
    address public coin;
    address public attacker;
    bytes public secondCall;
    uint256 public secondValue;
    bool internal entered;
    uint256 public attempts;
    uint256 public successes;

    function setTargets(address factory_, address coin_, address attacker_) external {
        factory = factory_;
        coin = coin_;
        attacker = attacker_;
    }

    function setSecond(bytes calldata data, uint256 value) external {
        secondCall = data;
        secondValue = value;
    }

    function transfer(address to, uint256 value) external override returns (bool) {
        _attack();
        return _move(msg.sender, to, value);
    }

    function transferFrom(address from, address to, uint256 value) external override returns (bool) {
        _attack();
        uint256 a = allowance[from][msg.sender];
        if (a != type(uint256).max) {
            require(a >= value, "allow");
            allowance[from][msg.sender] = a - value;
        }
        return _move(from, to, value);
    }

    function _attack() internal {
        if (entered) return;
        entered = true;
        attempts += 1;
        if (coin != address(0)) {
            successes += _try(coin, abi.encodeWithSignature("claimHolder()"));
            successes += _try(coin, abi.encodeWithSignature("claimCreator()"));
            successes += _try(coin, abi.encodeWithSignature("withdrawProtocol(address)", attacker));
            successes += _try(
                coin,
                abi.encodeWithSignature(
                    "crankBuyback(uint256,uint256,uint256)", uint256(1), uint256(0), type(uint256).max
                )
            );
            successes += _try(
                coin,
                abi.encodeWithSignature(
                    "swap(uint8,uint256,uint256,uint256)", uint8(0), uint256(1), uint256(0), type(uint256).max
                )
            );
            successes += _try(coin, abi.encodeWithSignature("transfer(address,uint256)", attacker, uint256(1)));
        }
        if (factory != address(0)) {
            successes += _try(
                factory, abi.encodeWithSignature("setQuote(address,uint256,bool)", address(this), uint256(1), false)
            );
            if (secondCall.length != 0) {
                successes += _tryValue(factory, secondValue, secondCall);
            }
        }
        entered = false;
    }

    function _try(address target, bytes memory data) internal returns (uint256) {
        (bool ok,) = target.call{gas: 200_000}(data);
        return ok ? 1 : 0;
    }

    function _tryValue(address target, uint256 value, bytes memory data) internal returns (uint256) {
        (bool ok,) = target.call{gas: 200_000, value: value}(data);
        return ok ? 1 : 0;
    }
}

contract ERC1271Wallet {
    address public owner;
    bool public reject;

    constructor(address owner_) {
        owner = owner_;
    }

    function setReject(bool value) external {
        reject = value;
    }

    function isValidSignature(bytes32 hash, bytes memory signature) external view returns (bytes4) {
        if (reject) return 0xffffffff;
        (address recovered, ECDSA.RecoverError err,) = ECDSA.tryRecover(hash, signature);
        if (err == ECDSA.RecoverError.NoError && recovered == owner) return 0x1626ba7e;
        return 0xffffffff;
    }
}

contract DoubleLaunch {
    function once(TamtryFactory factory, TamtryFactory.Launch calldata launch, bytes calldata signature)
        external
        payable
    {
        factory.createCoin{value: msg.value}(launch, signature);
    }

    function secondReverts(
        TamtryFactory factory,
        TamtryFactory.Launch calldata first,
        bytes calldata firstSig,
        TamtryFactory.Launch calldata second,
        bytes calldata secondSig
    ) external payable returns (bytes memory reason) {
        factory.createCoin{value: first.pairDeposit}(first, firstSig);
        try factory.createCoin{value: msg.value - first.pairDeposit}(second, secondSig) {
            revert("second create succeeded");
        } catch (bytes memory err) {
            return err;
        }
    }
}
