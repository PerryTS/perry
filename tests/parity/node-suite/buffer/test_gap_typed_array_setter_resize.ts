const b = new ArrayBuffer(16, {maxByteLength:32});
const a: any = new Uint16Array(b);
Object.defineProperty(Uint16Array.prototype, "mark", {
  set(v:number) { b.resize(v); }
});
a[4] = 123;
console.log(a.length, a[4]);
a.mark = 6;
console.log(a.length, a[4]);
