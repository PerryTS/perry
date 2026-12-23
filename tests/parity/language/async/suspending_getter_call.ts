// `o.f(await x)` in a module where some `f` is a getter: the value read before
// the argument is called with `o` as `this`, and nothing is read off it.
const log: string[] = [];
const w = async (v: any) => { log.push("arg"); return v; };
const show = (name: string, ...v: any[]) => { console.log(name, ...v, log.join()); log.length = 0; };
class Named { get query() { log.push("get"); return function (this: any, ...a: any[]) { return this.n + ":" + a.join(); }; } n = "named"; get bad() { log.push("get bad"); return 7 as any; } get gone() { log.push("get gone"); return undefined as any; } get K() { return Named; } }
const client: any = (path: string[]): any => new Proxy(function () {}, {
  get: (_t, key) => { log.push("trap " + String(key)); return client([...path, String(key)]); },
  apply: (_t, _self, args) => path.join(".") + "(" + args.join() + ")",
});
import * as path from "node:path";
import { basename } from "node:path";
class Names { get log() { return () => "own log"; } get max() { return () => "own max"; } get join() { return () => "own join"; } get now() { return () => 0; } get basename() { return () => "own"; } get resolve() { return () => "own"; } get stringify() { return () => "own"; } }
(async () => {
  console.log("console", await w(1)); log.length = 0;
  globalThis.console.log("globalThis", await w(1)); log.length = 0;
  show("globals", Math.max(1, await w(5)), JSON.stringify(await w({ a: 1 })), await Promise.resolve(await w(2)), typeof Date.now.call(await w(null)));
  show("modules", path.join("a", await w("b")), path.posix.join("a", await w("b")), basename(await w("x/y")));
  const names: any = new Names(); show("own names", names.log(await w(1)), names.max(await w(1)), names.join(await w(1)));
  const c = client(["c"]);
  show("proxy client", await c.user.query(await w(1)));
  show("proxy apply", await c.query(await w(1), await w(2)));
  const own: any = { n: "own", query: Object.assign(function (this: any, a: any) { return this.n + a; }, { call: () => "own call", apply: () => "own apply" }) };
  show("own call", own.query(await w(1)));
  const bare: any = { n: "bare", query: Object.setPrototypeOf(function (this: any, a: any) { return this.n + a; }, null) };
  show("null prototype", bare.query(await w(1)));
  show("getter", new Named().query(await w(1), await w(2)));
  show("key", (new Named() as any)["query"](await w(1)), (new Named() as any)[String("query")](await w(3)));
  show("arrow", ({ query: (a: any) => a + 1 }).query(await w(1)), ({ query: Math.max }).query(await w(1), 5), ({ query: [].concat }).query.length);
  show("bound", ({ query: function (this: any) { return this.b; }.bind({ b: "bound" }) } as any).query(await w(1)));
  for (const key of ["bad", "gone"]) {
    try { await (new Named() as any)[key](await w(1)); } catch (e: any) { show("not a function " + key, e.constructor.name); }
  }
  const n: any = new Named();
  try { n.bad(await w(1)); } catch (e: any) { show("bad", e.constructor.name, e.message); }
  try { n.gone(await w(1)); } catch (e: any) { show("gone", e.constructor.name, e.message); }
  try { n.K(await w(1)); } catch (e: any) { show("class", e.constructor.name); }
  const d: any = {}; Object.defineProperty(d, "data", { value(this: any, a: any) { return [this === d, a]; }, configurable: true });
  show("data descriptor", d.data(await w(1)));
  const g: any = {}; Object.defineProperty(g, "read", { get() { log.push("get read"); return (a: any) => a; } });
  show("get descriptor", g.read(await w(1)));
  const nested: any = { a: { get query() { log.push("nested"); return function (this: any, x: any) { return [Object.keys(this).join(), x]; }; }, z: 1 } };
  show("nested", nested.a.query(await w(1)));
})();
