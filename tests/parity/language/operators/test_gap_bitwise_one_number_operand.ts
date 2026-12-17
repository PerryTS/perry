// A bitwise operator with one Number operand and one operand of unknown type:
// the result is an int32 whatever the other operand is, a BigInt beside the
// Number throws, and a conversion runs once, in order.
const log: string[] = [];

function show(v: unknown): string {
  if (typeof v === "bigint") return `${v}n`;
  if (Object.is(v, -0)) return "-0";
  return `${typeof v}:${String(v)}`;
}

function attempt(f: () => unknown): string {
  try {
    return show(f());
  } catch (e) {
    return `${(e as Error).name}: ${(e as Error).message}`;
  }
}

const opaque = (v: any): any => (globalThis as any).__never ?? v;

const unknowns: [string, () => any][] = [
  ["bigint", () => 5n],
  ["boxed bigint", () => Object(7n)],
  ["valueOf", () => ({ valueOf() { log.push("valueOf"); return 77.9; } })],
  ["valueOf bigint", () => ({ valueOf() { log.push("valueOf"); return 9n; } })],
  ["valueOf throws", () => ({ valueOf() { log.push("valueOf"); throw new RangeError("no"); } })],
  ["toString", () => ({ toString() { log.push("toString"); return "0x1f"; } })],
  ["toPrimitive", () => ({ [Symbol.toPrimitive](hint: string) { log.push(hint); return -3; } })],
  ["symbol", () => Symbol("s")],
  ["undefined", () => undefined],
  ["null", () => null],
  ["true", () => true],
  ["string number", () => "12"],
  ["string negative", () => "-12.5"],
  ["string text", () => "abc"],
  ["string empty", () => ""],
  ["array", () => [6]],
  ["NaN", () => NaN],
  ["Infinity", () => Infinity],
  ["-Infinity", () => -Infinity],
  ["-0", () => -0],
  ["0", () => 0],
  ["1", () => 1],
  ["-1", () => -1],
  ["31", () => 31],
  ["32", () => 32],
  ["33", () => 33],
  ["2^31 - 1", () => 2147483647],
  ["2^31", () => 2147483648],
  ["-2^31", () => -2147483648],
  ["2^32 - 1", () => 4294967295],
  ["2^32 + 5", () => 4294967301],
  ["2^53 + 2", () => 9007199254740994],
  ["2^63", () => 9223372036854775808],
  ["-2^63", () => -9223372036854775808],
  ["2^64 + 2^13", () => 18446744073709559808],
  ["1e300", () => 1e300],
  ["-0.5", () => -0.5],
  ["-1.9", () => -1.9],
  ["-2147483649.5", () => -2147483649.5],
];

const ops: [string, (x: any) => any][] = [
  ["x & 32767", (x) => x & 32767],
  ["x & 0", (x) => x & 0],
  ["x & -2", (x) => x & -2],
  ["x & 2^31", (x) => x & 2147483648],
  ["x & 2^32 - 1", (x) => x & 4294967295],
  ["x & 1.5", (x) => x & 1.5],
  ["32767 & x", (x) => 32767 & x],
  ["x | 0", (x) => x | 0],
  ["x | 6", (x) => x | 6],
  ["6 | x", (x) => 6 | x],
  ["x ^ -1", (x) => x ^ -1],
  ["-1 ^ x", (x) => -1 ^ x],
  ["x << 0", (x) => x << 0],
  ["x << 5", (x) => x << 5],
  ["x << 31", (x) => x << 31],
  ["x << 32", (x) => x << 32],
  ["x << -1", (x) => x << -1],
  ["3 << x", (x) => 3 << x],
  ["x >> 0", (x) => x >> 0],
  ["x >> 5", (x) => x >> 5],
  ["x >> 31", (x) => x >> 31],
  ["x >> 32", (x) => x >> 32],
  ["x >> -1", (x) => x >> -1],
  ["-1000 >> x", (x) => -1000 >> x],
  ["x >>> 0", (x) => x >>> 0],
  ["x >>> 1", (x) => x >>> 1],
  ["x >>> 5", (x) => x >>> 5],
  ["x >>> 31", (x) => x >>> 31],
  ["x >>> 32", (x) => x >>> 32],
  ["x >>> -1", (x) => x >>> -1],
  ["-1 >>> x", (x) => -1 >>> x],
  ["x & NaN", (x) => x & NaN],
  ["x | Infinity", (x) => x | Infinity],
  ["x ^ 2^63", (x) => x ^ 9223372036854775808],
];

for (const [opName, op] of ops) {
  for (const [name, make] of unknowns) {
    log.length = 0;
    const r = attempt(() => op(opaque(make())));
    console.log(`${opName} | ${name} => ${r}${log.length ? ` [${log.join(",")}]` : ""}`);
  }
}

// A Number the compiler computes, not a literal, beside the unknown.
function mixed(x: any, rounds: number): string {
  let out = "";
  for (let i = 0; i < rounds; i++) {
    const n = i * 7 - 3;
    out += `${x & n},${n | x},${x ^ n},${x << i},${x >> i},${n >> x},${x >>> i},${n >>> x};`;
  }
  return out;
}
for (const [name, make] of unknowns) {
  log.length = 0;
  console.log(`mixed ${name} => ${attempt(() => mixed(opaque(make()), 4))} [${log.length}]`);
}

// The result keeps its value in integer and in double uses.
const table = new Int32Array(64);
for (let i = 0; i < 64; i++) table[i] = i * 11;
const plain: any[] = [];
for (let i = 0; i < 64; i++) plain.push(`p${i}`);
function uses(x: any): string {
  const before = ((x - 1) & 15) * 2;
  const low = x & 63;
  const high = (x >>> 1) * 2;
  const wide = (x | 0) * 4;
  const neg = (x << 31) - 1;
  return [
    table[before], table[before + 1], plain[before], plain[low],
    high, wide, neg, (x & 7) / 2, -(x & 1), (x ^ 1) + 0.5, `${x & 255}`,
    (x & 6) === 4, typeof (x | 1),
  ].map(show).join(" ");
}
for (const [name, make] of unknowns) {
  console.log(`uses ${name} => ${attempt(() => uses(opaque(make())))}`);
}

// Operands evaluate left to right, then convert left to right, once each.
function noted(tag: string, v: any): any {
  return {
    valueOf() {
      log.push(`convert ${tag}`);
      return v;
    },
  };
}
const order: [string, () => any][] = [
  ["object & number", () => (log.push("left"), opaque(noted("l", 12))) & (log.push("right"), 10)],
  ["number & object", () => (log.push("left"), 10) & (log.push("right"), opaque(noted("r", 12)))],
  ["object >>> 3", () => (log.push("left"), opaque(noted("l", -1))) >>> 3],
  ["object ^ object", () => (log.push("left"), opaque(noted("l", 5))) ^ (log.push("right"), opaque(noted("r", 1)))],
  ["object << bigint", () => opaque(noted("l", 5)) << opaque(noted("r", 1n))],
];
for (const [name, f] of order) {
  log.length = 0;
  console.log(`${name} => ${attempt(f)} [${log.join(", ")}]`);
}

// Two operands of unknown type: the result may be a BigInt.
const pairs: [any, any][] = [
  [12n, 10n], [-5n, 3n], [1n << 70n, (1n << 70n) | 5n], [12n, 10], [12, 10n],
  [12, 10], ["12", 10.5], [Object(6n), 3n], [undefined, 3], [-1, 0], [-1, 31], [-1, 32], [-1, -1],
];
const both: [string, (a: any, b: any) => any][] = [
  ["&", (a, b) => a & b],
  ["|", (a, b) => a | b],
  ["^", (a, b) => a ^ b],
  ["<<", (a, b) => a << (typeof b === "bigint" && b > 64n ? 2n : b)],
  [">>", (a, b) => a >> b],
  [">>>", (a, b) => a >>> b],
];
for (const [name, f] of both) {
  for (const [a, b] of pairs) {
    console.log(`${show(a)} ${name} ${show(b)} => ${attempt(() => f(opaque(a), opaque(b)))}`);
  }
}
