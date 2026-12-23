// R-INLINE-FRAMES: two different small functions with the same throw text,
// both inlined into one caller on its cold path, keep their own frames; the
// same function inlined twice names itself at both sites.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function chkA(x: number): number {
  if (x > 1000) throw new Error("bad value");
  return x + 1;
}
function chkB(x: number): number {
  if (x < -1000) throw new Error("bad value");
  return x - 1;
}
function both(x: number): number {
  return chkA(x) + chkB(x);
}
function twice(x: number): number {
  return chkA(x) * chkA(x + 1);
}
function run(): string {
  const out: string[] = [];
  let s = 0;
  for (let i = 0; i < 100; i++) s += both(i) + twice(i);
  out.push(String(s));
  for (const v of [5000, -5000]) {
    try {
      both(v);
    } catch (e: any) {
      out.push(e.message + ":" + names(e, 2));
    }
  }
  for (const v of [1000, 1001]) {
    try {
      twice(v);
    } catch (e: any) {
      out.push("twice" + v + ":" + names(e, 2));
    }
  }
  return out.join(" ");
}
console.log(run());
