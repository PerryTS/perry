// Late keys of a literal added in another order by unknown keys, then full collections: the shapes the object passed
// through have no object of their own any more, and the named reads after the collections still find their keys.
const collect = (rounds: number) => {
  let keep: any[] = [];
  for (let r = 0; r < rounds; r++) { keep = []; for (let i = 0; i < 40000; i++) keep.push({ i, s: "x" + i }); }
  (globalThis as any).gc?.();
  return keep.length;
};
const make = (keys: any) => { const o: any = {}; for (const k of keys) o[k] = k; return [o, () => o.a + o.b + o.c + o.d]; };
const made: any[] = [make(["d", "c", "b", "a"]), make(["c", "a", "d", "b"]), make(["b", "0", "a", Symbol.for("s"), "d", "c"])];
console.log(collect(60), made.map((m) => m[1]()).join(), made.map((m) => Object.keys(m[0]).join("")).join());
const one = (keys: any) => {
  const o: any = {};
  for (const k of keys) o[k] = k;
  const n = collect(60);
  // A key added after the collection, then the reads.
  o.e = "e";
  return o.a + o.b + o.c + o.d + o.e + n;
};
console.log(one(["d", "c", "b", "a"]), one(["c", "a", "d", "b"]), one(["a", "b", "c", "d"]));
