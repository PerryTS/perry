// @ts-nocheck
import { probe } from "./cls_b.ts";
console.log("class a top", probe());
export class E { who() { return "e"; } }
export default class D { who() { return "d"; } }
class R { who() { return "r"; } }
export { R as Q };
export class U { who() { return "u"; } }
console.log("class a declared", probe());
E = null as any; D = 5 as any; R = E as any;
console.log("class a assigned", probe());
