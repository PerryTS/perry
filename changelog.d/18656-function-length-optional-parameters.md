fix(hir): a function's `length` counts its optional parameters

`function f(a: any, b?: any) {}` has `length` 2, as in Node: TypeScript erases
the `?`, and only an initializer or a rest parameter ends the count. This holds
for functions, arrows, methods, constructors, async functions and generators.
