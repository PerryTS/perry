// R-UNBORN-CALL: a Proxy-wrapped typed array is not a typed array cell; the
// call performs its Get through the trap and the builtin then throws on the
// proxy receiver (no dense body on a proxy).
const seen: string[] = [];
const p: any = new Proxy(new Uint8Array(4), {
  get(t, k, r) { seen.push(String(k)); return Reflect.get(t, k); },
});
try {
  p.fill(1);
  console.log("no throw");
} catch (e) {
  console.log("threw", e instanceof TypeError);
}
console.log(seen.join(","));
const q: any = new Proxy(new Uint32Array(2), {});
try {
  q.set([1]);
  console.log("no throw");
} catch (e) {
  console.log("threw", e instanceof TypeError);
}
console.log(Object.getPrototypeOf(q) === Uint32Array.prototype);
