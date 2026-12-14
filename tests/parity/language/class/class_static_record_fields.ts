// field order, static blocks, computed keys, symbol keys, class expressions in loops
let k = "dyn";
let n = 0;
class F {
  z = 1;
  a = 2;
  [k] = 3;
  ["lit" + (++n)] = 4;
  static s1 = 10;
  static { (F as any).s2 = (F as any).s1 + 1; }
  [Symbol.iterator]() { return [1, 2][Symbol.iterator](); }
  [k + "M"](x, y) { return x; }
  static [Symbol.for("sf")] = 7;
}
const f = new F() as any;
console.log(Object.keys(f).join(","), n, (F as any).s2, [...f].join(","), f.dynM.length);
console.log(Object.getOwnPropertyNames(F.prototype).join(","), (F as any)[Symbol.for("sf")]);
const made: any[] = [];
for (let i = 0; i < 3; i++) {
  const K = class { v = i; m(a) { return a + i; } get g() { return i; } static t = i; };
  made.push(K);
}
console.log(made.map(K => new K().v + new K().m(10) + new K().g + K.t).join(","), made[0] === made[1], made[1].prototype.m.length, made[2].length);
console.log(Object.getOwnPropertyNames(made[2].prototype).join(","));
