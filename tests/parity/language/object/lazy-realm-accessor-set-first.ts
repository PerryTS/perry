// A [[Set]] through the setter before any read: the getter answers the stored
// value, and the realm's performance object stays the module export.
import { performance as perfExport } from "node:perf_hooks";
(globalThis as any).performance = { now: () => 7 };
console.log("after set:", performance.now());
console.log("export kept:", typeof perfExport.now(), perfExport !== (performance as any));
const d = Object.getOwnPropertyDescriptor(globalThis, "performance")!;
console.log("still accessor:", typeof d.get, typeof d.set);
