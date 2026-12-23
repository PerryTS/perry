// Element keys computed as products and sums: every key is a Number, so it
// names an element exactly when it is an integer below the length. Products
// past 2^31, 2^32 and 2^53, fractional, negative, NaN and -0 keys, keys made
// of a read that missed, stores to all of them, and named properties that a
// key must not reach.
const LOG: string[] = [];
function show(v: any): string {
  if (typeof v === "number" && v === 0 && 1 / v < 0) return "-0";
  return String(v);
}
function hash(u: any): string {
  let h = 7;
  for (let i = 0; i < u.length; i++) h = (Math.imul(h, 31) + (Math.floor(Number(u[i]) * 4) | 0)) | 0;
  return h + "#" + u.length;
}
const KEYS: number[] = [
  0, -0, 1, 7, 63, 64, 65, -1, -2, 0.5, 1.5, 63.999, NaN, Infinity, -Infinity,
  2147483647, 2147483648, 4294967295, 4294967296, 4294967297, 1099511627776,
  9007199254740991, 9007199254740992, 9223372036854775807, 18446744073709551616, 1e300, 5e-324,
];

function read(a: Uint32Array, g: number): any { return a[g]; }
function readSum(a: Uint32Array, g: number, j: number): any { return a[g + 1 + 2 * j]; }
function readNumber(a: Uint32Array, g: number): number { return a[g] * 2 + 1; }
function readInt(a: Uint32Array, g: number): number { return (a[g] | 0) + (a[g + 1] >>> 1); }
function compare(a: Uint32Array, g: number): string {
  return (a[g] === 1) + "," + (a[g] !== 1) + "," + (a[g] < 5) + "," + (a[g] >= 0) + "," + (a[g] === a[g + 1]);
}
function write(a: Uint32Array, g: number, v: number): any {
  a[g] = v;
  a[g + 1] = v + 1;
  return (a[g + 2] = v);
}
function bump(a: Uint32Array, g: number): any { a[g] += 3; return a[g]++; }

function overKeys(): void {
  const a = new Uint32Array(64);
  for (let i = 0; i < 64; i++) a[i] = i * 3;
  for (let i = 0; i < KEYS.length; i++) {
    const g = KEYS[i];
    LOG.push([g, read(a, g), readSum(a, g, 2), readNumber(a, g), readInt(a, g), compare(a, g)].map(show).join(" "));
    LOG.push([show(write(a, g, i)), show(bump(a, g)), hash(a)].join(" "));
  }
}

// `page * SIZE` where `page` is an element, or `undefined` past the end.
function pages(a: Uint32Array, from: number): string {
  let out = "";
  let p = a[from];
  for (let d = 0; d < 6; d++) {
    const g = p * 4096;
    out += show(p) + ":" + show(g) + ":" + show(a[g]) + ":" + show(a[g + 5]) + ":" + show(a[g - 1]) + " ";
    a[g + 6] = d;
    a[g] = a[g] + 1;
    p = a[g + 5];
  }
  return out;
}
function wide(a: Uint32Array, i: number): string {
  // Up to 2^64: past 2^53 the product is a rounded double.
  const p = a[i];
  const g = p * 4294967296, h = p * 1048576, q = p * 3;
  return [g, a[g], a[g + 1], h, a[h], a[h + 2], a[q], a[q - 1], a[p - 1], a[1 - p]].map(show).join(" ");
}
function chain(a: Int16Array, i: number): string {
  const x = a[i];
  const k = x * 2 + 1;
  a[k] = -7;
  return [x, k, a[k], a[k - 1], a[a[k] + 9], a[x]].map(show).join(" ");
}

function overPages(): void {
  const a = new Uint32Array(3 * 4096);
  for (let i = 0; i < a.length; i++) a[i] = i % 4096 === 5 ? (i >> 12) + 1 : i & 1;
  LOG.push(pages(a, 5), pages(a, 4096 + 5), pages(a, 2 * 4096 + 5), pages(a, 100000), hash(a));
  const b = new Uint32Array(16);
  for (let i = 0; i < 16; i++) b[i] = i < 8 ? i : i * 286331153;
  for (let i = 0; i < 18; i++) LOG.push(wide(b, i));
  const c = new Int16Array(16);
  for (let i = 0; i < 16; i++) c[i] = i % 3 === 0 ? -i : i;
  for (let i = -1; i < 18; i++) LOG.push(chain(c, i) + " " + hash(c));
}

// A key that is no Number names a property.
function overProperties(): void {
  const a: any = new Uint32Array(4);
  a.undefined = "expando";
  a["-0"] = "ignored";
  a["1.5"] = "ignored";
  const get = (u: Uint32Array, i: number): any => (u as any)[u[i]];
  LOG.push([get(a, 0), get(a, 9), a[-0], a["-0"], a["1.5"], Object.keys(a).join()].map(show).join(" "));
  (Uint32Array.prototype as any)[7] = "proto";
  (Uint32Array.prototype as any)["-1"] = "proto";
  LOG.push([read(a, 7), read(a, -1), readSum(a, 6, 0), show(write(a, -1, 5)), Object.keys(a).join()].map(show).join(" "));
  delete (Uint32Array.prototype as any)[7];
  delete (Uint32Array.prototype as any)["-1"];
}

function detached(): void {
  const a = new Uint32Array(8);
  a[2] = 9;
  const before = [read(a, 2), compare(a, 2)].join();
  structuredClone(a.buffer, { transfer: [a.buffer] });
  LOG.push(before, [read(a, 2), read(a, 0), compare(a, 0), write(a, 0, 1), readNumber(a, 0), readInt(a, 0), a.length].map(show).join(" "));
}

overKeys();
overPages();
overProperties();
detached();
console.log(LOG.join("\n"));
