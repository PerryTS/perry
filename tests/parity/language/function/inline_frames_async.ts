// R-INLINE-FRAMES: a throw in an async function before its first await,
// below a helper it calls, and in a method entered from one.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function check(n: number, v: any): number {
  if (v === "boom") throw new Error("check " + n);
  return (n + 1) | 0;
}
async function early(n: number, v: any): Promise<number> {
  if (v === "boom") throw new Error("early " + n);
  return n;
}
async function viaHelper(n: number, v: any): Promise<number> {
  return check(n, v);
}
class Job {
  n: number;
  constructor(n: number) {
    this.n = n;
  }
  step(v: any): number {
    if (v === "boom") throw new Error("step " + this.n);
    return this.n | 0;
  }
  async run(v: any): Promise<number> {
    return (this.step(v) + 1) | 0;
  }
}
async function main(): Promise<void> {
  console.log(await early(1, "x"), await viaHelper(1, "x"), await new Job(1).run("x"));
  try {
    await early(2, "boom");
  } catch (e: any) {
    console.log(e.message, names(e, 1));
  }
  try {
    await viaHelper(3, "boom");
  } catch (e: any) {
    console.log(e.message, names(e, 2));
  }
  try {
    await new Job(4).run("boom");
  } catch (e: any) {
    console.log(e.message, names(e, 2));
  }
}
main();
