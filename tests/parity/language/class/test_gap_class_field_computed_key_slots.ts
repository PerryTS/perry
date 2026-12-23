// A class field with a computed key takes its place among the instance's own
// keys, so every field and constructor store after it is one place further
// (ECMA-262 7.3.34 InitializeInstanceElements). Each row reads the later keys
// by name, writes them, and prints the own keys in order.
import { strict as assert } from "node:assert";

const own = (o: any): string =>
  Reflect.ownKeys(o)
    .map((k) => `${String(k)}=${String(o[k])}`)
    .join(" ");

const unknown = (v: any): any => (process.argv.length > 99 ? "other" : v);
const constant = "ck";
const part = "c";
const symbol = Symbol("sym");
const registered = Symbol.for("reg");
const make = () => Symbol("made");
const box = { key: "ck", sym: Symbol.for("boxed") };

function show(name: string, n: any): void {
  console.log(name, n.a, n.b, n.x, n.y);
  console.log(" ", own(n));
  n.a = "wa";
  n.b = "wb";
  n.x = "wx";
  n.y = "wy";
  console.log(" ", n.a, n.b, n.x, n.y, own(n));
}

class ConstString { a: any = 1; [constant]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Literal { a: any = 1; ["ck"]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Template { a: any = 1; [`${part}k`]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Call { a: any = 1; [unknown("ck")]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Member { a: any = 1; [box.key]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Index { a: any = 1; [1]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class IndexString { a: any = 1; ["1"]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Negative { a: any = 1; [-1]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Fraction { a: any = 1; [1.5]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class UnknownNumber { a: any = 1; [unknown(7)]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Proto { a: any = 1; ["__proto__"]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class WellKnown { a: any = 1; [Symbol.iterator]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class ConstSymbol { a: any = 1; [symbol]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Registered { a: any = 1; [registered]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class MadeSymbol { a: any = 1; [make()]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class MemberSymbol { a: any = 1; [box.sym]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class ObjectKey { a: any = 1; [{ toString: () => "ck" } as any]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class NoInitializer { a: any = 1; [unknown("ck")]: any; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class EqualKey { a: any = 1; [unknown("a")]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class First { [unknown("ck")]: any = 5; a: any = 1; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
class Two { [unknown("ck")]: any = 5; a: any = 1; [symbol]: any = 6; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }

show("const string", new ConstString());
show("literal", new Literal());
show("template", new Template());
show("call", new Call());
show("member", new Member());
show("index", new Index());
show("index string", new IndexString());
show("negative", new Negative());
show("fraction", new Fraction());
show("unknown number", new UnknownNumber());
show("__proto__", new Proto());
show("well-known symbol", new WellKnown());
show("const symbol", new ConstSymbol());
show("registered symbol", new Registered());
show("made symbol", new MadeSymbol());
show("member symbol", new MemberSymbol());
show("object key", new ObjectKey());
show("no initializer", new NoInitializer());
show("equal key", new EqualKey());
show("first", new First());
show("two", new Two());

// The parent's field comes before every key of the subclass.
class Parent { a: any = 1; [unknown("ck")]: any = 5; }
class Implicit extends Parent { b: any = 2; x: any = 3; y: any = 4; }
class Explicit extends Parent { b: any = 2; x: any; y: any; constructor() { super(); this.x = 3; this.y = 4; } }
class Plain { a: any = 1; b: any; constructor() { this.b = 2; } }
class Child extends Plain { [symbol]: any = 5; x: any = 3; y: any; constructor() { super(); this.y = 4; } }
show("implicit subclass", new Implicit());
show("explicit subclass", new Explicit());
show("subclass field", new Child());
show("its parent", Object.assign(new Plain(), { x: 3, y: 4 }));

// One class evaluated with several keys.
const evaluate = (k: any): any => {
  class Each { a: any = 1; [k]: any = 5; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
  return new Each();
};
for (const k of ["ck", "a", "b", "y", 1, symbol]) show(`evaluated ${String(k)}`, evaluate(k));

// The field belongs to the instance, a method or static field does not.
class Others { [unknown("m")](): number { return 7; } static [unknown("s")]: any = 8; a: any = 1; b: any = 2; x: any; y: any; constructor() { this.x = 3; this.y = 4; } }
show("method and static", new Others());
assert.equal((new Others() as any).m(), 7);
assert.equal((Others as any).s, 8);
