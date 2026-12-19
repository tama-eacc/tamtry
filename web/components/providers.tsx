"use client";

import { ConnectionProvider, WalletProvider } from "@solana/wallet-adapter-react";
import { BackpackWalletAdapter } from "@solana/wallet-adapter-backpack";
import { PhantomWalletAdapter } from "@solana/wallet-adapter-phantom";
import { SolflareWalletAdapter } from "@solana/wallet-adapter-solflare";
import { WalletAdapterNetwork, type Adapter } from "@solana/wallet-adapter-base";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Buffer } from "buffer";
import { createContext, useContext, useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import { createConfig, http, injected, WagmiProvider } from "wagmi";
import { defineChain, type Chain } from "viem";
import { base, baseSepolia, bsc, bscTestnet } from "viem/chains";
import { publicConfig, type PublicConfig } from "@/lib/config";

if (typeof globalThis !== "undefined") {
  const scope = globalThis as typeof globalThis & { Buffer?: typeof Buffer };
  if (!scope.Buffer) scope.Buffer = Buffer;
}

type ConnectApi = {
  config: PublicConfig;
  openConnect: () => void;
  closeConnect: () => void;
  connectOpen: boolean;
};

const ConnectContext = createContext<ConnectApi | null>(null);
const DUMMY_RPC = "http://127.0.0.1:9";

export function useConnectModal(): ConnectApi {
  const value = useContext(ConnectContext);
  if (!value) throw new Error("connect");
  return value;
}

const queryClient = new QueryClient();

function chainWithRpc<T extends Chain>(chain: T, rpc: string | null): T {
  const url = rpc ?? DUMMY_RPC;
  return { ...chain, rpcUrls: { default: { http: [url] } } };
}

const EMPTY_ADAPTERS: Adapter[] = [];
let cachedAdapters: Adapter[] | null = null;

function solflareNetwork(cluster: PublicConfig["solanaCluster"]): WalletAdapterNetwork | undefined {
  if (cluster === "devnet") return WalletAdapterNetwork.Devnet;
  if (cluster === "mainnet") return WalletAdapterNetwork.Mainnet;
  return undefined;
}

function browserAdapters(): Adapter[] {
  if (!cachedAdapters) {
    const cluster = publicConfig().solanaCluster;
    cachedAdapters = [
      new PhantomWalletAdapter(),
      new SolflareWalletAdapter({ network: solflareNetwork(cluster) }),
      new BackpackWalletAdapter(),
    ];
  }
  return cachedAdapters;
}

function subscribeMounted(): () => void {
  return () => undefined;
}

function clientMounted(): boolean {
  return true;
}

function serverMounted(): boolean {
  return false;
}

export function Providers({ children }: { children: ReactNode }) {
  const config = useMemo(() => publicConfig(), []);
  const [connectOpen, setConnectOpen] = useState(false);
  // Stay empty through SSR and hydration, then install browser wallet adapters.
  const mounted = useSyncExternalStore(subscribeMounted, clientMounted, serverMounted);
  const adapters = mounted ? browserAdapters() : EMPTY_ADAPTERS;
  const endpoint = config.solanaRpc ?? DUMMY_RPC;
  const wagmi = useMemo(() => {
    const robinhood = defineChain({
      id: 4663,
      name: "Robinhood Chain",
      nativeCurrency: { name: "Ether", symbol: "ETH", decimals: 18 },
      rpcUrls: { default: { http: [config.evm.robinhood.rpc ?? DUMMY_RPC] } },
    });
    const chains = [
      robinhood,
      chainWithRpc(bsc, config.evm.bsc.rpc),
      chainWithRpc(bscTestnet, config.evm["bsc-testnet"].rpc),
      chainWithRpc(base, config.evm.base.rpc),
      chainWithRpc(baseSepolia, config.evm["base-sepolia"].rpc),
    ] as const;
    return createConfig({
      chains,
      connectors: [injected()],
      transports: {
        [chains[0].id]: http(chains[0].rpcUrls.default.http[0]),
        [chains[1].id]: http(chains[1].rpcUrls.default.http[0]),
        [chains[2].id]: http(chains[2].rpcUrls.default.http[0]),
        [chains[3].id]: http(chains[3].rpcUrls.default.http[0]),
        [chains[4].id]: http(chains[4].rpcUrls.default.http[0]),
      },
      ssr: true,
    });
  }, [config]);
  const api = useMemo<ConnectApi>(
    () => ({
      config,
      connectOpen,
      openConnect: () => setConnectOpen(true),
      closeConnect: () => setConnectOpen(false),
    }),
    [config, connectOpen],
  );
  return (
    <ConnectContext.Provider value={api}>
      <QueryClientProvider client={queryClient}>
        <WagmiProvider config={wagmi}>
          <ConnectionProvider endpoint={endpoint}>
            <WalletProvider wallets={adapters} autoConnect={false}>
              {children}
            </WalletProvider>
          </ConnectionProvider>
        </WagmiProvider>
      </QueryClientProvider>
    </ConnectContext.Provider>
  );
}
