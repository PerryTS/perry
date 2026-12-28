// `isPrototypeOf` walks the prototype chain of any object: a Map, a Promise, a
// Date, a subclass of one, an object that inherits from one, and a Proxy.
class M2 extends Map {} class A2 extends Array {} class P2 extends Promise<any> {} class D2 extends Date {} class S2 extends Set {} class C {}  class C2 extends C {}
class E2 extends Error {} class B2 extends Uint8Array {}
const vals: [string, any][] = [["map", new Map()], ["set", new Set()], ["wm", new WeakMap()], ["ws", new WeakSet()], ["promise", Promise.resolve(1)], ["date", new Date(0)], ["array", [1]], ["m2", new M2()], ["s2", new S2()], ["a2", new A2()], ["p2", P2.resolve(1)], ["d2", new D2(0)], ["re", /x/], ["fn", () => 1], ["err", new Error("x")], ["e2", new E2("x")], ["terr", new TypeError("x")], ["u8", new Uint8Array(1)], ["b2", new B2(1)], ["ab", new ArrayBuffer(1)], ["dv", new DataView(new ArrayBuffer(1))], ["num", 1], ["str", "x"], ["boxs", new String("x")], ["boxn", new Number(1)], ["sym", Symbol("a")], ["big", 1n], ["null", null], ["undef", undefined], ["obj", {}], ["nullobj", Object.create(null)], ["omap", Object.create(new Map())], ["c2", new C2()], ["mp", Map.prototype], ["ap", Array.prototype], ["gen", (function* () {})()], ["mapit", new Map().entries()], ["M2p", M2.prototype], ["weakref", new WeakRef({})], ["reset", Object.setPrototypeOf(new Map(), Set.prototype)], ["resetnull", Object.setPrototypeOf(new Date(0), null)], ["resetarr", Object.setPrototypeOf([], C.prototype)], ["proxy", new Proxy(new Map(), {})], ["async", (async () => {})]];
const protos: [string, any][] = [["Map", Map.prototype], ["Set", Set.prototype], ["WeakMap", WeakMap.prototype], ["WeakSet", WeakSet.prototype], ["Promise", Promise.prototype], ["Date", Date.prototype], ["Array", Array.prototype], ["RegExp", RegExp.prototype], ["Function", Function.prototype], ["Error", Error.prototype], ["TypeError", TypeError.prototype], ["Uint8Array", Uint8Array.prototype], ["ArrayBuffer", ArrayBuffer.prototype], ["DataView", DataView.prototype], ["String", String.prototype], ["Number", Number.prototype], ["M2", M2.prototype], ["S2", S2.prototype], ["A2", A2.prototype], ["P2", P2.prototype], ["D2", D2.prototype], ["E2", E2.prototype], ["B2", B2.prototype], ["C", C.prototype], ["C2", C2.prototype], ["Object", Object.prototype], ["WeakRef", WeakRef.prototype]];
for (const [n, p] of protos) { console.log(n, vals.filter(([, v]) => p.isPrototypeOf(v)).map(([k]) => k).join(" ")); console.log(n, vals.filter(([, v]) => Object.prototype.isPrototypeOf.call(p, v)).map(([k]) => k).join(" ")); }
console.log(Map.prototype.isPrototypeOf(new Map()), Array.prototype.isPrototypeOf([]), Date.prototype.isPrototypeOf(new Date()), M2.prototype.isPrototypeOf(new M2()), Map.prototype.isPrototypeOf(new M2()), M2.prototype.isPrototypeOf(new Map()));
let traps = 0;
const trapped: any = new Proxy({}, { getPrototypeOf() { traps++; return Map.prototype; } });
console.log(Map.prototype.isPrototypeOf(trapped), Set.prototype.isPrototypeOf(trapped), traps);
const throwing: any = new Proxy({}, { getPrototypeOf() { throw new RangeError("trap"); } });
try { Map.prototype.isPrototypeOf(throwing); } catch (e: any) { console.log(e.name, e.message); }
const isPrototypeOf: any = Object.prototype.isPrototypeOf;
for (const receiver of [null, undefined] as any[]) {
  try { console.log(isPrototypeOf.call(receiver, 1)); } catch (e: any) { console.log(e.name); }
  try { console.log(isPrototypeOf.call(receiver, {})); } catch (e: any) { console.log(e.name); }
}
console.log(isPrototypeOf.call("a", {}), isPrototypeOf.call(1, new Number(1)), isPrototypeOf.call(Symbol.iterator, {}));
const [cc, dd, mm]: any[] = [C, C2, M2];
console.log(cc.isPrototypeOf(dd), dd.isPrototypeOf(cc), (Map as any).isPrototypeOf(mm), (Function.prototype as any).isPrototypeOf(dd));
