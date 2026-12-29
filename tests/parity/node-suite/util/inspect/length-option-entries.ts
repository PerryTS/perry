// Only what an enumerable entry holds counts, and its getter runs once, in the
// order of the entries and after the defaults were read.
import * as util from "node:util";

const { inspect } = util;
const eight = [1, 2, 3, 4, 5, 6, 7, 8];
const hidden = Object.defineProperty({}, "maxArrayLength", { value: 0 });
const throwing = Object.defineProperty({}, "breakLength", { get() { throw new Error("read"); } });
console.log(inspect(eight, hidden), inspect(eight, throwing), util.formatWithOptions(hidden, eight));
console.dir(eight, hidden);
const hooked = { [Symbol.for("nodejs.util.inspect.custom")]: (_: number, options: any) => String(options.maxArrayLength) };
const once = () => {
  let reads = 0;
  return { customInspect: true, get maxArrayLength() { if (reads++) throw new Error("again"); return 1; } };
};
console.log(inspect(hooked, once()));
console.dir(hooked, once());
console.log(inspect([1, 2, 3], { breakLength: 80, get maxArrayLength() { this.breakLength = 1; return 100; } } as any));
console.log(inspect([1, 2, 3], { get breakLength() { inspect.defaultOptions.maxArrayLength = 1; return 80; } }));
console.log(inspect([1, 2, 3]));
inspect.defaultOptions.maxArrayLength = 100;
const amount: any = { valueOf: () => 2 };
console.log(inspect(eight, { maxArrayLength: amount }), inspect(eight, { maxArrayLength: new Number(1.5) as any }));
for (const breakLength of [8.5, 9, 9.5, 10, 26.5, NaN]) console.log(breakLength, inspect(eight.slice(0, 7), { breakLength }));
