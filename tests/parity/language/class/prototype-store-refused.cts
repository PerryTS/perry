// A store on a class's prototype object where an object above it has the key: a
// read-only property refuses it, a setter takes it (ECMA-262 10.1.9.2).
{
  class A { go() { return 'A' } }
  Object.freeze(A.prototype);
  class B extends A {}
  B.prototype.go = function () { return 'B' };
  class C {}
  Object.defineProperty(C.prototype, 'go', { value: function () { return 'C' }, writable: false });
  class D extends C {}
  D.prototype.go = function () { return 'D' };
  class E {}
  Object.defineProperty(E.prototype, 'go', { set: function (f) { console.log('set') }, get: function () { return () => 'E' }, configurable: true });
  class F extends E {}
  F.prototype.go = function () { return 'F' };
  console.log(new B().go(), new D().go(), new F().go());
}
