- **Statement collectors see every nested statement.** The inliner's list of a
  body's locals skipped `let`s inside `do … while` and labeled statements, and
  the aggregate scalarizer skipped aliases under a label. Both now descend
  through one exhaustive child-statement walker in `perry-hir`, so a new
  statement kind cannot be skipped silently.
