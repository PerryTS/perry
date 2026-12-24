// a pure setter whose effect the loop must see: the store site is no quiet site
const A = new Uint8Array(8); const keys = [0, 1]; let lim: number[] = [1, 2, 3, 4]; let n = 0;
Object.defineProperty(Object.prototype, "undefined", { configurable: true, set(v: any) { lim.length = 2; n++; } });
function f() { let c = 0; for (let i = 0; i < lim.length; i++) { const k: any = keys[i]; A[k] = i + 1; c++; } return c; }
console.log(f(), n, lim.length, A.join());
