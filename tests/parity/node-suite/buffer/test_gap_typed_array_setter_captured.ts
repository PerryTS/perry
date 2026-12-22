// the setter reaches the buffer without this.buffer: a captured owner
const A = new Float64Array(64); const keys = [1, 2, 3]; let log = "";
Object.defineProperty(Object.getPrototypeOf(Float64Array.prototype), "undefined", { configurable: true, set(v: any) { log += "s" + v; structuredClone(A.buffer, { transfer: [A.buffer] }); } });
function w(i: number, v: number) { const k: any = keys[i]; A[k] = v; }
w(1, 2.5); let s = 0; for (let i = 0; i < 64; i++) s += A[i];
w(9, 1); let t = 0; for (let i = 0; i < 64; i++) t += (A[i] ?? 100);
console.log(log, s, t, A.length);
