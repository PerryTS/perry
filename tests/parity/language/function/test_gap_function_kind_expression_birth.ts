// Function expressions of every kind are born with the own slots their info
// names (GENSEGV1): a plain function owns `prototype`, an async function and
// a method own none.
const plain = function (this: any, x: number) { this.x = x; } as any;
const o = new plain(4);
console.log(o.x, Object.getPrototypeOf(o) === plain.prototype, Object.prototype.hasOwnProperty.call(plain, "prototype"));
const af = async function (v: number): Promise<number> { return v + 1; };
console.log(Object.prototype.hasOwnProperty.call(af, "prototype"), "prototype" in af);
const lit = {
  m(): number { return 5; },
  *g(): Generator<number> { yield 6; },
  async a(): Promise<number> { return 7; },
};
console.log(lit.m(), String(lit.g().next().value), Object.prototype.hasOwnProperty.call(lit.m, "prototype"));
console.log(Object.prototype.hasOwnProperty.call(lit.g, "prototype"), Object.prototype.hasOwnProperty.call(lit.a, "prototype"));
class C {
  *gm(): Generator<number> { yield 11; }
  static *sg(): Generator<number> { yield 12; }
}
console.log(String(new C().gm().next().value), String(C.sg().next().value));
af(1).then((v) => lit.a().then((w) => console.log(v, w)));
