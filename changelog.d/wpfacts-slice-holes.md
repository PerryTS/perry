Bugfix: `slice` of an Array with holes keeps them, and the whole-program facts no longer call the result dense: a `for...of` over `new Array(3).slice()` sees `undefined` at the holes.
