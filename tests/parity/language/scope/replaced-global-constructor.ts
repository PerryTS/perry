// `new X()` reads X from the global object each time (ECMA-262 13.3.5.1.1),
// so a constructor the program replaced there is the one it constructs. Every
// store here is readable in the source.
class Fake {
  [k: string]: any;
  args: number;
  constructor(...a: any[]) { this.args = a.length; }
  getTime() { return "fake time"; }
  has(k: any) { return "fake has " + k; }
  get size() { return "fake size"; }
  get message() { return "fake message"; }
  get href() { return "fake href"; }
  get length() { return "fake length"; }
  test(s: string) { return "fake test " + s; }
  get(k: any) { return "fake get " + k; }
  abort() { return "fake abort"; }
  then(f: any) { f("fake then"); }
}
function show(name: string, read: () => unknown) {
  let r: unknown;
  try { r = read(); } catch (e: any) { r = "threw " + e.name; }
  console.log(name, r);
}

const realDate = Date;
show("Date before", () => new Date(5).getTime());
(globalThis as any).Date = Fake;
show("Date", () => new Date(5).getTime());
show("globalThis.Date", () => new globalThis.Date(5).getTime());
show("Date, spread", () => (new Date(...([1, 2, 3] as [number, number, number])) as any).args);
show("Date, by value", () => { const D = Date; return new D(5).getTime(); });
show("extends Date", () => { class D extends Date {} return new D(5).getTime(); });
show("instanceof", () => [new Date(5) instanceof Date, new realDate(5) instanceof Date].join());
globalThis.Date = realDate;
show("Date restored", () => new Date(5).getTime());

(globalThis as any)["Set"] = Fake;
show("Set", () => { const s = new Set<number>([1]); return [s.has(1), s.size].join(); });
Object.defineProperty(globalThis, "Error", { value: Fake, writable: true, configurable: true });
show("Error", () => new Error("m").message);
Object.assign(globalThis, { URL: Fake, RegExp: Fake });
show("URL", () => new URL("http://a/b").href);
show("RegExp", () => new RegExp("a").test("b"));
const g: any = globalThis;
g.Uint8Array = Fake;
show("Uint8Array", () => new Uint8Array(4).length);
g.Array = Fake;
show("Array", () => new Array(4).length);
WeakMap = Fake as any;
show("WeakMap", () => new WeakMap().get(g.none as any));
Reflect.set(globalThis, "AbortController", Fake);
show("AbortController", () => new AbortController().abort());
g.Promise = Fake;
show("Promise", () => { let s; new Promise((r) => r(1)).then((v) => { s = v; }); return s; });
g.Proxy = Fake;
show("Proxy", () => (new Proxy({}, {}) as any).args);

// No built-in type is known of what a replaced constructor builds.
show("typed local", () => { const d: Date = new globalThis.Date(1); return d.getTime(); });
g.Date = Fake;
show("typed parameter", () => ((d: Date) => d.getTime())(new Date(5)));
show("local", () => { const d = new Date(5); return d.getTime(); });
class Bag { *[Symbol.iterator]() { yield "a"; yield "b"; } }
g.Set = Bag;
show("iterated", () => { const s = new Set<string>(); let t = ""; for (const x of s) t += x; return t + [...s].length; });
g.TextEncoder = class { encode(s: string) { return "fake encode " + s; } };
show("TextEncoder", () => new TextEncoder().encode("x"));
g.Headers = class { get(k: string) { return "fake header " + k; } };
show("Headers", () => { const h = new Headers(); return h.get("x"); });

// Bare assignment targets.
Map = class { static groupBy() { return "fake groupBy"; } get(k: any) { return "fake map " + k; } } as any;
show("Map", () => [new Map().get(1), (Map as any).groupBy([], (x: any) => x)].join());
[Int8Array] = [Fake as any];
show("Int8Array", () => new Int8Array(2).length);
({ Float64Array, a: Int16Array } = { Float64Array: Fake, a: Fake } as any);
show("Float64Array", () => [new Float64Array(2).length, new Int16Array(2).length].join());
for (Uint16Array of [Fake as any]);
show("Uint16Array", () => new Uint16Array(2).length);

// A deleted global.
delete g.EventTarget;
show("deleted", () => new EventTarget());
show("deleted, globalThis.", () => new g.EventTarget());

// The constructor is read before the arguments are evaluated.
class First { which = "first"; constructor(_: any) {} }
class Second { which = "second"; constructor(_: any) {} }
g.WeakSet = First;
show("read order", () => (new WeakSet((g.WeakSet = Second, [])) as any).which);
show("read order, next", () => (new WeakSet([]) as any).which);
g.DataView = 5;
show("not a constructor", () => new DataView(null as any));

// A local binding of the name is not the global.
show("shadowed", () => { class WeakRef { own = "own"; } return new WeakRef().own; });
