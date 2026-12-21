// A bare call of a realm global whose getter the program defines calls what
// the getter returns; the getter runs on each read.
class Made { k = 1; }
let hits = 0;
function mark() { hits += 100; return 0; }
function made() { mark(); return new Made(); }
Object.defineProperty(globalThis, "Reflect", { get: () => { hits += 1; return made; }, configurable: true });
const v: any = (Reflect as any)();
console.log(hits, v.k, v instanceof Made);
Object.defineProperty(globalThis, "Map", { get: () => made, configurable: true });
const w: any = (Map as any)();
console.log(hits, w.k);
