// DECISIONS 217: an object key converted to "__proto__" stops a default build
// before a typed-array store can reach the inherited __proto__ setter.
const key = { toString() { return ["__pro", "to__"].join(""); } };
function put(t: any, k: any, v: any): void { t[k] = v; }
const t: any = new Uint8Array(2);
const p: any = Object.create(Uint8Array.prototype);
put(t, key, p);
console.log("relinked", Object.getPrototypeOf(t) === p);
