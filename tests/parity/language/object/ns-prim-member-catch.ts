// R-NS-PRIM-CALL: the TypeError of a call of a primitive namespace member
// reaches the enclosing catch; the rest of the try body does not run.
class M { m() { return 1; } }
const b = new M();
let after = 0;
let r: any = 0;
try { r = (Object as any).name(b); after = 1; console.log("no"); } catch (e) { console.log(e instanceof TypeError, (e as Error).constructor === TypeError); }
try { r = (Object as any).length(b); after = 2; console.log("no"); } catch (e) { console.log(e instanceof TypeError); }
function f(): number { try { const v = (Object as any).name(b); return v === undefined ? 4 : 1; } catch (e) { return e instanceof TypeError ? 2 : 3; } }
console.log(after, f(), r, b.m());
