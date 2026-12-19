"use client";

import { useEffect, useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import type { WalletName } from "@solana/wallet-adapter-base";
import { useConnect, useConnection, useDisconnect } from "wagmi";
import { advertisedEvmChains, chainReady } from "@/lib/config";
import {
  blockedWalletMessage,
  noWalletMessage,
  sortWallets,
  walletConnectMessage,
  walletIsConnectable,
} from "@/lib/wallet-connect";
import { useConnectModal } from "@/components/providers";

export function ConnectButton() {
  const { openConnect } = useConnectModal();
  const { publicKey, connected } = useWallet();
  const account = useConnection();
  const label = connected && publicKey
    ? shorten(publicKey.toBase58())
    : account.isConnected && account.address
      ? shorten(account.address)
      : "Connect Wallet";
  return (
    <button type="button" className="primary" onClick={openConnect}>
      {label}
    </button>
  );
}

export function ConnectModal() {
  const { config, connectOpen, closeConnect } = useConnectModal();
  const { wallets, select, connect, connecting, connected, disconnect, publicKey, wallet } = useWallet();
  const { connectAsync, connectors } = useConnect();
  const account = useConnection();
  const { disconnect: disconnectEth } = useDisconnect();
  const [walletError, setWalletError] = useState<string | null>(null);
  const [pendingSolana, setPendingSolana] = useState<WalletName | null>(null);
  const solanaWallets = sortWallets(wallets);

  useEffect(() => {
    if (!connectOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeConnect();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [connectOpen, closeConnect]);

  useEffect(() => {
    if (!pendingSolana) return;
    if (wallet?.adapter.name !== pendingSolana) return;
    let cancelled = false;
    void connect().then(
      () => {
        if (cancelled) return;
        setPendingSolana(null);
        closeConnect();
      },
      (err: unknown) => {
        if (cancelled) return;
        setPendingSolana(null);
        setWalletError(walletConnectMessage(err));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [pendingSolana, wallet, connect, closeConnect]);

  if (!connectOpen) return null;
  const solanaLive = chainReady(config, "solana");
  const evmChains = advertisedEvmChains(config);
  const installed = solanaWallets.filter((item) => walletIsConnectable(item.readyState));

  function pickSolana(item: (typeof solanaWallets)[number]) {
    const name = item.adapter.name;
    setWalletError(null);
    if (!walletIsConnectable(item.readyState)) {
      setWalletError(blockedWalletMessage(name, item.readyState));
      return;
    }
    if (wallet?.adapter.name === name) {
      void connect().then(
        () => closeConnect(),
        (err: unknown) => setWalletError(walletConnectMessage(err)),
      );
      return;
    }
    setPendingSolana(name);
    select(name);
  }

  return (
    <div className="sheet-backdrop connect-veil" role="dialog" aria-modal="true" aria-labelledby="connect-title" onClick={closeConnect}>
      <div className="connect-sheet" onClick={(event) => event.stopPropagation()}>
        <div className="sheet-header">
          <h2 id="connect-title">Connect Wallet</h2>
          <p className="fine">A wallet connection is not a transaction. You will see the exact message before any signature.</p>
        </div>
        <div className="sheet-body">
          <h3>Solana</h3>
          {solanaLive ? (
            <div className="wallet-list">
              {solanaWallets.map((item) => (
                <button
                  key={item.adapter.name}
                  type="button"
                  className="ghost"
                  disabled={connecting || pendingSolana !== null}
                  onClick={() => pickSolana(item)}
                >
                  <span>{item.adapter.name}</span>
                  <span className="fine">{item.readyState === "Installed" ? "Installed" : "Not installed"}</span>
                </button>
              ))}
              {connected ? <button type="button" className="ghost" onClick={() => void disconnect()}>Disconnect {publicKey ? shorten(publicKey.toBase58()) : ""}</button> : null}
            </div>
          ) : <p className="empty">Coming soon. The Solana program and RPC are not set.</p>}
          {solanaLive && solanaWallets.length === 0 ? <p className="empty">{noWalletMessage()}</p> : null}
          {solanaLive && solanaWallets.length > 0 && installed.length === 0 ? <p className="fine">{noWalletMessage()}</p> : null}
          {connecting || pendingSolana ? <p className="fine">Waiting for the wallet…</p> : null}
          {evmChains.map((row) => {
            const live = chainReady(config, row.id);
            return (
              <section key={row.id}>
                <h3>{row.label}</h3>
                {live ? (
                  <div className="wallet-list">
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
        </div>
        <div className="sheet-footer">
          <button type="button" className="ghost" onClick={closeConnect}>Close</button>
        </div>
      </div>
    </div>
  );
}

function shorten(value: string): string {
  if (value.length < 12) return value;
  return `${value.slice(0, 4)}…${value.slice(-4)}`;
}
