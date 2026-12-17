// JSON.parse with a reviver walks every object value of the tree
// (InternalizeJSONProperty, ECMA-262 25.5.1.1), also a Proxy the reviver
// stored into a holder ahead of the walk: ownKeys (EnumerableOwnProperties),
// get of each key, the reviver with `this` = the Proxy, then defineProperty
// (CreateDataProperty of its result) or deleteProperty (an undefined
// result). An array target is read by its `length`. Compared with Node.
const log: string[] = [];
const traced = (target: any) =>
  new Proxy(target, {
    ownKeys(t) { log.push("ownKeys"); return Reflect.ownKeys(t); },
    get(t, k, r) { if (typeof k === "string") log.push("get " + k); return Reflect.get(t, k, r); },
    defineProperty(t, k, d) { log.push("define " + String(k) + "=" + String(d.value)); return Reflect.defineProperty(t, k, d); },
    deleteProperty(t, k) { log.push("delete " + String(k)); return Reflect.deleteProperty(t, k); },
  });
const run = (label: string, inner: any, drop: boolean) => {
  log.length = 0;
  const px = traced(inner);
  let placed = false;
  const r = JSON.parse("[0,0]", function (this: any, k: string, v: any) {
    if (k === "0" && !placed) { placed = true; this[1] = px; }
    if (this === px) log.push("reviver " + k);
    return drop && this === px ? undefined : v;
  });
  console.log(label, JSON.stringify(inner), Array.isArray(r), log.join(","));
};
run("object", { a: 1 }, false);
run("object drop", { a: 1, b: 2 }, true);
run("array", [7], false);
run("array drop", [7, 8], true);
let threw = "";
try {
  JSON.parse("[\"first\",null]", function (this: any, _k: string, v: any) {
    if (v === "first") this[1] = new Proxy({ 0: null }, { defineProperty() { throw new Error("define-object"); } });
    return v;
  });
} catch (e) { threw = (e as Error).message; }
console.log("throws", threw);
