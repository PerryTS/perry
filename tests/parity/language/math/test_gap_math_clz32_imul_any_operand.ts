// Math.clz32 / Math.imul inline for any Number operand (ToUint32 / ToInt32,
// ECMA-262 7.1.6-7.1.7, 21.3.2.11, 21.3.2.19): NaN, +-Infinity, -0,
// fractions, values past 2^32 and negative values, read from a place the
// compiler cannot fold (an array of doubles indexed in a loop).
const vals: number[] = [
  NaN, Infinity, -Infinity, -0, 0, 0.5, -0.5, 1.5, -1.5, 1, -1, 2, 7.9,
  2147483647, 2147483648, -2147483648, -2147483649, 4294967295, 4294967296,
  4294967297, 2 ** 32 + 5, -(2 ** 32) - 5, 2 ** 52 + 3, 2 ** 53, -(2 ** 53),
  2 ** 63, 2 ** 64 + 4096, 1e300, -1e300, 5e-324, 123456789.987,
];
const out: string[] = [];
for (let i = 0; i < vals.length; i++) {
  const x = vals[i];
  out.push(`clz32(${x}) = ${Math.clz32(x)}`);
  // `31 - clz32(x & -x)`: index of the lowest set bit.
  out.push(`low(${x}) = ${31 - Math.clz32(x & -x)}`);
}
for (let i = 0; i < vals.length; i++) {
  for (let j = 0; j < vals.length; j += 3) {
    const r = Math.imul(vals[i], vals[j]);
    out.push(`imul(${vals[i]}, ${vals[j]}) = ${r} ${Object.is(r, -0)}`);
  }
}
console.log(out.join("\n"));

// Non-Number operands: ToNumber runs once per operand, left to right,
// after both argument expressions.
const log: string[] = [];
const a = { valueOf() { log.push("a"); return 3.7; } };
const b = { valueOf() { log.push("b"); return -(2 ** 31) - 1; } };
const anyv: any[] = ["7", "0x10", " 12 ", "", "x", true, null, undefined, [5], a];
for (const v of anyv) {
  console.log("clz32", String(v), Math.clz32(v));
}
console.log("imul", Math.imul(a as any, b as any), log.join(","));
log.length = 0;
console.log("imul", Math.imul((log.push("e1"), a) as any, (log.push("e2"), b) as any), log.join(","));
try {
  Math.clz32(1n as any);
  console.log("clz32 bigint: no throw");
} catch (e) {
  console.log("clz32 bigint:", (e as Error).constructor.name);
}
try {
  Math.imul(2, 1n as any);
  console.log("imul bigint: no throw");
} catch (e) {
  console.log("imul bigint:", (e as Error).constructor.name);
}
