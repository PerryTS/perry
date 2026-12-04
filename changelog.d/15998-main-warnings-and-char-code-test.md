- **Workspace builds clean under `-D warnings` again.** Unused items in
  `perry-wpfacts` and `perry-codegen` are removed or gated with their only
  caller, a `perry-runtime` string test compiles on the pinned toolchain, the
  wasm zlib shims build under edition 2024, and the workspace is formatted
  with the pinned rustfmt.
- **`Reflect.defineProperty` links in every build.** Its runtime declaration
  was gated on `native-frontend-host`, so programs calling it failed to
  compile without that feature.
- **`structuredClone` of an Error keeps a short message.** A message or stack
  of five bytes or fewer is stored inline and was dropped by the host codec.
- **A specialized clone that can throw keeps its stack frame.** Size-admitted
  spec clones are inlined only when their body is frame-silent, so
  `error.stack` lists the caller again.
- **A class declared in a `for (let i …)` body keeps its self-binding.** The
  per-iteration clear of its evaluation owner no longer makes the owner a
  shared-mutable cell, so the class name inside and after the loop is the
  class instead of `undefined`.
- **A namespace or host member patched by `eval` code is honoured.** While
  interpreted code can run, a call of `console.log`, `JSON.stringify` or a
  similar global member keeps its generic path, so `console.log = f` made by
  that code takes effect.
- **A field read admitted through a literal family picks that family's slot.**
  A checked read over several classes selected the slot by class id alone, so
  an object of a literal family (class id 0, tagged by its layout word) read
  the default arm's slot; `r.done` of an iterator result then read `value`.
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
- **Programs that hand many built-ins to unknown code compile again.** Past 64
  intrinsics handed to unknown code, the whole-program analysis treats the
  rest coarsely instead of tracking each one, so replacing many global
  constructors no longer stalls the compiler.
- **Two more programs that replace built-ins compile again.** A realm
  `__proto__` accessor read and stored under any key, which met the same
  accessor again without end, and a write onto a token that records no native
  writes was reported new on every settle pass; both analysis loops now
  converge.
