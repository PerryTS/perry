- **`Iterator.from` is defined before `%Iterator%` is otherwise observed.** 
  Reading `Iterator.from` or `Iterator.concat` first returned `undefined` 
  under lazy builtin births.
