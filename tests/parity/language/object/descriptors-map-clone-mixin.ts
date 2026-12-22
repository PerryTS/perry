// clone and mixin patterns
class AA { ax = 1; }
class BB { bx = 2; }
class M { get a(): any { return new AA(); } set a(v: any) { (this as any)._a = v; } hi() { return "hi" + (this as any).n; } get b(): any { return new BB(); } }
class T { n = 1; }
Object.defineProperties(T.prototype, Object.getOwnPropertyDescriptors(M.prototype));
const t: any = new T(); t.a = 9;
console.log(t.a.ax, t.b.bx, t.hi(), t._a, t.constructor === M);
const src: any = { x: 1, o: new AA(), get g() { return this.x + 1; }, f() { return this.x; } };
const c1: any = Object.create(Object.getPrototypeOf(src), Object.getOwnPropertyDescriptors(src));
c1.x = 5; console.log(c1.x, c1.g, c1.f(), c1.o.ax, c1.o === src.o, src.x, src.g);
const c2: any = Object.defineProperties({}, Object.getOwnPropertyDescriptors(src)); c2.x = 7; console.log(c2.g, c2.o.ax, Object.keys(c2).join());
class Pt { x = 1; y = 2; get sum() { return this.x + this.y; } }
const p = new Pt(); const q: any = Object.create(Pt.prototype, Object.getOwnPropertyDescriptors(p)); q.x = 10;
console.log(q.sum, p.sum, q instanceof Pt, JSON.stringify(q));
const proto: any = Object.create(Object.prototype, Object.getOwnPropertyDescriptors(M.prototype)); const z: any = Object.create(proto); z.n = 4; console.log(z.hi(), z.a.ax, z.b.bx);
function mix(target: any, ...ms: any[]) { for (const m of ms) Object.defineProperties(target, Object.getOwnPropertyDescriptors(m.prototype)); return target; }
class M2 { two() { return 2; } get b(): any { return new AA(); } }
class W { n = 3; } mix(W.prototype, M, M2); const w: any = new W(); console.log(w.hi(), w.two(), w.b.ax, w.a.ax);
