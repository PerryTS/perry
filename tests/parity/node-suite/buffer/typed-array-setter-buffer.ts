const bytes = Buffer.alloc(3);
let calls = "";
Object.defineProperty(Uint8Array.prototype, "mark", {
  set(this: any, v: number) {
    calls += (this === bytes ? "b" : "?") + v;
  }
});
function write(k: any) { bytes[k] = 257; }
write(0);
write("mark");
console.log(calls, bytes[0], Object.hasOwn(bytes, "mark"));
