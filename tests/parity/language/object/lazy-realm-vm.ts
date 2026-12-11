// LAZY2 step 1, rule R-V: a vm context's realm births its families into its
// own global; the program realm's families stay its own, whichever comes first.
import * as vm from "node:vm";

const log = (...xs: unknown[]) => console.log(...xs);

let bornCtx: any, bornMap: any, bornTe: any, bornErr: any;
const keep: { i: number; s: string }[] = [];
for (let i = 0; i < 50; i++) {
  keep.push({ i, s: "v" + i });
  if (i === 10) {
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
    bornCtx = ctx2;
    bornMap = vmMap;
    bornTe = te;
    bornErr = err;
  }
}
let sum = 0;
for (const k of keep) sum += k.i + k.s.length;
console.log("keep", keep.length, sum, keep[0].s, keep[49].s);
log("after main", Object.getPrototypeOf(bornTe) === TextEncoder.prototype, new TextEncoder() instanceof TextEncoder, Object.getPrototypeOf(new TextEncoder()) === Object.getPrototypeOf(bornTe), new TextEncoder().encode("abc").length);
log("after err", Object.getPrototypeOf(bornErr) === TypeError.prototype, new TypeError("x") instanceof TypeError, bornErr instanceof TypeError, bornErr.message);
log("after map", Object.getPrototypeOf(new Map()) === Map.prototype, new Map([[1, 2]]) instanceof Map, bornMap.size);
log("after vm", vm.runInContext("[4,5].map(x => x + 1).join()", bornCtx), Array.isArray(vm.runInContext("[]", bornCtx)));
