"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { ArtFrame } from "@/components/art";
import { GrokMark } from "@/components/logo";
import { useConnectModal } from "@/components/providers";
import { coinHref, demoCoins, parseIndexerPayload, type ListedCoin } from "@/lib/indexer";

export function HomePage({ coins }: { coins: ListedCoin[] }) {
  const { config } = useConnectModal();
  const [indexed, setIndexed] = useState<ListedCoin[]>([]);
  useEffect(() => {
    const url = config.indexerUrl;
    if (!url) return;
    const run = async () => {
      const response = await fetch(url, { credentials: "omit", redirect: "error" });
      const text = await response.text();
      if (!response.ok || text.length > 100_000) return;
      setIndexed(parseIndexerPayload(JSON.parse(text) as unknown));
    };
    void run().catch(() => setIndexed([]));
  }, [config.indexerUrl]);
  const listed = indexed.length ? indexed : coins.length ? coins : demoCoins(config.demo);
  return (
    <div className="stage">
      <section className="hero" aria-labelledby="hero-title">
        <div className="hero-grid">
          <div className="hero-copy">
            <p className="kicker">One coin. One chain.</p>
            <h1 id="hero-title" className="display-line">Launch fair. Hold longer.</h1>
            <p className="lede">Create a coin, trade the bonding curve, and keep liquidity in the pool. The 3% fee is locked at launch.</p>
            <div className="hero-actions">
              <Link className="primary" href="/launch">Launch a coin</Link>
              <Link className="ghost" href="/explore">Explore coins</Link>
            </div>
          </div>
          <div className="hero-art">
            <ArtFrame id="home" />
          </div>
          <aside className="create-card">
            <p className="kicker">Get started</p>
            <h2>Create a coin</h2>
            <p>Name it, pick a pair, and review the transaction before your wallet opens.</p>
            <Link className="primary" href="/launch">Launch</Link>
          </aside>
        </div>
      </section>
      <section className="section" id="how" aria-labelledby="how-title">
        <p className="kicker">How it works</p>
        <h2 id="how-title">Four steps. Then the pool stays closed.</h2>
        <ol className="moves">
          {[
            ["01", "One chain", "Solana or one EVM chain. Never both in one signature."],
            ["02", "Name it", "Ticker and name are normalized before anything is signed."],
            ["03", "Read it", "You sign a sentence you can read. Then you sign the transaction."],
            ["04", "It stays", "Supply is minted once. Liquidity does not come back out."],
          ].map(([n, t, d]) => (
            <li className="move" key={n}>
              <span className="kicker">{n}</span>
              <strong>{t}</strong>
              <p>{d}</p>
            </li>
          ))}
        </ol>
      </section>
      <section className="section" aria-labelledby="fee-title">
        <p className="kicker">The 3% fee</p>
        <h2 id="fee-title">Split 20 / 20 / 30 / 30</h2>
        <div className="fee-strip">
          {[
            ["20", "Launchpad", "Pair asset in the program vault. A different multisig withdraws it."],
            ["20", "Creator", "The wallet recorded at launch. It cannot be replaced."],
            ["30", "Holders", "Claim it yourself. Weight moves from 1× to 2× over 30 days."],
            ["30", "Buyback", "Anyone can crank. The chest buys this coin and burns it. No 3% on the crank."],
          ].map(([n, t, d]) => (
            <article className={n === "30" ? "fee-bit hot" : "fee-bit"} key={t}>
              <b>{n}<span>%</span></b>
              <strong>{t}</strong>
              <p>{d}</p>
            </article>
          ))}
        </div>
        <p className="fine" style={{ marginTop: "1rem" }}>Rounding dust goes to buyback. Launchpad, creator, and holders stay at or under 40% of any fee.</p>
      </section>
      <section className="section" aria-labelledby="trend-title">
        <p className="kicker">Trending</p>
        {listed.length ? (
          <>
            <h2 id="trend-title">Coins on the board</h2>
            <div className="grid-coins">
              {listed.map((coin) => (
                <a key={`${coin.chain}-${coin.address}`} href={coinHref(coin)} className="coin-tile">
                  <span className="kicker">{coin.demo ? "DEMO" : coin.chain}</span>
                  <em>${coin.ticker}</em>
                  <span>{coin.name}</span>
                </a>
              ))}
            </div>
          </>
        ) : (
          <article className="empty">
            <p className="kicker">No launches yet</p>
            <h2 id="trend-title">The board is empty.</h2>
            <p>No indexed launches. Coins show up here when an indexer URL is configured. Nothing on this page is a market statistic.</p>
          </article>
        )}
      </section>
      <p className="powered">Powered by <GrokMark /> × <b className="slot">AgenC</b></p>
    </div>
  );
}
