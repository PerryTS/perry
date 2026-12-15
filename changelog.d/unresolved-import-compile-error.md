- **Behaviour change: an import Perry cannot resolve now fails the compile.**
  A static `import ... from "pkg"`, `import "pkg"` or `import ... from
  "./missing.js"` whose target is not installed or not on disk used to print
  `Warning: Could not resolve import` and link a binary whose import was a
  stand-in, which then failed at run time far from the cause. Node refuses to
  start such a program (`ERR_MODULE_NOT_FOUND`); Perry now refuses to compile
  it, with one error that lists every unresolved import, its importing
  `file:line` and the `node_modules` directories searched. A `require("pkg")`
  of a missing module still compiles (with the warning) and now throws
  `MODULE_NOT_FOUND` at the call, also outside a `try`, as Node does; before,
  a call outside a `try` returned `true`. A dynamic `import("pkg")` still
  compiles and rejects when it runs. TypeScript imports used only as types,
  Node builtins and Perry's native modules are unaffected.
