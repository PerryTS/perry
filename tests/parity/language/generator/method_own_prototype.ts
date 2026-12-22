// A generator or async generator method owns its `prototype` however its key
// is written and whatever its [[Prototype]] is linked to.
const S = Symbol('s'), T = Symbol('t');
const GP: any = Object.getPrototypeOf(Object.getPrototypeOf(function* () {}).prototype) && Object.getPrototypeOf(function* () {}).prototype;
const AGP: any = Object.getPrototypeOf(async function* () {}).prototype;
const k = ['comp', 'acomp', 'pk'];
class C {
  *plain() { yield 1; } async *aplain() { yield 1; }
  *[k[0]]() { yield 1; } async *[k[1]]() { yield 1; }
  *[S]() { yield 1; } async *[T]() { yield 1; }
  static *st() { yield 1; } static async *ast() { yield 1; }
  static *[S]() { yield 1; } static async *[T]() { yield 1; }
  *#priv() { yield 1; } static *#spriv() { yield 1; }
  privs() { return [this.#priv, C.#spriv]; }
  async am() {} m() {} get g() { return 1; } static async sam() {}
  *'quoted-name'() { yield 1; } *42() { yield 1; }
}
const o: any = { *plain() { yield 1; }, async *aplain() { yield 1; }, *[k[0]]() { yield 1; }, async *[k[1]]() { yield 1; }, *[S]() { yield 1; }, async *[T]() { yield 1; }, m() {}, async am() {}, *['a' + 'b']() { yield 1; } };
function* gd() { yield 1; } async function* agd() { yield 1; }
const ge = function* named() { yield 1; }, age = async function* () { yield 1; };
const [p1, p2] = new C().privs();
const P: any = C.prototype;
const list: [string, any, any][] = [
  ['C.plain', P.plain, GP], ['C.aplain', P.aplain, AGP], ['C.comp', P.comp, GP], ['C.acomp', P.acomp, AGP],
  ['C[S]', P[S], GP], ['C[T]', P[T], AGP], ['C.st', (C as any).st, GP], ['C.ast', (C as any).ast, AGP],
  ['C static[S]', (C as any)[S], GP], ['C static[T]', (C as any)[T], AGP], ['priv', p1, GP],
  ['quoted', P['quoted-name'], GP], ['42', P[42], GP],
  ['o.plain', o.plain, GP], ['o.aplain', o.aplain, AGP], ['o.comp', o.comp, GP], ['o.acomp', o.acomp, AGP], ['o[S]', o[S], GP], ['o[T]', o[T], AGP], ['o.ab', o.ab, GP],
  ['gd', gd, GP], ['agd', agd, AGP], ['ge', ge, GP], ['age', age, AGP],
];
const dyn = 'proto' + 'type';
function t(f: () => any) { try { return f(); } catch (e: any) { return e.name; } }
const D = (f: any) => { const d: any = Object.getOwnPropertyDescriptor(f, 'prototype'); return d && [d.writable, d.enumerable, d.configurable, d.value === f.prototype]; };
for (const [n, f, base] of list) {
  console.log(n, f.prototype === base, Object.getPrototypeOf(f.prototype) === base, f.prototype === f.prototype, f[dyn] === f.prototype,
    Reflect.get(f, 'prototype') === f.prototype, Reflect.get(f, dyn, {}) === f.prototype,
    Object.getPrototypeOf(f()) === f.prototype, f() instanceof f, Object.hasOwn(f, 'prototype'), 'prototype' in f,
    Object.getOwnPropertyNames(f).join(), JSON.stringify(D(f)), Object.keys(f).join(), Reflect.ownKeys(f.prototype).length);
}
// presence before any read, per fresh function
const fresh = (u: any = {}) => ({ *[k[0]](): any { yield 1; if (u.z) yield u; }, async *[k[1]](): any { yield 1; if (u.z) yield u; }, *[S](): any { yield 1; if (u.z) yield u; } }) as any;
console.log(Object.hasOwn(fresh().comp, 'prototype'), 'prototype' in fresh().acomp, Object.getOwnPropertyNames(fresh()[S]).join(), JSON.stringify(D(fresh().comp)));
{ const { prototype } = fresh().comp; console.log(prototype === GP, Object.getPrototypeOf(prototype) === GP); }
// stores
for (const key of ['comp', 'acomp', S] as any[]) {
  const f = fresh()[key]; const X = { x: 1 }; f.prototype = X; console.log(f.prototype === X, Object.getPrototypeOf(f()) === X, f().x);
  const g = fresh()[key]; g.prototype = 5; console.log(g.prototype, Object.getPrototypeOf(g()) === (key === 'acomp' ? AGP : GP));
  const h = fresh()[key]; h.prototype = undefined; console.log(h.prototype, 'prototype' in h);
  const i = fresh()[key]; i.extra = 1; delete i.name; console.log(i.prototype === GP, Object.getPrototypeOf(i.prototype) === (key === 'acomp' ? AGP : GP), Object.getOwnPropertyNames(i).join());
  const j = fresh()[key]; Object.freeze(j); console.log(Object.getPrototypeOf(j.prototype) === (key === 'acomp' ? AGP : GP), t(() => { j.prototype = 1; return 'ok'; }));
  const l = fresh()[key]; Object.defineProperty(l, 'prototype', { value: X, writable: false }); console.log(l.prototype === X, t(() => { l.prototype = 1; return 'ok'; }), JSON.stringify(D(l)));
}
// links
for (const link of [{ prototype: 'inherited' }, null, function () {}, class {}, { get prototype() { return 'getter'; } }] as any[])
  for (const mk of [() => fresh().comp, () => fresh().acomp, () => gd, () => fresh()[S]]) {
    const f = mk(); const own = f === gd ? f.prototype : undefined; Object.setPrototypeOf(f, link);
    console.log(typeof f.prototype, own === undefined || own === f.prototype, Reflect.get(f, 'prototype') === f.prototype, f[dyn] === f.prototype);
  }
// no own prototype: inherits
const b = fresh().comp.bind(null), ab = agd.bind(null);
console.log(Object.hasOwn(b, 'prototype'), b.prototype === undefined, ab.prototype === AGP, 'prototype' in b);
for (const f of [P.m, P.am, (C as any).sam, o.m, o.am, async () => {}, () => {}, async function () {}] as any[]) { f.zz = 1; console.log(f.prototype, 'prototype' in f, Object.hasOwn(f, 'prototype'), f[dyn]); }
{ const am: any = { async [k[0]]() {} }; Object.setPrototypeOf(am.comp, { prototype: 7 }); console.log(am.comp.prototype); }
{ const pr = new Proxy(fresh().comp, {}); console.log(Object.getPrototypeOf((pr as any).prototype) === GP); }
{ const ch = Object.create(fresh().comp); console.log(Object.getPrototypeOf(ch.prototype) === GP, Object.hasOwn(ch, 'prototype')); }
class Sub extends C {} console.log((Sub as any).st === (C as any).st, Object.getPrototypeOf((Sub as any).st.prototype) === GP);
{ const f: any[] = []; for (let i = 0; i < 300; i++) f.push(fresh().comp); const s = new Set(f.map((x) => x.prototype)); console.log(s.size, f.every((x) => Object.getPrototypeOf(x.prototype) === GP && s.has(x.prototype))); }
