// CLASSREALM: class fields (public, private, static, computed) on a class
// whose value is the program's first use of the Function family.
const k = "dyn";
class F {
  a = 1;
  #p = 2;
  [k] = 3;
  static s = "st";
  static #ps = 4;
  get p(): number {
    return this.#p;
  }
  static ps(): number {
    return F.#ps;
  }
  arrow = () => this.a + this.#p;
}
const f = new F();
console.log("fields", f.a, f.p, (f as any).dyn, F.s, F.ps(), f.arrow());
console.log("own", Object.keys(f).join());
class G extends F {
  b = this.a + 10;
}
const g = new G();
console.log("sub", g.b, g.p, g instanceof F, Object.keys(g).join());
