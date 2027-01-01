// The loop's own record keeps the Map while the body runs, also in a function
// whose frame is large enough to reach its locals through a base register.
function pairs(m: Map<number, string>): string[] {
  const out: string[] = [];
  for (const [k, v] of m) out.push(`${k}=${v}`);
  return out;
}

const m = new Map<number, string>();
m.set(1, "first");
m.set(2, "second");
console.log(pairs(m).join(","));
