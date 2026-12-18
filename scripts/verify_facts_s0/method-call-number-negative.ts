// VFRECV1: `r.m()` where `r` holds an instance of M or a Number. The facts
// prove no direct call (a Number's `m` is absent, the call throws the
// TypeError). Under PERRY_FACTS_SABOTAGE=methodcall-wrong the call is
// certified for M's `m` with no receiver test: the check-mode witness in
// front of the direct call must report that the receiver is no object
// ("proven method call").
// (Recursive, so that the call is not inlined.)
class M {
  v = 4;
  m(): number {
    return this.v + 1;
  }
}
function call(r: any, depth: number): number {
  if (depth > 0) return call(r, depth - 1);
  return r.m();
}
console.log(call(new M(), 2));
try {
  console.log(call(5, 2));
} catch (e: any) {
  console.log(e.name);
}
