// R-INLINE-FRAMES: new Error().stack and Error.captureStackTrace inside an
// inlined body list the same frames as without inlining.
function frameNames(s: string, n: number): string {
  return s
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function outer2(): string {
  const out: string[] = [];
  function probe(tag: string): void {
    const s = new Error(tag).stack;
    out.push(tag + ":" + frameNames(String(s), 3));
    const o: any = {};
    Error.captureStackTrace(o);
    out.push("cap:" + frameNames(String(o.stack), 3));
  }
  function mid(tag: string): void {
    probe(tag);
  }
  mid("a");
  mid("b");
  return out.join(" ");
}
console.log(outer2());
function leafProbe(): number {
  return String(new Error("x").stack).split("\n").length;
}
function callsLeaf(): number {
  return leafProbe() + leafProbe();
}
console.log(callsLeaf() > 2);
