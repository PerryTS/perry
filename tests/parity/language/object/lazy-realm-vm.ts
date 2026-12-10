// LAZY2 step 1, rule R-V: a vm context's realm births its families into its
// own global; the program realm's families stay its own, whichever comes first.
import * as vm from "node:vm";

const log = (...xs: unknown[]) => console.log(...xs);
const ctx = vm.createContext({});
const vmErr = vm.runInContext("new TypeError('vm')", ctx);
log("vm error", vmErr.name, vmErr.message);
const err = new TypeError("main");
log("main error", err instanceof TypeError, err instanceof Error, Object.getPrototypeOf(err) === TypeError.prototype);
const vmMap = vm.runInContext("new Map([[1, 2]])", ctx);
log("vm map", vmMap.size);
log("main map", new Map() instanceof Map, Object.getPrototypeOf(new Map()) === Map.prototype);
const te = new TextEncoder();
log("main encoder", Object.getPrototypeOf(te) === TextEncoder.prototype, te.encode("hi").length);
const ctx2 = vm.createContext({});
log("after", vm.runInContext("[1,2,3].map(x => x * 2).join()", ctx2));
log("arrays", Array.isArray(vm.runInContext("[]", ctx2)));
