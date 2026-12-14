- **The inliner sees every nested `let`.** The list of a body's locals that the
  inliner renames for each expansion skipped `let`s inside `do … while` and
  labeled statements. It now descends through one exhaustive child-statement
  walker in `perry-hir`, so a new statement kind cannot be skipped silently.
