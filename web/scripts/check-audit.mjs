/**
 * Fail npm audit unless every advisory is in the known moderate set.
 * High and critical always fail. A new moderate id fails too.
 * The allowlist is the @solana/web3.js 1.x / Solflare stack. See SECURITY.md.
 */
import { readFileSync } from "node:fs";

const ALLOWED = new Set([
  "https://github.com/advisories/GHSA-528h-pc64-c93x",
  "https://github.com/advisories/GHSA-hqr4-qq8f-hg3x",
  "https://github.com/advisories/GHSA-mjw6-4jj6-33hc",
  "https://github.com/advisories/GHSA-w5hq-g745-h8pq",
]);

const report = JSON.parse(readFileSync(process.argv[2] ?? "/dev/stdin", "utf8"));
const problems = [];
const seen = new Set();

for (const [name, entry] of Object.entries(report.vulnerabilities ?? {})) {
  const severity = entry.severity ?? "unknown";
  if (severity === "high" || severity === "critical") {
    problems.push(`${name} is ${severity}`);
  }
  for (const via of entry.via ?? []) {
    if (!via || typeof via === "string") continue;
    if (via.severity === "high" || via.severity === "critical") {
      problems.push(`${via.url ?? via.name} is ${via.severity}`);
    }
    if (via.url) {
      seen.add(via.url);
      if (!ALLOWED.has(via.url)) problems.push(`unexpected advisory ${via.url} via ${name}`);
    }
  }
}

for (const url of ALLOWED) {
  if (!seen.has(url)) problems.push(`allowlist entry not in this audit (review it): ${url}`);
}

if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}

console.log(`npm audit: ${seen.size} known moderate advisories, no high or critical`);
