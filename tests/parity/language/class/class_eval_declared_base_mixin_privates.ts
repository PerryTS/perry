class Base {
  #p = 7;
  readP(): number { return this.#p; }
  who(): string { return "base"; }
}
const Mix = (B: any, tag: string) =>
  class extends B {
    #q = tag;
    readQ(): string { return this.#q; }
    tagOf(): string { return tag; }
    who(): string { return tag + ">" + super.who(); }
  };
class Decl extends Base {}
const a = Mix(Decl, "a");
const b = Mix(Decl, "b");
const ib = new b();
console.log(ib.readP(), ib.readQ(), ib.tagOf(), ib.who());
console.log(a.prototype.tagOf.call(ib), a.prototype.who.call(ib));
try { console.log(a.prototype.readQ.call(ib)); } catch (e) { console.log((e as Error).constructor.name); }
class Sub extends b { who(): string { return "sub>" + super.who(); } }
const s = new Sub();
console.log(s.readP(), s.readQ(), s.tagOf(), s.who());
const m2 = Mix(a, "c");
const im = new m2();
console.log(im.readP(), im.readQ(), im.tagOf(), im.who());
console.log(a.prototype.readQ.call(im));
