// A hook is the first to reach `inspect.defaultOptions`, and changes them: the
// value being printed keeps the lengths it began with.
import * as util from "node:util";

const seen: any[] = [];
const hook = Symbol.for("nodejs.util.inspect.custom");
const value: any = [{ [hook](_d: number, options: any) {
  seen.push([options.maxArrayLength, options.breakLength]);
  util.inspect.defaultOptions.maxArrayLength = 1;
  util.inspect.defaultOptions.breakLength = 5;
  return [1, 2, 3];
} }, 2, { a: 1, b: 2 }];
value.push(value[0]);
console.log(value);
console.log(String(seen), [1, 2, 3]);
