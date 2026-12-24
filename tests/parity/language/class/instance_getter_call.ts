// Regression test for #10893: calling the function an INSTANCE getter returns threw `TypeError:
// <name> is not a function`.
const obj = { get g() { return (n: number) => n + 1 } }
console.log("1", obj.g(1))

class C { get g() { return (n: number) => n + 2 } }
const c = new C()
console.log("2", c.g(1))
const viaLocal = c.g
console.log("3", viaLocal(1))

class D { static get g() { return (n: number) => n + 3 } }
console.log("4", (D as any).g(1))

// a real method of the same name must still win over any accessor arm
class E { g(n: number) { return n + 100 } }
console.log("5", new E().g(1))

// a getter yielding a non-callable must still throw
class F { get g() { return 42 } }
try {
  ;(new F() as any).g(1)
  console.log("6", "NO THROW")
} catch (e: any) {
  console.log("6", "threw")
}
