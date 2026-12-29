// VFRECV1: `r.describe()` where `r` holds an instance of A or of B, each
// with its own `describe`. The facts prove two bodies, so the call has no
// direct form. Under PERRY_FACTS_SABOTAGE=methodcall-wrong it is certified
// for the first class's body: the check-mode witness in front of the direct
// call must report that a B receiver's `describe` is another function
// ("proven method call").
// (Recursive, so that the call is not inlined.)
class A {
  describe(): string {
    return "A";
  }
}
class B {
  describe(): string {
    return "B";
  }
}
function call(r: A | B, depth: number): string {
  if (depth > 0) return call(r, depth - 1);
  return r.describe();
}
console.log(call(new A(), 2));
console.log(call(new B(), 2));
