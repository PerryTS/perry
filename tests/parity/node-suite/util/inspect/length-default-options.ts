// `inspect.defaultOptions.maxArrayLength` also limits `console.log`.
import * as util from "node:util";

const many = Array.from({ length: 102 }, (_, i) => i);
util.inspect.defaultOptions.maxArrayLength = null;
console.log(many);
console.log(util.inspect(new Set(many)));
util.inspect.defaultOptions.maxArrayLength = 2;
console.log([1, 2, 3], new Set([1, 2, 3]), util.inspect([1, 2, 3]), util.format("%O", [1, 2, 3]));
console.log(util.inspect([1, 2, 3], { maxArrayLength: 1 }));
console.dir([1, 2, 3]);
util.inspect.defaultOptions.maxArrayLength = 100;
util.inspect.defaultOptions.breakLength = 20;
console.log(util.inspect({ first: 1, second: 2 }), util.inspect({ first: 1, second: 2 }, { breakLength: 80 }));

class Hook {
  [util.inspect.custom](_depth: number, options: any) {
    return `<${options.maxArrayLength} ${options.breakLength}>`;
  }
}
util.inspect.defaultOptions.breakLength = 80;
util.inspect.defaultOptions.maxArrayLength = 7;
console.log(util.inspect(new Hook()), util.inspect(new Hook(), { maxArrayLength: 3, breakLength: 90 }));
console.log(util.inspect(new Hook(), { maxArrayLength: null, breakLength: Infinity }));
