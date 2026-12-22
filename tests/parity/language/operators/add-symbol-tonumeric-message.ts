// `+` throws the string-conversion message for a Symbol only when the other
// operand is a string after ToPrimitive; otherwise ToNumeric throws.
const cases: Array<[string, () => unknown]> = [
  ["bigint + symbol", () => (7n as any) + (Symbol.iterator as any)],
  ["symbol + bigint", () => (Symbol.iterator as any) + (7n as any)],
  ["number + symbol", () => (7 as any) + (Symbol.iterator as any)],
  ["symbol + number", () => (Symbol("s") as any) + (1 as any)],
  ["undefined + symbol", () => (undefined as any) + (Symbol() as any)],
  ["object + symbol", () => ({ valueOf: () => 2 } as any) + (Symbol() as any)],
  ["symbol + string", () => (Symbol() as any) + ("a" as any)],
  ["string + symbol", () => ("a" as any) + (Symbol() as any)],
  ["object-string + symbol", () => ({ toString: () => "x", valueOf: undefined } as any) + (Symbol() as any)],
];
for (const [name, f] of cases) {
  try {
    f();
    console.log(name, "no throw");
  } catch (e: any) {
    console.log(name, e.constructor.name, e.message);
  }
}
