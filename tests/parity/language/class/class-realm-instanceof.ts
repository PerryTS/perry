// CLASSREALM: instanceof on classes whose first use comes before any global.
class A {
  x = 1;
}
class B extends A {
  y = 2;
}
const b = new B();
console.log("b", b instanceof B, b instanceof A, b instanceof Object);
console.log("a", new A() instanceof B, ({} as any) instanceof A);
console.log("fn", A instanceof Function, B instanceof Function, A instanceof Object);
class Odd {
  static [Symbol.hasInstance](v: unknown): boolean {
    return typeof v === "number" && v % 2 === 1;
  }
}
console.log("hasInstance", (3 as any) instanceof Odd, (4 as any) instanceof Odd);
console.log("arrow", ((() => 1) as any) instanceof Function);
