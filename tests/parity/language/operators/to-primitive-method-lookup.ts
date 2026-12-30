// Each conversion reads @@toPrimitive, valueOf and toString again, wherever they are and whatever changed since.
const log: string[] = [];
const show = (f: () => unknown): string => {
  try { const v = f(); return typeof v === "string" ? JSON.stringify(v) : Object.is(v, -0) ? "-0" : String(v); }
  catch (e: any) { return e instanceof Error ? `${e.name}: ${e.message}` : `threw ${String(e)}`; }
};
const sites: [string, (o: any) => unknown][] = [
  ["<", o => o < 5], [">=", o => o >= 5], ["-", o => o - 1], ["+", o => o + 1], ["pos", o => +o], ["neg", o => -o],
  ["|", o => o | 0], ["tpl", o => `${o}`], ["Str", o => String(o)], ["Num", o => Number(o)],
  ["key", o => ({ 1: "one", s: "ess", "[object Object]": "obj" } as any)[o]], ["join", o => [o, o].join()],
];
function all(name: string, make: () => any, without: string[] = []): void {
  for (let round = 0; round < 2; round++) {
    const out = sites.filter(([n]) => !without.includes(n)).map(([n, f]) => { log.length = 0; const r = show(() => f(make())); return `${n} ${r}${log.length ? ` [${log}]` : ""}`; });
    if (round) console.log(`${name}: ${out.join("; ")}`);
  }
}
const say = <T>(what: string, v: T): T => { log.push(what); return v; };

class Base { n = 1; valueOf(): any { return say("valueOf", this.n); } toString(): any { return say("toString", "s"); } }
class Sub extends Base { }
class Over extends Base { valueOf(): any { return say("over", 7); } }
class Sup extends Base { valueOf(): any { return super.valueOf() + 1; } }
class Sym extends Base { [Symbol.toPrimitive](hint: string): any { return say(hint, hint === "string" ? "s" : 3); } }
class SymSub extends Sym { }
class Acc extends Base { get [Symbol.toPrimitive](): any { log.push("get"); return undefined; } }
class AccM { get valueOf(): any { log.push("get valueOf"); return () => 4; } get toString(): any { log.push("get toString"); return () => "g"; } }
all("base", () => new Base());
all("sub", () => new Sub());
all("over", () => new Over());
all("super", () => new Sup());
all("symbol", () => new Sym());
all("symbol sub", () => new SymSub());
all("symbol getter", () => new Acc());
all("method getters", () => new AccM());
all("own over class", () => { const o: any = new Base(); o.valueOf = () => say("own", 9); return o; });
all("own not callable", () => { const o: any = new Base(); o.valueOf = 5; o.toString = null; return o; });
all("own undefined", () => { const o: any = new Base(); o.valueOf = undefined; return o; });
all("own symbol", () => { const o: any = new Base(); o[Symbol.toPrimitive] = (h: string) => say(h, 2); return o; });
all("own symbol null", () => { const o: any = new Sym(); o[Symbol.toPrimitive] = null; return o; });
all("own symbol undefined", () => { const o: any = new Sym(); o[Symbol.toPrimitive] = undefined; return o; });
all("own symbol not callable", () => { const o: any = new Base(); o[Symbol.toPrimitive] = 1; return o; });
all("symbol returns object", () => ({ [Symbol.toPrimitive]: () => ({}) }));
all("deleted own", () => { const o: any = new Base(); o.valueOf = () => 9; delete o.valueOf; return o; });
all("many keys", () => { const o: any = new Base(); for (let i = 0; i < 40; i++) o["k" + i] = i; o.valueOf = () => 8; return o; });
all("dictionary", () => { const o: any = new Base(); for (let i = 0; i < 40; i++) o["k" + i] = i; for (let i = 0; i < 39; i++) delete o["k" + i]; return o; });

function F(this: any, n: number) { this.n = n; }
F.prototype.valueOf = function (this: any) { return say("F", this.n); };
all("function", () => new (F as any)(1));
all("literal", () => ({ n: 1, valueOf() { return this.n; }, toString() { return "l" + this.n; } }));
all("arrow", () => { const n = 6; return { valueOf: () => n }; });
all("method of prototype literal", () => { const o = Object.create({ n: 1, valueOf() { return this.n; } }); o.n = 2; return o; });
all("plain", () => ({}));
all("null prototype", () => Object.create(null));
all("null prototype, valueOf", () => { const o = Object.create(null); o.valueOf = () => 1; return o; });
all("objects from both", () => ({ valueOf() { return say("v", {}); }, toString() { return say("t", {}); } }), ["key"]);
all("object, then string", () => ({ valueOf() { return say("v", {}); }, toString() { return say("t", "1"); } }));
all("bigint", () => ({ valueOf() { return 1n; } }));
all("symbol value", () => ({ valueOf() { return Symbol("x"); }, toString() { return Symbol("y"); } }));
all("null and booleans", () => ({ valueOf() { return null; }, toString() { return true; } }));
all("throws", () => ({ valueOf() { throw new RangeError("v"); }, toString() { throw "t"; } }));
all("bound", () => ({ valueOf: function (this: any) { return this.q; }.bind({ q: 5 }) }));
all("proxy", () => new Proxy(new Base(), { get: (t, k, r) => { log.push(String(k)); return Reflect.get(t, k, r); } }));
all("proxy prototype", () => Object.create(new Proxy({}, { get: (_t, k) => { log.push(String(k)); return k === "valueOf" ? () => 1 : undefined; } })));
all("class", () => class Q { static valueOf() { return 1; } static toString() { return "Q"; } });
all("function object", () => Object.assign(function f() { }, { valueOf: () => 1 }));
all("array", () => [1]);
all("array with valueOf", () => Object.assign([1], { valueOf: () => 2 }));
all("Number", () => Object(1));
all("String", () => Object("1"));
all("Boolean", () => Object(true));
all("Number with valueOf", () => Object.assign(Object(1), { valueOf: () => 2 }));
all("class of Number", () => new (class extends Number { valueOf() { return super.valueOf() + 1; } })(1));
all("Date", () => new Date(1), ["+", "tpl", "Str", "key", "join"]);
all("Date subclass with symbol", () => new (class extends Date { [Symbol.toPrimitive](h: any): any { return h; } } as any)(1), ["<", ">=", "Num"]);
const mixin = (C: any): any => class extends C { valueOf() { return 91; } toString() { return "92"; } };
all("mixin over Date", () => new (mixin(Date))(), ["Num"]);
all("mixin over Error", () => new (mixin(Error))());
all("mixin over Map", () => new (mixin(Map))());
all("Map", () => new Map());
all("regexp", () => /1/g);
all("error", () => new TypeError("m"));
all("URL", () => new URL("http://a.b/c"));
all("params", () => new URLSearchParams("a=1"));
all("Uint8Array", () => new Uint8Array([1]));
all("Buffer", () => Buffer.from("1"));

const b = new Base(), f = new (F as any)(1), plain = {}, date = new Date(5);
const now = (what: string) => console.log(what, show(() => (b as any) - 0), show(() => f - 0), show(() => `${plain}`), show(() => (plain as any) - 0), show(() => (date as any) - 0), show(() => +date));
now("start");
Base.prototype.valueOf = () => 11; now("class prototype written");
F.prototype.valueOf = () => 12; now("function prototype written");
(F.prototype as any)[Symbol.toPrimitive] = () => 13; now("symbol added to function prototype");
(Base.prototype as any)[Symbol.toPrimitive] = () => 14; now("symbol added to class prototype");
delete (F.prototype as any)[Symbol.toPrimitive]; delete (Base.prototype as any)[Symbol.toPrimitive]; now("symbols deleted");
delete (F.prototype as any).valueOf; now("method deleted");
Object.setPrototypeOf(f, { valueOf: () => 15 }); now("prototype replaced");
Object.setPrototypeOf(b, null); now("prototype null");
(date as any).valueOf = () => 21; now("own valueOf on a Date");
console.log("==", (new Over() as any) == 7, 7 == (new Over() as any), (new Over() as any) == "7", (new Over() as any) != 7, (new Over() as any) == new Over());
