// VFSUITE1: `r.size = n` where `r` holds an instance of G or null. The
// facts prove the store calls one setter, G's `size`, with a nullable
// receiver: the direct setter call tests the receiver first, and null
// takes the member store, which throws the TypeError. Under
// PERRY_FACTS_SABOTAGE=accessorcall-wrong the claim drops the nullable
// flag: the direct call has no test, and the check-mode witness in front of
// it must report that the receiver is no object ("proven accessor call").
// (Recursive, so that the store is not inlined.)
class G {
  v = 0;
  set size(n: number) {
    this.v = n * 3;
  }
}
function write(r: G | null, n: number, depth: number): void {
  if (depth > 0) return write(r, n, depth - 1);
  r!.size = n;
}
const g = new G();
write(g, 7, 2);
console.log(g.v);
try {
  write(null, 1, 2);
} catch (e: any) {
  console.log(e.name);
}
