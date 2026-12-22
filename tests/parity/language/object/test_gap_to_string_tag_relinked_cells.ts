// Object.prototype.toString and the Symbol.toStringTag read follow a relinked prototype; a method found there must be callable
const T = (x: any) => Object.prototype.toString.call(x); const st = Symbol.toStringTag;
for (const [n, mk] of [["U8", () => new Uint8Array(1)], ["U8C", () => new Uint8ClampedArray(1)], ["F64", () => new Float64Array(1)], ["I8", () => new Int8Array(1)], ["B64", () => new BigInt64Array(1)], ["Buf", () => Buffer.from("a")], ["AB", () => new ArrayBuffer(1)], ["SAB", () => new SharedArrayBuffer(1)], ["DV", () => new DataView(new ArrayBuffer(1))], ["P", () => Promise.resolve(1)], ["E", () => new Error("x")]] as [string, () => any][]) {
  const o = mk(); console.log(n, T(o), o[st], String(Object.getPrototypeOf(o)[st]), st in o); const P = Object.getPrototypeOf(o);
  const p = mk(); Object.setPrototypeOf(p, {}); console.log(n, T(p), p[st]);
  const q = mk(); Object.setPrototypeOf(q, { [st]: "Q" }); console.log(n, T(q), q[st]);
  const r = mk(); Object.setPrototypeOf(r, { get [st]() { return this === r ? "self" : "other"; } }); console.log(n, T(r), r[st]);
  const z = mk(); Object.setPrototypeOf(z, null); console.log(n, T(z), z[st], Object.getPrototypeOf(z), Object.getPrototypeOf(p) !== P);
  const w = mk(); Object.defineProperty(w, st, { value: 5 }); console.log(n, T(w), w[st]);
  const s = mk(); Object.setPrototypeOf(s, { __proto__: Object.getPrototypeOf(s) }); console.log(n, T(s), s[st]);
}
class M extends Uint8Array {} ; class N extends Uint8Array { get [st]() { return "N" as any; } } ; class PP extends Promise<any> {}
console.log(T(new M(1)), (new M(1) as any)[st], T(new N(1)), T(new PP((r) => r(1))));
const name = (v: any) => { const o: any = new Uint8Array(1); Object.setPrototypeOf(o, { valueOf: v }); try { return String(o.valueOf()); } catch (e: any) { return e.message; } };
console.log(name(new Proxy(() => 3, {})), name(class A {}).slice(0, 30), name(Function.prototype), name((() => 4).bind(null)), name({}), name([1]), name(new Proxy({}, {})), name(Symbol("q")), name(1n), name(parseInt));
delete (Object.getPrototypeOf(Uint8Array.prototype) as any)[st]; console.log(T(new Uint8Array(1)), (new Uint8Array(1) as any)[st], T(Buffer.from("a")), T(new Float32Array(1)));
