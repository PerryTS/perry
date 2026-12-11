class Base {
  who(): string { return "base"; }
}
const Mixin = (B: any, tag: string) =>
  class extends B {
    seen: string;
    constructor(...args: any[]) { super(...args); this.seen = tag; }
    who(): string { return tag + ">" + super.who(); }
  };
const Two = Mixin(Mixin(Base, "a"), "b");
const t = new Two();
console.log(t.who(), t.seen);
const Three = Mixin(Mixin(Mixin(Base, "x"), "y"), "z");
console.log(new Three().who());
