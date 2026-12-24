// Object.prototype.__proto__ is an accessor WITH a setter: storing "__proto__"
// on a typed array relinks it. Such a store is never a quiet site.
const p: any = { tag: "P" };
const a: any = new Uint8Array(2);
a["__proto__"] = p;
console.log("literal", Object.getPrototypeOf(a) === p, a.tag, a.length);
const k = "__proto__";
const b: any = new Int16Array(3);
b[k] = p;
console.log("const key", Object.getPrototypeOf(b) === p, b.tag, b.length);
const views: any[] = [new Float64Array(1), new Uint32Array(2), new BigInt64Array(1)];
for (let i = 0; i < views.length; i++) views[i]["__proto__"] = p;
console.log("loop", views.map((v) => Object.getPrototypeOf(v) === p && v.tag === "P").join(","));
