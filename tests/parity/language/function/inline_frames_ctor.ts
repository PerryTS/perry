// R-INLINE-FRAMES: a throw in a constructor and in a method the
// constructor calls.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
class Point {
  x: number;
  constructor(x: number) {
    if (x < 0) throw new Error("negative " + x);
    this.x = x;
  }
}
class Checked {
  x: number;
  constructor(x: number) {
    this.x = 0;
    this.set(x);
  }
  set(x: number): void {
    if (x < 0) throw new Error("set " + x);
    this.x = x;
  }
}
function make(): string {
  let s = 0;
  try {
    for (let i = 2; i >= -1; i--) s += new Point(i).x;
  } catch (e: any) {
    return s + " " + e.message + " " + names(e, 2);
  }
  return "none " + s;
}
function makeChecked(): string {
  let s = 0;
  try {
    for (let i = 2; i >= -1; i--) s += new Checked(i).x;
  } catch (e: any) {
    return s + " " + e.message + " " + names(e, 3);
  }
  return "none " + s;
}
console.log(make());
console.log(makeChecked());
