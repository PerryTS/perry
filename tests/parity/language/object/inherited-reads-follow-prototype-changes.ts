// Named reads of keys the receiver lacks: the answer follows every change of
// the prototypes, wherever the holder keeps the value.
import * as vm from "node:vm";

const read = (o: any) => [o.k0, o.k1, o.k5, o.k9, o.nope].map((v) => (typeof v === "function" ? "fn" : String(v))).join(" ");
const show = (label: string, o: any) => {
  let last = "";
  for (let i = 0; i < 3; i++) last = read(o);
  console.log(label, last);
};
const define = (o: any, k: string, d: PropertyDescriptor) => Object.defineProperty(o, k, { configurable: true, enumerable: true, ...d });
const fill = (p: any, tag: string) => {
  for (let i = 0; i < 10; i++) p["k" + i] = tag + i;
};

// Every kind of receiver, with a holder that got its keys after its birth.
class A { a = 1; m() { return "m"; } }
class B extends A { b = 2; }
function F(this: any) { this.f = 1; }
const literal = { own: 1 };
const make: [string, () => any, any][] = [
  ["class", () => new A(), A.prototype],
  ["subclass", () => new B(), A.prototype],
  ["function", () => new (F as any)(), F.prototype],
  ["create", () => Object.create(literal), literal],
];
for (const [name, birth, holder] of make) {
  const o = birth();
  show(name + " none", o);
  holder.k0 = "z0";
  show(name + " one", o);
  fill(holder, name[0]);
  show(name + " all", o);
  holder.k5 = undefined;
  show(name + " stored undefined", o);
  console.log("k5" in o, Object.hasOwn(o, "k5"));
  delete holder.k5;
  show(name + " deleted", o);
  holder.k5 = "again";
  show(name + " added again", o);
  define(holder, "k9", { get(this: any) { return "got " + (this === o); } });
  show(name + " getter", o);
  define(holder, "k9", { set() {} });
  show(name + " setter only", o);
  define(holder, "k9", { value: "data", writable: false });
  show(name + " read-only", o);
  o.k0 = "own";
  show(name + " shadowed", o);
  delete o.k0;
  show(name + " uncovered", o);
  for (const k of Object.keys(holder)) if (k[0] === "k") delete holder[k];
  show(name + " emptied", o);
}

// A nearer prototype shadows, then gives way; a farther one answers.
const b = new B() as any;
(B.prototype as any).k1 = "near";
show("near", b);
delete (B.prototype as any).k1;
show("far", b);
show("literal", {});
show("array", []);

// Another prototype, for one receiver and for a prototype.
const other = { k0: "other", k9: "o9" };
Object.setPrototypeOf(b, other);
show("receiver moved", b);
show("its sibling", new B());
Object.setPrototypeOf(B.prototype, other);
show("prototype moved", new B());
Object.setPrototypeOf(b, null);
show("null", b);
show("null literal", { __proto__: null, k1: "own" });

// A proxy in the chain sees each read; so does one as the receiver.
const seen: string[] = [];
const proxy = new Proxy({ k0: "target" } as any, { get: (t, k, r) => (seen.push(String(k)), Reflect.get(t, k, r)) });
show("proxy above", Object.create(proxy));
Object.setPrototypeOf(b, Object.create(proxy));
show("proxy two above", b);
show("proxy", proxy);
console.log(seen.length, seen.slice(0, 5).join());

// Statics are inherited from the parent class, then Function.prototype.
class S { static k0 = "s0"; static s = 1; }
class T extends S { static t = 1; }
show("static", T);
fill(S, "s");
show("static filled", T);
delete (S as any).k1;
show("static again", T);

// The same class text evaluated twice has two prototypes.
const twice = (v: string) => { class C { c = 1; } fill(C.prototype, v); return new C(); };
for (const o of [twice("x"), twice("y")]) show("evaluated", o);

// Built-in receivers and a frozen prototype.
show("map", new Map());
show("primitive", "text");
const frozen = {} as any;
fill(frozen, "f");
Object.freeze(frozen);
show("frozen", Object.create(frozen));

// A holder that is replaced while its getter runs.
const live: any = {};
fill(live, "l");
define(live, "k5", { get() { delete live.k9; live.late = 1; return "ran"; } });
show("changed by a getter", Object.create(live));

// An object of another realm: its own Object.prototype answers, not ours.
const context = vm.createContext({});
const foreign = vm.runInContext("({ own: 1 })", context);
show("realm none", foreign);
vm.runInContext("for (let i = 0; i < 10; i++) Object.prototype['k' + i] = 'r' + i", context);
show("realm filled", foreign);
show("realm child", Object.create(foreign));
show("this realm", {});
vm.runInContext("delete Object.prototype.k5", context);
show("realm deleted", foreign);
