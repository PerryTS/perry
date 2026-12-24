// #16670: a class read before its declaration has run throws ReferenceError
// through a self-import, `ns?.C`, and a named re-export of `export * as ns`;
// an instanceof evaluates its left operand first.
import { C } from "./fixtures/class_tdz_16670/owner.ts";
import { ns } from "./fixtures/class_tdz_16670/outer.ts";
import "./fixtures/class_tdz_16670/self.ts";
import { isC } from "./fixtures/class_tdz_16670/reader.ts";
console.log("main", typeof C, ns.C === C, {} instanceof C);
console.log("late", isC(new C()), isC({}));
