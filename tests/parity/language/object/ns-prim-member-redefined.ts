// R-NS-PRIM-CALL (OBJTOUCH1) attack: `Object.name` redefined to a function is called.
class M { m() { return 1; } }
const b = new M();
let r: any = b;
Object.defineProperty(Object, "name", { value: () => { console.log("ran"); (b as any).m = () => 2; return b; }, configurable: true });
console.log("typeof", typeof (Object as any).name);
try { r = (Object as any).name(); } catch (e) { console.log("redefined threw"); }
console.log("r", r === b, typeof r);
console.log(r.m());
