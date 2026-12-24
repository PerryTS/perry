// A static method whose key is written again is no longer the declared body.

// 1. A top-level store right after the class.
class A {
  static m(): any { return "old"; }
}
(A as any).m = () => "new";
console.log("store", A.m());

// 2. A static field with the key of a static method of the same class.
class B {
  static m(): any { return "old"; }
  // @ts-ignore: the field replaces the method
  static m: any = () => "new";
}
console.log("field", (B as any).m());

// 3. The parent's method is replaced before a subclass is made from it.
class P {
  static m(): any { return "old"; }
}
(P as any).m = () => "new";
class C extends P {
  static y = 1;
}
console.log("inherited", C.m(), C.y);

// An untouched static method and a static field stay what they are.
class D {
  static m(): any { return "kept"; }
  static f: any = () => "field";
}
console.log("kept", D.m(), D.f());
