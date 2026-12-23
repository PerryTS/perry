// `+` beside an integer typed-array read, or a local that holds one: the read
// is a Number or `undefined`, so with a Number on the other side the result is
// a Number addition and `undefined` counts as NaN. Everything else about `+`
// (strings, BigInts, objects, order of evaluation) stays as it was.
const show = (label: string, ...v: unknown[]) =>
  console.log(label, v.map((x) => (Object.is(x, -0) ? "-0" : typeof x + ":" + String(x))).join(" "));

const bytes = new Uint8Array(40);
for (let i = 0; i < bytes.length; i++) bytes[i] = i * 37 + 5;

// Four reads per step into locals, two running sums (the Adler-32 shape).
// `slack` lets the last step read past the end.
function sums(data: Uint8Array, seed: number, slack: number): [number, number] {
  let a = seed & 0xffff;
  let b = (seed >>> 16) & 0xffff;
  let i = 0;
  const n = data.length;
  while (i + 4 <= n + slack) {
    const d0 = data[i];
    const d1 = data[i + 1];
    const d2 = data[i + 2];
    const d3 = data[i + 3];
    b += (a << 2) + (d0 << 2) + d1 * 3 + (d2 << 1) + d3;
    a += d0 + d1 + d2 + d3;
    i += 4;
  }
  return [a, b];
}
for (const view of [bytes, bytes.subarray(3, 3 + bytes[1] / 3), bytes.subarray(7, 18)]) {
  for (const slack of [0, 1, 2, 3]) show("sums", ...sums(view, 0x30001, slack));
}

// One local, one read in place, each side, a fraction and -0 beside it.
function sides(t: Int8Array, i: number, f: number) {
  const x = t[i];
  show("sides", f + x, x + f, f + t[i], t[i] + f, x + x, t[i] + t[i + 1], x + 0.5 + x, f - x, f * x, x / f);
  let s = f;
  s += x;
  s += t[i + 1];
  show("sides +=", s);
}
const i8 = new Int8Array([-128, 127, 0, -1, 0]);
for (const v of [i8, i8.subarray(1, 1 + i8[1] % 5)]) for (let i = 0; i < 6; i++) for (const f of [0.25, -0, 0, NaN, Infinity]) sides(v, i, f);

// Every integer kind at its limits, read past the end too.
function each(t: any, name: string) {
  let s = 0.5;
  for (let i = 0; i < 3; i++) { const x = t[i]; s += x; show(name, x, 1 + x, s); }
}
function kinds(k: number) {
  const a = new Int16Array([-32768, 32767]), b = new Uint16Array([65535, 0]), c = new Int32Array([-2147483648, 2147483647]);
  const d = new Uint32Array([4294967295, 1]), e = new Uint8ClampedArray([300, -5]);
  let s = 0.5;
  for (let i = 0; i < k; i++) {
    const v = a[i], w = b[i], x = c[i], y = d[i], z = e[i];
    show("kinds", s + v, s + w, s + x, s + y, s + z, v + w + x + y + z);
  }
}
kinds(3);
each(new Int32Array([1, -2]), "int32");
each(new Float64Array([-0, 1.5]), "float64");
each([1, "two"], "array");

// `undefined` beside other types keeps its own meaning.
function others(t: Uint8Array, i: number, o: any) {
  const x = t[i];
  show("others", x + "", "<" + x, x + o, o + x);
}
for (const o of ["s", null, true, undefined, { valueOf: () => 7 }, { toString: () => "obj" }, [1, 2]]) {
  others(bytes, 1, o);
  others(bytes.subarray(2, 4), 2, o);
}
for (const i of [0, 9]) {
  try { others(bytes.subarray(0, 4), i, 1n); } catch (e) { show("bigint", (e as Error).name); }
}
const big = new BigInt64Array([5n, -7n]);
function bigs(i: number) { const x = big[i]; return x + 1n; }
show("bigs", bigs(0), bigs(1));
try { bigs(2); } catch (e) { show("bigs", (e as Error).name); }

// Reading a local, writing it, reading it again: the left operand is taken first.
function order(t: Uint8Array, i: number, f: number) {
  let x = t[i];
  const a = f + x + (x = t[i + 1]) + x;
  let y = t[i];
  const b = y + (y = t[i + 40]) + f;
  show("order", a, b, x, y);
}
order(bytes, 1, 0.5);
order(bytes.subarray(1, 3), 0, 0.5);

// The update of a `for` writes the local, then reads it.
function updates(a: Uint8Array, n: number) {
  let s = 0.5, i = 0, t = a[0];
  for (; n - i > 0; i++, t = a[i], s += t) s += t;
  const out = new Float64Array(n + 1);
  let u = a[0];
  i = 0;
  for (; n - i > 0; i++, u = a[i], out[i] = u + s) out[0] = u + s;
  show("updates", s, ...out);
}
updates(bytes, 3);
updates(bytes.subarray(2, 5), 2);
updates(bytes.subarray(2, 5), 3);

// `+=` on a property and on an element with accessors: read, value, write.
const log: string[] = [];
const target: any = {
  store: 1.5,
  get p() { log.push("get"); return this.store; },
  set p(v: any) { log.push("set " + String(v)); this.store = v; },
};
function compound(t: Uint8Array, i: number, key: string) {
  const x = t[i];
  target.p += x;
  target[key] += t[i];
}
compound(bytes, 1, "p");
compound(bytes.subarray(0, 2), 5, "p");
target.store = "str";
compound(bytes, 1, "p");
show("compound", log.join("|"));

// A hole of an ordinary array reads its prototype.
function holes(a: any[], i: number) { const x = a[i]; return 1 + x; }
show("holes", holes([1, , 3], 1));
const inherits: any[] = [1, , 3];
Object.setPrototypeOf(inherits, { 1: "proto", length: 0 });
show("holes", holes(inherits, 1), holes([1, 2, 3], 1), 1 + inherits[1]);

// A read in place of an array that may hold a string.
function direct(a: any[], i: number, f: number) { return f + a[i]; }
show("direct", direct([1, "two"], 0, 0.5), direct([1, "two"], 1, 0.5), direct([1, "two"], 2, 0.5));

// A shorter, detached or absent receiver.
function late(t: Uint8Array, i: number, f: number) { const x = t[i]; return f + x; }
const buffer = new ArrayBuffer(8, { maxByteLength: 16 });
const tracking = new Uint8Array(buffer);
tracking[6] = 9;
show("resize", late(tracking, 6, 0.5));
buffer.resize(4);
show("resize", late(tracking, 6, 0.5), late(tracking, 1, 0.5));
buffer.transfer();
show("detached", late(tracking, 0, 0.5));
try { late(null as any, 0, 1); } catch (e) { show("null", (e as Error).name); }
try { late(undefined as any, 0, 1); } catch (e) { show("undefined", (e as Error).name); }

// Sums past 2^53 round as doubles do, and a NaN is a plain NaN.
function large(t: Uint32Array, f: number) {
  let s = f;
  for (let i = 0; i < 6; i++) { const x = t[i]; s += x; }
  return s;
}
const words = new Uint32Array([1, 1, 4294967295, 3, 1, 1]);
show("large", large(words, 9007199254740991), large(words.subarray(0, 5), 1));
const cell = new Float64Array(1), bits = new Uint32Array(cell.buffer);
bits[0] = 1; bits[1] = 0x7ffc0000;
function payload(t: Uint8Array, i: number) { const x = t[i]; return cell[0] + x; }
show("payload", payload(bytes, 0), payload(bytes.subarray(0, 1), 1));
