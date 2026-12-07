import {
  concat,
  encodeAbiParameters,
  encodeFunctionData,
  getCreate2Address,
  hashTypedData,
  keccak256,
  toBytes,
  toFunctionSelector,
  type Address,
  type Hex,
} from "viem";

/** Robinhood Chain id. Digest builders take an explicit chainId and do not default to this. */
export const ROBINHOOD_CHAIN_ID = 4663;
export const LAUNCH_TYPE =
  "Launch(address creator,address coin,address pairAsset,string name,string ticker,string uri,uint256 supply,uint256 pairDeposit,uint256 expiry,bytes32 nonce)";

export const launchTypeHash = keccak256(toBytes(LAUNCH_TYPE));

export const factoryAbi = [
  {
    type: "function",
    name: "createCoin",
    stateMutability: "payable",
    inputs: [
      {
        name: "launch",
        type: "tuple",
        components: [
          { name: "name", type: "string" },
          { name: "ticker", type: "string" },
          { name: "uri", type: "string" },
          { name: "supplyWhole", type: "uint256" },
          { name: "pairDeposit", type: "uint256" },
          { name: "pairAsset", type: "address" },
          { name: "expiry", type: "uint256" },
          { name: "nonce", type: "bytes32" },
          { name: "salt", type: "bytes32" },
        ],
      },
      { name: "signature", type: "bytes" },
    ],
    outputs: [],
  },
  {
    type: "function",
    name: "isCoin",
    stateMutability: "view",
    inputs: [{ name: "", type: "address" }],
    outputs: [{ name: "", type: "bool" }],
  },
  {
    type: "function",
    name: "coinCreationCode",
    stateMutability: "pure",
    inputs: [],
    outputs: [{ name: "", type: "bytes" }],
  },
  {
    type: "function",
    name: "multisig",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "address" }],
  },
  {
    type: "function",
    name: "weth",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "address" }],
  },
  {
    type: "function",
    name: "operator",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "address" }],
  },
  {
    type: "function",
    name: "quotes",
    stateMutability: "view",
    inputs: [{ name: "", type: "address" }],
    outputs: [
      { name: "minDeposit", type: "uint256" },
      { name: "enabled", type: "bool" },
    ],
  },
] as const;

export const coinAbi = [
  {
    type: "function",
    name: "swap",
    stateMutability: "nonpayable",
    inputs: [
      { name: "side", type: "uint8" },
      { name: "amountIn", type: "uint256" },
      { name: "minOut", type: "uint256" },
      { name: "deadline", type: "uint256" },
    ],
    outputs: [],
  },
  {
    type: "function",
    name: "claimHolder",
    stateMutability: "nonpayable",
    inputs: [],
    outputs: [],
  },
  {
    type: "function",
    name: "claimCreator",
    stateMutability: "nonpayable",
    inputs: [],
    outputs: [],
  },
  {
    type: "function",
    name: "crankBuyback",
    stateMutability: "nonpayable",
    inputs: [
      { name: "maxIn", type: "uint256" },
      { name: "minOut", type: "uint256" },
      { name: "deadline", type: "uint256" },
    ],
    outputs: [],
  },
  {
    type: "function",
    name: "openHolder",
    stateMutability: "nonpayable",
    inputs: [{ name: "account", type: "address" }],
    outputs: [],
  },
  {
    type: "function",
    name: "factory",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "address" }],
  },
  {
    type: "function",
    name: "creator",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "address" }],
  },
  {
    type: "function",
    name: "quoteAsset",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "address" }],
  },
  {
    type: "function",
    name: "holders",
    stateMutability: "view",
    inputs: [{ name: "", type: "address" }],
    outputs: [
      { name: "balance", type: "uint256" },
      { name: "pending", type: "uint256" },
      { name: "indexPaid", type: "uint256" },
      { name: "weightBps", type: "uint64" },
      { name: "holdSince", type: "uint64" },
      { name: "exists", type: "bool" },
    ],
  },
  {
    type: "function",
    name: "coinReserve",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "uint256" }],
  },
  {
    type: "function",
    name: "quoteReserve",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "uint256" }],
  },
  {
    type: "function",
    name: "holderIndex",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "uint256" }],
  },
  {
    type: "function",
    name: "buybackOwed",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "uint256" }],
  },
  {
    type: "function",
    name: "creatorOwed",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "uint256" }],
  },
  {
    type: "function",
    name: "name",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "string" }],
  },
  {
    type: "function",
    name: "symbol",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "string" }],
  },
  {
    type: "function",
    name: "uri",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "string" }],
  },
] as const;

export const erc20Abi = [
  {
    type: "function",
    name: "approve",
    stateMutability: "nonpayable",
    inputs: [
      { name: "spender", type: "address" },
      { name: "amount", type: "uint256" },
    ],
    outputs: [{ name: "", type: "bool" }],
  },
  {
    type: "function",
    name: "decimals",
    stateMutability: "view",
    inputs: [],
    outputs: [{ name: "", type: "uint8" }],
  },
  {
    type: "function",
    name: "allowance",
    stateMutability: "view",
    inputs: [
      { name: "owner", type: "address" },
      { name: "spender", type: "address" },
    ],
    outputs: [{ name: "", type: "uint256" }],
  },
] as const;

export type LaunchTuple = {
  name: string;
  ticker: string;
  uri: string;
  supplyWhole: bigint;
  pairDeposit: bigint;
  pairAsset: Address;
  expiry: bigint;
  nonce: Hex;
  salt: Hex;
};

export function initCodeHash(creationCode: Hex, args: {
  factory: Address;
  creator: Address;
  pair: Address;
  multisig: Address;
  name: string;
  ticker: string;
  uri: string;
  supplyWhole: bigint;
  pairDeposit: bigint;
}): Hex {
  const encoded = encodeAbiParameters(
    [
      { type: "address" },
      { type: "address" },
      { type: "address" },
      { type: "address" },
      { type: "string" },
      { type: "string" },
      { type: "string" },
      { type: "uint256" },
      { type: "uint256" },
    ],
    [
      args.factory,
      args.creator,
      args.pair,
      args.multisig,
      args.name,
      args.ticker,
      args.uri,
      args.supplyWhole,
      args.pairDeposit,
    ],
  );
  return keccak256(concat([creationCode, encoded]));
}

export function predictCoin(factory: Address, salt: Hex, initHash: Hex): Address {
  return getCreate2Address({ from: factory, salt, bytecodeHash: initHash });
}

export function grindSalt(
  factory: Address,
  initHash: Hex,
  max = 200_000,
  from = 1,
): { salt: Hex; address: Address } | null {
  for (let i = from; i < from + max; i += 1) {
    const salt = `0x${i.toString(16).padStart(64, "0")}` as Hex;
    const address = predictCoin(factory, salt, initHash);
    if (address.toLowerCase().endsWith("7a6c")) return { salt, address };
  }
  return null;
}

export function eip712Digest(args: {
  chainId: number;
  factory: Address;
  creator: Address;
  coin: Address;
  pairAsset: Address;
  name: string;
  ticker: string;
  uri: string;
  supply: bigint;
  pairDeposit: bigint;
  expiry: bigint;
  nonce: Hex;
}): Hex {
  return hashTypedData({
    domain: {
      name: "Tamtry Launchpad",
      version: "1",
      chainId: args.chainId,
      verifyingContract: args.factory,
    },
    types: {
      Launch: [
        { name: "creator", type: "address" },
        { name: "coin", type: "address" },
        { name: "pairAsset", type: "address" },
        { name: "name", type: "string" },
        { name: "ticker", type: "string" },
        { name: "uri", type: "string" },
        { name: "supply", type: "uint256" },
        { name: "pairDeposit", type: "uint256" },
        { name: "expiry", type: "uint256" },
        { name: "nonce", type: "bytes32" },
      ],
    },
    primaryType: "Launch",
    message: {
      creator: args.creator,
      coin: args.coin,
      pairAsset: args.pairAsset,
      name: args.name,
      ticker: args.ticker,
      uri: args.uri,
      supply: args.supply,
      pairDeposit: args.pairDeposit,
      expiry: args.expiry,
      nonce: args.nonce,
    },
  });
}

export function createCoinCall(launch: LaunchTuple, signature: Hex, weth: Address): { to: never; data: Hex; value: bigint } {
  const data = encodeFunctionData({
    abi: factoryAbi,
    functionName: "createCoin",
    args: [launch, signature],
  });
  const value = launch.pairAsset.toLowerCase() === weth.toLowerCase() ? launch.pairDeposit : 0n;
  if (launch.pairAsset.toLowerCase() !== weth.toLowerCase() && value !== 0n) throw new Error("value");
  return { to: undefined as never, data, value };
}

export const CREATE_COIN_SELECTOR = toFunctionSelector(
  "createCoin((string,string,string,uint256,uint256,address,uint256,bytes32,bytes32),bytes)",
);

export function swapCall(side: "buy" | "sell", amountIn: bigint, minOut: bigint, deadline: bigint): Hex {
  return encodeFunctionData({
    abi: coinAbi,
    functionName: "swap",
    args: [side === "buy" ? 0 : 1, amountIn, minOut, deadline],
  });
}

export function openHolderCall(account: Address): Hex {
  return encodeFunctionData({ abi: coinAbi, functionName: "openHolder", args: [account] });
}

export function approveCall(spender: Address, amount: bigint): Hex {
  return encodeFunctionData({ abi: erc20Abi, functionName: "approve", args: [spender, amount] });
}

export function claimHolderCall(): Hex {
  return encodeFunctionData({ abi: coinAbi, functionName: "claimHolder", args: [] });
}

export function claimCreatorCall(): Hex {
  return encodeFunctionData({ abi: coinAbi, functionName: "claimCreator", args: [] });
}

export function crankCall(maxIn: bigint, minOut: bigint, deadline: bigint): Hex {
  return encodeFunctionData({ abi: coinAbi, functionName: "crankBuyback", args: [maxIn, minOut, deadline] });
}
