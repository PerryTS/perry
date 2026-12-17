// R-INLINE-PAYS: a small body that may throw, called in a hot loop, is
// inlined (the copy pays); err.stack still names its frame.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function step(v: number): number {
  if (v === 777) throw new TypeError("bad " + v);
  return (v * 3) & 1023;
}
function sum(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + step(i)) | 0;
  return s;
}
function run(n: number): string {
  try {
    return String(sum(n));
  } catch (e: any) {
    return e.message + " " + names(e, 3);
  }
}
console.log(run(500));
console.log(run(1000));
// The readBit shape: a closure over its position, called per bit.
function reader(bytes: number[]): () => number {
  let pos = 0;
  let bits = 0;
  let data = 0;
  return function bit(): number {
    if (bits > 0) {
      bits--;
      return (data >> bits) & 1;
    }
    if (pos >= bytes.length) throw new RangeError("eof at " + pos);
    data = bytes[pos++];
    bits = 7;
    return data >>> 7;
  };
}
function decode(bytes: number[]): string {
  const bit = reader(bytes);
  let ones = 0;
  try {
    while (true) ones += bit();
  } catch (e: any) {
    return ones + " " + e.message + " " + names(e, 2);
  }
}
console.log(decode([255, 1, 128, 7]));
