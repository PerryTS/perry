// A class function object's own length, name and prototype, for every way a
// class is written: declarations, anonymous and named class expressions, a
// class made by a factory (evaluated twice), a block-scoped class that
// shadows an outer one, a derived class with an implicit constructor, and a
// class with default and rest constructor parameters.

function row(label: string, C: any): void {
  const keys = ["length", "name", "prototype"];
  const bits = keys
    .map((k) => {
      const own = Object.prototype.hasOwnProperty.call(C, k) ? "1" : "0";
      const has = k in C ? "1" : "0";
      const hasOwn = Object.hasOwn(C, k) ? "1" : "0";
      return own + has + hasOwn;
    })
    .join(" ");
  console.log(label, bits, C.length, JSON.stringify(C.name), Object.getOwnPropertyNames(C).join(","));
}

class Decl {
  constructor(a: number, b: number) {}
}
class Empty {}
class Derived extends Decl {}
class Defaults {
  constructor(a: number, b = 2, ...rest: number[]) {}
}
const Anon = class {};
const Named = class Inner {
  constructor(x: number) {}
};
function make(): any {
  return class {
    constructor(p: number, q: number, r: number) {}
    static tag = 1;
  };
}
function makeNamed(): any {
  return class Made extends Decl {};
}
const M1 = make();
const M2 = make();
const N1 = makeNamed();
const N2 = makeNamed();
let Shadowed: any;
{
  class Decl {
    constructor(only: number) {}
  }
  Shadowed = Decl;
}
const list: any[] = [new (class {})().constructor];

row("Decl", Decl);
row("Empty", Empty);
row("Derived", Derived);
row("Defaults", Defaults);
row("Anon", Anon);
row("Named", Named);
row("M1", M1);
row("M2", M2);
row("N1", N1);
row("N2", N2);
row("Shadowed", Shadowed);
row("inline", list[0]);
console.log("M1 !== M2", M1 !== M2, "N1 !== N2", N1 !== N2);

// The same questions in a loop, so the presence sites run warm.
let count = 0;
const all = [Decl, Empty, Derived, Defaults, Anon, Named, M1, M2, N1, N2, Shadowed, list[0]];
for (let i = 0; i < 2000; i++) {
  const C = all[i % all.length];
  if (Object.prototype.hasOwnProperty.call(C, "length")) count++;
  if ("prototype" in C) count++;
  if (Object.hasOwn(C, "name")) count++;
  if (Object.hasOwn(C, "missing")) count += 100;
}
console.log("loop", count);
