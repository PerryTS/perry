// A for head writes an undeclared name to the global object, and delete removes it.
for (cc of [1, 2]); console.log(globalThis.cc, typeof cc);
for (kk in { a: 1, b: 2 }); console.log(globalThis.kk);
for ([dd, ee] of [[1, 2]]); console.log(globalThis.dd, globalThis.ee);
for (ii = 0; ii < 3; ii++); console.log(globalThis.ii, 'ii' in globalThis);
zz = 1; console.log(delete zz, typeof zz, 'zz' in globalThis);
function f() { yy = 5; for (ff of [7]); } f(); console.log(globalThis.yy, globalThis.ff, yy, ff); console.log(delete yy, typeof yy);
globalThis.gg = 3; console.log(gg, delete gg, typeof gg);
var vv = 1; console.log(delete vv, vv);
zz = 2; console.log(zz, globalThis.zz); globalThis.zz = 8; console.log(zz);
({ oo, pp: qq } = { oo: 1, pp: 2 }); console.log(globalThis.oo, globalThis.qq);
delete globalThis.oo; try { oo; console.log('no'); } catch (e) { console.log(String(e)); }
Object.defineProperty(globalThis, 'nc', { value: 1 }); console.log(delete nc, nc);
rr = 1; rr += 2; rr++; console.log(globalThis.rr);
try { zz2 += 1 } catch (e) { console.log(String(e)); }
console.log(delete undef);
