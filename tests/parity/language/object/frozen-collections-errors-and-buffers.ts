// The integrity level of a cell that keeps its own properties in a bag.
const attempt = (name: string, f: () => any) => {
  try {
    console.log(name, String(f()));
  } catch (e: any) {
    console.log(name, e.name);
  }
};
const make: Record<string, () => any> = {
  map: () => new Map([[1, 2]]),
  set: () => new Set([1]),
  error: () => new Error("m"),
  date: () => new Date(5),
  promise: () => Promise.resolve(1),
  arrayBuffer: () => new ArrayBuffer(2),
  dataView: () => new DataView(new ArrayBuffer(2)),
};
const key = Symbol("key");
for (const kind in make) {
  const o = make[kind]();
  o.p = 1;
  o[3] = 1;
  o[key] = 1;
  Object.freeze(o);
  attempt(kind + " delete string", () => delete o.p);
  attempt(kind + " delete index", () => delete o[3]);
  attempt(kind + " delete symbol", () => delete o[key]);
  attempt(kind + " set string", () => { o.p = 2; });
  if (kind !== "arrayBuffer" && kind !== "dataView") attempt(kind + " set index", () => { o[3] = 2; });
  attempt(kind + " set symbol", () => { o[key] = 2; });
  attempt(kind + " define", () => Object.defineProperty(o, "p", { value: 4 }));
  attempt(kind + " kept", () => [Reflect.deleteProperty(o, "p"), o.p, o[3], o[key], Object.isFrozen(o)]);
  const sealed = make[kind]();
  sealed.p = 1;
  sealed[key] = 1;
  Object.seal(sealed);
  attempt(kind + " sealed delete", () => delete sealed.p);
  attempt(kind + " sealed symbol", () => delete sealed[key]);
  attempt(kind + " sealed set", () => { sealed.p = 7; return sealed.p; });
}
const map = Object.freeze(new Map([["a", 1]]));
map.set("b", 2);
console.log(map.size, map.get("b"));
const error = Object.freeze(new Error("m"));
attempt("message", () => delete (error as any).message);
attempt("stack", () => delete (error as any).stack);
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(error, "message")));
