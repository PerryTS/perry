// A program that redefines or deletes a global after an early read sees its
// own binding from then on; the early object stays what it was.
const earlyMap = Map;
const earlyMath = Math;
const earlySet = Set;
const g = globalThis as any;
class FakeMap {}
g.Map = FakeMap;
console.log("Map now fake:", Map === FakeMap, earlyMap !== Map, new earlyMap([[1, 2]]).get(1));
const myMath = { tag: "mine" };
Object.defineProperty(globalThis, "Math", { value: myMath, writable: true, configurable: true });
console.log("Math now mine:", (Math as any).tag, earlyMath !== Math, earlyMath.max(1, 2));
delete g.Set;
console.log("Set deleted:", typeof g.Set, "Set" in globalThis, earlySet.name);
g.Map = earlyMap;
console.log("Map restored:", Map === earlyMap, new Map([[3, 4]]).get(3));
