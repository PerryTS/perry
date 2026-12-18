// R-INLINE-FRAMES: three bodies inlined into one another, each entered
// through its typed clone, list one frame each.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function add(a: number, b: number, v: any): number {
  if (v === "boom") throw new Error("add " + a);
  return (a + b) | 0;
}
function mid(a: number, v: any): number {
  return (add(a, 1, v) + 1) | 0;
}
function outer(a: number, v: any): number {
  return (mid(a, v) + 1) | 0;
}
function nested(): string {
  let s = 0;
  try {
    for (let i = 0; i < 3; i++) s += outer(i, i === 2 ? "boom" : "x");
  } catch (e: any) {
    return s + " " + e.message + " " + names(e, 4);
  }
  return "none " + s;
}
class Chain {
  n: number;
  constructor(n: number) {
    this.n = n;
  }
  a(v: any): number {
    if (v === "boom") throw new Error("a " + this.n);
    return this.n | 0;
  }
  b(v: any): number {
    return (this.a(v) + 1) | 0;
  }
  c(v: any): number {
    return (this.b(v) + 1) | 0;
  }
}
function methods(): string {
  let s = 0;
  try {
    for (let i = 0; i < 3; i++) s += new Chain(i).c(i === 2 ? "boom" : "x");
  } catch (e: any) {
    return s + " " + e.message + " " + names(e, 4);
  }
  return "none " + s;
}
console.log(nested());
console.log(methods());
console.log(add(1, 2, "x"), mid(1, "x"), outer(1, "x"));
