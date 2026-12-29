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

// `console.dir` and the formats follow the default width, options come first.
const pair = { a: 1, b: 2 };
util.inspect.defaultOptions.maxArrayLength = 100;
util.inspect.defaultOptions.breakLength = 1;
const anyConsole: any = console;
console.dir(pair);
console.dir(pair, { breakLength: 80 });
anyConsole.dir(pair);
console.log(pair, util.format("%O", pair), util.formatWithOptions({ breakLength: 80 }, "%O", pair));
util.inspect.defaultOptions.breakLength = 80;

// A value keeps the lengths it began with; the next one takes the new ones.
class Changes {
  name: string;
  value: number;
  constructor(name: string, value: number) {
    this.name = name;
    this.value = value;
  }
  [util.inspect.custom](_depth: number, options: any) {
    (util.inspect.defaultOptions as any)[this.name] = this.value;
    return `<${options.maxArrayLength} ${options.breakLength}>`;
  }
}
const changing = [new Changes("maxArrayLength", 1), new Changes("breakLength", 5), new Changes("breakLength", 5), [1, 2, 3], pair];
const reset = () => {
  util.inspect.defaultOptions.maxArrayLength = 100;
  util.inspect.defaultOptions.breakLength = 80;
};
console.log(util.inspect(changing));
reset();
console.log(changing, [1, 2, 3]);
reset();
console.log(util.format("%O", changing));
reset();
console.dir(changing, { customInspect: true });
reset();
console.log(util.formatWithOptions({ maxArrayLength: 5 }, "%O", changing));

// formatWithOptions follows the default `compact`, unless its options have one.
reset();
const eight = [1, 2, 3, 4, 5, 6, 7, 8];
for (const compact of [true, false]) {
  util.inspect.defaultOptions.compact = compact;
  console.log(util.formatWithOptions({}, eight, { a: eight }));
  console.log(util.formatWithOptions({ compact: 3 }, eight));
}
util.inspect.defaultOptions.compact = 3;
