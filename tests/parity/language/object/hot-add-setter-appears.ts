// A key-add site primed hot, then an inherited setter / non-writable property
// appears for its key: the next store must run the setter / be refused.
function F(this: any, v: number) { this.a = v; this.b = v + 1; }
class K { constructor(v: number) { (this as any).p = v; (this as any).q = v; } }
let s = 0;
for (let i = 0; i < 2000; i++) { const o = new (F as any)(i); s += o.b; const k: any = new K(i); s += k.q; }
const log: number[] = [];
Object.defineProperty((F as any).prototype, "b", { set(v: number) { log.push(v); }, configurable: true });
Object.defineProperty(K.prototype, "q", { set(v: number) { log.push(-v); }, configurable: true });
const f: any = new (F as any)(10);
const k: any = new K(20);
Object.defineProperty((F as any).prototype, "a", { value: 99, writable: false, configurable: true });
const logged = log.join(",");
const g: any = Object.create((F as any).prototype);
try { (F as any).call(g, 30); } catch (e) { log.push(-1); }
console.log(s, logged, Object.prototype.hasOwnProperty.call(f, "b"), Object.prototype.hasOwnProperty.call(k, "q"), f.a, Object.prototype.hasOwnProperty.call(g, "a"), g.a);
