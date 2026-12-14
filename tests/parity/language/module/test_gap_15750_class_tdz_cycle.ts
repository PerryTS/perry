// #15750: an exported class read in an import cycle before its declaration
// has run throws ReferenceError, through the namespace and the named import
// alike; once the declaration has run the same reads see the class, and the
// namespace has only the module's own exports.
import * as nsA from "./fixtures/class_tdz_15750/cyc_a.ts";
import { C, makeC } from "./fixtures/class_tdz_15750/cyc_a.ts";
console.log("main", typeof (nsA as any).C, typeof C, C.tag, makeC() instanceof C);
console.log(Object.keys(nsA).join(","));
