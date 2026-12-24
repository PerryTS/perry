// `options.stylize` in a custom hook calls the function `inspect.styles` holds.
import { inspect } from "node:util";

let state: any = 1;
let obj: any = { a: 1 };
(inspect.styles as any).number = (text: string) => {
  state = "boom";
  obj = [7, 8];
  return `<${text}>`;
};
const box = {
  [inspect.custom](_depth: number, options: any) { return options.stylize("1", "number"); },
};
const out = inspect(box, { colors: true });
console.log(out, state + 1, obj.a);
