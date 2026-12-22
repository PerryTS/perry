// R-INLINE-FRAMES: a typed call site enters the body's clone directly, a
// value call enters it through the public entry: one frame either way.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function scale(a: number, k: number, v: any): number {
  if (v === "boom") throw new Error("scale " + a);
  return (a * k) | 0;
}
function direct(): string {
  let s = 0;
  try {
    for (let i = 0; i < 3; i++) s += scale(i, 3, i === 2 ? "boom" : "x");
  } catch (e: any) {
    return s + " " + e.message + " " + names(e, 2);
  }
  return "none " + s;
}
function byValue(fs: any[]): string {
  let s = 0;
  try {
    for (const f of fs) s += f(1, 2, "x");
    for (const f of fs) s += f(1, 2, "boom");
  } catch (e: any) {
    return s + " " + e.message + " " + names(e, 2);
  }
  return "none " + s;
}
class Box {
  v: number;
  constructor(v: number) {
    this.v = v;
  }
  get(k: number, t: any): number {
    if (t === "boom") throw new Error("get " + k);
    return (this.v + k) | 0;
  }
}
function byName(o: any): string {
  try {
    return "none " + o.get(1, "x") + o.get(2, "boom");
  } catch (e: any) {
    return e.message + " " + names(e, 2);
  }
}
console.log(direct());
console.log(byValue([scale]));
console.log(byName(new Box(4)));
