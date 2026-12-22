A read or store of a block's `let`, `const`, `class` or `using` binding that
stands before its declaration in the same function now throws
`ReferenceError: Cannot access 'y' before initialization`, as Node does. A store
there used to create a global, and a read used to report `y is not defined` or
reach an outer binding, a class or a built-in of the same name.

- The same holds for a name that a `for` head declares and reads in its own
  initializer or iterable, also from a closure made in the iterable of a
  `for..in` or `for..of`, and for `class A extends A {}`.
- Inside a `with` statement the object's property still wins over the later
  declaration.
- A closure in a destructuring default reaches the pattern's later names:
  `const { a = () => b, b } = o` used to fail with `b is not defined`.

No cell or check is added: programs without such a reference compile as before.
