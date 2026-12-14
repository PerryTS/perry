// Early-born families and namespaces survive collections before the realm
// global exists, and the global adopts the moved objects.
const M0 = Map;
const S0 = Set;
const N0 = Math;
const U0 = Uint8Array;
const D0 = TextDecoder;
let keep: any[] = [];
for (let i = 0; i < 200000; i++) {
  keep.push({ i, s: "x" + i });
  if (keep.length > 5000) keep = [];
}
const m = new M0([[1, "one"]]);
const u = new U0([7, 8, 9]);
const g = globalThis as any;
console.log(M0 === g.Map, S0 === g.Set, N0 === g.Math, U0 === g.Uint8Array, D0 === g.TextDecoder);
console.log(m.get(1), u[2], N0.max(1, 5), new D0().decode(new U0([111, 107])), keep.length > 0);
