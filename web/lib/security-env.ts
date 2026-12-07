/** Browser-safe copy of the endpoint check in `security/policy.mjs`. */
export function endpointOrigin(raw: string | undefined, production = false): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 256) return null;
  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    return null;
  }
  if (url.username || url.password || url.hash) return null;
  if (url.protocol !== "https:" && url.protocol !== "http:") return null;
  const local = url.hostname === "127.0.0.1" || url.hostname === "localhost" || url.hostname === "[::1]" || url.hostname === "::1";
  if (production && (local || url.protocol !== "https:")) return null;
  if (url.protocol === "http:" && !local) return null;
  return url.origin;
}
