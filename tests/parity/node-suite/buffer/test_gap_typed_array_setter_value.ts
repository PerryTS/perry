let seen = "";
Object.defineProperty(Uint8Array.prototype, "mark", {
  set(v: any) { seen += typeof v + "/" + String(v) + ","; }
});
function write(a: Uint8Array, key: any, i: number) {
  const x = a[i];
  a[key] = x;
}
const a = new Uint8Array(8);
a[1] = 4;
write(a, "mark", 1);
write(a, "mark", 99);
console.log(seen);
