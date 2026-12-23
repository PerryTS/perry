// @ts-nocheck
// A top-level class whose heritage is read in the dead zone: the module
// throws and no child class exists.
import { IpTop } from "./cyc_top_a.ts";
class NdTop extends IpTop { constructor() { super(); this.isNode = true; } }
console.log("not reached", new NdTop().isNode);
