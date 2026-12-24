// The value a local enters an indexed loop with, where the loop would hold it
// as an integer: numbers no int32 or uint32 is, on every way a loop can leave
// the local as it was.
const starts: number[] = [
  0, -0, 1, -1, 7, 2147483647, 2147483648, -2147483648, -2147483649, 4294967295, 4294967296,
  4294967301, 1099511627781, 9007199254740991, 9007199254740992, -9007199254740991, 0.5, -3.25,
  1e300, Infinity, -Infinity, NaN,
];
const bytes = new Uint8Array(32);
const words = new Uint32Array(32);
const floats = new Float64Array(24);
for (let i = 0; i < 32; i++) {
  bytes[i] = (i * 37) % 251;
  words[i] = i % 5 === 0 ? 4294967295 - i : i * 3;
}
for (let i = 0; i < starts.length; i++) floats[i] = starts[i];
function str(v: unknown): string {
  return Object.is(v, -0) ? "-0" : String(v);
}
let outer = 0;

// One arm writes, the other does not; int32 and uint32 values.
function oneArm(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = from;
  for (let j = 0; j < n; j++) if (b[j] > limit) h = h ^ b[j];
  return h;
}
function oneArmUnsigned(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = from;
  for (let j = 0; j < n; j++) if (b[j] > limit) h = (h + b[j]) >>> 0;
  return h;
}
function oneArmOr(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = from;
  let g = from;
  for (let j = 0; j < n; j++) {
    if (b[j] > limit) h = (g + 1) | 0;
    else g = b[j] & 15;
  }
  return h === g ? h : h * 3 + g;
}
// `break` in front of the write, `continue` around it.
function breaks(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = from;
  for (let j = 0; j < n; j++) {
    if (b[j] <= limit) break;
    h = (h * 2 + b[j]) | 0;
  }
  return h;
}
function continues(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = from;
  for (let j = 0; j < n; j++) {
    if (b[j] <= limit) continue;
    h = b[j] ^ j;
  }
  return h;
}
// The write is in a nested loop that may run no turn.
function nested(b: Uint8Array, n: number, from: number, inner: number): number {
  let h = from;
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < inner; j++) h = h ^ (b[j] + i);
  }
  return h;
}
function nestedCarried(b: Uint8Array, n: number, from: number, limit: number): number {
  let at = from;
  let sum = 0;
  for (let i = 0; i < n; i++) {
    let own = at;
    for (let j = 0; j < 8; j++) if (b[i + j] > limit) own = (own & 255) + 1;
    at = own;
    sum += own;
  }
  return sum === at ? at : sum;
}
// Whole numbers by their expression, not by a test.
function floored(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = Math.floor(from);
  for (let j = 0; j < n; j++) if (b[j] > limit) h = h & b[j];
  return h;
}
// From an element, from a missed element, from outside the function.
function fromElement(b: Uint8Array, n: number, at: number, limit: number): unknown {
  let h = floats[at];
  for (let j = 0; j < n; j++) if (b[j] > limit) h = b[j] | 1;
  return h;
}
function fromWord(b: Uint8Array, n: number, at: number, limit: number): unknown {
  let h = words[at];
  for (let j = 0; j < n; j++) if (b[j] > limit) h = h ^ b[j];
  return h;
}
function fromOutside(b: Uint8Array, n: number, limit: number): number {
  for (let j = 0; j < n; j++) if (b[j] > limit) outer = outer ^ b[j];
  return outer;
}
// The parameter itself is the carried local.
function parameter(b: Uint8Array, n: number, h: number, limit: number): number {
  for (let j = 0; j < n; j++) if (b[j] > limit) h = h | b[j];
  return h;
}
// A counter's start, a bound and a part of an index.
function counts(b: Uint8Array, from: number, to: number): string {
  let last = from;
  let turns = 0;
  for (let k = from; k < to; k++) {
    last = k;
    turns += b[k];
    if (k > 40) break;
  }
  return str(last) + "/" + turns;
}
function offsets(w: Uint32Array, from: number, n: number): string {
  let s = 0;
  let miss = 0;
  for (let k = 0; k < n; k++) {
    const v = w[from + k];
    if (v === undefined) miss++;
    else s += v;
  }
  return s + "/" + miss;
}
// The ends of a search.
function search(w: Uint32Array, lo: number, hi: number, x: number): string {
  let turns = 0;
  while (lo < hi) {
    turns++;
    const m = (lo + hi) >>> 1;
    if (w[m] < x) lo = m + 1;
    else hi = m;
  }
  return str(lo) + "/" + str(hi) + "/" + turns;
}
function plainSearch(w: Uint32Array, lo: number, hi: number, x: number): string {
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (w[m] < x) lo = m + 1;
    else hi = m;
  }
  return str(lo) + "/" + str(hi);
}
// Two that change places, and one declared in the loop.
function places(b: Uint8Array, n: number, from: number, limit: number): string {
  let x = from;
  let y = 3;
  for (let j = 0; j < n; j++) {
    let t = y;
    if (b[j] > limit) {
      t = x ^ 1;
      y = t;
    }
    if (t > 250) x = b[j] & 7;
  }
  return str(x) + "/" + str(y);
}
function whiles(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = from;
  let j = 0;
  while (j < n) {
    if (b[j] > limit) h = h ^ j;
    j++;
  }
  return h;
}
function doWhiles(b: Uint8Array, n: number, from: number, limit: number): number {
  let h = from;
  let j = 0;
  do {
    if (b[j] > limit) h = h ^ j;
    j++;
  } while (j < n);
  return h;
}

for (let round = 0; round < 2; round++) {
  for (let i = 0; i < starts.length; i++) {
    const v = starts[i];
    const line: string[] = [str(v)];
    for (const [n, limit] of [[0, 0], [32, 255], [32, 0], [32, 200], [1, 0]]) {
      line.push(
        str(oneArm(bytes, n, v, limit)), str(oneArmUnsigned(bytes, n, v, limit)),
        str(oneArmOr(bytes, n, v, limit)), str(breaks(bytes, n, v, limit)),
        str(continues(bytes, n, v, limit)), str(nested(bytes, n & 3, v, limit === 255 ? 0 : 5)),
        str(nestedCarried(bytes, n >> 2, v, limit)), str(floored(bytes, n, v, limit)),
        str(fromElement(bytes, n, i, limit)), str(fromElement(bytes, n, i + 22, limit)),
        str(fromWord(bytes, n, i, limit)), str(fromWord(bytes, n, i + 22, limit)),
        str(parameter(bytes, n, v, limit)), places(bytes, n, v, limit),
        str(whiles(bytes, n, v, limit)), str(doWhiles(bytes, n, v, limit)),
      );
      outer = v;
      line.push(str(fromOutside(bytes, n, limit)));
    }
    console.log(line.join(" "));
    // Loops that end: not every start does.
    console.log(" ", counts(bytes, v, v > -9 && v < 12 ? 12 : v + 3), offsets(words, v, 6));
    if (Math.abs(v) < 1e9) {
      console.log(" ", search(words, v, 32, 50), search(words, 0, v, 50), search(words, v, v, 1));
      console.log(" ", plainSearch(words, Math.max(v, 0), 32, 50), plainSearch(words, 5, v, 50));
    }
  }
}
