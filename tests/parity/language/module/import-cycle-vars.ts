// A value stored in a `var` before its module starts stays: the module's body
// gives a `var` without an initializer nothing.
import { read, shared, store } from "./fixtures/import_cycle/vars.ts";
import { peek } from "./fixtures/import_cycle/vars_caller.ts";
console.log("main", read(), shared, peek());
store("main");
console.log("main", read(), JSON.stringify(shared), peek());
