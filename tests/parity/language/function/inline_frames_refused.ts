// R-INLINE-FRAMES: calls that are not inlined (arity mismatch, a reassigned
// binding, recursion, async) behave as before.
function f5(): string {
  const out: string[] = [];
  function one(a: number): number {
    if (a < 0) throw new Error("neg");
    return a * 2;
  }
  out.push(String((one as any)(1, 2)));
  let g = (x: number): number => {
    if (x < 0) throw new Error("g");
    return x + 1;
  };
  out.push(String(g(1)));
  g = (x: number): number => x - 1;
  out.push(String(g(1)));
  function rec(n: number): number {
    if (n < 0) throw new Error("r");
    return n === 0 ? 0 : 1 + rec(n - 1);
  }
  out.push(String(rec(10)));
  return out.join(",");
}
console.log(f5());
async function af(x: number): Promise<number> {
  if (x < 0) throw new Error("a");
  return x;
}
af(3).then((v) => console.log("async", v));
