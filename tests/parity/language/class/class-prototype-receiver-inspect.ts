class A { v = 1; get acc(): number { return this.v; } }
class B extends A { w = 2; name(): string { return "B"; } }
class C extends B {}
(A.prototype as any).v = 3;
console.log(A.prototype, B.prototype, C.prototype, new C());
console.log([B.prototype], { p: C.prototype }, String(B.prototype), Object.prototype.toString.call(C.prototype));
class E extends Error {}
console.log(E.prototype instanceof Error, E.prototype.name, String(E.prototype));
