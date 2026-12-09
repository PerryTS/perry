// thisNumberValue / thisBooleanValue / thisSymbolValue / thisBigIntValue /
// thisStringValue (ECMA-262 21.1.3, 20.3.3, 20.4.3, 21.2.3, 22.1.3): a
// receiver without the internal slot throws a TypeError whose message is
// Node's `<Type>.prototype.<method> requires that 'this' be a <Type>`.
const cases: [string, string | symbol][] = [
  ["Number", "valueOf"], ["Number", "toString"], ["Number", "toFixed"],
  ["Number", "toPrecision"], ["Number", "toExponential"], ["Number", "toLocaleString"],
  ["Boolean", "valueOf"], ["Boolean", "toString"],
  ["Symbol", "valueOf"], ["Symbol", "toString"], ["Symbol", Symbol.toPrimitive], ["Symbol", "description"],
  ["BigInt", "valueOf"], ["BigInt", "toString"], ["BigInt", "toLocaleString"],
  ["String", "toString"], ["String", "valueOf"],
];
for (const [c, m] of cases) {
  const p = (globalThis as any)[c].prototype;
  const d = Object.getOwnPropertyDescriptor(p, m)!;
  const f = (d.get || d.value) as Function;
  try {
    f.call({});
    console.log("no error", c, String(m));
  } catch (e: any) {
    console.log(e.constructor.name + ": " + e.message);
  }
}
// A clone whose prototype is String.prototype has no [[StringData]]:
// ToPrimitive runs String.prototype.valueOf on it and throws.
const clone = Object.create(String.prototype);
try {
  console.log("" + clone);
} catch (e: any) {
  console.log(e.constructor.name + ": " + e.message);
}
