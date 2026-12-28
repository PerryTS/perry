// `buf.toString(encoding)` reads the method first: an own `toString`, one that a
// program put on Buffer.prototype or on a [[Prototype]] of the buffer's own, a
// getter and a deleted member all decide the call, with a constant encoding too.
const out = (n: string, f: () => any) => { try { console.log(n, String(f())); } catch (e: any) { console.log(n, "throws", e.name); } };
const make = () => Buffer.from([104, 105, 255]);
const enc: string = ["h", "ex"].join("");
const all = (t: string, b: any) => {
  out(t + " hex", () => b.toString("hex"));
  out(t + " base64", () => b.toString("base64"));
  out(t + " variable", () => b.toString(enc));
  out(t + " range", () => b.toString("latin1", 0, 2));
  out(t + " none", () => b.toString());
  out(t + " upper", () => b.toString("HEX"));
};
all("builtin", make());
const own: any = make();
own.toString = function (...a: any[]) { return "own " + this.length + " " + a.join(); };
all("own", own);
const getter: any = make();
Object.defineProperty(getter, "toString", { get() { return (e: any) => "getter " + e; } });
all("own getter", getter);
const bag: any = make(); bag.extra = 1;
all("unrelated own key", bag);
const linked: any = make();
Object.setPrototypeOf(linked, { toString(e: any) { return "linked " + e; } });
all("relinked", linked);
class Sub extends Uint8Array { toString(...a: any[]) { return "sub " + a.join(); } }
all("subclass", new Sub(2));
all("uint8array", new Uint8Array([1, 2]));
const P: any = Buffer.prototype;
const old = Object.getOwnPropertyDescriptor(P, "toString")!;
P.unrelated = 1;
all("unrelated prototype key", make());
delete P.unrelated;
P.toString = function (...a: any[]) { return "proto " + this.length + " " + a.join(); };
all("prototype", make());
Object.defineProperty(P, "toString", { configurable: true, get() { return (e: any) => "proto getter " + e; } });
all("prototype getter", make());
delete P.toString;
all("deleted", make());
Object.defineProperty(P, "toString", old);
all("restored", make());
