"use client";

import { useWallet } from "@solana/wallet-adapter-react";
import { useConnection } from "wagmi";
import { useConnectModal } from "@/components/providers";
import { coinHref, demoCoins } from "@/lib/indexer";

export function HoldersPage() {
  const { config, openConnect } = useConnectModal();
  const solana = useWallet();
  const eth = useConnection();
  const connected = Boolean(solana.publicKey || eth.address);
  const demo = demoCoins(config.demo);
  return (
    <div className="page">
      <div className="prose">
        <div className="page-head">
          <p className="kicker">Positions</p>
          <h1>Holders</h1>
        </div>
        <p>Claims are per coin. This page does not invent balances. Open a coin to read the holder record, then claim from there.</p>
        {!connected ? (
          <p className="page-actions"><button type="button" className="primary" onClick={openConnect}>Connect Wallet</button></p>
        ) : (
          <p className="fine">
            Connected {solana.publicKey ? solana.publicKey.toBase58() : eth.address}. An indexer is required to list every coin in a wallet. None is configured, so there is no position table.
          </p>
        )}
        {config.demo ? (
          <div className="grid-coins" style={{ marginTop: "1rem" }}>
            {demo.map((coin) => (
              <a key={`${coin.chain}-${coin.address}`} href={coinHref(coin)} className="coin-tile">
                <span className="kicker">DEMO</span>
                <em>${coin.ticker}</em>
                <span>Not a position</span>
              </a>
            ))}
          </div>
        ) : (
          <p className="empty">No positions to show.</p>
        )}
      </div>
    </div>
  );
}
