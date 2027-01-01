// A getter can change what is being written: each walk still gives what it held,
// and a graph without end is refused.
import v8 from "node:v8";
const copy = (x: any): any => v8.deserialize(v8.serialize(x));
const run = (name: string, f: () => any) => {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e.name + ": " + e.message); }
};
const withGetter = (change: () => void): any => ({ get x() { change(); return 1; } });

run("inner getter deletes", () => { const o: any = { a: withGetter(() => { delete o.b; }), b: 2, c: 3 }; return copy(o); });
run("inner getter deletes the first", () => { const o: any = { z: 0, a: withGetter(() => { delete o.z; }), b: 2, c: 3 }; return copy(o); });
run("inner getter changes", () => { const o: any = { a: withGetter(() => { o.b = 7; o.n = 1; }), b: 2, c: 3 }; return copy(o); });
run("inner getter adds", () => { const o: any = { a: withGetter(() => { o.n = 1; }), b: 2 }; return Object.keys(copy(o)).join(); });
run("index keys", () => { const o: any = { 0: withGetter(() => { delete o[1]; }), 1: 5, 2: 6, z: 1 }; return copy(o); });
run("map entry deleted", () => { const m = new Map<any, any>(); m.set(1, withGetter(() => { m.delete(1); m.delete(2); })); m.set(2, "two"); m.set(3, "three"); return copy(m); });
run("map cleared", () => { const m = new Map<any, any>(); m.set(1, withGetter(() => m.clear())); m.set(2, "two"); return copy(m); });
run("map grows", () => { const m = new Map<any, any>(); m.set(1, withGetter(() => { for (let i = 9; i < 99; i++) m.set(i, i); })); m.set(2, "two"); return copy(m); });
run("set cleared", () => { const s = new Set<any>(); s.add(withGetter(() => s.clear())); s.add("two"); s.add("three"); return copy(s); });
run("array grows", () => { const a: any[] = [withGetter(() => { for (let i = 0; i < 500; i++) a.push(i); }), 2, 3]; return copy(a); });
run("array with a name grows", () => { const a: any = [withGetter(() => { for (let i = 0; i < 500; i++) a.push(i); }), 2]; a.name = "n"; return copy(a); });
run("array with holes grows", () => { const a: any[] = [withGetter(() => { for (let i = 0; i < 500; i++) a.push(i); }), , 3]; return copy(a); });
run("array shrinks", () => { const a: any[] = [withGetter(() => { a.length = 1; }), 2, 3]; return copy(a).length; });
run("element getter that throws", () => { const a: any[] = [1, 2]; Object.defineProperty(a, 0, { get() { throw new RangeError("mine"); }, enumerable: true }); return copy(a); });
const chain = (): any => ({ get x() { return chain(); } });
const tree = (): any => ({ get x() { return tree(); }, get y() { return tree(); } });
run("chain without end", () => copy(chain()));
run("tree without end", () => copy(tree()));
run("list without end", () => { const list = (): any => [withList()]; const withList = (): any => ({ get x() { return list(); }, get y() { return list(); } }); return copy(list()); });
