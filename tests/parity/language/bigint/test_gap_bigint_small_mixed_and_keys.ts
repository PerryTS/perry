// Small BigInts beside other types: mixed comparison, the TypeErrors, boxed
// operands, Map/Set identity, 64-bit typed arrays and collection during a loop.
function text(f: () => unknown): string {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
}

const bigs: any[] = [0n, 1n, -1n, 2n ** 53n, 2n ** 53n + 1n, 2n ** 63n - 1n, 2n ** 63n, -(2n ** 63n), -(2n ** 63n) - 1n, 2n ** 64n, -(2n ** 200n)];
const others: any[] = [0, -0, 0.5, -0.5, 1, 1.5, -1, -1.5, 2 ** 53, 2 ** 63, 2 ** 63 - 1024, -(2 ** 63), -(2 ** 63) - 2048, 2 ** 64, 1e300, -1e300, NaN, Infinity, -Infinity,
  "1", "-1", "9223372036854775807", "x", "", true, false, null, undefined];
for (const b of bigs) {
  let row = "";
  for (const o of others) {
    row += [b < o, b <= o, b > o, b >= o, b == o, b === o, o < b, o > b, o == b, b != o].map((x) => (x ? 1 : 0)).join("") + " ";
  }
  console.log(b, row);
}

const ops: [string, (a: any, b: any) => unknown][] = [
  ["+", (a, b) => a + b], ["-", (a, b) => a - b], ["*", (a, b) => a * b], ["/", (a, b) => a / b], ["%", (a, b) => a % b],
  ["**", (a, b) => a ** b], ["&", (a, b) => a & b], ["|", (a, b) => a | b], ["^", (a, b) => a ^ b], ["<<", (a, b) => a << b],
  [">>", (a, b) => a >> b], [">>>", (a, b) => a >>> b],
];
for (const [name, op] of ops) {
  console.log(name, [[6n, 2], [6, 2n], [6n, "2"], [6n, null], [6n, undefined], [6n, true], [Object(6n), 2n], [6n, { valueOf: () => 2n }], [6n, { valueOf: () => 2 }]]
    .map(([a, b]) => text(() => op(a, b))).join(" | "));
}
console.log(text(() => +(1n as any)), text(() => Math.max(1n as any)), text(() => -(1n as any)), text(() => ~(1n as any)));
console.log([3n, 1, -(2n ** 70n), 2.5, 2n ** 64n, -4n].sort((a: any, b: any) => (a < b ? -1 : a > b ? 1 : 0)).join(" "));

// Equal values reached by different routes are one key: computed, parsed,
// narrowed from a wide value, and read back from a typed array.
const routes = (n: number): bigint[] => [
  BigInt(n), BigInt(String(n)), BigInt(n) + 2n ** 100n - 2n ** 100n, BigInt(n) * 3n / 3n, -(-BigInt(n)), ~~BigInt(n),
  (BigInt(n) << 70n) >> 70n, BigInt.asIntN(64, BigInt(n)), new BigInt64Array([BigInt(n)])[0],
];
const map = new Map<any, number>();
const set = new Set<any>();
for (const n of [0, 1, -1, 4294967296, -9007199254740991]) {
  for (const key of routes(n)) {
    map.set(key, (map.get(key) ?? 0) + 1);
    set.add(key);
  }
  map.set(n, -1);
}
console.log(map.size, set.size, [...map].map(([k, v]) => `${typeof k}:${k}=${v}`).join(" "));
console.log(set.has(2n ** 32n), set.has(4294967296), set.has(1n), set.has(2n), map.get(-(2n ** 53n) + 1n));

const signed = new BigInt64Array(6);
const unsigned = new BigUint64Array(signed.buffer);
[2n ** 63n - 1n, 2n ** 63n, -1n, 2n ** 64n + 5n, -(2n ** 63n) - 1n, 42n].forEach((v, i) => (signed[i] = v));
console.log(signed.join(" "), unsigned.join(" "));
signed[5]++;
unsigned[2] += 2n;
console.log(signed.join(" "), text(() => (signed[0] = 1 as any)));

// Operands and results stay alive and exact while the loop collects.
const kept: bigint[] = [];
let sum = 0n;
let mix = 0x9e3779b97f4a7c15n;
for (let i = 0; i < 200000; i++) {
  const n = BigInt(i);
  sum += n * n - (n >> 1n);
  mix = BigInt.asIntN(64, (mix ^ n) * 1099511628211n);
  if (i % 5000 === 0) kept.push(sum, -mix, n << 40n);
}
console.log(sum, mix, kept.length, kept.reduce((a, b) => a + b, 0n), kept.slice(-3).join(" "));
