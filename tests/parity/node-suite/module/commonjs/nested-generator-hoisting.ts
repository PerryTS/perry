// A generator declared at the top of a CommonJS module is bound when the
// module body starts, also for a function declared after it.
import lib from "./fixtures/nested-generator-hoisting/early.cjs";
console.log(lib.early, lib.run(2));
