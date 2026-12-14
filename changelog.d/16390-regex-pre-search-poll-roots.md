- **RegExp: a search could read a string or program a GC step had moved.**
  One builtin search in 64 runs a GC step before it starts, and it ran after
  the RegExp, its compiled program and the subject string had been located
  but before they were rooted. When that step moved them, the search read
  the old copies: a trap, or a spurious `RangeError: Invalid regular
  expression input storage`. The step now roots all three first and the
  search reads them back.
