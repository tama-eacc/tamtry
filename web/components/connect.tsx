"use client";

import { useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import { useConnect, useConnection, useDisconnect } from "wagmi";
import { advertisedEvmChains, chainReady } from "@/lib/config";
import { useConnectModal } from "@/components/providers";

export function ConnectButton() {
  const { openConnect } = useConnectModal();
  const { publicKey, connected } = useWallet();
  const account = useConnection();
  const label = connected && publicKey
    ? shorten(publicKey.toBase58())
    : account.isConnected && account.address
      ? shorten(account.address)
      : "Connect wallet";
  return (
    <button type="button" className="pill" onClick={openConnect}>
      {label}
    </button>
  );
}

export function ConnectModal() {
  const { config, connectOpen, closeConnect } = useConnectModal();
  const { wallets, select, connected, disconnect, publicKey } = useWallet();
  const { connectAsync, connectors } = useConnect();
  const account = useConnection();
  const { disconnect: disconnectEth } = useDisconnect();
  const [walletError, setWalletError] = useState<string | null>(null);
  if (!connectOpen) return null;
  const solanaLive = chainReady(config, "solana");
  const evmChains = advertisedEvmChains(config);
  return (
    <div className="page veil" role="dialog" aria-modal="true" aria-labelledby="connect-title" style={{ position: "fixed", inset: 0, zIndex: 50, overflow: "auto" }}>
      <div className="glass" style={{ maxWidth: "36rem", margin: "8vh auto", transform: "none" }}>
        <h2 id="connect-title" className="serif-line" style={{ fontSize: "3rem" }}>Connect</h2>
        <p className="fine">A wallet connection is not a transaction. You will see the exact message before any signature.</p>
        <h3>Solana</h3>
        {solanaLive ? (
          <div className="row-actions" style={{ flexWrap: "wrap" }}>
            {wallets.map((wallet) => (
              <button key={wallet.adapter.name} type="button" className="ghost" onClick={() => { select(wallet.adapter.name); closeConnect(); }}>
                {wallet.adapter.name}
              </button>
            ))}
            {connected ? <button type="button" className="ghost" onClick={() => void disconnect()}>Disconnect {publicKey ? shorten(publicKey.toBase58()) : ""}</button> : null}
          </div>
        ) : <p className="empty">Coming soon. The Solana program and RPC are not set.</p>}
        {evmChains.map((row) => {
          const live = chainReady(config, row.id);
          return (
            <section key={row.id}>
              <h3>{row.label}</h3>
              {live ? (
                <div className="row-actions" style={{ flexWrap: "wrap" }}>
                  {connectors.map((connector) => (
                    <button
                      key={connector.uid}
                      type="button"
                      className="ghost"
                      onClick={() => {
                        setWalletError(null);
                        void connectAsync({ connector, chainId: row.chainId }).then(
                          () => closeConnect(),
                          (err: unknown) => setWalletError(err instanceof Error ? err.message : "Wallet rejected the connection."),
                        );
                      }}
                    >
                      {connector.name}
                    </button>
                  ))}
                  {account.isConnected ? <button type="button" className="ghost" onClick={() => disconnectEth()}>Disconnect</button> : null}
                </div>
              ) : <p className="empty">Coming soon. The {row.label} factory and RPC are not set.</p>}
            </section>
          );
        })}
        {walletError ? <p className="error" role="alert">{walletError}</p> : null}
        <div className="row-actions">
          <button type="button" className="magenta" onClick={closeConnect}>Close</button>
        </div>
      </div>
    </div>
  );
}

function shorten(value: string): string {
  if (value.length < 12) return value;
  return `${value.slice(0, 4)}…${value.slice(-4)}`;
}
