// A CommonJS file may `return` at its top level, also when it names none of `exports`, `module` and `require`.
import bare from "./bare.cjs";
import "./early.cjs";
import "./undeclared.js";
import quoted from "./quoted.cjs";
const seen = globalThis as any;
console.log(JSON.stringify(bare), JSON.stringify(quoted), seen.returned, seen.script);
