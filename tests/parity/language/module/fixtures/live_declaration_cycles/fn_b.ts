// @ts-nocheck
import dflt, { f, af, gf, renamed } from "./fn_a.ts";
import * as NS from "./fn_a.ts";
function show(v: any) { return typeof v; }
export function peek() { return [show(f), show(af), show(gf), show(dflt), show(renamed), show(NS.f), show(NS.default), show(NS.renamed)].join(","); }
let kept: any;
try { kept = f; console.log("b top", peek(), f(), renamed(), dflt(), NS.f(), typeof af().then, typeof gf().next); } catch (e: any) { console.log("b top threw", e.constructor.name, e.message); }
setTimeout(() => { let r: any; try { r = kept(); } catch (e: any) { r = "threw " + e.constructor.name; } console.log("b late", peek(), kept === f, typeof kept, r, renamed()); }, 0);
