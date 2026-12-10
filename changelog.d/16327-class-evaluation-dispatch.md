- **`Reflect.construct(A, args, B)` inherits `B.prototype` for a class
  expression `B`.** A later evaluation of one class expression used as
  newTarget had its own prototype ignored in favor of the shared template
  prototype, so the instance was not `instanceof B`.
- **A class evaluation extending the first evaluation of its own template no
  longer overflows the stack.** Constructing `Mixin(Mixin(Base, "a"), "b")`
  replayed the derived constructor in place of the parent's, so `new`
  recursed until the stack limit.
- **A class evaluation no longer reads a sibling evaluation's symbol members.**
  `typeof C[a]` and `a in C` saw the instance members another evaluation of
  the same class expression named, because a class object was read as an
  instance of its template.
- **A method of a class template's first evaluation keeps its own captures when
  called on an instance of a later evaluation.** `super.who()` from a
  `Mixin(Mixin(Base, "a"), "b")` chain read the derived evaluation's captured
  `tag` instead of the parent's.
