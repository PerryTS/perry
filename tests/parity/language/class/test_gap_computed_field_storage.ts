// Fields around a computed-key field live inside the instance (#17828): every
// read and write reaches its own value, through a typed receiver, through
// `any` and in a subclass, also when the computed key names another field.
const key = "k" + 1, sym = Symbol("s"), names = ["y", "a", "x"], pick = (i: number) => names[i];
class Mid { x = 1; [key] = 10; y = 2; }
class Sym { x = 1; [sym] = 10; y = 2; }
class Known { x = 1; [Symbol.toStringTag] = "tag"; y = 2; }
class Many { [key] = 1; a = 2; ["m" + 2] = 3; b = 4; [sym] = 5; c = 6; ["m" + 3] = 7; d = 8; ["m" + 4] = 9; e = 10; }
class Later { x = 1; [pick(0)]: any = "computed"; y = 2; z = 3; }
class Earlier { x = 1; y = 2; [pick(2)]: any = "computed"; z = 3; }
class Priv { x = 1; #p = 5; [key] = 10; y = 2; #q = 6; z = 3; sum() { return this.x + this.#p + this.y + this.#q + this.z; } }
class Sub extends Mid { [sym] = "sub"; w = 5; own(n: number) { this.w += n; this.y -= n; return this.w + this.y + this.x; } }
class SubMany extends Many { f = 11; ["n" + 1] = 12; g = 13; }
class Undef { x: any; [key]: any; y: any; constructor(v: any) { this.y = v; } }
class Grow { [key] = 1; y = 2; constructor() { (this as any).late = 3; (this as any)["late" + 2] = 4; } }

function any(o: any, k: string) { let s = 0; for (let i = 0; i < 200; i++) { o[k] = i; s += o[k]; } return s; }
function anyY(o: any) { let s = 0; for (let i = 0; i < 200; i++) { o.y = i; s += o.y; } return s; }
const show = (o: any) => console.log(JSON.stringify(o), Reflect.ownKeys(o).map(String).join(), Object.values(o).map(String).join());
for (let r = 0; r < 3; r++) {
  const m = new Mid(), s = new Sym(), k = new Known(), n = new Many(), l = new Later(), e = new Earlier(), p = new Priv(), b = new Sub(), sm = new SubMany(), u = new Undef([r]), g = new Grow();
  let t = 0;
  for (let i = 0; i < 300; i++) { m.y = i; m.x += m.y; s.y += i; k.y = k.x + i; n.e += n.a; n.c = n.e; n.d++; l.y += 1; l.z += l.y; e.z += e.y; p.y = i; p.z += 1; t += b.own(1); sm.g += sm.f; sm.b = sm.g; }
  console.log(t, m.x, s.y, k.y, n.e, n.c, n.d, l.y, l.z, e.x, e.z, p.sum(), sm.g, sm.b, u.y[0], u.x, g.y);
  for (const o of [m, s, k, n, l, e, p, b, sm, u, g]) { show(o); if ("y" in o) console.log(anyY(o), any(o, "y"), (o as any).y); }
  (m as any).y = "text"; (n as any).e = { deep: r }; delete (s as any).x; delete (m as any)[key]; (b as any).extra = r; Object.freeze(l);
  try { l.y = 9; } catch (x: any) { console.log(x.constructor.name); }
  show(m); show(n); show(s); show(b); show(l); show({ ...n }); show(structuredClone({ ...m }));
}
const kept: Many[] = [];
for (let i = 0; i < 20000; i++) { const n = new Many(); n.e = i; n.a = i * 2; if (i % 500 === 0) kept.push(n); }
console.log(kept.map((n) => n.e + n.a + n.d).join());
