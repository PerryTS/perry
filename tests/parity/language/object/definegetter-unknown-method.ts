// A method called under a name from data may be `__defineGetter__` / `__defineSetter__` of Object.prototype:
// a copy loop under unknown names, then calls of what the copies hold.
const word = (s: string): string => JSON.parse(JSON.stringify(s));
class Base {
  m0(a: any): any { return "m0" + a; }
  m1(a: any): any { return "m1" + a; }
}
class A extends Base {
  f: any = 0;
  h: any = null;
  copy(src: any, ks: string[]): this { for (const p of ks) { const v = src[p]; (this as any)[p] = v; } return this; }
}
class B extends A { g: any = 5; m0(a: any): any { return "b0" + a; } }
const define = word("__defineGetter__");
const defineSet = word("__defineSetter__");
const o: any = { y: 1, m: () => "own" };
console.log(o[define]("x", function (this: any) { return this.y + 1; }), o.x, o.y);
o.y = 9;
console.log(o.x, o.m());
o[defineSet](word("y2"), function (this: any, v: any) { this.y = v; });
o.y2 = 40;
console.log(o.x, Object.keys(o).join());
const ks: string[] = JSON.parse('["f", "m0", "h"]');
const a: any = new A();
const b: any = new B();
b.f = "from b";
b.h = b.__defineGetter__;
a.copy(b, ks);
console.log(a.f, a.m0(1), b.m1(2), typeof a.h);
a.h(word("late"), b.m1);
console.log(a.late, a.m1(3), a.g);
a.h(word("m1"), a.m0);
console.log(a.m1, a.f);
for (const m of [a, b]) for (const p of JSON.parse('["f", "g"]')) console.log(p, m[p]);
class K { v = 3; read(): any { return this.v; } }
const k1: any = new K();
const k2: any = new K();
k1[define](word("v"), function (this: any) { return this === k1; });
console.log(k1.read(), k2.read());
