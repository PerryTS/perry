- **Typed-parameter fast path for subclass instances.** Passing an instance of
  a subclass to `f(b: Base)` took the generic function whenever an
  intermediate class's prototype had not been built yet (for example before
  any method was read through it). The parameter guard now follows the
  declared `extends` edge across such a holder without building it, so the
  specialized clone runs. Dynamic, `null` and native heritage still decline.
