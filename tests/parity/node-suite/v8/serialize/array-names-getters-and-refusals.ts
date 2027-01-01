// Named array properties and getter values are written; what no clone can hold
// is refused.
import v8 from "node:v8";
const copy = (x: any): any => v8.deserialize(v8.serialize(x));
const run = (name: string, f: () => any) => {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e.name + ": " + e.message, e.code, e.constructor === Error); }
};
const list: any = [1, 2];
list.total = 3;
run("dense", () => copy(list));
run("function", () => copy(() => 1));
run("object with a method", () => copy({ f() {} }));
const sparse: any = [1, , 3]; sparse.name = "s"; sparse.fn2 = { a: 1 };
run("sparse", () => copy(sparse));
const nested: any = [[1], 2]; nested.self = nested; nested[0].x = "in";
run("cycle", () => { const c = copy(nested); return c.self === c && c[0].x === "in" && c.length === 2; });
const order: string[] = [];
const o = { get a() { order.push("a"); return 1; }, b: 2, get c() { order.push("c"); return { get d() { order.push("d"); return 4; } }; } };
run("getters", () => copy(o)); run("order", () => order.join());
run("getter that throws", () => copy({ get x() { throw new RangeError("mine"); } }));
run("getter that deletes", () => copy({ get x() { delete (this as any).y; return 1; }, y: 2, z: 3 }));
run("getter that adds", () => copy({ get x() { (this as any).w = 9; return 1; }, z: 3 }));
run("same object twice", () => { const s = {}; const c = copy([s, s]); return c[0] === c[1]; });
run("class", () => copy(class A { static q = 1 }));
run("async", () => copy(async function named() { return 1; }));
run("in array", () => copy([1, () => 2]));
run("in map", () => copy(new Map<any, any>([["k", function k() {}]])));
run("in set", () => copy(new Set([Symbol("q")])));
run("empty symbol", () => copy(Symbol()));
run("weakmap", () => copy(new WeakMap()));
run("weakset", () => copy(new WeakSet()));
run("promise", () => copy(Promise.resolve(1)));
run("proxy", () => copy(new Proxy({}, {})));
run("generator", () => copy((function* () {})()));
run("bound", () => copy((() => 1).bind(null)));
run("symbol key", () => copy({ [Symbol("k")]: 1, a: 1 }));
run("hidden", () => { const h: any = { a: 1 }; Object.defineProperty(h, "b", { value: () => 1, enumerable: false }); return copy(h); });
run("array getter", () => { const a: any = [1, 2]; Object.defineProperty(a, "g", { get() { return 5; }, enumerable: true }); return copy(a).g; });
run("serializer", () => { const s = new v8.Serializer(); s.writeHeader(); s.writeValue(() => 1); return 1; });
run("instance", () => copy(new (class P { a = 1; get b() { return 2; } })()));
run("proto array", () => copy(Object.assign([], { x: 1, 5: 2 })));
run("match", () => Object.keys(copy(/a(b)/.exec("ab"))).join());
run("dataview", () => copy({ a: new DataView(new ArrayBuffer(2)) }).a.byteLength);
