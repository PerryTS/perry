// new Map / Set / WeakMap / WeakSet (array) walk the array with its array
// iterator, which reads the length at every step: an adder that grows or
// shortens the source array is followed, as in node.

function report(name: string, f: () => any): void {
  let got: string;
  try {
    got = JSON.stringify(f());
  } catch (e: any) {
    got = "threw " + (e instanceof Error ? e.constructor.name + ": " + e.message : JSON.stringify(e));
  }
  console.log(name, got);
}

report("Map grows", () => {
  const src: any[] = [[0, "v0"]];
  class M extends Map<any, any> { set(k: any, v: any): any { if (src.length < 6) src.push([k + 1, "v" + (k + 1)]); return super.set(k, v); } }
  const m = new M(src);
  return [m.size, [...m.keys()], src.length];
});
report("Map shrinks", () => {
  const src: any[] = [[0, 0], [1, 1], [2, 2], [3, 3], [4, 4]];
  class M extends Map<any, any> { set(k: any, v: any): any { src.length = 2; return super.set(k, v); } }
  const m = new M(src);
  return [m.size, [...m.keys()]];
});
report("Map shrinks to the current index", () => {
  const src: any[] = [[0, 0], [1, 1], [2, 2], [3, 3]];
  class M extends Map<any, any> { set(k: any, v: any): any { if (k === 1) src.length = 1; return super.set(k, v); } }
  return [...new M(src).keys()];
});
report("Set grows", () => {
  const src: any[] = [0];
  class S extends Set<any> { add(v: any): any { if (src.length < 5) src.push(v + 1); return super.add(v); } }
  const s = new S(src);
  return [s.size, [...s]];
});
report("Set shrinks", () => {
  const src: any[] = [0, 1, 2, 3, 4, 5];
  class S extends Set<any> { add(v: any): any { if (v === 2) src.length = 3; return super.add(v); } }
  return [...new S(src)];
});
report("Set grows with holes", () => {
  const src: any[] = [0];
  class S extends Set<any> { add(v: any): any { if (src.length < 3) src[src.length + 1] = "far"; return super.add(v); } }
  return [...new S(src)];
});
const keys: object[] = [];
for (let i = 0; i < 6; i++) keys.push({ i });
report("WeakMap grows", () => {
  const src: any[] = [[keys[0], 0]];
  class M extends WeakMap<any, any> { set(k: any, v: any): any { if (src.length < 5) src.push([keys[src.length], src.length]); return super.set(k, v); } }
  const m = new M(src);
  return keys.map((k) => (m.has(k) ? m.get(k) : "-"));
});
report("WeakMap shrinks", () => {
  const src: any[] = keys.map((k, i) => [k, i]);
  class M extends WeakMap<any, any> { set(k: any, v: any): any { src.length = 2; return super.set(k, v); } }
  const m = new M(src);
  return keys.map((k) => m.has(k));
});
report("WeakSet grows", () => {
  const src: any[] = [keys[0]];
  class S extends WeakSet<any> { add(v: any): any { if (src.length < 4) src.push(keys[src.length]); return super.add(v); } }
  const s = new S(src);
  return keys.map((k) => s.has(k));
});
report("WeakSet shrinks", () => {
  const src: any[] = keys.slice();
  class S extends WeakSet<any> { add(v: any): any { src.length = 3; return super.add(v); } }
  const s = new S(src);
  return keys.map((k) => s.has(k));
});
report("Map, plain array", () => [...new Map([[1, "a"], [2, "b"], [1, "c"]])]);
report("Set, plain array", () => [...new Set([3, 1, 3, 2])]);
report("Map, hole", () => new Map([[1, 2], , [3, 4]] as any).size);
report("Set, hole", () => [...new Set([1, , 2] as any)]);
