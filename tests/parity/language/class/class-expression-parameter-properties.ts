// The parameter properties of a class come before its fields (the order
// TypeScript emits), in a class expression as in a declaration.
class Decl {
  a = 1;
  r: number;
  constructor(public p: number, readonly q = 2) {
    this.r = 1;
  }
}
const Expr = class {
  a = 1;
  r: number;
  constructor(public p: number, readonly q = 2) {
    this.r = 1;
  }
};
const Kid = class extends Expr {
  t = 4;
  constructor(private w: number) {
    super(w);
    this.t = 5;
    this.a = 9;
  }
};
for (const o of [new Decl(1), new Expr(1), new Kid(3)]) {
  const forIn: string[] = [];
  for (const k in o) forIn.push(k);
  console.log(Object.keys(o).join(), forIn.join(), JSON.stringify(o));
}
