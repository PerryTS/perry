// WebAssembly.Global.prototype.valueOf gives the global's value (a Number or a
// BigInt), and refuses any other receiver.
const G = (globalThis as any).WebAssembly.Global;
const counter = new G({ value: "i32", mutable: true }, 42);
const big = new G({ value: "i64" }, 5n);
const valueOf = G.prototype.valueOf;

console.log(counter.valueOf(), big.valueOf(), valueOf.call(counter), typeof big.valueOf());
console.log(counter + 1, counter * 2, `${valueOf.call(big)}`);
counter.value = 7;
console.log(valueOf.call(counter), counter > 6);
console.log(counter.valueOf() === undefined ? "undefined" : "a value", big.valueOf() + 1n);
for (const bad of [{}, undefined, 1, { valueOf() { return "user code ran"; }, value: 3 }] as any[]) {
  try {
    console.log("gave", valueOf.call(bad));
  } catch (e: any) {
    console.log(e.name);
  }
}
console.log(valueOf.name, valueOf.length);
