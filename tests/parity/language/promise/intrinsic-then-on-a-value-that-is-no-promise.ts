// A value whose `then` is the intrinsic one, but that is no promise itself: the
// job calls it and rejects with its TypeError. A proxy in the prototype chain
// sees the read of `then` only, and nothing it throws leaves the resolve function.
class A<T> extends Promise<T> {}
const keep = A.resolve(1);
const mk = (log: string[]) => Object.create(new Proxy({}, { get(_t: any, k: any) { log.push(String(k)); if (k === "then") return Promise.prototype.then; if (k === "constructor") return Promise; throw new RangeError("trap " + String(k)); } }));
const a: string[] = [], b: string[] = [];
const p = new Promise(r => { try { r(mk(a)); console.log("resolve returned"); } catch (e: any) { console.log("escaped", e.message); } });
p.catch((e: any) => console.log("rejected", e.name));
Promise.resolve(1).then(() => mk(b)).catch((e: any) => console.log("handler result rejected", e.name));
setTimeout(() => console.log(a.join(), b.join()), 5);
const inherits: any = Object.create(keep);
try { Promise.prototype.then.call(inherits, () => 0); console.log("called"); } catch (e: any) { console.log("then", e.name); }
new Promise((r) => r(inherits)).then((v) => console.log("followed", v), (e) => console.log("inherits", e.name));
(async () => await inherits)().then((v) => console.log("awaited", v), (e) => console.log("await", e.name));
