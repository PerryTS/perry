// R-NS-PRIM-CALL: a call of a primitive namespace member has no result, so a
// variable it would have assigned keeps its earlier value.
class M { m() { return 1; } }
const b = new M();
let r: any = b;
try { r = (Object as any).name({}); } catch (e) { console.log("threw"); }
console.log(typeof r);
try { console.log(r.m()); } catch (e) { console.log("m threw", (e as Error).constructor.name); }
