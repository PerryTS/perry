// What a rejected class field definition says.
class R { constructor(f: number) { const o: any = this;
  if (f === 1) Object.preventExtensions(o); if (f === 2) Object.freeze(o); if (f === 3) Object.defineProperty(o, "k", { value: 1 });
  if (f === 4) return new Proxy(o, { defineProperty: () => false }); if (f === 5) return Object.preventExtensions([]) as any; if (f === 6) return Object.freeze([1]) as any; } }
class S extends R { k = 2; }
class Computed extends R { ["dyn" + 1] = 3; }
class Index extends R { 0 = 4; }
class Sy extends R { [Symbol.iterator] = 2; }
for (let f = 0; f < 7; f++) for (const K of [S, Computed, Index, Sy] as any[]) try { new K(f); console.log(f, K.name, "ok"); } catch (e: any) { console.log(f, K.name, e.name, e.message); }
const refuse = new Proxy({}, { defineProperty: () => false });
try { Object.defineProperty(refuse, "x", { value: 1 }); } catch (e: any) { console.log(e.name, e.message); }
console.log(Reflect.defineProperty(refuse, "x", { value: 1 }));
