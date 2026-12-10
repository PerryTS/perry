// A built-in function object's own keys live in its store; a key the store
// lacks continues at its [[Prototype]] (ECMA-262 clause 18, 10.1.8.1).
// Every read runs through a keyed site and a named site.
function rd(o: any, k: string): any {
  return o[k];
}
const out: string[] = [];
function log(tag: string, v: unknown): void {
  out.push(tag + "=" + (typeof v === "function" ? "fn" : String(v)));
}
// A built-in constructor read first through the keyed site.
log("WeakSet.prototype", typeof rd(WeakSet, "prototype"));
log("WeakSet.prototype.add", typeof rd(rd(WeakSet, "prototype"), "add"));
log("Promise.prototype.then", typeof rd(rd(Promise, "prototype"), "then"));
log("Proxy.prototype", rd(Proxy, "prototype"));
for (const k of ["prototype", "length", "name", "call", "apply", "bind", "foo", "constructor", "toString"]) {
  log("max." + k, rd(Math.max, k));
}
log("max.call===", Math.max.call === Function.prototype.call);
log("max.prototype", (Math.max as any).prototype);
log("max.length", Math.max.length);
log("max.name", Math.max.name);
log("parseInt.call===", rd(parseInt, "call") === Function.prototype.call);
log("Map.groupBy", rd(Map, "groupBy"));
log("Array.isArray", rd(Array, "isArray"));
log("Object.keys", rd(Object, "keys"));
// A static added to a built-in.
(Math.min as any).extra = 7;
log("min.extra", rd(Math.min, "extra"));
log("min.call===", rd(Math.min, "call") === Function.prototype.call);
// A deleted own key reads through to the chain.
delete (Math.floor as any).name;
log("floor.name", rd(Math.floor, "name") === "");
log("floor.name2", Math.floor.name === "");
// A moved [[Prototype]].
Object.setPrototypeOf(Math.max, { prototype: 5 });
log("max.prototype2", rd(Math.max, "prototype"));
log("max.call2", rd(Math.max, "call"));
log("max.prototype3", (Math.max as any).prototype === 5);
Object.setPrototypeOf(Math.round, null);
log("round.call", rd(Math.round, "call"));
log("round.length", rd(Math.round, "length"));
// Repeated reads at one site.
let n = 0;
for (let i = 0; i < 1000; i++) {
  if (rd(Math.ceil, "prototype") === undefined && rd(Math.ceil, "call") === Function.prototype.call) n++;
}
log("loop", n);
// A host function the realm does not mark (a built-in that cannot construct,
// whose base family still lists `prototype`) has no `prototype` and the read,
// `in` and has-own agree; so does the Proxy constructor (ECMA-262 28.2).
const hostFns: [string, any][] = [
  ["queueMicrotask", queueMicrotask],
  ["setTimeout", setTimeout],
  ["clearTimeout", clearTimeout],
  ["structuredClone", structuredClone],
  ["Proxy", Proxy],
];
for (const [n, f] of hostFns) {
  log(n + ".prototype", rd(f, "prototype"));
  log(n + ".in", "prototype" in f);
  log(n + ".own", Object.hasOwn(f, "prototype"));
  log(n + ".has", rd(f, "call") === Function.prototype.call);
}
console.log(out.join("\n"));
