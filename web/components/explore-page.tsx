"use client";

import { useEffect, useState } from "react";
import { useConnectModal } from "@/components/providers";
import { parseAddress } from "@/lib/address";
import { readyEvmChains } from "@/lib/config";
import { coinHref, demoCoins, parseIndexerPayload, type ListedCoin } from "@/lib/indexer";
import { displayText } from "@/lib/media";

export function ExplorePage({ coins }: { coins: ListedCoin[] }) {
  const { config } = useConnectModal();
  const [indexed, setIndexed] = useState<ListedCoin[]>([]);
  useEffect(() => {
    const url = config.indexerUrl;
    if (!url) return;
    void fetch(url, { credentials: "omit", redirect: "error" })
      .then(async (response) => {
        const text = await response.text();
        if (!response.ok || text.length > 100_000) return;
        setIndexed(parseIndexerPayload(JSON.parse(text) as unknown));
      })
      .catch(() => setIndexed([]));
  }, [config.indexerUrl]);
  const listed = indexed.length ? indexed : coins.length ? coins : demoCoins(config.demo);
  const [query, setQuery] = useState("");
  const trimmed = query.trim();
  const solanaDirect = parseAddress("solana", trimmed);
  const evmDirect = parseAddress("bsc", trimmed);
  const ready = readyEvmChains(config);
  const directHref = solanaDirect
    ? `/coin/${solanaDirect.canonical}/`
    : evmDirect && ready.length === 1
      ? `/coin/${ready[0]?.id}/${evmDirect.canonical}/`
      : null;
  return (
    <div className="page">
      <div className="page-word" aria-hidden="true">EXPLORE</div>
      <div className="prose">
        <p className="kicker">Coins</p>
        <h1 className="display-line" style={{ fontSize: "clamp(3rem, 8vw, 6rem)" }}>The board.</h1>
        <label className="field">
          <span>Open an address</span>
          <input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Mint or 0x address" />
        </label>
        {directHref ? <a className="magenta" href={directHref} style={{ display: "inline-grid", placeItems: "center", marginBottom: "1rem" }}>Open</a> : null}
        {listed.length ? (
          <div className="grid-coins">
            {listed.map((coin) => (
              <a key={`${coin.chain}-${coin.address}`} href={coinHref(coin)} className="coin-tile">
                <span className="kicker">{coin.demo ? "DEMO" : coin.chain}</span>
                <em>${displayText(coin.ticker, 10)}</em>
                <span>{displayText(coin.name, 32)}</span>
              </a>
            ))}
          </div>
        ) : (
          <p className="empty">No coins indexed. Paste an address above, or wait until the indexer URL is set. Demo rows stay off unless DEMO=1.</p>
        )}
      </div>
    </div>
  );
}
