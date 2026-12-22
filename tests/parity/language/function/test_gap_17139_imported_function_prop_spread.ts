// #17139: a spread call to a property of an imported function keeps the
// function as `this`, like the same call without a spread.
import { fn, helper } from "./fixtures/imported_function_prop_spread/lib.ts";
import * as lib from "./fixtures/imported_function_prop_spread/lib.ts";

const args = [1, 2];
console.log("plain", (fn as any).prop(1, 2));
console.log("spread", (fn as any).prop(...args));
console.log("mixed", (fn as any).prop(0, ...args, 3));
console.log("literal", (fn as any).prop(...[4]));
console.log("computed", (fn as any)["prop"](...args));
console.log("namespace", (lib.fn as any).prop(...args));
console.log("direct", helper(...[5]));
try {
  (fn as any).missing(...args);
} catch (e: any) {
  console.log("missing", e.message);
}
