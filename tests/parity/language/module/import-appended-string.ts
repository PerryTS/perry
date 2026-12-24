// A string read from another module's binding keeps its text when that module
// appends to the binding later. Each binding is read by one route only: a read
// by any correct route protects the string from all the others.
import main, {
  chain, closure, grow, named, operand, optional, other, output, ternary, untyped, write,
} from "./fixtures/import_appended_string/lib.ts";
import * as ns from "./fixtures/import_appended_string/lib.ts";
import { inner, starred } from "./fixtures/import_appended_string/barrel.ts";
import { createRequire } from "node:module";

const later = await import("./fixtures/import_appended_string/lib.ts");
const cjs = createRequire(import.meta.url)("./fixtures/import_appended_string/lib.ts");
const pick = (name: string) => name;
const readClosure = () => closure;

function read(): Record<string, unknown> {
  return {
    main, other, named, operand, ternary, chain, untyped, optional, starred,
    closure: readClosure(),
    member: ns.member,
    computed: (ns as any)[pick("computed")],
    spread: { ...ns }.spread,
    reflected: Reflect.get(ns, "reflected"),
    entry: Object.entries(ns).find(([name]) => name === "entry")![1],
    dynamic: later.dynamic,
    nested: inner.nested,
    required: cjs.required,
  };
}

grow(true);
const first = read();
grow(true);
const second = read();
grow(true);
grow(true);
for (const kept of [first, second, read()]) console.log(kept);

let expected = "";
let same = true;
for (let i = 0; i < 200; i++) {
  write("part" + i + ";");
  expected = expected + "part" + i + ";";
  same = same && output.length === expected.length && output === expected;
  if (output && output !== "part" && i % 50 === 0) console.log(output.length);
}
console.log(same, output.length);

// Characters read between appends, each with the string as it is at the read.
const size = () => { write("é"); return output.length - 1; };
const sizeObject: any = { valueOf: size };
let step = 0;
const advance = () => { step += 3; };
let sum = 0;
let picked = "";
for (let i = 0; i < 300; i++) {
  write(i % 100 === 99 ? "ñ€" : "k" + i);
  advance();
  sum += output.charCodeAt(i) + output.codePointAt(i)! + output.charCodeAt(output.length - 1);
  sum += (output?.charCodeAt(step) ?? 0) + output?.length + (output[i] === "k" ? 1 : 0);
  picked += output.charAt(i) + output.at(-1) + output[i] + output[output.length - 2] + output?.[i];
}
console.log(sum, picked);
let at = 0;
console.log(output.charCodeAt(at++), output[at++], output.at(at++), at);
console.log(output.charCodeAt(size()), output.charCodeAt(sizeObject), output.codePointAt(size()));
console.log([output.charAt(size()), output.at(size()), output.charAt(sizeObject)]);
console.log(output?.charCodeAt(size()), output?.[size()], output[size()], output[sizeObject], output[1e6], output.charCodeAt(1e6), output.length);
