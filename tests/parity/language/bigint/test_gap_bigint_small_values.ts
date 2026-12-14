// BigInt operations around one 64-bit limb: every operation over pairs on both
// sides of the limb, sign and Number boundaries. Results print in full, so a
// wrong sign, limb or width shows as a different line.
const two = (n: bigint): bigint => 2n ** n;
const values: bigint[] = [0n];
for (const n of [0n, 31n, 32n, 53n, 63n, 64n, 127n]) {
  for (const d of [-1n, 0n, 1n]) values.push(two(n) + d, -(two(n) + d));
}

function text(f: () => unknown): string {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
}

// One digest per operation keeps the output short; the boundary rows print whole.
function digest(rows: string[]): string {
  let h = 7;
  for (const row of rows) for (let i = 0; i < row.length; i++) h = (h * 31 + row.charCodeAt(i)) | 0;
  return `${rows.length} ${h}`;
}

const binary: [string, (a: any, b: any) => unknown][] = [
  ["+", (a, b) => a + b],
  ["-", (a, b) => a - b],
  ["*", (a, b) => a * b],
  ["/", (a, b) => a / b],
  ["%", (a, b) => a % b],
  ["&", (a, b) => a & b],
  ["|", (a, b) => a | b],
  ["^", (a, b) => a ^ b],
  ["<", (a, b) => a < b],
  ["<=", (a, b) => a <= b],
  [">", (a, b) => a > b],
  [">=", (a, b) => a >= b],
  ["==", (a, b) => a == b],
  ["===", (a, b) => a === b],
];
for (const [name, op] of binary) {
  const rows: string[] = [];
  for (const a of values) for (const b of values) rows.push(`${a} ${name} ${b} = ${text(() => op(a, b))}`);
  console.log(name, digest(rows));
}

// The edges of i64, typed and printed.
const min: bigint = -(2n ** 63n);
const max: bigint = 2n ** 63n - 1n;
console.log(min / -1n, min % -1n, -min, ~min, ~max, min - 1n, max + 1n, min * min, max * min);
console.log(min < max, max < min, min < min - 1n, max > max + 1n, min === -(2n ** 63n), max === max + 1n);
console.log(-7n / 2n, -7n % 2n, 7n / -2n, 7n % -2n, 0n / -5n, -0n);
console.log(text(() => 1n / 0n), text(() => 0n % 0n), text(() => two(70n) / 0n));

// Shifts by small, negative, wide and impossible counts.
const counts: bigint[] = [0n, 1n, 31n, 62n, 63n, 64n, 65n, 127n, 128n, -1n, -63n, -64n, -65n, -200n, two(64n), -two(63n), -two(64n)];
for (const a of [0n, 1n, -1n, 5n, -5n, min, max, two(64n), -two(64n)]) {
  const rows: string[] = [];
  for (const c of counts) {
    rows.push(a !== 0n && c > 1000n ? "skip" : text(() => a << c));
    rows.push(a !== 0n && c < -1000n ? "skip" : text(() => a >> c));
  }
  console.log("shift", a, digest(rows), rows.slice(8, 12).join(" "));
}
console.log(text(() => 1n << two(64n)), text(() => -1n >> -two(64n)), text(() => (1n as any) >>> 0n));

// asIntN / asUintN.
for (const bits of [0, 1, 8, 31, 32, 53, 63, 64, 65, 128]) {
  const rows = values.map((v) => `${BigInt.asIntN(bits, v)},${BigInt.asUintN(bits, v)}`);
  console.log("asN", bits, digest(rows), BigInt.asIntN(bits, -129n), BigInt.asUintN(bits, -129n));
}

// Number -> BigInt -> Number.
const numbers = [0, -0, 1, -1, 2 ** 31, -(2 ** 31), 2 ** 53, 2 ** 53 + 2, 2 ** 63, -(2 ** 63), 2 ** 63 - 1024, -(2 ** 63) - 2048, 2 ** 64, 1e21, -1e21];
console.log(numbers.map((n) => BigInt(n)).join(" "));
console.log(values.map((v) => Number(v)).join(" "));
for (const bad of [1.5, -0.5, NaN, Infinity, -Infinity, undefined, null, "x", Symbol("s")]) {
  console.log(text(() => BigInt(bad as any)));
}

console.log(text(() => BigInt.asIntN(8, Symbol("q") as any)), text(() => BigInt(Symbol() as any)));

// toString in every radix, ToBoolean, inc/dec, unary minus and typeof.
for (const v of [0n, 1n, -1n, min, max, max + 1n]) {
  const rows: string[] = [];
  for (let radix = 2; radix <= 36; radix++) rows.push(v.toString(radix));
  console.log(String(v), v.toString(2), v.toString(16), v.toString(36), digest(rows), !!v, !v, v ? "t" : "f", typeof v, `${-v}`);
}
let up = max - 1n;
let down = min + 1n;
console.log(up++, up++, up++, up, ++up, down--, down--, down--, down, --down);
