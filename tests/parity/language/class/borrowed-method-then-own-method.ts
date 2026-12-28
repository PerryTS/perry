// A call that borrows a method leaves nothing behind for the next call on the same receiver.
function make(a: string, b: string) {
  let c = a + b;
  class A { first() { return a; } second() { return b; } both() { return a + c; } none() { return 1; } set(v: string) { c = v; } }
  return A as any;
}
const P = make("a1", "b1"), Q = make("a2", "b2");
const q = new Q();
function direct(o: any) { return [o.first(), o.second(), o.both()].join(); }
console.log(P.prototype.first.call(q), direct(q), P.prototype.second.call(q), direct(q), P.prototype.none.call(q), direct(q));
P.prototype.set.call(q, "zz"); console.log(P.prototype.both.call(q), direct(q), new P().both());
try { P.prototype.first.call(q, (() => { throw 1; })()); } catch {} console.log(direct(q));
