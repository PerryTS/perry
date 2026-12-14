class Base {
  kind = "base";
  who(): string { return "base"; }
}
const Mixin = (B: any, tag: string) =>
  class extends B {
    who(): string { return tag + ">" + super.who(); }
  };
const One = Mixin(Base, "a");
const Two = Mixin(Base, "b");
const o1 = new One();
const o2 = new Two();
console.log(Object.getPrototypeOf(o2) === Two.prototype, Object.getPrototypeOf(o1) === One.prototype);
console.log(o2 instanceof Two, o2 instanceof One, o1 instanceof Two, o2 instanceof Base);
console.log(o1.who(), o2.who(), o2.kind);
const Nested = Mixin(Two, "c");
const n = new Nested();
console.log(Object.getPrototypeOf(n) === Nested.prototype, n instanceof Two, n instanceof One, n.who());
const Plain = (tag: string) =>
  class {
    who(): string { return tag; }
  };
const P1 = Plain("p1");
const P2 = Plain("p2");
const p2 = new P2();
console.log(Object.getPrototypeOf(p2) === P2.prototype, p2 instanceof P1, p2.who());
