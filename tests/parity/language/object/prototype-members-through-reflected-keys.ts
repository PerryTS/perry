// A method added to a builtin prototype through a reflected key is found by calls and reads.
const C: [string, any, () => any][] = [
 ["Promise", Promise, () => Promise.resolve(1)], ["Array", Array, () => [1]], ["Map", Map, () => new Map()], ["Set", Set, () => new Set()], ["Date", Date, () => new Date(0)],
 ["RegExp", RegExp, () => /a/], ["Error", Error, () => new Error("x")], ["TypeError", TypeError, () => new TypeError("x")], ["Number", Number, () => 5], ["String", String, () => "s"], ["Boolean", Boolean, () => true],
 ["Symbol", Symbol, () => Symbol("q")], ["BigInt", BigInt, () => 5n], ["WeakMap", WeakMap, () => new WeakMap()], ["WeakSet", WeakSet, () => new WeakSet()],
 ["WeakRef", WeakRef, () => new WeakRef({})], ["ArrayBuffer", ArrayBuffer, () => new ArrayBuffer(4)], ["DataView", DataView, () => new DataView(new ArrayBuffer(4))], ["Uint8Array", Uint8Array, () => new Uint8Array(2)], ["Float64Array", Float64Array, () => new Float64Array(2)],
 ["URL", URL, () => new URL("http://a/")], ["URLSearchParams", URLSearchParams, () => new URLSearchParams()], ["Headers", Headers, () => new Headers()], ["AbortController", AbortController, () => new AbortController()], ["EventTarget", EventTarget, () => new EventTarget()], ["Event", Event, () => new Event("a")],
 ["TextEncoder", TextEncoder, () => new TextEncoder()], ["TextDecoder", TextDecoder, () => new TextDecoder()], ["Buffer", Buffer, () => Buffer.from("a")], ["Blob", Blob, () => new Blob([])], ["AggregateError", AggregateError, () => new AggregateError([])], ["FinalizationRegistry", FinalizationRegistry, () => new FinalizationRegistry(() => {})],
];
let i = 0;
for (const [n, c, mk] of C) {
  const name = "zork" + i++; const f = function () { return "pr " + name; };
  for (const key of Object.getOwnPropertyNames(c)) if (key === "prototype") c[key][name] = f;
  let r; try { const v = mk() as any; r = v[name](); } catch (e: any) { r = e.message; }
  let r2; try { const v = mk() as any; r2 = typeof v[name] + (n === "Buffer" || name in Object(v)); } catch (e: any) { r2 = e.message; }
  console.log(n, r, r2);
}
const g0: any = function () { return "pr"; };
const key = ["proto", "type"].join("");
(Promise as any)[key].z1 = g0; console.log((Promise.resolve(1) as any).z1());
const P: any = Promise; P.prototype.z2 = g0; console.log((Promise.resolve(1) as any).z2());
Reflect.get(Promise, key).z3 = g0; console.log((Promise.resolve(1) as any).z3());
Object.getPrototypeOf(Promise.resolve(1)).z4 = g0; console.log((Promise.resolve(1) as any).z4());
(Map as any)[key].z5 = g0; console.log((new Map() as any).z5());
(Promise as any)[key].then2 = Promise.prototype.then; (Promise.resolve(3) as any).then2((v: any) => console.log("t", v));
async function g() { return 4; } console.log((g() as any).z1(), (Promise.all([]) as any).z1(), (new Promise(() => {}) as any).z1());
