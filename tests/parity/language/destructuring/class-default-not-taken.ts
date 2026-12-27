// A class that is a default gives its name to the target, and the target holds
// it only when the default was taken: new, static members, instanceof and
// extends use the value.
class Base { base() { return "base"; } }
class Other extends Base { static tag = "other"; static make() { return "other.make"; } hi() { return "other.hi"; } }
const src: any = { p: Other, q: { r: Other } };
let out: any[] = [];
// arrays
let a: any;
[a = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } }] = [Other];
out.push("arr", new a().hi(), a.tag, a.make(), a.name, new Other() instanceof a, a.prototype.hi === Other.prototype.hi);
class SubA extends a { }
out.push(new (SubA as any)().hi(), (SubA as any).tag, new SubA() instanceof Other);
let a2: any;
[a2 = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } }] = [];
out.push(new a2().hi(), a2.tag, a2.make(), a2.name, new Other() instanceof a2, new a2() instanceof a2);
class SubA2 extends a2 { }
out.push(new (SubA2 as any)().hi(), (SubA2 as any).tag);
// object long form, shorthand, nested
let b: any, p: any, r: any, n: any;
({ p: b = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } } } = src);
out.push("obj", new b().hi(), b.tag, b.make(), b.name, new Other() instanceof b);
class SubB extends b { }
out.push(new (SubB as any)().hi());
({ p = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } } } = src);
out.push("short", new p().hi(), p.tag, p.make(), p.name, new Other() instanceof p);
class SubP extends p { }
out.push(new (SubP as any)().hi());
({ q: { r = class { static tag = "D"; hi() { return "D.hi"; } } } } = src);
out.push("nested", new r().hi(), r.tag, r.name, new Other() instanceof r);
[[n = class { static tag = "D"; hi() { return "D.hi"; } }]] = [[Other]];
out.push(new n().hi(), n.tag, n.name);
// declarations
const [d = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } }]: any = [Other];
out.push("decl", new d().hi(), d.tag, d.make(), d.name, new Other() instanceof d);
class SubD extends d { }
out.push(new (SubD as any)().hi());
const { e = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } } }: any = { e: Other };
out.push(new e().hi(), e.tag, e.make(), e.name, new Other() instanceof e);
const { e2 = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } } }: any = {};
out.push(new e2().hi(), e2.tag, e2.make(), e2.name, new e2() instanceof e2);
var { v = class { static tag = "D"; hi() { return "D.hi"; } } }: any = { v: Other };
out.push(new v().hi(), v.tag, v.name);
// parameters
function f(g: any = class { static tag = "D"; static make() { return "D.make"; } hi() { return "D.hi"; } }) {
  class S extends g { }
  return [new g().hi(), g.tag, g.make(), g.name, new Other() instanceof g, new (S as any)().hi()];
}
out.push("param", ...f(Other), ...f());
const h = ({ k = class { static tag = "D"; hi() { return "D.hi"; } } }: any) => [new k().hi(), k.tag, k.name, new Other() instanceof k];
out.push(...h({ k: Other }), ...h({}));
// in a function
function inner(x: any) {
  let w: any, z: any;
  [w = class { static tag = "D"; hi() { return "D.hi"; } }] = [x];
  ({ z = class { static tag = "D"; hi() { return "D.hi"; } } } = { z: x });
  class SW extends w { }
  return [new w().hi(), w.tag, w.name, new Other() instanceof w, new z().hi(), z.tag, z.name, new (SW as any)().hi()];
}
out.push("fn", ...inner(Other), ...inner(undefined));
for (const x of out) console.log(x);
