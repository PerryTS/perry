- **`--emit-types` places a typed function's return type after any parameter
  list.** Defaults and destructuring patterns no longer suppress it. The
  documentation no longer claims function expressions are annotated: they
  lower to closures, which carry no whole-program signature.
