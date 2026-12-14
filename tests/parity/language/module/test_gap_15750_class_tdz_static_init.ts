// #15750: the outer binding of a class stays in its dead zone until its static
// fields and blocks have run; the class body itself reads the inner binding.
function outer() {
  return typeof C;
}
function attempt(f: () => unknown) {
  try {
    return f();
  } catch (e: any) {
    return e.constructor.name + ": " + e.message;
  }
}
class C {
  static inner = typeof C;
  static field = attempt(outer);
  static block: unknown;
  static {
    C.block = attempt(outer);
  }
}
console.log(C.inner, "|", C.field, "|", C.block, "|", outer());
export {};
