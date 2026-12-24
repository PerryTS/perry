// Regression test for #10911: `this` inside a STATIC getter resolved to the class that DECLARED the
// getter instead of the class it was read from.
function factory(tag: string) {
  return class Out {
    static get who() { return this }      // captures nothing
    static get tagv() { return tag }      // captures `tag`
  }
}
class A extends factory("a") {}
class B extends factory("b") {}

// `this` is the class the read started from, not the declaring class.
console.log("1", (A as any).who === A)
console.log("2", (B as any).who === B)
console.log("3", ((A as any).who || {}).name)

// ...while captures still come from the evaluation the getter lives on.
console.log("4", (A as any).tagv)
console.log("5", (B as any).tagv)

// A class with no captures at all was always fine; keep it that way.
function plain() { return class { static get who() { return this } } }
class C extends plain() {}
console.log("6", (C as any).who === C)

// Reading through a dynamic receiver must agree with the direct form.
const holder: any = { A }
console.log("7", holder.A.who === A)
