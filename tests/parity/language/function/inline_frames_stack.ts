// R-INLINE-FRAMES: err.stack through inlined bodies that may throw names
// every inlined frame, innermost first, as without inlining.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function outer(limit: number): string {
  let c = limit;
  function rb(): number {
    if (c <= 0) throw new Error("empty");
    c--;
    return c & 1;
  }
  function rc(n: number): number {
    let s = 0;
    for (let i = 0; i < n; i++) s += rb();
    return s;
  }
  function ext(n: number): number {
    return rc(n) * 2;
  }
  let total = 0;
  for (let k = 0; k < 3; k++) total += ext(4);
  try {
    total += ext(100);
  } catch (e: any) {
    return e.message + " " + names(e, 4) + " " + total;
  }
  return "none";
}
console.log(outer(20));
// The throw in the hot body itself (no cold arm).
function hot(x: number): number {
  if (x > 3) throw new RangeError("big " + x);
  return x + 1;
}
function useHot(n: number): number {
  let s = 0;
  for (let i = 0; i <= n; i++) s += hot(i);
  return s;
}
function top(): string {
  try {
    return String(useHot(10));
  } catch (e: any) {
    return e.message + " " + names(e, 3);
  }
}
console.log(top());
