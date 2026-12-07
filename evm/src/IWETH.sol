// SPDX-License-Identifier: MIT
pragma solidity 0.8.31;

interface IWETH {
    function deposit() external payable;
    function transfer(address to, uint256 value) external returns (bool);
    function balanceOf(address account) external view returns (uint256);
}
