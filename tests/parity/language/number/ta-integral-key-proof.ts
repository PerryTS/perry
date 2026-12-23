// R-KEY-INTEGRAL, the proof it rests on: a typed-array key takes the
// integral lane only when its binding holds Numbers alone and the facts give
// it an interval, which says integer and finite also where a bound is
// unknown. Bindings that can leave the finite integers (a doubling product
// or sum that reaches Infinity, a fraction, NaN, undefined) keep the Number
// key, also where a test narrows them at the read; -0 is index 0.
//
// KCASE=<name> runs one case alone (a facts-verification build under the
// negative control must stop in each of frac, nan, inf and ninf).
class Cur {
  buf: Uint8Array;
  len: number;
  constructor(n: number) {
    this.buf = new Uint8Array(n);
    this.len = 0;
  }
}

function yes(): boolean {
  return Math.random() < 2;
}

function show(tag: string, buf: Uint8Array, ...rest: unknown[]): void {
  console.log(tag, Array.from(buf).join(","), Object.keys(buf).length, ...rest);
}

// (a) Number or undefined: no integral key.
function maybeUndefined(c: Cur, skip: boolean): string {
  const buf = c.buf;
  let p: number | undefined = c.len;
  for (let i = 0; i < 3; i++) p++;
  if (skip) p = undefined;
  const before = buf[p as number];
  buf[p as number] = 7;
  return before + "/" + buf[p as number] + "/" + String(p);
}

// (b) The interval is the binding's, not a narrowed read's.
function narrowed(c: Cur, v: number): string {
  const buf = c.buf;
  let x = c.len;
  if (yes()) x = v;
  let out = "";
  if (Number.isInteger(x)) out += "int:" + buf[x] + ";";
  if (x === Math.floor(x)) out += "floor:" + buf[x] + ";";
  if ((x | 0) === x) out += "or0:" + buf[x] + ";";
  if (x >= 0 && x < buf.length) out += "bounds:" + buf[x] + ";";
  if (x === x) out += "self:" + buf[x] + ";";
  out += "plain:" + buf[x] + ";";
  buf[x] = 9;
  for (let k = x; k < 3; k += 0.5) out += "loop" + k + ":" + buf[k] + ";";
  return out;
}

// (c) BIG is a finite bound: these reach Infinity.
function doubling(c: Cur, rounds: number): string {
  const buf = c.buf;
  let p = 1;
  let n = 0;
  let out = "";
  while (n++ < rounds) {
    p *= 2;
    if (n % 256 === 3 || n > rounds - 2) {
      out += p + ":" + buf[p] + ";";
      buf[p] = n;
    }
  }
  let q = 1;
  for (let i = 0; i < rounds; i++) {
    q += q;
    if (i % 256 === 2 || i > rounds - 3) {
      out += q + ":" + buf[q] + ";";
      buf[q] = i;
    }
  }
  let s = c.len + 1;
  for (let i = 0; i < 12; i++) s = s * s + 1;
  out += s + ":" + buf[s] + ";";
  buf[s] = 1;
  let d = c.len + 2;
  for (let i = 0; i < 1100; i++) d = d + d;
  out += d + ":" + buf[d];
  buf[d] = 1;
  return out;
}

// (d) -0 from every source is index 0, read and store.
function negativeZero(c: Cur, neg: number, which: number): string {
  const buf = c.buf;
  let z = c.len;
  if (which === 0) z = neg * 0;
  if (which === 1) z = Math.round(-0.4);
  if (which === 2) z = -0;
  if (which === 3) z = 0 * -1;
  if (which === 4) z = -(neg & 0);
  buf[0] = 40 + which;
  const got = buf[z];
  buf[z] = 50 + which;
  return got + "/" + buf[0] + "/" + Object.is(z, -0);
}
function unobservedNegativeZero(c: Cur, neg: number): string {
  const buf = c.buf;
  let z = c.len;
  for (let i = 0; i < neg + 5; i++) z++;
  if (yes()) z = neg * 0;
  buf[0] = 61;
  const got = buf[z];
  buf[z] = 62;
  buf[z++] = 63;
  return got + "/" + buf[0] + "/" + buf[z];
}

// A -0 that only keys and `++` read: the binding keeps its interval, the key
// takes the integral lane and reads -0 as index 0 (a facts-verification
// build does not stop on it).
function toleratedNegativeZero(c: Cur): string {
  const buf = c.buf;
  let z = c.len;
  for (let i = 0; i < 3; i++) z++;
  z = (0 - z) * 0;
  buf[0] = 71;
  const got = buf[z];
  buf[z] = 72;
  const again = buf[z];
  buf[z++] = 73;
  return got + "/" + again + "/" + buf[0] + "/" + buf[z];
}

// (e) One key kind per case: a binding that holds the kind and nothing the
// facts can bound.
function kind(c: Cur, v: number): string {
  const buf = c.buf;
  let k = c.len;
  if (yes()) k = v;
  const got = buf[k];
  buf[k] = 77;
  const again = buf[k++];
  buf[k] = 78;
  return got + "/" + again + "/" + k;
}

const cases: Record<string, () => void> = {
  undef() {
    const c = new Cur(6);
    console.log("undef", maybeUndefined(c, false), maybeUndefined(c, true));
    show("undef", c.buf, (c.buf as any)["undefined"]);
  },
  narrow() {
    for (const v of [1, 1.5, -1, 2.5, NaN, Infinity, -0, 4294967296, 1e300]) {
      const c = new Cur(4);
      c.buf.set([11, 12, 13, 14]);
      console.log("narrow", v, narrowed(c, v));
      show("narrow", c.buf);
    }
  },
  doubling() {
    const c = new Cur(8);
    console.log("doubling", doubling(c, 1030));
    show("doubling", c.buf, (c.buf as any)["Infinity"]);
    const d = new Cur(3);
    console.log("doubling", doubling(d, 2));
    show("doubling", d.buf);
  },
  negzero() {
    for (let which = 0; which < 5; which++) {
      const c = new Cur(2);
      console.log("negzero", which, negativeZero(c, -3, which));
      show("negzero", c.buf);
    }
    const c = new Cur(3);
    console.log("negzero unobserved", unobservedNegativeZero(c, -3), unobservedNegativeZero(c, -2));
    show("negzero", c.buf);
    const t = new Cur(3);
    console.log("negzero tolerated", toleratedNegativeZero(t));
    show("negzero", t.buf);
  },
  frac() {
    const c = new Cur(3);
    console.log("frac", kind(c, 1.5), kind(c, 0.25));
    show("frac", c.buf, (c.buf as any)["1.5"]);
  },
  nan() {
    const c = new Cur(3);
    console.log("nan", kind(c, NaN));
    show("nan", c.buf, (c.buf as any)["NaN"]);
  },
  inf() {
    const c = new Cur(3);
    console.log("inf", kind(c, Infinity));
    show("inf", c.buf, (c.buf as any)["Infinity"]);
  },
  ninf() {
    const c = new Cur(3);
    console.log("ninf", kind(c, -Infinity));
    show("ninf", c.buf, (c.buf as any)["-Infinity"]);
  },
  whole() {
    const c = new Cur(3);
    console.log("whole", kind(c, 1), kind(c, 0), kind(c, 5), kind(c, -1), kind(c, 2 ** 63), kind(c, -(2 ** 70)));
    show("whole", c.buf);
  },
};

const only = process.env.KCASE;
for (const name of Object.keys(cases)) {
  if (only === undefined || only === name) cases[name]();
}
