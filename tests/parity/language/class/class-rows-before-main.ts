// R-CLASS-ROW: class layouts are published before main. Nothing about a class
// may be observable before its definition has run, and every birth form must
// still get its own class prototype.
const out: string[] = [];
const say = (...v: unknown[]) => out.push(v.map(String).join(" "));
const name = (f: () => unknown) => {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).name;
  }
};

// TDZ: typeof, new, instanceof, static read before the definition.
say("tdz", name(() => typeof Late), name(() => new Late(1)), name(() => ({}) instanceof Late));
class Late {
  static tag = "late";
  a: number;
  b = 2;
  constructor(a: number) {
    this.a = a;
  }
}
say("late", typeof Late, new Late(1) instanceof Late, Late.tag, JSON.stringify(new Late(3)));

// A conditionally evaluated class, and one that never is.
function pick(on: boolean): unknown {
  if (on) {
    class Cond {
      x = 1;
      y = "y";
    }
    return new Cond();
  }
  return null;
}
say("cond", pick(false), JSON.stringify(pick(true)), pick(true)!.constructor.name);

// The same class expression evaluated twice: two classes.
const make = () =>
  class Dup {
    p = 1;
    q = 2;
  };
const [D1, D2] = [make(), make()];
say("dup", D1 === D2, new D1() instanceof D1, new D1() instanceof D2, Object.keys(new D2()).join());

// Literals with the same keys stay on Object.prototype.
const lit = { a: 1, b: 2 };
say("lit", Object.getPrototypeOf(lit) === Object.prototype, lit instanceof Late);

// Keyless births, subclasses, private names, species, new.target.
class Empty {}
class Base {
  #secret = 7;
  kind = new.target === undefined ? "field" : "target";
  get secret() {
    return this.#secret;
  }
  static is(v: object) {
    return #secret in v;
  }
}
class Derived extends Base {
  extra = this.secret + 1;
}
class Nul extends (null as never) {
  static make() {
    return Object.create(Nul.prototype);
  }
}
class List extends Array<number> {
  static get [Symbol.species]() {
    return Array;
  }
}
const d = new Derived();
say("empty", Object.keys(new Empty()).length, Object.getPrototypeOf(new Empty()) === Empty.prototype);
say("derived", d.extra, Object.keys(d).join(), Base.is(d), Base.is({}), d instanceof Base);
say("null", Nul.make() instanceof Nul, Object.getPrototypeOf(Nul.prototype));
say("species", List.from([1, 2]).map((x) => x) instanceof List, List.from([1]) instanceof List);

// A prototype changed after the layouts exist is the one instances see.
Object.defineProperty(Late.prototype, "later", { get: () => "seen" });
say("proto", (new Late(1) as unknown as { later: string }).later);
Object.setPrototypeOf(Derived.prototype, Empty.prototype);
say("relinked", new Empty() instanceof Base, Derived.prototype instanceof Empty);

// A generic class and its instantiations share one prototype.
class Box<T> {
  v: T;
  constructor(v: T) {
    this.v = v;
  }
}
const n = new Box<number>(1);
const s = new Box<string>("s");
say("box", n instanceof Box, s instanceof Box, Object.getPrototypeOf(n) === Object.getPrototypeOf(s));
console.log(out.join("\n"));
