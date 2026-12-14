// #15750: a class read through a re-export barrel by a module in its import
// cycle, before the declaration has run, throws ReferenceError; after it, the
// same names see the class.
import { C, D, nsA } from "./fixtures/class_tdz_barrel_15750/bar_index.ts";
import * as all from "./fixtures/class_tdz_barrel_15750/bar_index.ts";
console.log("main", typeof C, typeof D, nsA.C === C, C.tag, D.tag);
console.log(Object.keys(all).join(","), Object.keys(nsA).join(","));
