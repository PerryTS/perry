// inherited setter "undefined" transfers the receiver buffer
const A = new Uint16Array(64); const keys = [1, 2, 3];
let hits = 0;
Object.defineProperty(Object.getPrototypeOf(Uint16Array.prototype), "undefined", { configurable: true, set(this: any, v: any) { hits++; if (this instanceof Uint16Array) (this.buffer as any).transfer(); } });
function w(i: number, v: number) { const k: any = keys[i]; A[k] = v; }
w(0, 5); console.log(A[1], A.length);
w(7, 9); console.log(hits, A.length, A[1], A[63]);
