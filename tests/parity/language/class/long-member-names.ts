// Class members whose names are longer than 64 bytes, read by names made at run time.
const late = (s: string): string => Array.from(s).reverse().reverse().join("");
class Base {
  aFieldOfTheInstance_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456 = 1;
  aMethodOfTheClass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012345678(): string { return "method"; }
  get anAccessorOfTheClass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012345(): string { return "getter"; }
  static aStaticMember_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_ab = "static";
}
class Sub extends Base { aFieldOfTheSubclass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijk = 5; }
const names = ["aFieldOfTheInstance_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456", "aMethodOfTheClass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012345678", "anAccessorOfTheClass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012345", "aStaticMember_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_ab", "aFieldOfTheSubclass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijk"];
const show = (what: string, o: any): void => {
  for (const n of names) {
    const v = o[late(n)];
    console.log(what, n.slice(0, 20), typeof v === "function" ? v.call(o) : v, late(n) in o, Object.hasOwn(o, late(n)), Reflect.get(o, late(n)) === o[n]);
  }
};
show("base", new Base()); show("sub", new Sub()); show("Base", Base); show("Sub", Sub); show("prototype", Base.prototype);
const s: any = new Sub(); s[late("aFieldOfTheInstance_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456")] = "stored";
console.log(s.aFieldOfTheInstance_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456, Object.keys(s).length);
(Base.prototype as any)[late("aFieldOfTheSubclass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijkx")] = "late"; console.log(s["aFieldOfTheSubclass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijkx"], s.aMethodOfTheClass_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012345678());
