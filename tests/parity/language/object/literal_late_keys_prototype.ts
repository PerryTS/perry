// An object literal whose late keys came from unknown keys becomes a prototype: its own named reads, and the reads
// through the object that inherits from it, after the keys came in order, out of order, and beside an index key or a symbol.
const S: any = Symbol("s");
const run = (keys: any) => {
  const o: any = {};
  for (const k of keys) o[k] = String(k);
  const before = o.a + o.b;
  const child: any = Object.create(o);
  child.own = 1;
  const marked = o.a + o.b + child.a + child.b;
  o.c = "c";
  o.a = "A";
  return [before, marked, o.a + o.b + o.c, child.a + child.b + child.c, Reflect.ownKeys(o).map(String).join()].join(" ");
};
for (const keys of [["a", "b"], ["b", "a"], ["a", "b", "0"], ["b", "a", "0"], ["0", "b", "a"], ["a", S, "b"], ["b", S, "a"], ["b", "0", S, "a"]]) console.log(run(keys));
// Object.setPrototypeOf and a constructor's prototype property mark it as well.
const other = (keys: any) => {
  const o: any = {};
  for (const k of keys) o[k] = k;
  const x: any = Object.setPrototypeOf({ z: 1 }, o);
  function F(this: any) {}
  F.prototype = o;
  const y: any = new (F as any)();
  return o.a + o.b + x.a + x.b + y.a + y.b + x.z;
};
console.log(other(["a", "b"]), other(["b", "a"]), other(["b", "0", "a"]));
