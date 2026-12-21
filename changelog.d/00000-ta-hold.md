- **Proven typed-array loops keep length and base in registers (R-TA-HOLD).** A
  typed-array parameter or module global whose element sites are proven owners
  of one kind (R-TA-SITE) keeps its length and element base in two frame slots
  while a loop that reads it at least twice per iteration runs. Both are
  recomputed after every call that may collect or write (the slow exits and
  the loop poll), so a detached, replaced or moved receiver is never read
  stale. Async/generator bodies and their state machines, bodies with `try`,
  reassigned or sloppy-`arguments`-mapped bindings, and loops with a user call
  or a generic element access hold nothing. oxipng: -2.6% instructions over 8
  images.
