function f(x: number) { return x; }
const args = {
  get length() { console.log("length"); return 1; },
  get 0() { console.log("first"); return 7; },
};
console.log(f.apply(null, args as any));
