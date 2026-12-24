// `colors: true` styles every value through `inspect.styles`; the layout
// measures the text without the codes.
import { formatWithOptions, inspect } from "node:util";

const show = (label: string, value: any, options: any = { colors: true }) =>
  console.log(label, JSON.stringify(inspect(value, options)));

show("number", 1);
show("negative zero", -0);
show("fraction", 1.5);
show("NaN", NaN);
show("bigint", 12n);
show("boolean", true);
show("string", "it's");
show("null", null);
show("undefined", undefined);
show("symbol", Symbol("q"));
show("date", new Date(0));
show("invalid date", new Date(NaN));
show("function", () => 1);
show("class", class Q {});
show("array", [1, "a", null, undefined, true]);
show("holes", [1, , 3]);
show("object", { a: 1, "b-c": "x", [Symbol("s")]: 2n });
show("accessors", { get g() { return 1; }, set s(_: any) {} });
show("getters", { get g() { return 1; }, get o() { return {}; } }, { colors: true, getters: true });
show("nested", { a: { b: { c: { d: 1 } } }, e: [[[[1]]]] });
show("map", new Map<any, any>([["a", 1], [{ b: 2 }, new Set([3])]]));
show("weak map", new WeakMap());
show("typed array", new Uint8Array(3));
show("bigint typed array", new BigInt64Array(2));
show("buffer", Buffer.from("ab"));
show("fulfilled", Promise.resolve(1));
show("pending", new Promise(() => {}));
show("boxed", [Object(1), Object("s"), Object(false), Object(1n), Object(Symbol("b"))]);
show("boxed with a key", Object.assign(Object(1), { a: 1 }));
show("params", new URLSearchParams("a=1&b=2"));
show("function with a property", Object.assign(function f() {}, { a: 1 }));
const cycle: any = { name: "loop" };
cycle.self = cycle;
show("cycle", cycle);
show("hidden length", [1], { colors: true, showHidden: true });
class SelfHook { a = [1]; [inspect.custom]() { return this; } }
show("proxy whose hook returns this", new Proxy(new SelfHook(), {}));
show("hook", { [inspect.custom]: (_: any, options: any) => options.stylize("hooked", "number") });

// The codes do not count for the line length and the columns.
const numbers = Array.from({ length: 30 }, (_, i) => i * 7);
const strip = (text: string) => text.replace(/\x1b\[\d\d?m/g, "");
for (const value of [numbers, ["a", 1, null, "bb", true, 2, "c", 3], { first: "aaaaaaaaaaaaaaaaaaaa", second: 22222222222, third: "ccccccc" }, new Map(numbers.slice(0, 4).map((n) => [n, String(n)]))]) {
  const coloured = inspect(value, { colors: true });
  console.log(coloured !== inspect(value), strip(coloured) === inspect(value));
}
show("columns", numbers);

console.log(JSON.stringify(formatWithOptions({ colors: true }, "%s %d %O", "a", 1, { a: 1 }, 3, "z", null)));
console.log(JSON.stringify(formatWithOptions({ colors: true }, "%s", { a: 1 })), JSON.stringify(inspect(1, { colors: false })));

// The program's own styles.
const styles: any = inspect.styles;
const before = styles.number;
styles.number = "red";
show("other colour", [1]);
styles.number = (text: string) => `<${text}>`;
show("function", [1]);
styles.number = before;
