// R-CLOSURE-SIG: a throwing closure stays a call; err.stack names the
// closure frames through a typed call.
function outer(limit: number): number {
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
  let total = 0;
  try {
    total = rc(10);
    total += rc(10);
  } catch (e: any) {
    const names = String(e.stack)
      .split("\n")
      .slice(1, 4)
      .map((l) => l.trim().split(" ")[1]);
    console.log(e.message, names.join(","));
    return total;
  }
  return -1;
}
console.log(outer(15));
