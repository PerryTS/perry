// A function the program puts in `inspect.styles` runs inside `inspect`, for
// what the formatter prints and for a hook's `options.stylize`. What it writes
// is seen after the call.
import { inspect } from "node:util";

let state: any = 1;
let obj: any = { a: 1 };
const list: any[] = [1, 2, 3];
const styles: any = inspect.styles;
const numberStyle = styles.number;
styles.number = (text: string) => {
  state = "boom";
  obj = [7, 8];
  list[0] = "x";
  list.push({ q: 1 });
  return `<${text}>`;
};
let sum: any = 0;
const out = inspect([1], { colors: true });
for (let i = 0; i < 3; i++) sum += list[i];
console.log(out, state + 1, typeof state, obj.a, obj.length, sum, list.length, JSON.stringify(list));
styles.number = numberStyle;

// Under a key known only at run time, by `Object.assign` and as a getter.
let counts: any = 0;
let last: any = { n: 1 };
const names = Object.keys(styles).filter((name) => name === "string" || name === "null");
for (const name of names) styles[name] = (text: string) => { counts = "c" + counts; last = [name]; return text; };
inspect(["a", null], { colors: true });
console.log(counts + 1, last.n, last.length);
let assigned: any = 1;
Object.assign(inspect.styles, { boolean: (text: string) => { assigned = "assigned"; return text; } });
inspect(true, { colors: true });
console.log(assigned + 1);
let got: any = 1;
Object.defineProperty(inspect.styles, "undefined", { get() { got = "got"; return "grey"; } });
inspect(undefined, { colors: true });
console.log(got + 1);

// A colour code is converted to a string, which runs its `toString`.
let converted = 0;
(util.inspect.colors as any).yellow = [{ toString() { converted++; return "93"; } }, 39];
console.log(JSON.stringify(util.inspect(true, { colors: true })), converted);
