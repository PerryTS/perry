// A read that throws while it looks on a prototype must not leave its receiver
// behind: the next getter that is found through a prototype or through
// Reflect.get gets its own receiver as `this`.

const names = ["a", "length", "name", "caller", "arguments", "toString", "nope"];
function dyn(o: any, k: any): any { return o[k]; }

function next(): string {
  const o: any = Object.create({ get inherited() { return (this as any).tag; } });
  o.tag = "own";
  Object.defineProperty(o, "g", { get() { return this.tag; }, configurable: true });
  return [dyn(o, "g"), Reflect.get(o, "g"), dyn(o, "inherited"), Reflect.get(o, "inherited")].join(" ");
}
function attempt(label: string, read: () => any) {
  let outcome = "value";
  try { read(); } catch (e: any) { outcome = e instanceof TypeError ? "TypeError" : "threw " + e; }
  console.log(label, outcome, "|", next());
}

// The prototype is a function: `caller` and `arguments` throw.
for (const k of names) {
  const f: any = Object.create(function named(a: any) { });
  f.tag = "STALE";
  attempt("computed " + k, () => dyn(f, k));
  attempt("Reflect.get " + k, () => Reflect.get(f, k));
  attempt("in " + k, () => k in f);
}

// A getter that throws, reached by each kind of receiver.
const boom = { get() { throw "boom"; }, configurable: true };
const parent: any = Object.defineProperty({}, "boom", boom);
const child: any = Object.create(Object.create(parent)); child.tag = "STALE";
attempt("inherited getter", () => dyn(child, "boom"));
attempt("inherited getter, Reflect.get", () => Reflect.get(child, "boom"));
attempt("inherited getter, other receiver", () => Reflect.get(parent, "boom", child));
attempt("proxy target", () => dyn(new Proxy(child, {}), "boom"));
attempt("proxy prototype", () => dyn(Object.create(new Proxy({}, { get() { throw "trap"; } })), "boom"));
class Base { static get boom() { throw "static"; } static tag = "STALE"; }
class Sub extends Base { }
attempt("static getter", () => dyn(Sub, "boom"));

// A caught throw inside a getter does not disturb the read around it.
const outer: any = Object.create({
  get g() { try { dyn(child, "boom"); } catch { } return (this as any).tag + " " + next(); },
});
outer.tag = "outer";
console.log("nested", dyn(outer, "g"), "|", Reflect.get(outer, "g"), "|", next());

// A getter or a proxy trap behind a prototype runs on the object the read
// started from, and an inherited read inside it has its own receiver.
const S = Symbol("S");
const other: any = Object.create({ get inherited() { return (this as any).tag; } });
other.tag = "other";
function who(t: any): string { return t.tag + " " + dyn(other, "inherited") + " " + Reflect.get(other, "inherited"); }
function tagged(o: any, tag: string): any { return Object.defineProperty(o, "tag", { value: tag, configurable: true }); }
function withGetters(o: any): any {
  Object.defineProperty(o, "g", { get() { return who(this); }, configurable: true });
  Object.defineProperty(o, S, { get() { return who(this); }, configurable: true });
  return o;
}
const args: any = (function (..._a: any[]) { return arguments; } as any)(1);
for (const [label, base] of [["object", {}], ["array", [1]], ["function", function () { }], ["arguments", args], ["typed array", new Uint8Array(1)]] as [string, any][]) {
  withGetters(tagged(base, "base"));
  const inheritor = tagged(Object.create(base), "inheritor");
  console.log(label, "|", dyn(base, "g"), "|", dyn(inheritor, "g"), "|", Reflect.get(inheritor, "g"), "|", dyn(inheritor, S));
  console.log(label, "proxy |", dyn(new Proxy(base, {}), "g"), "|", dyn(new Proxy(base, {}), S), "|", dyn(new Proxy(inheritor, {}), S));
}
class Linked { }
class LinkedSub extends Linked { }
Object.setPrototypeOf(Linked.prototype, new Proxy({}, { get(_t, k, r) { return "trap " + String(k) + " " + who(r); } }));
console.log("class trap |", dyn(tagged(new LinkedSub(), "instance"), "g"), "|", dyn(tagged(Object.create(new LinkedSub()), "inheritor"), "g"));
class Plain { }
Object.setPrototypeOf(Plain, new Proxy({}, { get(_t, k, r) { return typeof k === "string" ? "trap " + k + " " + who(r) : undefined; } }));
tagged(Plain, "Plain");
console.log("constructor trap |", dyn(Plain, "g"), "|", dyn(tagged(Object.create(Plain), "inheritor"), "g"));
class Statics { static get g() { return who(this); } static get [S]() { return who(this); } }
tagged(Statics, "Statics");
console.log("static |", dyn(new Proxy(Statics, {}), "g"), "|", dyn(new Proxy(Statics, {}), S), "|", dyn(tagged(Object.create(new Proxy(Statics, {})), "inheritor"), S));
const symbolic: any = new Proxy(tagged(Object.create({ get [Symbol.toPrimitive]() { const seen = who(this); return () => seen; } }), "target"), {});
console.log("toPrimitive |", `${symbolic}`);
