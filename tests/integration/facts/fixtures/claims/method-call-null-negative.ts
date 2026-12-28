// VFRECV1: `r.compute()` where `r` holds an instance of M, of its subclass S
// (which inherits `compute`) or null. The facts prove one body, M's
// `compute`, with a nullable receiver: the direct call tests the receiver
// first, and null takes the member read, which throws the TypeError. Under
// PERRY_FACTS_SABOTAGE=methodcall-wrong the certificate drops the nullable
// flag: the direct call has no test, and the check-mode witness in front of
// it must report that the receiver is no object ("proven method call").
// (Recursive, so that the call is not inlined.)
class M {
  v: number;
  constructor(v: number) {
    this.v = v;
  }
  compute(k: number): number {
    return this.v * k;
  }
}
class S extends M {
  w = 3;
}
function call(r: M | null, depth: number): number {
  if (depth > 0) return call(r, depth - 1);
  return r!.compute(2);
}
console.log(call(new M(5), 2));
console.log(call(new S(7), 2));
try {
  console.log(call(null, 2));
} catch (e: any) {
  console.log(e.name);
}
