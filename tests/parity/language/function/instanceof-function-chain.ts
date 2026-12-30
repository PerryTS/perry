// `x instanceof F` for a plain function F: the chain as it is now, whatever its links are and whatever changed since.
const ask = (x: any, f: any): string => { try { return String(x instanceof f); } catch (e: any) { return `${e.name}: ${e.message}`; } };
function A(this: any) { this.a = 1; }
function B(this: any) { this.b = 1; }
function C(this: any) { this.c = 1; }
function Never() { }
B.prototype = Object.create(A.prototype);
C.prototype = Object.create(B.prototype, { constructor: { value: C } });
class K { }
class L extends K { }
class OverA extends (A as any) { }
const fns: any = { A, B, C, Never };
const row = (name: string, x: any) => {
  for (let i = 0; i < 2; i++) { const r = Object.keys(fns).map(k => ask(x, fns[k])).join(" "); if (i) console.log(name, r); }
};
const a = new (A as any)(), b = new (B as any)(), c = new (C as any)();
row("a", a); row("b", b); row("c", c);
row("plain", {}); row("null prototype", Object.create(null)); row("created", Object.create(c));
row("prototype itself", A.prototype); row("array", [1]); row("function", A); row("arrow", () => 1);
row("class instance", new K()); row("subclass instance", new L()); row("class over function", new (OverA as any)());
row("Map", new Map()); row("Error", new Error("x")); row("Date", new Date(0)); row("typed", new Uint8Array(1)); row("URL", new URL("http://a.b/"));
for (const p of [null, undefined, 1, "s", true, 1n, Symbol("q")]) row(typeof p, p);
row("proxy", new Proxy(c, {})); row("trap", new Proxy({}, { getPrototypeOf: () => A.prototype }));
row("proxy on the chain", Object.create(new Proxy({}, { getPrototypeOf: () => B.prototype })));
row("array on the chain", Object.create(Object.setPrototypeOf([], A.prototype)));
row("function on the chain", Object.create(Object.setPrototypeOf(function () { }, A.prototype)));
row("generator", (function* () { })());
let deep: any = c; for (let i = 0; i < 100; i++) deep = Object.create(deep);
row("deep", deep);
const wide: any = new (A as any)(); for (let i = 0; i < 60; i++) wide["k" + i] = i; for (let i = 0; i < 59; i++) delete wide["k" + i];
row("dictionary", wide); row("frozen", Object.freeze(new (B as any)()));
class NC { constructor() { } } Object.setPrototypeOf(NC.prototype, B.prototype); row("class linked to function", new NC());

const old = B.prototype;
B.prototype = { constructor: B }; row("b, reassigned prototype", b); row("new b", new (B as any)()); row("c", c);
B.prototype = old; row("restored", b);
Object.setPrototypeOf(C.prototype, A.prototype); row("c, middle removed", c);
Object.setPrototypeOf(C.prototype, null); row("c, cut", c);
Object.setPrototypeOf(C.prototype, B.prototype); row("c, joined", c);
Object.setPrototypeOf(a, C.prototype); row("a, moved", a); Object.setPrototypeOf(a, null); row("a, null", a);
for (const p of [undefined, null, 5]) { (Never as any).prototype = p; row(`Never.prototype = ${p}`, b); console.log(ask(1, Never)); }
Never.prototype = [] as any; row("array prototype", Object.create(Never.prototype)); row("same", b);
Never.prototype = A as any; row("function prototype", Object.create(A)); row("same", b);

const calls: string[] = [];
Object.defineProperty(A, Symbol.hasInstance, { configurable: true, value(this: any, x: any) { calls.push(typeof x); return x === 1; } });
row("own hook", c); row("own hook on a number", 1); console.log(calls.join());
delete (A as any)[Symbol.hasInstance]; row("hook deleted", c);
Object.defineProperty(B, Symbol.hasInstance, { configurable: true, get() { calls.push("get"); return undefined; } });
row("undefined hook", c); console.log(calls.join());
class Hook { static [Symbol.hasInstance]() { return true; } }
Object.setPrototypeOf(C, Hook); row("inherited hook", {}); Object.setPrototypeOf(C, Function.prototype); row("hook unlinked", {});
const bound = (A as any).bind(null); console.log(ask(c, bound), ask({}, bound), ask(c, new Proxy(A, {})), ask({}, new Proxy(A, {})));
console.log(Function.prototype[Symbol.hasInstance].call(A, c), Function.prototype[Symbol.hasInstance].call(A, {}));
console.log(ask({}, () => 1), ask({}, { m() { } }.m), ask({}, async function () { }), ask({}, function* () { }), ask({}, {}), ask({}, undefined));

// A Proxy whose trap answers otherwise each time, on a chain that comes back to the same object.
for (const at of [1, 2, 3, 5, 9]) for (const depth of [0, 1, 5]) {
  let asked = 0, back: any;
  const proxy = new Proxy({}, { getPrototypeOf() { return ++asked <= at ? back : A.prototype; } });
  back = Object.create(proxy);
  let root = back; for (let i = 0; i < depth; i++) root = Object.create(root);
  console.log(at, depth, ask(root, A), asked, A.prototype.isPrototypeOf(back));
}
let endless = 0, loop: any;
const circle = new Proxy({}, { getPrototypeOf() { endless++; return loop; } });
loop = Object.create(circle);
console.log(ask(loop, A), endless);
