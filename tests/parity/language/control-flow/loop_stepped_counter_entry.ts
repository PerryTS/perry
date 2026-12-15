// A local stepped by `++` inside a counted loop (`buf[p++] = ...`): every
// entry value of `p` must give node's result, whatever its representation.
function fill(buf: Uint8Array, p: any, data: Uint8Array, prev: Uint8Array): any {
  const len = data.length;
  for (let i = 0; i < len; i++) buf[p++] = data[i] - prev[i];
  return p;
}

function twice(out: number[], p: any, n: number): any {
  for (let i = 0; i < n; i++) {
    out.push(p++);
    if (i % 3 === 0) out.push(p++);
  }
  return p;
}

function nested(p: any, n: number): any {
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < 3; j++) p++;
  }
  return p;
}

function early(p: any, n: number): any {
  for (let i = 0; i < n; i++) {
    p++;
    if (i === 5) return p;
    if (i === 2) continue;
  }
  return p;
}

function broken(p: any, n: number): any {
  for (let i = 0; i < n; i++) {
    if (p >= 2147483647) break;
    p++;
  }
  return p;
}

function captured(p: any, n: number): any {
  const read = () => p;
  let s = 0;
  for (let i = 0; i < n; i++) {
    p++;
    s += read();
  }
  return [p, s];
}

const data = new Uint8Array([5, 1, 200, 0, 255, 7, 9, 3]);
const prev = new Uint8Array([1, 2, 100, 1, 0, 8, 9, 250]);
const starts: any[] = [0, 3, 0.5, -0, NaN, "2", "x", null, undefined, true, 7n === 7n ? 2 : 0,
  2147483640, 2147483647, -2147483648, -5, 9007199254740990, 9007199254740992, 1e300, -Infinity];
for (const s of starts) {
  const buf = new Uint8Array(12);
  let r: any;
  try {
    r = fill(buf, s, data, prev);
  } catch (e) {
    r = "threw " + (e as Error).name;
  }
  console.log("fill", String(s), Object.is(r, -0) ? "-0" : String(r), buf.join(","));
}
for (const s of [0, 0.25, 2147483645, 2147483646, "1", -0]) {
  const out: number[] = [];
  const r = twice(out, s, 7);
  console.log("twice", String(s), String(r), out.map(String).join(","));
}
for (const s of [0, 2147483640, 2147483647, 1.5]) {
  console.log("nested", String(s), String(nested(s, 4)));
  console.log("early", String(s), String(early(s, 10)), String(early(s, 3)));
  console.log("broken", String(s), String(broken(s, 20)));
  console.log("captured", String(s), String(captured(s, 3)));
}
// Large trip counts near the int32 edge: the headroom test must refuse.
const big = new Uint8Array(16);
const d16 = new Uint8Array(16).fill(3);
const z16 = new Uint8Array(16);
console.log("edge", String(fill(big, 2147483647 - 16, d16, z16)), String(fill(big, 2147483647 - 15, d16, z16)));
console.log("edge2", String(fill(big, 2147483647 - 8, d16, z16)), big.join(","));
