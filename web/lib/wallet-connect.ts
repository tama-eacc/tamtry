export function walletIsConnectable(readyState: string): boolean {
  return readyState === "Installed";
}

export function missingWalletMessage(name: string): string {
  return `${name} is not installed in this browser. Install it, then try again.`;
}

export function blockedWalletMessage(name: string, readyState: string): string {
  if (readyState === "Loadable") {
    return `${name} is not installed in this browser. The web wallet needs an embedded frame, which this site blocks. Install the ${name} extension, then try again.`;
  }
  return missingWalletMessage(name);
}

export function noWalletMessage(): string {
  return "No Solana wallet was detected. Install Phantom, Solflare, or Backpack, then reload.";
}

export function walletConnectMessage(error: unknown): string {
  const text = error instanceof Error ? error.message.trim() : "";
  if (!text) return "Wallet rejected the connection.";
  if (/reject|denied|cancel|declin/i.test(text)) return "Wallet rejected the connection.";
  return text;
}

export function sortWallets<T extends { readyState: string; adapter: { name: string } }>(wallets: readonly T[]): T[] {
  const rank = (state: string) => (state === "Installed" ? 0 : state === "Loadable" ? 1 : 2);
  return [...wallets].sort((left, right) => {
    const byReady = rank(left.readyState) - rank(right.readyState);
    if (byReady !== 0) return byReady;
    return left.adapter.name.localeCompare(right.adapter.name);
  });
}
