// `[util.inspect.custom](depth, options, inspect)`: the depth that is left, a
// copy of the options in force (with `stylize`), and `util.inspect` itself.
// A hook can format its parts with `inspect(value, options)`.
import util, { inspect } from "node:util";

const ownInspect = Reflect.get(util, "inspect");
let seen: any;
const spy: any = {
  [inspect.custom](depth: any, options: any, third: any) {
    seen = { depth, options, same: third === ownInspect, self: this === spy, count: arguments.length };
    return "SPY";
  },
};
const names = ["depth", "colors", "showHidden", "customInspect", "showProxy", "maxArrayLength",
  "maxStringLength", "breakLength", "compact", "sorted", "getters", "numericSeparator"];
const run = (label: string, show: () => unknown) => {
  seen = undefined;
  show();
  const { depth, options, same, self, count } = seen;
  console.log(label, String(depth), names.map((n) => String(options[n])).join(), typeof options.stylize, same, self, count, options.extra);
};
run("plain", () => inspect(spy));
console.log(Object.keys(seen.options).join());
run("nested", () => inspect({ a: { b: spy } }));
run("array", () => inspect([[spy]]));
run("map", () => inspect(new Map([["k", spy]])));
run("depth 0", () => inspect(spy, { depth: 0 }));
run("depth 5", () => inspect({ a: spy }, { depth: 5 }));
run("depth null", () => inspect({ a: spy }, { depth: null }));
run("depth Infinity", () => inspect({ a: spy }, { depth: Infinity }));
run("past the depth", () => inspect({ a: spy }, { depth: 0 }));
run("all", () => inspect(spy, { colors: true, showHidden: true, showProxy: true, maxArrayLength: 3,
  maxStringLength: 4, breakLength: 60, compact: false, sorted: true, getters: true, numericSeparator: true }));
run("extra", () => inspect(spy, { extra: 7 } as any));
run("null length", () => inspect(spy, { maxArrayLength: null, breakLength: Infinity, compact: 1 }));
run("null length and extra", () => inspect(spy, { maxArrayLength: null, maxStringLength: null, extra: 1 } as any));
run("null string length", () => inspect(spy, { maxStringLength: null }));
run("%o", () => util.format("%o", spy));
run("%O", () => util.format("%O", spy));
run("%s", () => util.format("%s", spy));
run("withOptions", () => util.formatWithOptions({ colors: true, depth: 1 }, "%O", spy));
run("withOptions %o", () => util.formatWithOptions({ colors: true, depth: 1 }, "%o", spy));
run("withOptions %s", () => util.formatWithOptions({ colors: true, depth: 1 }, "%s", spy));
run("console.log", () => console.log(spy));
run("console.dir", () => console.dir(spy, { depth: 4, customInspect: true }));
const given = { depth: 3 };
inspect({ [inspect.custom](_: any, options: any) { options.depth = 9; options.colors = true; return ""; } }, given);
console.log("caller's object", given);

class Box {
  value: unknown;
  constructor(value: unknown) { this.value = value; }
  [inspect.custom](depth: number, options: any, show: typeof inspect) {
    if (depth < 0) return options.stylize("[Box]", "special");
    const inner = { ...options, depth: options.depth === null ? null : options.depth - 1 };
    return `${options.stylize("Box", "special")}< ${show(this.value, inner).replace(/\n/g, "\n     ")} >`;
  }
}
console.log(new Box(true), new Box("text"));
console.log(inspect(new Box({ a: { b: { c: { d: 1 } } } })));
console.log(inspect(new Box(new Box({ x: [1, "s"] }))));
console.log(inspect({ a: new Box({ a: { b: 1 } }) }, { depth: 0 }));
console.log([new Box(1), { b: new Box([2]) }]);
console.log("%o|%O|%s", new Box(1), new Box(1), new Box(1));
class Sub extends Box {}
console.log(new Sub(1));

const styles = ["special", "number", "bigint", "boolean", "undefined", "null", "string", "symbol", "date", "module", "name", "nope"];
const styled = { [inspect.custom]: (_: any, options: any) => styles.map((s) => options.stylize("x", s)).join() };
console.log(inspect(styled));
console.log(JSON.stringify(inspect(styled, { colors: true })));

const self: any = { a: 1, inner: new Box(1), [inspect.custom]() { return this; } };
console.log(inspect(self));
console.log(inspect({ a: 1, [inspect.custom](_: any, options: any, show: any) { return show(this, { ...options, customInspect: false }); } }));
console.log(inspect({ [inspect.custom]: () => ({ inner: new Box(1) }) }));
console.log(inspect(new Box(1), { customInspect: false }));
class Failure extends Error {
  [inspect.custom](_: any, options: any, show: typeof inspect) { return `Failure ${show({ m: this.message }, options)}`; }
}
console.log(new Failure("x"), [new Failure("y")]);
try { inspect({ [inspect.custom]() { throw new RangeError("r"); } }); } catch (error: any) { console.log(error.name); }
