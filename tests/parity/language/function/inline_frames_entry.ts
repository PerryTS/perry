// R-INLINE-FRAMES: one frame per call. A typed method's public symbol is a
// boxed entry that forwards to the body; inlined into the caller it is no
// frame of its own (it was listed beside the body's: Holder.put,Holder.put).
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
class Holder {
  vals: any[];
  constructor(v: any[]) {
    this.vals = v;
  }
  put(i: number, v: any): void {
    if (v === "boom") throw new Error("put " + i);
    this.vals[i] = v;
  }
  count(i: number, v: any): number {
    if (v === "boom") throw new Error("count " + i);
    return (i + this.vals.length) | 0;
  }
  rec(i: number, v: any): number {
    if (i === 0) {
      if (v === "boom") throw new Error("rec");
      return 0;
    }
    return (this.rec(i - 1, v) + 1) | 0;
  }
}
function run(): string {
  const b: any[] = [1, 2, 3];
  new Holder(b).put(1, "own");
  const c: any[] = [1, , 3];
  new Holder(c).put(1, "z");
  new Holder(c).put(4, { o: 7 });
  let thrown = "none";
  try {
    const d: any[] = [1, , 3];
    new Holder(d).put(2, "boom");
  } catch (e: any) {
    thrown = e.message + " " + names(e, 2);
  }
  return JSON.stringify(b) + " " + JSON.stringify(c) + " " + thrown;
}
function counted(): string {
  let s = 0;
  try {
    for (let i = 0; i < 3; i++) s += new Holder([1, 2, 3]).count(i, i === 2 ? "boom" : "x");
  } catch (e: any) {
    return s + " " + e.message + " " + names(e, 2);
  }
  return "none " + s;
}
// Real recursion is one frame per call: four calls, four frames.
function recursive(): string {
  try {
    return "none " + new Holder([1]).rec(3, "boom");
  } catch (e: any) {
    return e.message + " " + names(e, 5);
  }
}
console.log(run());
console.log(counted());
console.log(recursive());
console.log(new Holder([1]).count(1, "x"), new Holder([1]).rec(2, "x"));
