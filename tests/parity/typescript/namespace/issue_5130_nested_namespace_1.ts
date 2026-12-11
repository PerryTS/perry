// Regression test for #5130: a nested `namespace` was not emitted — accessing a member of an inner
// namespace yielded `undefined` (and then threw on the property access). Top-level namespaces
// worked.
namespace G {
  export const PI = 3.14;
  export function area(r: number) { return PI * r * r; }
  export namespace Nested {
    export const value = 42;
    export function f() { return value + 1; }
  }
}
console.log(G.area(2));
console.log(G.Nested.value);
console.log(G.Nested.f());
