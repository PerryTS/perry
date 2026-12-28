// A variable that is declared a number holds something else. `+` with a string
// applies ToPrimitive with the hint "default", then ToString.
const log: string[] = [];
const both = {
  valueOf() { log.push("valueOf"); return 1; },
  toString() { log.push("toString"); return "S"; },
};
const exotic = { [Symbol.toPrimitive](hint: string) { log.push(hint); return hint; } };
const objectValue = { valueOf: () => ({}), toString: () => "text" };
class Unit { static valueOf() { return 7; } }
const text = "prefix";
const wide = "é";
const empty = "";

function param(n: number): string[] {
  return ["x" + n, n + "x", "" + n, n + "", text + n, n + text, wide + n, n + wide, empty + n, n + empty];
}
function local(value: any): string[] {
  const n: number = value;
  return ["x" + n, n + "x", "longer than one short string " + n, n + " longer than one short string"];
}
function element(value: any): string[] {
  const list: number[] = [value, 2];
  return ["x" + list[0], list[0] + "x"];
}
function loop(value: any): string {
  let last = "";
  for (let i = 0; i < 40; i++) {
    const n: number = i === 39 ? value : i % 4;
    last = "key" + n;
  }
  return last;
}
function converted(n: number): string[] { return [`x${n}`, `${n}`, "x" + String(n), "x".concat(n as any)]; }

const values: [string, any][] = [
  ["object", both], ["toPrimitive", exotic], ["object valueOf", objectValue], ["class", Unit],
  ["array", [1, 2]], ["boxed", new Number(5)], ["string", "s"], ["undefined", undefined], ["null", null],
  ["boolean", true], ["bigint", 12n], ["number", 1.5], ["negative zero", -0], ["NaN", NaN],
];
for (const [name, value] of values) {
  console.log(name, param(value).join("|"), log.splice(0).join());
  console.log(name, local(value).join("|"), element(value).join("|"), loop(value), log.splice(0).join());
  if (name !== "class") console.log(name, converted(value).join("|"), log.splice(0).join());
}

const attempt = (name: string, run: () => unknown): void => {
  try { console.log(name, run()); } catch (error) { console.log(name, (error as Error).name, log.splice(0).join()); }
};
const symbol: any = Symbol("y");
attempt("symbol right", () => { const n: number = symbol; return "x" + n; });
attempt("symbol left", () => { const n: number = symbol; return n + "x"; });
attempt("symbol variable", () => { const n: number = symbol; return text + n; });
attempt("symbol from object", () => { const n: number = { valueOf: () => symbol } as any; return "x" + n; });
attempt("throws", () => { const n: number = { valueOf() { throw new RangeError("v"); } } as any; return "x" + n; });
attempt("no primitive", () => { const n: number = { valueOf: () => ({}), toString: () => ({}) } as any; return n + "x"; });
const receivers: any[] = ["a", "a string on the heap"];
function concatAny(name: string, receiver: any): void {
  attempt(name + " concat symbol", () => receiver.concat(symbol));
  attempt(name + " concat later symbol", () => receiver.concat(both, symbol, both));
  attempt(name + " concat object", () => receiver.concat(both, 1, "b", undefined) + log.splice(0).join());
}
function concatString(name: string, receiver: string): void {
  attempt(name + " concat symbol", () => receiver.concat(symbol));
  attempt(name + " concat later symbol", () => receiver.concat(both as any, symbol, both as any));
  attempt(name + " concat object", () => receiver.concat(both as any, 1 as any, "b", undefined as any) + log.splice(0).join());
}
for (const receiver of receivers) { concatAny("any", receiver); concatString("string", receiver); }
attempt("literal concat symbol", () => "a".concat(symbol));
attempt("literal concat later symbol", () => "a".concat("b", symbol));
