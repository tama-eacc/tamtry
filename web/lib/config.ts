import { parseAddress } from "@/lib/address";
import { endpointOrigin } from "@/lib/security-env";
import { evmNumericId, nativeSymbol, type ChainId, type EvmChainId } from "@/lib/normalize";

export type QuoteAsset = {
  symbol: string;
  address: string;
  decimals: number;
  tokenProgram: "spl" | "token2022";
  wrapNative: boolean;
};

export type EvmChainPublic = {
  id: EvmChainId;
  chainId: number;
  label: string;
  nativeSymbol: "ETH" | "BNB";
  testnet: boolean;
  rpc: string | null;
  factory: string | null;
  feeMultisig: string | null;
  operator: string | null;
  quotes: QuoteAsset[];
  /** Testnets stay hidden until one of their public vars is set. Mainnets are always listed. */
  advertised: boolean;
};

export type PublicConfig = {
  demo: boolean;
  authUrl: string | null;
  authDomain: string | null;
  authUri: string | null;
  operatorPubkeyHex: string | null;
  solanaRpc: string | null;
  solanaProgram: string | null;
  /** The separate Token-2022 transfer-hook program every Tamtry mint names. */
  solanaHookProgram: string | null;
  solanaCluster: "mainnet" | "devnet" | "localnet" | null;
  solanaLookupTable: string | null;
  solanaQuotes: QuoteAsset[];
  evm: Record<EvmChainId, EvmChainPublic>;
  indexerUrl: string | null;
  imageHosts: string[];
};

const EVM_SPECS: Array<{
  id: EvmChainId;
  label: string;
  testnet: boolean;
  rpc: string;
  factory: string;
  multisig: string;
  operator: string;
  quotes: string;
}> = [
  {
    id: "robinhood",
    label: "Robinhood Chain",
    testnet: false,
    rpc: "NEXT_PUBLIC_TAMTRY_ROBINHOOD_RPC_URL",
    factory: "NEXT_PUBLIC_TAMTRY_FACTORY_ADDRESS",
    multisig: "NEXT_PUBLIC_TAMTRY_FEE_MULTISIG",
    operator: "NEXT_PUBLIC_TAMTRY_EVM_OPERATOR",
    quotes: "NEXT_PUBLIC_TAMTRY_ROBINHOOD_QUOTES",
  },
  {
    id: "bsc",
    label: "BNB Smart Chain",
    testnet: false,
    rpc: "NEXT_PUBLIC_TAMTRY_BSC_RPC_URL",
    factory: "NEXT_PUBLIC_TAMTRY_BSC_FACTORY_ADDRESS",
    multisig: "NEXT_PUBLIC_TAMTRY_BSC_FEE_MULTISIG",
    operator: "NEXT_PUBLIC_TAMTRY_BSC_OPERATOR",
    quotes: "NEXT_PUBLIC_TAMTRY_BSC_QUOTES",
  },
  {
    id: "bsc-testnet",
    label: "BSC Testnet",
    testnet: true,
    rpc: "NEXT_PUBLIC_TAMTRY_BSC_TESTNET_RPC_URL",
    factory: "NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FACTORY_ADDRESS",
    multisig: "NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FEE_MULTISIG",
    operator: "NEXT_PUBLIC_TAMTRY_BSC_TESTNET_OPERATOR",
    quotes: "NEXT_PUBLIC_TAMTRY_BSC_TESTNET_QUOTES",
  },
  {
    id: "base",
    label: "Base",
    testnet: false,
    rpc: "NEXT_PUBLIC_TAMTRY_BASE_RPC_URL",
    factory: "NEXT_PUBLIC_TAMTRY_BASE_FACTORY_ADDRESS",
    multisig: "NEXT_PUBLIC_TAMTRY_BASE_FEE_MULTISIG",
    operator: "NEXT_PUBLIC_TAMTRY_BASE_OPERATOR",
    quotes: "NEXT_PUBLIC_TAMTRY_BASE_QUOTES",
  },
  {
    id: "base-sepolia",
    label: "Base Sepolia",
    testnet: true,
    rpc: "NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_RPC_URL",
    factory: "NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_FACTORY_ADDRESS",
    multisig: "NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_FEE_MULTISIG",
    operator: "NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_OPERATOR",
    quotes: "NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_QUOTES",
  },
];

export const EVM_CHAIN_IDS: EvmChainId[] = EVM_SPECS.map((spec) => spec.id);

function flag(raw: string | undefined): boolean {
  return raw === "1" || raw === "true";
}

function evmAddress(raw: string | undefined): string | null {
  if (!raw) return null;
  const body = raw.startsWith("0x") || raw.startsWith("0X") ? raw.slice(2) : raw;
  if (!/^[0-9a-fA-F]{40}$/.test(body)) return null;
  return `0x${body.toLowerCase()}`;
}

function hex32(raw: string | undefined): string | null {
  if (!raw) return null;
  const body = raw.startsWith("0x") ? raw.slice(2) : raw;
  if (!/^[0-9a-fA-F]{64}$/.test(body)) return null;
  return body.toLowerCase();
}

function quotes(raw: string | undefined, chain: ChainId): QuoteAsset[] {
  if (!raw || !raw.trim()) return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const out: QuoteAsset[] = [];
  for (const item of parsed.slice(0, 16)) {
    if (!item || typeof item !== "object") continue;
    const row = item as Record<string, unknown>;
    if (typeof row.symbol !== "string" || typeof row.address !== "string") continue;
    if (!/^[A-Za-z0-9-]{1,16}$/.test(row.symbol)) continue;
    const address = parseAddress(chain, row.address);
    if (!address) continue;
    const decimals = row.decimals;
    if (typeof decimals !== "number" || !Number.isInteger(decimals) || decimals < 0 || decimals > 18) continue;
    const tokenProgram = row.tokenProgram === "token2022" ? "token2022" : "spl";
    const wrapNative = row.wrapNative === true;
    if (out.some((have) => have.address === address.canonical)) continue;
    out.push({
      symbol: row.symbol,
      address: address.canonical,
      decimals,
      tokenProgram,
      wrapNative,
    });
  }
  return out;
}

function hosts(raw: string | undefined): string[] {
  if (!raw) return [];
  const out: string[] = [];
  for (const part of raw.split(",")) {
    const host = part.trim().toLowerCase();
    if (!host || host.length > 253 || host.includes("*") || host.includes("/")) continue;
    if (!/^[a-z0-9.-]+$/.test(host)) continue;
    if (!out.includes(host)) out.push(host);
  }
  return out.slice(0, 8);
}

function endpointOf(env: Record<string, string | undefined>, key: string): string | null {
  const production = env.NODE_ENV === "production";
  const raw = env[key];
  const origin = endpointOrigin(raw, production);
  if (!origin || !raw) return null;
  const trimmed = raw.trim();
  try {
    const url = new URL(trimmed);
    if (url.origin !== origin && url.pathname === "/") return null;
    return trimmed;
  } catch {
    return null;
  }
}

function readEvm(env: Record<string, string | undefined>): Record<EvmChainId, EvmChainPublic> {
  const out = {} as Record<EvmChainId, EvmChainPublic>;
  for (const spec of EVM_SPECS) {
    const touched = [spec.rpc, spec.factory, spec.multisig, spec.operator, spec.quotes]
      .some((key) => (env[key] ?? "").trim() !== "");
    out[spec.id] = {
      id: spec.id,
      chainId: evmNumericId(spec.id),
      label: spec.label,
      nativeSymbol: nativeSymbol(spec.id),
      testnet: spec.testnet,
      rpc: endpointOf(env, spec.rpc),
      factory: parseAddress(spec.id, env[spec.factory] ?? "")?.canonical ?? null,
      feeMultisig: parseAddress(spec.id, env[spec.multisig] ?? "")?.canonical ?? null,
      operator: evmAddress(env[spec.operator]),
      quotes: quotes(env[spec.quotes], spec.id),
      advertised: spec.testnet ? touched : true,
    };
  }
  return out;
}

/** Null when unset, malformed, or equal to the Tamtry program id. */
function hookProgramOf(env: Record<string, string | undefined>): string | null {
  const hook = parseAddress("solana", env.NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID ?? "")?.canonical ?? null;
  const program = parseAddress("solana", env.NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID ?? "")?.canonical ?? null;
  return hook && hook !== program ? hook : null;
}

export function readConfig(env: Record<string, string | undefined>): PublicConfig {
  const domain = env.NEXT_PUBLIC_TAMTRY_AUTH_DOMAIN?.trim() ?? "";
  const uri = env.NEXT_PUBLIC_TAMTRY_AUTH_URI?.trim() ?? "";
  return {
    demo: flag(env.NEXT_PUBLIC_TAMTRY_DEMO),
    authUrl: endpointOf(env, "NEXT_PUBLIC_TAMTRY_AUTH_URL"),
    authDomain: domain && /^[a-z0-9.-]{1,253}$/i.test(domain) ? domain : null,
    authUri: uri.startsWith("https://") && uri.length < 200 ? uri : null,
    operatorPubkeyHex: hex32(env.NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY),
    solanaRpc: endpointOf(env, "NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL"),
    solanaProgram: parseAddress("solana", env.NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID ?? "")?.canonical ?? null,
    solanaHookProgram: hookProgramOf(env),
    solanaCluster: env.NEXT_PUBLIC_SOLANA_CLUSTER === "mainnet" || env.NEXT_PUBLIC_SOLANA_CLUSTER === "devnet" || env.NEXT_PUBLIC_SOLANA_CLUSTER === "localnet"
      ? env.NEXT_PUBLIC_SOLANA_CLUSTER
      : null,
    solanaLookupTable: parseAddress("solana", env.NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE ?? "")?.canonical ?? null,
    solanaQuotes: quotes(env.NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES, "solana"),
    evm: readEvm(env),
    indexerUrl: endpointOf(env, "NEXT_PUBLIC_TAMTRY_INDEXER_URL"),
    imageHosts: hosts(env.NEXT_PUBLIC_TAMTRY_IMAGE_HOSTS),
  };
}

export function chainReady(config: PublicConfig, chain: ChainId): boolean {
  if (chain === "solana") {
    return Boolean(config.solanaProgram && config.solanaHookProgram && config.solanaCluster && config.solanaRpc && config.authUrl && config.operatorPubkeyHex && config.solanaQuotes.length);
  }
  const row = config.evm[chain];
  return Boolean(row.factory && row.feeMultisig && row.rpc && config.authUrl && row.operator && row.quotes.length);
}

export function advertisedEvmChains(config: PublicConfig): EvmChainPublic[] {
  return EVM_CHAIN_IDS.filter((id) => config.evm[id].advertised).map((id) => config.evm[id]);
}

export function readyEvmChains(config: PublicConfig): EvmChainPublic[] {
  return EVM_CHAIN_IDS.filter((id) => chainReady(config, id)).map((id) => config.evm[id]);
}

export function publicConfig(): PublicConfig {
  // Next.js only inlines static `process.env.NEXT_PUBLIC_*` reads into the
  // browser bundle. Dynamic lookups stay empty on the client, which made
  // `chainReady(..., "solana")` false after hydration.
  return readConfig({
    NODE_ENV: process.env.NODE_ENV,
    NEXT_PUBLIC_TAMTRY_DEMO: process.env.NEXT_PUBLIC_TAMTRY_DEMO,
    NEXT_PUBLIC_TAMTRY_AUTH_URL: process.env.NEXT_PUBLIC_TAMTRY_AUTH_URL,
    NEXT_PUBLIC_TAMTRY_AUTH_DOMAIN: process.env.NEXT_PUBLIC_TAMTRY_AUTH_DOMAIN,
    NEXT_PUBLIC_TAMTRY_AUTH_URI: process.env.NEXT_PUBLIC_TAMTRY_AUTH_URI,
    NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY: process.env.NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY,
    NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL: process.env.NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL,
    NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID: process.env.NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID,
    NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID: process.env.NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID,
    NEXT_PUBLIC_SOLANA_CLUSTER: process.env.NEXT_PUBLIC_SOLANA_CLUSTER,
    NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE: process.env.NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE,
    NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES: process.env.NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES,
    NEXT_PUBLIC_TAMTRY_INDEXER_URL: process.env.NEXT_PUBLIC_TAMTRY_INDEXER_URL,
    NEXT_PUBLIC_TAMTRY_IMAGE_HOSTS: process.env.NEXT_PUBLIC_TAMTRY_IMAGE_HOSTS,
    NEXT_PUBLIC_TAMTRY_ROBINHOOD_RPC_URL: process.env.NEXT_PUBLIC_TAMTRY_ROBINHOOD_RPC_URL,
    NEXT_PUBLIC_TAMTRY_FACTORY_ADDRESS: process.env.NEXT_PUBLIC_TAMTRY_FACTORY_ADDRESS,
    NEXT_PUBLIC_TAMTRY_FEE_MULTISIG: process.env.NEXT_PUBLIC_TAMTRY_FEE_MULTISIG,
    NEXT_PUBLIC_TAMTRY_EVM_OPERATOR: process.env.NEXT_PUBLIC_TAMTRY_EVM_OPERATOR,
    NEXT_PUBLIC_TAMTRY_ROBINHOOD_QUOTES: process.env.NEXT_PUBLIC_TAMTRY_ROBINHOOD_QUOTES,
    NEXT_PUBLIC_TAMTRY_BSC_RPC_URL: process.env.NEXT_PUBLIC_TAMTRY_BSC_RPC_URL,
    NEXT_PUBLIC_TAMTRY_BSC_FACTORY_ADDRESS: process.env.NEXT_PUBLIC_TAMTRY_BSC_FACTORY_ADDRESS,
    NEXT_PUBLIC_TAMTRY_BSC_FEE_MULTISIG: process.env.NEXT_PUBLIC_TAMTRY_BSC_FEE_MULTISIG,
    NEXT_PUBLIC_TAMTRY_BSC_OPERATOR: process.env.NEXT_PUBLIC_TAMTRY_BSC_OPERATOR,
    NEXT_PUBLIC_TAMTRY_BSC_QUOTES: process.env.NEXT_PUBLIC_TAMTRY_BSC_QUOTES,
    NEXT_PUBLIC_TAMTRY_BSC_TESTNET_RPC_URL: process.env.NEXT_PUBLIC_TAMTRY_BSC_TESTNET_RPC_URL,
    NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FACTORY_ADDRESS: process.env.NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FACTORY_ADDRESS,
    NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FEE_MULTISIG: process.env.NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FEE_MULTISIG,
    NEXT_PUBLIC_TAMTRY_BSC_TESTNET_OPERATOR: process.env.NEXT_PUBLIC_TAMTRY_BSC_TESTNET_OPERATOR,
    NEXT_PUBLIC_TAMTRY_BSC_TESTNET_QUOTES: process.env.NEXT_PUBLIC_TAMTRY_BSC_TESTNET_QUOTES,
    NEXT_PUBLIC_TAMTRY_BASE_RPC_URL: process.env.NEXT_PUBLIC_TAMTRY_BASE_RPC_URL,
    NEXT_PUBLIC_TAMTRY_BASE_FACTORY_ADDRESS: process.env.NEXT_PUBLIC_TAMTRY_BASE_FACTORY_ADDRESS,
    NEXT_PUBLIC_TAMTRY_BASE_FEE_MULTISIG: process.env.NEXT_PUBLIC_TAMTRY_BASE_FEE_MULTISIG,
    NEXT_PUBLIC_TAMTRY_BASE_OPERATOR: process.env.NEXT_PUBLIC_TAMTRY_BASE_OPERATOR,
    NEXT_PUBLIC_TAMTRY_BASE_QUOTES: process.env.NEXT_PUBLIC_TAMTRY_BASE_QUOTES,
    NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_RPC_URL: process.env.NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_RPC_URL,
    NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_FACTORY_ADDRESS: process.env.NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_FACTORY_ADDRESS,
    NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_FEE_MULTISIG: process.env.NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_FEE_MULTISIG,
    NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_OPERATOR: process.env.NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_OPERATOR,
    NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_QUOTES: process.env.NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_QUOTES,
  });
}
