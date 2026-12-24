// A CommonJS file may `return` at its top level, also when it names none of `exports`, `module` and `require`.
import bare from "./fixtures/bare.cjs";
import "./fixtures/early.cjs";
import "./fixtures/undeclared.js";
import quoted from "./fixtures/quoted.cjs";
const seen = globalThis as any;
console.log(JSON.stringify(bare), JSON.stringify(quoted), seen.returned, seen.script);
