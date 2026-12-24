// Values assigned before a throw stay what they were when a later call in the same try throws.
let n = 0;
function ok(): any { n++; return { n }; }
function boom(_x?: any): any { n++; throw new Error("boom"); }
const show = (v: any) => typeof v + ":" + String(v);
function two(): any { let r: any; try { ok(); r = boom(); } catch {} return r; }
function arg(): any { let r: any; try { r = boom(ok()); } catch {} return r; }
function nul(): any { let r: any = null; try { ok(); r = boom(); } catch {} return r; }
function tru(): any { let r: any = true; try { ok(); r = boom(); } catch {} return r; }
function num(): any { let r: any = 7; try { ok(); r = boom(); } catch {} return r; }
function big(): any { let r: any; try { r = boom(5n); } catch {} return r; }
function fin(): any { let r: any; try { try { ok(); r = boom(); } finally { n++; } } catch {} return r; }
function obj(): any { let r: any; try { r = boom({ a: n }); } catch {} return r; }
function str(): any { let r: any; try { r = boom("a" + n + "b"); } catch {} return r; }
function loop(): any { let r: any; for (let i = 0; i < 3; i++) { try { ok(); r = boom(); } catch {} } return r; }
async function asy(): Promise<any> { let r: any; try { ok(); r = boom(); } catch {} return r; }
for (const f of [two, arg, nul, tru, num, big, fin, obj, str, loop]) console.log(f.name, show(f()));
asy().then((v) => console.log("asy", show(v)));
