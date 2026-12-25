// LITMETHOD: a class field holding closures, called on a nullable receiver.
class Box {
  a: number;
  f: (x: number) => number;
  constructor(a: number) { this.a = a; this.f = (x: number) => x + a; }
}
const pool: (Box | undefined)[] = [new Box(1), new Box(2), undefined];
let s = 0; const errs: string[] = [];
for (let i = 0; i < 7; i++) {
  const b = pool[i % 3];
  try { s += (b as any).f(i); } catch (e: any) { errs.push(e.constructor.name + ":" + e.message); }
}
console.log(s, errs.join("|"));
