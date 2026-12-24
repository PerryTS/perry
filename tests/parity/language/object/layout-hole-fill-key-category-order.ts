// H1: filling a listed hole after a present key of the other category keeps
// OrdinaryOwnPropertyKeys order (integers, strings in creation order, symbols in creation order).
const N = +(process.argv[2] || 1000);
const S = Symbol.for('NextInternalRequestMeta');
const T = Symbol('t');
const U = Symbol('u');
const out = [];
const show = (tag, o) => {
  const fi = [];
  for (const k in o) fi.push(k);
  out.push(tag + ' keys=' + Object.keys(o).join(',') +
    ' own=' + Reflect.ownKeys(o).map(String).join(',') +
    ' syms=' + Object.getOwnPropertySymbols(o).map(String).join(',') +
    ' forin=' + fi.join(',') + ' json=' + JSON.stringify(o));
};
// a string late key (hole) with only a symbol stored after it
class A { constructor(f) { this.a = 1; if (f) this.late = 0; } }
new A(true); new A(false);
const a1 = new A(false); a1[S] = 's'; a1.late = 2; show('a1', a1);
const a2 = new A(false); a2[S] = 's'; a2[T] = 't'; a2.late = 2; a2.z = 3; show('a2', a2);
// a string after the hole, then the fill: the fill enumerates last among strings
const a3 = new A(false); a3[S] = 's'; a3.y = 1; a3.late = 2; show('a3', a3);
// two string holes, filled in reverse order, symbols in between
class B { constructor(f) { this.a = 1; if (f) { this.p = 0; this.q = 0; } } }
new B(true); new B(false);
const b1 = new B(false); b1[T] = 1; b1.q = 2; b1[U] = 3; b1.p = 4; show('b1', b1);
const b2 = new B(false); b2[U] = 1; b2.p = 2; b2[T] = 3; b2.q = 4; show('b2', b2);
// a symbol late key (hole) with strings stored after it
class C { constructor(f) { this.a = 1; if (f) this[T] = 0; this.b = 2; } }
new C(true); new C(false);
const c1 = new C(false); c1.c = 3; c1[U] = 4; c1[T] = 5; show('c1', c1);
const c2 = new C(false); c2[T] = 5; c2[U] = 4; show('c2', c2);
// delete, then re-add (string and symbol), with the other category after it
const d1 = new A(true); d1[S] = 's'; delete d1.late; show('d1a', d1); d1.late = 9; show('d1b', d1);
const d2 = new A(true); d2[S] = 's'; d2[T] = 't'; delete d2[S]; d2.k = 1; d2[S] = 'again'; show('d2', d2);
const d3 = new A(false); d3[S] = 1; d3.late = 1; delete d3.a; d3.a = 2; show('d3', d3);
// integer keys stay first, ascending
const e1 = new A(false); e1[S] = 1; e1[2] = 'two'; e1.late = 1; e1[0] = 'zero'; show('e1', e1);
// plain literal with a symbol, then strings
const f1 = { x: 1 }; f1[S] = 1; f1.y = 2; delete f1.x; f1.x = 3; show('f1', f1);
// hot loop: the request shape (string fill after a symbol), read back
let n = 0;
for (let i = 0; i < N; i++) {
  const o = new A(false);
  o[S] = i;
  o.late = i;
  n += o.late + o.a + (o[S] === i ? 1 : 0);
}
out.push('n=' + n);
console.log(out.join('\n'));
