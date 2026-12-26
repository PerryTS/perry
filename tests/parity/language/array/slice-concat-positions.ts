// The result of slice and concat holds each value at its index: every call
// below runs the method of the class that stands there.
class A { v = 1; f() { return 'A' + this.v; } }
class B { w = 'x'; v = 2; f() { return 'B' + this.v + this.w; } }
class C { u = 9; f() { return 'C' + this.u; } }
const never = (x: any) => (process.argv.length > 99 ? x : undefined);
const show = (x: any): string =>
  x === undefined ? 'undefined' : Array.isArray(x) ? '[' + x.map(show).join() + ']' : typeof x === 'object' ? x.f() : String(x);

function limit(...r: any[]) {
  const a = r.length > 2 ? r.slice(0, 2) : r.concat(new Array(2 - r.length).fill(0));
  return show(a[0]) + ' ' + show(a[1]) + ' ' + show(a[2]);
}
console.log(limit(new A(), new B(), new C()), limit(new B(), new A()), limit(new C()));

function tail() {
  const a = Array.prototype.slice.call(arguments, 1);
  return a[0].f() + a.length;
}
console.log((tail as any)(new A(), new B(), new C()));

const src: any[] = [new A(), new B(), new C()];
for (const [s, e] of [[0, undefined], [1, 2], [-1, undefined], [5, 9], [0, -1], [NaN, 2]] as any[]) {
  const a = src.slice(s, e);
  console.log(a.length, show(a[0]), show(a[1]));
}
const s0 = src.slice(0);
s0[0] = new C();
console.log(show(src[0]), show(s0[0]), show(s0[1]));
src[1] = new A();
console.log(show(src[1]), show(s0[1]));
const s1 = src.slice(1).slice(0, 1);
console.log(s1.length, show(s1[0]), show(s1[1]));

let w: any[] = [new A(), new B(), new C()];
let trace = '';
while (w.length) { trace += w[0].f(); w = w.slice(1); }
console.log(trace);
function walk(...r: any[]): string { return r.length ? r[0].f() + walk(...r.slice(1)) : '.'; }
console.log(walk(new C(), new B(), new A()));

const holes: any[] = [new A(), , new B()];
const h = holes.slice(0);
console.log(h.length, 1 in h, show(h[0]), show(h[1]), show(h[2]));

const cut: any[] = [new A(), new B()];
cut.length = 1;
cut.push(new C());
console.log(show(cut.slice(0)[1]), show(cut.concat(new B())[2]));

const acc: any = [new A(), new B()];
Object.defineProperty(acc, 0, { get() { return new C(); } });
console.log(show(acc.slice(0)[0]), show(acc.slice(0)[1]));

class Sub extends Array<any> {}
const sub: any = new Sub();
sub.push(new A(), new B());
const ss = sub.slice(0, 1);
console.log(ss instanceof Sub, ss.length, show(ss[0]));

const px: any = new Proxy([new A(), new B()], { get(t: any, k: any) { return k === '0' ? new C() : t[k]; } });
console.log(show(px.slice(0)[0]), show(px.slice(0)[1]));

const one: any[] = [new A()];
const c1: any[] = one.concat([new B()], new C() as any, [[new A()]]);
console.log(c1.length, show(c1[0]), show(c1[1]), show(c1[2]), show(c1[3]));
if (never(1)) one.push(new C());
const c2: any[] = one.concat([new B(), new C()]);
console.log(c2.length, show(c2[0]), show(c2[1]), show(c2[2]));
const kept: any = [new B()];
kept[Symbol.isConcatSpreadable] = false;
const c3: any[] = one.concat(kept, new C() as any);
console.log(c3.length, c3[1] === kept, show(c3[1]), show(c3[2]));
const like: any = { length: 2, 0: new B(), 1: new C(), [Symbol.isConcatSpreadable]: true };
const c4: any[] = one.concat(like, new A() as any);
console.log(c4.length, show(c4[1]), show(c4[2]), show(c4[3]));
const many: any[] = [[new B()], new C()];
const c5: any[] = one.concat(...many);
console.log(c5.length, show(c5[1]), show(c5[2]));
const obj: any = { length: 1, 0: new B(), f() { return 'obj'; } };
const c6: any[] = Array.prototype.concat.call(obj, [new C()]);
console.log(c6.length, show(c6[0]), show(c6[1]));
