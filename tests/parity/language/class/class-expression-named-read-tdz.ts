// A hoisted function names a class held by a module `const` or `let`. Until the
// declarator has run, every read of the binding throws, also one that names the
// class itself: `new C()` and an access to a static field.
let evaluated = 0;
function arg(): number { evaluated++; return 1; }
function p(label: string, f: () => unknown): void {
  evaluated = 0;
  let out: string;
  try { out = "value " + String(f()); } catch (e) { out = String(e); }
  console.log(label, "|", out, "| arguments", evaluated);
}
function all(when: string): void {
  p(when + " new", () => makeBox());
  p(when + " new with an argument", () => makePair());
  p(when + " new of a let", () => makeLet());
  p(when + " new of a named class", () => makeNamed());
  p(when + " new of an exported class", () => makeExported());
  p(when + " new of a derived class", () => makeDerived());
  p(when + " new of a name used twice", () => makeTwice());
  p(when + " static field", () => readStatic());
  p(when + " static field write", () => writeStatic());
  p(when + " static method", () => callStatic());
  p(when + " instanceof", () => isBox({}));
  p(when + " typeof", () => typeOfBox());
  p(when + " through a function", () => outer());
}

all("early");
{ const Twice = class { v = "inner"; }; console.log(new Twice().v); }
const Box = class { x = 5; };
const Pair = class { a: number; constructor(a: number) { this.a = a; } };
let Let = class { x = 6; };
const Named = class Inner {
  static made = new Inner();
  x = 7;
  copy() { return new Inner(); }
};
export const Exported = class { x = 8; };
const Derived = class extends Box { y = 9; };
const Twice = class { v = "outer"; };
const Statics = class {
  static count = 10;
  static twice(n: number) { return n * 2; }
};
// A static element runs before the binding is initialized.
const During = class {
  static early = duringName();
  static { p("static block", () => makeDuring()); }
  x = 11;
};
console.log("static field", During.early);
all("late");
p("late static element", () => makeDuring());
p("inner name", () => Named.made.x + new Named().copy().x);

function makeBox() { return new Box().x; }
function makePair() { return new Pair(arg()).a; }
function makeLet() { return new Let().x; }
function makeNamed() { return new Named().x; }
function makeExported() { return new Exported().x; }
function makeDerived() { const d = new Derived(); return d.x + d.y; }
function makeTwice() { return new Twice().v; }
function readStatic() { return Statics.count; }
function writeStatic() { return (Statics.count = 10); }
function callStatic() { return Statics.twice(arg()); }
function isBox(value: unknown) { return value instanceof Box; }
function typeOfBox() { return typeof Box; }
function outer() { return makeBox(); }
function makeDuring() { return new During().x; }
function duringName() { try { return makeDuring(); } catch (e) { return String(e); } }

// The name of the binding is no name of the class: a static element that uses it
// throws, while the class's own name works.
const Outer = class Own {
  static count = 12;
  static make() { return new Outer(); }
  static outer = [
    attempt(() => new Outer()), attempt(() => Own.make()), attempt(() => Outer.make()),
    attempt(() => Outer.count), attempt(() => (Outer.count = 13)),
  ];
  static own = [new Own().x, Own.count];
  x = 14;
  again() { return new Outer(); }
};
const Unnamed = class {
  static count = 15;
  static outer = [attempt(() => new Unnamed()), attempt(() => Unnamed.count), attempt(() => (Unnamed.count = 16))];
};
console.log(Outer.outer.join("\n"));
console.log(Outer.own, Outer.count, Outer.make().again().x, new Outer() instanceof Outer);
console.log(Unnamed.outer.join("\n"), Unnamed.count);
Outer.count = 17;
console.log(Outer.count);
function attempt(f: () => unknown): string { try { return "value " + String(f()); } catch (e) { return String(e); } }
