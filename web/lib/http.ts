const KNOWN = new Set(["bad_request", "unauthorized", "forbidden", "rate_limited", "payload_too_large", "unavailable"]);

export async function postJson(url: string, body: unknown): Promise<unknown> {
  const parsed = new URL(url);
  if (parsed.username || parsed.password) throw new Error("The launch server URL is not usable.");
  const response = await fetch(parsed.toString(), {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json" },
    body: JSON.stringify(body),
    credentials: "omit",
    redirect: "error",
    cache: "no-store",
  });
  const text = await response.text();
  if (text.length > 8192) throw new Error("The launch server sent a response that is too large.");
  let json: unknown = null;
  if (text) {
    try {
      json = JSON.parse(text) as unknown;
    } catch {
      throw new Error("The launch server did not return JSON.");
    }
  }
  if (!response.ok) {
    const code = json && typeof json === "object" && "error" in json ? String((json as { error: unknown }).error) : "";
    throw new Error(KNOWN.has(code) ? code.replaceAll("_", " ") : "The launch server refused the request.");
  }
  return json;
}
