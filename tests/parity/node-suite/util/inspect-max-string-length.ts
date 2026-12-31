// `maxStringLength`: 10000 UTF-16 units unless the program says otherwise.
import util from "node:util";

const long = "ab, cd=12; ".repeat(1200);
const end = (text: string) => console.log(text.length, text.slice(-60));
end(util.inspect(long));
end(util.inspect({ long }));
end(util.inspect([long, new Map([[long, new String(long)]])]));
end(util.format("%o", long));
end(util.format("%O", { long }));
end(util.format("%s", long));
end(util.inspect("x".repeat(10000)));
end(util.inspect("x".repeat(10001)));
end(util.inspect("é".repeat(10000)));
end(util.inspect("line\n".repeat(2500)));
end(util.inspect({ text: "line\n".repeat(2500) }));
end(util.inspect(long, { maxStringLength: null }));
end(util.inspect(long, { maxStringLength: Infinity }));
for (const maxStringLength of [-2, -20, 0, 2, 2.5, 3, 4, 100, NaN, undefined, "3", { valueOf: () => 2 }] as any[]) {
  console.log(util.inspect("a😀b", { maxStringLength }), util.inspect(["abcde"], { maxStringLength }));
}
console.log(util.inspect(new Map([["abcdef", new String("abcdef")]]), { maxStringLength: 5, colors: true }));
console.dir({ text: "abcdef" }, { maxStringLength: 5 });
const hook = { [util.inspect.custom]: (_: number, options: any) => options.maxStringLength };
console.log(util.inspect(hook), util.inspect(hook, { maxStringLength: 7 }), util.inspect(hook, { maxStringLength: null }));
util.inspect.defaultOptions.maxStringLength = 3;
console.log(util.inspect("abcdef"), util.inspect({ text: "abcdef" }), util.format("%o", "abcdef"), ["abcdef"]);
console.log(util.inspect("abcdef", { maxStringLength: 4 }));
