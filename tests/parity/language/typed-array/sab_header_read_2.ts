// #10925 -- a `SharedArrayBuffer` must not have its kind decided by the bytes that happen to sit in
// front of it.
const sabs: any[] = [];
for (let i = 0; i < 8; i++) sabs.push(new SharedArrayBuffer(24));
for (const s of sabs) { const u = new Uint8Array(s); u[16] = 7; u[20] = 64; }
let threw = 0;
for (const s of sabs) {
  try { Map.prototype.get.call(s, 1); } catch (e: any) { if (e instanceof TypeError) threw++; }
}
console.log("threw", threw);
console.log("keys", sabs.map((s) => Object.keys(s).length).join(","));
