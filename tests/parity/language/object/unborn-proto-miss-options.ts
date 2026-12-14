// R-UNBORN-PROTO-MISS: a read that misses on an options object before
// %Object.prototype% is born answers undefined; parseArgs reads optional
// option fields (allowNegative, short, multiple) that are absent.
import { parseArgs } from "node:util";

const opts: any = { verbose: { type: "boolean" } };
const a = opts.allowNegative;
const b = opts.verbose.allowNegative;
const c = opts.foo === undefined;
const r = parseArgs({ args: ["--verbose", "x"], options: opts, allowPositionals: true });
console.log(a, b, c);
console.log(JSON.stringify(r.values), JSON.stringify(r.positionals));
const r2 = parseArgs({ args: ["--no-color"], options: { color: { type: "boolean" } }, allowNegative: true });
console.log(JSON.stringify(r2.values));
