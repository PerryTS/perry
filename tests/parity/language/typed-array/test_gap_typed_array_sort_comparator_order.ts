// A typed-array comparator that follows no consistent order must not abort the
// program or lose an element. ECMA-262 leaves the resulting order open, so for
// those rows only the length and the multiset are printed. Consistent
// comparators print their exact results.
const N = 2000;
const kinds: any[] = [
  Float64Array, Float32Array, Int32Array, Uint32Array, Int16Array, Uint16Array,
  Int8Array, Uint8Array, Uint8ClampedArray, BigInt64Array, BigUint64Array,
];

let calls = 0;
const inconsistent: [string, any][] = [
  ["random", () => Math.random() - 0.5],
  ["scrambled", () => ((Math.imul(++calls, 2654435761) >>> 7) % 3) - 1],
  ["always 1", () => 1],
  ["always -1", () => -1],
  ["cycle", (a: any, b: any) => ((Number(a) + 1) % 3 === Number(b) % 3 ? -1 : 1)],
  ["mixed returns", (a: any, b: any) => {
    const k = ++calls % 6;
    return k === 0 ? NaN : k === 1 ? undefined : k === 2 ? "1" : k === 3 ? -Infinity : k === 4 ? null : a < b ? -1 : 1;
  }],
];

function fill(K: any, n: number): any {
  const big = K === BigInt64Array || K === BigUint64Array;
  const t = new K(n);
  for (let i = 0; i < n; i++) {
    const v = (i * 7919) % 127;
    t[i] = big ? BigInt(v) : v;
  }
  return t;
}
function counts(t: any): string {
  const seen: number[] = new Array(127).fill(0);
  for (let i = 0; i < t.length; i++) seen[Number(t[i])]++;
  return seen.join();
}

for (const K of kinds) {
  for (const [name, cmp] of inconsistent) {
    const source = fill(K, N);
    const want = counts(source);
    const copy = source.toSorted(cmp);
    const untouched = source.every((v: any, i: number) => Number(v) === (i * 7919) % 127);
    const same = source.sort(cmp) === source;
    console.log(K.name, name, copy.length, counts(copy) === want, untouched, same, source.length, counts(source) === want);
  }
}

// Consistent comparators: exact and stable, on both sides of the small-array limit.
for (const K of kinds) {
  for (const n of [5, 64, 65, 300]) {
    const t = fill(K, n);
    const byLastDigit = (a: any, b: any) => (Number(a) % 10) - (Number(b) % 10);
    const down = (a: any, b: any) => (a < b ? 1 : a > b ? -1 : 0);
    console.log(K.name, n, t.toSorted(byLastDigit).join(), t.sort(down).join());
  }
}

// NaN and the two zeros.
const show = (t: any) => Array.from(t as number[]).map((v) => (Object.is(v, -0) ? "-0" : String(v))).join();
const odd = () => new Float64Array([0, NaN, -0, 3, -0, 0, -1, NaN, Infinity, -Infinity]);
console.log(show(odd().sort((a, b) => a - b || 0)).split(",").sort().join());
console.log(show(odd().sort((a, b) => (a !== a ? (b !== b ? 0 : 1) : b !== b ? -1 : a < b ? -1 : a > b ? 1 : 0))));
console.log(show(odd().toSorted(() => 0)));

// The result is converted with ToNumber; NaN counts as 0.
const three = () => new Int32Array([3, 1, 2]);
const row = (name: string, f: () => any) => {
  try { console.log(name, f().join()); } catch (e: any) { console.log(name, "threw", e.name); }
};
row("string", () => three().sort(((a: number, b: number) => String(a - b)) as any));
row("object", () => three().sort(((a: number, b: number) => ({ valueOf: () => a - b })) as any));
row("boolean", () => three().sort(((a: number, b: number) => a > b) as any));
row("undefined", () => three().sort((() => undefined) as any));
row("null", () => three().sort((() => null) as any));
row("text", () => three().sort((() => "x") as any));
row("bigint", () => three().sort((() => 1n) as any));
row("symbol", () => three().toSorted((() => Symbol()) as any));
row("bigint array, string", () => new BigInt64Array([3n, 1n, 2n]).sort(((a: bigint, b: bigint) => String(a - b)) as any));
row("bigint array, bigint", () => new BigUint64Array([3n, 1n, 2n]).toSorted(((a: bigint, b: bigint) => a - b) as any));
row("uint8, string", () => new Uint8Array([3, 1, 2]).sort(((a: number, b: number) => String(a - b)) as any));
row("uint8, bigint", () => new Uint8Array([3, 1, 2]).toSorted((() => 1n) as any));

// A throw propagates and leaves the array as it was.
for (const K of kinds) {
  const t = fill(K, 200);
  const before = t.join();
  let n = 0;
  for (const method of ["sort", "toSorted"]) {
    try {
      t[method]((a: any, b: any) => { if (++n % 150 === 0) throw new Error("stop"); return a < b ? -1 : 1; });
      console.log("no throw");
    } catch (e: any) {
      console.log(K.name, method, e.message, t.join() === before);
    }
  }
}

// Callee details: `this` is undefined and there are two arguments.
new Float32Array([2, 1]).sort(function (this: any, ...args: number[]) {
  console.log(this === undefined, args.length, typeof args[0]);
  return args[0] - args[1];
});
