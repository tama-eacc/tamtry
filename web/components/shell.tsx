"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useState, type ReactNode } from "react";
import { GrokMark, LatticeMark, TMark } from "@/components/logo";
import { ConnectButton, ConnectModal } from "@/components/connect";
import { useConnectModal } from "@/components/providers";
import { demoCoins, type ListedCoin } from "@/lib/indexer";

const LINKS = [
  { href: "/launch", label: "Launch" },
  { href: "/explore", label: "Explore" },
  { href: "/holders", label: "Holders" },
  { href: "/docs", label: "Docs" },
];

export function Shell({ children, coins = [] }: { children: ReactNode; coins?: ListedCoin[] }) {
  const path = usePathname();
  const [open, setOpen] = useState(false);
  const { config } = useConnectModal();
  const listed = coins.length ? coins : demoCoins(config.demo);
  const tape = listed.length
    ? listed.map((coin) => `$${coin.ticker}${coin.demo ? " DEMO" : ""}`)
    : ["No launches yet", "One coin", "One chain", "3% fee"];
  return (
    <>
      <a className="skip" href="#main">Skip to content</a>
      <div className="sticky-top">
        <header className="nav">
          <Link href="/" className="brand" aria-label="Tamtry home">
            <TMark height={22} />
            <span className="brand-name">Tamtry</span>
          </Link>
          <nav className="nav-links" aria-label="Primary">
            {LINKS.map((link) => (
              <Link key={link.href} href={link.href} aria-current={current(path, link.href) ? "page" : undefined}>{link.label}</Link>
            ))}
          </nav>
          <div className="nav-actions">
            <button type="button" className="ghost menu-btn" aria-expanded={open} onClick={() => setOpen((value) => !value)}>Menu</button>
            <ConnectButton />
          </div>
        </header>
      </div>
      {open ? (
        <div className="mobile-panel">
          {LINKS.map((link) => (
            <Link key={link.href} href={link.href} aria-current={current(path, link.href) ? "page" : undefined} onClick={() => setOpen(false)}>{link.label}</Link>
          ))}
        </div>
      ) : null}
      <main id="main">{children}</main>
      {path === "/" ? null : <div className="status-strip">
        {tape.map((item) => (
          <span key={item} className={item.includes("DEMO") ? "demo-flag" : undefined}>{item}</span>
        ))}
      </div>}
      {path === "/" ? null : <footer className="powered">
        <LatticeMark className="foot-mark" size={18} />
        <span>Powered by</span>
        {/* Grok: official logomark, attribution only. SLOT: AgenC mark, text stand-in until its brand file is approved. */}
        <span className="wordmarks"><GrokMark /> × <b className="slot">AgenC</b></span>
      </footer>}
      <ConnectModal />
    </>
  );
}

function current(path: string, href: string): boolean {
  if (href === "/") return path === "/";
  return path === href || path.startsWith(`${href}/`);
}
