// Regression test for #5130: a nested `namespace` was not emitted — accessing a member of an inner
// namespace yielded `undefined` (and then threw on the property access). Top-level namespaces
// worked.
namespace Outer {
  export const base = 100;
  export namespace Mid {
    export const m = 10;
    export function getM() { return m; }
    export namespace Inner {
      export const deep = 1;
      export function sum() { return deep + m + base; } // reads all enclosing scopes
    }
  }
}
console.log(Outer.Mid.m);
console.log(Outer.Mid.getM());
console.log(Outer.Mid.Inner.deep);
console.log(Outer.Mid.Inner.sum());
const M = Outer.Mid;            // aliasing a nested namespace to a value
console.log(M.m, M.Inner.deep);
