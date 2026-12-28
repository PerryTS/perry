function mk(x: string) {
  let n = 0;
  class C {
    inc() { n++; return x + n; }
    first(f?: any) { const r = x; f?.(); return r + x; }
    both(f: any = null, z = f ? f() : "") { return x + n + z; }
  }
  return C;
}
const A = mk("a"), B = mk("b"); const a: any = new A(), b: any = new B();
const all = (o: any) => [o.first(), o.inc(), o.both()].join();
console.log(all(a), all(b));
for (const k of ["first", "both"]) console.log(k, b[k](() => all(a)), all(a), all(b));
for (const k of ["first", "both"]) console.log(k, b[k](() => a.first()), b[k](() => a.inc()), b[k](() => a.both()), all(a), all(b));
