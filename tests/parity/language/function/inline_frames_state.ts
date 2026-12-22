// R-INLINE-FRAMES: an inlined body that may throw writes captured state the
// caller reads; the same closure called through the dispatcher shares it;
// its name, length and source text are unchanged.
function f4(n: number): string {
  let bits = 0;
  let count = 0;
  function readBit(): number {
    if (count > 1e9) throw new Error("marker");
    count++;
    bits = (bits * 2 + (count & 1)) % 1024;
    return bits & 1;
  }
  let s = 0;
  for (let i = 0; i < n; i++) s += readBit();
  const fns: Array<() => number> = [readBit];
  s += fns[0]();
  return [s, bits, count, readBit.name, readBit.length, String(readBit).length > 0].join(",");
}
console.log(f4(1000));
