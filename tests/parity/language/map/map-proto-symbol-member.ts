// A symbol-keyed member the program adds to Map.prototype / Set.prototype
// (DEC 250 admits adds on the collection prototypes) is inherited by every
// Map / Set: [[Get]] walks the instance [[Prototype]].
const mine = Symbol("mine");
const MP: any = Map.prototype;
const SP: any = Set.prototype;
MP[mine] = "on-map";
SP[mine] = "on-set";
const m: any = new Map([[1, 2]]);
const s: any = new Set([1]);
console.log(m[mine], Reflect.get(m, mine), mine in m, Object.getOwnPropertySymbols(m).length);
console.log(s[mine], Reflect.get(s, mine), mine in s);
class SubMap extends Map {}
console.log((new SubMap() as any)[mine]);
const getter = Symbol("getter");
Object.defineProperty(MP, getter, { get() { return this === m ? "receiver" : "other"; }, configurable: true });
console.log(m[getter]);
m[mine] = "own";
console.log(m[mine], new Map() instanceof Map && (new Map() as any)[mine]);
console.log(m[Symbol.iterator] === Map.prototype.entries, s[Symbol.iterator] === Set.prototype.values);
console.log(JSON.stringify([...m]), JSON.stringify([...s]), m[Symbol.toStringTag], s[Symbol.toStringTag]);
delete MP[mine];
console.log((new Map() as any)[mine]);
