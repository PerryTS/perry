// R-LANE-UPDATE: the exit of an element update whose key is a tree of element
// reads (`x[b[i]]++`, `--x[b[i] + 1]`), run where the receiver is not the
// declared kind or the key is out of bounds, and where the exit's own calls
// collect: a getter that allocates, a valueOf that allocates, a heap BigInt as
// the old value that the postfix result must carry across the [[Set]].
// Every line must match node, with and without PERRY_GC_FORCE_EVACUATE=1.
const out: string[] = [];
function log(...xs: unknown[]): void {
  out.push(xs.map((x) => (typeof x === "number" && Object.is(x, -0) ? "-0" : String(x))).join(" "));
}
function churn(n: number): number {
  let s = 0;
  const keep: unknown[] = [];
  for (let i = 0; i < n; i++) {
    const a = [i, "s" + i, { i }, BigInt(i) * 1000000007n * 1000000007n];
    if (i % 64 === 0) keep.push(a);
    s += a.length;
  }
  return s + keep.length;
}
const b = new Uint8Array([1, 2, 250, 255]);

// The four forms. `r` is the receiver the declaration names; the tests pass
// other values. Each key has its own read, which misses where i is past b.
function post(x: Uint32Array, i: number): unknown { return x[b[i]]++; }
function pre(x: Uint32Array, i: number): unknown { return ++x[b[i]]; }
function postDec(x: Uint32Array, i: number): unknown { return x[b[i] + 1]--; }
function preDec(x: Uint32Array, i: number): unknown { return --x[b[i] + 1]; }
const forms: Array<[string, (x: Uint32Array, i: number) => unknown]> = [
  ["post", post], ["pre", pre], ["postDec", postDec], ["preDec", preDec],
];
function own(x: any): string {
  return Object.getOwnPropertyNames(x).filter((k) => !/^[0-9]+$/.test(k)).map((k) => k + "=" + String(x[k])).join(",");
}

// (a) the declared kind, the key out of bounds or the key's read missed
for (let round = 0; round < 3; round++) {
  for (const [name, f] of forms) {
    const x = new Uint32Array(4);
    const r: unknown[] = [];
    for (let i = 0; i < 6; i++) {
      r.push(f(x, i));
      if (i === 2) churn(2000);
    }
    log("a", name, round, r.join(","), Array.from(x).join(","), own(x));
  }
}

// (b) an ordinary object with accessors on the keys; the getter and the
// valueOf of its value allocate
for (let round = 0; round < 3; round++) {
  for (const [name, f] of forms) {
    const seen: string[] = [];
    const o: any = {};
    for (const k of ["1", "2", "3", "4", "undefined", "NaN"]) {
      let v: unknown = k.length;
      Object.defineProperty(o, k, {
        configurable: true,
        enumerable: true,
        get() {
          churn(1500);
          return { valueOf() { churn(1500); return 40 + k.length; }, toString() { return "t"; } };
        },
        set(nv: unknown) { churn(1500); v = nv; seen.push(k + ":" + String(nv)); },
      });
    }
    const r: unknown[] = [];
    for (let i = 0; i < 6; i++) r.push(f(o as Uint32Array, i));
    log("b", name, round, r.join(","), seen.join(","));
  }
}

// (c) a BigInt64Array: the old value is a heap BigInt
for (let round = 0; round < 3; round++) {
  for (const [name, f] of forms) {
    const x: any = new BigInt64Array(8);
    for (let i = 0; i < 8; i++) x[i] = BigInt(i) * 4000000000000000n + 123456789012345678n;
    const r: unknown[] = [];
    let threw = "";
    for (let i = 0; i < 6; i++) {
      try { r.push(f(x as Uint32Array, i)); } catch (e) { threw += (e as Error).name + ";"; }
      if (i === 1) churn(2000);
    }
    log("c", name, round, r.join(","), threw, Array.from(x as BigInt64Array).join(","), own(x));
  }
}
console.log(out.join("\n"));
