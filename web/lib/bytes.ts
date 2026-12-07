export function bytesToHex(bytes: Uint8Array): string {
  let out = "";
  for (const byte of bytes) out += byte.toString(16).padStart(2, "0");
  return out;
}

export function hexToBytes(hex: string): Uint8Array | null {
  const body = hex.startsWith("0x") || hex.startsWith("0X") ? hex.slice(2) : hex;
  if (body.length === 0 || body.length % 2 !== 0 || body.length > 4096) return null;
  if (!/^[0-9a-fA-F]+$/.test(body)) return null;
  const out = new Uint8Array(body.length / 2);
  for (let i = 0; i < out.length; i += 1) {
    const hi = body[i * 2];
    const lo = body[i * 2 + 1];
    if (hi === undefined || lo === undefined) return null;
    out[i] = Number.parseInt(hi + lo, 16);
  }
  return out;
}

export function concatBytes(parts: Uint8Array[]): Uint8Array {
  const len = parts.reduce((sum, part) => sum + part.length, 0);
  const out = new Uint8Array(len);
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

export function ascii(value: string): Uint8Array {
  return new TextEncoder().encode(value);
}

export function u16le(value: number): Uint8Array {
  const out = new Uint8Array(2);
  new DataView(out.buffer).setUint16(0, value, true);
  return out;
}

export function u32le(value: number): Uint8Array {
  const out = new Uint8Array(4);
  new DataView(out.buffer).setUint32(0, value, true);
  return out;
}

export function u256be(value: bigint): Uint8Array {
  if (value < 0n || value >= 1n << 256n) throw new Error("u256");
  const out = new Uint8Array(32);
  let rest = value;
  for (let i = 31; i >= 0; i -= 1) {
    out[i] = Number(rest & 0xffn);
    rest >>= 8n;
  }
  return out;
}

export function u64le(value: bigint): Uint8Array {
  if (value < 0n || value > 0xffff_ffff_ffff_ffffn) throw new Error("u64");
  const out = new Uint8Array(8);
  new DataView(out.buffer).setBigUint64(0, value, true);
  return out;
}

export function i64le(value: bigint): Uint8Array {
  const min = -0x8000_0000_0000_0000n;
  const max = 0x7fff_ffff_ffff_ffffn;
  if (value < min || value > max) throw new Error("i64");
  const out = new Uint8Array(8);
  new DataView(out.buffer).setBigInt64(0, value, true);
  return out;
}

export class Reader {
  private offset = 0;

  constructor(private readonly data: Uint8Array) {}

  get remaining(): number {
    return this.data.length - this.offset;
  }

  get done(): boolean {
    return this.offset === this.data.length;
  }

  bytes(length: number): Uint8Array | null {
    if (length < 0 || this.offset + length > this.data.length) return null;
    const slice = this.data.slice(this.offset, this.offset + length);
    this.offset += length;
    return slice;
  }

  u8(): number | null {
    const byte = this.data[this.offset];
    if (byte === undefined) return null;
    this.offset += 1;
    return byte;
  }

  u16(): number | null {
    if (this.offset + 2 > this.data.length) return null;
    const value = new DataView(this.data.buffer, this.data.byteOffset + this.offset, 2).getUint16(0, true);
    this.offset += 2;
    return value;
  }

  u32(): number | null {
    if (this.offset + 4 > this.data.length) return null;
    const value = new DataView(this.data.buffer, this.data.byteOffset + this.offset, 4).getUint32(0, true);
    this.offset += 4;
    return value;
  }

  u64(): bigint | null {
    if (this.offset + 8 > this.data.length) return null;
    const value = new DataView(this.data.buffer, this.data.byteOffset + this.offset, 8).getBigUint64(0, true);
    this.offset += 8;
    return value;
  }

  i64(): bigint | null {
    if (this.offset + 8 > this.data.length) return null;
    const value = new DataView(this.data.buffer, this.data.byteOffset + this.offset, 8).getBigInt64(0, true);
    this.offset += 8;
    return value;
  }

  u128(): bigint | null {
    const lo = this.u64();
    const hi = this.u64();
    if (lo === null || hi === null) return null;
    return (hi << 64n) + lo;
  }

  string(): string | null {
    const len = this.u32();
    if (len === null || len > 4096) return null;
    const raw = this.bytes(len);
    if (!raw) return null;
    return new TextDecoder("utf-8", { fatal: true }).decode(raw);
  }
}

export function equalBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i += 1) diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  return diff === 0;
}

export function zeroBytes(bytes: Uint8Array): void {
  bytes.fill(0);
}
