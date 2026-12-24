// An imported class's instances get their keys in the order of the defining
// module's constructor, and a private or symbol-keyed field leaves the fields
// before it at their places, in every module.
import { Bare, Brand, Dyn, DynCtor, Mixed, MixedCtor, Priv, Root, Shadow, Tag, mixin } from "./fixtures/imported_fields.ts";

class SubDyn extends Dyn { c = 3; }
class SubMixed extends Mixed { leaf = 1; }
class SubPriv extends Priv { d = 5; #q = 6; e = 7; tail() { return this.d + this.#q + this.e; } }
class SubBrand extends Brand { c = 3; #n() { return this.c; } n() { return this.#n() + this.a; } }
class SubTag extends Tag { d = 4; ab() { return super.ab() + this.d; } }
class Local extends mixin(Root) { own = 1; }
class LocalPriv { x = 1; y = 0.5; #z = 2; w: any = 3; z() { return this.#z + this.x + this.y; } }
class LocalTag { x = 1; [Symbol.toStringTag] = "L"; y = 2; xy() { return this.x + this.y; } }

const show = (name: string, o: any) => console.log(name, Object.keys(o).join(), JSON.stringify(o));
show("dyn", new Dyn());
show("dynCtor", new DynCtor(7));
show("subDyn", new SubDyn());
show("mixed", new Mixed());
show("mixedCtor", new MixedCtor());
show("subMixed", new SubMixed());
show("local", new Local());
show("bare", new Bare());
const seen: string[] = [];
for (const k in new SubMixed()) seen.push(k);
console.log(seen.join());

for (let i = 0; i < 3; i++) {
  const p = new Priv(), s = new SubPriv();
  for (let k = 0; k < 50; k++) { p.a += k; p.b = p.a; s.a += p.b; s.d += 1; p.c += 1; }
  console.log(p.a, p.b, p.c, p.sum(), p.bump(), p.a, p.b, p.c, s.a, s.d, s.e, s.tail(), s.sum(), Priv.has(s), Priv.has({}));
  p.b = "text"; s.b = { deep: i }; s.a = NaN; p.a = -0;
  console.log(p.sum(), Object.is(p.a, -0), s.b.deep, s.a, s.c, JSON.stringify([p, s]));
}
for (const v of [1, 2.5, NaN, Infinity, -0, "s", null, undefined, [1], 1n]) {
  const b = new Brand(), s = new SubBrand(), l = new LocalPriv();
  b.a = 3; b.b = v; s.b = v; s.a = 0.25; l.w = v; l.x += 2;
  console.log(b.a, String(b.b), String(b.g(v)), b.m(2), String(s.b), s.a, s.c, s.n(), s.m(4), String(l.w), l.x, l.y, l.z());
}
{
  const t = new Tag(), s = new SubTag(), l = new LocalTag(), h: any = new Shadow();
  let n = 0;
  for (let k = 0; k < 100; k++) { t.a++; s.b++; l.x++; n += t.ab() + s.ab() + l.xy(); }
  console.log(n, t.all(), s.all(), t.c, s.d, l.y, String(t), String(s), String(l), h.ab(), h.a);
  show("tag", t); show("subTag", s);
  (t as any).ab = () => -1;
  console.log(t.ab(), new Tag().ab());
}
// A base that returns another object: the private field lands on that object.
class Other { constructor(o: any) { return o; } }
class Stamp extends (Other as any) { #s = 9; static read(o: any) { return o.#s; } }
const target = new Brand();
new Stamp(target);
target.a = 8; target.b = "after";
console.log(Stamp.read(target), target.a, target.b, target.m(2), JSON.stringify(target));
