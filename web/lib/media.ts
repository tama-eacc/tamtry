const PNG = [0x89, 0x50, 0x4e, 0x47];
const JPEG = [0xff, 0xd8, 0xff];
const GIF = [0x47, 0x49, 0x46, 0x38];
const WEBP_RIFF = [0x52, 0x49, 0x46, 0x46];
const WEBP = [0x57, 0x45, 0x42, 0x50];

export const MAX_IMAGE_BYTES = 2 * 1024 * 1024;

export function sniffImage(bytes: Uint8Array): "png" | "jpeg" | "gif" | "webp" | null {
  if (starts(bytes, PNG)) return "png";
  if (starts(bytes, JPEG)) return "jpeg";
  if (starts(bytes, GIF)) return "gif";
  if (starts(bytes, WEBP_RIFF) && bytes.length >= 12 && starts(bytes.slice(8), WEBP)) return "webp";
  return null;
}

function starts(bytes: Uint8Array, magic: number[]): boolean {
  if (bytes.length < magic.length) return false;
  return magic.every((byte, i) => bytes[i] === byte);
}

export function rejectSvg(bytes: Uint8Array, mime: string): boolean {
  if (mime.toLowerCase().includes("svg")) return true;
  const head = new TextDecoder().decode(bytes.slice(0, 256)).trimStart().toLowerCase();
  return head.startsWith("<svg") || head.startsWith("<?xml") || head.includes("<!doctype svg");
}

export function imageOk(bytes: Uint8Array, mime: string): boolean {
  if (bytes.length === 0 || bytes.length > MAX_IMAGE_BYTES) return false;
  if (rejectSvg(bytes, mime)) return false;
  const kind = sniffImage(bytes);
  if (!kind) return false;
  if (mime && !mime.toLowerCase().startsWith("image/")) return false;
  return true;
}

export function vettedImageUrl(raw: string, hosts: readonly string[]): string | null {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || url.username || url.password) return null;
  const host = url.hostname.toLowerCase();
  if (!hosts.includes(host)) return null;
  return url.toString();
}

export function displayText(raw: string, max = 32): string {
  let out = "";
  for (const ch of raw) {
    const code = ch.codePointAt(0) ?? 0;
    if (code >= 0x20 && code <= 0x7e && !"<>&\"'`".includes(ch)) out += ch;
    if (out.length >= max) break;
  }
  return out;
}
