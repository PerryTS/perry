// `Object.is`, `switch` and the "unchanged value" test of `defineProperty`
// compare BigInts by value, whatever allocation each one lives in.
const make = (text: string): any => BigInt(text)
function pick(value: unknown, other: unknown): string {
  switch (value) {
    case other: return "case"
    default: return "default"
  }
}
function literal(value: unknown): string {
  switch (value) {
    case 5: return "number 5"
    case "5": return "string 5"
    case 5n: return "bigint 5"
    case -7n: return "bigint -7"
    case 1n << 200n: return "wide"
    default: return "none"
  }
}
function redefine(value: unknown, next: unknown): string {
  const frozen = Object.freeze({ k: value })
  try {
    Object.defineProperty(frozen, "k", { value: next })
    return "kept"
  } catch (e) {
    return (e as Error).name
  }
}
const pairs: [string, unknown, unknown][] = [
  ["equal", make("5"), make("5")],
  ["zero", 0n, -make("0")],
  ["negative", make("-7"), -7n],
  ["2^63", make("9223372036854775808"), 1n << 63n],
  ["2^64", make("18446744073709551616"), 1n << 64n],
  ["2^200", 1n << 200n, 2n ** 200n],
  ["differs", 5n, 6n],
  ["sign", 5n, -5n],
  ["wide differs", 1n << 200n, (1n << 200n) + 1n],
  ["number", make("5"), 5],
  ["string", make("5"), "5"],
  ["boxed", make("5"), Object(5n)],
  ["NaN", NaN, 0 / 0],
  ["-0", 0, -0],
  ["strings", "ab" + String(make("5")), "ab5"],
  ["long strings", "abcdefgh" + String(make("5")), "abcdefgh5"],
  ["null and undefined", null, undefined],
]
for (const [name, a, b] of pairs) {
  console.log(name, Object.is(a, b), Object.is(b, a), pick(a, b), redefine(a, b), Reflect.defineProperty(Object.freeze([a]), "0", { value: b }))
}
for (const value of [make("5"), 5, "5", make("-7"), 2n ** 200n, 6n, null]) console.log(literal(value))

// one array under two names after it grew
const list: number[] = []
const alias = list
for (let i = 0; i < 1000; i++) list.push(i)
console.log(Object.is(list, alias), pick(list, alias), pick(list, [...list]))
