// #15750: a class declaration's binding is in its dead zone until the
// declaration runs, for a read in top-level code and in a function called
// before it; reads after it, and the class's own body, see the class.
function early() {
  return typeof C;
}
function report(label: string, f: () => unknown) {
  try {
    console.log(label, f());
  } catch (e: any) {
    console.log(label, e.constructor.name + ": " + e.message);
  }
}
report("function", early);
report("direct", () => typeof C);
report("new", () => new C());
class C {
  static self = C.name;
  static make() {
    return new C();
  }
}
report("after", early);
console.log(C.self, C.make() instanceof C);
export {};
