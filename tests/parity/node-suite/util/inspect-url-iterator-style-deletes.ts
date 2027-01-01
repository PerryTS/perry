// parity-gc: stress
// util.inspect of a URLSearchParams iterator styles one string after another,
// and a style may be a function of the program: this one removes the entries
// still to come, so that only the formatter knows their strings.
import { inspect } from "node:util";
const long = (c: string) => c.repeat(40);
const params = new URLSearchParams();
for (const c of "abcdef") params.append(long(c), long(c.toUpperCase()));
let calls = 0;
const style = (text: string) => {
  if (calls++ === 0) for (const c of "abcdef") params.delete(long(c));
  const kept: string[] = [];
  for (let i = 0; i < 40; i++) kept.push("z".repeat(40 + (i % 3)) + i);
  return text;
};
(inspect.styles as Record<string, unknown>).string = style;
console.log(inspect(params.entries(), { colors: true }), calls > 0, [...params].length);
