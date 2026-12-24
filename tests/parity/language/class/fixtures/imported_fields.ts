export class Dyn { a = 1; ["k" + 1] = "dyn"; b = 2; }
export class DynCtor { a = 1; ["k" + 1] = "dyn"; b: number; constructor(b: number) { this.b = b; } }
export class Root { r = 1; }
export const mixin = (B: any) => class extends B { m = 10; ["mk" + 1] = "M"; n = 11; };
export class Mixed extends mixin(Root) { own = 1; own2 = 2; }
export class MixedCtor extends mixin(Root) { own = 1; constructor() { super(); (this as any).late = 5; } }
export class Bare { a; b = 1; c: any; constructor() { this.c = Object.keys(this).join(); } }
export class Priv {
  a = 1; b: any = 2; #p = 3; c = 4;
  sum() { return this.a + this.b + this.#p + this.c; }
  bump() { this.a++; this.b += 2; this.#p++; this.c--; return this.#p; }
  static has(o: any) { return #p in o; }
}
export class Brand {
  a = 1.5; b: any = 2;
  #m(k: number) { return this.a * k; }
  get #g() { return this.b; }
  set #g(v: any) { this.b = v; }
  m(k: number) { return this.#m(k); }
  g(v: any) { this.#g = v; return this.#g; }
}
export class Tag { a = 1; b = 2; [Symbol.toStringTag] = "Tag"; c = 3; ab() { return this.a + this.b; } all() { return this.a + this.b + this.c; } }
export class Shadow { a = 1; ["a" + "b"] = () => "field"; ab() { return "method"; } }
