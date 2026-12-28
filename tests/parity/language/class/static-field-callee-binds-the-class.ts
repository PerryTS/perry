// `A.fn(...)` with `fn` a declared static field calls it with `this` = A (ECMA-262 13.3.6.1).
class F1 { static tag = "F1"; static fn = function (this: any, x: any) { return this.tag + ":" + x; }; static arrow = (x: any) => "a" + x; }
const r: any = F1.fn(3);
console.log(r, typeof r, r || "falsy");
const r2: any = F1.arrow(2);
console.log(r2, r2 || "falsy");
class A { static tag = "A";
  static f1 = function (this: any) { if (this === undefined) return "U"; return "D"; };
  static f2 = function (this: any) { return typeof this; };
  static f3 = function (this: any) { return this ? "T" : "F"; };
  static f4 = function (this: any) { return this == null ? "nullish" : "obj"; };
  static f5 = function (this: any) { return this?.tag ?? "none"; };
  static f6 = function (this: any) { try { return this.tag.length; } catch (e) { return "threw"; } };
  static f7 = function (this: any) { return Object.keys(this).join(",").length > 0; };
}
console.log(A.f1(), A.f2(), A.f3(), A.f4(), A.f5(), A.f6(), A.f7());
function part2() {
  class A { static tag = "A"; static fn = function (this: any) { return this.tag; }; } const r: any = (A as any)["fn"](); console.log(r);
}
part2();
function part3() {
  class A { static tag = "A"; static fn = function (this: any) { return this.tag; }; } const f = () => A.fn(); const r: any = f(); console.log(r);
}
part3();
function part4() {
  class A { tag = "a"; fn = function (this: any) { return this.tag; }; } const r: any = new A().fn(); console.log(r);
}
part4();
function part5() {
  class A { static tag = "A"; static fn: any = null; } A.fn = function (this: any) { return this.tag; }; const r: any = A.fn(); console.log(r);
}
part5();
function part6() {
  function mk() { return function (this: any) { return this.tag; }; } class A { static tag = "A"; static fn = mk(); } const r: any = A.fn(); console.log(r);
}
part6();
function part7() {
  class A { static tag = "A"; static o = { fn: function (this: any) { return this.tag; }, tag: "o" }; } const r: any = A.o.fn(); console.log(r);
}
part7();
function part8() {
  class A { static tag = "A"; static fn = function (this: any) { return this.tag; }; } class B extends A { static tag = "B"; } const r: any = B.fn(); console.log(r);
}
part8();
function part9() {
  class A { static tag = "A"; static fn = function (this: any) { return this; }; } const r: any = A.fn(); console.log(r === A, typeof r);
}
part9();
function part10() {
  class F1 { static tag = "F1"; static n = 4;
    static fn = function (this: any): string { const t: string = this.tag; return t + "!"; };
    static num = function (this: any): number { const k: number = this.n; return k + 1; };
    static ty = function (this: any): string { if (typeof this.tag === "string") return "str"; return "not str"; };
    static un = function (this: any): string { if (typeof this.tag === "undefined") return "undef"; return "def"; };
    static self = function (this: any): boolean { return this === F1; };
  }
  console.log(F1.fn(), F1.num(), F1.ty(), F1.un(), F1.self());
  const s: string = F1.fn(); console.log(s.length, s + "?"); const n: number = F1.num(); console.log(n + 1, n * 2);
  if (typeof F1.fn() === "string") console.log("str"); else console.log("not str");
}
part10();
