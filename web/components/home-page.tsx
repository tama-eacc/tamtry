"use client";

import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import { useReducedMotion } from "framer-motion";
import { ArtFrame, Portrait, Shards } from "@/components/art";
import { GrokMark, LatticeMark } from "@/components/logo";
import { useConnectModal } from "@/components/providers";
import { coinHref, demoCoins, parseIndexerPayload, type ListedCoin } from "@/lib/indexer";

export function HomePage({ coins }: { coins: ListedCoin[] }) {
  const reduce = useReducedMotion();
  const ref = useRef<HTMLDivElement>(null);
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
  useEffect(() => {
    const node = ref.current;
    if (!node || reduce) return;
    let frame = 0;
    const onMove = (event: PointerEvent) => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        node.style.setProperty("--px", ((event.clientX / window.innerWidth) - 0.5).toFixed(4));
        node.style.setProperty("--py", ((event.clientY / window.innerHeight) - 0.5).toFixed(4));
      });
    };
    const onScroll = () => {
      node.style.setProperty("--sy", `${Math.min(window.scrollY, 240)}`);
    };
    window.addEventListener("pointermove", onMove, { passive: true });
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("scroll", onScroll);
    };
  }, [reduce]);
  return (
    <div className="stage" ref={ref}>
      <section className="hero" aria-labelledby="hero-title">
        <div className="wordmark" aria-hidden="true">TAMTRY</div>
        <LatticeMark className="hero-lattice" size={560} />
        <aside className="folio">
          <div>No.<br />001</div>
          <div className="rule" />
          <div>SOL<br />RBH</div>
          <div className="rule" />
          <div>3% fee<br />→ 30% holders</div>
          <div className="crosshair" aria-hidden="true" />
          <LatticeMark className="rail-mark" size={36} />
          <p className="rail-tag">Tamtry · SOL / RBH · Building</p>
        </aside>
        <div className="hero-grid">
          <div className="hero-copy">
            <p className="kicker">Mainnet is not live</p>
            <h1 id="hero-title" className="display-line"><span className="ink">Launch fair.</span><span className="serif-line">hold longer</span></h1>
            <p className="tape-note">By design (spec), not yet deployed</p>
          </div>
          <div className="hero-art">
            <Shards />
            <ArtFrame id="home" />
          </div>
          <aside className="glass create-card">
            <h2>Create coin</h2>
            <p>Community first.<br />Built on one chain.</p>
            <Link className="magenta" href="/launch" style={{ display: "grid", placeItems: "center" }}>Launch →</Link>
          </aside>
        </div>
        <div className="ticker hero-ticker" aria-hidden="true">
          <div className="ticker-track">
            {["No launches yet", "One coin", "One chain", "3% fee", "By design (spec), not yet deployed", "No launches yet", "One coin", "One chain", "3% fee", "By design (spec), not yet deployed"].map((item, index) => (
              <span key={`${item}-${index}`}>{item} ·</span>
            ))}
          </div>
        </div>
        <p className="powered hero-powered">Powered by <GrokMark /> × <b className="slot">AgenC</b></p>
      </section>
      <section className="section collage" id="how" aria-labelledby="how-title">
        <p className="reg">01 — How it works</p>
        <div className="collage-head">
          <h2 id="how-title">Four moves.<br />Then the pool is closed.</h2>
          <figure className="frag frag-emblem">
            <Portrait crop="emblem" alt="" sizes="180px" />
            <figcaption>Ear cup</figcaption>
          </figure>
        </div>
        <div className="move-board">
          <ol className="moves">
            {[
              ["01", "One chain", "Solana or one EVM chain. Never both in one signature."],
              ["02", "Name it", "Ticker and name are normalized before anything is signed."],
              ["03", "Read it", "You sign a sentence you can read. Then you sign the transaction."],
              ["04", "It stays", "Supply is minted once. Liquidity does not come back out."],
            ].map(([n, t, d], index) => (
              <li className={index === 2 ? "glass tilt-l move" : "scrap move"} key={n}>
                <b className="outline-num" aria-hidden="true">{n}</b>
                <span className="kicker">{n}</span>
                <strong>{t}</strong>
                <p>{d}</p>
              </li>
            ))}
          </ol>
        </div>
      </section>
      <section className="section collage" aria-labelledby="fee-title">
        <p className="reg">02 — The 3%</p>
        <h2 id="fee-title" className="fee-word">20 / 20 / 30 / 30.</h2>
        <div className="fee-strip">
          {[
            ["20", "Launchpad", "Pair asset in the program vault. A different multisig withdraws it."],
            ["20", "Creator", "The wallet recorded at launch. It cannot be replaced."],
            ["30", "Holders", "Claim it yourself. Weight moves from 1× to 2× over 30 days."],
            ["30", "Buyback", "Anyone can crank. The chest buys this coin and burns it. No 3% on the crank."],
          ].map(([n, t, d]) => (
            <article className={n === "30" ? "scrap fee-bit hot" : "scrap fee-bit"} key={t}>
              <b>{n}<span>%</span></b>
              <strong>{t}</strong>
              <p>{d}</p>
            </article>
          ))}
        </div>
        <p className="fine scrap-note">Rounding dust goes to buyback. Launchpad, creator, and holders stay at or under 40% of any fee.</p>
      </section>
      <section className="section collage" aria-labelledby="trend-title">
        <p className="reg">03 — Trending</p>
        <div className="tape-scene">
          <figure className="frag frag-neck">
            <Portrait crop="neck" alt="" sizes="240px" />
            <figcaption>Cable neck</figcaption>
          </figure>
          <LatticeMark className="side-mark" size={48} />
          {listed.length ? (
            <>
              <h2 id="trend-title">On the tape.</h2>
              <div className="grid-coins">
                {listed.map((coin) => (
                  <a key={`${coin.chain}-${coin.address}`} href={coinHref(coin)} className="scrap coin-tile">
                    <span className="kicker">{coin.demo ? "DEMO" : coin.chain}</span>
                    <em>${coin.ticker}</em>
                    <span>{coin.name}</span>
                  </a>
                ))}
              </div>
            </>
          ) : (
            <article className="scrap tape-blank">
              <p className="reg">No launches yet</p>
              <h2 id="trend-title">The tape is blank.</h2>
              <p>No indexed launches. Coins show up here when an indexer URL is configured. Nothing on this page is a market statistic.</p>
            </article>
          )}
        </div>
      </section>
    </div>
  );
}
