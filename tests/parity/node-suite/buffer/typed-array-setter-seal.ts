Object.defineProperty(Uint32Array.prototype, "undefined", {
  set(this: Uint32Array, v: number) { (this.buffer as any).transfer(); }
});
function probe(i: number) {
  const keys = new Uint8Array(1);
  const a = new Uint32Array(16);
  a[1] = 42;
  a[keys[i]] = 5;
  console.log(a.length, a[1]);
}
probe(0);
probe(2);
