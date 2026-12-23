// `C.m(args)` reads `C.m` before the arguments, so a getter's writes are seen
// by them. Every value the arguments read (a field, an array length, an
// element, a captured variable) was known before the call and is changed by
// the getter: nothing learned before the read may be carried past it.
class Point {
  x = 1;
  y = 2;
  tag = "p";
}
const p = new Point();
let list: number[] = [1, 2, 3];
let count = 0;
let mode: string | number = "start";

class C {
  static m(...xs: unknown[]): string {
    return "declared " + xs.join(",");
  }
}
class D {
  static m(...xs: unknown[]): string {
    return "D " + xs.join(",");
  }
}

function round(i: number): string {
  p.x = i;
  list = [i, i + 1, i + 2];
  count = i;
  mode = "round";
  const before = p.x + list.length + count;
  const r = C.m(p.x, list.length, list[0], count, mode, p.x + p.y);
  return before + " | " + r + " | " + (p.x + list.length + count) + " " + mode;
}

console.log(round(1));
Object.defineProperty(C, "m", {
  configurable: true,
  get() {
    p.x += 100;
    p.y = p.x * 2;
    list.push(9);
    list[0] = -1;
    count++;
    mode = count;
    return (...xs: unknown[]) => "getter " + xs.join(",");
  },
});
for (let i = 2; i < 6; i++) console.log(round(i));

// The getter allocates enough to move what the call already holds.
Object.defineProperty(D, "m", {
  configurable: true,
  get() {
    let keep: unknown[] = [];
    for (let i = 0; i < 60000; i++) {
      const o = { i, s: "s" + i };
      if (i % 5000 === 0) keep.push(o);
    }
    const n = keep.length;
    p.tag = "after " + n;
    return function (this: unknown, ...xs: unknown[]) {
      return n + " " + xs.join(",") + " " + (this === D);
    };
  },
});
function moving(q: Point, C2: any): string {
  const local = { v: q.tag + "!" };
  return D.m(q.tag, local.v, { toString: () => local.v }) + " / " + C2.m(q.tag, local.v);
}
for (let i = 0; i < 3; i++) {
  p.tag = "t" + i;
  console.log(moving(p, D));
}
