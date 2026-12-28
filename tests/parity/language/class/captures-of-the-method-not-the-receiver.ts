// Every kind of method reads the variables of its own class evaluation, whatever the receiver.
function mk(k: any) { class A { #x = k; v = 1; k() { return k; } self() { return A; } other(o: any) { return o.k(); } typed(o: A) { return o.k(); } px() { return this.#x; } opx(o: A) { return o.px(); } dflt(x = k) { return x; } async am(x = k) { await 0; return [x, k, this?.v]; } *gen(x = k) { yield x; yield k; } get acc() { return k; } } return A; }
function mk2(k: any) { let n = 0; class A { v = 1; k() { return k; } other(o: any) { return o.k(); } typed(o: A) { return o.k(); } dflt(x = k) { return x; } async am(x = k) { await 0; return [x, k, this?.v]; } *gen(x = k) { yield x; yield k; } get acc() { return k; } bump() { n++; return n + k; } cl() { return () => k; } } return A; }
for (const M of [mk, mk2]) { const A: any = M('1'), B: any = M('2'); const a = new A(), b = new B(); const P = A.prototype;
 console.log(a.other(b), a.typed(b), P.dflt.call(b), [...P.gen.call(b)], [...P.gen.call(undefined)], Object.getOwnPropertyDescriptor(P, 'acc')!.get!.call(b));
 if (a.opx) console.log(a.opx(b)); else console.log(P.bump.call(b), P.bump.call(undefined), a.bump(), b.bump(), P.cl.call(b)());
 P.am.call(b).then((r: any) => console.log(r)); P.am.call(undefined).then((r: any) => console.log(r)); }
class Sub extends (mk2('s') as any) { k() { return super.k() + '!'; } } console.log(new (Sub as any)().k(), (Sub.prototype as any).cl.call(new (mk2('z') as any)())());
const o: any = { __proto__: mk2('q').prototype }; console.log(o.k(), o.acc, o.bump());
console.log(Reflect.get(mk2('w').prototype, 'acc', new (mk2('zz') as any)()));
