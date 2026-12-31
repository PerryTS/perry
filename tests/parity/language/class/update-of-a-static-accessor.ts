// `C.x++` on a static property that is no plain data property runs [[Get]] and
// [[Set]]: the accessor stays, also before the field of the same name.
class C { static x = 1; static n = 5n; }
C.x++; ++C.x; C.n++; console.log(C.x, C.n, C.x--, --C.x);
Object.defineProperty(C, "x", { get() { return 5; }, set(v: number) { console.log("set", v); }, configurable: true });
console.log(C.x++, ++C.x, C.x);
class I {
  static get k(): number { return 1; }
  static set k(v: number) { console.log("set", v); }
  static { console.log(I.k++, --I.k, I.k); }
  static k = 3;
}
console.log(I.k, ++I.k, I.k);
class R { static r = 1; static b = 7n; }
Object.defineProperty(R, "r", { writable: false });
try { R.r++; } catch (e: any) { console.log(e.name); }
Object.defineProperty(R, "b", { get() { return 9n; }, set(v: bigint) { console.log("set", v); } });
console.log(R.r, R.b++, ++R.b);
class D { static d = 1; }
delete (D as any).d;
console.log(D.d++, D.d);
