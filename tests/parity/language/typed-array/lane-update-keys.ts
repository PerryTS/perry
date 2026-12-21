// R-LANE-UPDATE / R-TOINT32-LOCAL parity fixture: element updates under
// integer keys and keys made of element reads that may miss; consts of an
// element read used only under ToInt32 operators. Every line must match node.
const out: string[] = [];
function log(...xs: unknown[]): void {
  out.push(xs.map((x) => (typeof x === "number" && Object.is(x, -0) ? "-0" : String(x))).join(" "));
}
function sum(a: ArrayLike<number>): string {
  let s = 0;
  let nz = 0;
  for (let i = 0; i < a.length; i++) { s += a[i] * (i + 1); if (a[i] !== 0) nz++; }
  return s + "/" + nz;
}
function extra(a: any): string {
  return ["undefined", "NaN", "-1", "-5", "1.5", "x"].map((k) => k + "=" + a[k]).join(",");
}

class Entropy {
  private readonly hist: Uint32Array = new Uint32Array(1024);
  evaluate(buf: Uint8Array, offset: number, end: number): string {
    const hist = this.hist;
    hist.fill(0);
    let i = offset;
    for (; i + 4 <= end; i += 4) {
      hist[buf[i]]++;
      hist[256 + buf[i + 1]]++;
      hist[512 + buf[i + 2]]++;
      hist[768 + buf[i + 3]]++;
    }
    for (; i < end; i++) hist[buf[i]]++;
    return sum(hist) + " " + extra(hist);
  }
}

// Results of the update expression, prefix and postfix, on each kind.
function results(buf: Uint8Array, n: number): void {
  const u32 = new Uint32Array(300);
  const i32 = new Int32Array(300);
  const u8 = new Uint8Array(300);
  const i8 = new Int8Array(300);
  const u16 = new Uint16Array(300);
  const c8 = new Uint8ClampedArray(300);
  const f64 = new Float64Array(300);
  const f32 = new Float32Array(300);
  u32.fill(4294967295); i32.fill(2147483647); u8.fill(255); i8.fill(127); u16.fill(65535); c8.fill(255);
  f64.fill(0.5); f32.fill(16777216);
  const r: unknown[] = [];
  for (let i = 0; i < n; i++) {
    r.push(u32[buf[i]]++, ++u32[buf[i] + 1], i32[10 + buf[i]]++, ++i32[buf[i] - 3]);
    r.push(u8[buf[i]]--, --u8[buf[i] + buf[i + 1]], i8[buf[i]]++, u16[2 * buf[i]]++);
    r.push(c8[buf[i]]++, --c8[buf[i] + 7], f64[buf[i]]++, ++f64[buf[i] - buf[i + 1]], f32[buf[i]]++);
  }
  log("results", r.join(","));
  log("kinds", sum(u32), sum(i32), sum(u8), sum(i8), sum(u16), sum(c8), sum(f64), sum(f32));
  log("extra", extra(u32), extra(i32), extra(f64));
}

// Integer keys with no read: counters, masks, sums past int32.
function intKeys(n: number, big: number): void {
  const h = new Uint32Array(64);
  const g = new Int16Array(16);
  for (let i = 0; i < n; i++) {
    h[i]++;
    h[i & 7]++;
    h[(i * 3) | 0]--;
    h[i + i]++;
    h[i - 2]++;
    h[big + i]++;
    h[big - big + i]++;
    g[i >>> 2]--;
    g[(i << 28) >> 28]++;
  }
  log("intKeys", sum(h), sum(g), extra(h), extra(g));
}

// Keys from other integer kinds, and bitwise key trees.
function kinds(n: number): void {
  const s8 = new Int8Array([-3, -1, 0, 1, 5, 127, -128, 9]);
  const s16 = new Int16Array([-300, 300, 7, 0, 32767, -32768, 2, 3]);
  const s32 = new Int32Array([2147483647, -2147483648, 5, 0, 1, 2, 3, 4]);
  const w32 = new Uint32Array([4294967295, 2147483648, 5, 0, 1, 2, 3, 4]);
  const h = new Uint32Array(512);
  for (let i = 0; i < n; i++) {
    h[s8[i] + 128]++;
    h[s8[i]]++;
    h[s16[i] & 511]++;
    h[s16[i] + s8[i]]++;
    h[s32[i]]++;
    h[s32[i] - 2147483640]++;
    h[w32[i]]++;
    h[w32[i] - 4294967290]++;
    h[(s8[i] ^ s16[i]) & 255]++;
    h[s8[i] * 2 + 256]++;
    h[Math.abs(s8[i])]++;
  }
  log("kinds", sum(h), extra(h));
}

class Bigrams {
  private readonly seen: Uint16Array = new Uint16Array(0x10000);
  private stamp = 0;
  evaluate(buf: Uint8Array, offset: number, end: number): string {
    const seen = this.seen;
    const stamp = ++this.stamp;
    let count = 0;
    let last = -1;
    if (offset + 1 < end) {
      let high = buf[offset] << 8;
      for (let i = offset + 1; i < end; i++) {
        const low = buf[i];
        const bigram = high | low;
        high = low << 8;
        last = bigram;
        if (seen[bigram] !== stamp) {
          count++;
          seen[bigram] = stamp;
        }
      }
    }
    return count + ":" + last;
  }
}

// A const of one element read under each ToInt32 operator, hit and missed.
function toint32(a: Int8Array, b: Int32Array, c: Uint16Array, d: Uint32Array, f: Float64Array, i: number): void {
  const x = a[i];
  const y = b[i];
  const z = c[i];
  const w = d[i];
  const q = f[i];
  log("toint32", x | 0, x & 255, x ^ -1, x << 3, x >> 1, x >>> 1, 5 | x, 1 << x);
  log("toint32b", y | 0, y & 65535, y ^ y, y << 1, y >> 31, y >>> 31, z | (x << 16), z ^ y);
  log("toint32c", w | 0, w >>> 0, w & 1, w >> 1, q | 0, q >>> 0, q ^ 3);
  const m = a[i];
  log("mixed", m | 0, m + 1, m, typeof m, m === undefined);
}

// A detached or shrunk buffer: every read misses, every update is the exit's.
function afterDetach(): void {
  const ab: any = new ArrayBuffer(64);
  const buf = new Uint8Array(ab);
  for (let i = 0; i < 64; i++) buf[i] = i * 5;
  const e = new Entropy();
  const b = new Bigrams();
  log("live", e.evaluate(buf, 0, 64), b.evaluate(buf, 0, 64));
  if (typeof ab.transfer === "function") {
    ab.transfer();
    log("detached", buf.length, e.evaluate(buf, 0, 64), b.evaluate(buf, 0, 64));
  }
  const AB: any = ArrayBuffer;
  let rb: any = null;
  try { rb = new AB(64, { maxByteLength: 128 }); } catch (err) { rb = null; }
  if (rb !== null && typeof rb.resize === "function") {
    const tracking = new Uint8Array(rb);
    for (let i = 0; i < 64; i++) tracking[i] = 255 - i;
    log("tracking", e.evaluate(tracking, 0, 64), b.evaluate(tracking, 0, 64));
    rb.resize(10);
    log("shrunk", tracking.length, e.evaluate(tracking, 0, 64), b.evaluate(tracking, 0, 64));
    rb.resize(128);
    log("grown", tracking.length, e.evaluate(tracking, 60, 128), b.evaluate(tracking, 60, 128));
  }
}

// Keys through `any`: objects with valueOf / toString run in order, twice.
function loose(h: any, k: any): unknown {
  return h[k]++;
}

const data = new Uint8Array(4096);
for (let i = 0; i < 4096; i++) data[i] = (Math.imul(i, 2654435761) >>> 24) ^ (i & 255);
const ent = new Entropy();
const big = new Bigrams();
for (const [o, e] of [[0, 4096], [1, 4095], [3, 4000], [4090, 4100], [4094, 4200], [-2, 6], [4096, 4104], [0, 0], [5, 5.5], [0.5, 9]]) {
  log("entropy", o, e, ent.evaluate(data, o, e));
  log("bigrams", o, e, big.evaluate(data, o, e));
}
results(data, 12);
results(data.subarray(4090), 12);
intKeys(40, 2147483647);
intKeys(70, -3);
intKeys(5, 4294967296);
intKeys(5, 9007199254740991);
kinds(8);
kinds(11);
{
  const a = new Int8Array([-128, -1, 0, 127]);
  const b = new Int32Array([-2147483648, 2147483647, -1, 0]);
  const c = new Uint16Array([65535, 0, 1, 32768]);
  const d = new Uint32Array([4294967295, 2147483648, 0, 1]);
  const f = new Float64Array([NaN, 4294967296.5, -0, 1e300]);
  for (const i of [0, 1, 2, 3, 4, -1, 1.5, NaN]) toint32(a, b, c, d, f, i);
}
afterDetach();
{
  let order = "";
  const h: any = new Uint32Array(8);
  const k = { toString() { order += "s"; return "3"; } };
  const v = { valueOf() { order += "v"; return 2; }, toString() { order += "t"; return "2"; } };
  log("loose", loose(h, 1), loose(h, k), loose(h, v), loose(h, "5"), loose(h, 9), loose(h, -1), loose(h, 1.5), loose(h, "x"), order);
  log("loose2", Array.from(h).join(","), h.x, h["1.5"], h["-1"]);
  const o: any = { 256: 7, NaN: 1 };
  log("object", loose(o, 256), loose(o, NaN), o[256], o.NaN);
}
console.log(out.join("\n"));
