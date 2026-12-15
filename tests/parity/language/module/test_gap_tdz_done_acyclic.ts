// R-TDZ-DONE: a module outside every import cycle drops the dead-zone checks
// of functions that run only after its body; reads that can still run in the
// dead zone (a hoisted call or a class used before the declarator) keep
// throwing ReferenceError.
import { sum, report, peekLet, TABLE } from "./fixtures/tdz_done/lib.ts";

console.log("sum", sum(4), "let", peekLet(), "len", TABLE.length);
console.log(report());
