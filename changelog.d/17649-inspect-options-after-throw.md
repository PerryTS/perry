- **A throw from an inspect hook no longer changes later console output.** After
  a caught throw inside `console.table`, `%s`, `%o` or `util.inspect`, the
  options of that inspection (depth, `showHidden`, ...) stayed in force for the
  thread. A hook or getter also starts from the default options for what it prints.
- **`console.table`** shows at most three items of a list in a cell, never breaks
  a cell's line, and throws `ERR_INVALID_ARG_TYPE` for `properties` that are not
  an array.
