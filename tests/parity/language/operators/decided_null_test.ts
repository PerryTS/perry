// R-DEAD-NULLTEST: a compare of a proven Number with null or undefined is
// decided, but the operand still runs for its effects.

function makeReader(bytes: number[]) {
  let pos = 0;
  let calls = 0;
  function readBit() {
    calls++;
    const b = bytes[pos % bytes.length] & 1;
    pos++;
    return b;
  }
  function count() {
    return calls;
  }
  return { readBit, count };
}

const r = makeReader([1, 0, 0, 1, 1, 1, 0]);
// In a loop test: the call runs on every iteration.
function decode(n: number) {
  let code = 0;
  let bit;
  let steps = 0;
  while ((bit = r.readBit()) !== null) {
    code = (code << 1) | bit;
    if (++steps === n) return code;
  }
  return -1;
}
let s = 0;
for (let i = 1; i < 20; i++) s = (s * 3 + decode(i)) | 0;
console.log("loop", s, r.count());

// `=== null` with an early exit, as in receive().
function receive(len: number) {
  let n = 0;
  while (len > 0) {
    const bit = r.readBit();
    if (bit === null) return;
    n = (n << 1) | bit;
    len--;
  }
  return n;
}
let q = 0;
for (let i = 0; i < 12; i++) q = (q * 5 + (receive(i) as number)) | 0;
console.log("receive", q, r.count());

// In a ternary, loose and strict, with the literal on either side.
let effects = 0;
function num(x: number) {
  effects++;
  return x * 2;
}
let acc: string[] = [];
for (let i = 0; i < 4; i++) {
  let v = 0;
  acc.push(String((v = num(i)) === null ? "n" : "v"));
  acc.push(String(undefined == (v = num(i) + 1) ? "u" : "d"));
  acc.push(String(null != num(v) ? "nn" : "x"));
  acc.push(String((v = i | 0) !== undefined));
}
console.log(acc.join(" "), effects);

// A var read before its first write is undefined: not decided.
function early(flag: boolean) {
  const out: boolean[] = [];
  for (let i = 0; i < 2; i++) {
    out.push(w === undefined);
    var w = i + 1;
    out.push(w === undefined);
  }
  return out.join(",") + (flag ? "!" : "");
}
console.log(early(true));

// A Number that may also be null stays a test.
function maybe(i: number): number | null {
  return i % 3 === 0 ? null : i;
}
let m = 0;
const seen: string[] = [];
for (let i = 0; i < 10; i++) {
  const x = maybe(i);
  seen.push(String(x));
  if (x !== null) m += x;
  else m += 100;
}
console.log("maybe", m, seen.join(","));
