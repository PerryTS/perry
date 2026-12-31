// A static field defines its property, so it replaces a static accessor of the
// same name, and runs no setter.
class A { static get k() { return 1; } static k = 3; }
console.log(A.k, JSON.stringify(Object.getOwnPropertyDescriptor(A, "k")));
class B { static set k(v: number) { console.log("set", v); } static k = 3; }
console.log((B as any).k, JSON.stringify(Object.getOwnPropertyDescriptor(B, "k")));
class C { static k = 3; static get k() { return 1; } }
console.log(C.k); (C as any).k = 9; console.log(C.k);
class D { static k() { return 1; } static k = 4; }
console.log(D.k);
class E { static get ["x" + "y"]() { return 1; } static xy = 5; }
console.log((E as any).xy);
class F { static get #p() { return 1; } static get k() { return this.#p; } static k; }
console.log(F.k, Object.keys(F));
class G extends A { static get k() { return 7; } }
console.log(G.k);
class H { static get "a-b"() { return 1; } static "a-b" = 6; static get 1() { return 1; } static 1 = 2; }
console.log((H as any)["a-b"], H[1]);
const o = (() => class { static get k() { return 1; } static k = 3; })();
console.log(o.k);
class I { static get k() { return 1; } static { console.log("block", I.k); } static k = 3; static { console.log("after", I.k); I.k = 8; } }
console.log(I.k); I.k++; console.log(I.k);
class J { static get k() { return 1; } static set k(v) {} static k = 3; }
J.k = 10; console.log(J.k, delete (J as any).k, J.k);
