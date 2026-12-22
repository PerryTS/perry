// A class's built-in length/name/prototype are non-enumerable; its static
// fields are enumerable, and a static defined non-enumerable stays so.
class Plain {}
class WithStatics {
  static field = 1;
  static method() {}
}
Object.defineProperty(WithStatics, "hidden", { value: 2, enumerable: false });
(WithStatics as any).added = 3;

for (const key of ["length", "name", "prototype"]) {
  console.log(key, Plain.propertyIsEnumerable(key), Object.prototype.propertyIsEnumerable.call(WithStatics, key));
}
for (const key of ["field", "method", "hidden", "added", "missing"]) {
  console.log(key, WithStatics.propertyIsEnumerable(key));
}
console.log("keys:", Object.keys(WithStatics).join(","));
