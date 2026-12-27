// A class evaluated inside a computed member of a class that is itself evaluated again.
const key = (s: string): any => s;
function make(k: string) {
  class A {
    #x = "x" + k;
    [key("c" + k)](o: any) { const In = class In { go(p: any) { return [#x in p, k].join(); } }; return new In().go(o); }
    get [key("g" + k)]() { class Named { v = k; } return new Named().v; }
  }
  return A as any;
}
const A = make("a"), B = make("b"), C = make("c");
for (const [k, K] of [["a", A], ["b", B], ["c", C]] as any) { const o = new K(); console.log(o["c" + k](o), o["c" + k](new B()), o["c" + k]({}), o["g" + k], o["c" + k](o)); }
