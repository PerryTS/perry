// #10925 -- a `SharedArrayBuffer` must not have its kind decided by the bytes that happen to sit in
// front of it.
const sabs: any[] = [];
for (let i = 0; i < 8; i++) sabs.push(new SharedArrayBuffer(24));
for (const s of sabs) new Uint8Array(s)[16] = 1;
console.log("isArray", sabs.map((s) => Array.isArray(s)).join(","));
console.log("brand", Object.prototype.toString.call(sabs[3]));
console.log("json", JSON.stringify(sabs[3]));
