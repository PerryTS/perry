// VFSUITE1: `r.size` where `r` holds an instance of G or null. The facts
// prove the read calls one getter, G's `size`, with a nullable receiver:
// the direct getter call tests the receiver first, and null takes the
// member read, which throws the TypeError. Under
// PERRY_FACTS_SABOTAGE=accessorcall-wrong the claim drops the nullable
// flag: the direct call has no test, and the check-mode witness in front of
// it must report that the receiver is no object ("proven accessor call").
// (Recursive, so that the read is not inlined.)
class G {
  v: number;
  constructor(v: number) {
    this.v = v;
  }
  get size(): number {
    return this.v * 2;
  }
}
function read(r: G | null, depth: number): number {
  if (depth > 0) return read(r, depth - 1);
  return r!.size;
}
console.log(read(new G(5), 2));
try {
  console.log(read(null, 2));
} catch (e: any) {
  console.log(e.name);
}
