// The first read of an accessor global before the program holds the realm
// global answers the same object every later read does, through the global's
// getter, the descriptor and the module export.
import { performance as perfExport } from "node:perf_hooks";
import { webcrypto } from "node:crypto";

const t0 = performance.now();
console.log("now is number:", typeof t0 === "number" && t0 >= 0);
const p1 = performance;
const c1 = crypto;
const n1 = navigator;
console.log("perf same as export:", p1 === perfExport);
console.log("crypto same as webcrypto:", c1 === webcrypto);
console.log("navigator stable:", n1 === navigator);
// Now the program holds the global itself.
const g = globalThis as any;
console.log("perf via global:", g.performance === p1);
console.log("crypto via global:", g.crypto === c1);
console.log("navigator via global:", g.navigator === n1);
const d = Object.getOwnPropertyDescriptor(globalThis, "performance")!;
console.log("perf getter answers it:", d.get!.call(globalThis) === p1, typeof d.set, d.enumerable, d.configurable);
const dc = Object.getOwnPropertyDescriptor(globalThis, "crypto")!;
console.log("crypto getter answers it:", dc.get!.call(globalThis) === c1, typeof dc.set);
console.log("toString:", Object.prototype.toString.call(p1), Object.prototype.toString.call(c1));
console.log("randomUUID shape:", /^[0-9a-f-]{36}$/.test(crypto.randomUUID()));
