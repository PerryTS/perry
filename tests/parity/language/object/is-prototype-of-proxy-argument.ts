// Object.prototype.isPrototypeOf(V), `V.__proto__` and for-in ask
// [[GetPrototypeOf]] of V: a Proxy there runs its `getPrototypeOf` trap, read
// from its handler, whatever the receiver and the form of the call.
const log: string[] = [];
class P { x = 1; }
class Handler { getPrototypeOf() { log.push("inherited trap"); return P.prototype; } }
const method: any = new Proxy({}, { getPrototypeOf() { log.push("trap"); return P.prototype; } });
const getter: any = new Proxy({}, { get getPrototypeOf(): any { log.push("get"); return () => { log.push("got trap"); return P.prototype; }; } });
const inherited: any = new Proxy({}, new Handler());
const middle: any = Object.create(new Proxy({}, { getPrototypeOf() { log.push("middle"); return P.prototype; } }));
const nested: any = new Proxy(new Proxy({}, { getPrototypeOf() { log.push("nested"); return P.prototype; } }), {});
const chained: any = new Proxy({}, { getPrototypeOf() { log.push("outer"); return new Proxy({}, { getPrototypeOf() { log.push("returned"); return P.prototype; } }); } });
const dead = Proxy.revocable({}, { getPrototypeOf() { log.push("revoked"); return null; } });
dead.revoke();
const show = (name: string, f: () => unknown) => {
  log.length = 0;
  let r: unknown;
  try { r = f(); } catch (e: any) { r = e.name; }
  console.log(name, r, log.join(","));
};
const values: [string, any][] = [["method", method], ["getter", getter], ["inherited", inherited], ["middle", middle], ["nested", nested], ["chained", chained], ["revoked", dead.proxy], ["plain", new P()], ["primitive", 1]];
const ipo: any = Object.prototype.isPrototypeOf;
for (const [n, v] of values) {
  show(n + " method", () => P.prototype.isPrototypeOf(v));
  show(n + " builtin", () => (Map.prototype as any).isPrototypeOf(v));
  show(n + " function", () => (P as any).isPrototypeOf(v));
  show(n + " spread", () => (P.prototype as any).isPrototypeOf(...[v]));
  show(n + " call", () => ipo.call(P.prototype, v));
  show(n + " apply", () => Reflect.apply(ipo, P.prototype, [v]));
  show(n + " bound", () => ipo.bind(P.prototype)(v));
  show(n + " nullish", () => ipo.call(undefined, v));
  show(n + " __proto__", () => v.__proto__ === P.prototype);
  show(n + " destructured", () => { const { __proto__: q } = v; return q === P.prototype; });
  if (n !== "chained") show(n + " for-in", () => { let c = 0; for (const k in Object.create(Object(v))) c++; return c; });
}
const relinked: any = new Proxy({}, { setPrototypeOf(t: any, v: any) { log.push("set " + String(v)); return true; } });
show("setter", () => { relinked.__proto__ = null; return 1; });
// The argument is walked, never converted to a key.
const key: any = { toString() { log.push("converted"); return "x"; } };
show("key", () => P.prototype.isPrototypeOf(key));
